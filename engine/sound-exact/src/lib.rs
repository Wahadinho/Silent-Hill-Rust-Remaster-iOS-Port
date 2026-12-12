// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound: Original, exactly. Version 1's sound sample for sample, made natively: the console's own sound rules,
//! written here as rules in whole numbers at the console's rate of 44,100 samples a second.
//!
//! What it is given, each command stamped with the sample it takes effect at (`Stamped`): the game's sound data,
//! laid into the sound memory where the game puts it; for each of the 24 voices the words the game sets (where its
//! sound starts and goes back to, its pitch, its envelope, its two volumes); which voices start, let go, take the
//! echo, play the noise or have their pitch moved by the voice before them; the master and echo volumes; the echo's
//! area and its 32 settings; the switches; and the stream (spoken lines, streamed music, the movies' sound), whose
//! sectors are decoded here and queued, with the stream's own level.
//!
//! What it gives: the samples, 16 bits a side, and what the game reads back (each voice's envelope level and loop
//! place, the voices that passed their end, the status word, the volumes as they stand).
//!
//! One sample, in this order (the order decides bits):
//! 1. The status word takes the switches' low six bits (the game sees them one sample late).
//! 2. Each voice in turn, 0 to 23: four more of its samples read from memory when fewer than 11 wait (the data's marks
//!    acted on at each 16-byte block); its sample filled in between by the four-point bell (`voice`), or the noise;
//!    times its envelope level; times each side's volume, summed into the mix and, if it takes the echo, into the
//!    echo's input; its volumes slide; past its start delay of 4 samples its envelope steps and its pitch moves it on
//!    (moved by the voice before it, if so set); then a waiting let-go and a waiting start take effect.
//! 3. Muted (switch 14 off): the voices' mix and echo input are dropped.
//! 4. The stream: one pair from its queue (silence when empty) times its level, into the mix (and the echo, if so
//!    set).
//! 5. The noise steps; the echo takes its input, held to 16 bits, and gives its output (`echo`).
//! 6. The mix plus the echo times its volume, held to 16 bits; times the master volume, held to 16 bits. Then the
//!    master volumes slide.
//! Every product is cut by a shift (rounding down), and the holds at full scale are where the console holds.
//!
//! The console's limits are its sound here, because Original is Version 1's sound: 24 voices, 16 bits, its memory of
//! half a megabyte (the echo works in it too), its rate. What the game never asked of it is left out: the address that
//! raises a signal when touched (the game never sets it), and the external input (not connected).

use std::sync::Arc;

mod echo;
mod envelope;
pub mod stream;
pub mod tables;
mod voice;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod trace;

use echo::Echo;
use envelope::{Slide, Stage};
use stream::Stream;
use voice::Voice;

/// Samples a second.
pub const RATE: u32 = 44_100;
/// Voices at once.
pub const VOICES: usize = 24;
/// The sound memory, in 16-bit words (half a megabyte). Every address here is in these words and wraps at the end.
pub const MEMORY: usize = 1 << 18;
const WRAP: u32 = MEMORY as u32 - 1;

/// The switches word: the stream heard, the stream into the echo, the echo writes its memory, not muted, sound on.
const STREAM_ON: u16 = 1 << 0;
const STREAM_ECHO: u16 = 1 << 2;
const ECHO_WRITES: u16 = 1 << 7;
const UNMUTED: u16 = 1 << 14;
const SOUND_ON: u16 = 1 << 15;

/// Where each sample of the stream (left, then right) and of voices 1 and 3 is written in memory as it is made: four
/// areas of 512 words from the memory's start.
const CAPTURE: u32 = 0x200;

/// One input of the renderer.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Sound data into the memory from `at` (in 16-bit words, wrapping at the end).
    Load { at: u32, data: Arc<[u16]> },
    /// A voice's volume word for one side (0 left, 1 right): bit 15 clear, a level in 16,384ths in its low 15 bits,
    /// reached one sample later; set, a slide (its direction, curve and rate: `envelope::Slide`).
    Volume { voice: u8, side: u8, word: u16 },
    /// A voice's pitch: 4,096 plays its sound at 44,100 samples a second (at most 16,383 counts).
    Pitch { voice: u8, step: u16 },
    /// Where a voice's sound starts, in 8-byte steps.
    Start { voice: u8, at: u16 },
    /// One half of a voice's envelope: the first (attack, decay, sustain level) or the second (sustain, release).
    Envelope { voice: u8, second: bool, word: u16 },
    /// A voice's envelope level, set as it stands.
    Level { voice: u8, level: u16 },
    /// Where a voice's sound goes back to at its end, in 8-byte steps; the data's own loop marks then leave it until
    /// the voice next starts.
    LoopAt { voice: u8, at: u16 },
    /// One of the sets of voices (a bit a voice): `bits` under `mask` replace the set's, the rest kept.
    Voices { set: Set, bits: u32, mask: u32 },
    /// The master volume word for one side (a level or a slide, as a voice's).
    Master { side: u8, word: u16 },
    /// The echo's return level for one side, in 32,768ths.
    EchoVolume { side: u8, level: i16 },
    /// The echo's work area: from here to the memory's end, in 8-byte steps (its current place goes back there).
    EchoArea { at: u16 },
    /// One of the echo's 32 settings (the game's echo type: places in 8-byte steps, gains).
    EchoSetting { index: u8, value: u16 },
    /// The switches: bit 0 the stream heard, 2 the stream into the echo, 7 the echo writes its memory, 8 to 13 the
    /// noise's rate, 14 not muted, 15 sound on.
    Switches { word: u16 },
    /// The transfer control word: at 4, the status word shows which half of the capture areas is being written.
    TransferControl { word: u16 },
    /// The stream's level for one side, in 32,768ths.
    StreamVolume { side: u8, level: i16 },
    /// A stream starts again: its decoder back to silence (the console's drive does this at every read, seek or
    /// pause). What is queued plays on.
    StreamRestart,
    /// One sector of the stream: its 18 groups of 128 bytes, its coding byte (bit 0 two sides, bit 2 at 18,900 a
    /// second, bit 4 8-bit samples), its mix (left to left, left to right, right to right, right to left, 128 the
    /// full level) and whether it is muted. Decoded at once and queued at 44,100.
    StreamSector { coding: u8, data: Arc<[u8]>, mix: [u8; 4], muted: bool },
    /// Stream pairs already decoded at 44,100, queued as they are.
    StreamPairs { pairs: Arc<[[i16; 2]]> },
}

/// The sets of voices, a bit a voice: those to start and to let go at the next sample, those whose pitch the voice
/// before moves, those that play the noise, those that take the echo, and those that passed their end since they
/// started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    Start,
    LetGo,
    Moved,
    Noise,
    Echo,
    Ended,
}

/// A command on the sample it takes effect at: applied after sample `at - 1` is made and before sample `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped {
    pub at: u64,
    pub command: Command,
}

/// Original's renderer: a plain function of the commands and their samples.
#[derive(Clone)]
pub struct Renderer {
    memory: Box<[u16]>,
    voices: [Voice; VOICES],
    starting: u32,
    letting_go: u32,
    moved: u32,
    noisy: u32,
    echoed: u32,
    ended: u32,
    switches: u16,
    transfer_control: u16,
    status: u16,
    master: [Slide; 2],
    echo_volume: [i16; 2],
    stream_volume: [i16; 2],
    noise: Noise,
    echo: Echo,
    stream: Stream,
    made: u64,
}

impl Default for Renderer {
    fn default() -> Renderer {
        Renderer::new()
    }
}

impl Renderer {
    /// Everything at zero, the memory silent, no sample made.
    pub fn new() -> Renderer {
        Renderer {
            memory: vec![0; MEMORY].into_boxed_slice(),
            voices: Default::default(),
            starting: 0,
            letting_go: 0,
            moved: 0,
            noisy: 0,
            echoed: 0,
            ended: 0,
            switches: 0,
            transfer_control: 0,
            status: 0,
            master: Default::default(),
            echo_volume: [0; 2],
            stream_volume: [0; 2],
            noise: Noise::default(),
            echo: Echo::default(),
            stream: Stream::default(),
            made: 0,
        }
    }

    /// The samples made so far: the next one made is this one.
    pub fn made(&self) -> u64 {
        self.made
    }

    /// The samples made so far counted as `made`, all else as it stands: a long-play test's way to stand where days of
    /// play bring the count without making them.
    pub fn count_made_as(&mut self, made: u64) {
        self.made = made;
    }

    /// Takes one command at once (before the next sample).
    pub fn apply(&mut self, command: &Command) {
        let voice = |v: u8| v as usize % VOICES;
        match *command {
            Command::Load { at, ref data } => {
                for (i, &word) in data.iter().enumerate() {
                    self.memory[(at.wrapping_add(i as u32) & WRAP) as usize] = word;
                }
            }
            Command::Volume { voice: v, side, word } => self.voices[voice(v)].volume[usize::from(side & 1)].word = word,
            Command::Pitch { voice: v, step } => self.voices[voice(v)].pitch = step,
            Command::Start { voice: v, at } => self.voices[voice(v)].start = address(at),
            Command::Envelope { voice: v, second, word } => self.voices[voice(v)].envelope.set_half(second, word),
            Command::Level { voice: v, level } => self.voices[voice(v)].envelope.level = level,
            Command::LoopAt { voice: v, at } => {
                let voice = &mut self.voices[voice(v)];
                voice.loop_to = address(at);
                voice.loop_kept = true;
            }
            Command::Voices { set, bits, mask } => {
                let held = match set {
                    Set::Start => &mut self.starting,
                    Set::LetGo => &mut self.letting_go,
                    Set::Moved => &mut self.moved,
                    Set::Noise => &mut self.noisy,
                    Set::Echo => &mut self.echoed,
                    Set::Ended => &mut self.ended,
                };
                *held = (*held & !mask) | (bits & mask);
            }
            Command::Master { side, word } => self.master[usize::from(side & 1)].word = word,
            Command::EchoVolume { side, level } => self.echo_volume[usize::from(side & 1)] = level,
            Command::EchoArea { at } => self.echo.place(address(at)),
            Command::EchoSetting { index, value } => self.echo.settings[usize::from(index & 31)] = value,
            Command::Switches { word } => self.switches = word,
            Command::TransferControl { word } => self.transfer_control = word,
            Command::StreamVolume { side, level } => self.stream_volume[usize::from(side & 1)] = level,
            Command::StreamRestart => self.stream.restart(),
            Command::StreamSector { coding, ref data, mix, muted } => self.stream.sector(coding, data, mix, muted),
            Command::StreamPairs { ref pairs } => self.stream.queue.extend(pairs.iter().copied()),
        }
    }

    /// Makes `count` samples onto `out` (left, right).
    pub fn render(&mut self, count: usize, out: &mut Vec<[i16; 2]>) {
        out.reserve(count);
        for _ in 0..count {
            let pair = self.sample();
            out.push(pair);
        }
    }

    /// Takes each command on its sample and makes the samples before `until`. The stamps never go down, none is
    /// before the samples already made, none past `until`.
    pub fn run(&mut self, commands: &[Stamped], until: u64, out: &mut Vec<[i16; 2]>) {
        for stamped in commands {
            assert!(stamped.at >= self.made && stamped.at <= until, "a command on sample {} (made {}, until {until})", stamped.at, self.made);
            self.render((stamped.at - self.made) as usize, out);
            self.apply(&stamped.command);
        }
        if until > self.made {
            self.render((until - self.made) as usize, out);
        }
    }

    /// A voice's envelope level as it stands.
    pub fn level(&self, voice: usize) -> u16 {
        self.voices[voice % VOICES].envelope.level
    }

    /// Where a voice's sound goes back to at its end, in 8-byte steps.
    pub fn loop_at(&self, voice: usize) -> u16 {
        (self.voices[voice % VOICES].loop_to >> 2) as u16
    }

    /// The voices that passed the end of their sound since they last started, a bit a voice.
    pub fn ended(&self) -> u32 {
        self.ended
    }

    /// The status word: the switches' low six bits as of the last sample made, and bit 11 the capture areas' half
    /// being written (with the transfer control at 4).
    pub fn status(&self) -> u16 {
        self.status
    }

    /// A voice's volume on one side as it stands (after its slide).
    pub fn volume_now(&self, voice: usize, side: usize) -> u16 {
        self.voices[voice % VOICES].volume[side & 1].level
    }

    /// The master volume on one side as it stands.
    pub fn master_now(&self, side: usize) -> u16 {
        self.master[side & 1].level
    }

    /// The voices let go that still sound and read memory in the `words` from `from` (where they read now, or their
    /// loop place there), a bit a voice: Version 1's question before a load of sound data, whose answer it silences
    /// (a level of 0 for each) because its loads take no time.
    pub fn releasing_in(&self, from: u32, words: u32) -> u32 {
        let inside = |a: u32| a.wrapping_sub(from) & WRAP < words;
        let mut bits = 0;
        for (v, voice) in self.voices.iter().enumerate() {
            if voice.envelope.stage == Stage::Release && voice.envelope.level != 0 && (inside(voice.at) || inside(voice.loop_to)) {
                bits |= 1 << v;
            }
        }
        bits
    }

    /// The stream pairs queued and not yet played, oldest first.
    pub fn queued(&self) -> &std::collections::VecDeque<[i16; 2]> {
        &self.stream.queue
    }

    /// The sound memory.
    pub fn memory(&self) -> &[u16] {
        &self.memory
    }

    /// Makes one sample.
    fn sample(&mut self) -> [i16; 2] {
        let capture = (self.made & 0x1FF) as u32;
        self.status = (self.switches & 0x3F) | if self.transfer_control == 4 && capture & 0x100 != 0 { 0x800 } else { 0 };

        let mut mix = [0i32; 2];
        let mut to_echo = [0i32; 2];
        // The voice before's output in this sample, which moves the pitch of a voice in the set `moved`.
        let mut before = 0i32;
        for v in 0..VOICES {
            let bit = 1u32 << v;
            let noisy = self.noisy & bit != 0;
            let voice = &mut self.voices[v];
            if voice.delay != 0 {
                voice.loop_kept = false;
            }
            if voice.fetch(&self.memory, noisy) {
                self.ended |= bit;
            }
            // A voice at level 0 gives 0 (most of the 24, most of the time): its sound is not worked out.
            let level = i32::from(voice.envelope.level as i16);
            let out = if level == 0 {
                0
            } else {
                let sound = if noisy { i32::from(self.noise.level as i16) } else { voice.filled() };
                (sound * level) >> 15
            };
            if v == 1 || v == 3 {
                self.memory[(2 * CAPTURE | (v as u32 >> 1) * CAPTURE | capture) as usize] = out as u16;
            }
            if out != 0 {
                let left = (out * voice.volume[0].now()) >> 15;
                let right = (out * voice.volume[1].now()) >> 15;
                mix[0] += left;
                mix[1] += right;
                if self.echoed & bit != 0 {
                    to_echo[0] += left;
                    to_echo[1] += right;
                }
            }
            voice.volume[0].step();
            voice.volume[1].step();
            if voice.delay == 0 {
                voice.envelope.step();
                voice.advance((v > 0 && self.moved & bit != 0).then_some(before));
            } else {
                voice.delay -= 1;
            }
            if self.letting_go & bit != 0 && voice.envelope.stage != Stage::Release && voice.delay < 3 {
                voice.envelope.let_go();
            }
            if self.starting & bit != 0 {
                voice.start();
                self.ended &= !bit;
            }
            if self.switches & SOUND_ON == 0 {
                voice.envelope.silence();
            }
            before = out;
        }
        self.starting = 0;
        self.letting_go = 0;
        if self.switches & UNMUTED == 0 {
            mix = [0; 2];
            to_echo = [0; 2];
        }

        let pair = self.stream.queue.pop_front().unwrap_or([0, 0]);
        self.memory[capture as usize] = pair[0] as u16;
        self.memory[(CAPTURE | capture) as usize] = pair[1] as u16;
        if self.switches & STREAM_ON != 0 {
            for side in 0..2 {
                let heard = (i32::from(pair[side]) * i32::from(self.stream_volume[side])) >> 15;
                mix[side] += heard;
                if self.switches & STREAM_ECHO != 0 {
                    to_echo[side] += heard;
                }
            }
        }

        self.noise.step(self.switches);
        let echo = self.echo.step(&mut self.memory, self.switches & ECHO_WRITES != 0, [hold(to_echo[0]), hold(to_echo[1])]);
        let mut made = [0i16; 2];
        for side in 0..2 {
            let with_echo = hold(mix[side] + ((echo[side] * i32::from(self.echo_volume[side])) >> 15));
            made[side] = hold((with_echo * self.master[side].now()) >> 15) as i16;
        }
        self.master[0].step();
        self.master[1].step();
        self.made += 1;
        made
    }
}

/// An address word (in 8-byte steps) as a memory address.
fn address(word: u16) -> u32 {
    (u32::from(word) << 2) & WRAP
}

/// Held to 16 bits.
fn hold(value: i32) -> i32 {
    value.clamp(-32_768, 32_767)
}

/// The noise: a 16-bit shift register fed by four of its bits, stepped at the rate the switches' bits 8 to 13 set.
#[derive(Clone, Default)]
struct Noise {
    divider: u32,
    count: u32,
    level: u16,
}

impl Noise {
    fn step(&mut self, switches: u16) {
        let rate = u32::from((switches >> 8) & 0x3F);
        let (divide, count) = if rate >= 0x3C { (0x8000, 8) } else { (2 << (rate >> 2), 4 + (rate & 3)) };
        self.divider += divide;
        if self.divider & 0x8000 == 0 {
            return;
        }
        self.divider = 0;
        self.count += count;
        if self.count & 8 != 0 {
            self.count &= 7;
            let n = self.level;
            let fed = ((n >> 15) ^ (n >> 12) ^ (n >> 11) ^ (n >> 10) ^ 1) & 1;
            self.level = (n << 1) | fed;
        }
    }
}
