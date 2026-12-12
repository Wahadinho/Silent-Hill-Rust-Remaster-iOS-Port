// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The converted records: found by their stamp, or made once from the player's disc. The one place the app calls the
//! disc reader (convert/): it identifies the disc in layers, builds the records beside the folder and moves them into
//! place whole, stamped with its version. After that the app starts without the disc.
//!
//! Two ways in: `ready`, for a disc given on the command line (or none: the records must be there), and `prepare`, for
//! the first open's window (first_open.rs), which tells how far along it is and hands a refusal back whole, so the
//! window can say it in the player's words and ask again.
//!
//! Sound: Original's data set is made with the records, inside them (`game::sound::original_set::FOLDER`), with its
//! own version line; the records' own files and stamp are not touched by it. A game whose set is not there (an install
//! whose records predate it) is not prepared: the first open asks for the disc again, as for records of an earlier
//! version. Without it Clear plays (sound::original::give_set).
//!
//! Whenever the disc is read again (a version that needs something new from it, or a prepared game that does not read),
//! the game is prepared again whole, as at a first open (the owner, Dec 12: "when we update the new one, it should
//! remove the old version 1.4 entirely, except for the saves"): the records read into a folder beside the prepared game,
//! which then takes its place whole, so the older version's prepared game goes with everything in it (its records, its
//! light and shade, its Sound: Original set); then the set and the light and shade are made afresh. The records and
//! the set are one build: a set not made (the disk full, say) takes the records made with it away, and the first open
//! says the preparing failed, never opening a game that would ask for the disc at every later open. The saves and
//! settings.txt are beside the prepared game in the app folder, never in it: they stay exactly as they are. A version
//! that needs nothing new from the disc never asks for it (first_open.rs `needs_disc`).

use std::path::Path;

/// What preparing is doing now, and how far along it is (what of it is done, how much there is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// Identifying the disc (reading every file of the game's to check it).
    Checking,
    /// Converting the disc into the records, step by step.
    Reading(usize, usize),
    /// The grounding the app carries, put in file by file (no tracing).
    Carried(usize, usize),
    /// The rooms' grounding, room by room.
    Rooms(usize, usize),
    /// The still objects' grounding, placement by placement.
    Objects(usize, usize),
}

/// How preparing ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The game is prepared.
    Ready,
    /// The disc reader refused the disc: nothing was written.
    Refused(convert::Refusal),
    /// The records were not made (the reason): the folder is as it was.
    Failed(String),
    /// The records are made but the grounding was not baked (the reason): the game plays without it.
    Unbaked(String),
}

/// The game under `data` prepared: made again whole from `disc` when one is given (the player chose it: the records
/// are not current, Sound: Original's set is not there, or the game prepared does not read) or when the records are not
/// current (identified first, a refusal handed back whole; the module's words), then the grounding baked (put in from what the app carries where it is these records'),
/// each part telling `tell` how far along it is. An error from `tell` stops it there (each part leaves the folder as it
/// was before that part).
pub fn prepare(disc: Option<&Path>, data: &Path, tell: &dyn Fn(Now) -> Result<(), String>) -> Ended {
    if disc.is_some() || !convert::is_current(data) {
        let Some(disc) = disc else {
            return Ended::Failed("no disc chosen".into());
        };
        if let Err(e) = tell(Now::Checking) {
            return Ended::Failed(e);
        }
        let d = match convert::Disc::identify(disc) {
            Ok(d) => d,
            Err(refusal) => return Ended::Refused(refusal),
        };
        // The game prepared again whole (the module's words): the records read, taking the place of the prepared game
        // and all in it; then Sound: Original's set, the reading's last step; then the light and shade, below.
        let steps = std::cell::Cell::new(0);
        eprintln!("[app] converting {} into {} (the prepared game made again whole)", disc.display(), data.display());
        let started = std::time::Instant::now();
        if let Err(e) = convert::convert_told(&d, data, &|done, of| {
            steps.set(of);
            tell(Now::Reading(done, of + 1))
        }) {
            return Ended::Failed(e);
        }
        eprintln!("[app] converted in {:.1} s", started.elapsed().as_secs_f64());
        let of = steps.get() + 1;
        // (The reading is done, and kept, only once its last share is told: a stop before that, the set's step under way
        // included, keeps nothing of it, as the Stopping words say by the last share told.)
        if let Err(e) = tell(Now::Reading(of - 1, of)).and_then(|()| make_set(&d, data)).and_then(|()| tell(Now::Reading(of, of))) {
            // The records and the set are one build: records with no set are no prepared game (the disc would be asked
            // for at every open after), so they go too, and the window says the preparing failed (the disk full, or
            // the reason) or was stopped, with nothing of it kept, as for a reading that failed; the disc is chosen again.
            match std::fs::remove_dir_all(data) {
                Ok(()) => eprintln!("[app] the reading not finished ({e}): the records made removed"),
                Err(r) => eprintln!("[app] the reading not finished ({e}); the records made not removed: {r}"),
            }
            return Ended::Failed(e);
        }
    }
    let told = |part, done, of| {
        tell(match part {
            crate::grounding::Part::Carried => Now::Carried(done, of),
            crate::grounding::Part::Rooms => Now::Rooms(done, of),
            crate::grounding::Part::Objects => Now::Objects(done, of),
        })
    };
    match crate::grounding::ready_told(data, &told) {
        Ok(()) => Ended::Ready,
        Err(e) => Ended::Unbaked(e),
    }
}

/// Whether the game under `data` is prepared: its records current, Sound: Original's set in them, and the rooms' and
/// still objects' grounding baked with them. A game not prepared, with no disc given, gets the first open's window
/// (first_open.rs).
pub fn prepared(data: &Path) -> bool {
    convert::is_current(data) && set_current(data) && crate::grounding::is_baked(data) && crate::grounding::objects_baked(data)
}

/// Whether Sound: Original's set is in the records under `data`, of this version.
pub fn set_current(data: &Path) -> bool {
    game::sound::original_set::is_current(&data.join(game::sound::original_set::FOLDER))
}

/// Sound: Original's set made in the records under `data` from the disc `d` (identified already); why not, for the
/// caller to say (the first open, as a preparing that failed; the command line, as its error).
fn make_set(d: &convert::Disc, data: &Path) -> Result<(), String> {
    let dir = data.join(game::sound::original_set::FOLDER);
    let started = std::time::Instant::now();
    convert::convert_set(d, &dir)?;
    eprintln!("[app] Sound: Original's set made in {} in {:.1} s", dir.display(), started.elapsed().as_secs_f64());
    Ok(())
}

/// The records under `data` ready: current by their stamp alone (no disc needed), else made from `disc`. The app's
/// own records (`own`: no `--records` given) whose Sound: Original set is not there yet are made again whole from the
/// disc when it can be had, as the first open does (the module's words); else Clear plays (said). Records made now come
/// with the set (one not made is this way's error: the records stay, without it), and with the rooms' grounding (traced once, or put in from what the app carries: nothing traced while
/// playing).
pub fn ready(disc: Option<&Path>, data: &Path, own: bool) -> Result<(), String> {
    let current = convert::is_current(data);
    if current && (!own || set_current(data)) {
        return Ok(());
    }
    let Some(disc) = disc else {
        if current {
            eprintln!("[app] no Sound: Original set in {} and no disc to make it from: Clear plays", data.display());
            return Ok(());
        }
        return Err(format!(
            "no converted records in {}: point the app at your Silent Hill disc (--disc <the .cue>, or SH_DISC)",
            data.display()
        ));
    };
    eprintln!("[app] converting {} into {} (the prepared game made again whole)", disc.display(), data.display());
    let started = std::time::Instant::now();
    let d = convert::Disc::open(disc)?;
    convert::convert_told(&d, data, &|_, _| Ok(()))?;
    eprintln!("[app] converted in {:.1} s", started.elapsed().as_secs_f64());
    if !convert::is_current(data) {
        return Err(format!("{}: converted, but its stamp does not read back", data.display()));
    }
    make_set(&d, data).map_err(|e| format!("Sound: Original's set not made in {}: {e}", data.display()))?;
    if let Err(e) = crate::grounding::ready(data) {
        eprintln!("[app] the rooms' grounding: {e}");
    }
    Ok(())
}

/// What opens cut hard (force quit, crash, power cut) left in the app folder `app_dir` and its records `data`: the
/// disc reader's folders beside the records (convert `sweep`), the grounding's folders being made in them (grounding.rs
/// `sweep`), the saves chosen being gathered (first_open.rs `sweep`). Only folders named by this app with the number of
/// a process no longer running (`running`): a running copy's are left to it. What was found, said.
pub fn sweep(app_dir: &Path, data: &Path, running: &dyn Fn(u32) -> bool) -> Vec<String> {
    let mut said = convert::sweep(data, running);
    said.extend(crate::grounding::sweep(data, running));
    said.extend(crate::first_open::sweep(app_dir, running));
    said
}

/// Whether the process numbered `pid` runs now: the system asked with a signal of none (nothing sent), a process
/// there, or one of another user's (not ours to signal), is running.
#[cfg(target_os = "macos")]
pub fn running(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return true };
    // SAFETY: kill with signal 0 sends nothing; it only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) }
}

/// Elsewhere every process is taken as running: nothing is swept.
#[cfg(not(target_os = "macos"))]
pub fn running(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Every file under `root` but those under `left_out` (a folder's name at the top) and the lock a running copy
    /// holds, by its path under `root`, with its bytes.
    fn files(root: &Path, left_out: &str) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, root: &Path, left_out: &str, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().to_path_buf();
                if rel == Path::new(left_out) || rel == Path::new("running.lock") {
                    continue;
                }
                if e.file_type().unwrap().is_dir() {
                    walk(&p, root, left_out, out);
                } else {
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, left_out, &mut out);
        out.sort();
        out
    }

    /// The command line's way in without a disc: the app's own records current but with no Sound: Original set are
    /// left as they are (Clear plays, said), never removed; records not current are an error naming the disc to give;
    /// records given with --records (not the app's) want no set.
    #[test]
    fn ready_without_the_disc_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("app-records-ready-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.join("data");
        std::fs::create_dir_all(data.join("grounding")).unwrap();
        let source = include_str!("../../convert/src/disc.rs");
        let line = source.lines().find(|l| l.starts_with("const CONVERTER_VERSION: &str = ")).expect("the converter's version");
        let stamp = format!("disc=616494480:1c2b2258\nconverter={}\n", line.split('"').nth(1).unwrap());
        std::fs::write(data.join("converted.txt"), &stamp).unwrap();
        std::fs::write(data.join("grounding/kept"), "k").unwrap();
        assert!(convert::is_current(&data) && !set_current(&data));
        assert_eq!(ready(None, &data, true), Ok(()));
        assert_eq!(ready(None, &data, false), Ok(()));
        assert_eq!(std::fs::read_to_string(data.join("grounding/kept")).unwrap(), "k", "nothing removed");
        assert_eq!(std::fs::read_to_string(data.join("converted.txt")).unwrap(), stamp);
        std::fs::write(data.join("converted.txt"), "disc=616494480:1c2b2258\nconverter=1\n").unwrap();
        assert!(ready(None, &data, true).is_err_and(|e| e.contains("--disc")));
        assert!(data.join("grounding/kept").exists(), "nothing removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The set's step failing or stopped (`OLD_APP` as below, a copy of a 1.4 install), the records moved into place
    /// already: stopped before the set, as a failure of the set is taken, then (the folder empty now) stopped at the
    /// reading's last share, the set made: each time the records just made go, nothing of the game is left (the older
    /// version's went when the records took its place), the preparing ends failed, and the window's words said by the
    /// last share told ("not kept") are true; everything beside the game stays. Reads the disc twice: run on purpose
    /// (`--ignored`).
    #[test]
    #[ignore]
    fn a_set_not_made_keeps_nothing() {
        let disc = PathBuf::from(std::env::var_os("SH_DISC").expect("SH_DISC names the disc"));
        let app = PathBuf::from(std::env::var_os("OLD_APP").expect("OLD_APP names the app folder"));
        let data = app.join("data");
        assert!(convert::is_current(&data) && !set_current(&data), "an older version's game");
        let beside = files(&app, "data");
        const STOP: &str = "stopped";
        // (The share before the last is told twice: as the records' last step, then before the set.)
        for (stop_at, nth) in [(1, 2), (0, 1)] {
            let seen = std::cell::Cell::new(0);
            let last = std::cell::Cell::new(None);
            let ended = prepare(Some(&disc), &data, &|now| match now {
                Now::Reading(done, of) if of > 2 && done + stop_at == of => {
                    seen.set(seen.get() + 1);
                    if seen.get() == nth { Err(STOP.into()) } else { Ok(last.set(Some(now))) }
                }
                Now::Checking | Now::Reading(..) => Ok(last.set(Some(now))),
                _ => panic!("past the reading: {now:?}"),
            });
            assert_eq!(ended, Ended::Failed(STOP.into()), "stopped {stop_at} before the end");
            assert!(!data.exists(), "nothing of the game kept");
            let words = crate::first_open::stopping_words(true, last.get());
            assert!(words.contains("is not kept"), "the words by the last share told ({:?}): {words}", last.get());
            assert_eq!(files(&app, "data"), beside, "the saves, settings.txt and the rest as they were");
            let left: Vec<_> = std::fs::read_dir(&app).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with("data")).collect();
            assert!(left.is_empty(), "nothing left: {left:?}");
        }
        let (line, _) = crate::first_open::failed_words("the sound set: No space left on device (os error 28)");
        assert_eq!(line, "Your Mac's disk is full", "a set not made for want of room said as such");
    }

    /// An older version's install (`OLD_APP`: an app folder made by the caller, as 1.4's: prepared records under
    /// `data/` with their light and shade and no Sound: Original set, and the player's `saves/` and `settings.txt`
    /// beside them): not prepared; with the disc (`SH_DISC`) the game is prepared again whole: the records read
    /// through, every step, so nothing of the older prepared game stays in `data/` (a file planted there goes, and its
    /// light and shade, made afresh after), the set made; everything beside `data/` (the saves, settings.txt, the
    /// player's answers) byte for byte as it was. The light and shade is stopped at its start (outside a bundle the card
    /// would trace it). Reads the disc: run on purpose (`--ignored`).
    #[test]
    #[ignore]
    fn an_older_game_is_prepared_again_whole() {
        let disc = PathBuf::from(std::env::var_os("SH_DISC").expect("SH_DISC names the disc"));
        let app = PathBuf::from(std::env::var_os("OLD_APP").expect("OLD_APP names the app folder"));
        let data = app.join("data");
        assert!(convert::is_current(&data) && !set_current(&data) && !prepared(&data), "an older version's game");
        assert!(crate::grounding::is_baked(&data), "with its light and shade");
        let planted = data.join("left-by-an-older-version.txt");
        std::fs::write(&planted, "1.4").unwrap();
        let beside = files(&app, "data");
        assert!(beside.iter().any(|(p, _)| p.starts_with("saves")) && beside.iter().any(|(p, _)| p == Path::new("settings.txt")));
        const STOP: &str = "stopped at the light and shade";
        let told = std::cell::RefCell::new(Vec::new());
        let ended = prepare(Some(&disc), &data, &|now| {
            if !matches!(now, Now::Checking | Now::Reading(..)) {
                return Err(STOP.into());
            }
            told.borrow_mut().push(now);
            Ok(())
        });
        assert!(matches!(&ended, Ended::Unbaked(why) if why.contains(STOP)), "{ended:?}");
        let told = told.into_inner();
        let Some(Now::Reading(_, of)) = told.last().copied() else { panic!("{told:?}") };
        assert!(of > 2, "the records read through: {told:?}");
        assert_eq!(told[0], Now::Checking);
        let mut reading = told[1..].to_vec();
        reading.dedup();
        assert_eq!(reading, (0..=of).map(|done| Now::Reading(done, of)).collect::<Vec<_>>(), "every step told");
        assert!(!planted.exists(), "nothing of the older prepared game stays");
        assert!(!crate::grounding::is_baked(&data) && !data.join("grounding").exists(), "its light and shade went with it");
        assert!(convert::is_current(&data) && set_current(&data), "the records and the set made");
        assert_eq!(files(&app, "data"), beside, "the saves, settings.txt and the rest beside the game as they were");
        let left: Vec<_> = std::fs::read_dir(&app).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with("data.")).collect();
        assert!(left.is_empty(), "nothing left beside the game: {left:?}");
    }
}
