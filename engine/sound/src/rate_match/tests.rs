// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The rate match's checks (no device): transparent (level, the two sides' timing, nothing above the 16-bit floor),
//! and the long run on the screen's and the device's clocks (no drift, no gap, no growth; the delay beside Clear's).

use std::f64::consts::TAU;

use super::*;

const OUT: u32 = 48_000;

/// A test signal: tones (frequency, amplitude, phase), the right side \`lag\` of the game's samples behind the left.
#[derive(Clone)]
struct Signal {
    tones: Vec<(f64, f64, f64)>,
    lag: f64,
}

impl Signal {
    fn at(&self, x: f64) -> f64 {
        self.tones.iter().map(|&(f, a, p)| a * (TAU * f * x / f64::from(IN_RATE) + p).sin()).sum()
    }

    fn pair(&self, x: f64) -> (f64, f64) {
        (self.at(x), self.at(x - self.lag))
    }

    fn made(&self, n: u64) -> [i16; 2] {
        let (l, r) = self.pair(n as f64);
        [(l * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16, (r * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16]
    }
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-300).log10()
}

/// The filter read at \`points\` over a ring of \`signal\`, held as 16-bit (\`whole\`) or exactly: each side's error
/// against the signal itself at that point (RMS, of full scale), and the outputs.
fn read(signal: &Signal, whole: bool, points: &[f64]) -> ([f64; 2], Vec<(f32, f32)>) {
    let mut m = RateMatch::new(OUT);
    let last = points.last().copied().unwrap_or(0.0) as u64 + HALF as u64 + 2;
    assert!(last < RING as u64);
    for n in 0..last {
        if whole {
            m.push(&[signal.made(n)]);
        } else {
            let (l, r) = signal.pair(n as f64);
            let i = n as usize;
            (m.left[i], m.right[i]) = (l as f32, r as f32);
            if i < TAPS {
                (m.left[RING + i], m.right[RING + i]) = (l as f32, r as f32);
            }
            m.written += 1;
        }
    }
    let (mut e, mut out) = ([0.0f64; 2], Vec::with_capacity(points.len()));
    for &x in points {
        m.at = x.floor() as u64;
        m.frac = x - x.floor();
        let (l, r) = m.one();
        let (il, ir) = signal.pair(x);
        e[0] += (f64::from(l) - il).powi(2);
        e[1] += (f64::from(r) - ir).powi(2);
        out.push((l, r));
    }
    (e.map(|s| (s / points.len() as f64).sqrt()), out)
}

/// Points as the device reads them: from \`from\`, \`n\` of them, the step at 48,000 off by \`ppm\`.
fn points(from: f64, n: usize, ppm: f64) -> Vec<f64> {
    let step = f64::from(IN_RATE) / f64::from(OUT) * (1.0 + ppm * 1e-6);
    (0..n).map(|k| from + k as f64 * step).collect()
}

/// The 16-bit samples' own noise, after the filter: the error of a filter read of the 16-bit signal that adds nothing
/// (its RMS, of full scale), the quantisation's step over the root of 12 kept to the band.
fn floor_16() -> f64 {
    (1.0 / 32_768.0) / 12f64.sqrt()
}

/// Transparent: the level of every tone to 20 kHz within 0.01 dB; the filter's own error (exact samples in) far under
/// the 16-bit floor; with the game's 16-bit samples, nothing above that floor; the two sides 3 samples apart in, 3 apart
/// out, to the floor.
#[test]
fn transparent() {
    let pts = points(200.0, 40_000, 137.0);
    // The level, tone by tone (each fitted at the points read).
    let mut worst_level: f64 = 0.0;
    for f in [20.0, 100.0, 997.0, 5_000.0, 10_000.0, 15_000.0, 18_000.0, 19_000.0, 20_000.0] {
        let s = Signal { tones: vec![(f, 0.5, 0.3)], lag: 0.0 };
        let (_, out) = read(&s, false, &pts);
        let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (&x, &(l, _)) in pts.iter().zip(&out) {
            let w = TAU * f * x / f64::from(IN_RATE) + 0.3;
            let (sn, cs) = w.sin_cos();
            ss += sn * sn;
            sc += sn * cs;
            cc += cs * cs;
            ys += f64::from(l) * sn;
            yc += f64::from(l) * cs;
        }
        let det = ss * cc - sc * sc;
        let (a, b) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
        let level = db((a * a + b * b).sqrt() / 0.5);
        eprintln!("level {f:>7} Hz: {level:+.5} dB (phase {:+.2e} rad)", b.atan2(a));
        worst_level = worst_level.max(level.abs());
    }
    assert!(worst_level < 0.01, "level off by {worst_level} dB");
    // A tone at nearly full scale, low and high, and many at once; the right 3 samples behind.
    for tones in [vec![(997.0, 0.89, 0.0)], vec![(15_013.0, 0.89, 0.0)], vec![(110.0, 0.2, 0.1), (1_234.0, 0.2, 1.0), (7_777.0, 0.2, 2.0), (17_500.0, 0.2, 3.0)]] {
        let s = Signal { tones, lag: 3.0 };
        let (own, _) = read(&s, false, &pts);
        let (whole, _) = read(&s, true, &pts);
        let floor = floor_16();
        eprintln!(
            "{:?}: the filter's own error L {:.1} R {:.1} dBFS; with 16-bit samples L {:.1} R {:.1} dBFS; the 16-bit floor {:.1} dBFS",
            s.tones.iter().map(|t| t.0).collect::<Vec<_>>(),
            db(own[0]),
            db(own[1]),
            db(whole[0]),
            db(whole[1]),
            db(floor)
        );
        for side in 0..2 {
            assert!(db(own[side]) < db(floor) - 12.0, "the filter's own error");
            assert!(db(whole[side]) < db(floor) + 0.5, "above the 16-bit floor");
        }
    }
}

/// The run's settings.
#[derive(Clone, Copy, Debug)]
struct Run {
    minutes: f64,
    /// The screen's refreshes a second (a step at the first callback its frame is due by, as the engine's loop).
    screen: f64,
    /// The device: its block and how many parts in a million its clock is fast.
    block: usize,
    ppm: f64,
    /// The game's first step this long after the device's first block (seconds).
    start: f64,
    /// Every \`hitch_every\` seconds the screen stops calling for \`hitch\` seconds (the game catches up after, at most 4
    /// frames; past that it drops the time, as the engine's clock).
    hitch_every: f64,
    hitch: f64,
    /// What is kept ahead (seconds: `AHEAD` in the game).
    ahead: f64,
    /// The screen's callbacks and the device's blocks each this much late at most (seconds, at random).
    jitter: f64,
    /// The device asks for no block from `pause.0` for `pause.1` seconds (the Mac moving its output), the game stepping
    /// on; none: (0, 0).
    pause: (f64, f64),
}

#[derive(Debug, Default)]
struct Report {
    gaps: u64,
    let_go: u64,
    overflow: u64,
    excess: u64,
    worst_error: f64,
    correction_end: f64,
    /// The correction's least and most after the first minute (parts of one), and its mean over the second half.
    correction_range: [f64; 2],
    correction_mean: (f64, u64),
    /// What is kept ahead (smoothed), summed over the blocks of the second half.
    ahead_mean: (f64, u64),
    /// When each gap came (seconds of the device).
    gap_times: Vec<f64>,
    ahead_end_ms: f64,
    fewest_ahead_ms: f64,
    most_ahead_ms: f64,
    /// The most kept ahead at a block's start (unsmoothed) from two seconds after the device's pause (ms).
    most_ahead_after_ms: f64,
    /// A game call's delay to its output sample (ms): Original's, Clear's (its renderer's rule, the window's 50 ms room).
    original_ms: Vec<f64>,
    clear_ms: Vec<f64>,
}

impl Report {
    fn ahead_mean_ms(&self) -> f64 {
        self.ahead_mean.0 / self.ahead_mean.1.max(1) as f64
    }
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

/// The game and the device on their two clocks, as in the window: the game's steps on the screen's (the engine's
/// game clock, 16,717,562 ns a frame, up to 4 frames caught up), each bringing the samples of its frame (737 or 738);
/// the device's blocks on its own. What the device plays is held against the signal itself at every sample it reads.
fn run(r: Run) -> Report {
    let frame = 16_717_562e-9;
    let made_by = |f: u64| -> u64 { (f as u128 * 16_717_562u128 * 44_100u128).div_ceil(1_000_000_000) as u64 };
    let signal = Signal { tones: vec![(441.0, 0.3, 0.0), (5_000.0, 0.2, 1.0)], lag: 3.0 };
    let mut m = RateMatch::new(OUT);
    m.ahead = r.ahead * f64::from(IN_RATE);
    m.check = Some(Vec::new());
    m.start();
    let (end, period) = (r.minutes * 60.0, r.block as f64 / (f64::from(OUT) * (1.0 + r.ppm * 1e-6)));
    let mut out = vec![0.0f32; 2 * r.block];
    let mut rep = Report { fewest_ahead_ms: f64::INFINITY, correction_range: [f64::INFINITY, f64::NEG_INFINITY], ..Report::default() };
    // The screen: callbacks every refresh from the game's start; the game's clock (FrameClock's rule); the steps sent
    // and not yet taken by the device (when sent, its first sample's number).
    let refresh = 1.0 / r.screen;
    let (mut callback, mut next_due, mut frames) = (0u64, None::<f64>, 0u64);
    let mut sent: Vec<(f64, u64)> = Vec::new();
    let mut queue: std::collections::VecDeque<(f64, Vec<[i16; 2]>)> = Default::default();
    let mut block = 0u64;
    // Clear's timeline: frame f's call at its sample 38 of 44,100 lands on the device's sample
    // round((f x frame + 38 / 44,100) x 48,000) + 50 ms, or where the block stands when it comes later.
    let reserve = (0.050 * f64::from(OUT)).round();
    let mut clear_pending: Vec<(f64, f64)> = Vec::new();
    // A steady random draw (the same every run): each callback's and block's own lateness.
    let late = |n: u64, salt: u64| -> f64 {
        let x = (n ^ (salt << 40)).wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((x >> 11) as f64 / (1u64 << 53) as f64) * r.jitter
    };
    loop {
        let t_cb = r.start + callback as f64 * refresh + late(callback, 1);
        let t_block = block as f64 * period + late(block, 2);
        if t_cb.min(t_block) >= end {
            break;
        }
        if t_cb <= t_block {
            let in_hitch = r.hitch_every > 0.0 && (t_cb % r.hitch_every) < r.hitch && t_cb > r.hitch_every;
            if !in_hitch {
                let show = t_cb + refresh;
                let mut due = *next_due.get_or_insert(t_cb);
                while due <= show {
                    let start = if show - due > 4.0 * frame { show } else { due };
                    next_due = Some(start + frame);
                    let (a, b) = (made_by(frames), made_by(frames + 1));
                    let pairs: Vec<[i16; 2]> = (a..b).map(|n| signal.made(n)).collect();
                    sent.push((t_cb, a + 38));
                    clear_pending.push((t_cb, ((frames as f64 * frame + 38.0 / 44_100.0) * f64::from(OUT)).round() + reserve));
                    queue.push_back((t_cb, pairs));
                    frames += 1;
                    due = next_due.unwrap();
                }
            }
            callback += 1;
        } else {
            // The device's block: the steps sent before it, then the block (none while it pauses: they wait).
            if r.pause.1 > 0.0 && t_block >= r.pause.0 && t_block < r.pause.0 + r.pause.1 {
                block += 1;
                continue;
            }
            let here = (block * r.block as u64) as f64;
            while queue.front().is_some_and(|(t, _)| *t <= t_block) {
                let (_, pairs) = queue.pop_front().unwrap();
                m.push(&pairs);
            }
            for (t_sent, at) in clear_pending.drain(..) {
                rep.clear_ms.push(((at.max(here) - here) / f64::from(OUT) + t_block - t_sent) * 1000.0);
            }
            let x0 = m.point();
            if t_block > r.pause.0 + r.pause.1 + 2.0 && m.playing() {
                rep.most_ahead_after_ms = rep.most_ahead_after_ms.max(m.held() / 44.1);
            }
            let gaps_before = m.counts().gaps;
            m.render(&mut out);
            if m.counts().gaps > gaps_before {
                rep.gap_times.push(t_block);
            }            let step = m.step();
            // Every output sample against the signal itself at the point it read, at the level it was given.
            for (k, &(x, level)) in m.check.as_ref().expect("checked").iter().enumerate() {
                let (il, ir) = signal.pair(x);
                let level = f64::from(level);
                let e = (f64::from(out[2 * k]) - il * level).abs().max((f64::from(out[2 * k + 1]) - ir * level).abs());
                rep.worst_error = rep.worst_error.max(e);
                if t_block > end / 2.0 && k == 0 {
                    rep.correction_mean.0 += m.step() / m.nominal - 1.0;
                    rep.correction_mean.1 += 1;
                    rep.ahead_mean.0 += m.counts().ahead / 44.1;
                    rep.ahead_mean.1 += 1;
                }
                if t_block > 60.0 {
                    rep.correction_range[0] = rep.correction_range[0].min(m.step() / m.nominal - 1.0);
                    rep.correction_range[1] = rep.correction_range[1].max(m.step() / m.nominal - 1.0);
                }
            }
            // A game call's sample: when the point reaches it.
            sent.retain(|&(t_sent, n)| {
                let (from, to) = (x0, m.point());
                if (n as f64) < to && (n as f64) >= from && m.playing() {
                    let t = t_block + (n as f64 - from) / step / f64::from(OUT);
                    rep.original_ms.push((t - t_sent) * 1000.0);
                    false
                } else {
                    (n as f64) >= from
                }
            });
            block += 1;
        }
    }
    let c = m.counts();
    rep.gaps = c.gaps;
    rep.let_go = c.let_go;
    rep.overflow = c.overflow;
    rep.excess = c.excess;
    rep.correction_end = c.correction * 1e6;
    rep.ahead_end_ms = c.ahead / 44.1;
    rep.fewest_ahead_ms = c.fewest_ahead / 44.1;
    rep.most_ahead_ms = c.most_ahead / 44.1;
    rep
}

fn say(name: &str, r: Run, mut rep: Report) -> Report {
    eprintln!("  gaps at {:?}", rep.gap_times);
    let (o, c) = (median(&mut rep.original_ms), median(&mut rep.clear_ms));
    let (omax, cmax) = (rep.original_ms.last().copied().unwrap_or(0.0), rep.clear_ms.last().copied().unwrap_or(0.0));
    eprintln!(
        "{name}: {r:?}\n  gaps {} excess {} let go {} overflow {}; worst error {:.1} dBFS; correction at the end {:+.1} ppm (after the first minute {:+.1} to {:+.1}, mean over the second half {:+.1}); kept ahead {:.2} ms (mean over the second half {:.2}, fewest {:.2}, most {:.2})\n  a game call to its sample: Original median {o:.1} ms (most {omax:.1}); Clear median {c:.1} ms (most {cmax:.1})",
        rep.gaps,
        rep.excess,
        rep.let_go,
        rep.overflow,
        db(rep.worst_error),
        rep.correction_end,
        rep.correction_range[0] * 1e6,
        rep.correction_range[1] * 1e6,
        rep.correction_mean.0 / rep.correction_mean.1.max(1) as f64 * 1e6,
        rep.ahead_end_ms,
        rep.ahead_mean_ms(),
        rep.fewest_ahead_ms,
        rep.most_ahead_ms
    );
    rep
}

/// 25 minutes of game time on each kind of screen and device clock: one start, then no gap, nothing let go, the rate's
/// correction settled on the clocks' own difference, what is kept ahead where it started (no drift, no growth), every
/// sample the signal itself to the 16-bit floor; and the delay from a game call to its sample, Original's and Clear's.
#[test]
#[ignore = "25 minutes of sound, twice over (about a minute in release): cargo test --release -p engine-sound -- --ignored long_run"]
fn long_run() {
    let mut reps = Vec::new();
    for (screen, ppm, start) in [(120.0, 150.0, 0.5), (60.0, -150.0, 0.5), (120.0, -40.0, 0.0), (60.0, 20.0, 0.0)] {
        let r = Run { minutes: 25.0, screen, block: 512, ppm, start, hitch_every: 0.0, hitch: 0.0, ahead: AHEAD, jitter: 0.002, pause: (0.0, 0.0) };
        reps.push((ppm, say("long run", r, run(r))));
    }
    for (ppm, rep) in reps {
        assert_eq!((rep.gaps, rep.excess, rep.overflow), (0, 0, 0), "no gap");
        assert!(db(rep.worst_error) < -90.0, "the signal itself");
        let mean = rep.correction_mean.0 / rep.correction_mean.1 as f64 * 1e6;
        assert!((mean + ppm / (1.0 + ppm * 1e-6)).abs() < 3.0, "the clocks' difference: {mean}");
        assert!((rep.ahead_mean_ms() - AHEAD * 1000.0).abs() < 1.0, "no drift: {}", rep.ahead_mean_ms());
        assert!(rep.most_ahead_ms < AHEAD * 1000.0 + 30.0, "no growth");
    }
}

/// Hitches, on both screens with 2 ms of jitter on both clocks: the screen's calls stopping 16 ms (a game frame's
/// steps late, caught up after) every 7 s rides through without a gap; a stall of 300 ms (the time past 4 frames dropped by the game's clock)
/// is one gap each, faded, every sample the signal itself, and the sound goes on with the game after it.
#[test]
#[ignore = "minutes of sound: cargo test --release -p engine-sound -- --ignored hitches"]
fn hitches() {
    for screen in [60.0, 120.0] {
        let r = Run { minutes: 3.0, screen, block: 512, ppm: 80.0, start: 0.3, hitch_every: 7.0, hitch: 0.016, ahead: AHEAD, jitter: 0.002, pause: (0.0, 0.0) };
        let rep = say("hitch of a frame", r, run(r));
        assert_eq!((rep.gaps, rep.excess), (0, 0));
        assert!(db(rep.worst_error) < -90.0);
        let r = Run { hitch: 0.300, ..r };
        let rep = say("stall 300 ms", r, run(r));
        assert!(rep.gaps > 0 && rep.gaps <= (3.0 * 60.0 / 7.0) as u64 + 1, "a gap a stall");
        assert_eq!(rep.excess, 0, "no excess");
        assert!(db(rep.worst_error) < -90.0);
        // (Each stall starts again from AHEAD; the slow loop never settles between them, every 7 s.)
        assert!((rep.ahead_mean_ms() - AHEAD * 1000.0).abs() < 5.0, "with the game after each");
    }
}

/// The finding (S10): the device asks for no block for a quarter of a second (and less) while the game steps on (the
/// Mac moving its output: headphones in, AirPods connecting). Before, the steps' samples that piled up were kept and
/// only the slow loop could take them back, pinned at its most and winding up past it: the sound a quarter of a second
/// behind the game for two minutes, then faded gaps for many minutes. Now the excess is let go once with a fade: the
/// sound with the game again, no gap, the correction never at its bound, every sample the signal itself.
#[test]
fn a_device_pause_is_let_go() {
    for (screen, pause) in [(60.0, 0.25), (120.0, 0.25), (60.0, 0.15)] {
        let r = Run { minutes: 1.0, screen, block: 512, ppm: 80.0, start: 0.3, hitch_every: 0.0, hitch: 0.0, ahead: AHEAD, jitter: 0.002, pause: (10.0, pause) };
        let rep = say("a device pause", r, run(r));
        assert_eq!((rep.gaps, rep.excess, rep.overflow), (0, 1, 0), "the excess let go once, no gap");
        assert!(rep.most_ahead_after_ms < AHEAD * 1000.0 + 30.0, "behind the game: {:.1} ms kept ahead", rep.most_ahead_after_ms);
        assert!(rep.correction_range[0] > -MOST / 2.0 && rep.correction_range[1] < MOST / 2.0, "the loop at its bound");
        assert!(db(rep.worst_error) < -90.0);
    }
}

/// What is kept ahead against the screen and the gaps: the least that rides the screens' own beat, and each 10 ms more a
/// hitch it rides (a report, for choosing `AHEAD`).
#[test]
#[ignore = "a sweep: cargo test --release -p engine-sound -- --ignored sweep --nocapture"]
fn sweep() {
    for screen in [60.0, 120.0] {
        for ahead_ms in [35.0, 40.0, 45.0, 50.0, 60.0, 70.0] {
            for hitch in [0.0, 0.0167] {
                let r = Run { minutes: 1.0, screen, block: 512, ppm: 100.0, start: 0.5, hitch_every: if hitch > 0.0 { 5.0 } else { 0.0 }, hitch, ahead: ahead_ms / 1000.0, jitter: 0.002, pause: (0.0, 0.0) };
                let mut rep = run(r);
                let o = median(&mut rep.original_ms);
                eprintln!("sweep screen {screen} ahead {ahead_ms} ms hitch {:.1} ms: gaps {} delay median {o:.1} ms most {:.1}", hitch * 1000.0, rep.gaps, rep.original_ms.last().copied().unwrap_or(0.0));
            }
        }
    }
}
