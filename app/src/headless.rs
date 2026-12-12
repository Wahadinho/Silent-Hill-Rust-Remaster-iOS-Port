// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The headless run: the game on the engine's loop with a steady fake screen clock, no window and no sound device.
//! The renderer draws every picture offscreen; every K-th is written as a PNG (the screen's own values, each exact:
//! a plain 8-bit picture, gpu::Output). The sound is rendered offline after the
//! run into `sound.wav`, and the counters into `counters.txt`. It ends on its own: after N game frames, or at its
//! deadline.
//!
//! Fixed numbers here, who decided them (all ours, for a check run; none reaches the game's rules):
//! - The fake screen: 60 refreshes a second, each picture shown one refresh after its callback (one frame of delay).
//!   The game's frames still come from the engine's game clock (59.8173 a second).
//! - The offline sound's rate, 48,000 a second: a common device's; the renderer works at any rate.
//! - The picture's default size, 960x720: the game's 4:3 at a size quick to read back.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine::controller::{Buttons, PadFrame};
use engine::pace::GAME_FRAME;
use engine::save_files::Saves;
use gpu::again::{Again, Way};
use gpu::{Gpu, Offscreen, PassTimes, Renderer};
use platform::{Callback, Controllers, Draw, Picture, Runner, Spread};

use crate::play::{Play, Shared2d, SoundOut, ms};

const SOUND_RATE: u32 = 48_000;
/// The sound rendered past the last step, so a note's tail is heard.
const SOUND_TAIL: Duration = Duration::from_millis(500);
/// The longest a run waits, after a picture, for the records that picture asked for itself (no load asked them: the
/// drawn check's LATE), so the next picture never depends on how fast the disk was.
const LOAD_WAIT: Duration = Duration::from_secs(30);

pub struct Options {
    pub data: PathBuf,
    pub out: PathBuf,
    pub frames: u64,
    pub every: u64,
    /// The first picture that may be written (earlier ones are drawn, not written).
    pub from: u64,
    /// The game frame from which the card's pass times are counted (earlier ones are not: a place's own cost).
    pub measure_from: u64,
    /// The game frames whose first picture is written (a check's moments); none: every `every`-th picture from `from`.
    pub at: Vec<u64>,
    pub deadline: Duration,
    pub pads: Option<PathBuf>,
    pub size: [u32; 2],
    /// The screen's refreshes a second the run is paced by (the window's display: 60 or 120).
    pub screen_hz: u32,
    /// The app folder for settings and saves (none: defaults, saves in memory only).
    pub app_dir: Option<PathBuf>,
    /// Where the named-state line is written each step (none: not written).
    pub named: Option<PathBuf>,
    /// Where the controller feel's record is written (`feel.txt`, `controller.wav`; feel.rs `record`), none: not.
    pub feel_log: Option<PathBuf>,
    /// Where each sound the game keys on directly is noted (`play.rs` `write_sound_log`), none: not.
    pub sound_log: Option<PathBuf>,
    /// A trace of the sound (a check's: work/sound-exact/ours/FORMAT.txt): every command each step handed the mixer,
    /// on its game frame and its sample at 44,100 and at the output rate, then each action as the renderer applied it
    /// and each voice it let go; none: not written.
    pub sound_trace: Option<PathBuf>,
    /// The game started from the save of this number in this folder (read only: the saves copied into the run's
    /// memory, so the run never writes there).
    pub load_save: Option<(u32, PathBuf)>,
    /// A check's watch of what each picture drew, written here (watch.rs; none: no check, the run as it always is),
    /// and where its pictures of undecided places are kept (none: not kept).
    pub watch: Option<PathBuf>,
    pub watch_pictures: Option<PathBuf>,
    /// HDR drawn as on a screen with this much room above white now and at the most (the settings' profile and HDR PEAK,
    /// engine::hdr):
    /// the pictures are then 16-bit floating point in light, each written raw (`.f16`, RGBA half floats, row by row)
    /// beside a PNG of it cut at white. None: today's 8-bit pictures.
    pub hdr: Option<(f32, f32)>,
    /// The window's X note on (Continue after a load, hold X to skip), for a check of it; a replay has it off.
    pub x_note: bool,
    /// The window's readout laid over each picture with numbers given, not read (readout.rs `still`), to look at it;
    /// none: a replay's pictures, as always.
    pub readout: Option<engine::window::Readout>,
    pub readout_side: engine::window::Side,
    /// A check of the pictures left undrawn (the one last drawn again: gpu `Renderer::repeats`): each is drawn after
    /// all and compared with the picture before it, byte for byte; those that differ are counted and named.
    pub check_again: bool,
}

pub fn run(o: &Options) -> Result<(), String> {
    let started = Instant::now();
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;
    let (settings, mut saves) = match &o.app_dir {
        Some(dir) => (crate::inside::settings(&dir.join("settings.txt")), Saves::open(&dir.join("saves"))),
        None => (crate::inside::settings(&o.out.join("settings.txt")), Saves::none()),
    };
    if let Some((number, folder)) = &o.load_save {
        saves = saves_in_memory(folder)?;
        if !saves.list().iter().any(|s| s.number == *number) {
            return Err(format!("--load-save: no save {number} in {}", folder.display()));
        }
    }
    // The fire's flames as the window's, from the same settings (Black Level: the game's, `Play::new`).
    let flames = gpu::Flames::from_settings(&settings);
    let looks = engine::looks::Looks::from_settings(&settings);
    let hdr_on = o.hdr.and_then(|(now, most)| {
        let h = engine::hdr::Hdr::from_settings(&settings);
        let black_level = engine::black_level::BlackLevel::from_settings(&settings).on;
        let look = engine::hdr::Looks::from_settings(&settings).of(h.profile).cloned();
        look.filter(|_| h.in_use(black_level)).map(|look| gpu::hdr::HdrOn { headroom: h.headroom(now, most), look: look.for_screen(now, most, h.peak) })
    });
    // (HDR followed from picture to picture as the window does: given again only when the game asks for another.)
    let run_hdr = o.hdr.map(|(now, most)| {
        let mut run = RunHdr { now, most, looks: engine::hdr::Looks::from_settings(&settings), shown: None };
        run.shown = run.wanted(engine::hdr::Hdr::from_settings(&settings), engine::black_level::BlackLevel::from_settings(&settings).on);
        run
    });
    let mut feel = o.feel_log.as_ref().map(|_| {
        let tuning = platform::controllers::RumbleTuning::from_settings(&settings).unwrap_or_default();
        // The app's own copy of the feel as he plays it when it carries one (inside.rs), never SH Studio's.
        let carried = crate::inside::file("feel-playing.txt").and_then(|f| crate::live::read_feel(&f));
        (crate::feel::Steps::new(crate::feel::Feel::from_studio(carried.as_deref(), &settings)), Vec::new(), tuning)
    });
    let mut play = Play::new(&o.data, settings, saves, SoundOut::Offline(Vec::new()))?;
    // A check of the window's sound path (SH_SOUND_STANDIN=<folder>): each step also handed to the sound device's own
    // parts with a stand-in for the device (nothing opened, nothing heard), its blocks asked for on the run's clock.
    let mut stand_in = std::env::var_os("SH_SOUND_STANDIN").map(|dir| {
        let run = StandInRun::new(PathBuf::from(dir));
        let (device, stand) = engine_sound::device::Device::stand_in(run.rate, GAME_FRAME, STANDIN_RESERVE);
        play.stand_in = Some(device);
        StandInRun { stand: Some(stand), ..run }
    });
    play.wear_designs(&o.app_dir.as_ref().unwrap_or(&o.out).join("on-harry"));
    play.x_note.on = o.x_note;
    // Clear Maps' finer pictures when a run asks for them (SH_MAPS_FINISHED) or the app carries them (inside.rs), each
    // read at once: a check run never reads SH Studio's.
    if let Some(dir) = std::env::var_os("SH_MAPS_FINISHED").map(PathBuf::from).or_else(|| crate::inside::file("maps")) {
        play.follow_clear_maps(dir, true);
    }
    // A run asked for HDR is on a screen that can show it, so the Brightness screen has its HDR rows (as the window's).
    if o.hdr.is_some() {
        play.two.borrow_mut().hdr_screen = true;
    }
    if let Some((number, _)) = &o.load_save {
        play.start_from_save(*number);
    }
    if let Some(path) = &o.named {
        play.write_named(path)?;
    }
    if let Some(path) = &o.sound_log {
        play.write_sound_log(path)?;
    }
    let mut controllers = Recorded::new(o.pads.as_deref(), play.frames_run.clone())?;
    let gpu = Gpu::headless().map_err(|e| e.to_string())?;
    let card = gpu.name.clone();
    let mut draw = Offline::new(gpu, &o.data, play.two.clone(), play.frames_run.clone(), o);
    draw.renderer.set_flames(flames);
    #[cfg(target_os = "macos")]
    if let Some(level) = o.readout {
        let (pictures, kept) = crate::readout::example();
        // (Beside the picture as the run's settings lay it at its start; no bar there: none, never over the picture.)
        let beside = gpu::picture::columns(&play.two.borrow().picture, o.size, None);
        let strip = crate::readout::still(level, o.readout_side, o.size, 2.0, beside, pictures, &kept, &draw.renderer.gpu().device);
        draw.renderer.set_readout(strip);
    }
    draw.renderer.set_hdr(hdr_on);
    draw.hdr = run_hdr;
    draw.looks_file = looks;
    // Every mix of settings the menus reach read, and asked at once (EVERY_MIX set: the pack step's and a check's;
    // without it the run is step for step as it always is).
    draw.every_mix = EveryMix::wanted(o, engine::hdr::Looks::from_settings(play.settings()), started + o.deadline);
    // The drawing reads what it draws of every file the game reads, as in the window.
    if let Some(reader) = draw.renderer.resources.reader() {
        play.draw_with(Box::new(reader));
    }
    // The farther drawing's own reads waited for at each step boundary, so each picture is the same every run.
    play.wait_for_drawn();
    draw.waited = Some(play.keep_waits());
    if let Some(file) = &o.watch {
        draw.watch = Some(crate::watch::Watch::new(file, o.watch_pictures.as_deref(), &mut draw.renderer)?);
    }
    // What the pictures say of the place the game asks about.
    play.read_sight(draw.renderer.sight());

    // The controller feel's record: what the controllers are handed each step (the app's settings' feel).
    let mut runner = Runner::new();
    let beat = Duration::from_secs(1) / o.screen_hz.max(1);
    let deadline = started + o.deadline;
    let mut ended_by = "frames";
    let mut callback = 0u32;
    let mut fc_last = u64::MAX;
    while runner.counters().game_frames < o.frames {
        if Instant::now() >= deadline {
            ended_by = "deadline";
            break;
        }
        let now = beat * callback;
        match &mut feel {
            Some((steps, hands, _)) => {
                let mut recording = Recording { play: &mut play, steps, hands };
                runner.frame(Callback { now, show_at: now + beat }, &mut controllers, &mut recording, &mut draw);
            }
            None => {
                runner.frame(Callback { now, show_at: now + beat }, &mut controllers, &mut play, &mut draw);
            }
        }
        if let Some(e) = draw.error.take().or_else(|| draw.watch.as_mut().and_then(|w| w.error.take())) {
            return Err(e);
        }
        if let Some(s) = &mut stand_in {
            s.play_to((now + beat).as_secs_f64());
        }
        callback += 1;
        // fit-cost (measuring only): the game frame and the clock, every 10 frames.
        if (runner.counters().game_frames % 10 == 0 || runner.counters().game_frames == 1) && runner.counters().game_frames != fc_last {
            fc_last = runner.counters().game_frames;
            eprintln!("[fc-frame] {} at={:.3}", fc_last, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0));
        }
    }
    if let Some(watch) = &mut draw.watch {
        watch.end()?;
    }
    let run_time = started.elapsed();
    // Sound: Original's own samples (44,100, 16-bit, left then right) and, with SH_ORIGINAL_NOTES, what it said.
    {
        let (notes, samples, (ticks, lost)) = play.original_out();
        if !samples.is_empty() {
            let bytes: Vec<u8> = samples.iter().flat_map(|p| [p[0].to_le_bytes(), p[1].to_le_bytes()]).flatten().collect();
            std::fs::write(o.out.join("sound-original.raw"), bytes).map_err(|e| format!("sound-original.raw: {e}"))?;
            eprintln!("[original] samples {} ticks {ticks} lost {lost}", samples.len());
        }
        if let Some(path) = std::env::var_os("SH_ORIGINAL_NOTES") {
            let mut text = String::new();
            for line in notes {
                text.push_str(&line);
                text.push('\n');
            }
            std::fs::write(&path, text).map_err(|e| format!("the Original notes: {e}"))?;
        }
    }
    if let Some(s) = &mut stand_in {
        s.end(runner.counters().game_frames)?;
    }
    play.end_named()?;
    play.end_sound_log()?;

    let sound_started = Instant::now();
    let SoundOut::Offline(steps) = std::mem::replace(&mut play.sound, SoundOut::Offline(Vec::new())) else {
        unreachable!("the headless run keeps its sound offline")
    };
    if let (Some(dir), Some((_, hands, tuning))) = (&o.feel_log, &feel) {
        crate::feel::record::write(dir, hands, &steps, &play, *tuning)?;
    }
    let mixer = play.mixer();
    let trace_out = match &o.sound_trace {
        Some(path) => Some((path, sound_trace_commands(&steps))),
        None => None,
    };
    let (samples, renderer_trace) =
        engine_sound::render_offline_traced(SOUND_RATE, GAME_FRAME, mixer.samples(), mixer.streams(), steps, SOUND_TAIL, trace_out.is_some());
    if let Some((path, mut lines)) = trace_out {
        // The renderer's lines (`R S48 words`, `R S48 end voice=V`) on the 44,100 clock as well, then every line
        // in the order of its stamp (a stable sort: one stamp's lines keep their order).
        for line in renderer_trace {
            let mut parts = line.splitn(3, ' ');
            let (_, at, words) = (parts.next(), parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0), parts.next().unwrap_or(""));
            let s44 = (u128::from(at) * 44_100 + u128::from(SOUND_RATE) / 2) / u128::from(SOUND_RATE);
            let (kind, words) = match words.strip_prefix("end ") {
                Some(rest) => ("E", rest),
                None => ("P", words),
            };
            lines.push((s44 as u64, format!("{s44} {kind} {at} {words}")));
        }
        lines.sort_by_key(|(s, _)| *s);
        let mut text = String::from("# Our sound trace (trace version 1): work/sound-exact/ours/FORMAT.txt\n");
        for (_, line) in lines {
            text.push_str(&line);
            text.push('\n');
        }
        std::fs::write(path, text).map_err(|e| format!("the sound trace {}: {e}", path.display()))?;
    }
    let loudest = samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let wav = engine_sound::Wav { rate: SOUND_RATE, channels: 2, samples };
    let sound_seconds = wav.frames() as f64 / f64::from(SOUND_RATE);
    wav.write(&o.out.join("sound.wav"))?;
    let sound_time = sound_started.elapsed();

    let counters = counters_text(&runner, &play, &draw, &card, ended_by, run_time, sound_time, sound_seconds, loudest);
    std::fs::write(o.out.join("counters.txt"), &counters).map_err(|e| format!("counters.txt: {e}"))?;
    eprint!("{counters}");
    Ok(())
}

/// The game's steps with the controller feel's hand recorded after each one (`--feel-log`).
struct Recording<'a> {
    play: &'a mut Play,
    steps: &'a mut crate::feel::Steps,
    hands: &'a mut Vec<platform::controllers::feel::Hand>,
}

impl platform::Game for Recording<'_> {
    fn step(&mut self, frame: platform::GameFrame<'_>) -> platform::Stepped {
        let stepped = self.play.step(frame);
        let mut hand = platform::controllers::feel::Hand::default();
        self.steps.after_step(self.play, &mut hand);
        self.hands.push(hand);
        stepped
    }
}

/// The saves in `folder` (read once, nothing written there) as a saves service in memory: the game sees them as its
/// list from its first step, and a save it writes stays in memory.
fn saves_in_memory(folder: &Path) -> Result<Saves, String> {
    let mut on_disk = Saves::open(folder);
    on_disk.settle();
    if !on_disk.read_done() {
        return Err(format!("{}: the saves were not read", folder.display()));
    }
    let mut saves = Saves::none();
    for s in on_disk.list() {
        saves.write(s.number, s.bytes.clone());
    }
    saves.settle();
    Ok(saves)
}

/// The drawing offscreen: every picture drawn, every K-th read back and written as a PNG.
struct Offline {
    renderer: Renderer,
    out: Offscreen,
    two: Shared2d,
    every: u64,
    from: u64,
    measure_from: u64,
    /// The game frames still to be written (`Options::at`), and whether the run was given any.
    at: Vec<u64>,
    listed: bool,
    dir: PathBuf,
    pictures: u64,
    /// The pictures left undrawn (the one last drawn again).
    again: u64,
    /// The check of them (`Options::check_again`), and how many differed drawn after all.
    check_again: bool,
    again_differ: u64,
    /// The picture held to be shown again (gpu::again), and from `measure_from` on: the refreshes, those whose
    /// picture was the last one again, those shown from the held picture, those drawn.
    shown_again: Again,
    measured: [u64; 4],
    /// The card's ms of the refreshes shown from the held picture (from `measure_from` on), and how many.
    again_ms: (f64, u64),
    written: Vec<String>,
    /// A picture due but held: something first asked for on its frame was left out.
    held: bool,
    /// The processor's time to hand a picture to the card (the read-back left out).
    draw: Spread,
    /// The same, for the pictures that drew the 3D scene.
    draw_3d: Spread,
    /// The processor's time to ask a step's scene what the step asked of it (`Renderer::ask`), where it asked; the
    /// draws each question made, added up, and the most.
    ask: Spread,
    ask_draws: (u64, u32),
    gpu: GpuTimes,
    /// The pass times of the pictures that drew the 3D scene.
    gpu_3d: GpuTimes,
    fogged_out: u64,
    left_out: u64,
    most_draws: u32,
    error: Option<String>,
    /// The game frames run when the picture is drawn (for the PNG's name).
    frames_run: std::rc::Rc<std::cell::Cell<u64>>,
    /// A check's watch (none: no check).
    watch: Option<crate::watch::Watch>,
    /// The game's steps' waits for the drawing's records (play.rs `keep_waits`), taken at each picture; how many, and
    /// the longest.
    waited: Option<std::rc::Rc<std::cell::RefCell<Vec<crate::play::Waited>>>>,
    waits: u64,
    longest_wait: Duration,
    /// The settings file's looks (the lighting's and the grounding's numbers, a place's own) and the Lighting and
    /// Grounding rows given to the renderer with them: the game's own rule, as the window's (none: not yet).
    looks_file: engine::looks::Looks,
    game_looks: Option<(bool, engine::looks::LightWay, Option<engine::looks::GroundWay>)>,
    /// The Brightness screen's small pictures (previews.rs), waited for as every record is.
    previews: crate::previews::Previews,
    /// Every mix of settings asked at once (`EveryMix`; none: not asked for, or done).
    every_mix: Option<EveryMix>,
    /// HDR as the window draws it, on the screen `--hdr` gives (none: a run without HDR).
    hdr: Option<RunHdr>,
}

/// HDR followed as the window follows it (window.rs `WindowHdr::before_picture`), on a screen whose room above white
/// the run fixes (`--hdr`: now, most): the profiles' looks read at the start, and what the renderer was last given (the
/// profile, the room taken, the strengths' power). Given again only when the game's HDR or Black Level asks for
/// another (the Brightness screen's HDR, HDR PEAK, AUTO ADJUST, BLACK LEVEL and Default), never each picture; the
/// start is given as the run begins (`run`).
struct RunHdr {
    now: f32,
    most: f32,
    looks: engine::hdr::Looks,
    shown: Option<(engine::hdr::Profile, f32, f32)>,
}

impl RunHdr {
    /// What the window draws with the game's HDR `hdr` and Black Level (`black_level` on): none while HDR is not in use.
    fn wanted(&self, hdr: engine::hdr::Hdr, black_level: bool) -> Option<(engine::hdr::Profile, f32, f32)> {
        hdr.in_use(black_level).then(|| (hdr.profile, hdr.headroom(self.now, self.most), engine::hdr::strengths_power(self.now, self.most, hdr.peak)))
    }

    /// Before a picture: the renderer given HDR's look again when the game asks for another than it was last given.
    fn before_picture(&mut self, renderer: &mut Renderer, hdr: engine::hdr::Hdr, black_level: bool) {
        let wanted = self.wanted(hdr, black_level);
        if wanted == self.shown {
            return;
        }
        let (now, most) = (self.now, self.most);
        renderer.set_hdr(wanted.and_then(|(profile, headroom, _)| self.looks.of(profile).map(|look| gpu::hdr::HdrOn { headroom, look: look.for_screen(now, most, hdr.peak) })));
        eprintln!("[headless] HDR {}", if wanted.is_some() { format!("{} at HDR PEAK {}", hdr.profile.word(), hdr.peak) } else { "not in use".into() });
        self.shown = wanted;
    }
}

/// EVERY_MIX (the pack step's, and a check's; unset: none, the run as it always is): every mix of settings the menus
/// reach from the run's settings (window.rs `Mixes`: the Graphics page's rows in any combination, Black Level and Lit
/// Places on and off, each HDR profile), read once the run's first picture has asked its own programs, as the window's
/// pictures ask them: the window's format, the run's `--size`, HDR's room as `--hdr` gives it (without `--hdr`: a
/// screen with no room above white).
/// - `EVERY_MIX=make`: every set of programs asked at once and waited for (to the run's deadline at most), then let
///   go; one line when every program is made: "[every-mix] every program made: ...".
/// - `EVERY_MIX=list` (with SH_PROGRAMS=dump:DIR, the pack step): every set of programs asked, so each program's text
///   is listed as its set is weighed, nothing of it compiled (gpu::programs); one line "[every-mix] every program text
///   listed: ...", and the run ends there.
/// - `EVERY_MIX=count`: counted only ("[every-mix] N mixes looked at, ..."), nothing made.
/// - `EVERY_MIX=check`: counted, and every mix walked whole beside it (game `every_reachable`, each picture with
///   Black Level and Lit Places on and off and each HDR profile: over twenty million, a minute or two): the sets the
///   app's walk missed. Nothing made.
struct EveryMix {
    way: EveryMixWay,
    hdr_looks: engine::hdr::Looks,
    room: Option<(f32, f32)>,
    deadline: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EveryMixWay {
    Make,
    Count,
    Check,
    List,
}

impl EveryMix {
    fn wanted(o: &Options, hdr_looks: engine::hdr::Looks, deadline: Instant) -> Option<EveryMix> {
        let way = match std::env::var("EVERY_MIX").ok()?.as_str() {
            "make" => EveryMixWay::Make,
            "count" => EveryMixWay::Count,
            "check" => EveryMixWay::Check,
            "list" => EveryMixWay::List,
            other => {
                eprintln!("[every-mix] EVERY_MIX={other}: not make, count, check or list; left out");
                return None;
            }
        };
        Some(EveryMix { way, hdr_looks, room: o.hdr, deadline })
    }

    /// Every mix from the settings `now` (on a screen whose 4:3 is `lines` tall, pictures of `size`) read, and by
    /// `way` made, counted or checked.
    fn ask(self, renderer: &mut Renderer, now: crate::window::Mix, lines: u32, size: [u32; 2], looks_file: &engine::looks::Looks) {
        let format = crate::window::WINDOW_FORMAT;
        let hdr = self.room.map(|(now, most)| (&self.hdr_looks, now, most));
        let started = Instant::now();
        let mut mixes = crate::window::Mixes::from(now, lines);
        let mut every = Vec::new();
        while !mixes.done() {
            every.extend(mixes.on(usize::MAX, hdr, looks_file, |s| renderer.sets_of(s, size, format)));
        }
        eprintln!(
            "[every-mix] {} mixes looked at, {} distinct sets of programs, first asked by {} mixes ({}x{}, {}; read in {:.2} s)",
            mixes.looked,
            mixes.distinct(),
            every.len(),
            size[0],
            size[1],
            self.room.map_or("a screen with no room above white".to_string(), |(now, most)| format!("HDR's room {now} now, {most} at the most")),
            started.elapsed().as_secs_f64()
        );
        match self.way {
            EveryMixWay::Count => {}
            EveryMixWay::List => {
                let since = Instant::now();
                let asked = renderer.prepare_also(&every, size, format, false, |_| false);
                // The Brightness screen's small pictures are laid by a pipeline of their own (gpu::lay, previews.rs),
                // made only once that screen shows, so no mix asks it: listed here too, for both kinds of output it
                // lays on (the window's, in light, and a headless run's 8-bit one).
                let mut lay = gpu::lay::Lay::new(renderer.gpu());
                for laid_on in [format, wgpu::TextureFormat::Rgba8Unorm] {
                    lay.make(renderer.gpu(), laid_on);
                }
                eprintln!(
                    "[every-mix] every program text listed: {} distinct sets of programs ({asked} asked besides the run's own) and the small pictures' laying, in {:.1} s",
                    mixes.distinct(),
                    since.elapsed().as_secs_f64()
                );
                std::process::exit(0);
            }
            EveryMixWay::Check => {
                let started = Instant::now();
                let pictures = game::screens::every_reachable(&now.0, lines);
                let (b, h) = (now.1, now.2);
                let mut profiles = vec![h.profile];
                while profiles.len() < 8 && profiles[profiles.len() - 1].stepped(1) != h.profile {
                    profiles.push(profiles[profiles.len() - 1].stepped(1));
                }
                let mut whole = std::collections::HashSet::new();
                let mut n = 0u64;
                for &p in &pictures {
                    for on in [true, false] {
                        for lit_places in [true, false] {
                            for &profile in &profiles {
                                let mix = (p, gpu::BlackLevel { on, lit_places, ..b }, engine::hdr::Hdr { profile, ..h });
                                n += 1;
                                whole.extend(renderer.sets_of(&crate::window::settings_of(String::new(), mix, hdr, looks_file), size, format));
                            }
                        }
                    }
                }
                let missed = whole.iter().filter(|&&s| !mixes.met(s)).count();
                eprintln!(
                    "[every-mix] check: every mix walked whole: {n} mixes ({} pictures of the Graphics page), {} distinct sets of programs; the app's walk missed {missed} (in {:.1} s)",
                    pictures.len(),
                    whole.len(),
                    started.elapsed().as_secs_f64()
                );
            }
            EveryMixWay::Make => {
                let asked = renderer.prepare_also(&every, size, format, false, |_| false);
                let since = Instant::now();
                let (mut made, mut all) = (0, 0);
                let in_time = loop {
                    if let Some((m, a, _)) = renderer.preparing() {
                        (made, all) = (m, a);
                    }
                    if !renderer.making() {
                        break true;
                    }
                    if Instant::now() >= self.deadline {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                };
                if in_time {
                    eprintln!(
                        "[every-mix] every program made: {} distinct sets of programs ({asked} asked besides the run's own), {all} programs, in {:.1} s",
                        mixes.distinct(),
                        since.elapsed().as_secs_f64()
                    );
                } else {
                    eprintln!("[every-mix] NOT every program made by the run's deadline: {made} of {all} programs after {:.1} s", since.elapsed().as_secs_f64());
                }
            }
        }
    }
}

impl Offline {
    fn new(gpu: Gpu, data: &Path, two: Shared2d, frames_run: std::rc::Rc<std::cell::Cell<u64>>, o: &Options) -> Offline {
        // A plain 8-bit picture: the screen's values as they are, with no encoding of the card's in between (with HDR,
        // 16-bit floating point in light, as the window's).
        let format = if o.hdr.is_some() { wgpu::TextureFormat::Rgba16Float } else { wgpu::TextureFormat::Rgba8Unorm };
        let out = Offscreen::new(&gpu, o.size[0], o.size[1], format);
        let mut shown_again = Again::new(&gpu, format);
        shown_again.time(&gpu);
        let mut renderer = Renderer::new(gpu, Some(data));
        // The card's pass times, for the counters.
        renderer.time_passes();
        // (Measuring: SH_ASIDE set, the window's rule: the looks' and fitted pipelines made aside, never waited for.)
        if std::env::var_os("SH_ASIDE").is_some() {
            renderer.set_looks_aside(true);
        }
        Offline {
            renderer,
            out,
            two,
            every: o.every.max(1),
            from: o.from,
            measure_from: o.measure_from,
            at: o.at.clone(),
            listed: !o.at.is_empty(),
            dir: o.out.clone(),
            pictures: 0,
            again: 0,
            check_again: o.check_again,
            again_differ: 0,
            shown_again,
            measured: [0; 4],
            again_ms: (0.0, 0),
            written: Vec::new(),
            held: false,
            draw: Spread::default(),
            draw_3d: Spread::default(),
            ask: Spread::default(),
            ask_draws: (0, 0),
            gpu: GpuTimes::default(),
            gpu_3d: GpuTimes::default(),
            fogged_out: 0,
            left_out: 0,
            most_draws: 0,
            error: None,
            frames_run,
            watch: None,
            waited: None,
            waits: 0,
            longest_wait: Duration::ZERO,
            looks_file: engine::looks::Looks::default(),
            game_looks: None,
            previews: crate::previews::Previews::new(data, Some(LOAD_WAIT), false),
            every_mix: None,
            hdr: None,
        }
    }
}

impl Draw for Offline {
    /// What the step asked of its picture, asked of the step's own scene (of the game's own screen pixel, whatever the
    /// pictures' size), the records it named waited for as the pictures wait for them.
    fn handed_over(&mut self, frame: &engine::scene::Frame) {
        let started = Instant::now();
        self.renderer.ask_with_records(frame, LOAD_WAIT);
        if frame.sight.is_some() && self.frames_run.get() >= self.measure_from {
            self.ask.add(started.elapsed());
            let n = self.renderer.asked_draws();
            self.ask_draws = (self.ask_draws.0 + u64::from(n), self.ask_draws.1.max(n));
        }
    }

    fn draw(&mut self, picture: Picture<'_>) {
        let waited: Vec<crate::play::Waited> = self.waited.as_ref().map(|w| std::mem::take(&mut *w.borrow_mut())).unwrap_or_default();
        for w in &waited {
            self.waits += 1;
            self.longest_wait = self.longest_wait.max(w.took);
        }
        if let Some(watch) = &mut self.watch {
            watch.waited(&waited, self.pictures);
        }
        let started = Instant::now();
        let uploads;
        let again;
        {
            let mut two = self.two.borrow_mut();
            self.renderer.sync_textures(&mut two.textures);
            self.renderer.set_brightness_level(two.brightness_level);
            self.renderer.set_black_level(two.black_level);
            self.renderer.set_picture(two.picture);
            if let Some(hdr) = &mut self.hdr {
                hdr.before_picture(&mut self.renderer, two.hdr, two.black_level.on);
            }
            // The Lighting row (Original | Per-pixel) and the Grounding row (Off | Original | Contact) as the Graphics page left them, the
            // game's looks alone (window.rs's rule).
            let rows = (two.picture.lighting, two.picture.light_way, two.picture.grounding.then_some(two.picture.ground_way));
            if self.game_looks != Some(rows) {
                self.game_looks = Some(rows);
                self.renderer.set_looks(self.looks_file.in_game(rows.0, rows.1, rows.2));
            }
            two.screen_lines = gpu::camera::fitted(self.out.width, self.out.height).height as u32;
            two.screen_size = [self.out.width, self.out.height];
            // (EVERY_MIX set: every mix of settings asked at once, once the first picture has asked its own programs.)
            if self.renderer.prepared_yet()
                && let Some(every_mix) = self.every_mix.take()
            {
                every_mix.ask(&mut self.renderer, (two.picture, two.black_level, two.hdr), two.screen_lines, [self.out.width, self.out.height], &self.looks_file);
            }
            let note = two.note;
            let overlay = two.note_draw.overlay(note, self.out.width, self.out.height);
            self.renderer.set_overlay(overlay);
            uploads = self.renderer.resources.uploads();
            // (The looks' grounding's yardstick, slow, traced only for a picture that may be written.)
            let frame = self.frames_run.get();
            let due = if self.listed { self.held || self.at.contains(&frame) } else { self.held || (self.pictures >= self.from && (self.pictures - self.from) % self.every == 0) };
            self.renderer.set_reference_due(due);
            // The window's rule (window.rs): the picture last drawn again is not drawn, and the output keeps it (a
            // check's watch draws every picture).
            again = self.watch.is_none() && self.renderer.repeats(picture.frames, picture.t, Some(&two.shown), [self.out.width, self.out.height], self.out.format);
            // Every refresh shows a picture, as the window's (window.rs, gpu::again): the output plays the drawable's
            // part, the picture again laid on it from the held picture.
            let way = self.shown_again.way(self.renderer.gpu(), again, [self.out.width, self.out.height]);
            let shown = matches!(way, Way::Shown);
            match way {
                Way::Shown => {
                    let before = self.check_again.then(|| self.out.read(self.renderer.gpu()));
                    self.shown_again.show(self.renderer.gpu(), &self.out.output());
                    if self.frames_run.get() >= self.measure_from
                        && let Some(ms) = self.shown_again.last_ms(self.renderer.gpu())
                    {
                        self.again_ms.0 += ms;
                        self.again_ms.1 += 1;
                    }
                    if let Some(before) = before {
                        // The check: the picture laid from the held one, and the picture drawn after all, each the
                        // one before, byte for byte.
                        let shown = self.out.read(self.renderer.gpu());
                        self.renderer.draw_coming(Some(&two.shown), &self.out.output());
                        let after = self.out.read(self.renderer.gpu());
                        for (what, bytes) in [("shown from the held picture", &shown), ("drawn after all", &after)] {
                            if &before != bytes {
                                self.again_differ += 1;
                                let n = before.iter().zip(bytes).filter(|(a, b)| a != b).count();
                                eprintln!("[headless] picture {} (game frame {}): the picture again, {what}, differs in {n} bytes", self.pictures, self.frames_run.get());
                            }
                        }
                    }
                }
                Way::Drawn => {
                    match &mut self.watch {
                        Some(watch) => watch.draw(&mut self.renderer, picture.frames, picture.t, &two.shown, &self.out, self.frames_run.get(), self.pictures),
                        None => self.renderer.draw_coming(Some(&two.shown), &self.out.output()),
                    }
                    self.previews.draw(&self.renderer, &two.shown, &self.out.output());
                }
                Way::Held(held) => {
                    let before = (again && self.check_again).then(|| self.out.read(self.renderer.gpu()));
                    let into = gpu::Output { view: &held, format: self.out.format, width: self.out.width, height: self.out.height };
                    self.renderer.draw_coming(Some(&two.shown), &into);
                    self.previews.draw(&self.renderer, &two.shown, &into);
                    self.shown_again.show(self.renderer.gpu(), &self.out.output());
                    if let Some(before) = before
                        && before != self.out.read(self.renderer.gpu())
                    {
                        self.again_differ += 1;
                        eprintln!("[headless] picture {} (game frame {}): the picture again, drawn into the held picture, differs", self.pictures, self.frames_run.get());
                    }
                }
            }
            if self.frames_run.get() >= self.measure_from {
                self.measured[0] += 1;
                self.measured[1] += u64::from(again);
                self.measured[2] += u64::from(shown);
                self.measured[3] += u64::from(!shown);
            }
        }
        self.again += u64::from(again);
        let took = started.elapsed();
        self.draw.add(took);
        let stats = self.renderer.stats();
        if stats.scene_draws > 0 {
            self.draw_3d.add(took);
        }
        self.left_out += u64::from(stats.left_out);
        self.fogged_out += u64::from(stats.fogged_out);
        self.most_draws = self.most_draws.max(stats.draws);
        // Every record this picture asked for itself (no load asked it: the drawn check's LATE) is in before the next is
        // drawn, so what a picture shows never depends on how fast the disk was (the game's frames and steps are not
        // touched). A picture due on a frame that left out something it first asked for is held to the next frame that
        // left nothing new out (a record the disc lacks, never coming, does not hold it).
        let all_in = self.renderer.resources.wait(LOAD_WAIT);
        let came = self.renderer.resources.uploads() > uploads;
        if !all_in && self.error.is_none() {
            eprintln!("[headless] picture {}: records still loading after {LOAD_WAIT:?}", self.pictures);
        }
        if self.listed {
            // A listed game frame's first picture.
            let frame = self.frames_run.get();
            let before = self.at.len();
            self.at.retain(|&f| f != frame);
            self.held |= self.at.len() < before;
        } else {
            self.held |= self.pictures >= self.from && (self.pictures - self.from) % self.every == 0;
        }
        if self.held && !(stats.left_out > 0 && came) {
            self.held = false;
            let name = format!("frame-{:06}.png", self.frames_run.get());
            let mut bytes = self.out.read(self.renderer.gpu());
            if self.out.format == wgpu::TextureFormat::Rgba16Float {
                let raw = self.dir.join(name.replace(".png", ".f16"));
                if let Err(e) = std::fs::write(&raw, &bytes) {
                    self.error = Some(format!("{}: {e}", raw.display()));
                }
                bytes = cut_at_white(&bytes);
            }
            let wrote = write_png(&self.dir.join(&name), self.out.width, self.out.height, &bytes);
            if let Err(e) = wrote {
                self.error = Some(e);
            }
            self.written.push(name);
            eprintln!("[headless] written at game frame {}: refreshes {} again {} shown from the held picture {}", self.frames_run.get(), self.pictures + 1, self.again, self.shown_again.shown);
        } else {
            // The card paced as a screen would: one picture at a time.
            self.renderer.gpu().wait();
        }
        if let Some(t) = self.renderer.pass_times().filter(|_| !again && self.frames_run.get() >= self.measure_from) {
            self.gpu.add(t);
            if stats.scene_draws > 0 {
                self.gpu_3d.add(t);
            }
        }
        self.pictures += 1;
    }
}

/// The card's pass times, summed and the most, over every picture read back.
#[derive(Default)]
struct GpuTimes {
    count: u64,
    sum: [f64; 7],
    most: [f64; 7],
}

impl GpuTimes {
    fn add(&mut self, t: PassTimes) {
        let v = [t.scene, t.blend, t.grade, t.last, t.shown, t.total(), t.frame];
        self.count += 1;
        for (i, x) in v.into_iter().enumerate() {
            self.sum[i] += x;
            self.most[i] = self.most[i].max(x);
        }
    }
}

/// An HDR picture's half floats in light (RGBA) as 8-bit sRGB bytes, cut at white.
fn cut_at_white(halves: &[u8]) -> Vec<u8> {
    halves
        .chunks_exact(2)
        .map(|h| {
            let l = half(u16::from_le_bytes([h[0], h[1]])).clamp(0.0, 1.0);
            let c = if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
            (c * 255.0).round() as u8
        })
        .collect()
}

/// A half float's value.
fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let man = (bits & 0x3ff) as f32;
    sign * match exp {
        0 => man * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + man / 1024.0) * 2f32.powi(exp - 15),
    }
}

pub(crate) fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| format!("{}: {e}", path.display()))?;
    writer.write_image_data(rgba).map_err(|e| format!("{}: {e}", path.display()))
}

/// The controllers in a headless run: none, or a recorded list of `<game frame> <buttons>` lines, the buttons held
/// from that game frame on (until the next line). Buttons are a number (`0x...` or decimal) or names joined by `+`
/// (`START`, `SOUTH`, `UP`, ..., `HOME` the home button, `TOUCH_PAD` the touch pad's press); `0` or `NONE` lets go. `#` starts a note.
struct Recorded {
    list: Vec<(u64, Buttons)>,
    frames_run: std::rc::Rc<std::cell::Cell<u64>>,
}

impl Recorded {
    fn new(path: Option<&Path>, frames_run: std::rc::Rc<std::cell::Cell<u64>>) -> Result<Recorded, String> {
        let mut list = Vec::new();
        if let Some(path) = path {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (n, line) in text.lines().enumerate() {
                let line = line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                let mut words = line.split_whitespace();
                let bad = || format!("{}:{}: not `<game frame> <buttons>`: {line:?}", path.display(), n + 1);
                let frame = words.next().and_then(|w| w.parse::<u64>().ok()).ok_or_else(bad)?;
                let buttons = words.next().and_then(buttons_of).ok_or_else(bad)?;
                list.push((frame, buttons));
            }
            list.sort_by_key(|&(f, _)| f);
        }
        Ok(Recorded { list, frames_run })
    }
}

impl Controllers for Recorded {
    fn read(&mut self, pads: &mut Vec<PadFrame>) {
        if self.list.is_empty() {
            return;
        }
        let next = self.frames_run.get();
        let held = self.list.iter().take_while(|&&(f, _)| f <= next).last().map_or(Buttons::NONE, |&(_, b)| b);
        pads.push(PadFrame { buttons: held, ..PadFrame::default() });
    }
}

fn buttons_of(word: &str) -> Option<Buttons> {
    if let Some(hex) = word.strip_prefix("0x") {
        return u32::from_str_radix(hex, 16).ok().map(Buttons);
    }
    if let Ok(n) = word.parse::<u32>() {
        return Some(Buttons(n));
    }
    let mut all = Buttons::NONE;
    for name in word.split('+') {
        all |= match name.to_ascii_uppercase().as_str() {
            "NONE" => Buttons::NONE,
            "SELECT" => Buttons::SELECT,
            "START" => Buttons::START,
            "L3" => Buttons::L3,
            "R3" => Buttons::R3,
            "UP" => Buttons::UP,
            "RIGHT" => Buttons::RIGHT,
            "DOWN" => Buttons::DOWN,
            "LEFT" => Buttons::LEFT,
            "L1" => Buttons::L1,
            "R1" => Buttons::R1,
            "L2" => Buttons::L2,
            "R2" => Buttons::R2,
            "NORTH" => Buttons::NORTH,
            "EAST" => Buttons::EAST,
            "SOUTH" => Buttons::SOUTH,
            "WEST" => Buttons::WEST,
            "HOME" => Buttons::HOME,
            "TOUCH_PAD" => Buttons::TOUCH_PAD,
            _ => return None,
        };
    }
    Some(all)
}

#[allow(clippy::too_many_arguments)]
fn counters_text(
    runner: &Runner,
    play: &Play,
    draw: &Offline,
    card: &str,
    ended_by: &str,
    run_time: Duration,
    sound_time: Duration,
    sound_seconds: f64,
    loudest: f32,
) -> String {
    let c = runner.counters();
    let mut s = String::new();
    let spread = |s: &mut String, name: &str, v: &Spread| {
        let _ = writeln!(
            s,
            "{name}_ms mean={:.4} least={:.4} most={:.4} count={}",
            v.mean().map_or(0.0, ms),
            ms(v.least),
            ms(v.most),
            v.count
        );
    };
    let _ = writeln!(s, "ended_by={ended_by}");
    let _ = writeln!(s, "wall_seconds={:.2}", run_time.as_secs_f64());
    let _ = writeln!(s, "callbacks={}", c.callbacks);
    let _ = writeln!(s, "game_frames={}", c.game_frames);
    let _ = writeln!(s, "steps_drew={}", c.steps_drew);
    let _ = writeln!(s, "catch_ups={} most_frames_at_once={} restarts={}", c.catch_ups, c.most_frames_at_once, c.restarts);
    let _ = writeln!(s, "game_frames_a_second={:.4}", c.frames_a_second().unwrap_or(0.0));
    spread(&mut s, "cpu_step", &play.costs.step);
    spread(&mut s, "cpu_settle", &play.costs.settle);
    spread(&mut s, "cpu_drawing_wait", &play.costs.drawing);
    let _ = writeln!(s, "drawing_waits={} longest_drawing_wait_ms={:.4}", draw.waits, ms(draw.longest_wait));
    spread(&mut s, "cpu_answer", &play.costs.answer);
    spread(&mut s, "cpu_draw", &draw.draw);
    spread(&mut s, "cpu_draw_3d", &draw.draw_3d);
    spread(&mut s, "cpu_ask", &draw.ask);
    let asked = draw.ask.count.max(1) as f64;
    let _ = writeln!(s, "ask_draws mean={:.1} most={}", draw.ask_draws.0 as f64 / asked, draw.ask_draws.1);
    let _ = writeln!(s, "card={card} timed_passes={}", draw.renderer.times_passes());
    for (name, g) in [("gpu", &draw.gpu), ("gpu_3d", &draw.gpu_3d)] {
        let n = g.count.max(1) as f64;
        for (i, pass) in ["scene", "blend", "grade", "final", "shown", "total", "frame"].iter().enumerate() {
            let _ = writeln!(s, "{name}_{pass}_ms mean={:.4} most={:.4} count={}", g.sum[i] / n, g.most[i], g.count);
        }
    }
    let _ = writeln!(s, "pictures_drawn={} pngs={}", draw.pictures, draw.written.len());
    let _ = writeln!(s, "pictures_again={}", draw.again);
    let [refreshes, again, shown, drawn] = draw.measured;
    let _ = writeln!(s, "measured_refreshes={refreshes} measured_again={again} measured_shown_from_held={shown} measured_drawn={drawn} drawn_into_held={}", draw.shown_again.drawn_held);
    let _ = writeln!(s, "gpu_shown_again_ms mean={:.4} count={}", draw.again_ms.0 / draw.again_ms.1.max(1) as f64, draw.again_ms.1);
    if draw.check_again {
        let _ = writeln!(s, "pictures_again_differ={}", draw.again_differ);
    }
    let _ = writeln!(s, "most_draws_a_picture={} things_left_out={} wholly_fogged_left_out={}", draw.most_draws, draw.left_out, draw.fogged_out);
    let _ = writeln!(s, "sound_seconds={sound_seconds:.2} sound_loudest={loudest:.4} sound_render_seconds={:.2}", sound_time.as_secs_f64());
    s
}

/// The commands' part of the sound trace (`--sound-trace`, work/sound-exact/ours/FORMAT.txt), each line with its
/// sample at 44,100: `S G FRAME S48 N` a step's frame start and its count of commands, `S M FRAME WHEN S48 WORDS` a
/// command (WHEN in 44,100ths after its frame's start); a sample's or a stream's sound named by its number.
fn sound_trace_commands(steps: &[engine::mixer::StepCommands]) -> Vec<(u64, String)> {
    use engine::mixer::{Command, When};
    let t44 = engine_sound::Timeline::new(44_100, GAME_FRAME);
    let tout = engine_sound::Timeline::new(SOUND_RATE, GAME_FRAME);
    let mut out = Vec::new();
    for step in steps {
        let words: Vec<(u32, String)> = step
            .commands
            .iter()
            .filter_map(|c| {
                let w = match &c.command {
                    Command::Play { voice, spec } => format!(
                        "play voice={} sample={} loop={} rate={} left={} right={} reverb={} envelope={:?}",
                        voice.0, spec.sample.0, spec.loop_start.map_or(-1, |l| l as i64), spec.rate, spec.left, spec.right, spec.reverb, spec.envelope
                    ),
                    Command::OnController { .. } | Command::Touch { .. } | Command::Tones { .. } => return None,
                    Command::Reverb { settings, left, right } => format!("reverb_depth left={left} right={right} settings={settings:?}"),
                    other => format!("{other:?}"),
                };
                Some((c.at.0, w))
            })
            .collect();
        if words.is_empty() {
            continue;
        }
        let f = step.frame;
        let s = t44.sample(f, When(0));
        out.push((s, format!("{s} G {f} {} {}", tout.sample(f, When(0)), words.len())));
        for (at, w) in words {
            let s = t44.sample(f, When(at));
            out.push((s, format!("{s} M {f} {at} {} {w}", tout.sample(f, When(at)))));
        }
    }
    out
}

/// The window's room for a step's sound (window.rs `SOUND_RESERVE`), for the stand-in.
const STANDIN_RESERVE: Duration = Duration::from_millis(50);

/// A check run's stand-in for the sound device (SH_SOUND_STANDIN=<folder>): blocks of SH_STANDIN_BLOCK output samples
/// (512) at SH_STANDIN_RATE (48,000) on a device clock SH_STANDIN_PPM parts in a million fast (slow when negative; 0),
/// each asked for once the run's clock has passed its time. It writes into the folder: `handover.raw` (Original's
/// samples as they reached the rate match: 44,100, 16-bit, left then right), `ahead.txt` (each second of the device:
/// the time, the game's samples kept ahead smoothed, the correction in parts in a million, gaps) and `standin.txt`
/// (the counts and the device thread's time).
struct StandInRun {
    stand: Option<engine_sound::device::StandIn>,
    dir: PathBuf,
    rate: u32,
    block: usize,
    ppm: f64,
    blocks: u64,
    buffer: Vec<f32>,
    spent: Duration,
    lines: String,
    next_line: f64,
    peak: f32,
    not_finite: u64,
}

impl StandInRun {
    fn new(dir: PathBuf) -> StandInRun {
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok());
        let rate = env("SH_STANDIN_RATE").unwrap_or(48_000.0) as u32;
        let block = env("SH_STANDIN_BLOCK").unwrap_or(512.0) as usize;
        StandInRun {
            stand: None,
            dir,
            rate,
            block,
            ppm: env("SH_STANDIN_PPM").unwrap_or(0.0),
            blocks: 0,
            buffer: vec![0.0; 2 * block],
            spent: Duration::ZERO,
            lines: String::new(),
            next_line: 0.0,
            peak: 0.0,
            not_finite: 0,
        }
    }

    /// Every block due before `t` seconds of the run's clock.
    fn play_to(&mut self, t: f64) {
        let Some(stand) = &mut self.stand else { return };
        let period = self.block as f64 / (f64::from(self.rate) * (1.0 + self.ppm * 1e-6));
        if self.blocks == 0 {
            stand.record_original();
        }
        while (self.blocks as f64) * period < t {
            let started = Instant::now();
            stand.block(&mut self.buffer);
            self.spent += started.elapsed();
            for &s in &self.buffer {
                if s.is_finite() {
                    self.peak = self.peak.max(s.abs());
                } else {
                    self.not_finite += 1;
                }
            }
            let at = self.blocks as f64 * period;
            if at >= self.next_line {
                let (c, _, _) = stand.original();
                let _ = writeln!(self.lines, "{at:.3} {:.1} {:.2} {} {}", c.ahead, c.correction * 1e6, c.gaps, stand.mix());
                self.next_line += 1.0;
            }
            self.blocks += 1;
        }
    }

    fn end(&mut self, game_frames: u64) -> Result<(), String> {
        let Some(stand) = &mut self.stand else { return Ok(()) };
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let record = stand.take_record();
        let bytes: Vec<u8> = record.iter().flat_map(|p| [p[0].to_le_bytes(), p[1].to_le_bytes()]).flatten().collect();
        std::fs::write(self.dir.join("handover.raw"), bytes).map_err(|e| format!("handover.raw: {e}"))?;
        std::fs::write(self.dir.join("ahead.txt"), &self.lines).map_err(|e| format!("ahead.txt: {e}"))?;
        let (c, point, written) = stand.original();
        let (clear, clear_now) = stand.clear();
        let seconds = self.blocks as f64 * self.block as f64 / f64::from(self.rate);
        let text = format!(
            "game_frames {game_frames}\ndevice_seconds {seconds:.3}\nrate {} block {} ppm {}\nhanded {} pairs\noriginal {c:?}\npoint {point:.3} written {written}\nclear {clear:?} now {clear_now}\npeak {} not_finite {}\nthread_ms {:.1} share_of_a_core {:.3}%\n",
            self.rate,
            self.block,
            self.ppm,
            record.len(),
            self.peak,
            self.not_finite,
            ms(self.spent),
            100.0 * self.spent.as_secs_f64() / seconds.max(1e-9),
        );
        eprint!("[stand-in] {text}");
        std::fs::write(self.dir.join("standin.txt"), text).map_err(|e| format!("standin.txt: {e}"))
    }
}
