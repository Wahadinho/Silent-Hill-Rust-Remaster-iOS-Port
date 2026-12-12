// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The renderer: plays each step's events on their samples, in floating point, at the output rate, in blocks of any
//! size. A plain function of what it is given: the same steps give the same sound every run, offline or on the
//! device.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use engine::controller_sound::Mark;
use engine::mixer::{Envelope, Pcm, Samples, StepCommands, StreamId, StreamPcm, Streams, VoiceId};

use crate::kernel::Kernel;
use crate::reverb::{Ready, Reverb};
use crate::steps::{Action, Event, Prepare, Step, Timeline};

/// Output samples between two points where a voice's envelope is worked out exactly (about a third of a
/// millisecond at 48,000); between them the level moves in a straight line. Our choice for its cost; the level stays
/// within a small part of the 2% the envelopes are checked to.
const ENVELOPE_POINTS: u64 = 16;

/// What the renderer no longer uses, handed back so the sound's thread never frees memory.
#[derive(Debug)]
pub enum Trash {
    Sample(Arc<Pcm>),
    Stream(Arc<StreamPcm>),
    Reverb(Arc<Ready>),
    Events(Vec<Event>),
    /// Original's samples a step brought (device.rs), once they are in the rate match.
    Pairs(Vec<[i16; 2]>),
}

/// What went wrong in time, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Commands that arrived after their sample was played (each played at once, where it arrived).
    pub late: u64,
    /// The most output samples any command was late by.
    pub most_late: u64,
    /// Blocks played past the last step's frame end: the steps' commands had not come yet.
    pub starved: u64,
}

/// A voice playing.
#[derive(Debug)]
struct Voice {
    id: VoiceId,
    pcm: Arc<Pcm>,
    /// Where it loops back to, when it loops (before its end).
    loop_start: Option<usize>,
    /// Its rate on its sample (1 its own pitch), and the sample's samples per output sample.
    rate: f32,
    step: f64,
    left: f32,
    right: f32,
    reverb: bool,
    music: bool,
    /// The app's own sound: the master volume leaves it alone.
    own: bool,
    /// Its shares on the controller (speaker, grips), when it plays there too.
    controller: Option<[f32; 2]>,
    envelope: Envelope,
    /// The output sample it started on.
    start: u64,
    /// Seconds after its start that it was let go.
    released: Option<f64>,
    /// Where it reads in its sample, and whether it has looped back.
    position: f64,
    looped: bool,
    ended: bool,
    /// The envelope's two points around the sample being played: the first point's place (from the start), and
    /// the levels there and `ENVELOPE_POINTS` on.
    point: Option<(u64, f32, f32)>,
}

impl Voice {
    fn level(&self, k: u64, out_rate: u32) -> f32 {
        let released = self.released.map(|r| r as f32);
        self.envelope.level((k as f64 / f64::from(out_rate)) as f32, released)
    }

    /// The envelope's level `k` output samples after its start (straight between its points).
    fn envelope_at(&mut self, k: u64, out_rate: u32) -> f32 {
        let first = k - k % ENVELOPE_POINTS;
        let (a, b) = match self.point {
            Some((at, a, b)) if at == first => (a, b),
            _ => {
                let (a, b) = (self.level(first, out_rate), self.level(first + ENVELOPE_POINTS, out_rate));
                self.point = Some((first, a, b));
                if self.released.is_some() && a <= 0.0 && b <= 0.0 {
                    self.ended = true;
                }
                (a, b)
            }
        };
        a + (b - a) * (k - first) as f32 / ENVELOPE_POINTS as f32
    }

    fn fetch(&self, mut j: i64) -> f32 {
        let s = &self.pcm.samples;
        let len = s.len() as i64;
        if let Some(from) = self.loop_start {
            let (from, length) = (from as i64, len - from as i64);
            if j >= len {
                j = from + (j - len) % length;
            } else if self.looped && j < from {
                j += length * ((from - j + length - 1) / length);
            }
        }
        if j < 0 || j >= len { 0.0 } else { f32::from(s[j as usize]) / 32_768.0 }
    }

    fn read(&self, kernel: &Kernel, taps: &mut [f32]) -> f32 {
        let whole = self.position.floor();
        let half = kernel.half() as i64;
        let first = whole as i64 - half + 1;
        let s = &self.pcm.samples;
        let lowest = if self.looped { self.loop_start.unwrap_or(0) as i64 } else { 0 };
        if first >= lowest && first + 2 * half <= s.len() as i64 {
            for (t, v) in taps.iter_mut().zip(&s[first as usize..]) {
                *t = f32::from(*v) / 32_768.0;
            }
        } else {
            for (n, t) in taps.iter_mut().enumerate() {
                *t = self.fetch(first + n as i64);
            }
        }
        kernel.read(taps, self.position - whole)
    }

    fn advance(&mut self, half: usize) {
        self.position += self.step;
        let len = self.pcm.samples.len() as f64;
        match self.loop_start {
            Some(from) => {
                let length = len - from as f64;
                while self.position >= len {
                    self.position -= length;
                    self.looped = true;
                }
            }
            // Played on until the filter has nothing left of it.
            None if self.position >= len + half as f64 => self.ended = true,
            None => {}
        }
    }
}

/// A stream playing.
#[derive(Debug)]
struct Playing {
    id: StreamId,
    pcm: Arc<StreamPcm>,
    /// The frame it started from.
    from: f64,
    position: f64,
    step: f64,
    left: f32,
    right: f32,
    ended: bool,
}

impl Playing {
    fn fetch(&self, frame: i64, side: usize) -> f32 {
        let p = &self.pcm;
        if frame < 0 || frame as usize >= p.frames() {
            return 0.0;
        }
        let at = if p.stereo { 2 * frame as usize + side } else { frame as usize };
        f32::from(p.samples[at]) / 32_768.0
    }

    fn read(&self, kernel: &Kernel, taps: &mut [f32]) -> (f32, f32) {
        let whole = self.position.floor();
        let first = whole as i64 - kernel.half() as i64 + 1;
        let frac = self.position - whole;
        let mut side = |s: usize| {
            for (n, t) in taps.iter_mut().enumerate() {
                *t = self.fetch(first + n as i64, s);
            }
            kernel.read(taps, frac)
        };
        let left = side(0);
        if self.pcm.stereo { (left, side(1)) } else { (left, left) }
    }

}

/// The renderer.
#[derive(Debug)]
pub struct Renderer {
    rate: u32,
    /// The next output sample it plays.
    now: u64,
    steps: VecDeque<Step>,
    /// The last step's frame end.
    known: u64,
    voices: Vec<Voice>,
    streams: Vec<Playing>,
    reverb: Reverb,
    master: f32,
    mono: bool,
    voice_kernel: Arc<Kernel>,
    stream_kernel: Arc<Kernel>,
    /// The reverb's input for a span, and the filter's taps.
    send: Vec<f32>,
    /// The app's own voices' sound in the block (left, right in turn), added after the master volume; its length.
    own: Vec<f32>,
    own_len: usize,
    taps: Vec<f32>,
    keep_trash: bool,
    trash: Vec<Trash>,
    counts: Counts,
    /// The last block's sound for the controller (its speaker, the grips' left and right), and whether a voice for
    /// it sounded there.
    controller: Vec<[f32; 3]>,
    on_controller: bool,
    /// What came with the sound for the controller's grips in the last block (each at its frame in it: a touch, the
    /// sines), the output sample until which the controller's blocks are handed over for the touches playing, and
    /// whether a sine sounds (they are handed over while one does).
    marks: Vec<(usize, Mark)>,
    touch_until: u64,
    tone_on: bool,
    /// A check's trace (`render_offline_traced`): each action on the output sample it was applied at, and each voice
    /// let go once it ended (on the sample its block ended); none: no trace (the game's own sound).
    trace: Option<Vec<String>>,
}

/// One trace line's words for an action (a sample's or a stream's sound named, not written out).
fn traced(action: &Action) -> Option<String> {
    Some(match action {
        Action::Play { voice, spec, pcm } => format!(
            "play voice={} sample={} sample_rate={} frames={} loop={} rate={} left={} right={} reverb={} envelope={:?}",
            voice.0, spec.sample.0, pcm.rate, pcm.samples.len(), spec.loop_start.map_or(-1, |l| l as i64), spec.rate, spec.left, spec.right, spec.reverb, spec.envelope
        ),
        Action::SetRate { voice, rate } => format!("rate voice={} rate={rate}", voice.0),
        Action::SetVolume { voice, left, right } => format!("volume voice={} left={left} right={right}", voice.0),
        Action::SetReverb { voice, on } => format!("reverb_send voice={} on={on}", voice.0),
        Action::KeyOff { voice } => format!("key_off voice={}", voice.0),
        Action::Stop { voice } => format!("stop voice={}", voice.0),
        Action::MarkMusic { voice } => format!("music voice={}", voice.0),
        Action::Own { voice } => format!("own voice={}", voice.0),
        Action::OnController { .. } | Action::Touch { .. } | Action::Tones { .. } => return None,
        Action::Reverb { left, right, .. } => format!("reverb_depth left={left} right={right}"),
        Action::MasterVolume { amount } => format!("master amount={amount}"),
        Action::Mono { on } => format!("mono on={on}"),
        Action::StartStream { stream, pcm, from, left, right } => {
            format!("stream_start stream={} rate={} stereo={} frames={} from={from} left={left} right={right}", stream.0, pcm.rate, pcm.stereo, pcm.frames())
        }
        Action::SetStreamVolume { stream, left, right } => format!("stream_volume stream={} left={left} right={right}", stream.0),
        Action::StopStream { stream } => format!("stream_stop stream={}", stream.0),
    })
}

impl Renderer {
    /// A renderer at output rate `rate`, with the starting filter for voices and streams.
    pub fn new(rate: u32) -> Renderer {
        Renderer::with_kernels(rate, Arc::new(Kernel::default()), Arc::new(Kernel::default()))
    }

    /// A renderer with its own filters for voices and for streams.
    pub fn with_kernels(rate: u32, voice: Arc<Kernel>, stream: Arc<Kernel>) -> Renderer {
        let half = voice.half().max(stream.half());
        Renderer {
            rate,
            now: 0,
            steps: VecDeque::with_capacity(64),
            known: 0,
            voices: Vec::with_capacity(256),
            streams: Vec::with_capacity(16),
            reverb: Reverb::default(),
            master: 1.0,
            mono: false,
            voice_kernel: voice,
            stream_kernel: stream,
            send: vec![0.0; 2 * 4096],
            own: vec![0.0; 2 * 4096],
            own_len: 0,
            taps: vec![0.0; 2 * half],
            keep_trash: false,
            trash: Vec::with_capacity(1024),
            counts: Counts::default(),
            controller: Vec::with_capacity(4096),
            on_controller: false,
            marks: Vec::with_capacity(16),
            touch_until: 0,
            tone_on: false,
            trace: None,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The next output sample it plays.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// The last step's frame end: the sound is known up to here.
    pub fn known(&self) -> u64 {
        self.known
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Voices still sounding.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// Streams still sounding.
    pub fn streams(&self) -> usize {
        self.streams.len()
    }

    /// Keep what it no longer uses for `take_trash` (the device), instead of letting it go at once (offline).
    pub fn keep_trash(&mut self, keep: bool) {
        self.keep_trash = keep;
    }

    pub fn take_trash(&mut self) -> std::vec::Drain<'_, Trash> {
        self.trash.drain(..)
    }

    fn throw(&mut self, t: Trash) {
        if self.keep_trash {
            self.trash.push(t);
        }
    }

    /// A step's events, to play on their samples.
    pub fn push(&mut self, step: Step) {
        self.known = self.known.max(step.end);
        self.steps.push_back(step);
    }

    /// The next event's sample, and the step holding it.
    fn next_event(&self) -> Option<(u64, usize)> {
        self.steps.iter().enumerate().filter_map(|(n, s)| s.events.last().map(|e| (e.at, n))).min()
    }

    /// Plays the next `out.len() / 2` stereo samples into `out` (left, right, ...), and the voices marked as music
    /// alone into `music` when given.
    pub fn render(&mut self, out: &mut [f32], mut music: Option<&mut [f32]>) {
        let n = out.len() / 2;
        out.fill(0.0);
        if self.own.len() < 2 * n {
            self.own.resize(2 * n, 0.0);
        }
        self.own[..2 * n].fill(0.0);
        self.own_len = 2 * n;
        self.controller.clear();
        self.controller.resize(n, [0.0; 3]);
        self.on_controller = false;
        self.marks.clear();
        if let Some(m) = music.as_deref_mut() {
            m.fill(0.0);
        }
        let mut k = 0;
        while k < n {
            let here = self.now + k as u64;
            while let Some((at, s)) = self.next_event().filter(|(at, _)| *at <= here) {
                if at < here {
                    self.counts.late += 1;
                    self.counts.most_late = self.counts.most_late.max(here - at);
                }
                let event = self.steps[s].events.pop().expect("an event");
                if let Some(t) = &mut self.trace
                    && let Some(line) = traced(&event.action)
                {
                    t.push(format!("R {here} {line}"));
                }
                self.apply(event.action, here);
            }
            while self.steps.front().is_some_and(|s| s.events.is_empty()) {
                let step = self.steps.pop_front().expect("a step");
                self.throw(Trash::Events(step.events));
            }
            let until = self.next_event().map_or(n, |(at, _)| ((at - self.now) as usize).min(n));
            self.span(out, music.as_deref_mut(), k, until);
            k = until;
        }
        // A mark's block is handed over, and the next one at least (a player starts at two hand-overs); so is every block
        // while a touch plays or a sine sounds.
        if !self.marks.is_empty() {
            self.touch_until = self.touch_until.max(self.now + 2 * n as u64);
        }
        if self.now < self.touch_until || self.tone_on {
            self.on_controller = true;
        }
        self.now += n as u64;
        if self.now > self.known {
            self.counts.starved += 1;
        }
    }

    fn apply(&mut self, action: Action, here: u64) {
        fn voice(list: &mut [Voice], id: VoiceId) -> Option<&mut Voice> {
            list.iter_mut().find(|v| v.id == id)
        }
        fn stream(list: &mut [Playing], id: StreamId) -> Option<&mut Playing> {
            list.iter_mut().find(|v| v.id == id)
        }
        match action {
            Action::Play { voice, spec, pcm } => {
                let loop_start = spec.loop_start.filter(|l| *l < pcm.samples.len());
                let step = f64::from(spec.rate) * f64::from(pcm.rate) / f64::from(self.rate);
                self.voices.push(Voice {
                    id: voice,
                    pcm,
                    loop_start,
                    rate: spec.rate,
                    step,
                    left: spec.left,
                    right: spec.right,
                    reverb: spec.reverb,
                    music: false,
                    own: false,
                    controller: None,
                    envelope: spec.envelope,
                    start: here,
                    released: None,
                    position: 0.0,
                    looped: false,
                    ended: false,
                    point: None,
                });
            }
            Action::SetRate { voice: id, rate } => {
                let out_rate = self.rate;
                if let Some(v) = voice(&mut self.voices, id) {
                    v.rate = rate;
                    v.step = f64::from(rate) * f64::from(v.pcm.rate) / f64::from(out_rate);
                }
            }
            Action::SetVolume { voice: id, left, right } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    (v.left, v.right) = (left, right);
                }
            }
            Action::SetReverb { voice: id, on } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    v.reverb = on;
                }
            }
            Action::KeyOff { voice: id } => {
                let out_rate = self.rate;
                if let Some(v) = voice(&mut self.voices, id).filter(|v| v.released.is_none()) {
                    v.released = Some((here - v.start) as f64 / f64::from(out_rate));
                    v.point = None;
                }
            }
            Action::Stop { voice: id } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    v.ended = true;
                }
                self.sweep(here);
            }
            Action::MarkMusic { voice: id } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    v.music = true;
                }
            }
            Action::Own { voice: id } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    v.own = true;
                }
            }
            Action::OnController { voice: id, speaker, grips } => {
                if let Some(v) = voice(&mut self.voices, id) {
                    v.controller = Some([speaker, grips]);
                }
            }
            Action::Touch { touch } => {
                self.marks.push(((here - self.now) as usize, Mark::Touch(touch)));
                let length = (f64::from(touch.seconds()) * f64::from(self.rate)).ceil() as u64;
                self.touch_until = self.touch_until.max(here + length);
            }
            Action::Tones { tones } => {
                self.marks.push(((here - self.now) as usize, Mark::Tones(tones)));
                self.tone_on = tones.iter().flatten().any(|t| t.on());
            }
            Action::Reverb { ready, left, right } => {
                // The reverb keeps these settings (or the same ones it had), so letting this hold go frees nothing.
                if let Some(old) = self.reverb.set(ready, left, right) {
                    self.throw(Trash::Reverb(old));
                }
            }
            Action::MasterVolume { amount } => self.master = amount,
            Action::Mono { on } => self.mono = on,
            Action::StartStream { stream, pcm, from, left, right } => {
                let step = f64::from(pcm.rate) / f64::from(self.rate);
                self.streams.push(Playing {
                    id: stream,
                    pcm,
                    from: from as f64,
                    position: from as f64,
                    step,
                    left,
                    right,
                    ended: false,
                });
            }
            Action::SetStreamVolume { stream: id, left, right } => {
                if let Some(s) = stream(&mut self.streams, id) {
                    (s.left, s.right) = (left, right);
                }
            }
            Action::StopStream { stream: id } => {
                if let Some(s) = stream(&mut self.streams, id) {
                    s.ended = true;
                }
                self.sweep(here);
            }
        }
    }

    /// The last block's sound for the controller (its speaker, the grips' left and right; `engine::controller_sound`),
    /// when a voice playing there sounded in it, a touch that came with the sound plays or a sine sounds.
    pub fn controller(&self) -> Option<&[[f32; 3]]> {
        self.on_controller.then_some(&self.controller[..])
    }

    /// The app's own voices' sound in the last block played (left, right in turn; a menu's sound): in that block's
    /// output too, after the master volume; apart, for the device to put after Sound: Original's samples.
    pub fn own(&self) -> &[f32] {
        &self.own[..self.own_len]
    }

    /// What came with the sound for the grips in the last block, each at its frame in it (handed over with
    /// `controller`).
    pub fn marks(&self) -> &[(usize, Mark)] {
        &self.marks
    }

    /// Every stream playing goes back by `samples` output samples, no further than where it started: the device's,
    /// going on after the sound stood still with the game (`hold`), so a spoken line or a movie's sound is where the
    /// game is. Nothing else moves.
    pub fn streams_back(&mut self, samples: u64) {
        for s in &mut self.streams {
            s.position = (s.position - samples as f64 * s.step).max(s.from);
        }
    }

    /// Lets go of the voices and streams that ended (by output sample `at`, the block's end: the trace's word).
    fn sweep(&mut self, at: u64) {
        let mut n = 0;
        while n < self.voices.len() {
            if self.voices[n].ended {
                let v = self.voices.remove(n);
                if let Some(t) = &mut self.trace {
                    t.push(format!("R {at} end voice={}", v.id.0));
                }
                self.throw(Trash::Sample(v.pcm));
            } else {
                n += 1;
            }
        }
        let mut n = 0;
        while n < self.streams.len() {
            if self.streams[n].ended {
                let s = self.streams.remove(n);
                self.throw(Trash::Stream(s.pcm));
            } else {
                n += 1;
            }
        }
    }

    /// Plays samples `a..b` of the block, with nothing landing inside.
    fn span(&mut self, out: &mut [f32], mut music: Option<&mut [f32]>, a: usize, b: usize) {
        if a == b {
            return;
        }
        let len = b - a;
        if self.send.len() < 2 * len {
            self.send.resize(2 * len, 0.0);
        }
        let send = &mut self.send[..2 * len];
        send.fill(0.0);
        let own = &mut self.own[2 * a..2 * b];
        let (rate, first) = (self.rate, self.now + a as u64);
        let voice_kernel = &self.voice_kernel;
        let half = voice_kernel.half();
        let taps = &mut self.taps[..2 * half];
        for v in &mut self.voices {
            for k in 0..len {
                if v.ended {
                    break;
                }
                let level = v.envelope_at(first + k as u64 - v.start, rate);
                let sound = v.read(voice_kernel, taps) * level;
                let (l, r) = (sound * v.left, sound * v.right);
                if v.own {
                    own[2 * k] += l;
                    own[2 * k + 1] += r;
                } else {
                    out[2 * (a + k)] += l;
                    out[2 * (a + k) + 1] += r;
                }
                if v.reverb {
                    send[2 * k] += l;
                    send[2 * k + 1] += r;
                }
                if v.music
                    && let Some(m) = music.as_deref_mut()
                {
                    m[2 * (a + k)] += l;
                    m[2 * (a + k) + 1] += r;
                }
                if let Some([speaker, grips]) = v.controller {
                    let c = &mut self.controller[a + k];
                    c[0] += 0.5 * (l + r) * speaker;
                    c[1] += l * grips;
                    c[2] += r * grips;
                    self.on_controller = true;
                }
                v.advance(half);
            }
        }
        let taps = &mut self.taps[..2 * self.stream_kernel.half()];
        for s in &mut self.streams {
            for k in 0..len {
                if s.position >= (s.pcm.frames() + self.stream_kernel.half()) as f64 {
                    s.ended = true;
                    break;
                }
                let (l, r) = s.read(&self.stream_kernel, taps);
                out[2 * (a + k)] += l * s.left;
                out[2 * (a + k) + 1] += r * s.right;
                s.position += s.step;
            }
        }
        // Mono mixes the voices' and the streams' two sides into one; the reverb keeps its own two sides (Version 1:
        // its mono changes the notes' pans and the streams' mix, never the reverb's).
        if self.mono {
            for frame in out[2 * a..2 * b].chunks_exact_mut(2).chain(own.chunks_exact_mut(2)) {
                let m = 0.5 * (frame[0] + frame[1]);
                (frame[0], frame[1]) = (m, m);
            }
        }
        if self.reverb.on() {
            for k in 0..len {
                let (l, r) = self.reverb.next(send[2 * k], send[2 * k + 1]);
                out[2 * (a + k)] += l;
                out[2 * (a + k) + 1] += r;
            }
        }
        for v in &mut out[2 * a..2 * b] {
            *v *= self.master;
        }
        // The app's own voices come in after it: nothing of the game's volume reaches them.
        for (v, o) in out[2 * a..2 * b].iter_mut().zip(own.iter()) {
            *v += o;
        }
        if let Some(m) = music {
            for v in &mut m[2 * a..2 * b] {
                *v *= self.master;
            }
        }
        if self.on_controller {
            for f in &mut self.controller[a..b] {
                *f = f.map(|x| x * self.master);
            }
        }
        self.sweep(self.now + b as u64);
    }
}

/// Renders `steps` offline at `rate`, one game frame of `frame` each, through the end of the last step's frame and
/// `tail` more: stereo, left and right in turn.
pub fn render_offline(
    rate: u32,
    frame: Duration,
    samples: &Samples,
    streams: &Streams,
    steps: impl IntoIterator<Item = StepCommands>,
    tail: Duration,
) -> Vec<f32> {
    render_offline_traced(rate, frame, samples, streams, steps, tail, false).0
}

/// `render_offline`, and with `trace` the renderer's trace (`Renderer::trace`): the same sound either way.
pub fn render_offline_traced(
    rate: u32,
    frame: Duration,
    samples: &Samples,
    streams: &Streams,
    steps: impl IntoIterator<Item = StepCommands>,
    tail: Duration,
    trace: bool,
) -> (Vec<f32>, Vec<String>) {
    const BLOCK: usize = 512;
    let mut prepare = Prepare::new(Timeline::new(rate, frame));
    let mut r = Renderer::new(rate);
    if trace {
        r.trace = Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut block = [0.0f32; 2 * BLOCK];
    let mut play_to = |r: &mut Renderer, out: &mut Vec<f32>, end: u64| {
        while r.now() < end {
            let n = ((end - r.now()) as usize).min(BLOCK);
            r.render(&mut block[..2 * n], None);
            out.extend_from_slice(&block[..2 * n]);
        }
    };
    let mut end = 0;
    for step in steps {
        let step = prepare.step(step, samples, streams);
        end = step.end;
        r.push(step);
        play_to(&mut r, &mut out, end);
    }
    play_to(&mut r, &mut out, end + (tail.as_secs_f64() * f64::from(rate)).round() as u64);
    (out, r.trace.take().unwrap_or_default())
}
