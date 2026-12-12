// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound: Original's pacing of the spoken lines and the streamed music (the owner's word, Dec 12, 4:05 am): with Sound
//! = Original each line waits as Version 1's drive makes it wait, so the music's dip is where Version 1 has it when the
//! voice begins, and the stream's sectors come on Version 1's samples. Clear keeps its sooner start, untouched. The rule
//! is the drive's pacing, in our words (Version 1's numbers: reference/v1/engine/src/disc/stream_clock.rs, playback.rs;
//! the game's steps: audio/voice.rs), the pacing the player hears that the owner keeps (Nov 7), nothing more of a
//! disc:
//!
//! - A line's start, the game's own steps, a pass each (sound/requests/tasks.rs): its volumes; the reading set for a
//!   stream; the line followed; its place worked out; the drive sent there; the reading begun (the line no longer
//!   pending); playing, the stream heard. Its stop: the fades, muted, the reading stopped, cleaned up. Seeking ahead:
//!   up to the drive sent there, then stopped there. An order to the drive waits, a pass at a time, until the drive has
//!   done the last one (its travel, its stop).
//! - Time runs in parts (768 a sample: the driver's clock, notes::exact), an order given where the main loop's work has
//!   reached in its frame. The drive takes an order 25,000 parts after it is given. A travel takes, by its length from
//!   where the drive is: a hop ahead within a turn of the spiral, the places to come round (at least 2); a hop back
//!   within a turn, a turn back and the places to come round (at least 1); under 7,200 places 0.05 or 0.1 s (the line
//!   between them nearer, farther out on the disc); farther, 0.05 s and up to 0.85 s more, weighted 0.4 by the
//!   distance's logarithm and 0.6 by the distance, over the disc's 72 minutes; and each travel 25,401 parts more (the
//!   middle of its 0.5 to 1 ms).
//! - While it holds, the drive follows the spiral a place a period and goes back a turn as it passes the place it
//!   holds (two places on, once it has read a place's header): after a travel it is two places short of its place,
//!   after a stop a turn back from the last place read.
//! - A reading starts with the travel back from where the drive is to its place, then a period; its places come one a
//!   period, 225,792 parts (150 a second, 294 samples), and the stream's own sectors are handed to Original's renderer
//!   on their samples (sound::original). A stop while reading is done once the drive has come round, a turn less two
//!   places after the last place read and never under 1,000,000 parts; with nothing being read, after 7,666.
//! - Only a stream's orders take the drive's time: with the reading set for anything else they are done at once.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::Services;
use engine::loads::LoadId;
use engine::named::Record;

use super::original;
use super::original_set::{self, MovieSound, StreamSectors};
use crate::World;

/// A place's period in parts: 150 places a second.
pub const PERIOD: u64 = 225_792;
/// Parts a second.
const PARTS_A_SECOND: u64 = PERIOD * 150;
/// The drive takes an order this long after it is given, and each travel takes this much more.
const TAKES: u64 = 25_000;
const MORE: u64 = 25_401;
/// A stop while reading takes at least this long; with nothing being read, this long.
const STOP_LEAST: u64 = 1_000_000;
const STOP_IDLE: u64 = 7_666;
/// Places a minute of the disc; under this many places a travel takes 0.05 or 0.1 s; the disc's minutes.
const A_MINUTE: u32 = 75 * 60;
const NEAR: u32 = 7_200;
const MINUTES: u32 = 72;
/// The mix of the stream into the sound, as the game sets it for stereo (each side into its own, 127 of 128) and for
/// mono (each side into both, 79): left to left, left to right, right to right, right to left.
const STEREO_MIX: [u8; 4] = [127, 0, 127, 0];
const MONO_MIX: [u8; 4] = [79, 79, 79, 79];

/// The places a turn of the spiral holds at place `at` (more farther out).
fn turn(at: u32) -> u32 {
    match at / A_MINUTE {
        0 => 8,
        1..=4 => 9,
        5..=7 => 10,
        8..=11 => 11,
        12..=16 => 12,
        17..=23 => 13,
        24..=27 => 14,
        28..=32 => 15,
        33..=39 => 16,
        40..=44 => 17,
        45..=52 => 18,
        53..=60 => 19,
        61..=67 => 20,
        68..=74 => 21,
        _ => 22,
    }
}

/// The natural logarithm from plain arithmetic, the same on every machine.
fn ln(x: f64) -> f64 {
    let (mut m, mut e) = (x, 0i32);
    while m >= 2.0 {
        m /= 2.0;
        e += 1;
    }
    while m < 1.0 {
        m *= 2.0;
        e -= 1;
    }
    let t = (m - 1.0) / (m + 1.0);
    let (t2, mut term, mut sum, mut k) = (t * t, t, 0.0, 1.0);
    for _ in 0..30 {
        sum += term / k;
        term *= t2;
        k += 2.0;
    }
    2.0 * sum + e as f64 * std::f64::consts::LN_2
}

fn seconds(s: f64) -> u64 {
    (s * PARTS_A_SECOND as f64) as u64
}

/// How long the drive takes from place `from` to place `to`, in parts.
pub fn travel(from: u32, to: u32) -> u64 {
    let distance = from.abs_diff(to);
    let turn = turn(from);
    let turn_back = from.saturating_sub(turn);
    MORE + if from < to && distance <= turn {
        PERIOD * distance.max(2) as u64
    } else if from >= to && turn_back <= to {
        PERIOD * (to - turn_back).max(1) as u64
    } else if distance < NEAR {
        let minute = (from as f64 / A_MINUTE as f64).clamp(1.0, MINUTES as f64);
        let line = (330.0 + -63.1333 * ln(minute)) as u32;
        seconds(if distance < line { 0.05 } else { 0.1 })
    } else {
        let max = (MINUTES * A_MINUTE) as f64;
        let more = 0.9 - 0.05;
        seconds(0.05 + more * (ln(distance as f64) / ln(max)) * 0.4 + more * (distance as f64 / max) * 0.6)
    }
}

/// How long a stop takes: reading at place `last`, `since` parts after its last place came; or nothing being read.
fn stop_time(reading: Option<(u32, u64)>) -> u64 {
    match reading {
        Some((last, since)) => ((turn(last) as u64 - 2) * PERIOD).saturating_sub(since).max(STOP_LEAST),
        None => STOP_IDLE,
    }
}

/// Where the drive is on the spiral while it holds: a place it was at and the part it was there; two places on once
/// it has read a place's header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spin {
    pub at: u32,
    pub since: u64,
    pub header: bool,
}

impl Spin {
    /// Where it is at part `t`, holding at `holds`: a place a period, back a turn each time it passes the place it holds.
    fn now(&self, holds: u32, t: u64) -> u32 {
        let places = (t.saturating_sub(self.since) / PERIOD) as u32;
        if places == 0 {
            return self.at;
        }
        let hold = holds + if self.header { 2 } else { 0 };
        let turn = turn(holds);
        let start = hold.saturating_sub(turn);
        start.wrapping_add(self.at.wrapping_sub(start).wrapping_add(places) % turn)
    }

    /// After a travel to `to` that ended at part `t`: two places short of it.
    fn after_travel(to: u32, t: u64) -> Spin {
        Spin { at: to.saturating_sub(2), since: t, header: true }
    }

    /// After a stop taken at part `t` while reading at `last`: a turn back.
    fn after_stop(last: u32, t: u64) -> Spin {
        Spin { at: last.saturating_sub(turn(last)), since: t, header: true }
    }
}

/// A reading: its first place and the part that place comes, the part it was stopped (none of its places after it is
/// heard), the stream it follows and how many of the stream's sectors have been handed on, and the stream's mix.
#[derive(Clone, Default, PartialEq)]
pub struct Reading {
    pub from: u32,
    pub first: u64,
    pub stopped: Option<u64>,
    pub stream: Option<Arc<StreamSectors>>,
    pub given: usize,
    pub mix: [u8; 4],
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Reading {{ from: {}, first: {}, stopped: {:?}, given: {} }}", self.from, self.first, self.stopped, self.given)
    }
}

/// The drive: the place it holds, where it is on the spiral, the part its last order is done, whether the reading is
/// set for a stream, the reading under way (or the last one, stopped), and the game's file read last as the drive
/// last saw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub holds: u32,
    pub spin: Spin,
    pub done_at: u64,
    pub for_stream: bool,
    pub reading: Option<Reading>,
    pub file_seen: Option<u32>,
    /// A movie's reading under way: the part its sound is turned on (once its first frame is whole; `movie_frame`).
    pub movie_heard_at: Option<u64>,
    /// The set's record of the line being started (its stream) and of the movie begun (its sound), asked of the loads
    /// and not taken yet.
    pub line_asked: Option<LoadId>,
    pub movie_asked: Option<LoadId>,
}

impl Drive {
    /// The last place come by part `t` and the part the next one comes, while reading.
    fn reached(&self, t: u64) -> Option<(u32, u64)> {
        let r = self.reading.as_ref().filter(|r| r.stopped.is_none())?;
        if t < r.first {
            return Some((r.from, r.first));
        }
        let k = (t - r.first) / PERIOD;
        Some((r.from + k as u32, r.first + (k + 1) * PERIOD))
    }

    fn end_reading(&mut self, t: u64) {
        if let Some(r) = self.reading.as_mut().filter(|r| r.stopped.is_none()) {
            r.stopped = Some(t);
        }
    }

    /// The drive sent to `place` at part `t`.
    pub fn travel_to(&mut self, place: u32, t: u64) {
        let take = t + TAKES;
        let from = match self.reached(t) {
            Some((last, _)) => last,
            None => self.spin.now(self.holds, take),
        };
        self.end_reading(t);
        self.holds = place;
        let ends = if self.for_stream { take + travel(from, place) } else { t };
        self.done_at = ends;
        self.spin = Spin::after_travel(place, ends);
    }

    /// The reading begun at part `t` where the drive holds, following `stream`: the part its first place comes.
    pub fn read(&mut self, t: u64, stream: Option<Arc<StreamSectors>>, mix: [u8; 4]) -> u64 {
        let take = t + TAKES;
        let first = if self.for_stream { take + PERIOD + travel(self.spin.now(self.holds, take), self.holds) } else { t };
        let from = self.holds;
        let given = stream.as_ref().map_or(0, |s| s.places.partition_point(|&p| p < from));
        self.reading = Some(Reading { from, first, stopped: None, stream, given, mix });
        self.done_at = t;
        first
    }

    /// The reading stopped at part `t` (or a stop with nothing being read).
    pub fn stop(&mut self, t: u64) {
        let take = t + TAKES;
        let reached = self.reached(t);
        if let Some((last, _)) = reached {
            self.holds = last;
        }
        self.end_reading(t);
        if !self.for_stream {
            if let Some((last, _)) = reached {
                self.spin = Spin::after_stop(last, t);
            }
            self.done_at = t;
            return;
        }
        let since = reached.map(|(last, next)| (last, take.saturating_sub(next.saturating_sub(PERIOD))));
        self.done_at = take + stop_time(since);
        if let Some((last, _)) = reached {
            self.spin = Spin::after_stop(last, take);
        }
    }

    /// A file of the game's read to its last place `last` at part `t` (at once: no load time): a reading under way
    /// ends, the reading is set for data, and the drive holds a turn back from the last place, as after a stop.
    pub fn file_read(&mut self, last: u32, t: u64) {
        self.end_reading(t);
        self.for_stream = false;
        self.holds = last;
        self.spin = Spin::after_stop(last, t);
        self.done_at = self.done_at.min(t);
    }

    /// The followed stream's sectors coming before part `until` (and not after the reading's stop) not handed on yet:
    /// each one's part, coding byte, sound bytes and mix.
    pub fn due(&mut self, until: u64) -> Vec<(u64, u8, Arc<[u8]>, [u8; 4])> {
        let mut out = Vec::new();
        let Some(r) = self.reading.as_mut() else { return out };
        let Some(s) = r.stream.clone() else { return out };
        let end = r.stopped.map_or(until, |t| until.min(t + 1));
        while let Some(&place) = s.places.get(r.given) {
            let at = r.first + (place - r.from) as u64 * PERIOD;
            if at >= end {
                break;
            }
            out.push((at, s.codings[r.given], Arc::from(s.sound(r.given)), r.mix));
            r.given += 1;
        }
        out
    }
}

/// Original's streams from the set: its folder (each stream and movie's sound read from it by the loads, as a line or
/// a movie of it starts, off the game's thread), each voice line's first place and each file's.
#[derive(Clone, PartialEq)]
pub struct StreamSet {
    pub dir: PathBuf,
    pub lines: Vec<u32>,
    /// Each file's first place and sectors, by the game's number for it.
    pub files: original_set::FilePlaces,
}

impl std::fmt::Debug for StreamSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StreamSet {{ {}, {} lines }}", self.dir.display(), self.lines.len())
    }
}

/// Original's streams from the set in `dir` (none: Original keeps Clear's pacing).
pub fn give_set(w: &mut World, dir: &Path) {
    let set = original_set::line_places(dir).zip(original_set::file_places(dir));
    w.sound.streams = set.map(|(l, files)| Arc::new(StreamSet { dir: dir.to_path_buf(), lines: l.places, files }));
}

/// Whether a stream reads whole: a coding byte and the sound bytes for every place (as original_set's `stream`).
fn whole(s: &StreamSectors) -> bool {
    s.codings.len() == s.places.len() && s.data.len() == s.places.len() * original_set::SECTOR_SOUND
}

/// The set's record `<kind>/<name>` asked of the loads (off the game's thread, in at the next step boundary), an
/// earlier ask not taken let go.
fn ask<T: Record + Send + 'static>(services: &mut Services<'_>, dir: &Path, asked: &mut Option<LoadId>, name: &str) {
    if let Some(old) = asked.take() {
        services.loads.let_go(old);
    }
    *asked = Some(services.loads.request_from::<T>(dir, &format!("{}/{name}", T::KIND)));
}

/// The drive's pacing is in force: Sound is Original and its streams are there.
pub fn pacing(w: &World) -> bool {
    w.sound_original && w.sound.streams.is_some() && !w.sound.original_failed
}

/// Now in parts: where the main loop's work has reached in its frame (Original's clock).
fn now(w: &World) -> u64 {
    original::main_part(w).unwrap_or(w.sound.drive.done_at)
}

/// Whether the drive has done its last order (always, out of Original).
pub fn free(w: &World) -> bool {
    !w.sound_original || w.sound.original_failed || w.sound.drive.done_at <= now(w)
}

/// The reading set for a stream, once the drive is free.
pub fn set_for_stream(w: &mut World) -> bool {
    if !free(w) {
        return false;
    }
    w.sound.drive.for_stream = true;
    true
}

/// The drive sent to voice line `line`'s place, once it is free.
pub fn travel_to_line(w: &mut World, line: u16) -> bool {
    if !free(w) {
        return false;
    }
    let place = w.sound.streams.as_ref().and_then(|s| s.lines.get(line as usize).copied()).unwrap_or(0);
    let t = now(w);
    w.sound.drive.travel_to(place, t);
    true
}

/// Voice line `line`'s stream asked of the loads as its start begins (Original's pacing only), to be in long before
/// its reading begins (`read_line`).
pub fn ask_line(w: &mut World, services: &mut Services<'_>, line: u16) {
    if !pacing(w) {
        return;
    }
    let (Some(set), Some(name)) = (w.sound.streams.clone(), super::voice::line(w, line).map(|l| l.stream.clone())) else { return };
    ask::<StreamSectors>(services, &set.dir, &mut w.sound.drive.line_asked, &name);
}

/// The reading of voice line `line` begun where the drive holds, once it is free and its stream asked is in (the
/// reading holds it; nothing of it is kept after): the stream's decoding started again on the sample it is begun.
pub fn read_line(w: &mut World, services: &mut Services<'_>, line: u16) -> bool {
    if !free(w) {
        return false;
    }
    let mut stream = None;
    if let Some(id) = w.sound.drive.line_asked {
        if !services.loads.is_done(id) {
            return false;
        }
        w.sound.drive.line_asked = None;
        stream = services.loads.take::<StreamSectors>(id).filter(whole).map(Arc::new);
    }
    let mix = if w.sound.voices.mono { MONO_MIX } else { STEREO_MIX };
    let t = now(w);
    w.sound.drive.read(t, stream, mix);
    original::stream_restart(w, t / super::notes::exact::PARTS);
    true
}

/// The reading stopped, once the drive is free.
pub fn stop_reading(w: &mut World) -> bool {
    if !free(w) {
        return false;
    }
    let t = now(w);
    w.sound.drive.stop(t);
    true
}

/// File `file` of the game's read now (Original's pacing only): the drive left at its last place.
fn file_read(w: &mut World, file: u32) {
    let Some(set) = w.sound.streams.clone() else { return };
    let (Some(&first), Some(&sectors)) = (set.files.first.get(file as usize), set.files.sectors.get(file as usize)) else { return };
    let t = now(w);
    w.sound.drive.file_read(first + sectors.max(1) - 1, t);
}

/// The game's file queue's reads followed (each sound pass, before the steps): its file read last, once new, leaves the
/// drive there.
pub fn follow_reads(w: &mut World) {
    if !pacing(w) {
        return;
    }
    let last = w.files.last_file;
    if last != w.sound.drive.file_seen {
        w.sound.drive.file_seen = last;
        if let Some(file) = last {
            file_read(w, file);
        }
    }
}

/// The record `name` read now from its file (a sound bank or song; Original's pacing only).
pub fn record_read(w: &mut World, name: &str) {
    if !pacing(w) {
        return;
    }
    if let Some((file, _)) = w.data.file_of_record(name) {
        file_read(w, file);
    }
}

/// A movie's sound turned on at its volume: Version 1's player's 80 a side of the input's 128, as the console's word.
const MOVIE_VOLUME: i16 = 80 << 8;

/// Movie `name`'s sound (the set's `movies/<name>`) asked of the loads as the movie begins, with its own record
/// (Original's pacing only): in by the time its reading begins (`movie_start`).
pub fn movie_ask(w: &mut World, services: &mut Services<'_>, name: &str) {
    if !pacing(w) {
        return;
    }
    let Some(set) = w.sound.streams.clone() else { return };
    ask::<MovieSound>(services, &set.dir, &mut w.sound.drive.movie_asked, name);
}

/// Movie `name`'s reading begun (its record's name; Original's pacing only), as the console's player orders it: at once
/// (a movie's orders are taken as they come, the drive's ring set for it), the drive sent to the movie file's first place
/// and reading from there, a sector a period, its sound's sectors followed (the set's `movies/<name>`, asked as it
/// began: `movie_ask`); the stream's decoding started again. Its sound is turned on once its first frame is whole
/// (`movie_frame`).
pub fn movie_start(w: &mut World, services: &mut Services<'_>, name: &str) {
    if !pacing(w) {
        return;
    }
    // Asked with the movie's own record, which is in: in with it.
    let asked = w.sound.drive.movie_asked.take();
    let m = asked.and_then(|id| services.loads.take::<MovieSound>(id)).filter(|m| whole(&m.stream) && m.heard_from >= m.first);
    let Some(m) = m else {
        eprintln!("[sound] the movie {name}: no sound of its in Original's set");
        return;
    };
    let mix = if w.sound.voices.mono { MONO_MIX } else { STEREO_MIX };
    let t = now(w);
    let drive = &mut w.sound.drive;
    drive.for_stream = false;
    drive.travel_to(m.first, t);
    let first = drive.read(t, Some(Arc::new(m.stream)), mix);
    drive.movie_heard_at = Some(first + u64::from(m.heard_from - m.first) * PERIOD);
    original::stream_restart(w, t / super::notes::exact::PARTS);
}

/// A frame of a playing movie (Original's pacing only): once its first frame's last sector has come, the sound turned on
/// as the console's player turns it on, the stream heard at its volume.
pub fn movie_frame(w: &mut World, services: &mut Services<'_>) {
    if !pacing(w) {
        return;
    }
    let Some(at) = w.sound.drive.movie_heard_at else { return };
    if now(w) < at {
        return;
    }
    w.sound.drive.movie_heard_at = None;
    original::stream_heard(w, services, true);
    original::stream_volume(w, services, MOVIE_VOLUME, MOVIE_VOLUME);
}

/// The movie's reading stopped (its last frame, or a skip; Original's pacing only), as the console's player stops it: its
/// sound's volume to nothing, the drive paused at once, holding the last place it read. The stream stays switched on
/// (Version 1's player never switches it off; the next line's own stop does).
pub fn movie_stop(w: &mut World, services: &mut Services<'_>) {
    if let Some(id) = w.sound.drive.movie_asked.take() {
        services.loads.let_go(id);
    }
    if !pacing(w) {
        return;
    }
    w.sound.drive.movie_heard_at = None;
    original::stream_volume(w, services, 0, 0);
    let t = now(w);
    w.sound.drive.for_stream = false;
    w.sound.drive.stop(t);
}

/// The stream's volume, as the game sets it for its voice lines (0-127, the options' voice volume taken in): to
/// Original's renderer as the console's words.
pub fn stream_volume(w: &mut World, services: &mut Services<'_>, level: i16) {
    let option = w.sound.requests.option_voice as i32;
    let v = ((level as i32 * option) >> 7) << 8;
    original::stream_volume(w, services, v as i16, v as i16);
}

#[cfg(test)]
mod tests {
    use super::*;

    const M10: u32 = 10 * A_MINUTE;

    fn services_and<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let path = Path::new("/nonexistent");
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(path);
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(&path.join("settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut services = Services {
            pace: &mut pace,
            loads: &mut loads,
            canvas: &mut canvas,
            textures: &mut textures,
            scene: &mut scene,
            mixer: None,
            settings: &mut settings,
            saves: &mut saves,
        };
        f(&mut services)
    }

    /// A set's folder of a test's own with one stream and one movie's sound, and a World in Original's pacing with it,
    /// line 1 that stream's.
    fn paced(what: &str) -> (World, PathBuf) {
        use engine::named::write_record;
        let dir = std::env::temp_dir().join(format!("sh-drive-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut stream = StreamSectors { places: vec![1000, 1008], codings: vec![1; 2], data: vec![7; 2 * original_set::SECTOR_SOUND] };
        write_record(&dir, "XA-TEST-1-0", &mut stream).unwrap();
        let mut movie = MovieSound { first: 2000, heard_from: 2004, stream: StreamSectors { places: vec![2002], ..stream.clone() } };
        movie.stream.codings.truncate(1);
        movie.stream.data.truncate(original_set::SECTOR_SOUND);
        write_record(&dir, "intro", &mut movie).unwrap();
        let mut w = World::default();
        w.sound_original = true;
        w.sound.streams = Some(Arc::new(StreamSet { dir: dir.clone(), lines: vec![0, 1000], files: Default::default() }));
        let line = |stream: &str| crate::records::streams::VoiceLine { stream: stream.into(), from: 0, length: 10 };
        w.sound.requests.voice.table = vec![Default::default(), line("XA-TEST-1-0")];
        assert!(pacing(&w));
        (w, dir)
    }

    /// Findings S15 and S24 of Dec 12: a line's stream is read by the loads, off the game's thread, asked as its start
    /// begins: its reading waits for the step boundary that brings it in, then follows it, and nothing of it is kept
    /// after (each start asks again).
    #[test]
    fn a_lines_stream_comes_through_the_loads() {
        let (mut w, dir) = paced("line");
        services_and(|s| {
            ask_line(&mut w, s, 1);
            assert!(w.sound.drive.line_asked.is_some());
            assert!(!read_line(&mut w, s, 1), "nothing read on the game's thread: held until the boundary");
            assert!(w.sound.drive.reading.is_none());
            s.loads.settle();
            assert!(read_line(&mut w, s, 1));
            let reading = w.sound.drive.reading.clone().unwrap();
            assert_eq!(reading.stream.map(|s| s.places.clone()), Some(vec![1000, 1008]), "the set's stream followed");
            assert_eq!(w.sound.drive.line_asked, None, "taken");
            assert!(pacing(&w));
            ask_line(&mut w, s, 1);
            s.loads.settle();
            assert!(read_line(&mut w, s, 1), "asked again at its next start: nothing kept");
            assert!(w.sound.drive.reading.as_ref().is_some_and(|r| r.stream.is_some()));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same for a movie's sound: asked as the movie begins, with the movie's own record, and taken as its reading
    /// begins; let go if the movie stops first.
    #[test]
    fn a_movies_sound_comes_through_the_loads() {
        let (mut w, dir) = paced("movie");
        services_and(|s| {
            movie_ask(&mut w, s, "intro");
            s.loads.settle();
            movie_start(&mut w, s, "intro");
            assert_eq!(w.sound.drive.reading.as_ref().and_then(|r| r.stream.as_ref()).map(|s| s.places.clone()), Some(vec![2002]));
            assert_eq!(w.sound.drive.movie_asked, None, "taken");
            assert!(pacing(&w));
            movie_ask(&mut w, s, "intro");
            s.loads.settle();
            movie_stop(&mut w, s);
            assert_eq!(w.sound.drive.movie_asked, None, "a movie stopped before its reading began: its ask let go");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Version 1's numbers: a near travel 0.05 or 0.1 s and its 25,401 parts; across the disc under a second; a hop
    /// ahead within a turn its places' periods.
    #[test]
    fn travel_times() {
        assert_eq!(travel(M10, M10 + 100), seconds(0.05) + MORE);
        assert_eq!(travel(M10, M10 + 1000), seconds(0.1) + MORE);
        assert!(travel(1000, 300_000) < PARTS_A_SECOND);
        assert_eq!(travel(M10, M10 + 1), 2 * PERIOD + MORE);
        assert_eq!(travel(M10, M10 - 3), (11 - 3) * PERIOD + MORE);
        assert_eq!(MORE, (PARTS_A_SECOND / 2000 + PARTS_A_SECOND / 1000) / 2);
    }

    /// A line read right after the drive's travel to it: two places short, three periods and the travel's more after
    /// the order is taken; its sectors a period apart from there; a stop a turn less two places after the last place
    /// read, at least 1,000,000 parts.
    #[test]
    fn a_line_read_and_stopped() {
        let t = 30 * A_MINUTE;
        let mut d = Drive { for_stream: true, ..Drive::default() };
        d.travel_to(t, 0);
        let arrived = d.done_at;
        assert_eq!(d.spin, Spin { at: t - 2, since: arrived, header: true });
        let stream = StreamSectors { places: vec![t - 8, t, t + 8, t + 16], codings: vec![1; 4], data: vec![0; 4 * original_set::SECTOR_SOUND] };
        let first = d.read(arrived, Some(Arc::new(stream)), STEREO_MIX);
        assert_eq!(first, arrived + TAKES + 3 * PERIOD + MORE);
        let due = d.due(first + 9 * PERIOD);
        assert_eq!(due.iter().map(|s| s.0).collect::<Vec<_>>(), vec![first, first + 8 * PERIOD]);
        // Stopped half a period after its eleventh place: the drive holds there, a turn back, until done.
        let at = first + 10 * PERIOD + PERIOD / 2;
        d.stop(at);
        let spt = turn(t) as u64;
        assert_eq!(d.holds, t + 10);
        assert_eq!(d.done_at, at + TAKES + ((spt - 2) * PERIOD - PERIOD / 2 - TAKES).max(STOP_LEAST));
        assert_eq!(d.spin.at, t + 10 - turn(t + 10));
        assert!(d.due(u64::MAX).is_empty(), "nothing after the stop");
        // A stop with nothing being read.
        d.stop(d.done_at);
        let before = d.done_at;
        d.stop(before);
        assert_eq!(d.done_at, before + TAKES + STOP_IDLE);
    }

    /// Holding after a travel: two short of the place, round the turn that ends two after it.
    #[test]
    fn holding() {
        let t = 30 * A_MINUTE;
        let spin = Spin::after_travel(t, 0);
        let spt = turn(t);
        assert_eq!(spin.now(t, 3 * PERIOD + 5), t + 1);
        assert_eq!(spin.now(t, 4 * PERIOD), t + 2 - spt);
        assert_eq!(spin.now(t, spt as u64 * PERIOD), t - 2);
    }
}
