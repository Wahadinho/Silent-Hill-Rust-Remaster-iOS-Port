// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The echo of Original's renderer: the game's reverberator as the console runs it, at half its rate (22,050 steps a
//! second) in a work area of the sound memory, in whole numbers: two reflections a side (from its own side and from
//! the other), four echoes, two diffusers, every product cut by a shift and every stage held to 16 bits. Its input is
//! taken down to half rate and its output back up by the console's 39-point filter.
//!
//! The 32 settings (the game's echo type): 0 and 1 the diffusers' spans; 2 the reflections' smoothing; 3 to 6 the
//! echoes' gains; 7 the reflections' gain; 8 and 9 the diffusers' gains; then left and right pairs of places: 10 where
//! the own-side reflection goes, 12 and 14 echoes 1 and 2, 16 where the own-side reflection is taken from, 18 where the
//! cross reflection goes, 20 and 22 echoes 3 and 4, 24 where the cross reflection is taken from, 26 and 28 the
//! diffusers; 30 the input gain. Places are in 8-byte steps from the current place, which moves on one word a step
//! and wraps within the area.

use super::WRAP;

const SPANS: [usize; 2] = [0, 1];
const SMOOTHING: usize = 2;
const ECHO_GAINS: [usize; 4] = [3, 4, 5, 6];
const REFLECTION: usize = 7;
const DIFFUSER_GAINS: [usize; 2] = [8, 9];
const OWN_TO: usize = 10;
const ECHOES: [usize; 4] = [12, 14, 20, 22];
const OWN_FROM: usize = 16;
const CROSS_TO: usize = 18;
const CROSS_FROM: usize = 24;
const DIFFUSERS: [usize; 2] = [26, 28];
const INPUT: usize = 30;

/// The 39-point filter between the two rates: its weights on every second sample out from the middle (the middle,
/// 16,384, is applied on its own; the rest of the points weigh nothing), in 32,768ths.
const HALFWAY: [i32; 20] =
    [-1, 2, -10, 35, -103, 266, -616, 1332, -2960, 10246, 10246, -2960, 1332, -616, 266, -103, 35, -10, 2, -1];

#[derive(Clone)]
pub(super) struct Echo {
    pub settings: [u16; 32],
    /// The work area's start, and the current place in it.
    base: u32,
    at: u32,
    /// The last 64 inputs of each side, each kept twice in a row so the filter never wraps; the last 32 outputs at half
    /// rate, likewise; the place in the 64.
    input: [[i16; 128]; 2],
    output: [[i16; 64]; 2],
    pos: usize,
}

impl Default for Echo {
    fn default() -> Echo {
        Echo { settings: [0; 32], base: 0, at: 0, input: [[0; 128]; 2], output: [[0; 64]; 2], pos: 0 }
    }
}

impl Echo {
    /// The work area starts at `base`; the current place goes back there.
    pub fn place(&mut self, base: u32) {
        self.base = base;
        self.at = base;
    }

    /// One sample in (held to 16 bits), one out: at odd places the reverberator steps once a side and the output is
    /// taken back up; at even places the output is the filter's middle point.
    pub fn step(&mut self, memory: &mut [u16], writes: bool, input: [i32; 2]) -> [i32; 2] {
        let pos = self.pos;
        for (ring, &x) in self.input.iter_mut().zip(&input) {
            ring[pos] = x as i16;
            ring[pos | 64] = x as i16;
        }
        let out = if pos & 1 == 1 {
            let from = pos.wrapping_sub(38) & 63;
            let down = [down(&self.input[0][from..]), down(&self.input[1][from..])];
            let half = pos >> 1;
            for side in 0..2 {
                let made = self.reverberate(memory, writes, side, down[side]) as i16;
                self.output[side][half] = made;
                self.output[side][half | 32] = made;
            }
            self.at = (self.at + 1) & WRAP;
            if self.at == 0 {
                self.at = self.base;
            }
            let from = half.wrapping_sub(19) & 31;
            [up(&self.output[0][from..]), up(&self.output[1][from..])]
        } else {
            let middle = (((pos >> 1).wrapping_sub(19)) & 31) + 9;
            [i32::from(self.output[0][middle]), i32::from(self.output[1][middle])]
        };
        self.pos = (pos + 1) & 63;
        out
    }

    /// A place `offset` words on from the current one, wrapped into the work area.
    fn address(&self, offset: u32) -> usize {
        let mut a = self.at + (offset & WRAP);
        if a & (WRAP + 1) != 0 {
            a += self.base;
        }
        (a & WRAP) as usize
    }

    fn read(&self, memory: &[u16], setting: u16, extra: i32) -> i32 {
        let offset = ((u32::from(setting) << 2) as i32 + extra) as u32;
        i32::from(memory[self.address(offset)] as i16)
    }

    fn write(&self, memory: &mut [u16], writes: bool, setting: u16, value: i32) {
        if writes {
            memory[self.address(u32::from(setting) << 2)] = value as u16;
        }
    }

    /// One step of one side at half rate.
    fn reverberate(&mut self, memory: &mut [u16], writes: bool, side: usize, input: i32) -> i32 {
        let s = self.settings;
        let gain = |i: usize| i32::from(s[i] as i16);
        let smoothing = s[SMOOTHING] as i16;
        let reflection = gain(REFLECTION);
        let input = (input * gain(INPUT + side)) >> 14;

        // The reflections: what came back from the own side and from the other, each with the new input, smoothed
        // against what was written there last step.
        let own_from = self.read(memory, s[OWN_FROM + side], 0);
        let cross_from = self.read(memory, s[CROSS_FROM + (side ^ 1)], 0);
        let own_in = hold((((own_from * reflection) >> 14) + input) >> 1);
        let cross_in = hold((((cross_from * reflection) >> 14) + input) >> 1);
        let own_last = self.read(memory, s[OWN_TO + side], -1);
        let cross_last = self.read(memory, s[CROSS_TO + side], -1);
        let own = hold((((own_in * i32::from(smoothing)) >> 14) + (rest(smoothing, own_last) >> 14)) >> 1);
        let cross = hold((((cross_in * i32::from(smoothing)) >> 14) + (rest(smoothing, cross_last) >> 14)) >> 1);
        self.write(memory, writes, s[OWN_TO + side], own);
        self.write(memory, writes, s[CROSS_TO + side], cross);

        // The four echoes.
        let mut echoes = 0;
        for (place, g) in ECHOES.iter().zip(ECHO_GAINS) {
            echoes += (self.read(memory, s[place + side], 0) * gain(g)) >> 14;
        }

        // The two diffusers.
        let [g1, g2] = DIFFUSER_GAINS.map(|i| s[i] as i16);
        let first_from = self.read(memory, s[DIFFUSERS[0] + side].wrapping_sub(s[SPANS[0]]), 0);
        let second_from = self.read(memory, s[DIFFUSERS[1] + side].wrapping_sub(s[SPANS[1]]), 0);
        let first = hold((echoes + ((first_from * turned(g1)) >> 14)) >> 1);
        let second = hold(first_from + ((((first * i32::from(g1)) >> 14) + ((second_from * turned(g2)) >> 14)) >> 1));
        let out = hold(second_from + ((second * i32::from(g2)) >> 15));
        self.write(memory, writes, s[DIFFUSERS[0] + side], first);
        self.write(memory, writes, s[DIFFUSERS[1] + side], second);
        out
    }
}

/// The filter down: the 20 weighed points and the middle, cut by 15 bits, held.
fn down(samples: &[i16]) -> i32 {
    let mut sum: i32 = HALFWAY.iter().enumerate().map(|(i, &w)| w * i32::from(samples[2 * i])).sum();
    sum += 16_384 * i32::from(samples[19]);
    hold(sum >> 15)
}

/// The filter up over 20 half-rate outputs (the points between them are zero, so the weights count double: cut by 14
/// bits), held.
fn up(samples: &[i16]) -> i32 {
    let sum: i32 = HALFWAY.iter().zip(samples).map(|(&w, &s)| w * i32::from(s)).sum();
    hold(sum >> 14)
}

/// The sample times what the smoothing leaves (32,768 less the smoothing), with the console's own result at the
/// smoothing's lowest value.
fn rest(smoothing: i16, sample: i32) -> i32 {
    if smoothing == i16::MIN {
        if sample == -32_768 { 0 } else { sample * -65_536 }
    } else {
        sample * (32_768 - i32::from(smoothing))
    }
}

/// A diffuser's gain turned over (its lowest value gives the highest).
fn turned(g: i16) -> i32 {
    if g == i16::MIN { 0x7FFF } else { -i32::from(g) }
}

fn hold(v: i32) -> i32 {
    v.clamp(-32_768, 32_767)
}
