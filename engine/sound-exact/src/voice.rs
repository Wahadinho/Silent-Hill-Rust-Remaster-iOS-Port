// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! One voice of Original's renderer. Its sound is read from the memory in the console's blocks of 16 bytes: a word
//! giving the block's shift, filter and marks, then 28 samples of 4 bits, each predicted from the two before by the
//! block's filter. Read four at a time into a ring of 32, ahead of a pitch counter in 4,096ths of a sample, and filled
//! in between by the console's four-point bell (its 512 weights in `crate::tables`).

use super::WRAP;
use super::envelope::{Envelope, Slide};
use crate::tables::FOUR_POINT;

/// A block's marks: the sound's last block (on to the loop place after it), the sound keeps on there (else it falls
/// silent), the loop place is this block.
const LAST_BLOCK: u8 = 1;
const KEEPS_ON: u8 = 2;
const LOOP_HERE: u8 = 4;

/// The block filters' weights on the newest sample and the one before it, in 64ths (filters 5 to 15 weigh nothing).
const FILTERS: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];

#[derive(Clone, Default)]
pub(super) struct Voice {
    /// What the game set: the two volumes, the pitch, where the sound starts, the envelope.
    pub volume: [Slide; 2],
    pub pitch: u16,
    pub start: u32,
    pub envelope: Envelope,
    /// Where it reads next, and where it goes back to after a block marked last.
    pub at: u32,
    pub loop_to: u32,
    /// The game set the loop place: the data's loop marks leave it until the voice starts again.
    pub loop_kept: bool,
    /// Samples left of the start delay: the envelope and the pitch counter stand still meanwhile.
    pub delay: u32,
    /// The block being read: its shift, filter and marks.
    shift: u8,
    filter: u8,
    marks: u8,
    /// The samples read: a ring of 32, where the next goes, the oldest of the four the bell reads, how many wait.
    ring: [i16; 32],
    put: u32,
    take: u32,
    waiting: u32,
    /// The newest sample read and the one before it.
    last: [i32; 2],
    /// The pitch counter's part of a sample, in 4,096ths.
    phase: u32,
}

impl Voice {
    /// Reads four more samples when fewer than 11 wait, first acting on the marks of a block just finished. True when
    /// the voice went past a block marked last.
    pub fn fetch(&mut self, memory: &[u16], noisy: bool) -> bool {
        if self.waiting >= 11 {
            return false;
        }
        let mut ended = false;
        if self.at & 7 == 0 && self.marks & LAST_BLOCK != 0 {
            self.at = self.loop_to & !7;
            ended = true;
            // Not marked to keep on: silent at once (a noise voice plays on).
            if self.marks & KEEPS_ON == 0 && !noisy {
                self.envelope.silence();
            }
        }
        if self.at & 7 == 0 {
            let head = memory[self.at as usize];
            self.shift = (head & 0xF) as u8;
            self.filter = ((head >> 4) & 0xF) as u8;
            self.marks = (head >> 8) as u8;
            if self.marks & LOOP_HERE != 0 && !self.loop_kept {
                self.loop_to = self.at;
            }
            self.at = (self.at + 1) & WRAP;
        }
        let (newest, before) = FILTERS.get(usize::from(self.filter)).copied().unwrap_or((0, 0));
        let mut word = memory[self.at as usize];
        let mut shift = u32::from(self.shift);
        // Shifts 13 to 15 read as 8, with only each sample's top bit kept.
        if shift > 12 {
            shift = 8;
            word &= 0x8888;
        }
        for k in 0..4 {
            let coded = ((word >> (4 * k)) & 0xF) << 12;
            let sample = (i32::from(coded as i16) >> shift) + ((self.last[1] * before) >> 6) + ((self.last[0] * newest) >> 6);
            let sample = sample.clamp(-32_768, 32_767);
            self.ring[self.put as usize] = sample as i16;
            self.put = (self.put + 1) & 31;
            self.last = [sample, self.last[0]];
        }
        self.waiting += 4;
        self.at = (self.at + 1) & WRAP;
        ended
    }

    /// The sound at the pitch counter: the four oldest waiting samples under the bell's weights for the counter's place
    /// between them (256 places a sample), summed, then cut by 15 bits.
    pub fn filled(&self) -> i32 {
        let i = ((self.phase & 0xFFF) >> 4) as usize;
        let s = |n: u32| i32::from(self.ring[((self.take + n) & 31) as usize]);
        let w = |k: usize| i32::from(FOUR_POINT[k]);
        (s(0) * w(255 - i) + s(1) * w(511 - i) + s(2) * w(256 + i) + s(3) * w(i)) >> 15
    }

    /// One sample on at the pitch, or at the pitch moved by `by` (the voice before's output: the pitch times it
    /// over 32,768 added), at most 16,383 counts.
    pub fn advance(&mut self, by: Option<i32>) {
        let step = match by {
            Some(by) => (i32::from(self.pitch) + ((i32::from(self.pitch as i16) * by) >> 15)) as u32,
            None => u32::from(self.pitch),
        }
        .min(0x3FFF);
        let phase = self.phase + step;
        let passed = phase >> 12;
        self.phase = phase & 0xFFF;
        self.waiting = self.waiting.wrapping_sub(passed);
        self.take = (self.take + passed) & 31;
    }

    /// Starts again from its start: the envelope from silence in its attack, nothing read, the start delay of 4.
    pub fn start(&mut self) {
        self.envelope.begin();
        self.marks = 0;
        self.put = 0;
        self.take = 0;
        self.waiting = 0;
        self.delay = 4;
        self.last = [0, 0];
        self.phase = 0;
        self.at = self.start & !7;
        self.loop_kept = false;
    }
}
