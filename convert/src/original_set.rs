// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The data set for the game's "Sound: Original" (Version 1's sound made natively, sample for sample), by a step of its
//! own (`convert_original`): what the console's own sound needs that the records turn into our own forms, kept as the
//! disc holds it, in a folder of its own. The records are not touched and their converter's version not stepped: this
//! step only reads the disc. The game's types for it are game::sound::original_set's, written here as they are read.
//!
//! - For each bank the records have (`banks`), under the same name: each tone's two envelope words as the bank file
//!   holds them (the tone slot's bytes 16-19), by program number and in the Bank record's tone order (the same walk as
//!   `banks::from_file`, checked against it); each sample's start in the bank's sample data in 8-byte steps (the
//!   sample lengths before it added up, from the list's first entry, 0, as the game adds them); and the sample data
//!   itself, the file's bytes from the end of the length list to the file's end, untouched (the 16-byte blocks, not
//!   decoded: `banks::decode` reads the same bytes).
//! - The places: where the game puts each kind of bank's samples in the console's sound memory, BODYPROG's own table of
//!   four 32-bit words by kind (0 the base bank, 1 weapons, 2 ambience, 3 a song's instruments), in bytes as the table
//!   holds them, right before the banks and songs table (tables' `AUDIO`). Version 1's trace (work/sound-exact/v1/runs)
//!   shows each kind's first piece of samples sent to its place.
//! - The echo: each echo type's 32 setting words as the game writes them (the sound library's table linked into
//!   BODYPROG, 0x44 bytes a type: a 4-byte mask, then the words; sound_settings reads the same words into our reverb's
//!   own form) and its work area's start in 8-byte steps (the library's table in the main program, a 32-bit word a
//!   type). Version 1's traces write type 1's: its 32 words and its start (0xFB28) when the game sets it.
//! - The note tables: the sound library's two tables a voice's pitch is turned back into its note by when the driver
//!   reads a voice's words back (linked into BODYPROG, right before the echo types): the 12 semitones' steps, then the
//!   128 fine steps, 16 bits each. How long each read takes depends on them (Version 1's traces time every read).
//! - The streams (`xa::original_streams`): every stream the records' voice lines play, under its record's name, as the
//!   disc holds it: its sectors the drive plays (its number and channel, sound to be played as it comes), each one's
//!   place on the disc, coding byte and 18 x 128 sound bytes, not decoded; and each voice line's first place. With
//!   Original the game's spoken lines and streamed music wait as Version 1's drive makes them wait (sound::drive), and
//!   their sectors come on its samples.
//! - `version.txt`, written last: `VERSION`.

use std::path::Path;

use engine::named::write_record;
use game::sound::original_set::{
    BankSound, ECHO, Echo, EchoType, FILES, FINE_STEPS, FilePlaces, LINES, NOTES, NoteSteps, PLACES, Places,
    ProgramWords, SEMITONES, ToneWords, VERSION, VERSION_FILE,
};

use crate::Disc;
use crate::banks::{bank_files, from_file, record_name};
use crate::disc::{MAIN_PROGRAM, program_file};

const BODYPROG: &str = "1ST/BODYPROG.BIN";

/// BODYPROG's table of the four places, by byte offset in the file: four 32-bit words, by kind.
const PLACES_AT: usize = 0x8_547C;

/// The echo types (ten), BODYPROG's table of their settings (0x44 bytes a type, the 32 words after a 4-byte mask) and
/// the main program's table of their work areas' starts (a 32-bit word a type), by byte offset in each file.
const ECHO_TYPES: usize = 10;
const ECHO_SETTINGS_AT: usize = 0x8_C918;
const ECHO_TYPE_BYTES: usize = 0x44;
const ECHO_WORDS_AT: usize = 4;
const ECHO_AREAS_AT: usize = 0x1_1C2C;

/// The note tables, by byte offset in BODYPROG: the semitones' steps, then the fine steps right after them.
const SEMITONES_AT: usize = 0x8_C76C;
const FINE_STEPS_AT: usize = SEMITONES_AT + 2 * SEMITONES;

/// The bank file's layout (banks.rs describes it whole): the program slots, the tone slots after them (16 for each
/// program that has tones), the two envelope words at a tone slot's byte 16, then the 256 sample lengths (16 bits each,
/// in 8-byte units) and the sample data.
const PROGRAMS_AT: usize = 32;
const PROGRAM_SLOTS: usize = 128;
const PROGRAM_LEN: usize = 16;
const TONES_AT: usize = PROGRAMS_AT + PROGRAM_SLOTS * PROGRAM_LEN;
const TONE_SLOTS: usize = 16;
const TONE_LEN: usize = 32;
const ENVELOPE_AT: usize = 16;
const SAMPLE_LENGTHS: usize = 256;

/// A bank file's sound, as the set keeps it. The file must be one `banks::from_file` takes; its programs and tones
/// come out the same shape as that record's, or the bank is refused.
pub(crate) fn bank_sound(bytes: &[u8]) -> Result<BankSound, String> {
    let record = from_file(bytes)?;
    let u16_at = |a: usize| {
        let b = bytes.get(a..a + 2).ok_or_else(|| format!("the bank ends before byte {a}"))?;
        Ok::<_, String>(u16::from_le_bytes([b[0], b[1]]))
    };
    let length = u16_at(12)? as usize | (u16_at(14)? as usize) << 16;
    let with_tones = u16_at(18)? as usize;
    let sample_count = u16_at(22)? as usize;
    let lengths_at = TONES_AT + with_tones * TONE_SLOTS * TONE_LEN;
    let data_at = lengths_at + SAMPLE_LENGTHS * 2;

    // Sample n starts after the lengths of list entries 0 to n - 1 (entry 0 unused and 0): the game's own sum.
    let mut starts = Vec::with_capacity(sample_count);
    let mut start = 0u32;
    for i in 0..sample_count {
        start += u16_at(lengths_at + i * 2)? as u32;
        starts.push(start);
    }
    let data = bytes.get(data_at..length).ok_or("the sample data runs past the file")?.to_vec();

    // A program's tones follow those of the programs before it that have any; a program past the bank's tone blocks
    // has none (banks::from_file).
    let mut programs = Vec::new();
    let mut before = 0;
    for p in 0..PROGRAM_SLOTS {
        let count = bytes[PROGRAMS_AT + p * PROGRAM_LEN] as usize;
        let mut tones = Vec::with_capacity(count);
        if count != 0 && before < with_tones {
            for t in 0..count {
                let a = TONES_AT + (before * TONE_SLOTS + t) * TONE_LEN + ENVELOPE_AT;
                tones.push(ToneWords { envelope_words: [u16_at(a)?, u16_at(a + 2)?] });
            }
            before += 1;
        }
        programs.push(ProgramWords { tones });
    }
    let last = programs.iter().rposition(|p| !p.tones.is_empty()).map_or(0, |p| p + 1);
    programs.truncate(last);

    let shape = |counts: &mut dyn Iterator<Item = usize>| counts.collect::<Vec<_>>();
    let same_tones = shape(&mut programs.iter().map(|p| p.tones.len()))
        == shape(&mut record.programs.iter().map(|p| p.tones.len()));
    if !same_tones || starts.len() != record.samples.len() {
        return Err("its envelope words or samples are not the shape of its Bank record".into());
    }
    Ok(BankSound { programs, starts, data })
}

/// The four places, by kind.
pub(crate) fn places(disc: &Disc) -> Result<Places, String> {
    let body = program_file(&disc.state, BODYPROG)?;
    let words = body.get(PLACES_AT..PLACES_AT + 16).ok_or_else(|| format!("{BODYPROG} is too short for the places"))?;
    let mut by_kind = [0u32; 4];
    for (place, b) in by_kind.iter_mut().zip(words.chunks_exact(4)) {
        *place = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }
    Ok(Places { by_kind })
}

/// The echo types, by type number.
pub(crate) fn echo(disc: &Disc) -> Result<Echo, String> {
    let body = program_file(&disc.state, BODYPROG)?;
    let main = program_file(&disc.state, MAIN_PROGRAM)?;
    let settings = body
        .get(ECHO_SETTINGS_AT..ECHO_SETTINGS_AT + ECHO_TYPES * ECHO_TYPE_BYTES)
        .ok_or_else(|| format!("{BODYPROG} is too short for the echo types"))?;
    let areas = main
        .get(ECHO_AREAS_AT..ECHO_AREAS_AT + ECHO_TYPES * 4)
        .ok_or_else(|| format!("{MAIN_PROGRAM} is too short for the echo types' work areas"))?;
    let types = settings
        .chunks_exact(ECHO_TYPE_BYTES)
        .zip(areas.chunks_exact(4))
        .map(|(s, a)| {
            let words = &s[ECHO_WORDS_AT..];
            EchoType {
                settings: std::array::from_fn(|n| u16::from_le_bytes([words[2 * n], words[2 * n + 1]])),
                area_start: u32::from_le_bytes([a[0], a[1], a[2], a[3]]),
            }
        })
        .collect();
    Ok(Echo { types })
}

/// The note tables.
pub(crate) fn note_steps(disc: &Disc) -> Result<NoteSteps, String> {
    let body = program_file(&disc.state, BODYPROG)?;
    let words = |at: usize, n: usize| -> Result<Vec<u16>, String> {
        let b = body.get(at..at + 2 * n).ok_or_else(|| format!("{BODYPROG} is too short for the note tables"))?;
        Ok(b.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect())
    };
    Ok(NoteSteps { semitones: words(SEMITONES_AT, SEMITONES)?, fine_steps: words(FINE_STEPS_AT, FINE_STEPS)? })
}

/// Each file's first place (the drive's count: 150 before a file's sector 0 on the disc) and its sectors, by the game's
/// number for it (the disc's table's order, as the records' file table).
pub(crate) fn file_places(disc: &Disc) -> FilePlaces {
    let table = &disc.state.table;
    FilePlaces { first: table.iter().map(|e| e.sector + 150).collect(), sectors: table.iter().map(|e| e.bytes().div_ceil(2048)).collect() }
}

/// The whole set of the disc `disc` into `out`, its version line last.
pub(crate) fn convert(disc: &Disc, out: &Path) -> Result<(), String> {
    for path in bank_files(disc) {
        let mut sound = bank_sound(&disc.file(&path)?).map_err(|e| format!("{path}: {e}"))?;
        let name = record_name(&path);
        write_record(out, &name, &mut sound).map_err(|e| format!("banks/{name}: {e}"))?;
    }
    write_record(out, PLACES, &mut places(disc)?).map_err(|e| format!("the places: {e}"))?;
    write_record(out, ECHO, &mut echo(disc)?).map_err(|e| format!("the echo: {e}"))?;
    write_record(out, NOTES, &mut note_steps(disc)?).map_err(|e| format!("the note tables: {e}"))?;
    let (mut lines, streams) = crate::xa::original_streams(disc)?;
    for (name, mut stream) in streams {
        write_record(out, &name, &mut stream).map_err(|e| format!("streams/{name}: {e}"))?;
    }
    for (name, mut sound) in crate::movies::original_sounds(disc)? {
        write_record(out, &name, &mut sound).map_err(|e| format!("movies/{name}: {e}"))?;
    }
    write_record(out, LINES, &mut lines).map_err(|e| format!("the lines' places: {e}"))?;
    write_record(out, FILES, &mut file_places(disc)).map_err(|e| format!("the files' places: {e}"))?;
    std::fs::write(out.join(VERSION_FILE), format!("{VERSION}\n")).map_err(|e| format!("{VERSION_FILE}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::banks::decode;
    use crate::disc::test_disc;
    use crate::envelopes::{ToneEnvelope, envelope};
    use engine::mixer::Curve;

    /// The places in bytes, by kind (in 8-byte steps 0x202, 0x4292, 0x4EC6, 0xB1EA): Version 1's traces
    /// (work/sound-exact/v1/runs) set each kind's first piece of samples there, the weapons' in the park and street
    /// runs.
    const PLACES_ON_THE_DISC: [u32; 4] = [0x1010, 0x2_1490, 0x2_7630, 0x5_8F50];

    /// Every bank: each tone's words make the envelope its Bank record holds (so they are that tone's own), and each
    /// sample's bytes from its start, decoded, are the record's sample.
    #[test]
    fn each_bank_against_its_record() {
        let disc = test_disc();
        let (mut tones, mut samples) = (0, 0);
        for path in bank_files(disc) {
            let bytes = disc.file(&path).unwrap();
            let record = from_file(&bytes).unwrap();
            let sound = bank_sound(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
            for (p, program) in record.programs.iter().enumerate() {
                for (t, tone) in program.tones.iter().enumerate() {
                    let [first, second] = sound.programs[p].tones[t].envelope_words;
                    let made = envelope(ToneEnvelope::from_words(first, second));
                    let e = &tone.envelope;
                    let pairs = [
                        (made.attack, e.attack),
                        (made.decay, e.decay),
                        (made.sustain, e.sustain),
                        (made.release, e.release),
                    ];
                    for (segment, kept) in pairs {
                        let same = (segment.curve == Curve::Exponential) == kept.exponential
                            && segment.rising == kept.rising
                            && segment.time.to_bits() == kept.time.to_bits()
                            && segment.to_level.to_bits() == kept.to_level.to_bits()
                            && segment.floor.to_bits() == kept.floor.to_bits();
                        assert!(same, "{path}: program {p} tone {t}");
                    }
                    tones += 1;
                }
            }
            assert_eq!(sound.data.len() % 16, 0, "{path}");
            for (i, kept) in record.samples.iter().enumerate() {
                let from = sound.starts[i] as usize * 8;
                let to = sound.starts.get(i + 1).map_or(sound.data.len(), |&s| s as usize * 8);
                assert_eq!(&decode(&sound.data[from..to]), kept, "{path}: sample {}", i + 1);
                samples += 1;
            }
        }
        assert!(tones > 0 && samples > 0);
    }

    /// The whole set, written, reads back through the game's loader: every bank under its record's name, the places.
    #[test]
    fn the_game_reads_it() {
        let disc = test_disc();
        let out = std::env::temp_dir().join(format!("sh-convert-original-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        convert(disc, &out).unwrap();
        let set = game::sound::original_set::load(&out).expect("the set reads");
        let files = bank_files(disc);
        let mut names: Vec<String> = files.iter().map(|p| record_name(p)).collect();
        assert_eq!(set.bank(&names[0]), Some(&bank_sound(&disc.file(&files[0]).unwrap()).unwrap()));
        names.sort();
        assert!(set.banks.keys().eq(names.iter()), "every bank under its record's name");
        assert_eq!(set.places.by_kind, PLACES_ON_THE_DISC);
        assert_eq!(set.echo, echo(disc).unwrap());
        assert_eq!(set.notes, note_steps(disc).unwrap());
        let files = game::sound::original_set::file_places(&out).expect("the files' places read");
        assert_eq!(files.first.len(), crate::files::files(disc).files.len(), "a place for every file of the table");
        let lines = game::sound::original_set::line_places(&out).expect("the lines' places read");
        assert_eq!(lines.places.len(), 727);
        let alley = game::sound::original_set::stream(&out, "XA-05_02152-4-1").expect("a stream reads");
        assert_eq!(lines.places[30], alley.places[0]);
        let _ = std::fs::remove_dir_all(&out);
    }

    /// Echo type 1 as Version 1's café trace writes it when the game sets it (work/sound-exact/v1/runs/cafe, sample
    /// 57,659: the 32 setting writes in order, then the work area's start); the ten types each with a start.
    #[test]
    fn echo_type_1() {
        let e = echo(test_disc()).unwrap();
        assert_eq!(e.types.len(), ECHO_TYPES);
        #[rustfmt::skip]
        let written: [u16; 32] = [
            0x007D, 0x005B, 0x6D80, 0x54B8, 0xBED0, 0x0000, 0x0000, 0xBA80, 0x5800, 0x5300, 0x04D6, 0x0333, 0x03F0,
            0x0227, 0x0374, 0x01EF, 0x0334, 0x01B5, 0, 0, 0, 0, 0, 0, 0, 0, 0x01B4, 0x0136, 0x00B8, 0x005C, 0x8000,
            0x8000,
        ];
        assert_eq!(e.types[1], EchoType { settings: written, area_start: 0xFB28 });
        assert!(e.types.iter().all(|t| t.area_start != 0 && t.area_start <= 0xFFFF));
    }

    /// The note tables as BODYPROG holds them, each rising from 8000h; with them a voice's words read back take as long
    /// as Version 1's: the café's first three reads (work/sound-exact/v1/runs/cafe, the read's call and return in the
    /// console's cycles, its voice's words as the trace reads them).
    #[test]
    fn note_tables() {
        use game::sound::notes::exact::{Exact, Words, field};
        let notes = note_steps(test_disc()).unwrap();
        for t in [&notes.semitones, &notes.fine_steps] {
            assert_eq!(t[0], 0x8000);
            assert!(t.windows(2).all(|s| s[0] < s[1]));
        }
        let fields = field::PITCH | field::LEFT | field::RIGHT | field::ENVELOPE_FIRST | field::ENVELOPE_SECOND;
        for (voice, pitch, left, right, envelope, took) in [
            (0, 0x0381, 0x1AA5, 0x1AA5, [0x80FF, 0xDFF0], 5_227_220_624 - 5_227_219_414),
            (1, 0x0DB6, 0x00BB, 0x2EFF, [0x80FF, 0xDFF5], 5_312_158_014 - 5_312_155_998),
            (0, 0x009C, 0x16C5, 0x16C5, [0xB9FF, 0xDFF0], 5_483_711_916 - 5_483_710_034),
        ] {
            let mut x = Exact::default();
            x.note_steps = std::sync::Arc::new(notes.clone());
            x.set_own(voice, &Words { fields, pitch, left, right, envelope, ..Words::default() });
            let from = x.now;
            x.read_back(voice);
            assert_eq!(x.now - from, took, "voice {voice} at pitch {pitch:04X}");
        }
    }

    /// The places as BODYPROG holds them; Version 1's trace of the café (work/sound-exact/v1/runs/cafe) sends each
    /// kind's first piece of samples there.
    #[test]
    fn the_places() {
        assert_eq!(places(test_disc()).unwrap().by_kind, PLACES_ON_THE_DISC);
    }
}
