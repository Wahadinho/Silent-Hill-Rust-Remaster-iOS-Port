// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The resampler's filter: how a voice or a stream is read between its own samples when it plays at another rate.
//! It is a swappable part: a table of weights by distance from the read point, made once from any response. Ours is a
//! clean windowed sinc, kept. It is never fitted to Version 1's response: that response is the console's 4-point
//! interpolation, a console limit (RULES 3), which dulls the treble; the difference is listed in
//! docs/notes/differences-from-the-original.md.

use std::f64::consts::PI;

use engine_sound_exact::tables::FOUR_POINT;

/// A resampling filter: `2 * half` weights for each of `phases + 1` read points between two samples (the last equals
/// the first one sample on), read with a straight line between the two nearest.
#[derive(Clone, Debug, PartialEq)]
pub struct Kernel {
    half: usize,
    phases: usize,
    /// Row `p` (read point `p / phases` past a sample) holds the weights of the samples `-half + 1 ..= half` from it.
    table: Vec<f32>,
}

impl Default for Kernel {
    /// The starting filter: a windowed sinc of 16 taps (Kaiser, beta 7), 256 read points a sample.
    fn default() -> Kernel {
        Kernel::windowed_sinc(8, 256, 7.0)
    }
}

impl Kernel {
    /// A filter from `weight(distance)`, the weight of a sample `distance` samples from the read point (0 at the
    /// read point). Each row is scaled to add up to 1, so a steady level plays at its level.
    pub fn from_fn(half: usize, phases: usize, weight: impl Fn(f64) -> f64) -> Kernel {
        assert!(half >= 1 && phases >= 1);
        let taps = 2 * half;
        let mut table = Vec::with_capacity((phases + 1) * taps);
        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let row: Vec<f64> = (0..taps).map(|t| weight(t as f64 - (half as f64 - 1.0) - frac)).collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Kernel { half, phases, table }
    }

    /// A sinc cut at the source's half rate, under a Kaiser window `half` samples wide each side.
    pub fn windowed_sinc(half: usize, phases: usize, beta: f64) -> Kernel {
        Kernel::from_fn(half, phases, |d| sinc(d) * kaiser(d / half as f64, beta))
    }

    /// A filter for reading a signal at rate `from` at points `to` apart: a sinc cut at the lower of the two half
    /// rates, 8 of its cycles each side under a Kaiser window (beta 7), 256 read points a sample.
    pub fn between(from: u32, to: u32) -> Kernel {
        let cut = (f64::from(to) / f64::from(from)).min(1.0);
        let half = (8.0 / cut).ceil() as usize;
        Kernel::from_fn(half, 256, |d| sinc(d * cut) * kaiser(d / half as f64, 7.0))
    }

    /// Catmull-Rom cubic: 4 taps.
    pub fn cubic() -> Kernel {
        Kernel::from_fn(2, 256, |d| {
            let x = d.abs();
            if x < 1.0 {
                1.5 * x * x * x - 2.5 * x * x + 1.0
            } else if x < 2.0 {
                -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
            } else {
                0.0
            }
        })
    }

    /// The original's sound (the Options' Sound: Original): the console's own way of filling between a voice's
    /// samples, four samples under a soft bell, its weights the console's own list of 512 (`FOUR_POINT`: the bell's
    /// rising half, 256 steps a sample, in 32,768ths). In the engine's shape: floating point, a straight line between
    /// two read points, each row scaled to add up to 1 (the list's rows add up to 0.9961, 0.03 dB under).
    pub fn four_point() -> Kernel {
        Kernel::from_fn(2, 256, |d| {
            let steps = (d * 256.0).round() as i64;
            let at = if steps <= 0 { 511 + steps } else { 512 - steps };
            if (0..512).contains(&at) { f64::from(FOUR_POINT[at as usize]) / 32_768.0 } else { 0.0 }
        })
    }

    /// Samples each side of the read point.
    pub fn half(&self) -> usize {
        self.half
    }

    /// The sound at `frac` (0 to 1) past the first of `taps` samples' middle pair: `taps` holds the samples
    /// `-half + 1 ..= half` around the read point's sample.
    #[inline]
    pub fn read(&self, taps: &[f32], frac: f64) -> f32 {
        let n = 2 * self.half;
        let at = frac * self.phases as f64;
        let p = (at as usize).min(self.phases - 1);
        let a = (at - p as f64) as f32;
        let r0 = &self.table[p * n..p * n + n];
        let r1 = &self.table[(p + 1) * n..(p + 1) * n + n];
        let mut sum = 0.0f32;
        for t in 0..n {
            sum += (r0[t] + a * (r1[t] - r0[t])) * taps[t];
        }
        sum
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// The Kaiser window at `x` (-1 to 1 across it).
fn kaiser(x: f64, beta: f64) -> f64 {
    if x.abs() > 1.0 {
        return 0.0;
    }
    bessel0(beta * (1.0 - x * x).sqrt()) / bessel0(beta)
}

/// The modified Bessel function of the first kind, order 0 (its series).
fn bessel0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::within;

    /// At a whole sample the starting filter reads that sample alone; every row adds up to 1.
    #[test]
    fn whole_samples_read_themselves() {
        within(10, || {
            let k = Kernel::default();
            let taps: Vec<f32> = (0..16).map(|t| t as f32 * 0.1 - 0.4).collect();
            assert!((k.read(&taps, 0.0) - taps[7]).abs() < 1e-6);
            for p in 0..=k.phases {
                let sum: f32 = k.table[p * 16..p * 16 + 16].iter().sum();
                assert!((sum - 1.0).abs() < 1e-5);
            }
            assert!((k.read(&[0.5; 16], 0.37) - 0.5).abs() < 1e-6);
            let c = Kernel::cubic();
            assert!((c.read(&[0.0, 1.0, 2.0, 3.0], 0.5) - 1.5).abs() < 1e-6, "a straight line stays straight");
        });
    }

    /// A filter between two rates reaches 8 cycles of the lower half rate each side and passes a steady level.
    #[test]
    fn between_two_rates() {
        within(10, || {
            assert_eq!(Kernel::between(22_050, 48_000).half(), 8);
            assert_eq!(Kernel::between(44_100, 22_050).half(), 16);
            assert_eq!(Kernel::between(48_000, 22_050).half(), 18);
            let k = Kernel::between(48_000, 22_050);
            assert!((k.read(&[0.25; 36], 0.61) - 0.25).abs() < 1e-6);
            // A 15 kHz tone at 48,000 is cut (above 11,025): read at its own samples it comes out far quieter.
            let taps: Vec<f32> = (0..36).map(|n| (2.0 * PI * 15_000.0 * n as f64 / 48_000.0).cos() as f32).collect();
            assert!(k.read(&taps, 0.0).abs() < 0.01);
        });
    }
}
