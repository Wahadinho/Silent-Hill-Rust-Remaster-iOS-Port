// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The envelope and the volume slides of Original's renderer, stepped every sample by one rule of the console's
//! (`pace`): a 7-bit rate gives a step and how much a counter gains each sample; when the counter reaches 32,768 the
//! level moves by the step.

/// Where an envelope is: rising from a start, falling to its sustain level, held (or moving) there, let go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Attack,
    Decay,
    Sustain,
    Release,
}

/// A voice's envelope: its two words as one (the first in the low half, the second in the high), its level, its
/// counter and its stage.
///
/// The words: attack rate bits 8 to 14 (bit 15 curved); decay rate bits 4 to 7 (times 4); sustain level bits 0 to 3
/// ((n + 1) x 2,048); release rate bits 16 to 20 (times 4; bit 21 curved); sustain rate bits 22 to 28 (bit 30 falling,
/// bit 31 curved).
#[derive(Clone, Default)]
pub(super) struct Envelope {
    pub word: u32,
    pub level: u16,
    count: u32,
    pub stage: Stage,
}

impl Envelope {
    /// One of the two words.
    pub fn set_half(&mut self, second: bool, word: u16) {
        self.word = if second { (self.word & 0xFFFF) | u32::from(word) << 16 } else { (self.word & 0xFFFF_0000) | u32::from(word) };
    }

    /// From silence, rising.
    pub fn begin(&mut self) {
        self.level = 0;
        self.count = 0;
        self.stage = Stage::Attack;
    }

    /// Let go: falling from where it stands.
    pub fn let_go(&mut self) {
        self.count = 0;
        self.stage = Stage::Release;
    }

    /// Silent at once (let go at level 0).
    pub fn silence(&mut self) {
        self.stage = Stage::Release;
        self.level = 0;
    }

    /// One sample.
    pub fn step(&mut self) {
        if self.stage == Stage::Attack && self.level == 0x7FFF {
            self.stage = Stage::Decay;
        }
        let w = self.word;
        let level = self.level as i16;
        // The step, the counter's gain, and where a level past full scale is held.
        let (step, gain, held) = match self.stage {
            Stage::Attack => {
                let (step, gain) = pace(((w >> 8) & 0x7F) as u8, 0x7F, w & 1 << 15 != 0, false, false, level);
                (step, gain, 0x7FFF)
            }
            Stage::Decay => {
                let (step, gain) = pace((((w >> 4) & 0xF) << 2) as u8, 0x7C, true, true, true, level);
                (step, gain, 0)
            }
            Stage::Sustain => {
                let falling = w & 1 << 30 != 0;
                let (step, gain) = pace(((w >> 22) & 0x7F) as u8, 0x7F, w & 1 << 31 != 0, falling, falling, level);
                (step, gain, if falling { 0 } else { 0x7FFF })
            }
            Stage::Release => {
                let (step, gain) = pace((((w >> 16) & 0x1F) << 2) as u8, 0x7C, w & 1 << 21 != 0, true, true, level);
                (step, gain, 0)
            }
        };
        self.count = self.count.wrapping_add(gain as u32);
        if self.count & 0x8000 == 0 {
            return;
        }
        self.count = 0;
        let was = self.level;
        self.level = self.level.wrapping_add(step as u16);
        if self.stage == Stage::Attack {
            // Rising past full scale into the sign bit: held at full scale.
            if (was ^ self.level) & self.level & 0x8000 != 0 {
                self.level = held;
            }
        } else if self.level & 0x8000 != 0 {
            self.level = held;
        }
        if self.stage == Stage::Decay && u32::from(self.level) < ((w & 0xF) + 1) << 11 {
            self.stage = Stage::Sustain;
        }
    }
}

/// A volume: a level written as it is (bit 15 clear: the low 15 bits, doubled, from the next sample), or a slide (bit
/// 15 set): bit 14 curved, bit 13 falling, bit 12 the level's sign turned over, bits 0 to 6 the rate. `level` is the
/// volume as it stands, in 32,768ths.
#[derive(Clone, Default)]
pub(super) struct Slide {
    pub word: u16,
    pub level: u16,
    count: u32,
}

impl Slide {
    /// The volume as it stands, signed.
    pub fn now(&self) -> i32 {
        i32::from(self.level as i16)
    }

    /// One sample.
    pub fn step(&mut self) {
        let w = self.word;
        if w & 0x8000 == 0 {
            self.level = (w & 0x7FFF) << 1;
            return;
        }
        let curved = w & 0x4000 != 0;
        let falling = w & 0x2000 != 0;
        let turned = w & 0x1000 != 0;
        // Turned over, the level is read and held the other way; a curved fall ignores the turn.
        let negative = (falling ^ turned) | (falling & curved);
        let read_as: u16 = if turned && !(falling && curved) { 0xFFFF } else { 0 };
        let flip: u16 = if turned { 0xFFFF } else { 0 };
        let (step, gain) = pace((w & 0x7F) as u8, 0x7F, curved, falling, negative, (self.level ^ read_as) as i16);
        // Falling, at or past zero: stays at zero.
        let past = if turned { 0 } else { 0x8000 };
        if falling && !(turned && curved) && ((self.level & 0x8000) == past || self.level == 0) {
            self.level = 0;
            return;
        }
        self.count = self.count.wrapping_add(gain as u32);
        if self.count & 0x8000 == 0 {
            return;
        }
        self.count = 0;
        if falling || (self.level ^ flip) != 0x7FFF {
            let was = self.level;
            self.level = self.level.wrapping_add(step as u16);
            // Rising past full scale: held there.
            if !falling && (self.level ^ was) & 0x8000 != 0 && (self.level ^ flip) & 0x8000 != 0 {
                self.level = 0x7FFF ^ flip;
            }
        }
    }
}

/// The console's pace for an envelope or a slide: from a 7-bit rate (its upper five bits a shift, its lower two a
/// step), the step added to the level and the counter's gain each sample. `never` is the rate that never moves
/// (every slower one still moves, by at least 1 a sample on the counter); `curved` with `falling` scales the step by
/// the level, `curved` rising slows above three quarters of full scale; `negative` turns the step from 7..4 to
/// -8..-5.
fn pace(rate: u8, never: u8, curved: bool, falling: bool, negative: bool, level: i16) -> (i32, i32) {
    let mut step = 7 - i32::from(rate & 3);
    if negative {
        step = !step;
    }
    let mut gain = 0x8000i32;
    if rate < 0x2C {
        step = ((step as u32) << ((0x2F - rate) >> 2)) as i32;
    }
    if rate >= 0x30 {
        gain >>= (rate - 0x2C) >> 2;
    }
    if curved {
        if falling {
            step = (i32::from(level) * step) >> 15;
        } else if i32::from(level) & 0x7FFF >= 0x6000 {
            if rate < 0x28 {
                step >>= 2;
            } else if rate >= 0x2C {
                gain >>= 2;
            } else {
                step >>= 1;
                gain >>= 1;
            }
        }
    }
    if gain == 0 && rate < never {
        gain = 1;
    }
    (step, gain)
}
