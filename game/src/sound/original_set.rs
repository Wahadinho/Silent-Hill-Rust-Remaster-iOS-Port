// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The data set for "Sound: Original" (the original's own sound made natively, sample for sample): what that sound
//! needs that the records keep only in our own forms, kept as the disc holds it, in a folder of its own beside the
//! records, written by the converter's own step (`convert_original`). Read by name, the records' way: each bank under
//! its Bank record's name, the places and the echo.
//!
//! The folder: `version.txt` (`VERSION`, one line), `banks/<NAME>` (a `BankSound` for each bank the records have, under
//! the same name), `places/places` (`Places`), `echo/echo` (`Echo`), `notes/notes` (`NoteSteps`), `streams/<NAME>` (a
//! `StreamSectors` for each stream the records' voice lines play, under the stream record's name), `lines/lines`
//! (`LinePlaces`) and `movies/<NAME>` (a `MovieSound` for each movie, under its movie record's name; since version 4). A folder that is absent, of another version or damaged is no set: the game then plays Clear. The
//! streams are read one at a time, as a line of theirs starts (`stream`), not with the rest (`load`).

use std::collections::BTreeMap;
use std::path::Path;

use engine::named::{EXTENSION, Field, Named, Record, Visitor, read_record};

/// The set's version line: a set written by another version is not read.
pub const VERSION: &str = "original sound set 4";

/// The file that holds the version line.
pub const VERSION_FILE: &str = "version.txt";

/// The set's folder inside the records' folder: part of the app's converted data, made with the records from the
/// player's disc, with its own version line (the records' own files and stamp are not touched by it).
pub const FOLDER: &str = "original-sound";

/// The places' record name.
pub const PLACES: &str = "places";

/// The echo's record name.
pub const ECHO: &str = "echo";

/// The note tables' record name.
pub const NOTES: &str = "notes";

/// The voice lines' places' record name.
pub const LINES: &str = "lines";

/// The files' places' record name.
pub const FILES: &str = "files";

/// The sound bytes of one sector of a stream: 18 groups of 128 bytes.
pub const SECTOR_SOUND: usize = 18 * 128;

/// The whole set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OriginalSet {
    /// Each bank by its Bank record's name (`1ST-BASE`).
    pub banks: BTreeMap<String, BankSound>,
    pub places: Places,
    pub echo: Echo,
    pub notes: NoteSteps,
}

impl OriginalSet {
    /// The bank whose Bank record is named `name`.
    pub fn bank(&self, name: &str) -> Option<&BankSound> {
        self.banks.get(name)
    }
}

/// One bank's sound, under its Bank record's name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BankSound {
    /// By program number, as the Bank record's programs; each program's tones in the record's order, so a tone is
    /// found here the way its Tone is found there.
    pub programs: Vec<ProgramWords>,
    /// Each sample's start in `data`, in 8-byte steps, by the sample's number - 1 (a tone's `sample`, 1 the first):
    /// the lengths of the samples before it added up, as the game adds them.
    pub starts: Vec<u32>,
    /// The bank's sound data as the disc holds it: its 16-byte blocks, not decoded.
    pub data: Vec<u8>,
}

/// A program's tones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProgramWords {
    pub tones: Vec<ToneWords>,
}

/// A tone's two envelope words, as the bank file holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToneWords {
    pub envelope_words: [u16; 2],
}

/// Where the game puts each kind of bank's sound data in the console's sound memory, in bytes as the game's own table
/// holds them, by the bank's kind: 0 the base bank, 1 weapons, 2 ambience, 3 a song's instruments. A sample plays from
/// its kind's place plus its start (`BankSound::starts`) times 8.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Places {
    pub by_kind: [u32; 4],
}

/// The echo types the game can ask of the console's sound, by type number (the game sets type 1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Echo {
    pub types: Vec<EchoType>,
}

/// The sound library's two tables a voice's pitch is turned back into its note by (when the driver reads a voice's
/// words back): the steps of the octave's 12 semitones, rising from 8000h, and the 128 fine steps of a semitone, rising
/// from 8000h, 16 bits each, as the game's program holds them. Reading a pitch back walks each table down from its top
/// until a step is not above it, and that walk's length is part of the read's time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteSteps {
    pub semitones: Vec<u16>,
    pub fine_steps: Vec<u16>,
}

/// The semitones' steps and the fine steps a set holds.
pub const SEMITONES: usize = 12;
pub const FINE_STEPS: usize = 128;

/// One echo type as the game sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EchoType {
    /// Its 32 setting words, in the order the game writes them.
    pub settings: [u16; 32],
    /// Where its work area starts in the sound memory, in 8-byte steps, as the game writes it (the area runs to the
    /// memory's end).
    pub area_start: u32,
}

/// One stream as the disc holds it: the sectors of one stream file's sound of one number and channel, the ones the
/// drive hands on while it follows that number and channel, in order. Each sector's place on the disc (counted as the
/// drive counts them, 75 a second from the disc's very start, so a read's places follow on one a period), its coding
/// byte (bit 0 stereo, bit 2 the half rate, bit 4 eight-bit values) and its sound bytes (`SECTOR_SOUND` each, not
/// decoded).
#[derive(Clone, Default, PartialEq)]
pub struct StreamSectors {
    pub places: Vec<u32>,
    pub codings: Vec<u8>,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for StreamSectors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StreamSectors {{ {} sectors from place {:?} }}", self.places.len(), self.places.first())
    }
}

impl StreamSectors {
    /// Sector `i`'s sound bytes.
    pub fn sound(&self, i: usize) -> &[u8] {
        self.data.get(i * SECTOR_SOUND..(i + 1) * SECTOR_SOUND).unwrap_or(&[])
    }
}

/// A movie's sound as the disc holds it (version 4): its file's first place (where the drive's reading of it starts),
/// the place of the sector that completes its first frame (the console's player turns the sound on once that frame is
/// whole) and the sectors of its sound stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovieSound {
    pub first: u32,
    pub heard_from: u32,
    pub stream: StreamSectors,
}

impl Named for MovieSound {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.first.visit_field("first", v);
        self.heard_from.visit_field("heard_from", v);
        self.stream.visit_field("stream", v);
    }
}

impl Record for MovieSound {
    const KIND: &'static str = "movies";
}

/// Movie `name`'s sound in the set in `dir` (None: no set of this version, no such movie, or it does not read whole).
pub fn movie(dir: &Path, name: &str) -> Option<MovieSound> {
    if !this_version(dir) {
        return None;
    }
    let m: MovieSound = read_record(dir, name).map_err(|e| eprintln!("[sound] {}: the movie {name}'s sound does not read: {e}", dir.display())).ok()?;
    let s = &m.stream;
    let whole = s.codings.len() == s.places.len() && s.data.len() == s.places.len() * SECTOR_SOUND && m.heard_from >= m.first;
    whole.then_some(m)
}

/// Each voice line's first place on the disc (as `StreamSectors::places` counts), by the game's line number (0: the game
/// has no line by that number).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinePlaces {
    pub places: Vec<u32>,
}

/// Each file's first place on the disc and its sectors (2,048 bytes of data each), by the game's own number for the
/// file (the records' `files/files` order): where a read of the game's leaves the drive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePlaces {
    pub first: Vec<u32>,
    pub sectors: Vec<u32>,
}

impl Named for FilePlaces {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.first.visit_field("first", v);
        self.sectors.visit_field("sectors", v);
    }
}

impl Record for FilePlaces {
    const KIND: &'static str = "files";
}

impl Named for StreamSectors {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.places.visit_field("places", v);
        self.codings.visit_field("codings", v);
        self.data.visit_field("data", v);
    }
}

impl Record for StreamSectors {
    const KIND: &'static str = "streams";
}

impl Named for LinePlaces {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.places.visit_field("places", v);
    }
}

impl Record for LinePlaces {
    const KIND: &'static str = "lines";
}

impl Named for BankSound {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.programs.visit_field("programs", v);
        self.starts.visit_field("starts", v);
        self.data.visit_field("data", v);
    }
}

impl Record for BankSound {
    const KIND: &'static str = "banks";
}

impl Named for ProgramWords {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.tones.visit_field("tones", v);
    }
}

impl Named for ToneWords {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.envelope_words.visit_field("envelope_words", v);
    }
}

impl Named for Places {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.by_kind.visit_field("by_kind", v);
    }
}

impl Record for Places {
    const KIND: &'static str = "places";
}

impl Named for Echo {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.types.visit_field("types", v);
    }
}

impl Record for Echo {
    const KIND: &'static str = "echo";
}

impl Named for NoteSteps {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.semitones.visit_field("semitones", v);
        self.fine_steps.visit_field("fine_steps", v);
    }
}

impl Record for NoteSteps {
    const KIND: &'static str = "notes";
}

impl Named for EchoType {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.settings.visit_field("settings", v);
        self.area_start.visit_field("area_start", v);
    }
}

/// Whether `dir` holds a set of this version.
fn this_version(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(VERSION_FILE)).is_ok_and(|v| v.trim_end() == VERSION)
}

/// Whether `dir` holds a whole set of this version: its version line, written last, is `VERSION`.
pub fn is_current(dir: &Path) -> bool {
    this_version(dir)
}

/// The voice lines' places in the set in `dir` (None: no set of this version, or it does not read).
pub fn line_places(dir: &Path) -> Option<LinePlaces> {
    if !this_version(dir) {
        return None;
    }
    read_record(dir, LINES).map_err(|e| eprintln!("[sound] {}: the lines' places do not read: {e}", dir.display())).ok()
}

/// The files' places in the set in `dir` (None: no set of this version, or it does not read).
pub fn file_places(dir: &Path) -> Option<FilePlaces> {
    if !this_version(dir) {
        return None;
    }
    read_record(dir, FILES).map_err(|e| eprintln!("[sound] {}: the files' places do not read: {e}", dir.display())).ok()
}

/// Stream `name` of the set in `dir` (None: no such stream, or it does not read).
pub fn stream(dir: &Path, name: &str) -> Option<StreamSectors> {
    let s: StreamSectors = read_record(dir, name).map_err(|e| eprintln!("[sound] {}: stream {name} does not read: {e}", dir.display())).ok()?;
    let whole = s.codings.len() == s.places.len() && s.data.len() == s.places.len() * SECTOR_SOUND;
    whole.then_some(s)
}

/// The set in `dir`: None when the folder is absent, its version line is not `VERSION`, or a record does not read
/// (said on the error stream: the game then plays Clear).
pub fn load(dir: &Path) -> Option<OriginalSet> {
    let version = std::fs::read_to_string(dir.join(VERSION_FILE)).ok()?;
    if version.trim_end() != VERSION {
        let (shown, found) = (dir.display(), version.trim_end());
        eprintln!("[sound] {shown}: the original sound set is \"{found}\", not \"{VERSION}\": not read");
        return None;
    }
    let read = || -> std::io::Result<OriginalSet> {
        let places = read_record(dir, PLACES)?;
        let echo = read_record(dir, ECHO)?;
        let notes: NoteSteps = read_record(dir, NOTES)?;
        if notes.semitones.len() != SEMITONES || notes.fine_steps.len() != FINE_STEPS {
            return Err(std::io::Error::other("the note tables are not 12 and 128 steps"));
        }
        let mut banks = BTreeMap::new();
        for entry in std::fs::read_dir(dir.join(BankSound::KIND))? {
            let path = entry?.path();
            if path.extension().is_none_or(|e| e != EXTENSION) {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|n| n.to_str()) else { continue };
            banks.insert(name.to_string(), read_record(dir, name)?);
        }
        Ok(OriginalSet { banks, places, echo, notes })
    };
    read().map_err(|e| eprintln!("[sound] {}: the original sound set does not read: {e}", dir.display())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::named::write_record;

    fn stream_back(dir: &Path) -> Option<StreamSectors> {
        super::stream(dir, "XA-TEST-1-0")
    }

    fn folder(what: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sh-original-set-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A set written reads back whole by name; another version line, or no folder, is no set.
    #[test]
    fn reads_back_or_none() {
        let dir = folder("load");
        assert_eq!(load(&dir), None);
        let mut bank = BankSound {
            programs: vec![ProgramWords { tones: vec![ToneWords { envelope_words: [0x80FF, 0x5FC0] }] }],
            starts: vec![0, 2],
            data: (0..48).collect(),
        };
        let mut places = Places { by_kind: [0x1010, 8, 16, 24] };
        write_record(&dir, "1ST-TEST", &mut bank).unwrap();
        write_record(&dir, PLACES, &mut places).unwrap();
        let mut echo = Echo { types: vec![EchoType::default(), EchoType { settings: [7; 32], area_start: 0xFB28 }] };
        write_record(&dir, ECHO, &mut echo).unwrap();
        let semitones = (0..12).map(|k| 0x8000 + k * 0x100).collect();
        let mut notes = NoteSteps { semitones, fine_steps: (0..128).map(|k| 0x8000 + k).collect() };
        write_record(&dir, NOTES, &mut notes).unwrap();
        assert_eq!(load(&dir), None, "no version line yet");
        std::fs::write(dir.join(VERSION_FILE), format!("{VERSION}\n")).unwrap();
        let set = load(&dir).unwrap();
        assert_eq!(set.places, places);
        assert_eq!(set.echo, echo);
        assert_eq!(set.notes, notes);
        assert_eq!(set.bank("1ST-TEST"), Some(&bank));
        assert_eq!(set.banks.len(), 1);
        let mut stream = StreamSectors { places: vec![1000, 1008], codings: vec![1, 1], data: (0..2 * SECTOR_SOUND).map(|i| i as u8).collect() };
        write_record(&dir, "XA-TEST-1-0", &mut stream).unwrap();
        let mut lines = LinePlaces { places: vec![0, 1000] };
        write_record(&dir, LINES, &mut lines).unwrap();
        assert_eq!(stream_back(&dir), Some(stream.clone()));
        assert_eq!(super::stream(&dir, "XA-TEST-1-0").map(|s| s.sound(1)[0]), Some(SECTOR_SOUND as u8));
        assert_eq!(line_places(&dir), Some(lines));
        assert_eq!(load(&dir).map(|s| s.banks.len()), Some(1), "the streams are not banks");
        std::fs::write(dir.join(VERSION_FILE), "original sound set 0\n").unwrap();
        assert_eq!(load(&dir), None);
        assert_eq!(line_places(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The movies' sound in a set (version 4), sector for sector the disc's: every sector of every movie at its place
    /// holds the disc's own subheader (its stream's number and channel, played, its coding) and its 18 x 128 sound bytes;
    /// and the opening's sectors Version 1 played in its café run (its trace: place, coding, the drive's mix) are the
    /// opening's in the set, 8 places (2,352 samples) apart. With the renderer's stream decode proven on Version 1's
    /// own sectors read from the disc (engine/sound-exact's `trace`), a movie's sound under Original is Version 1's.
    #[test]
    #[ignore = "SH_ORIGINAL_SET=<a set of version 4> SH_DISC_BIN=<the disc's .bin> SH_V1_OPENING=<Version 1's opening sectors: sample place file channel submode coding mix muted due>"]
    fn the_movies_sound_is_the_discs() {
        use std::io::{Read, Seek, SeekFrom};
        let dir = std::path::PathBuf::from(std::env::var_os("SH_ORIGINAL_SET").expect("SH_ORIGINAL_SET"));
        let mut disc = std::fs::File::open(std::env::var_os("SH_DISC_BIN").expect("SH_DISC_BIN")).unwrap();
        let mut raw = vec![0u8; 2352];
        let (mut movies, mut sectors) = (0, 0);
        for entry in std::fs::read_dir(dir.join(MovieSound::KIND)).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            let m = movie(&dir, &name).unwrap_or_else(|| panic!("{name} reads"));
            for (i, &place) in m.stream.places.iter().enumerate() {
                disc.seek(SeekFrom::Start(u64::from(place - 150) * 2352)).unwrap();
                disc.read_exact(&mut raw).unwrap();
                assert_eq!(raw[18] & 0x44, 0x44, "{name} {place}: a played sound sector");
                assert_eq!(raw[19], m.stream.codings[i], "{name} {place}: its coding");
                assert_eq!(&raw[24..24 + SECTOR_SOUND], m.stream.sound(i), "{name} {place}: its sound bytes");
                sectors += 1;
            }
            assert!(m.first <= m.stream.places[0] && m.heard_from > m.first, "{name}: its places");
            eprintln!("{name}: first sound sector {} places in, the first frame whole at {} places in", m.stream.places[0] - m.first, m.heard_from - m.first);
            movies += 1;
        }
        assert_eq!(movies, 20, "every movie");
        let opening = movie(&dir, "opening").unwrap();
        let v1 = std::fs::read_to_string(std::env::var_os("SH_V1_OPENING").expect("SH_V1_OPENING")).unwrap();
        let mut due_before = None;
        for line in v1.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            let (due, place, coding) = (f[8].parse::<u64>().unwrap(), f[1].parse::<u32>().unwrap(), u8::from_str_radix(f[5], 16).unwrap());
            let i = opening.stream.places.iter().position(|&p| p == place).unwrap_or_else(|| panic!("Version 1's sector {place} in the set"));
            assert_eq!(opening.stream.codings[i], coding, "{place}: its coding");
            assert_eq!(f[6], "7F007F00", "Version 1's mix: the stereo mix the drive is given (drive.rs STEREO_MIX)");
            if let (Some(before), Some(prev)) = (due_before, i.checked_sub(1)) {
                assert_eq!(due - before, u64::from(opening.stream.places[i] - opening.stream.places[prev]) * 294, "{place}: due a period a place after the one before");
            }
            due_before = Some(due);
        }
        eprintln!("{movies} movies, {sectors} sound sectors: each the disc's; Version 1's {} opening sectors: each in the set", v1.lines().count());
    }
}
