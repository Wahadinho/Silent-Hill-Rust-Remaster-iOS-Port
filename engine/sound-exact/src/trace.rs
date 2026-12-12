// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The proof against Version 1 (test only). Version 1's own traces, every input its sound took in a run on the sample it
//! took effect (the kept runs in work/sound-exact/v1, described in its FORMAT.txt), turned into this renderer's
//! commands and fed through it, give Version 1's whole sound bit for bit, and every value the game read back.
//!
//! SH_SOUND_TRACES: the folder of the runs (NAME/trace.txt or trace.txt.xz, NAME/sound.raw or sound.raw.xz; .xz is read
//! through the system's xz); without it the check is skipped. SH_SOUND_RUNS: which runs (default cafe,street,park).
//! SH_DISC: the disc's .cue: the stream's sectors are then read from the disc and decoded here, each sector's pairs
//! checked against the trace's; without it the trace's own pairs are queued.
//!
//! A trace line is a sample, a kind and its fields (hex unless said): W a write (offset, value), R a read (offset, the
//! value the game got), U sound data into memory (address, word count in decimal, where from, the words), X a stream
//! sector (sector number in decimal, file, channel, submode, coding, mix, muted, its sample, pairs or "-"), C the pairs
//! it queued (its sample and count in decimal, the pairs), F a block of samples handed out (field, count).

use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Command, Renderer, Set, WRAP};

/// A sector on the disc, and where a sector's sound starts in it.
const SECTOR: u64 = 2_352;
const SOUND_AT: usize = 24;
/// The traces count sectors from the disc's very start, 150 sectors (two seconds) before the image's first.
const LEAD_IN: u64 = 150;

fn open(path: &Path) -> Box<dyn BufRead> {
    if path.extension().is_some_and(|e| e == "xz") {
        let child = Process::new("xz").arg("-dc").arg(path).stdout(Stdio::piped()).spawn().expect("xz");
        Box::new(BufReader::with_capacity(1 << 20, child.stdout.expect("xz's output")))
    } else {
        Box::new(BufReader::with_capacity(1 << 20, File::open(path).expect("a trace file")))
    }
}

fn find(dir: &Path, name: &str) -> PathBuf {
    let plain = dir.join(name);
    if plain.exists() { plain } else { dir.join(format!("{name}.xz")) }
}

/// The disc image named by a .cue (its first FILE line), or the path itself when it is not a .cue.
fn image_of(cue: &Path) -> PathBuf {
    if cue.extension().is_none_or(|e| e != "cue") {
        return cue.to_path_buf();
    }
    let text = std::fs::read_to_string(cue).expect("the .cue");
    let name = text.lines().find_map(|l| l.trim().strip_prefix("FILE \"")?.split('"').next()).expect("a FILE line");
    cue.parent().expect("the .cue's folder").join(name)
}

fn hex(field: &str) -> u32 {
    u32::from_str_radix(field, 16).unwrap_or_else(|_| panic!("hex: {field}"))
}

/// What one run gave.
#[derive(Default)]
struct Report {
    name: String,
    samples: usize,
    expected: usize,
    first_wrong: Option<(usize, [i16; 2], [i16; 2])>,
    wrong: usize,
    reads: usize,
    wrong_reads: Vec<String>,
    sectors: usize,
    wrong_sectors: Vec<String>,
    rendering: Duration,
}

impl Report {
    fn equal(&self) -> bool {
        self.samples == self.expected && self.wrong == 0 && self.wrong_reads.is_empty() && self.wrong_sectors.is_empty()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let seconds = self.samples as f64 / 44_100.0;
        writeln!(
            f,
            "{}: {} samples ({} expected), {} differ{}; {} reads, {} wrong; {} sectors decoded, {} wrong; {}",
            self.name,
            self.samples,
            self.expected,
            self.wrong,
            self.first_wrong.map(|(i, a, b)| format!(" (first at {i}: ours {a:?}, Version 1 {b:?})")).unwrap_or_default(),
            self.reads,
            self.wrong_reads.len(),
            self.sectors,
            self.wrong_sectors.len(),
            if self.equal() { "EQUAL" } else { "DIFFERENT" },
        )?;
        write!(
            f,
            "  rendering {:.2} s for {:.1} s of sound: {:.2} ms a second of sound",
            self.rendering.as_secs_f64(),
            seconds,
            self.rendering.as_secs_f64() * 1000.0 / seconds.max(1e-9)
        )?;
        for line in self.wrong_reads.iter().chain(&self.wrong_sectors).take(12) {
            write!(f, "\n  {line}")?;
        }
        Ok(())
    }
}

/// Turns trace lines into commands, keeping what the renderer has no reason to hold: the words as last written (read
/// back as they are), the transfer place, the stream's last sector.
struct Adapter {
    written: [u16; 256],
    transfer: u32,
    disc: Option<File>,
    last_sector: Option<u64>,
    /// The pairs the last decoded sector queued, to check against the trace's.
    fresh: Option<Vec<[i16; 2]>>,
}

impl Adapter {
    fn write(&mut self, offset: u32, value: u16) -> Option<Command> {
        let v = value;
        if offset < 0x200 {
            self.written[(offset >> 1) as usize] = v;
        }
        let low = |set| Some(Command::Voices { set, bits: u32::from(v), mask: 0xFFFF });
        let high = |set| Some(Command::Voices { set, bits: u32::from(v & 0xFF) << 16, mask: 0xFFFF_0000 });
        if offset < 0x180 {
            let voice = (offset >> 4) as u8;
            let side = ((offset >> 1) & 1) as u8;
            return Some(match offset & 0xF {
                0x0 | 0x2 => Command::Volume { voice, side, word: v },
                0x4 => Command::Pitch { voice, step: v },
                0x6 => Command::Start { voice, at: v },
                0x8 => Command::Envelope { voice, second: false, word: v },
                0xA => Command::Envelope { voice, second: true, word: v },
                0xC => Command::Level { voice, level: v },
                0xE => Command::LoopAt { voice, at: v },
                _ => panic!("a write at {offset:03X}"),
            });
        }
        let side = ((offset >> 1) & 1) as u8;
        match offset {
            0x180 | 0x182 => Some(Command::Master { side, word: v }),
            0x184 | 0x186 => Some(Command::EchoVolume { side, level: v as i16 }),
            0x188 => low(Set::Start),
            0x18A => high(Set::Start),
            0x18C => low(Set::LetGo),
            0x18E => high(Set::LetGo),
            0x190 => low(Set::Moved),
            0x192 => high(Set::Moved),
            0x194 => low(Set::Noise),
            0x196 => high(Set::Noise),
            0x198 => low(Set::Echo),
            0x19A => high(Set::Echo),
            0x19C => low(Set::Ended),
            0x19E => Some(Command::Voices { set: Set::Ended, bits: u32::from(v) << 16, mask: 0xFFFF_0000 }),
            0x1A2 => Some(Command::EchoArea { at: v }),
            0x1A6 => {
                self.transfer = (u32::from(v) << 2) & WRAP;
                None
            }
            0x1A8 => {
                let at = self.transfer;
                self.transfer = (at + 1) & WRAP;
                Some(Command::Load { at, data: Arc::from([v]) })
            }
            0x1AA => Some(Command::Switches { word: v }),
            0x1AC => Some(Command::TransferControl { word: v }),
            0x1B0 | 0x1B2 => Some(Command::StreamVolume { side, level: v as i16 }),
            // The external input's volume: nothing is connected there.
            0x1B4 | 0x1B6 => None,
            0x1C0..=0x1FE => Some(Command::EchoSetting { index: ((offset - 0x1C0) >> 1) as u8, value: v }),
            _ => panic!("a write at {offset:03X}"),
        }
    }

    fn read(&self, r: &Renderer, offset: u32) -> u16 {
        if offset >= 0x200 {
            assert!(offset < 0x260, "a read at {offset:03X}");
            return r.volume_now(((offset - 0x200) >> 2) as usize, ((offset >> 1) & 1) as usize);
        }
        if offset < 0x180 {
            let voice = (offset >> 4) as usize;
            return match offset & 0xF {
                0xC => r.level(voice),
                0xE => r.loop_at(voice),
                _ => self.written[(offset >> 1) as usize],
            };
        }
        match offset {
            0x19C => r.ended() as u16,
            0x19E => (r.ended() >> 16) as u16,
            0x1A8 => panic!("a read of the data word"),
            0x1AE => r.status(),
            0x1B8 | 0x1BA => r.master_now(((offset >> 1) & 1) as usize),
            _ => self.written[(offset >> 1) as usize],
        }
    }

    /// A stream sector the trace says was decoded and queued (n != "-"): read from the disc, checked to be the one,
    /// decoded by the renderer.
    fn sector(&mut self, r: &mut Renderer, f: &[&str]) -> Result<(), String> {
        let disc = self.disc.as_mut().expect("the disc");
        let number: u64 = f[0].parse().expect("a sector number");
        let mut raw = vec![0u8; SECTOR as usize];
        disc.seek(SeekFrom::Start((number - LEAD_IN) * SECTOR)).expect("seek");
        disc.read_exact(&mut raw).expect("a sector");
        let head = [hex(f[1]), hex(f[2]), hex(f[3]), hex(f[4])].map(|b| b as u8);
        if raw[16..20] != head {
            return Err(format!("sector {number}: the disc has {:02X?}, the trace {:02X?}", &raw[16..20], head));
        }
        if self.last_sector != Some(number.wrapping_sub(8)) {
            r.apply(&Command::StreamRestart);
        }
        self.last_sector = Some(number);
        let m = hex(f[5]);
        let mix = [(m >> 24) as u8, (m >> 16) as u8, (m >> 8) as u8, m as u8];
        let before = r.queued().len();
        r.apply(&Command::StreamSector { coding: head[3], data: Arc::from(&raw[SOUND_AT..SOUND_AT + 18 * 128]), mix, muted: f[6] == "1" });
        self.fresh = Some(r.queued().iter().skip(before).copied().collect());
        Ok(())
    }
}

fn pairs(count: usize, field: &str) -> Vec<[i16; 2]> {
    assert_eq!(field.len(), 8 * count, "pairs");
    (0..count).map(|i| [hex(&field[8 * i..8 * i + 4]) as u16 as i16, hex(&field[8 * i + 4..8 * i + 8]) as u16 as i16]).collect()
}

fn prove(dir: &Path, name: &str, disc: Option<&Path>) -> Report {
    let run = dir.join(name);
    let mut raw = Vec::new();
    open(&find(&run, "sound.raw")).read_to_end(&mut raw).expect("sound.raw");
    let expected: Vec<[i16; 2]> =
        raw.chunks_exact(4).map(|b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])]).collect();
    drop(raw);

    let mut report = Report { name: name.to_string(), expected: expected.len(), ..Report::default() };
    let mut r = Renderer::new();
    let mut out: Vec<[i16; 2]> = Vec::with_capacity(expected.len() + 1024);
    let mut a = Adapter {
        written: [0; 256],
        transfer: 0,
        disc: disc.map(|d| File::open(d).expect("the disc image")),
        last_sector: None,
        fresh: None,
    };
    let mut end = 0u64;
    let render = |r: &mut Renderer, out: &mut Vec<[i16; 2]>, to: u64, report: &mut Report| {
        if to > r.made() {
            let start = Instant::now();
            r.render((to - r.made()) as usize, out);
            report.rendering += start.elapsed();
        }
    };
    for line in open(&find(&run, "trace.txt")).lines() {
        let line = line.expect("a trace line");
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split(' ').collect();
        let at: u64 = f[0].parse().expect("a sample");
        render(&mut r, &mut out, at, &mut report);
        match f[1] {
            "W" => {
                if let Some(c) = a.write(hex(f[2]), hex(f[3]) as u16) {
                    r.apply(&c);
                }
            }
            "R" => {
                report.reads += 1;
                let got = a.read(&r, hex(f[2]));
                if got != hex(f[3]) as u16 {
                    report.wrong_reads.push(format!("{line}: ours {got:04X}"));
                }
            }
            "U" => {
                let at_word = hex(f[2]);
                let count: usize = f[3].parse().expect("a word count");
                assert_eq!(at_word, a.transfer, "{}: the upload's place", f[0]);
                let words = f[5];
                assert_eq!(words.len(), 8 * count);
                let data: Vec<u16> = (0..count)
                    .flat_map(|i| {
                        let w = hex(&words[8 * i..8 * i + 8]);
                        [w as u16, (w >> 16) as u16]
                    })
                    .collect();
                a.transfer = (at_word + 2 * count as u32) & WRAP;
                r.apply(&Command::Load { at: at_word, data: Arc::from(data) });
            }
            "X" if a.disc.is_some() && f[10] != "-" => {
                report.sectors += 1;
                if let Err(e) = a.sector(&mut r, &f[2..]) {
                    report.wrong_sectors.push(e);
                }
            }
            "C" => {
                let count: usize = f[3].parse().expect("a pair count");
                let theirs = pairs(count, f[4]);
                if a.disc.is_some() {
                    let Some(ours) = a.fresh.take() else {
                        report.wrong_sectors.push(format!("{}: pairs without a sector decoded", f[0]));
                        continue;
                    };
                    if ours != theirs {
                        let first = ours.iter().zip(&theirs).position(|(x, y)| x != y);
                        if report.wrong_sectors.is_empty() && std::env::var_os("SH_SHOW").is_some() {
                            eprintln!("ours {:?}
theirs {:?}", &ours[..12], &theirs[..12]);
                        }
                        report.wrong_sectors.push(format!("{}: {} pairs against {}, first differing {first:?}", f[0], ours.len(), theirs.len()));
                    }
                } else {
                    r.apply(&Command::StreamPairs { pairs: Arc::from(theirs) });
                }
            }
            "F" => end = end.max(at),
            _ => {}
        }
    }
    render(&mut r, &mut out, end, &mut report);
    report.samples = out.len();
    for (i, (ours, theirs)) in out.iter().zip(&expected).enumerate() {
        if ours != theirs {
            report.wrong += 1;
            if report.first_wrong.is_none() {
                report.first_wrong = Some((i, *ours, *theirs));
            }
        }
    }
    report
}

/// Every kept run of Version 1, bit for bit.
#[test]
fn version_1_bit_for_bit() {
    let Some(dir) = std::env::var_os("SH_SOUND_TRACES") else {
        eprintln!("skipped: SH_SOUND_TRACES is not set");
        return;
    };
    crate::tests::within(1_800, move || {
        let dir = PathBuf::from(dir);
        let disc = std::env::var_os("SH_DISC").map(|d| image_of(Path::new(&d)));
        let runs = std::env::var("SH_SOUND_RUNS").unwrap_or_else(|_| "cafe,street,park".to_string());
        let mut different = Vec::new();
        for name in runs.split(',') {
            let report = prove(&dir, name, disc.as_deref());
            eprintln!("{report}");
            if !report.equal() {
                different.push(name.to_string());
            }
        }
        assert!(different.is_empty(), "not bit for bit: {different:?}");
    });
}
