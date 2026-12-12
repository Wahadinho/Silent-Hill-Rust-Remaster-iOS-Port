// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound: Original on the device: the one rate match from the game's samples (44,100 a second of the game's time,
//! 737 or 738 a step, as Original's renderer makes them) to the device's output samples (its own rate, on its own
//! clock). The game is paced by the screen and the sound device by its own crystal, so the two rates part by a few
//! parts in a million and the steps come in bursts (a screen callback's steps at once). This is the only thing between
//! the made samples and the device:
//!
//! - **The filter**: a windowed sinc read at any point between the game's samples (`TAPS` taps, a Kaiser window, the
//!   band kept to 20 kHz flat, `PHASES` rows a sample with a straight line between two). The same numbers for the
//!   left and the right at every output sample, so a difference of a few samples between the two sides (the depth of
//!   the console's two-copy notes) comes out exactly as it went in. The level is the game's: a sample of the game's at
//!   full scale comes out at full scale (Version 1 handed its device its samples / 32,768 and nothing else).
//! - **The rate**: the real one. The samples kept ahead of the point read are measured at every block (smoothed over
//!   `SMOOTH`) and the step between two output samples is the nominal one (44,100 over the device's rate) times
//!   1 + a correction that holds them at `AHEAD` (a slow loop, a few parts in a million at most in practice; never
//!   more than `MOST`): no drift over hours, and nothing heard of it (a part in a million is a millionth of a tone).
//! - **A gap** (the game's steps stopped longer than what is kept ahead: a stall, the game away): the sound fades out
//!   on the last samples it has (`FADE`), and once the steps come again and `AHEAD` is kept again it fades in from the
//!   game's sample that keeps `AHEAD` (the ones made meanwhile, the stall's, are let go: the sound stays with the game,
//!   as the hold keeps Clear's streams with it). Never a jump without a fade, nothing added.
//! - **An excess** (the device asked for no block for a while as the game's steps came on: the Mac moving its output):
//!   more kept ahead than the slow loop could take back in seconds is let go the same way, a fade out and in, so the
//!   sound stays with the game instead of behind it for minutes.
//!
//! Every number here is ours, none fitted to anything: the filter's for being transparent (nothing above the 16-bit
//! samples' own noise floor: its check, `transparent`), the loop's for holding the rate steady and slow.

use std::f64::consts::PI;

/// The rate the game's samples are made at (Version 1's, the console's).
pub const IN_RATE: u32 = 44_100;
/// Taps each side of the point read.
const HALF: usize = 64;
const TAPS: usize = 2 * HALF;
/// Rows of the filter between two of the game's samples (read between two rows in a straight line).
const PHASES: usize = 1024;
/// The band kept flat (Hz), and where the filter stops (the game's own half rate): its cut is between the two.
const PASS: f64 = 20_000.0;
const STOP: f64 = 22_050.0;
/// The Kaiser window's shape.
const BETA: f64 = 10.0;
/// The game's samples kept ahead of the point read, held there on average (seconds): what the steps' own beat on the
/// screen needs (a step's 16.7 ms coming at once, a refresh later now and then at 60 Hz), a device block and a fade
/// beside it, and a game frame's room for a step a whole frame late (a hitch of 16.7 ms rides through; a longer one is a
/// faded gap). Measured on the two clocks with 2 ms of jitter each (the checks `sweep`, `hitches`): the least with no
/// gap at 60 and 120 Hz is 40 ms; 55 ms rides a frame's hitch on both, even on the 60 Hz screen's own beat; a game call
/// is then heard about 47 ms after it (the median), within Clear's 50 ms room (window.rs) when its start lines up.
pub const AHEAD: f64 = 0.055;
/// How long the samples kept ahead are smoothed over before the loop reads them (seconds).
const SMOOTH: f64 = 4.0;
/// The loop: the correction for each of the game's samples off `AHEAD` (proportional: a millisecond off, 22 parts in a
/// million), and for each second it stays off (the integral, which comes to hold the clocks' own difference). Slow on
/// purpose (about two minutes, without overshoot): the clocks' difference never changes, and the steps' own pattern on
/// the device's blocks (a slow beat between the screen's refreshes and the device's blocks) is not followed.
const KP: f64 = 5.0e-7;
const KI: f64 = 3.0e-9;
/// The most the rate is ever corrected by (2,000 parts in a million, 3.5 cents: two clocks never part that far).
const MOST: f64 = 0.002;
/// The fade at a gap's start and end (seconds).
pub const FADE: f64 = 0.005;
/// An excess: what is kept ahead (smoothed) more than `AHEAD` by more than a device block's worth (the steps' own beat on
/// the blocks moves it that much) and what the loop can take back at its most over the time it smooths over (`MOST` for
/// `SMOOTH`: 8 ms more). Only a device that asked for no block for a while as the game's steps came makes one (the Mac
/// moving its output): the stall's samples are let go with a fade, as at a gap, so the sound stays with the game (the
/// loop is for the clocks' difference, a few samples a second).
const EXCESS: f64 = MOST * SMOOTH;/// The game's samples the rate match can hold (about 1.5 s); a ring, written twice over its first `TAPS` so a read of
/// `TAPS` from anywhere is one straight run.
const RING: usize = 1 << 16;

/// What the rate match has done, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// The game's samples handed in, and played (read past).
    pub taken: u64,
    /// Gaps: fades out because the game's samples ran out, and the game's samples let go at the start after one (or
    /// after the device stood still).
    pub gaps: u64,
    pub let_go: u64,
    /// Excesses let go (with a fade: the device asked for no block for a while as the game's steps came).
    pub excess: u64,
    /// The game's samples let go because the ring was full (never in play: the keeper plays the steps on while no device
    /// does).
    pub overflow: u64,
    /// The correction now, and the most and least it has been while playing (parts of one).
    pub correction: f64,
    pub most_correction: f64,
    pub least_correction: f64,
    /// The game's samples kept ahead at the last block (smoothed), and the fewest and most seen at a block's start
    /// while playing (unsmoothed).
    pub ahead: f64,
    pub fewest_ahead: f64,
    pub most_ahead: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Not in use (Clear): nothing is read.
    Off,
    /// Waiting for `AHEAD` to be there (at the start, after a gap): silence.
    Waiting,
    /// Playing, at `level` (rising after a start).
    Playing { level: f32 },
}

/// The rate match.
pub struct RateMatch {
    out_rate: u32,
    /// The filter, `PHASES + 1` rows of `TAPS`, and each row's difference to the next.
    rows: Vec<f32>,
    steps: Vec<f32>,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The game's samples written so far (counted forever), and the point read: `at` + `frac`.
    written: u64,
    at: u64,
    frac: f64,
    nominal: f64,
    correction: f64,
    integral: f64,
    smoothed: f64,
    ahead: f64,
    fade: f32,
    state: State,
    counts: Counts,
    /// A check's own record of every sample handed in (never the game's: none).
    pub record: Option<Vec<[i16; 2]>>,
    /// A check's own record of the last block: each output sample's point read and level (never the game's: none).
    pub(crate) check: Option<Vec<(f64, f32)>>,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, q) = (1.0, 1.0, x * x / 4.0);
    for k in 1..200 {
        term *= q / (k as f64 * k as f64);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

impl RateMatch {
    /// For a device at `out_rate` output samples a second.
    pub fn new(out_rate: u32) -> RateMatch {
        // The band: to 20 kHz flat and stopping at the game's half rate, or within the device's own half rate when it is
        // lower.
        let half_rate = f64::from(IN_RATE.min(out_rate)) / 2.0;
        let (pass, stop) = (PASS.min(half_rate * PASS / STOP), STOP.min(half_rate));
        let cut = (pass + stop) / 2.0 / f64::from(IN_RATE);
        let i0 = bessel_i0(BETA);
        let h = |t: f64| -> f64 {
            let r = t / HALF as f64;
            if r.abs() >= 1.0 {
                return 0.0;
            }
            let x = 2.0 * cut * t;
            let sinc = if x.abs() < 1e-12 { 1.0 } else { (PI * x).sin() / (PI * x) };
            2.0 * cut * sinc * bessel_i0(BETA * (1.0 - r * r).sqrt()) / i0
        };
        // Row p: the weights for a point p / PHASES past a sample; tap k is the sample HALF - 1 - k before it.
        let mut rows = vec![0.0f64; (PHASES + 1) * TAPS];
        for p in 0..=PHASES {
            let phase = p as f64 / PHASES as f64;
            for k in 0..TAPS {
                rows[p * TAPS + k] = h(phase + (HALF - 1) as f64 - k as f64);
            }
        }
        let steps = (0..PHASES * TAPS).map(|i| (rows[i + TAPS] - rows[i]) as f32).collect();
        let rows = rows.into_iter().map(|w| w as f32).collect();
        let nominal = f64::from(IN_RATE) / f64::from(out_rate);
        RateMatch {
            out_rate,
            rows,
            steps,
            left: vec![0.0; RING + TAPS],
            right: vec![0.0; RING + TAPS],
            written: 0,
            at: 0,
            frac: 0.0,
            nominal,
            correction: 0.0,
            integral: 0.0,
            smoothed: 0.0,
            ahead: AHEAD * f64::from(IN_RATE),
            fade: (1.0 / (FADE * f64::from(out_rate))) as f32,
            state: State::Off,
            counts: Counts { least_correction: 0.0, fewest_ahead: f64::INFINITY, ..Counts::default() },
            record: None,
            check: None,
        }
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// In use from now (Original): silent until `AHEAD` is there, then fading in.
    pub fn start(&mut self) {
        if self.state == State::Off {
            self.state = State::Waiting;
        }
    }

    /// Not in use (Clear): every sample it holds let go, so nothing of now is heard at the next start.
    pub fn stop(&mut self) {
        self.state = State::Off;
        self.at = self.written;
        self.frac = 0.0;
    }

    /// Playing (not waiting for samples, not off).
    pub fn playing(&self) -> bool {
        matches!(self.state, State::Playing { .. })
    }

    /// The point read now, in the game's samples handed in (for a check's timing).
    pub fn point(&self) -> f64 {
        self.at as f64 + self.frac
    }

    /// The step between two output samples now (the game's samples).
    pub fn step(&self) -> f64 {
        self.nominal * (1.0 + self.correction)
    }

    /// The game's samples handed in so far.
    pub fn written(&self) -> u64 {
        self.written
    }

    fn held(&self) -> f64 {
        self.written as f64 - self.point()
    }
    /// The game's samples `pairs`, as made, after the ones before.
    pub fn push(&mut self, pairs: &[[i16; 2]]) {
        if let Some(r) = &mut self.record {
            r.extend_from_slice(pairs);
        }
        self.counts.taken += pairs.len() as u64;
        for p in pairs {
            let i = (self.written as usize) & (RING - 1);
            let (l, r) = (f32::from(p[0]) / 32_768.0, f32::from(p[1]) / 32_768.0);
            self.left[i] = l;
            self.right[i] = r;
            if i < TAPS {
                self.left[RING + i] = l;
                self.right[RING + i] = r;
            }
            self.written += 1;
        }
        // Never more than the ring holds, a read's taps and a block beside: the oldest let go (counted).
        let most = (RING - 2 * TAPS - 8192) as f64;
        if self.held() > most {
            let over = (self.held() - most).ceil() as u64;
            self.at += over;
            self.counts.overflow += over;
            if self.playing() {
                self.state = State::Waiting;
                self.counts.gaps += 1;
            }
        }
    }

    /// The device stood still (none played, the keeper's): everything but `AHEAD` let go; it fades in when it plays.
    pub fn unheard(&mut self) {
        if self.state == State::Off {
            return;
        }
        self.state = State::Waiting;
        let keep = self.ahead;
        if self.held() > keep {
            let go = self.held() - keep;
            self.counts.let_go += go.floor() as u64;
            self.skip(go);
        }
    }

    fn skip(&mut self, by: f64) {
        let p = self.frac + by;
        self.at += p.floor() as u64;
        self.frac = p - p.floor();
    }

    /// One output sample at the point read (it must be held).
    #[inline]
    fn one(&self) -> (f32, f32) {
        let x = self.frac * PHASES as f64;
        let p = (x as usize).min(PHASES - 1);
        let t = (x - p as f64) as f32;
        let row = &self.rows[p * TAPS..(p + 1) * TAPS];
        let step = &self.steps[p * TAPS..(p + 1) * TAPS];
        let first = (self.at + 1 - HALF as u64) as usize & (RING - 1);
        let (l, r) = (&self.left[first..first + TAPS], &self.right[first..first + TAPS]);
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for k in 0..TAPS {
            let w = row[k] + t * step[k];
            a += w * l[k];
            b += w * r[k];
        }
        (a, b)
    }

    /// The next block: `out` (left, right in turn) filled at the device's rate.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if let Some(c) = &mut self.check {
            c.clear();
        }
        let n = out.len() / 2;
        if self.state == State::Off || n == 0 {
            return;
        }
        let dt = n as f64 / f64::from(self.out_rate);
        // At the start, and after a gap: once AHEAD is there and a block beside, from the sample that keeps AHEAD.
        if self.state == State::Waiting {
            let need = self.ahead + n as f64 * self.nominal * (1.0 + MOST) + HALF as f64 + 2.0;
            if self.held() < need {
                return;
            }
            let go = self.held() - self.ahead;
            // (At the very start there is nothing before the first sample: the taps read silence there.)
            self.counts.let_go += go.floor() as u64;
            self.skip(go);
            self.smoothed = self.ahead;
            self.state = State::Playing { level: 0.0 };
        }
        // The loop, once a block.
        let held = self.held();
        let a = 1.0 - (-dt / SMOOTH).exp();
        self.smoothed += a * (held - self.smoothed);
        let off = self.smoothed - self.ahead;
        // The integral stands while the correction sits at its bound and the off would push it further (no windup).
        let wanted = KP * off + self.integral;
        if wanted.abs() < MOST || wanted.signum() != off.signum() {
            self.integral = (self.integral + KI * off * dt).clamp(-MOST, MOST);
        }
        self.correction = (KP * off + self.integral).clamp(-MOST, MOST);
        let excess = off > n as f64 * self.nominal + EXCESS * f64::from(IN_RATE);
        let step = self.nominal * (1.0 + self.correction);
        let c = &mut self.counts;
        c.correction = self.correction;
        c.most_correction = c.most_correction.max(self.correction);
        c.least_correction = c.least_correction.min(self.correction);
        c.ahead = self.smoothed;
        c.fewest_ahead = c.fewest_ahead.min(held);
        c.most_ahead = c.most_ahead.max(held);
        // The output samples the samples held can make (each needs HALF past its point), and a fade's worth left after
        // this block; else the block ends in a fade out on the last of them. An excess ends the block in a fade out too,
        // and the next lets it go (`Waiting`).
        let limit = self.written as f64 - HALF as f64 - 1.0;
        let can = ((limit - self.point()) / step).floor().max(0.0) as usize;
        let fade_len = (FADE * f64::from(self.out_rate)).ceil() as usize;
        let short = can < n + fade_len;
        let (play, fading_from) = if short {
            (n.min(can), Some(n.min(can).saturating_sub(fade_len)))
        } else if excess {
            (n, Some(n.saturating_sub(fade_len)))
        } else {
            (n, None)
        };
        let State::Playing { mut level } = self.state else { return };
        for k in 0..play {
            let (l, r) = self.one();
            if let Some(from) = fading_from
                && k >= from
            {
                level = (level - self.fade).max(0.0);
            } else {
                level = (level + self.fade).min(1.0);
            }
            out[2 * k] = l * level;
            out[2 * k + 1] = r * level;
            let point = self.point();
            if let Some(c) = &mut self.check {
                c.push((point, level));
            }
            self.skip(step);
        }
        if fading_from.is_some() {
            self.state = State::Waiting;
            if short {
                self.counts.gaps += 1;
            } else {
                self.counts.excess += 1;
            }
        } else {
            self.state = State::Playing { level };
        }
    }
}

#[cfg(test)]
mod tests;
