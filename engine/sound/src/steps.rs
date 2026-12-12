// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Each step's commands made ready to play, off the sound's thread: every command placed on its output sample of one
//! timeline, the samples and streams it names taken from the stores, the reverb's settings made ready at the output rate.
//! The sound's thread then only plays them: no store, no lock, no work beyond the sound.

use std::sync::Arc;
use std::time::Duration;

use engine::controller_sound::{Effect, Tone};
use engine::mixer::{Command, Pcm, RATE, ReverbSettings, Samples, StepCommands, StreamId, StreamPcm, Streams, VoiceId, VoiceSpec, When};

use crate::reverb::Ready;

/// The one timeline: game frame `f`'s command at `When(w)` lands on output sample
/// `round((f * frame + w / RATE) * rate) + delay`, worked out in whole numbers so it is the same every run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    /// The output rate (the device's).
    pub rate: u32,
    /// A game frame's length in nanoseconds (the engine's pace).
    pub frame_ns: u64,
    /// Output samples every command lands later by (the device's reserve; 0 offline).
    pub delay: u64,
}

impl Timeline {
    pub fn new(rate: u32, frame: Duration) -> Timeline {
        Timeline { rate, frame_ns: frame.as_nanos() as u64, delay: 0 }
    }

    /// The output sample where `at` in game frame `frame` lands.
    pub fn sample(&self, frame: u64, at: When) -> u64 {
        const NS: u128 = 1_000_000_000;
        // In units of 1 / (NS * RATE) seconds.
        let t = u128::from(frame) * u128::from(self.frame_ns) * u128::from(RATE) + u128::from(at.0) * NS;
        let d = NS * u128::from(RATE);
        ((t * u128::from(self.rate) + d / 2) / d) as u64 + self.delay
    }
}

/// One command ready to play.
#[derive(Clone, Debug)]
pub enum Action {
    Play { voice: VoiceId, spec: VoiceSpec, pcm: Arc<Pcm> },
    SetRate { voice: VoiceId, rate: f32 },
    SetVolume { voice: VoiceId, left: f32, right: f32 },
    SetReverb { voice: VoiceId, on: bool },
    KeyOff { voice: VoiceId },
    Stop { voice: VoiceId },
    MarkMusic { voice: VoiceId },
    Own { voice: VoiceId },
    OnController { voice: VoiceId, speaker: f32, grips: f32 },
    Touch { touch: Effect },
    Tones { tones: [Option<Tone>; 2] },
    Reverb { ready: Arc<Ready>, left: f32, right: f32 },
    MasterVolume { amount: f32 },
    Mono { on: bool },
    StartStream { stream: StreamId, pcm: Arc<StreamPcm>, from: usize, left: f32, right: f32 },
    SetStreamVolume { stream: StreamId, left: f32, right: f32 },
    StopStream { stream: StreamId },
}

/// A command on its output sample.
#[derive(Clone, Debug)]
pub struct Event {
    pub at: u64,
    pub action: Action,
}

/// One step's commands ready to play.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub frame: u64,
    /// The output sample where the step's frame ends: the sound is known up to here.
    pub end: u64,
    /// Its events, the last to land first (the sound's thread takes them from the end).
    pub events: Vec<Event>,
    /// With the Options' Sound row on Original (and its data set there): the samples Original made in the step, at
    /// 44,100, as made (737 or 738 a step; `rate_match`); none with Clear.
    pub original: Option<Vec<[i16; 2]>>,
}

/// Makes each step ready, keeping the reverb's settings made ready at the output rate.
#[derive(Debug)]
pub struct Prepare {
    timeline: Timeline,
    reverbs: Vec<(ReverbSettings, Arc<Ready>)>,
}

impl Prepare {
    pub fn new(timeline: Timeline) -> Prepare {
        Prepare { timeline, reverbs: Vec::new() }
    }

    pub fn timeline(&self) -> Timeline {
        self.timeline
    }

    /// The settings made ready at the output rate, once for each settings the game sends.
    pub fn reverb(&mut self, settings: &ReverbSettings) -> Arc<Ready> {
        if let Some((_, ready)) = self.reverbs.iter().find(|(a, _)| a == settings) {
            return ready.clone();
        }
        let ready = Arc::new(Ready::new(settings, self.timeline.rate));
        self.reverbs.push((settings.clone(), ready.clone()));
        ready
    }

    /// `step` ready to play, its samples and streams taken from the stores. A command naming a sample or a stream
    /// the stores no longer hold plays nothing.
    pub fn step(&mut self, step: StepCommands, samples: &Samples, streams: &Streams) -> Step {
        let (timeline, frame) = (self.timeline, step.frame);
        let at = |w: When| timeline.sample(frame, w);
        let mut events = Vec::with_capacity(step.commands.len());
        for c in step.commands {
            let action = match c.command {
                Command::Play { voice, spec } => match samples.get(spec.sample) {
                    Some(pcm) => Action::Play { voice, spec, pcm },
                    None => continue,
                },
                Command::SetRate { voice, rate } => Action::SetRate { voice, rate },
                Command::SetVolume { voice, left, right } => Action::SetVolume { voice, left, right },
                Command::SetReverb { voice, on } => Action::SetReverb { voice, on },
                Command::KeyOff { voice } => Action::KeyOff { voice },
                Command::Stop { voice } => Action::Stop { voice },
                Command::MarkMusic { voice } => Action::MarkMusic { voice },
                Command::Own { voice } => Action::Own { voice },
                Command::OnController { voice, speaker, grips } => Action::OnController { voice, speaker, grips },
                Command::Touch { touch } => Action::Touch { touch },
                Command::Tones { tones } => Action::Tones { tones },
                Command::Reverb { settings, left, right } => Action::Reverb { ready: self.reverb(&settings), left, right },
                Command::MasterVolume { amount } => Action::MasterVolume { amount },
                Command::Mono { on } => Action::Mono { on },
                Command::StartStream { stream, record, from, left, right } => match streams.get(record) {
                    Some(pcm) => Action::StartStream { stream, pcm, from, left, right },
                    None => continue,
                },
                Command::SetStreamVolume { stream, left, right } => Action::SetStreamVolume { stream, left, right },
                Command::StopStream { stream } => Action::StopStream { stream },
            };
            events.push(Event { at: at(c.at), action });
        }
        // The face hands them in the order they land; the sound's thread takes them from the end.
        events.reverse();
        Step { frame: step.frame, end: self.timeline.sample(step.frame + 1, When(0)), events, original: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::within;

    /// Version 1's frame (16,717,562 ns) at 44,100 and 48,000: each command on its sample.
    #[test]
    fn the_timeline() {
        within(10, || {
            let frame = Duration::from_nanos(16_717_562);
            let t44 = Timeline::new(44_100, frame);
            let t48 = Timeline::new(48_000, frame);
            assert_eq!(t44.sample(0, When(0)), 0);
            assert_eq!(t44.sample(0, When(441)), 441);
            assert_eq!(t48.sample(0, When(441)), 480);
            // Frame 1: 737.24 samples at 44,100, 802.44 at 48,000.
            assert_eq!(t44.sample(1, When(0)), 737);
            assert_eq!(t48.sample(1, When(0)), 802);
            // An hour of frames lands where the clock says, to the sample.
            let frames = 215_342u64; // about an hour at 59.8173 a second
            let secs = frames as f64 * 16_717_562e-9;
            assert_eq!(t48.sample(frames, When(0)), (secs * 48_000.0).round() as u64);
            let late = Timeline { delay: 100, ..t48 };
            assert_eq!(late.sample(0, When(441)), 580);
        });
    }
}
