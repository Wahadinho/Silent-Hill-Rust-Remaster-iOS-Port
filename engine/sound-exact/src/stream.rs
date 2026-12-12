// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The stream of Original's renderer: spoken lines, streamed music and the movies' sound, decoded from the disc's own
//! sectors as the console's drive decodes them, in whole numbers. A sector holds 18 groups of 128 bytes: 16 bytes of
//! block heads (shift and filter), then 28 words, each word holding the next sample of every block (8 blocks of 4-bit
//! samples, or 4 of 8-bit). Each sample is predicted from the two before on its side by its block's filter; the decoder
//! keeps those two and its filter's ring from sector to sector until the stream starts again.
//!
//! Then the rate: a stream at 37,800 samples a second gives 7 samples at 44,100 after every 6, each from the last 29
//! under one of 7 sets of weights, each product cut by 15 bits before they are summed; at 18,900, 7 after every 3, from
//! the last 25, summed then cut (the weights: `crate::tables`). Then the drive's mix (each side's part of each
//! output side, 128 the full level) and its mute, and the pairs are queued for the renderer, one a sample.
//!
//! Version 1's own choices, kept because Original is Version 1's sound (each may differ from the console itself):
//! at 37,800 the 29 weights fall on the ring the way Version 1's own test reference has them (the first on the sample
//! 32 back), not the way the console's public notes write them (by Version 1's own note, only the first weight of
//! the last three sets is affected); there each product is cut before the sum, while at 18,900 the sum is cut once;
//! and a block shift of 13 to 15 reads as 9 here but as 8 (with each sample's top bit only) in a voice's data.

use std::collections::VecDeque;

use crate::tables::{FULL, HALF};

/// The stream filters' weights on the newest sample and the one before it, in 64ths (filters 4 to 15 weigh nothing).
const FILTERS: [(i32, i32); 4] = [(0, 0), (60, 0), (115, -52), (98, -55)];

/// Samples in a sector of 4-bit samples (half as many of 8-bit).
const MOST: usize = 18 * 28 * 8;

#[derive(Clone)]
pub(super) struct Stream {
    pub queue: VecDeque<[i16; 2]>,
    /// Per side, the newest decoded sample and the one before.
    last: [[i32; 2]; 2],
    /// Per side, the rate filter's ring of 32; the place in it; the count of samples to the next outputs.
    ring: [[i16; 32]; 2],
    at: usize,
    count: u32,
}

impl Default for Stream {
    fn default() -> Stream {
        Stream { queue: VecDeque::new(), last: [[0; 2]; 2], ring: [[0; 32]; 2], at: 0, count: 6 }
    }
}

impl Stream {
    /// The decoder back to silence. What is queued plays on.
    pub fn restart(&mut self) {
        self.last = [[0; 2]; 2];
        self.ring = [[0; 32]; 2];
        self.at = 0;
        self.count = 6;
    }

    /// One sector (`data`: its 18 groups of 128 bytes) decoded and queued.
    pub fn sector(&mut self, coding: u8, data: &[u8], mix: [u8; 4], muted: bool) {
        let two_sides = coding & 1 != 0;
        let half_rate = coding & 4 != 0;
        let wide = coding & 0x10 != 0;
        let mut samples = [0i16; MOST];
        let count = self.decode(two_sides, wide, data, &mut samples);
        let samples = &samples[..count];
        let queue = &mut self.queue;
        let mut push = |l: i16, r: i16| queue.push_back(mixed(mix, muted, l, r));
        let width = if two_sides { 2 } else { 1 };
        if half_rate {
            let mut frames = samples.chunks_exact(width);
            let mut left = frames.len();
            while left > 0 {
                if self.count >= 7 {
                    self.count -= 7;
                    self.at = (self.at + 1) & 31;
                    let frame = frames.next().expect("a frame left");
                    self.ring[0][self.at] = frame[0];
                    if two_sides {
                        self.ring[1][self.at] = frame[1];
                    }
                    left -= 1;
                }
                let weights = &HALF[self.count as usize];
                let l = half(&self.ring[0], weights, self.at);
                let r = if two_sides { half(&self.ring[1], weights, self.at) } else { l };
                push(l, r);
                self.count += 3;
            }
        } else {
            for frame in samples.chunks_exact(width) {
                self.ring[0][self.at] = frame[0];
                if two_sides {
                    self.ring[1][self.at] = frame[1];
                }
                self.at = (self.at + 1) & 31;
                self.count -= 1;
                if self.count == 0 {
                    self.count = 6;
                    for weights in &FULL {
                        let l = full(&self.ring[0], weights, self.at);
                        let r = if two_sides { full(&self.ring[1], weights, self.at) } else { l };
                        push(l, r);
                    }
                }
            }
        }
    }

    /// The sector's samples, two sides interleaved (left, right) when it has two; returns how many.
    fn decode(&mut self, two_sides: bool, wide: bool, data: &[u8], out: &mut [i16; MOST]) -> usize {
        let blocks = if wide { 4 } else { 8 };
        let per_group = 28 * blocks;
        for (g, group) in data.chunks_exact(128).take(18).enumerate() {
            for block in 0..blocks {
                let head = group[4 + block];
                let shift = match head & 0xF {
                    s @ 0..=12 => u32::from(s),
                    _ => 9,
                };
                let (newest, before) = FILTERS.get(usize::from(head >> 4)).copied().unwrap_or((0, 0));
                let side = if two_sides { block & 1 } else { 0 };
                for k in 0..28 {
                    let word = u32::from_le_bytes([group[16 + 4 * k], group[17 + 4 * k], group[18 + 4 * k], group[19 + 4 * k]]);
                    let top = if wide { ((word >> (8 * block)) & 0xFF) << 8 } else { ((word >> (4 * block)) & 0xF) << 12 };
                    let last = &mut self.last[side];
                    let sample = (i32::from((top as u16 as i16) >> shift) + ((last[0] * newest) >> 6) + ((last[1] * before) >> 6))
                        .clamp(-32_768, 32_767);
                    *last = [sample, last[0]];
                    let place = if two_sides { (block / 2) * 56 + (block % 2) + 2 * k } else { block * 28 + k };
                    out[g * per_group + place] = sample as i16;
                }
            }
        }
        18 * per_group
    }
}

/// One output at 37,800 to 44,100: the 29 weights from the oldest in the ring (the place written next) back from the
/// newest, each product cut by 15 bits, then summed and held.
fn full(ring: &[i16; 32], weights: &[i16; 29], at: usize) -> i16 {
    let mut sum = 0i32;
    for (i, &w) in weights.iter().enumerate() {
        sum += (i32::from(ring[at.wrapping_sub(i) & 31]) * i32::from(w)) >> 15;
    }
    sum.clamp(-32_768, 32_767) as i16
}

/// One output at 18,900 to 44,100: the 25 weights on the last 25 samples (oldest first, the newest at `at`),
/// summed, then cut by 15 bits and held.
fn half(ring: &[i16; 32], weights: &[i16; 25], at: usize) -> i16 {
    let mut sum = 0i32;
    for (i, &w) in weights.iter().enumerate() {
        sum += i32::from(ring[(at + 32 - 25 + i) & 31]) * i32::from(w);
    }
    (sum >> 15).clamp(-32_768, 32_767) as i16
}

/// A pair through the drive's mix (left to left, left to right, right to right, right to left; 128 the full level),
/// each part cut by 7 bits, the sums held; muted, silence.
pub fn mixed(mix: [u8; 4], muted: bool, l: i16, r: i16) -> [i16; 2] {
    if muted {
        return [0, 0];
    }
    let part = |s: i16, level: u8| (i32::from(s) * i32::from(level)) >> 7;
    let left = part(l, mix[0]) + part(r, mix[3]);
    let right = part(l, mix[1]) + part(r, mix[2]);
    [left.clamp(-32_768, 32_767) as i16, right.clamp(-32_768, 32_767) as i16]
}
