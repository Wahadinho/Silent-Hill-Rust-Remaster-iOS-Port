// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The sound device: the system's default output at its own nominal rate, fed by the renderer on the device's
//! thread. Each step's events are made ready on the caller's thread and handed over through a ring with no lock;
//! what the renderer no longer uses comes back the same way, so the device's thread never makes or frees memory
//! in the usual run. Late commands, starved blocks and device errors are counted. The device's clock is published
//! (which output sample plays at which time) for the engine's loop to follow. While the game's window is off the screen
//! and its steps have stopped, the sound stands still with it (`hold`).
//!
//! The Mac's output changing is the Mac's own: the stream is opened on the default output, and the Mac moves it to
//! whatever output becomes the default (headphones connected, AirPods off, a cable pulled) by itself, within a quarter
//! second, with nothing reported (work/review-final/fix/sound-device: cpal 0.15.3's default output on this Mac). What
//! is ours, the keeper (`Keeper`, a thread of its own): a device that stops asking for blocks while the game's steps
//! come (the Mac's sound service restarting) is let go and the Mac's output opened again; until one plays, and when
//! there is none at the start, the steps are played unheard as they come, so nothing waits on the caller's side and the
//! sound goes on from where the game is.
//!
//! Nothing here opens a device in a test: opening the device makes sound. The keeper and what plays the steps
//! (`Player`) are checked without one.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use engine::controller_sound::Feed;
use engine::mixer::{Samples, StepCommands, Streams};

use crate::hold::{self, Block, Hold};
use crate::rate_match::{self, RateMatch};
use crate::render::{Renderer, Trash};
use crate::ring::{Reader, Writer, ring};
use crate::steps::{Prepare, Step, Timeline};

/// Steps the ring holds: about 17 seconds of game frames, our choice; a full ring keeps the rest on the caller's
/// side until there is room (with the keeper playing them unheard while no device plays, it never fills; as many again
/// waiting, the oldest are let go: nothing has taken them for half a minute).
const STEPS_HELD: usize = 1024;
/// Things handed back at once: our choice, far more than a block lets go of.
const TRASH_HELD: usize = 4096;
/// How often the keeper looks at the device. Ours.
const LOOK: Duration = Duration::from_millis(250);
/// A device stopped: no block asked for this long while the game stepped all along (at least `STOPPED_STEPS` steps).
/// Ours: the Mac moves the sound to another output in under a quarter second, so a device silent for two seconds
/// while the game runs is not coming back by itself.
const STOPPED: Duration = Duration::from_secs(2);
const STOPPED_STEPS: u64 = 30;
/// While no device plays, the Mac's output is asked for again this often. Ours.
const AGAIN: Duration = Duration::from_secs(1);
/// A change of the Options' Sound row: Clear's and Original's sound cross in this long (no click). Ours.
const SWITCH: Duration = Duration::from_millis(10);
/// The rate the sound is made at when no device can be opened at the start (any rate works; the Mac converts to the
/// output's own when one plays).
const NO_DEVICE_RATE: u32 = 48_000;

/// The device's counts, as it last published them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceCounts {
    /// Blocks the device asked for.
    pub blocks: u64,
    /// Commands that arrived after their sample was played, and the most samples one was late.
    pub late: u64,
    pub most_late: u64,
    /// Blocks played past the last step's frame end (the game's steps had not come yet).
    pub starved: u64,
    /// Errors the device reported.
    pub errors: u64,
    /// Things let go on the device's thread because the way back was full.
    pub freed_there: u64,
    /// Output samples of silence given while the sound stood still with the game (its window off the screen).
    pub held: u64,
    /// The device's clock: output sample `clock_sample` plays `clock_ns` after the first block's first sample.
    pub clock_sample: u64,
    pub clock_ns: u64,
}

#[derive(Default)]
struct Counters {
    blocks: AtomicU64,
    late: AtomicU64,
    most_late: AtomicU64,
    starved: AtomicU64,
    errors: AtomicU64,
    freed_there: AtomicU64,
    held: AtomicU64,
    clock_sample: AtomicU64,
    clock_ns: AtomicU64,
    /// Steps handed over by the caller (the keeper's sign that the game runs).
    sent: AtomicU64,
    /// Sound: Original's rate match's counts.
    original: Published,
}

/// Sound: Original's rate match's counts (`rate_match::Counts`) as the player last published them, for the keeper to
/// read without the player's lock: the device's thread never waits for that lock, so a keeper taking it while a device
/// plays would cost that thread a block (a block of silence, Clear's renderer a block behind the game from then on).
#[derive(Default)]
struct Published {
    whole: [AtomicU64; 5],
    parts: [AtomicU64; 6],
}

impl Published {
    fn store(&self, c: &rate_match::Counts) {
        for (a, v) in self.whole.iter().zip([c.taken, c.gaps, c.let_go, c.overflow, c.excess]) {
            a.store(v, Ordering::Relaxed);
        }
        for (a, v) in self.parts.iter().zip([c.correction, c.most_correction, c.least_correction, c.ahead, c.fewest_ahead, c.most_ahead]) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    fn load(&self) -> rate_match::Counts {
        let [taken, gaps, let_go, overflow, excess] = self.whole.each_ref().map(|a| a.load(Ordering::Relaxed));
        let [correction, most_correction, least_correction, ahead, fewest_ahead, most_ahead] = self.parts.each_ref().map(|a| f64::from_bits(a.load(Ordering::Relaxed)));
        rate_match::Counts { taken, gaps, let_go, overflow, excess, correction, most_correction, least_correction, ahead, fewest_ahead, most_ahead }
    }
}

/// For a report of the sound: what Sound: Original's rate match did on the Mac's own device (only once it was handed
/// samples).
fn original_said(c: &rate_match::Counts) -> Option<String> {
    let ms = 1000.0 / f64::from(rate_match::IN_RATE);
    (c.taken > 0).then(|| {
        format!(
            "[sound] Original: {} samples taken, {} gaps, {} excesses, {} let go, {} over; the rate corrected by {:.1} parts in a million (from {:.1} to {:.1}); kept ahead {:.1} ms (from {:.1} to {:.1})",
            c.taken,
            c.gaps,
            c.excess,
            c.let_go,
            c.overflow,
            c.correction * 1e6,
            c.least_correction * 1e6,
            c.most_correction * 1e6,
            c.ahead * ms,
            c.fewest_ahead * ms,
            c.most_ahead * ms
        )
    })
}

/// The sound device playing.
pub struct Device {
    rate: u32,
    channels: u16,
    prepare: Prepare,
    steps: Writer<Step>,
    waiting: VecDeque<Step>,
    trash: Reader<Trash>,
    counters: Arc<Counters>,
    /// The held samples already said, and as the last step saw them (`send`).
    held_said: u64,
    held_seen: u64,
    /// Steps were let go once a second ring's worth waited (said once).
    let_go: bool,
    /// The keeper's thread and the word that ends it (none in a check).
    keeper: Option<(Sender<()>, JoinHandle<()>)>,
}

/// What plays the steps: the renderer, the hold, the hand-over rings. It outlives any one stream: the device's thread
/// plays it block by block; while no device plays, the keeper plays it on unheard.
struct Player {
    renderer: Renderer,
    hold: Hold,
    stereo: Vec<f32>,
    steps_in: Reader<Step>,
    trash_out: Writer<Trash>,
    counters: Arc<Counters>,
    controller: Arc<Feed>,
    off_screen: Arc<AtomicBool>,
    rate: u32,
    /// A check run in a window with SH_SILENT=1 sends nothing to the speaker or the controller: every block is
    /// rendered as always (the same work, the same clock) and then silenced. The player's own start never sets it.
    silent: bool,
    /// The first block's time on the device's clock.
    first: Option<cpal::StreamInstant>,
    /// Sound: Original: its samples through the one rate match (`rate_match`); the steps say whether it is on (the last
    /// one's word), whether it has played since it came on, the share of the output that is its (0 Clear's, 1 its own:
    /// moving by `switch` an output sample, a change of the Sound row), and its block.
    live: RateMatch,
    original_on: bool,
    original_began: bool,
    mix: f32,
    switch: f32,
    original_out: Vec<f32>,
}

impl Player {
    /// One block the device asks for (the device's thread): `data`, `channels` samples to a frame.
    fn block(&mut self, data: &mut [f32], channels: u16) {
        let steps = self.take_steps();
        let wide = usize::from(channels.max(1));
        let frames = data.len() / wide;
        if self.stereo.len() < 2 * frames {
            self.stereo.resize(2 * frames, 0.0);
        }
        let start = self.renderer.now();
        let block = hold::play(&mut self.hold, &mut self.renderer, self.off_screen.load(Ordering::Relaxed), steps, &mut self.stereo[..2 * frames]);
        match block {
            Block::Still => {
                self.counters.held.fetch_add(frames as u64, Ordering::Relaxed);
                // Original stands still with the game too: the steps that come meanwhile (the screen's last calls as the
                // game slides away) are taken unheard, all but what is kept ahead let go, as while no device plays.
                self.live.unheard();
            }
            Block::Play | Block::Fade { .. } => {
                if let Some(s) = self.renderer.controller()
                    && !self.silent
                {
                    self.controller.push_with(self.rate, s, self.renderer.marks());
                }
            }
        }
        self.original(frames, block);
        let c = &self.counters;
        c.original.store(&self.live.counts());
        for (out, lr) in data.chunks_exact_mut(wide).zip(self.stereo.chunks_exact(2)) {
            if wide == 1 {
                out[0] = 0.5 * (lr[0] + lr[1]);
            } else {
                out[0] = lr[0];
                out[1] = lr[1];
                out[2..].fill(0.0);
            }
        }
        if self.silent {
            data.fill(0.0);
        }
        for t in self.renderer.take_trash() {
            if self.trash_out.push(t).is_err() {
                c.freed_there.fetch_add(1, Ordering::Relaxed);
            }
        }
        let counts = self.renderer.counts();
        c.blocks.fetch_add(1, Ordering::Relaxed);
        c.late.store(counts.late, Ordering::Relaxed);
        c.most_late.store(counts.most_late, Ordering::Relaxed);
        c.starved.store(counts.starved, Ordering::Relaxed);
        c.clock_sample.store(start, Ordering::Relaxed);
    }

    /// The steps that came, to the renderer; Original's samples they bring to the rate match (and their lists back).
    fn take_steps(&mut self) -> u32 {
        let mut steps = 0u32;
        while let Some(mut step) = self.steps_in.pop() {
            match step.original.take() {
                Some(pairs) => {
                    if !self.original_on {
                        self.original_on = true;
                        self.original_began = false;
                        self.live.start();
                    }
                    self.live.push(&pairs);
                    if self.trash_out.push(Trash::Pairs(pairs)).is_err() {
                        self.counters.freed_there.fetch_add(1, Ordering::Relaxed);
                    }
                }
                None => self.original_on = false,
            }
            self.renderer.push(step);
            steps += 1;
        }
        steps
    }

    /// With Original, its samples in the block's place (`stereo`): nothing of Clear's renderer in it but the app's own
    /// sounds (the added menus'), which are not the console's: Clear's own voices come in after Original's samples, at
    /// their own level, as the hold played them (`block`; Version 1 mixes its menus' sounds in after the game's). At a
    /// change of the Sound row the two cross in `SWITCH`: to Original once its samples play (Clear's until then, so
    /// nothing is cut), back to Clear at once; once Clear's alone, the rate match lets go of what it holds.
    fn original(&mut self, frames: usize, block: Block) {
        if !self.original_on && self.mix == 0.0 {
            return;
        }
        if self.original_out.len() < 2 * frames {
            self.original_out.resize(2 * frames, 0.0);
        }
        let o = &mut self.original_out[..2 * frames];
        self.live.render(o);
        let own = self.renderer.own();
        match block {
            Block::Still => {}
            Block::Play => o.iter_mut().zip(own).for_each(|(o, s)| *o += s),
            Block::Fade { from, by } => {
                for (k, (o, s)) in o.chunks_exact_mut(2).zip(own.chunks_exact(2)).enumerate() {
                    let level = (from + by * k as f32).clamp(0.0, 1.0);
                    o[0] += s[0] * level;
                    o[1] += s[1] * level;
                }
            }
        }
        if self.original_on && self.live.playing() {
            self.original_began = true;
        }
        let to = if self.original_on && self.original_began { 1.0 } else { 0.0 };
        for (lr, o) in self.stereo[..2 * frames].chunks_exact_mut(2).zip(o.chunks_exact(2)) {
            if to > self.mix {
                self.mix = (self.mix + self.switch).min(1.0);
            } else if to < self.mix {
                self.mix = (self.mix - self.switch).max(0.0);
            }
            if self.mix == 1.0 {
                lr.copy_from_slice(o);
            } else if self.mix > 0.0 {
                lr[0] = lr[0] * (1.0 - self.mix) + o[0] * self.mix;
                lr[1] = lr[1] * (1.0 - self.mix) + o[1] * self.mix;
            }
        }
        if !self.original_on && self.mix == 0.0 {
            self.live.stop();
        }
    }

    /// The block just played plays at `played` on the device's clock.
    fn clock(&mut self, played: cpal::StreamInstant) {
        let first = *self.first.get_or_insert(played);
        let ns = played.duration_since(&first).map_or(0, |d| d.as_nanos() as u64);
        self.counters.clock_ns.store(ns, Ordering::Release);
    }

    /// Output samples the sound stands ahead of the game's steps it has been given: its next sample less the last
    /// step's frame end (less than none when the steps come ahead of the sound).
    fn ahead(&self) -> i64 {
        self.renderer.now() as i64 - self.renderer.known() as i64
    }

    /// While no device plays (the keeper's): the steps that came, played unheard up to where a device would stand with
    /// them, `ahead` past the last one's frame end; so none waits, and a device that plays again goes on from where
    /// the game is. What the renderer lets go goes back as from the device's thread; the controller is given nothing.
    fn play_unheard(&mut self, ahead: i64) {
        self.take_steps();
        self.live.unheard();
        self.counters.original.store(&self.live.counts());
        let to = self.renderer.known() as i64 + ahead;
        while (self.renderer.now() as i64) < to {
            let n = ((to - self.renderer.now() as i64) as usize).min(self.stereo.len() / 2);
            self.renderer.render(&mut self.stereo[..2 * n], None);
            for t in self.renderer.take_trash() {
                if self.trash_out.push(t).is_err() {
                    self.counters.freed_there.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

fn lock(player: &Mutex<Player>) -> MutexGuard<'_, Player> {
    player.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Watches the device play, and stands in for it while none does (its own thread; `S` the stream it keeps).
struct Keeper<S> {
    player: Arc<Mutex<Player>>,
    counters: Arc<Counters>,
    stream: Option<S>,
    /// The device's blocks and the game's steps at the last look; since when the blocks have stood still while the
    /// game stepped, and the steps then.
    blocks: u64,
    sent: u64,
    still: (Instant, u64),
    /// Where the sound stood from the game's steps when its device stopped (`Player::ahead`).
    ahead: i64,
    /// When the Mac's output was last asked for, and the last thing said of it.
    asked: Option<Instant>,
    said: Option<String>,
    /// For the report of Original (`report`): when the keeper began, when its counts are said next (from then), the
    /// gaps already said.
    began: Instant,
    next: Duration,
    gaps: u64,
}

impl<S> Keeper<S> {
    fn new(player: Arc<Mutex<Player>>, counters: Arc<Counters>, now: Instant) -> Keeper<S> {
        Keeper { player, counters, stream: None, blocks: 0, sent: 0, still: (now, 0), ahead: 0, asked: None, said: None, began: now, next: Duration::from_secs(30), gaps: 0 }
    }

    /// What is said at `now` of Sound: Original's rate match on the Mac's device: a gap (the game's steps stopped longer
    /// than what is kept ahead: a faded silence) when seen, its counts half a minute in and every ten minutes after. From
    /// the counts the player published, never its lock.
    fn report(&mut self, now: Instant) -> Vec<String> {
        let c = self.counters.original.load();
        let mut said = Vec::new();
        let since = now.saturating_duration_since(self.began);
        if c.gaps > self.gaps {
            self.gaps = c.gaps;
            said.push(format!("[sound] Original: a gap ({} so far) about the game's step {}, {:.1} s in; {} samples let go so far", c.gaps, self.sent, since.as_secs_f64(), c.let_go));
        }
        if since >= self.next {
            self.next = since + Duration::from_secs(600);
            said.extend(original_said(&c));
        }
        said
    }

    /// One look at `now`; `open` opens the Mac's output for the player.
    fn look(&mut self, now: Instant, open: &mut impl FnMut(&Arc<Mutex<Player>>) -> Result<S, String>) {
        let blocks = self.counters.blocks.load(Ordering::Relaxed);
        let sent = self.counters.sent.load(Ordering::Relaxed);
        let (moved, stepped) = (blocks != self.blocks, sent != self.sent);
        (self.blocks, self.sent) = (blocks, sent);
        if self.stream.is_some() {
            if moved || !stepped {
                // Playing; or the game stands still too (asleep, away): nothing to judge.
                self.still = (now, sent);
            } else if now - self.still.0 >= STOPPED && sent - self.still.1 >= STOPPED_STEPS {
                eprintln!("[sound] the sound device stopped playing ({:.1} s while the game ran): opening the Mac's output again", (now - self.still.0).as_secs_f64());
                self.stream = None;
                self.ahead = lock(&self.player).ahead();
                self.asked = None;
            }
        }
        if self.stream.is_none() {
            lock(&self.player).play_unheard(self.ahead);
            if self.asked.is_none_or(|t| now - t >= AGAIN) {
                self.asked = Some(now);
                match open(&self.player) {
                    Ok(stream) => {
                        self.stream = Some(stream);
                        self.still = (now, sent);
                        self.said = None;
                        eprintln!("[sound] playing on the Mac's output");
                    }
                    Err(e) => {
                        if self.said.as_ref() != Some(&e) {
                            eprintln!("[sound] no sound ({e}): the sound plays on unheard until the Mac has an output");
                            self.said = Some(e);
                        }
                    }
                }
            }
        }
    }
}

/// The Mac's default output and its settings: at its own nominal rate, or at `rate` (the sound already made at it;
/// the Mac converts to the output's own).
fn output(rate: Option<u32>) -> Result<(cpal::Device, cpal::StreamConfig), String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no sound output device")?;
    let config = device.default_output_config().map_err(|e| format!("the sound device's settings: {e}"))?;
    if config.sample_format() != cpal::SampleFormat::F32 {
        return Err(format!("the sound device plays {:?}, not 32-bit floating point", config.sample_format()));
    }
    let mut config = config.config();
    if let Some(rate) = rate {
        config.sample_rate = cpal::SampleRate(rate);
    }
    Ok((device, config))
}

/// `player` played on `device` from now on.
fn start(device: &cpal::Device, config: &cpal::StreamConfig, player: &Arc<Mutex<Player>>) -> Result<cpal::Stream, String> {
    let channels = config.channels;
    let p = player.clone();
    let on_block = move |data: &mut [f32], info: &cpal::OutputCallbackInfo| match p.try_lock() {
        Ok(mut p) => {
            p.block(data, channels);
            p.clock(info.timestamp().playback);
        }
        // Only while the keeper hands the sound over to this stream: silence.
        Err(_) => data.fill(0.0),
    };
    let c = lock(player).counters.clone();
    let on_error = move |_: cpal::StreamError| {
        c.errors.fetch_add(1, Ordering::Relaxed);
    };
    let stream = device.build_output_stream(config, on_block, on_error, None).map_err(|e| format!("the sound device: {e}"))?;
    stream.play().map_err(|e| format!("starting the sound device: {e}"))?;
    Ok(stream)
}

/// The caller's side and what plays the steps, at output rate `rate` (`Device::open`; a check's without a keeper).
fn parts(rate: u32, channels: u16, frame: Duration, reserve: Duration, controller: Arc<Feed>, off_screen: Arc<AtomicBool>) -> (Device, Arc<Mutex<Player>>) {
    let mut timeline = Timeline::new(rate, frame);
    timeline.delay = (reserve.as_secs_f64() * f64::from(rate)).round() as u64;
    let (steps, steps_in) = ring::<Step>(STEPS_HELD);
    let (trash_out, trash) = ring::<Trash>(TRASH_HELD);
    let counters = Arc::new(Counters::default());
    let mut renderer = Renderer::new(rate);
    renderer.keep_trash(true);
    let player = Player {
        renderer,
        hold: Hold::new(rate, frame),
        stereo: vec![0.0f32; 2 * 4096],
        steps_in,
        trash_out,
        counters: counters.clone(),
        controller,
        off_screen,
        rate,
        silent: std::env::var_os("SH_SILENT").is_some_and(|v| v == "1"),
        first: None,
        live: RateMatch::new(rate),
        original_on: false,
        original_began: false,
        mix: 0.0,
        switch: (1.0 / (SWITCH.as_secs_f64() * f64::from(rate))) as f32,
        original_out: vec![0.0f32; 2 * 4096],
    };
    let device = Device {
        rate,
        channels,
        prepare: Prepare::new(timeline),
        steps,
        waiting: VecDeque::new(),
        trash,
        counters,
        held_said: 0,
        held_seen: 0,
        let_go: false,
        keeper: None,
    };
    (device, Arc::new(Mutex::new(player)))
}

impl Device {
    /// Opens the default output device at its nominal rate and starts it (silent until steps come). Game frames
    /// last `frame` each; every command lands `reserve` after its place, the room the hand-over needs.
    /// The voices playing on the controller too go to `controller` (`engine::controller_sound`). `off_screen` is the
    /// window's word that the game is not shown now: while it is so and no step comes, the sound stands still (`hold`).
    /// With no output to open now, the sound plays on unheard and starts on the Mac's output once there is one (the
    /// keeper); an error only when the keeper's thread cannot start.
    pub fn open(frame: Duration, reserve: Duration, controller: Arc<Feed>, off_screen: Arc<AtomicBool>) -> Result<Device, String> {
        let first = output(None);
        let (rate, channels) = first.as_ref().map_or((NO_DEVICE_RATE, 2), |(_, c)| (c.sample_rate.0, c.channels));
        let (mut device, player) = parts(rate, channels, frame, reserve, controller, off_screen);
        let counters = device.counters.clone();
        let (stop, stopped) = mpsc::channel::<()>();
        let (answer, answered) = mpsc::channel::<()>();
        let keeper = std::thread::Builder::new()
            .name("sound keeper".into())
            .spawn(move || {
                // The stream lives on this thread, from its start to its end.
                let mut keeper = Keeper::new(player, counters, Instant::now());
                match first.and_then(|(d, c)| start(&d, &c, &keeper.player)) {
                    Ok(stream) => keeper.stream = Some(stream),
                    Err(e) => {
                        eprintln!("[sound] no sound ({e}): the sound plays on unheard until the Mac has an output");
                        keeper.said = Some(e);
                        keeper.asked = Some(Instant::now());
                    }
                }
                let _ = answer.send(());
                let mut open = |p: &Arc<Mutex<Player>>| output(Some(rate)).and_then(|(d, c)| start(&d, &c, p));
                // For a report of the sound: Original's gaps when seen, its counts half a minute in, every ten minutes
                // and as the device closes (`Keeper::report`).
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(LOOK) {
                    let now = Instant::now();
                    keeper.look(now, &mut open);
                    for line in keeper.report(now) {
                        eprintln!("{line}");
                    }
                }
                if let Some(line) = original_said(&keeper.counters.original.load()) {
                    eprintln!("{line}");
                }
            })
            .map_err(|e| format!("the sound's keeper: {e}"))?;
        let _ = answered.recv();
        device.keeper = Some((stop, keeper));
        Ok(device)
    }

    /// The device's nominal rate: the output rate everything is made at.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Hands a step's commands to the device (after `Mixer::end_step`), and lets go of what it handed back. With the
    /// Sound row on Original, `original` is the samples Original made in the step (44,100, as made): the device plays
    /// those (`rate_match`); none, Clear.
    pub fn send(&mut self, step: StepCommands, samples: &Samples, streams: &Streams, original: Option<Vec<[i16; 2]>>) {
        while self.trash.pop().is_some() {}
        // A hold that has ended (no more held since the last step), said once: the game was away that long, its sound
        // with it.
        let held = self.counters.held.load(Ordering::Relaxed);
        if held != self.held_said && held == self.held_seen {
            let seconds = (held - self.held_said) as f64 / f64::from(self.rate);
            eprintln!("[sound] held with the game for {seconds:.2} s (its window off the screen)");
            self.held_said = held;
        }
        self.held_seen = held;
        let mut step = self.prepare.step(step, samples, streams);
        step.original = original;
        self.waiting.push_back(step);
        while let Some(step) = self.waiting.pop_front() {
            if let Err(step) = self.steps.push(step) {
                self.waiting.push_front(step);
                break;
            }
        }
        // Never more than a second ring waiting: a device and its keeper that have taken nothing for half a minute will
        // play none of these (the keeper's thread held up); the oldest is let go, said once.
        if self.waiting.len() > STEPS_HELD {
            self.waiting.pop_front();
            if !self.let_go {
                eprintln!("[sound] nothing took the sound's steps for half a minute: the oldest are let go");
                self.let_go = true;
            }
        }
        self.counters.sent.fetch_add(1, Ordering::Relaxed);
    }

    pub fn counts(&self) -> DeviceCounts {
        let c = &self.counters;
        let clock_ns = c.clock_ns.load(Ordering::Acquire);
        DeviceCounts {
            blocks: c.blocks.load(Ordering::Relaxed),
            late: c.late.load(Ordering::Relaxed),
            most_late: c.most_late.load(Ordering::Relaxed),
            starved: c.starved.load(Ordering::Relaxed),
            errors: c.errors.load(Ordering::Relaxed),
            freed_there: c.freed_there.load(Ordering::Relaxed),
            held: c.held.load(Ordering::Relaxed),
            clock_sample: c.clock_sample.load(Ordering::Relaxed),
            clock_ns,
        }
    }
}

/// A stand-in for the device (a check's own: nothing is opened, nothing is heard): the device's thread's work, block
/// by block when the check asks, on the very parts the device plays (`Player`).
pub struct StandIn {
    player: Arc<Mutex<Player>>,
    channels: u16,
}

impl StandIn {
    /// One block, as the device asks for it (`data`: `channels` samples to a frame).
    pub fn block(&mut self, data: &mut [f32]) {
        lock(&self.player).block(data, self.channels);
    }

    /// Original's samples as they reach the rate match, kept from now on (`take_record`).
    pub fn record_original(&mut self) {
        lock(&self.player).live.record = Some(Vec::new());
    }

    pub fn take_record(&mut self) -> Vec<[i16; 2]> {
        lock(&self.player).live.record.take().unwrap_or_default()
    }

    /// The rate match's counts, the point it reads and the game's samples it was handed (Original).
    pub fn original(&self) -> (rate_match::Counts, f64, u64) {
        let p = lock(&self.player);
        (p.live.counts(), p.live.point(), p.live.written())
    }

    /// Clear's renderer: its counts, its next sample.
    pub fn clear(&self) -> (crate::render::Counts, u64) {
        let p = lock(&self.player);
        (p.renderer.counts(), p.renderer.now())
    }

    /// Original's share of the output now (0 Clear's, 1 Original's).
    pub fn mix(&self) -> f32 {
        lock(&self.player).mix
    }
}

impl Device {
    /// The device's parts at `rate` with a stand-in for the device itself (a check's: `StandIn`).
    pub fn stand_in(rate: u32, frame: Duration, reserve: Duration) -> (Device, StandIn) {
        let (device, player) = parts(rate, 2, frame, reserve, Arc::new(Feed::default()), Arc::new(AtomicBool::new(false)));
        (device, StandIn { player, channels: 2 })
    }
}

impl Drop for Device {
    /// The keeper ends, and with it the stream on its thread.
    fn drop(&mut self) {
        if let Some((stop, keeper)) = self.keeper.take() {
            let _ = stop.send(());
            let _ = keeper.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use engine::mixer::{Curve, Envelope, Mixer, Pcm, Segment, StepCommands, StreamPcm, VoiceSpec, When};
    use engine::pace::GAME_FRAME;

    use super::*;
    use crate::render::render_offline;
    use crate::tests::within;

    const RATE: u32 = 48_000;
    /// The device's blocks: 10 ms.
    const BLOCK: usize = 480;
    /// The spoken line: its level rises steadily over its length, so the level heard says where in it the sound is.
    const LINE_SECONDS: f64 = 100.0;
    const LINE_TOP: f64 = 0.25;

    fn held_note() -> Envelope {
        let at_once = Segment { curve: Curve::Linear, rising: true, time: 0.0, to_level: 1.0, floor: 0.0 };
        let sustain = Segment { curve: Curve::Linear, rising: false, time: f32::INFINITY, to_level: 0.0, floor: 0.0 };
        let release = Segment { curve: Curve::Linear, rising: false, time: 0.0, to_level: 0.0, floor: 0.0 };
        Envelope { attack: at_once, decay: at_once, sustain, release }
    }

    /// What a run gave.
    struct Heard {
        /// Each block the device played: its start (seconds) and its sound (left, right, ...).
        blocks: Vec<(f64, Vec<f32>)>,
        /// The most steps that ever waited on the caller's side (`Device::waiting`).
        most_waiting: usize,
        /// The most output samples the renderer stood behind the last step's frame end at a look.
        most_behind: i64,
        mixer: Mixer,
        steps: Vec<StepCommands>,
    }

    impl Heard {
        /// Where the spoken line is at the end of the last block heard, less that block's end (seconds; the sound plays
        /// the game's time, so in step it is nothing).
        fn line_ahead(&self) -> f64 {
            let (start, sound) = self.blocks.last().expect("heard");
            let line = f64::from(sound[sound.len() - 1]) / LINE_TOP * LINE_SECONDS;
            line - (start + BLOCK as f64 / f64::from(RATE))
        }

        /// The loudest sample on one side (0 left, 1 right) in the blocks heard from `from` seconds on.
        fn loudest(&self, from: f64, side: usize) -> f32 {
            self.blocks.iter().filter(|(t, _)| *t >= from).flat_map(|(_, s)| s.chunks_exact(2).map(move |lr| lr[side].abs())).fold(0.0, f32::max)
        }
    }

    /// The game and its sound as in play, offline: a looping note on the left and a spoken line on the right from the
    /// first step, the note let go at `note_off` seconds; a step every game frame, sent `lead` frames before its sound; the
    /// device asking for a block of 10 ms every 10 ms. The stream opened at the start (`first`; else none can be) dies
    /// at `dies` seconds and never plays again (the Mac's sound service gone); one opened later plays, and the Mac's
    /// output opens only while `output` says so. With `keeper_on` the keeper looks every quarter second; without,
    /// nothing opens again or plays on (the device before the keeper).
    fn run(seconds: f64, dies: f64, output: &dyn Fn(f64) -> bool, note_off: f64, keeper_on: bool, first: bool, lead: f64) -> Heard {
        let mixer = Mixer::new(GAME_FRAME);
        let tone: Vec<i16> = (0..480).map(|n| (8_192.0 * (std::f64::consts::TAU * f64::from(n) / 48.0).sin()).round() as i16).collect();
        let note = mixer.samples().add(Pcm { samples: tone, rate: RATE, loop_start: Some(0) });
        let length = (LINE_SECONDS * f64::from(RATE)) as usize;
        let line: Vec<i16> = (0..length).map(|n| (n as f64 * LINE_TOP * 32_768.0 / length as f64).round() as i16).collect();
        let line = mixer.streams().add(StreamPcm { samples: line, rate: RATE, stereo: false });
        let (mut device, player) = parts(RATE, 2, GAME_FRAME, Duration::ZERO, Arc::new(Feed::default()), Arc::new(AtomicBool::new(false)));
        let base = Instant::now();
        let mut keeper = Keeper::<u32>::new(player.clone(), device.counters.clone(), base);
        if first {
            keeper.stream = Some(0);
        }
        let mut next = 1u32;
        let (frame, block, look) = (GAME_FRAME.as_secs_f64(), BLOCK as f64 / f64::from(RATE), LOOK.as_secs_f64());
        let (mut steps, mut blocks, mut looks) = (0u64, 0u64, 1u64);
        let mut voice = None;
        let mut heard = Heard { blocks: Vec::new(), most_waiting: 0, most_behind: 0, mixer: Mixer::new(GAME_FRAME), steps: Vec::new() };
        let mut buffer = vec![0.0f32; 2 * BLOCK];
        loop {
            let (t_step, t_block, t_look) = ((steps as f64 - lead) * frame, blocks as f64 * block, looks as f64 * look);
            if t_step.min(t_block).min(t_look) >= seconds {
                break;
            }
            if t_step <= t_block && t_step <= t_look {
                if steps == 0 {
                    let spec = VoiceSpec { sample: note, loop_start: Some(0), rate: 1.0, left: 1.0, right: 0.0, envelope: held_note(), reverb: false };
                    voice = Some(mixer.play(spec, When(0)));
                    mixer.start_stream(line, 0, 0.0, 1.0, When(0));
                }
                if steps as f64 * frame >= note_off
                    && let Some(v) = voice.take()
                {
                    mixer.key_off(v, When(0));
                }
                let commands = mixer.end_step();
                heard.steps.push(commands.clone());
                device.send(commands, mixer.samples(), mixer.streams(), None);
                heard.most_waiting = heard.most_waiting.max(device.waiting.len());
                steps += 1;
            } else if t_block <= t_look {
                let plays = match keeper.stream {
                    Some(0) => t_block < dies,
                    Some(_) => true,
                    None => false,
                };
                if plays {
                    lock(&player).block(&mut buffer, 2);
                    heard.blocks.push((t_block, buffer.clone()));
                }
                blocks += 1;
            } else {
                if keeper_on {
                    keeper.look(base + Duration::from_secs_f64(t_look), &mut |_| {
                        if output(t_look) {
                            next += 1;
                            Ok(next - 1)
                        } else {
                            Err("no output".into())
                        }
                    });
                }
                let p = lock(&player);
                heard.most_behind = heard.most_behind.max(p.renderer.known() as i64 - p.renderer.now() as i64);
                looks += 1;
            }
        }
        heard.mixer = mixer;
        heard
    }

    /// A game frame and a block, in seconds: how far from the game a sound in step may stand.
    fn in_step() -> f64 {
        GAME_FRAME.as_secs_f64() + BLOCK as f64 / f64::from(RATE)
    }

    /// The findings (S108, S112, O26, S34): the device stops asking for blocks in play and never comes back (the
    /// Mac's sound service restarting). Before the keeper the game went on silent and every step from then on waited
    /// on the caller's side. Now the steps never wait, the sound comes back on the Mac's output once it opens, in step
    /// with the game (the spoken line where the game is, as with a device that never stopped), and what the game did
    /// meanwhile holds (the note let go while no device played is not heard again).
    #[test]
    fn a_device_that_stops_plays_again_in_step_and_nothing_waits() {
        within(300, || {
            // Before: the device dead from 5 s and never heard again; every step since waits (the ring's 1,024 full, then
            // as many again until the last guard lets the oldest go).
            let before = run(65.0, 5.0, &|_| true, f64::INFINITY, false, true, 2.0);
            assert_eq!(before.most_waiting, STEPS_HELD, "before the keeper");
            assert!(before.blocks.iter().all(|(t, _)| *t < 5.0), "before the keeper: heard again");
            // The device dead from 5 s, the Mac's output back at 50 s; the note let go at 30 s.
            let back = run(60.0, 5.0, &|t| t >= 50.0, 30.0, true, true, 2.0);
            assert_eq!(back.most_waiting, 0, "steps waited on the caller's side");
            assert!(back.most_behind < 4 * 802, "the renderer stood {} samples behind the game's steps", back.most_behind);
            assert!(back.blocks.iter().all(|(t, _)| *t < 5.0 || *t >= 50.0), "heard while no device played");
            assert!(back.loudest(50.5, 1) > 0.1, "the line is heard again");
            assert_eq!(back.loudest(50.0, 0), 0.0, "the note let go while no device played sounds again");
            let never = run(60.0, f64::INFINITY, &|_| true, 30.0, true, true, 2.0);
            let (ahead, plain) = (back.line_ahead(), never.line_ahead());
            assert!((ahead - plain).abs() < in_step(), "the line is {ahead:.3} s from the game, {plain:.3} s with a device that never stopped");
        });
    }

    /// The findings (O25, O75, S35, S109, S113, F30, F104): no sound device at the start. The window kept every step's
    /// commands for the whole session. Now nothing waits or is kept; the sound plays on unheard and starts on the Mac's
    /// output once there is one, in step with the game (its steps come as their sound is due, as in the window).
    #[test]
    fn no_device_at_the_start_keeps_nothing_and_plays_once_there_is_one() {
        within(300, || {
            let heard = run(40.0, f64::INFINITY, &|t| t >= 30.0, f64::INFINITY, true, false, 0.0);
            assert_eq!(heard.most_waiting, 0, "steps waited on the caller's side");
            assert!(heard.most_behind < 4 * 802, "the renderer stood {} samples behind the game's steps", heard.most_behind);
            assert!(heard.blocks.iter().all(|(t, _)| *t >= 30.0), "heard before there was an output");
            assert!(heard.loudest(30.5, 0) > 0.1 && heard.loudest(30.5, 1) > 0.1, "the note and the line are heard once there is an output");
            let ahead = heard.line_ahead();
            assert!(ahead.abs() < in_step(), "the line is {ahead:.3} s from the game");
        });
    }

    /// Sound: Original's samples as a step makes them (44,100 a second): a tone on the right, nothing on the left; and the
    /// game's samples made by the end of frame `f`.
    fn tone_out(n: u64) -> [i16; 2] {
        [0, (8_000.0 * (std::f64::consts::TAU * 440.0 * n as f64 / 44_100.0).sin()).round() as i16]
    }

    fn made_by(f: u64) -> u64 {
        (f as u128 * 16_717_562u128 * 44_100u128).div_ceil(1_000_000_000) as u64
    }

    fn original_step(f: u64) -> Option<Vec<[i16; 2]>> {
        Some((made_by(f)..made_by(f + 1)).map(tone_out).collect())
    }

    /// The finding (S16): the keeper's report of Original (a gap when seen, the counts half a minute in and every ten
    /// minutes) took the player's lock while a device played, and the device's thread, which never waits for it, gave a
    /// block of silence when the two met (Clear's renderer a block behind the game from then on). Now the keeper says
    /// them from the counts the player publishes: with the player's lock held all along (as the device's thread holds it
    /// through a block), the keeper's look and report still end, and say the gap the device just played.
    #[test]
    fn the_keeper_reports_without_the_players_lock() {
        within(60, || {
            let (mut device, player) = parts(RATE, 2, GAME_FRAME, Duration::ZERO, Arc::new(Feed::default()), Arc::new(AtomicBool::new(false)));
            let base = Instant::now();
            let mut keeper = Keeper::<u32>::new(player.clone(), device.counters.clone(), base);
            keeper.stream = Some(0);
            // A second of play with Original, the device in step; then the game's steps stop: a gap.
            let mixer = Mixer::new(GAME_FRAME);
            let mut buffer = vec![0.0f32; 2 * BLOCK];
            let (frame, block) = (GAME_FRAME.as_secs_f64(), BLOCK as f64 / f64::from(RATE));
            let mut blocks = 0u64;
            for f in 0..60u64 {
                device.send(mixer.end_step(), mixer.samples(), mixer.streams(), original_step(f));
                while (blocks as f64) * block < (f + 1) as f64 * frame {
                    lock(&player).block(&mut buffer, 2);
                    blocks += 1;
                }
            }
            for _ in 0..20 {
                lock(&player).block(&mut buffer, 2);
            }
            assert_eq!(lock(&player).live.counts().gaps, 1, "a gap");
            let held = lock(&player);
            let (said, heard) = mpsc::channel();
            let looking = std::thread::spawn(move || {
                let now = base + Duration::from_secs(31);
                keeper.look(now, &mut |_| Err("no output".into()));
                let _ = said.send(keeper.report(now));
            });
            let lines = heard.recv_timeout(Duration::from_secs(10)).expect("the keeper waited for the player's lock while a device played");
            drop(held);
            looking.join().expect("the keeper");
            assert!(lines.iter().any(|l| l.contains("a gap (1 so far)")), "{lines:?}");
            assert!(lines.iter().any(|l| l.contains("samples taken, 1 gaps")), "{lines:?}");
        });
    }

    /// The findings (S9, S11): the added menus' own sounds with Sound: Original while the pause holds the game's sound
    /// at nothing. Before, the device played Original's samples alone and the menu's sound was lost. Now Clear's own
    /// voices come in after Original's samples at their own level: in each block wholly Original's, the left (the menu's
    /// note, the app's own) sample for sample as Clear plays it, the right Original's tone.
    #[test]
    fn the_menus_own_sounds_play_over_original() {
        within(120, || {
            let play = |with_original: bool| -> (Vec<f32>, Vec<f32>) {
                let mixer = Mixer::new(GAME_FRAME);
                let note: Vec<i16> = (0..480).map(|n| (8_192.0 * (std::f64::consts::TAU * f64::from(n) / 48.0).sin()).round() as i16).collect();
                let note = mixer.samples().add(Pcm { samples: note, rate: RATE, loop_start: Some(0) });
                let (mut device, player) = parts(RATE, 2, GAME_FRAME, Duration::ZERO, Arc::new(Feed::default()), Arc::new(AtomicBool::new(false)));
                let (frame, block) = (GAME_FRAME.as_secs_f64(), BLOCK as f64 / f64::from(RATE));
                let (mut steps, mut blocks, mut out, mut mixes) = (0u64, 0u64, Vec::new(), Vec::new());
                let mut buffer = vec![0.0f32; 2 * BLOCK];
                while blocks < 300 {
                    if (steps as f64) * frame <= blocks as f64 * block {
                        if steps == 0 {
                            mixer.master_volume(0.0);
                            let spec = VoiceSpec { sample: note, loop_start: Some(0), rate: 1.0, left: 1.0, right: 0.0, envelope: held_note(), reverb: false };
                            let voice = mixer.play(spec, When(0));
                            mixer.own(voice, When(0));
                        }
                        let original = if with_original { original_step(steps) } else { None };
                        device.send(mixer.end_step(), mixer.samples(), mixer.streams(), original);
                        steps += 1;
                    } else {
                        let mut p = lock(&player);
                        p.block(&mut buffer, 2);
                        mixes.push(p.mix);
                        out.extend_from_slice(&buffer);
                        blocks += 1;
                    }
                }
                (out, mixes)
            };
            let (clear, _) = play(false);
            assert!(clear.iter().step_by(2).any(|&l| l.abs() > 0.1), "the menu's sound in Clear");
            assert!(clear.iter().skip(1).step_by(2).all(|&r| r == 0.0), "the game's volume at nothing");
            let (heard, mixes) = play(true);
            let full: Vec<usize> = (1..mixes.len()).filter(|&b| mixes[b - 1] == 1.0 && mixes[b] == 1.0).collect();
            assert!(full.len() > 100, "Original played");
            for b in full {
                let (h, c) = (&heard[2 * b * BLOCK..2 * (b + 1) * BLOCK], &clear[2 * b * BLOCK..2 * (b + 1) * BLOCK]);
                assert!(h.iter().step_by(2).eq(c.iter().step_by(2)), "the menu's sound at its own level in Original's block {b}");
                assert!(h.iter().skip(1).step_by(2).any(|&r| r.abs() > 0.1), "Original's tone in block {b}");
            }
        });
    }

    /// The finding (S28): leaving the game with Sound: Original. The game's steps stop with its window off the screen and
    /// the sound stands still (the hold); then the screen's clock calls six more times as the game slides away, a step
    /// each. Before, Original played those steps (a burst of the game's sound after it had faded). Now Original stands
    /// still with the hold, as Clear does: nothing heard until the game is on the screen again, then Original again.
    #[test]
    fn original_stands_still_with_the_game() {
        within(120, || {
            let off = Arc::new(AtomicBool::new(false));
            let (mut device, player) = parts(RATE, 2, GAME_FRAME, Duration::ZERO, Arc::new(Feed::default()), off.clone());
            let mixer = Mixer::new(GAME_FRAME);
            let frame = GAME_FRAME.as_secs_f64();
            // In play for 2 s; away from 2 s (the window off the screen, no step); the six late calls from 2.6 s; on the
            // screen again at 3.5 s, stepping.
            let mut times: Vec<f64> = (0..120).map(|f| f as f64 * frame).collect();
            times.extend((0..6).map(|k| 2.6 + k as f64 * frame));
            times.extend((0..90).map(|k| 3.5 + k as f64 * frame));
            let (mut steps, mut blocks, mut heard) = (0usize, 0u64, Vec::new());
            let mut buffer = vec![0.0f32; 2 * BLOCK];
            loop {
                let t = blocks as f64 * BLOCK as f64 / f64::from(RATE);
                if t >= 5.0 {
                    break;
                }
                off.store((2.0..3.5).contains(&t), Ordering::Relaxed);
                while steps < times.len() && times[steps] <= t {
                    device.send(mixer.end_step(), mixer.samples(), mixer.streams(), original_step(steps as u64));
                    steps += 1;
                }
                lock(&player).block(&mut buffer, 2);
                heard.push((t, buffer.iter().fold(0.0f32, |m, s| m.max(s.abs()))));
                blocks += 1;
            }
            let loudest = |a: f64, b: f64| heard.iter().filter(|(t, _)| (a..b).contains(t)).map(|h| h.1).fold(0.0f32, f32::max);
            assert!(loudest(1.0, 2.0) > 0.1, "Original in play");
            assert_eq!(loudest(2.55, 3.5), 0.0, "Original heard as the game slid away");
            assert!(loudest(4.0, 5.0) > 0.1, "Original with the game again");
        });
    }

    /// The usual run is untouched: the device's blocks are the renderer's sound, sample for sample, as the offline
    /// render of the same steps gives it (the replay's sound files).
    #[test]
    fn the_device_plays_the_renderers_sound() {
        within(120, || {
            let heard = run(3.0, f64::INFINITY, &|_| true, 1.5, true, true, 2.0);
            let played: Vec<f32> = heard.blocks.iter().flat_map(|(_, s)| s.iter().copied()).collect();
            let offline = render_offline(RATE, GAME_FRAME, heard.mixer.samples(), heard.mixer.streams(), heard.steps.clone(), Duration::ZERO);
            assert!(played.len() <= offline.len());
            assert!(played == offline[..played.len()], "the device's sound differs from the offline render");
        });
    }

    /// A change of the Sound row in play, on the device's own parts: Clear (a note on the left) before, Original's samples
    /// (a tone on the right, as a step makes them at 44,100) from step 60, Clear again from 240, Original again from 400.
    /// Before the first change and once the cross back has ended, every block is Clear's own, sample for sample (a device
    /// that never saw Original); while Original plays, nothing of Clear is in it (the left silent); no step between two
    /// output samples larger than the sounds' own (no click); and what Original held is let go at the change back, so
    /// its second start plays only what came after it.
    #[test]
    fn the_sound_row_changes_cleanly() {
        within(120, || {
            let tone_out = |n: u64| -> [i16; 2] { [0, (8_000.0 * (std::f64::consts::TAU * 440.0 * n as f64 / 44_100.0).sin()).round() as i16] };
            let made_by = |f: u64| -> u64 { (f as u128 * 16_717_562u128 * 44_100u128).div_ceil(1_000_000_000) as u64 };
            let on = |step: u64| (60..240).contains(&step) || step >= 400;
            let play = |with_original: bool| -> (Vec<f32>, Vec<(usize, f32, f64, u64)>) {
                let mixer = Mixer::new(GAME_FRAME);
                let note: Vec<i16> = (0..480).map(|n| (8_192.0 * (std::f64::consts::TAU * f64::from(n) / 48.0).sin()).round() as i16).collect();
                let note = mixer.samples().add(Pcm { samples: note, rate: RATE, loop_start: Some(0) });
                let (mut device, player) = parts(RATE, 2, GAME_FRAME, Duration::ZERO, Arc::new(Feed::default()), Arc::new(AtomicBool::new(false)));
                let (frame, block) = (GAME_FRAME.as_secs_f64(), BLOCK as f64 / f64::from(RATE));
                let (mut steps, mut blocks, mut out, mut seen) = (0u64, 0u64, Vec::new(), Vec::new());
                let mut buffer = vec![0.0f32; 2 * BLOCK];
                while blocks < 1_000 {
                    if (steps as f64) * frame <= blocks as f64 * block {
                        if steps == 0 {
                            let envelope = held_note();
                            mixer.play(VoiceSpec { sample: note, loop_start: Some(0), rate: 1.0, left: 1.0, right: 0.0, envelope, reverb: false }, When(0));
                        }
                        let original = (with_original && on(steps)).then(|| (made_by(steps)..made_by(steps + 1)).map(tone_out).collect());
                        device.send(mixer.end_step(), mixer.samples(), mixer.streams(), original);
                        steps += 1;
                    } else {
                        let mut p = lock(&player);
                        let before = p.mix;
                        p.block(&mut buffer, 2);
                        // (The share at the block's end, and at its start: a block wholly one side's has both alike.)
                        seen.push((out.len() / 2, if before == p.mix { p.mix } else { 0.5 }, p.live.point(), p.live.written()));
                        out.extend_from_slice(&buffer);
                        blocks += 1;
                    }
                }
                (out, seen)
            };
            let (clear, _) = play(false);
            let (heard, seen) = play(true);
            // The steps' times: 60 at 1.0 s, 240 at 4.0 s, 400 at 6.7 s.
            let at = |step: u64| (step as f64 * GAME_FRAME.as_secs_f64() * f64::from(RATE)) as usize;
            assert_eq!(heard[..2 * at(60)], clear[..2 * at(60)], "Clear's own before the change");
            let full: Vec<_> = seen.iter().filter(|s| s.1 == 1.0).collect();
            assert!(!full.is_empty(), "Original played");
            for &&(from, ..) in &full {
                let left = &heard[2 * from..2 * (from + BLOCK)];
                assert!(left.iter().step_by(2).all(|&l| l == 0.0), "nothing of Clear in Original's block at {from}");
                assert!(left.iter().skip(1).step_by(2).any(|&r| r != 0.0), "Original's tone at {from}");
            }
            // Back to Clear: once the cross has ended, Clear's own, sample for sample; what Original held let go.
            let back = seen.iter().find(|s| s.0 > at(240) && s.1 == 0.0).expect("back on Clear").0;
            let again = at(400);
            assert_eq!(heard[2 * back..2 * again], clear[2 * back..2 * again], "Clear's own after the change back");
            assert!(seen.iter().filter(|s| s.0 >= back && s.0 < again).all(|s| s.2 == s.3 as f64), "nothing held");
            let largest = |s: &[f32]| s.chunks_exact(2).zip(s.chunks_exact(2).skip(1)).map(|(a, b)| (b[0] - a[0]).abs().max((b[1] - a[1]).abs())).fold(0.0f32, f32::max);
            // The note: 1,000 Hz at a quarter of full scale (a step of 0.033 at most); the tone 440 Hz at 0.24.
            assert!(largest(&heard) < 0.04, "no click: {}", largest(&heard));
            eprintln!("the Sound row: Clear's own before and after, Original's own between, the largest step {:.4} (Clear alone {:.4})", largest(&heard), largest(&clear));
        });
    }

}
