// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Checks of Original's renderer without Version 1's traces (those are in `trace`).

use std::sync::Arc;

use std::sync::mpsc;
use std::time::Duration;

use super::{Command, Renderer, Set, Stamped};

/// Runs `f` and fails if it takes more than `seconds`.
pub(crate) fn within(seconds: u64, f: impl FnOnce() + Send + 'static) {
    let (done, wait) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        f();
        let _ = done.send(());
    });
    match wait.recv_timeout(Duration::from_secs(seconds)) {
        Ok(()) => worker.join().expect("the check"),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(e) = worker.join() {
                std::panic::resume_unwind(e);
            }
        }
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("past its deadline of {seconds} s"),
    }
}

/// One 16-byte block at word `at`: head (shift 0, filter 0, the marks), then 28 samples of `nibble`.
fn block(at: u32, marks: u8, nibble: u16) -> Command {
    let n = nibble & 0xF;
    let word = n | n << 4 | n << 8 | n << 12;
    let mut data = vec![u16::from(marks) << 8];
    data.extend([word; 7]);
    Command::Load { at, data: Arc::from(data) }
}

/// Voice 0 at full volumes, pitch 4,096, the fastest attack, started at sample 0.
fn one_voice(marks: u8) -> Vec<Stamped> {
    let s = |command| Stamped { at: 0, command };
    vec![
        s(block(0x1000, marks, 3)),
        s(Command::Switches { word: 0xC000 }),
        s(Command::Master { side: 0, word: 0x3FFF }),
        s(Command::Master { side: 1, word: 0x3FFF }),
        s(Command::Volume { voice: 0, side: 0, word: 0x3FFF }),
        s(Command::Volume { voice: 0, side: 1, word: 0x3FFF }),
        s(Command::Pitch { voice: 0, step: 0x1000 }),
        s(Command::Start { voice: 0, at: 0x1000 >> 2 }),
        s(Command::Envelope { voice: 0, second: false, word: 0x000F }),
        s(Command::Envelope { voice: 0, second: true, word: 0x0000 }),
        s(Command::Voices { set: Set::Start, bits: 1, mask: 0xFF_FFFF }),
    ]
}

#[test]
fn silence_at_first() {
    within(10, || {
        let mut r = Renderer::new();
        let mut out = Vec::new();
        r.render(2_000, &mut out);
        assert!(out.iter().all(|&p| p == [0, 0]));
        assert_eq!(r.made(), 2_000);
    });
}

/// A start takes effect at the end of its sample, then the voice waits 4 samples, then its envelope first steps up:
/// the first sound is 6 samples after the start's.
#[test]
fn a_voice_sounds_six_samples_after_its_start() {
    within(10, || {
        let mut r = Renderer::new();
        let mut out = Vec::new();
        r.run(&one_voice(0x07), 100, &mut out);
        assert!(out[..6].iter().all(|&p| p == [0, 0]), "{:?}", &out[..8]);
        assert!(out[6][0] > 0 && out[6][0] == out[6][1], "{:?}", &out[..8]);
        assert!(out[99][0] > out[6][0]);
        assert_eq!(r.ended() & 1, 1, "a looping block passed its end");
        assert_eq!(r.loop_at(0), 0x1000 >> 2);
    });
}

/// A last block not marked to keep on falls silent at once when the voice passes it, and the voice is marked ended.
#[test]
fn an_end_without_keep_on_falls_silent() {
    within(10, || {
        let mut r = Renderer::new();
        let mut out = Vec::new();
        r.run(&one_voice(0x01), 40, &mut out);
        assert!(out[20][0] > 0);
        assert_eq!(r.level(0), 0);
        assert_eq!(r.ended() & 1, 1);
        r.render(10, &mut out);
        assert_eq!(out[45], [0, 0]);
    });
}

/// A silent sector gives 7 samples at 44,100 for every 6 at 37,800, two sides or one; at 18,900, 7 for every 3, one less
/// the first time.
#[test]
fn a_sector_gives_its_samples_at_44100() {
    within(10, || {
        for (coding, pairs) in [(0x01, 2_352), (0x00, 4_704), (0x05, 4_703), (0x04, 9_407)] {
            let mut r = Renderer::new();
            r.apply(&Command::StreamSector { coding, data: Arc::from(vec![0u8; 18 * 128]), mix: [128, 0, 128, 0], muted: false });
            assert_eq!(r.queued().len(), pairs, "coding {coding:02X}");
        }
    });
}

/// The drive's mix: full is 128; each side's part cut by 7 bits; the sums held to 16 bits; muted is silence.
#[test]
fn the_drive_mix() {
    use super::stream::mixed;
    assert_eq!(mixed([128, 0, 128, 0], false, 1_000, -2_000), [1_000, -2_000]);
    assert_eq!(mixed([127, 0, 127, 0], false, 1_000, -2_000), [992, -1_985]);
    assert_eq!(mixed([128, 128, 128, 128], false, 30_000, 30_000), [32_767, 32_767]);
    assert_eq!(mixed([128, 0, 128, 0], true, 1_000, 1_000), [0, 0]);
}
