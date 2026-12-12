// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The movies, converted once into frames of ours with their sound and show times (decision MOVIE-DATA): every movie
//! the game plays. The intro (file XA/C1_20670) and its other cut, played once an ending is reached (XA/C2_20670),
//! become the records `movies/intro` and `movies/intro_after_ending`; the game's numbered movies 0 to 17 (movie n is
//! file 2072 less n of the game's table, play_states.rs:226) the records `records::movies::NUMBERED` names: 17 the
//! opening, 16 Cheryl spotted, 15 to 4 the maps' event movies, 3 to 1 the endings', 0 the movie after the ending.
//!
//! A movie file is kept as its 2336-byte sectors (extract.rs): its sound's sectors (decision XA, decoded by xa.rs) and
//! its pictures' sectors, interleaved. A picture sector is its 8-byte subheader, then 32 bytes of header (16-bit words:
//! 0x0160, 0x8001, the sector's place in its frame, the frame's sector count; the frame's number, 32 bits; 32 bits
//! not read; its width and height, 16 bits each; the two words its data must start with), then 2016 bytes of the
//! frame's data. A frame is its sectors' data in their places' order, its size in pixels its header's. A frame whose
//! data does not start with its header's two words is dropped. Every movie plays by the same player; the intro, its
//! other cut and the opening are played whole: their last frame is the table's block count for the file less 7 (the
//! player given no length; the file's last 7 blocks hold no frame). An event movie is played to the table's block
//! count for its file itself. (Version 1 the same: reference/v1/native/src/fmv.rs:209-221 and 318, the event movie's
//! length reference/v1/native/src/core/play_states.rs:216-218.)
//!
//! A movie plays as a video (the owner, Nov 2 11:13 am: "It's just a video"): each frame at the movie's own
//! time, its sound with it. The movie's own clock is its sound's: a sound sector holds its frames of sound at its rate
//! and one comes every few sectors, so each sector lasts that sound's time over those sectors; a frame's show time is
//! the time from the first frame's first sector to its own, in the engine's game frames (`engine::pace::GAME_FRAME`,
//! 59.8173 a second, the frame the game runs on), to the nearest: a movie of 15 frames a second shows a frame every
//! 3.988 game frames, as Version 1 shows it, its pictures with its sound. The original console's decode lag (a
//! picture shown a refresh late or early by its decoder) is not kept. Every movie starts when the game's own rules
//! call the player (an event movie once its play state's fade-out and loading are done and the file queue is
//! empty): the console drive's seek and first read before the first picture (5 fields in Version 1 for every movie)
//! is a load wait, never kept. The player takes a frame once all its sectors are read and leaves its loop on the last
//! frame, so the last picture's hold is the movie's own time from the last frame's show time to its last sector read:
//! the screen is black from the first game frame after it. Every movie ends by this one rule (docs/notes/movie-end.md).
//!
//! Each frame is decoded (movie_pictures.rs) into its RGB picture, compressed on its own with zstd and written as a
//! record of its own (`movie_pictures/<name>-<place>`), read by the game while the movie plays.

use std::collections::BTreeMap;
use std::path::Path;

use engine::named::write_record;
use game::records::movies::{INTRO, INTRO_AFTER_ENDING, MovieFrame, MoviePicture, MovieRecord, NUMBERED};
use game::sound::original_set::{MovieSound, SECTOR_SOUND, StreamSectors};
#[cfg(test)]
use game::records::movies::{CHERYL_SPOTTED, OPENING};

use crate::Disc;
use crate::disc::XA_SECTOR;
use crate::movie_pictures;

/// The file the game numbers its movies back from: movie n is this file less n (play_states.rs:226).
const LAST_MOVIE: usize = 2072;
/// A movie file's last blocks that hold no frame.
const NO_FRAME_BLOCKS: u32 = 7;
/// The game's number of the opening, the one numbered movie played whole.
const OPENING_NUMBER: u32 = 17;

/// Where a movie's file is: by the game's movie number (the file LAST_MOVIE less it) or by its path.
#[derive(Clone, Copy)]
enum Source {
    Number(u32),
    Path(&'static str),
}

/// A movie converted: its record's name, its file and the blocks its last frame is short of its file's block count.
#[derive(Clone, Copy)]
struct Entry {
    name: &'static str,
    source: Source,
    short: u32,
}

/// Every movie the game plays: the intro's two cuts and the opening played whole, the rest as event movies.
fn movies() -> Vec<Entry> {
    let whole = |name, source| Entry { name, source, short: NO_FRAME_BLOCKS };
    let mut all = vec![whole(INTRO, Source::Path("XA/C1_20670")), whole(INTRO_AFTER_ENDING, Source::Path("XA/C2_20670"))];
    for (n, &name) in NUMBERED.iter().enumerate() {
        let n = n as u32;
        all.push(if n == OPENING_NUMBER {
            whole(name, Source::Number(n))
        } else {
            Entry { name, source: Source::Number(n), short: 0 }
        });
    }
    all
}

/// A game frame's length in nanoseconds, the unit of a show time: the engine's game frame (59.8173 a second), the
/// frame the game's rules run on, so a frame's show time matches the frames passed as its sound plays.
const GAME_FRAME_NANOS: u128 = engine::pace::GAME_FRAME.as_nanos();

/// A sector's subheader, a picture sector's header and its data; the header's first two words.
const SUBHEADER: usize = 8;
const HEADER: usize = 32;
const DATA: usize = 2016;
const PICTURE_SECTOR: [u16; 2] = [0x0160, 0x8001];

/// The subheader's kind bit for sound.
const SOUND: u8 = 0x04;

/// The subheader's bits the drive needs to hand a sector to the stream: sound, and to be played as it comes.
const PLAYED: u8 = 0x44;

/// The drive's count of a sector: 75 a second from the disc's very start, two seconds before a file's sector 0.
const LEAD_IN: u32 = 150;

/// A frame: its size, its data, the place of its first sector in the file and of the sector that completes it.
struct Frame {
    width: u16,
    height: u16,
    data: Vec<u8>,
    sector: usize,
    complete: usize,
}

/// A frame being gathered: its header's words, its sector count, its sectors' data by place and its first sector.
struct Gathering {
    width: u16,
    height: u16,
    starts: [u8; 8],
    count: usize,
    parts: BTreeMap<usize, Vec<u8>>,
    sector: usize,
}

/// A movie file's frames by number, up to `last`, each whole and starting with its header's two words.
fn frames(sectors: &[u8], last: u32) -> Result<BTreeMap<u32, Frame>, String> {
    let mut gathering: BTreeMap<u32, Gathering> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (at, s) in sectors.chunks_exact(XA_SECTOR).enumerate() {
        let h = &s[SUBHEADER..SUBHEADER + HEADER];
        let half = |i: usize| u16::from_le_bytes([h[i], h[i + 1]]);
        let word = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        if s[2] & SOUND != 0 || [half(0), half(2)] != PICTURE_SECTOR {
            continue;
        }
        let (place, count, number) = (half(4) as usize, half(6) as usize, word(8));
        if number == 0 || number > last || out.contains_key(&number) {
            continue;
        }
        let g = gathering.entry(number).or_insert_with(|| Gathering {
            width: half(16),
            height: half(18),
            starts: h[20..28].try_into().unwrap(),
            count,
            parts: BTreeMap::new(),
            sector: at,
        });
        if place >= g.count {
            return Err(format!("frame {number}: sector {place} of {}", g.count));
        }
        g.parts.insert(place, s[SUBHEADER + HEADER..SUBHEADER + HEADER + DATA].to_vec());
        if g.parts.len() == g.count {
            let g = gathering.remove(&number).unwrap();
            let data: Vec<u8> = g.parts.into_values().flatten().collect();
            if data.starts_with(&g.starts) {
                out.insert(number, Frame { width: g.width, height: g.height, data, sector: g.sector, complete: at });
            }
        }
    }
    Ok(out)
}

/// The sound's stream in a movie file: the number and channel of its first sound sector.
fn sound_stream(sectors: &[u8]) -> Option<(u8, u8)> {
    sectors.chunks_exact(XA_SECTOR).find(|s| s[2] & SOUND != 0).map(|s| (s[0], s[1]))
}

/// The movie's own clock: the game's frames `sectors` sectors last, to the nearest, by its sound: a sector of `per`
/// frames of sound at `rate` every `every` sectors.
fn time_of(sectors: usize, per: usize, rate: u32, every: usize) -> u32 {
    let (scaled, unit) = clock(sectors, per, rate, every);
    ((scaled + unit / 2) / unit) as u32
}

/// The first game frame at or after the time `sectors` sectors last on the movie's clock.
fn frame_after(sectors: usize, per: usize, rate: u32, every: usize) -> u32 {
    let (scaled, unit) = clock(sectors, per, rate, every);
    scaled.div_ceil(unit) as u32
}

/// `sectors` sectors' time on the movie's clock, in game frames: its top and bottom.
fn clock(sectors: usize, per: usize, rate: u32, every: usize) -> (u128, u128) {
    (sectors as u128 * per as u128 * 1_000_000_000, rate as u128 * every as u128 * GAME_FRAME_NANOS)
}

/// A movie file's sectors into its record (its frames 1 to `last`, each at its own time, and its sound), its frames'
/// pictures written under `data` as the movie `name`'s.
fn movie(sectors: &[u8], last: u32, data: &Path, name: &str) -> Result<MovieRecord, String> {
    let frames = frames(sectors, last)?;
    let (number, channel) = sound_stream(sectors).ok_or("a movie file without sound")?;
    let sound = crate::xa::decode(sectors, number, channel)?;
    // The sound's sectors: how many, and how far apart (evenly, all through).
    let places: Vec<usize> = sectors
        .chunks_exact(XA_SECTOR)
        .enumerate()
        .filter(|(_, s)| s[2] & SOUND != 0 && (s[0], s[1]) == (number, channel))
        .map(|(i, _)| i)
        .collect();
    let every = places.get(1).map(|&p| p - places[0]).ok_or("a movie's sound of one sector")?;
    if places.windows(2).any(|w| w[1] - w[0] != every) {
        return Err("a movie's sound sectors not evenly apart".into());
    }
    if sound.rate == 0 || sound.frames() % places.len() != 0 {
        return Err(format!("a movie's sound: {} frames in {} sectors", sound.frames(), places.len()));
    }
    let per = sound.frames() / places.len();
    let first = frames.values().next().ok_or("a movie without frames")?.sector;
    let shown: Vec<(u32, u32, &Frame)> =
        frames.iter().map(|(&n, f)| (n, time_of(f.sector - first, per, sound.rate, every), f)).collect();
    // The last picture's hold: from the last frame's show time to the game frame before its last sector is read (the
    // player takes it then and leaves its loop; the screen is black from the next game frame).
    let last = frames.values().next_back().ok_or("a movie without frames")?;
    let read = frame_after(last.complete + 1 - first, per, sound.rate, every);
    let hold = read - 1 - time_of(last.sector - first, per, sound.rate, every);
    // The frames decoded, compressed and written on every core, each on its own.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let per_thread = shown.len().div_ceil(threads).max(1);
    let mut out: Vec<MovieFrame> = Vec::with_capacity(shown.len());
    std::thread::scope(|scope| {
        let jobs: Vec<_> = shown
            .chunks(per_thread)
            .enumerate()
            .map(|(i, part)| {
                scope.spawn(move || {
                    part.iter()
                        .enumerate()
                        .map(|(j, &(number, show, f))| {
                            let rgb = movie_pictures::decode(&f.data, f.width as usize, f.height as usize)
                                .map_err(|e| format!("frame {number}: {e}"))?;
                            let rgb = zstd::bulk::compress(&rgb, 3).map_err(|e| format!("frame {number}: {e}"))?;
                            let file = MoviePicture::name(name, i * per_thread + j);
                            write_record(data, &file, &mut MoviePicture { rgb })
                                .map_err(|e| format!("movie_pictures/{file}: {e}"))?;
                            Ok(MovieFrame { number, show, width: f.width, height: f.height })
                        })
                        .collect::<Result<Vec<_>, String>>()
                })
            })
            .collect();
        for job in jobs {
            out.extend(job.join().map_err(|_| "a frame's decoder failed".to_string())??);
        }
        Ok::<(), String>(())
    })?;
    Ok(MovieRecord { hold, frames: out, sound })
}

/// The disc's file table number of the movie `name`'s file, its blocks less the ones its last frame is short of, and
/// its entry.
fn file_of(d: &Disc, name: &str) -> Result<(usize, u32, Entry), String> {
    let entry = movies().into_iter().find(|m| m.name == name).ok_or("a movie not converted")?;
    let file = match entry.source {
        Source::Number(n) => LAST_MOVIE - n as usize,
        Source::Path(path) => {
            crate::files::number(&crate::files::files(d), path).ok_or_else(|| format!("no movie file {path}"))?
        }
    };
    let row = d.state.table.get(file).ok_or_else(|| format!("the file table has no movie file {file}"))?;
    let last = (row.blocks as u32).checked_sub(entry.short).ok_or("a movie file of fewer than 7 blocks")?;
    Ok((file, last, entry))
}

/// The movie `name`, one of `movies()`, converted and written under `data`: its record and each frame's picture.
fn write(d: &Disc, data: &Path, name: &str) -> Result<(), String> {
    let (file, last, _) = file_of(d, name)?;
    let path = d.state.table[file].path();
    let sectors = d.file(&path)?;
    let mut movie = movie(&sectors, last, data, name).map_err(|e| format!("{path}: {e}"))?;
    write_record(data, name, &mut movie).map_err(|e| format!("movies/{name}: {e}"))
}

/// For the original sound set (version 4): each movie's sound as the disc holds it, under its record's name: its file's
/// first place (the drive's count), the place of the sector that completes its first frame (the console's player turns
/// the sound on once that frame is whole), and the sectors of its sound stream (the number and channel of its first sound
/// sector: the console's decoder follows the first stream it meets) with their places, coding bytes and sound bytes.
pub(crate) fn original_sounds(d: &Disc) -> Result<Vec<(String, MovieSound)>, String> {
    let mut out = Vec::new();
    for entry in movies() {
        let (file, last, _) = file_of(d, entry.name)?;
        let row = &d.state.table[file];
        let path = row.path();
        let sectors = d.file(&path)?;
        let first = row.sector + LEAD_IN;
        let (number, channel) = sound_stream(&sectors).ok_or_else(|| format!("{path}: a movie file without sound"))?;
        let opened = frames(&sectors, last)?.values().next().map(|f| f.complete).ok_or_else(|| format!("{path}: no first frame"))?;
        let mut stream = StreamSectors::default();
        for (i, s) in sectors.chunks_exact(XA_SECTOR).enumerate() {
            if s[0] == number && s[1] == channel && s[2] & PLAYED == PLAYED {
                stream.places.push(first + i as u32);
                stream.codings.push(s[3]);
                stream.data.extend_from_slice(&s[SUBHEADER..SUBHEADER + SECTOR_SOUND]);
            }
        }
        out.push((entry.name.to_string(), MovieSound { first, heard_from: first + opened as u32, stream }));
    }
    Ok(out)
}

pub fn convert(d: &Disc, data: &Path) -> Result<(), String> {
    for entry in movies() {
        write(d, data, entry.name)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::test_disc;

    /// The game frames from a movie's first frame to its frame `n` at 15 frames a second (these files' 10 sectors a
    /// frame), to the nearest: Version 1's 3.988 game frames a frame.
    fn shown_at(n: u32) -> u32 {
        (f64::from(n - 1) / 15.0 / engine::pace::GAME_FRAME.as_secs_f64()).round() as u32
    }

    /// The game frames `frames` of sound at 37,800 a second last.
    fn sound_game_frames(frames: usize) -> f64 {
        frames as f64 / 37_800.0 / engine::pace::GAME_FRAME.as_secs_f64()
    }

    /// The movie's own clock: 10 sectors a frame with a sound sector of 2016 frames at 37,800 every 8 sectors is
    /// 3.988 of the game's frames (15 frames a second against 59.8173 game frames); a time is rounded to the nearest
    /// frame, so the intro's 2,059 frames after its first come 8,211 game frames on, as Version 1 shows them.
    #[test]
    fn own_clock() {
        let time = |sectors| time_of(sectors, 2016, 37_800, 8);
        assert_eq!([time(0), time(10), time(20), time(20_590)], [0, 4, 8, 8211]);
        assert_eq!([time(1), time(2)], [0, 1]);
        assert!((1..=2060).all(|n| time(10 * (n as usize - 1)) == shown_at(n)));
    }

    /// A frame of a movie file decoded: its size, and a picture, not noise and not flat (its neighbouring pixels'
    /// steps add up to under the values' spread about their mean; noise's would be above it, about 4 / 3 of it).
    fn decoded_picture(f: &Frame, size: (u16, u16)) -> Vec<u8> {
        assert_eq!((f.width, f.height), size);
        let rgb = movie_pictures::decode(&f.data, f.width as usize, f.height as usize).unwrap();
        let grey: Vec<i64> = rgb.chunks_exact(3).map(|p| (p[0] as i64 + p[1] as i64 + p[2] as i64) / 3).collect();
        let steps: i64 = grey.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        let mean = grey.iter().sum::<i64>() / grey.len() as i64;
        let spread: i64 = grey.iter().map(|v| (v - mean).abs()).sum();
        assert!(spread > grey.len() as i64 * 2, "the frame is flat: spread {spread}, mean {mean}");
        assert!(steps < spread, "the frame: steps {steps}, spread {spread}");
        rgb
    }

    /// Movie `name` converted from the player's disc and written, its conversion's size and time printed; its record
    /// read back: frames 1 to its last, each at the movie's own time (these files: 10 sectors a frame, a sound sector
    /// every 8, so 3.988 of the game's frames a frame); a picture for each, frame `check`'s the one decoded
    /// from the file; its sound stereo at 37,800, all of its file's sound sectors (2016 stereo frames each).
    fn converted(d: &Disc, name: &str, check: u32) -> MovieRecord {
        let data = std::env::temp_dir().join(format!("sh-convert-movies-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let started = std::time::Instant::now();
        write(d, &data, name).unwrap();
        let took = started.elapsed();
        let size = std::fs::metadata(data.join("movies").join(format!("{name}.rec"))).unwrap().len();
        let files = || std::fs::read_dir(data.join("movie_pictures")).unwrap().map(|e| e.unwrap());
        let pictures: u64 = files().map(|e| e.metadata().unwrap().len()).sum();
        let took = took.as_secs_f64();
        println!("movie {name}: converted in {took:.2} s, its record {size} bytes, its pictures {pictures} bytes");

        let back = MovieRecord::read(&data, name).unwrap();
        let check_picture: MoviePicture =
            engine::named::read_record(&data, &MoviePicture::name(name, check as usize - 1)).unwrap();
        let pictures_kept = files().count();
        let _ = std::fs::remove_dir_all(&data);
        let (file, last, _) = file_of(d, name).unwrap();
        let path = d.state.table[file].path();
        let sectors = d.file(&path).unwrap();
        let in_file = frames(&sectors, last).unwrap();
        // The last frame (its 10 sectors or so) is read about 4 game frames after its show time: its picture held 3 or
        // 4, the screen black on the frame after.
        let complete = in_file[&last].complete + 1 - in_file[&1].sector;
        assert_eq!(back.hold + 1 + shown_at(last), frame_after(complete, 2016, 37_800, 8), "{name}");
        assert!((3..=4).contains(&back.hold), "{name}: hold {}", back.hold);
        println!("movie {name}: last picture held {}", back.hold);
        let kept: Vec<(u32, u32)> = back.frames.iter().map(|f| (f.number, f.show)).collect();
        assert_eq!(kept, (1..=last).map(|n| (n, shown_at(n))).collect::<Vec<_>>(), "{name}");
        let f = &in_file[&check];
        let rgb = decoded_picture(f, (f.width, f.height));
        assert_eq!(check_picture.picture(f.width, f.height).unwrap(), rgb);
        assert_eq!(pictures_kept, back.frames.len());
        assert_eq!((back.sound.rate, back.sound.stereo), (37_800, true));
        let sound_sectors = sectors.chunks_exact(XA_SECTOR).filter(|s| s[2] & SOUND != 0).count();
        assert_eq!(back.sound.frames(), sound_sectors * 2016);
        back
    }

    /// The opening converted from the player's disc: frames 1 to 338 (its 345 blocks less 7), 320x208, each 3.988 of
    /// the game's frames after the one before; its sound as long as its file's pictures, to within a second.
    #[test]
    fn opening_converted() {
        let d = test_disc();
        let record = converted(d, OPENING, 60);
        assert_eq!(record.frames.len(), 338);
        assert_eq!((record.frames[59].width, record.frames[59].height), (320, 208));
        let sound_frames = sound_game_frames(record.sound.frames());
        let last = record.frames.last().unwrap().show as f64;
        assert!((sound_frames - last).abs() < 60.0, "sound {sound_frames} game frames, pictures {last}");
    }

    /// map0_s00's event movie, movie 16 (file 2056), converted from the player's disc: its frames to its block count
    /// (119), its last 471 game frames after its first; its file's sound is its first 19 sound sectors' (about a
    /// second), the rest of the movie silent.
    #[test]
    fn cheryl_spotted_converted() {
        let d = test_disc();
        let record = converted(d, CHERYL_SPOTTED, 60);
        assert_eq!(record.frames.last().map(|f| (f.number, f.show)), Some((119, 471)));
        assert_eq!(record.frames.len(), 119);
        assert_eq!(record.sound.frames(), 19 * 2016);
    }

    /// Every other movie the game plays (movies 15 to 0, the maps' event movies and the endings') converted from the
    /// player's disc as an event movie: its frames 1 to its file's block count, each 3.988 of the game's frames after
    /// the one before, 320 x 208, its last picture held 3 or 4 game frames; its middle frame decoded.
    #[test]
    fn every_event_movie_converted() {
        let d = test_disc();
        let all = movies();
        assert_eq!(all.len(), 20, "the intro's two cuts and movies 0 to 17");
        for e in all.iter().filter(|e| matches!(e.source, Source::Number(n) if n < 16)) {
            assert_eq!(e.short, 0, "{}", e.name);
            let (file, last, _) = file_of(d, e.name).unwrap();
            // A frame of picture to check (a movie may cut to black at its middle): the first of its middle, third
            // and quarters that is not flat.
            let in_file = frames(&d.file(&d.state.table[file].path()).unwrap(), last).unwrap();
            let flat = |n: u32| {
                let f = &in_file[&n];
                let rgb = movie_pictures::decode(&f.data, f.width as usize, f.height as usize).unwrap();
                let (min, max) = rgb.iter().fold((255u8, 0u8), |(a, b), &v| (a.min(v), b.max(v)));
                max - min < 32
            };
            let check = [last / 2, last / 3, 2 * last / 3, last / 4, 3 * last / 4].into_iter().find(|&n| !flat(n));
            let record = converted(d, e.name, check.unwrap_or_else(|| panic!("{}: no frame of picture", e.name)));
            assert_eq!(record.frames.len() as u32, last, "{}", e.name);
            assert!(record.frames.iter().all(|f| (f.width, f.height) == (320, 208)), "{}", e.name);
        }
    }

    /// The intro and its other cut converted from the player's disc: frames 1 to 2060 (their 2067 blocks less 7, the
    /// game's intro length), so the intro's last frame comes 8211 of the game's frames (137.3 s) after its first; its
    /// sound as long as its file's pictures, to within a second; frame 300 decoded.
    #[test]
    fn intros_converted() {
        let d = test_disc();
        for name in [INTRO, INTRO_AFTER_ENDING] {
            let record = converted(d, name, 300);
            assert_eq!(record.frames.len(), 2060);
            assert_eq!(record.frames.last().map(|f| (f.number, f.show)), Some((2060, 8211)));
            let sound_frames = sound_game_frames(record.sound.frames());
            assert!((sound_frames - 8211.0).abs() < 60.0, "{name}: sound {sound_frames} game frames");
        }
    }
}
