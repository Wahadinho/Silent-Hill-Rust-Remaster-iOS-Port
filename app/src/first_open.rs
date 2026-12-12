// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The first open: the app opened with no prepared game and no disc given (the player's double-click). Before the
//! game's window, the app's own window (platform::panel) asks the player to choose their Silent Hill game with the
//! Mac's own file chooser, shows that it is preparing and how far along it is (the disc read into the records, then
//! the rooms' grounding and the still objects', put in from what the app carries when it holds them for these records,
//! else traced; records.rs `prepare`, on a thread of its own), then asks for their saves
//! (files or a folder, or skip; saves_import.rs `import`, called as it is), then the game starts in its window as
//! every later open does. A disc the reader refuses is said in the window in the player's words, its reason kept for a
//! report, and the player chooses again. Quitting while preparing stops at the next step: each part leaves the app
//! folder as it was before it, and the next open carries on from the parts done (a stop while the disc is read keeps
//! nothing of the reading: the disc is asked for again, as the Stopping words say). Return presses no button while
//! the work runs.
//!
//! The game is prepared when its records are current and its grounding baked (records.rs `prepared`); a game prepared
//! whose tables do not read at an open is said here and prepared again from the disc (`run`'s `unread`). The saves
//! question is the player's to answer, apart from the preparing: it is still to be asked while the Remaster has no
//! saves and the player has not pressed Skip (`saves_wanted`; Skip is kept in the app folder, `SKIPPED`). The
//! window closed at the question, or the app quit there, answers nothing: the next open asks again, the game already
//! prepared. A game prepared with the question answered goes straight to the game, exactly as before (`wanted`); an
//! app update that reads the disc again keeps the saves and the answer. The app menu's "Bring Saves…" (the owner, Dec 2:
//! beside Uninstall, for a change of mind after Skip or any time later) asks for the same question again, whatever was
//! skipped and also when the Remaster has saves (`ASKED`, kept in the app folder until the question is answered): at
//! the first window it comes before the game starts; chosen in the game, it comes when the Remaster opens again, and
//! the item offers to quit (nothing is brought in under a running game, which holds its own list of the saves and
//! numbers its next save by it). The command line's `--disc`, `SH_DISC`,
//! `--records` and the headless runs never come here (main.rs).
//!
//! Fixed numbers: none of ours beyond the window's (platform::panel).

use std::path::{Path, PathBuf};

use crate::records::{Ended, Now};

/// What the window says while preparing: its line, its words, and the share of the part done (none: working, how far
/// not known).
pub fn now_words(now: Now) -> (&'static str, String, Option<f64>) {
    let share = |done: usize, of: usize| Some(if of == 0 { 1.0 } else { done as f64 / of as f64 });
    match now {
        Now::Checking => ("Checking your game", "Making sure this is Silent Hill and that every file of it reads whole.".into(), None),
        Now::Reading(done, of) => (
            "Preparing your game",
            format!(
                "Taking the art, sound and movies from your disc. This happens once.\n\nPart 1 of 2: reading the disc, {}%.",
                percent(done, of)
            ),
            share(done, of),
        ),
        Now::Carried(done, of) => (
            "Preparing your game",
            format!(
                "Putting in the light and shade of every room, worked out ahead and carried in the Remaster, so nothing is worked out while you play.\n\nPart 2 of 2: the light and shade, {}%.",
                percent(done, of)
            ),
            share(done, of),
        ),
        Now::Rooms(done, of) => (
            "Preparing your game",
            format!(
                "Working out the light and shade of every room once, on your Mac's graphics card, so nothing is worked out while you play.\n\nPart 2 of 2: the rooms, {done} of {of}."
            ),
            share(done, of),
        ),
        Now::Objects(_, 0) => (
            "Preparing your game",
            "Working out the light and shade of every room once, on your Mac's graphics card, so nothing is worked out while you play.\n\nPart 2 of 2: finding the things standing in the rooms.".into(),
            None,
        ),
        Now::Objects(done, of) => (
            "Preparing your game",
            format!(
                "Working out the light and shade of every room once, on your Mac's graphics card, so nothing is worked out while you play.\n\nPart 2 of 2: the things standing in the rooms, {}%.",
                percent(done, of)
            ),
            share(done, of),
        ),
    }
}

fn percent(done: usize, of: usize) -> usize {
    if of == 0 { 100 } else { done * 100 / of }
}

/// What the window says of a disc the reader refused: its line, and its words with the reader's reason last (for a
/// report).
pub fn refusal_words(refusal: &convert::Refusal) -> (&'static str, String) {
    use convert::Refusal;
    let (line, words, why) = match refusal {
        Refusal::NotAnImage(why) => (
            "This isn't a disc image the Remaster can read",
            "Choose the disc image of your Silent Hill game: its .cue file, or the .bin beside it (a copy of the whole disc).",
            why,
        ),
        Refusal::NotSilentHill(why) => ("This disc image isn't Silent Hill", "It holds another disc. Choose the image of your Silent Hill disc.", why),
        Refusal::OtherRelease(why) => (
            "This is another release of Silent Hill",
            "For now the Remaster is built from the US disc of Silent Hill, version 1.1. This image is another country's release or another version.",
            why,
        ),
        Refusal::Damaged(why) => (
            "This copy of Silent Hill is damaged or incomplete",
            "It is the right disc, but some of its files don't read as they should. Make a fresh copy of your disc and choose it.",
            why,
        ),
        Refusal::Unopened(why) => (
            "The Remaster could not open the .bin beside this .cue",
            "It isn't there under the name the .cue gives, or the Mac didn't let the Remaster read it. Choose the .bin file itself.",
            why,
        ),
        Refusal::Compressed(why) => (
            "This disc image is compressed",
            "The Remaster reads the .cue and .bin of a disc. Turn this image back into a .bin and .cue, then choose the .cue.",
            why,
        ),
    };
    (line, format!("{words}\n\nIf you report it: {why}"))
}

/// What the window says over the choice of the disc: a first read; a read again, records of an earlier version there
/// (`converted_before`); or a read again because the game prepared does not read whole at this open (`unread`: why).
pub fn choose_words(converted_before: bool, unread: Option<&str>) -> (&'static str, String) {
    match unread {
        Some(why) => (
            "Choose your Silent Hill game again",
            format!(
                "Part of your prepared game is missing or damaged, so the Remaster reads your game once more, to build it again. Choose its disc image: the .cue file, or the .bin beside it. Your saves and settings stay as they are.\n\nIf you report it: {why}"
            ),
        ),
        None if converted_before => (
            "Choose your Silent Hill game again",
            "This version of the Remaster reads your game once more, to build it again. Choose its disc image: the .cue file, or the .bin beside it. Your saves and settings stay as they are.".to_string(),
        ),
        None => (
            "Choose your Silent Hill game",
            format!(
                "{} is built from your own copy of Silent Hill: the US disc, version 1.1. Choose its disc image: the .cue file, or the .bin beside it. It is read once; from then on the game opens straight away.",
                crate::APP_NAME
            ),
        ),
    }
}

/// Whether preparing the game under `data` needs the disc (then the window asks for it, and the game is prepared again
/// whole from it: records.rs): its records are not current (an earlier version's, or none), Sound: Original's set is
/// not in them, or the game prepared does not read at this open (`unread`). A game that wants only its light and shade
/// made (its version changed, or never finished) gets it without the disc: a version that needs nothing new from the
/// disc never asks for it.
pub fn needs_disc(data: &Path, unread: bool) -> bool {
    unread || !convert::is_current(data) || !crate::records::set_current(data)
}

/// How preparing's end is taken: a failure with no disc needed (the records current, so what failed was the light and
/// shade: its thread stopped, or never started) is the light and shade not prepared, offered to play without it as
/// such; there is no disc to choose again.
pub fn settled(ended: Ended, needs_disc: bool) -> Ended {
    match ended {
        Ended::Failed(why) if !needs_disc => Ended::Unbaked(why),
        ended => ended,
    }
}

/// What the "Stopping" window says: a stop while the disc is still being read (`now`, what the work told last; none
/// yet, or checking) keeps nothing of the reading, and the next open asks for the disc again; a stop once the disc is
/// read carries on at the next open, from the parts done.
pub fn stopping_words(needs_disc: bool, now: Option<Now>) -> &'static str {
    let reading = needs_disc
        && match now {
            None | Some(Now::Checking) => true,
            Some(Now::Reading(done, of)) => done < of,
            Some(_) => false,
        };
    if reading {
        "Finishing the step under way, then the Remaster closes. What it read of your disc is not kept: the next time you open it, you choose your game again and the reading starts over."
    } else {
        "Finishing the step under way, then the Remaster closes. The next time you open it, it carries on preparing."
    }
}

/// The room the prepared game takes on the disk, said when a write finds the disk full: the records and their light
/// and shade as this converter makes them from the US disc version 1.1 (1.9 GB measured, Dec 4), rounded up.
const ROOM: &str = "about 2 GB";

/// What the window says when the records were not made (`why`): the disk full (the system's own reason for a write that
/// found no room), else something else, said for a report. Either way nothing of it was kept and the disc can be
/// chosen again.
pub fn failed_words(why: &str) -> (&'static str, String) {
    if disk_full(why) {
        (
            "Your Mac's disk is full",
            format!("Preparing your game takes {ROOM} free, and nothing of it was kept. Make room on your Mac, then choose your game again.\n\nIf you report it: {why}"),
        )
    } else {
        (
            "Preparing stopped",
            format!("Something went wrong while reading your game, and nothing of it was kept. You can choose it again.\n\nIf you report it: {why}"),
        )
    }
}

/// Whether a reason ends in the system's own words for a write that found no room on the disk (no space left on the
/// device), as a failed write's reason gives them.
fn disk_full(why: &str) -> bool {
    #[cfg(target_os = "macos")]
    return why.contains(&std::io::Error::from_raw_os_error(libc::ENOSPC).to_string());
    #[cfg(not(target_os = "macos"))]
    return false;
}

/// What the window says after the saves were brought in: its line, its words, and whether any save came (or was
/// there already). `has_saves`: the Remaster has saves of its own (Bring Saves… asked again), so Skip goes on to the game
/// with them.
pub fn saves_words(report: &crate::saves_import::Report, has_saves: bool) -> (&'static str, String, bool) {
    let saves = |n: usize| if n == 1 { "1 save".to_string() } else { format!("{n} saves") };
    let refused = if report.refused.is_empty() {
        String::new()
    } else {
        format!("\n\n{} could not be read as saves. If you report it: {}", files(report.refused.len()), report.refused[0])
    };
    if report.written.is_empty() && report.already_there.is_empty() {
        return ("No saves found", format!("Nothing you chose could be read as a save. {}{refused}", again_words(has_saves)), false);
    }
    let mut words = format!("{} brought in.", saves(report.written.len()));
    if !report.already_there.is_empty() {
        words += &format!(" {} already here, kept as they are.", saves(report.already_there.len()));
    }
    if report.extras.as_ref().is_some_and(|e| e.after != e.before) {
        words += " The extras you unlocked came with them.";
    }
    ("Your saves are in", words + &refused, true)
}

/// What the window says the player may do after a choice that brought nothing in: Skip starts a new game, or (the
/// Remaster has saves) goes on to the game with them.
fn again_words(has_saves: bool) -> &'static str {
    if has_saves { "Choose again, or skip this and go on to the game." } else { "Choose again, or skip and start a new game." }
}

fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// What the player chose at the saves question (files and folders, mixed) brought into the app folder's saves and its
/// settings file: given to the import as they are, as the command line's `--import-saves` gives them (saves_import.rs
/// `import`, read in place: two files of one name from two folders are two files, each keeps its own date, a Remaster's
/// save files bring the extras beside their saves folder, and every line names the player's own file).
pub fn bring_in(chosen: &[PathBuf], app_dir: &Path) -> Result<crate::saves_import::Report, String> {
    crate::saves_import::import(chosen, &app_dir.join("saves"), &app_dir.join("settings.txt"))
}

/// Whether the first open's window comes before the game: the game is not prepared, or the saves question is still to
/// be asked (the window is the Mac's).
pub fn wanted(prepared: bool, app_dir: &Path) -> bool {
    !prepared || (cfg!(target_os = "macos") && saves_wanted(app_dir))
}

/// The player's Skip at the saves question, kept in the app folder (a file of this name): the question is answered.
const SKIPPED: &str = "saves-skipped.txt";

/// The player's Bring Saves… from the app menu, kept in the app folder (a file of this name) until the question it asks
/// for is answered: the question comes before the game, whatever was skipped and also when the Remaster has saves.
const ASKED: &str = "saves-asked.txt";

/// Whether the saves question is still to be asked: the player asked for it from the app menu, or the Remaster has no
/// saves and the player has not skipped it.
pub fn saves_wanted(app_dir: &Path) -> bool {
    app_dir.join(ASKED).exists() || (!app_dir.join(SKIPPED).exists() && !has_saves(&app_dir.join("saves")))
}

/// Bring Saves… chosen: kept, so the question comes before the game (now at the first window, else at the next open).
pub fn ask_for_saves(app_dir: &Path) -> Result<(), String> {
    let path = app_dir.join(ASKED);
    std::fs::create_dir_all(app_dir)
        .and_then(|_| std::fs::write(&path, "Bring Saves… was chosen in the app's menu: the Remaster asks for the saves before the game.\n"))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The saves question answered (saves brought in, or Skip): what the menu asked for is done, and a Skip is kept.
pub fn answered(app_dir: &Path, skipped: bool) {
    if skipped {
        skip(app_dir);
    }
    match std::fs::remove_file(app_dir.join(ASKED)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("[first open] {}: {e}: the saves question comes again", app_dir.join(ASKED).display());
        }
        _ => {}
    }
}

/// The saves question's line and words: for a Remaster with no saves, or (asked for from the menu) with saves of its
/// own, which stay.
pub fn question_words(has_saves: bool) -> (&'static str, String) {
    let words = if has_saves {
        "Choose your save files, or the folder that holds them. They come in beside the saves you have here, which stay as they are. Or skip this and go on to the game."
    } else {
        "If you have played before, choose your save files, or the folder that holds them. Or skip this and start a new game."
    };
    ("Bring your saves?", words.to_string())
}

/// The game's window is open (true), or the first open's window is still up (false): what Bring Saves… says.
static IN_GAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The game's window opens now.
pub fn game_opens() {
    IN_GAME.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The place of "Quit Now" among the buttons of Bring Saves… in the game.
const QUIT_NOW: usize = 1;

/// What the app menu's Bring Saves… says: its line, its words and its buttons (the first taken by Return). At the first
/// window the question comes before the game starts. In the game the saves are never brought in under it (the game
/// holds its list of saves, and writes its next save by it): the question comes when the Remaster opens again, so the
/// player quits, now or later.
pub fn menu_words(in_game: bool) -> (&'static str, String, &'static [&'static str]) {
    if in_game {
        (
            "Bring your saves?",
            format!(
                "{} asks for your saves when it opens. Quit it now, then open it again to choose them.\n\nWhat you have not saved in the game is lost when it quits: save first, then choose Bring Saves… again.",
                crate::APP_NAME
            ),
            &["Cancel", "Quit Now"],
        )
    } else {
        ("Bring your saves", format!("{} asks for your saves before the game starts.", crate::APP_NAME), &["OK"])
    }
}

/// The player's Skip kept, so the question is not asked again (not kept: asked again at the next open, said).
pub fn skip(app_dir: &Path) {
    let kept = std::fs::create_dir_all(app_dir).and_then(|_| {
        std::fs::write(
            app_dir.join(SKIPPED),
            "\"Bring your saves?\" was answered with Skip. Without this file the Remaster asks again when it opens, while it has no saves.\n",
        )
    });
    if let Err(e) = kept {
        eprintln!("[first open] the Skip not kept ({}: {e}): the saves question comes again", app_dir.join(SKIPPED).display());
    }
}

/// Whether the Remaster has saves in `folder` already (then the saves question is not asked): a save file's name
/// there (the folder's names alone are read, at every open of the window).
pub fn has_saves(folder: &Path) -> bool {
    std::fs::read_dir(folder)
        .is_ok_and(|entries| entries.flatten().any(|e| e.file_name().to_str().is_some_and(|n| crate::saves_import::remaster_number(n).is_some())))
}

/// The folder in the app folder that earlier versions copied the save files chosen into for the import, its name
/// before the process's number (now the files are given to the import as they are: `bring_in`).
const GATHERED: &str = "saves-chosen-";
/// The folder beside the Remaster's saves the import writes the saves brought into first (saves_import.rs `import`:
/// `saves.bringing-` and the process's number), removed once they are moved in.
const BRINGING: &str = "saves.bringing-";

/// The folders of chosen saves and of saves being brought in that an earlier open left in `app_dir` when it was cut
/// hard (force quit, crash, power cut): those of a process no longer running (`running`), removed; what was removed,
/// said.
pub fn sweep(app_dir: &Path, running: &dyn Fn(u32) -> bool) -> Vec<String> {
    [GATHERED, BRINGING]
        .into_iter()
        .flat_map(|prefix| convert::left_by_ended_runs(app_dir, prefix, running))
        .map(|folder| match std::fs::remove_dir_all(&folder) {
            Ok(()) => format!("removed {}, left by an open cut short", folder.display()),
            Err(e) => format!("{}, left by an open cut short, not removed: {e}", folder.display()),
        })
        .collect()
}

/// What a stopped preparing's parts end with.
const STOPPED: &str = "stopped by the player";

/// Preparing on a thread of its own: what it is doing now, and the player's stop.
struct Work {
    now: std::sync::Arc<std::sync::Mutex<Option<Now>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<Ended>>,
    /// Why the thread did not start.
    unstarted: Option<String>,
}

impl Work {
    fn start(disc: Option<PathBuf>, data: PathBuf) -> Work {
        Work::spawn(move |tell| crate::records::prepare(disc.as_deref(), &data, tell))
    }

    /// `job` on the preparing thread, told what the player's stop says at each of its steps (`tell`).
    fn spawn(job: impl FnOnce(&dyn Fn(Now) -> Result<(), String>) -> Ended + Send + 'static) -> Work {
        use std::sync::atomic::Ordering;
        let now = std::sync::Arc::new(std::sync::Mutex::new(None));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (told, stopped) = (now.clone(), stop.clone());
        let spawned = std::thread::Builder::new().name("preparing".into()).spawn(move || {
            job(&|state| {
                if stopped.load(Ordering::Relaxed) {
                    return Err(STOPPED.into());
                }
                *told.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
                Ok(())
            })
        });
        PREPARING.store(spawned.is_ok(), Ordering::Relaxed);
        match spawned {
            Ok(thread) => Work { now, stop, thread: Some(thread), unstarted: None },
            Err(e) => Work { now, stop, thread: None, unstarted: Some(format!("the preparing thread: {e}")) },
        }
    }

    fn now(&self) -> Option<Now> {
        *self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn end(mut self) -> Ended {
        let ended = match self.thread.take().map(std::thread::JoinHandle::join) {
            Some(Ok(ended)) => ended,
            Some(Err(_)) => Ended::Failed("the preparing thread stopped".into()),
            None => Ended::Failed(self.unstarted.take().unwrap_or_default()),
        };
        PREPARING.store(false, std::sync::atomic::Ordering::Relaxed);
        ended
    }

    /// Stopped, and ended once the step under way is done (`wait` while it runs: the window's own wait), so nothing of
    /// it writes the app folder after.
    fn stop_and_end(self, mut wait: impl FnMut(&Work)) -> Ended {
        self.stop();
        while self.running() {
            wait(&self);
        }
        self.end()
    }
}

/// The preparing thread runs now (from its start to its end: it writes into the app folder).
static PREPARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Uninstall was answered yes while preparing ran (`uninstall_after_preparing`), and whether its way keeps the saves.
static UNINSTALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static UNINSTALL_KEEPS_SAVES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Uninstall answered yes, the way chosen `way` (uninstall.rs; the menu item answers while the first open's window
/// waits). True: preparing runs now, so the first open's window stops it, waits for the step under way to end, then
/// removes what the way removes and quits (O49, F81: preparing writes its records into the app folder, and would make
/// them again after they went). False: nothing prepares now: the app is removed at once.
pub fn uninstall_after_preparing(way: crate::uninstall::Way) -> bool {
    use std::sync::atomic::Ordering;
    if !PREPARING.load(Ordering::Relaxed) {
        return false;
    }
    UNINSTALL_KEEPS_SAVES.store(way == crate::uninstall::Way::KeepSaves, Ordering::Relaxed);
    UNINSTALL.store(true, Ordering::Relaxed);
    true
}

/// The way Uninstall was answered with while preparing ran.
fn uninstall_way() -> crate::uninstall::Way {
    if UNINSTALL_KEEPS_SAVES.load(std::sync::atomic::Ordering::Relaxed) { crate::uninstall::Way::KeepSaves } else { crate::uninstall::Way::Everything }
}

/// What the first open's window says while it waits to uninstall the way `way`: its line and words.
fn uninstalling_words(way: crate::uninstall::Way) -> (&'static str, &'static str) {
    match way {
        crate::uninstall::Way::Everything => {
            ("Uninstalling", "Finishing the step under way, then the Remaster and everything it keeps on this Mac for you are removed.")
        }
        crate::uninstall::Way::KeepSaves => (
            "Uninstalling",
            "Finishing the step under way, then the Remaster and everything it keeps on this Mac for you are removed, all but your saves and settings.",
        ),
    }
}

#[cfg(target_os = "macos")]
pub use mac::{add_to_menu, run};

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use platform::panel::{Answer, Bar, Panel};

    const CHOOSE: &str = "Choose…";
    const CHOOSE_AGAIN: &str = "Choose Again…";
    const QUIT: &str = "Quit";

    /// "Bring Saves…" in the app menu, above Uninstall, for the app folder `app_dir`: a change of mind after Skip, or
    /// more saves at any time. It opens the first open's own saves question and import, never another: at the first
    /// window the question comes before the game starts; in the game, at the next open (`menu_words`). Main thread,
    /// once the app has started.
    pub fn add_to_menu(app_dir: PathBuf) {
        if let Err(e) = platform::menu::add_app_item("Bring Saves…", move || chosen(&app_dir)) {
            eprintln!("[first open] no Bring Saves item in the app menu: {e}");
        }
    }

    fn chosen(app_dir: &Path) {
        let in_game = IN_GAME.load(std::sync::atomic::Ordering::Relaxed);
        let (line, words, buttons) = menu_words(in_game);
        let unkept = |e: String| {
            eprintln!("[first open] Bring Saves not kept: {e}");
            let _ = platform::menu::ask("Your saves could not be asked for", &format!("If you report it: {e}"), &["OK"], None);
        };
        if !in_game {
            match ask_for_saves(app_dir) {
                Ok(()) => eprintln!("[first open] Bring Saves chosen at the first window: {:?}", platform::menu::ask(line, &words, buttons, None)),
                Err(e) => unkept(e),
            }
            return;
        }
        let answer = platform::menu::ask(line, &words, buttons, None);
        eprintln!("[first open] Bring Saves chosen in the game: {answer:?}");
        if answer == Ok(QUIT_NOW) {
            match ask_for_saves(app_dir) {
                Ok(()) => platform::menu::quit(),
                Err(e) => unkept(e),
            }
        }
    }

    /// The first open, then the game's window (window.rs), on the app's one event loop. `unread`: the game prepared
    /// did not read at this open (why: window.rs `run`), so it is prepared again from the disc, said. A game that does
    /// not read once the first open is done (prepared now, or prepared before and come for its saves question) is said
    /// and prepared again the same way, never closed on without a word.
    pub fn run(o: crate::window::Options, unread: Option<String>) -> Result<(), String> {
        platform::menu::name_app(crate::APP_NAME);
        platform::mac::run_window_after(move || {
            // The app menu's Bring Saves… and Uninstall (uninstall.rs) from the first open on.
            add_to_menu(o.app_dir.clone());
            crate::uninstall::add_to_menu(o.app_dir.clone());
            let mut unread = unread;
            loop {
                let mut panel = Panel::new(crate::APP_NAME, o.deadline)?;
                // (A game prepared already comes here for its saves question alone, or to be prepared again.)
                let ready = unread.is_none() && crate::records::prepared(&o.data);
                if !(ready || prepare(&mut panel, &o.data, &o.app_dir, unread.take())) || !saves(&mut panel, &o.app_dir) {
                    eprintln!("[first open] the player quit before the game");
                    return Ok(None);
                }
                drop(panel);
                match crate::window::opening(o.clone()) {
                    Ok(opened) => {
                        game_opens();
                        return Ok(Some(opened));
                    }
                    Err(e) => {
                        eprintln!("[first open] {e}: the game is prepared again from the disc");
                        unread = Some(e);
                    }
                }
            }
        })
        .map_err(|e| e.to_string())
    }

    /// The game prepared under `data`, the disc asked for while it needs it (`needs_disc`: its records not current,
    /// Sound: Original's set not there, or the game prepared does not read, `unread`: why), the game then prepared again
    /// whole from it (records.rs). False: the player quit. Uninstall chosen while it prepares
    /// (`uninstall_after_preparing`): the app folder `app_dir` and the rest removed once the step under way has ended,
    /// and the app quits.
    fn prepare(panel: &mut Panel, data: &Path, app_dir: &Path, unread: Option<String>) -> bool {
        let needs_disc = needs_disc(data, unread.is_some());
        // The words over the choice: a first read, a read again (records of an earlier version there), or a read again
        // of a game prepared that does not read.
        let (mut line, mut words) = choose_words(data.join("converted.txt").exists(), unread.as_deref());
        let mut button = CHOOSE;
        loop {
            let disc = if needs_disc {
                panel.show(line, &words, Bar::None, &[button, QUIT]);
                let answer = panel.ask();
                eprintln!("[first open] the game's choice: {answer:?}");
                if answer != Answer::Pressed(0) {
                    return false;
                }
                match panel.choose("Choose your Silent Hill disc image: the .cue file, or the .bin beside it.", "Choose", false, false) {
                    Some(chosen) if !chosen.is_empty() => chosen.into_iter().next(),
                    _ => continue,
                }
            } else {
                None
            };
            if let Some(d) = &disc {
                eprintln!("[first open] the disc chosen: {}", d.display());
            }
            let work = Work::start(disc, data.to_path_buf());
            // (Quit is no button Return presses while the work runs: a stray Return never stops it.)
            let answer = panel.wait(|p| {
                if UNINSTALL.load(std::sync::atomic::Ordering::Relaxed) {
                    work.stop();
                    let (line, words) = uninstalling_words(uninstall_way());
                    p.show(line, words, Bar::Waiting, &[]);
                } else if let Some(now) = work.now() {
                    let (line, words, share) = now_words(now);
                    p.show_working(line, &words, share.map_or(Bar::Waiting, Bar::Share), &[QUIT]);
                }
                work.running()
            });
            if UNINSTALL.load(std::sync::atomic::Ordering::Relaxed) {
                uninstall_once_stopped(panel, work, app_dir);
            }
            if answer != Answer::Done {
                eprintln!("[first open] while preparing: {answer:?}");
                work.stop();
                panel.show("Stopping", stopping_words(needs_disc, work.now()), Bar::Waiting, &[]);
                // (The close button again waits on: the step under way ends first, so nothing is left half made.)
                while work.running() && !panel.past_deadline() {
                    panel.wait(|_| work.running() && !UNINSTALL.load(std::sync::atomic::Ordering::Relaxed));
                    if UNINSTALL.load(std::sync::atomic::Ordering::Relaxed) {
                        uninstall_once_stopped(panel, work, app_dir);
                    }
                }
                eprintln!("[first open] preparing stopped: {:?}", work.end());
                return false;
            }
            match settled(work.end(), needs_disc) {
                Ended::Ready => return true,
                Ended::Refused(refusal) => {
                    eprintln!("[first open] the disc refused: {refusal}");
                    (line, words) = refusal_words(&refusal);
                    button = CHOOSE_AGAIN;
                }
                Ended::Failed(e) => {
                    eprintln!("[first open] the records not made: {e}");
                    (line, words) = failed_words(&e);
                    button = CHOOSE_AGAIN;
                }
                Ended::Unbaked(e) => {
                    eprintln!("[first open] the grounding not baked: {e}");
                    panel.show(
                        "The light and shade could not be prepared",
                        &format!("You can play without it; the Remaster tries again the next time it opens.\n\nIf you report it: {e}"),
                        Bar::None,
                        &["Play", QUIT],
                    );
                    return panel.ask() == Answer::Pressed(0);
                }
            }
        }
    }

    /// Uninstall answered yes while preparing ran: preparing stopped and ended at the end of the step under way (the
    /// window says so meanwhile), then what its way removes removed and the app quit (uninstall.rs): nothing writes the
    /// app folder after.
    fn uninstall_once_stopped(panel: &mut Panel, work: Work, app_dir: &Path) -> ! {
        let way = uninstall_way();
        let (line, words) = uninstalling_words(way);
        panel.show(line, words, Bar::Waiting, &[]);
        let ended = work.stop_and_end(|w| {
            panel.wait(|_| w.running());
            if panel.past_deadline() {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        eprintln!("[first open] preparing stopped for Uninstall: {ended:?}");
        crate::uninstall::remove_and_quit(app_dir, way)
    }

    /// The player's saves brought in while the question is still to be asked (the Remaster has none and the player has
    /// not skipped it, or the player asked for it from the app menu), or skipped now. False: the player quit, the
    /// question unanswered.
    fn saves(panel: &mut Panel, app_dir: &Path) -> bool {
        let folder = app_dir.join("saves");
        if !saves_wanted(app_dir) {
            eprintln!("[first open] the Remaster has saves already, or the player skipped, and Bring Saves was not chosen: no saves question");
            return true;
        }
        let (mut line, mut words) = question_words(has_saves(&folder));
        let mut button = "Choose Saves…";
        loop {
            panel.show(line, &words, Bar::None, &[button, "Skip"]);
            let answer = panel.ask();
            eprintln!("[first open] the saves question: {answer:?}");
            match answer {
                Answer::Pressed(0) => {}
                Answer::Pressed(_) => {
                    answered(app_dir, true);
                    return true;
                }
                _ => return false,
            }
            let Some(chosen) = panel.choose("Choose your save files, or the folder that holds them.", "Bring In", true, true) else { continue };
            if chosen.is_empty() {
                continue;
            }
            match bring_in(&chosen, app_dir) {
                Ok(report) => {
                    for l in crate::saves_import::report_lines(&report, &folder) {
                        eprintln!("[first open] {l}");
                    }
                    let (l, w, any) = saves_words(&report, has_saves(&folder));
                    if any {
                        answered(app_dir, false);
                        panel.show(l, &w, Bar::None, &["Play"]);
                        if panel.ask() != Answer::Pressed(0) {
                            return false;
                        }
                        if !saves_wanted(app_dir) {
                            return true;
                        }
                        // (Bring Saves… chosen again meanwhile: the question once more.)
                        (line, words) = question_words(true);
                        button = "Choose Saves…";
                        continue;
                    }
                    (line, words) = (l, w);
                }
                Err(e) => {
                    eprintln!("[first open] the saves not brought in: {e}");
                    line = "Your saves could not be brought in";
                    words = format!("{}\n\nIf you report it: {e}", again_words(has_saves(&folder)));
                }
            }
            button = CHOOSE_AGAIN;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("app-first-open-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Each refusal is said in its own words, the reader's reason last; the progress words say the part and its share.
    #[test]
    fn the_words() {
        use convert::Refusal;
        let (line, words) = refusal_words(&Refusal::OtherRelease("its boot names another program".into()));
        assert_eq!(line, "This is another release of Silent Hill");
        assert!(words.ends_with("If you report it: its boot names another program"), "{words}");
        let lines: Vec<&str> = [
            Refusal::NotAnImage(String::new()),
            Refusal::Unopened(String::new()),
            Refusal::Compressed(String::new()),
            Refusal::NotSilentHill(String::new()),
            Refusal::Damaged(String::new()),
        ]
        .iter()
        .map(|r| refusal_words(r).0)
        .collect();
        assert_eq!(lines.len(), 5);
        assert!(lines.iter().all(|l| !l.is_empty()));
        assert_eq!(refusal_words(&Refusal::Damaged(String::new())).0, "This copy of Silent Hill is damaged or incomplete");
        assert_eq!(now_words(Now::Checking).2, None);
        let (_, words, share) = now_words(Now::Reading(5, 20));
        assert!(words.ends_with("Part 1 of 2: reading the disc, 25%."), "{words}");
        assert_eq!(share, Some(0.25));
        assert!(now_words(Now::Rooms(3, 40)).1.ends_with("the rooms, 3 of 40."));
        assert_eq!(now_words(Now::Objects(0, 0)).2, None, "how many not known yet");
        assert_eq!(now_words(Now::Objects(10, 40)).2, Some(0.25));
        let (_, words, share) = now_words(Now::Carried(1, 4));
        assert!(words.ends_with("Part 2 of 2: the light and shade, 25%."), "{words}");
        assert!(!words.contains("graphics card"), "no tracing said: {words}");
        assert_eq!(share, Some(0.25));
    }

    /// A .bin beside a chosen .cue that does not open, and a compressed image, are each said in their own words with
    /// the way on: the .bin itself; the image turned back into a .bin and .cue.
    #[test]
    fn the_words_of_a_disc_not_opened_or_compressed() {
        use convert::Refusal;
        let (line, words) = refusal_words(&Refusal::Unopened("/x/a.bin: Operation not permitted (os error 1)".into()));
        assert!(line.contains("could not open the .bin"), "{line}");
        assert!(words.contains("Choose the .bin file itself") && words.ends_with("Operation not permitted (os error 1)"), "{words}");
        let (line, words) = refusal_words(&Refusal::Compressed("/x/game.chd is a compressed disc image (CHD)".into()));
        assert_eq!(line, "This disc image is compressed");
        assert!(words.contains("back into a .bin and .cue"), "{words}");
    }

    /// The converter's version as convert/src/disc.rs names it (a stamp of current records, for a test).
    fn converter_version() -> &'static str {
        let source = include_str!("../../convert/src/disc.rs");
        let line = source.lines().find(|l| l.starts_with("const CONVERTER_VERSION: &str = ")).expect("the converter's version");
        line.split('"').nth(1).expect("its number")
    }

    /// A game prepared by its stamps whose tables do not read (a record lost or cut short after it was prepared) is
    /// not taken as ready: the first open asks for the disc again, saying why, and the disc chosen is read though the
    /// stamps say the records are current.
    #[test]
    fn a_game_prepared_that_does_not_read_is_prepared_again() {
        let dir = temp("unread");
        let data = dir.join("data");
        std::fs::create_dir_all(data.join("grounding")).unwrap();
        std::fs::create_dir_all(data.join(crate::grounding::OBJECTS)).unwrap();
        std::fs::write(data.join("converted.txt"), format!("disc=616494480:1c2b2258\nconverter={}\n", converter_version())).unwrap();
        std::fs::write(data.join("grounding").join("baked"), crate::grounding::VERSION).unwrap();
        std::fs::write(data.join(crate::grounding::OBJECTS).join("baked"), crate::grounding::OBJECTS_VERSION).unwrap();
        let set = data.join(game::sound::original_set::FOLDER);
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join(game::sound::original_set::VERSION_FILE), game::sound::original_set::VERSION).unwrap();
        assert!(crate::records::prepared(&data), "the stamps alone say prepared");
        let why = game::GameData::read(&data).err().expect("its tables do not read").to_string();
        let (line, words) = choose_words(true, Some(&why));
        assert_eq!(line, "Choose your Silent Hill game again");
        assert!(words.contains("missing or damaged") && words.ends_with(&why), "{words}");
        let not_a_disc = dir.join("notes.txt");
        std::fs::write(&not_a_disc, "not a disc").unwrap();
        let ended = crate::records::prepare(Some(&not_a_disc), &data, &|_| Ok(()));
        assert!(matches!(ended, Ended::Refused(convert::Refusal::NotAnImage(_))), "the disc chosen is read: {ended:?}");
        assert_eq!(choose_words(true, None).0, "Choose your Silent Hill game again");
        assert_eq!(choose_words(false, None).0, "Choose your Silent Hill game");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The disc is asked for only when the game needs something new from it: records of another version (1.4's for a
    /// later converter), or no Sound: Original set in them (1.4's install opened by 1.5), or a game that does not read.
    /// A game that wants only its light and shade made again (its version changed) is not asked for it; one fully
    /// prepared goes straight on. The words over the choice say the game is built again and the saves and settings stay.
    #[test]
    fn the_disc_is_asked_for_only_when_needed() {
        let dir = temp("needs-disc");
        let data = dir.join("data");
        let set = data.join(game::sound::original_set::FOLDER);
        std::fs::create_dir_all(data.join("grounding")).unwrap();
        std::fs::create_dir_all(data.join(crate::grounding::OBJECTS)).unwrap();
        std::fs::create_dir_all(&set).unwrap();
        let stamp = |converter: &str| std::fs::write(data.join("converted.txt"), format!("disc=616494480:1c2b2258\nconverter={converter}\n")).unwrap();
        stamp(converter_version());
        std::fs::write(data.join("grounding").join("baked"), crate::grounding::VERSION).unwrap();
        std::fs::write(data.join(crate::grounding::OBJECTS).join("baked"), crate::grounding::OBJECTS_VERSION).unwrap();
        std::fs::write(set.join(game::sound::original_set::VERSION_FILE), game::sound::original_set::VERSION).unwrap();
        assert!(crate::records::prepared(&data) && !needs_disc(&data, false), "prepared: straight on");
        assert!(needs_disc(&data, true), "a game that does not read");
        std::fs::write(data.join("grounding").join("baked"), "an earlier bake").unwrap();
        assert!(!crate::records::prepared(&data) && !needs_disc(&data, false), "the light and shade alone: no disc");
        std::fs::write(set.join(game::sound::original_set::VERSION_FILE), "original sound set 3").unwrap();
        assert!(needs_disc(&data, false), "an earlier Sound: Original set");
        std::fs::remove_dir_all(&set).unwrap();
        assert!(needs_disc(&data, false), "no Sound: Original set (1.4's install)");
        stamp("1");
        assert!(needs_disc(&data, false), "records of another converter");
        let (line, words) = choose_words(true, None);
        assert_eq!(line, "Choose your Silent Hill game again");
        assert!(words.contains("to build it again") && words.contains("Your saves and settings stay as they are"), "{words}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Preparing that fails while no disc is needed (the records current: the light and shade's thread stopped) offers
    /// to play without the light and shade, as its own failure does, never starting again unseen; with a disc it is
    /// the disc's to choose again.
    #[test]
    fn a_failure_with_no_disc_needed_is_said() {
        let why = || "the preparing thread stopped".to_string();
        assert_eq!(settled(Ended::Failed(why()), false), Ended::Unbaked(why()));
        assert_eq!(settled(Ended::Failed(why()), true), Ended::Failed(why()));
        assert_eq!(settled(Ended::Ready, false), Ended::Ready);
        assert_eq!(settled(Ended::Unbaked(why()), true), Ended::Unbaked(why()));
    }

    /// A stop while the disc is read says that the reading starts over and the disc is asked for again; once the disc
    /// is read (or with no disc needed) it carries on next time.
    #[test]
    fn the_stopping_words_say_what_happens() {
        for now in [None, Some(Now::Checking), Some(Now::Reading(0, 20)), Some(Now::Reading(19, 20))] {
            let words = stopping_words(true, now);
            assert!(!words.contains("carries on") && words.contains("choose your game again"), "{now:?}: {words}");
        }
        for (needs_disc, now) in [(true, Some(Now::Reading(20, 20))), (true, Some(Now::Carried(3, 9))), (false, None), (false, Some(Now::Rooms(1, 9)))] {
            assert!(stopping_words(needs_disc, now).contains("carries on preparing"), "{now:?}");
        }
    }

    /// A write that found the disk full says so and the room the game takes; any other failure is said as before.
    #[test]
    fn a_full_disk_is_said() {
        let full = format!("/x/data.part-1/tables: {}", std::io::Error::from_raw_os_error(libc::ENOSPC));
        let (line, words) = failed_words(&full);
        assert_eq!(line, "Your Mac's disk is full");
        assert!(words.contains("about 2 GB") && words.ends_with(&full), "{words}");
        let (line, words) = failed_words("/x/data.part-1/tables: Input/output error (os error 5)");
        assert_eq!(line, "Preparing stopped");
        assert!(words.starts_with("Something went wrong while reading your game"), "{words}");
    }

    /// What opens cut hard left (the disc reader's folders beside the records, the grounding's being made in them, the
    /// saves gathered by an earlier version, the saves being brought in), of processes that run no longer, is removed at
    /// an open; a running one's, and everything else, stay.
    #[test]
    fn what_opens_cut_short_left_is_swept() {
        let dir = temp("swept");
        let data = dir.join("data");
        let made = ["data.part-17", "data.old-17", "data/grounding.making-17", "data/grounding-objects.making-17", "saves-chosen-17", "saves.bringing-17", "saves-chosen-4242", "saves.bringing-4242", "data/grounding.making-4242", "saves"];
        for f in made {
            std::fs::create_dir_all(dir.join(f)).unwrap();
            std::fs::write(dir.join(f).join("x"), "x").unwrap();
        }
        let said = crate::records::sweep(&dir, &data, &|pid| pid == 4242);
        assert_eq!(said.len(), 6, "{said:?}");
        for f in &made[..6] {
            assert!(!dir.join(f).exists(), "{f} removed");
        }
        for f in &made[6..] {
            assert!(dir.join(f).join("x").exists(), "{f} kept");
        }
        assert!(crate::records::running(std::process::id()), "this process runs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No saves folder yet, or an empty one: no saves, so the question comes.
    #[test]
    fn no_saves_yet() {
        let dir = temp("no-saves");
        assert!(!has_saves(&dir.join("saves")), "no folder");
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        assert!(!has_saves(&dir.join("saves")), "an empty folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The saves question is the player's to answer: a game prepared whose question was left unanswered (the window
    /// closed there) still gets the first open's window; once the Remaster has saves it does not.
    #[test]
    fn the_saves_question_left_unanswered_comes_again() {
        let dir = temp("unanswered");
        assert!(wanted(false, &dir), "not prepared");
        assert!(wanted(true, &dir), "prepared, the saves question never answered: asked at this open");
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        std::fs::write(dir.join("saves").join("notes.txt"), "not a save").unwrap();
        assert!(wanted(true, &dir), "no save there yet");
        std::fs::write(dir.join("saves").join("save-1.save"), [1]).unwrap();
        assert!(!wanted(true, &dir), "the Remaster has saves: straight to the game");
        let _ = std::fs::remove_dir_all(&dir);

        // Skip is the player's answer: kept, so a game prepared goes straight to the game from then on; a game not
        // prepared still gets the window, for the game alone.
        let dir = temp("skipped");
        let app = dir.join("not made yet");
        assert!(saves_wanted(&app));
        skip(&app);
        assert!(!saves_wanted(&app) && !wanted(true, &app), "skipped: not asked again");
        assert!(wanted(false, &app));
        assert_eq!(std::fs::read_dir(&app).unwrap().count(), 1, "the Skip alone kept");

        // Bring Saves… from the menu: the question comes again, after a Skip and also with saves there; answered
        // (brought in, or skipped), it is done.
        ask_for_saves(&app).unwrap();
        assert!(saves_wanted(&app) && wanted(true, &app), "asked for after a Skip");
        answered(&app, false);
        assert!(!saves_wanted(&app), "answered: the Skip from before still stands");
        std::fs::remove_file(app.join(SKIPPED)).unwrap();
        std::fs::create_dir_all(app.join("saves")).unwrap();
        std::fs::write(app.join("saves").join("save-3.save"), [3]).unwrap();
        assert!(!saves_wanted(&app));
        ask_for_saves(&app).unwrap();
        assert!(wanted(true, &app), "asked for with saves there");
        answered(&app, true);
        assert!(!wanted(true, &app) && app.join(SKIPPED).exists() && !app.join(ASKED).exists());
        answered(&app, false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After Bring Saves… (the Remaster has saves), a choice with no save in it never tells the player to start a new
    /// game: Skip goes on to the game with the saves there (F100); a player with no saves is still told Skip starts one.
    #[test]
    fn a_wrong_choice_after_bring_saves_keeps_the_saves_words() {
        let none = crate::saves_import::Report::default();
        let (line, words, any) = saves_words(&none, true);
        assert_eq!((line, any), ("No saves found", false));
        assert!(!words.contains("start a new game") && words.contains("go on to the game"), "{words}");
        assert!(saves_words(&none, false).1.contains("skip and start a new game"));
        assert!(!again_words(true).contains("new game") && again_words(false).contains("new game"));
    }

    /// What Bring Saves… says: at the first window the question comes before the game; in the game the player is told to
    /// save and quit, Cancel first (Return changes nothing); the question's words say that saves already here stay.
    #[test]
    fn bring_saves_words() {
        let (_, words, buttons) = menu_words(false);
        assert!(words.contains("before the game starts"), "{words}");
        assert_eq!(buttons, ["OK"]);
        let (line, words, buttons) = menu_words(true);
        assert_eq!(line, "Bring your saves?");
        assert!(words.contains("when it opens") && words.contains("save first"), "{words}");
        assert_eq!(buttons, ["Cancel", "Quit Now"]);
        assert_eq!(buttons[QUIT_NOW], "Quit Now");
        assert!(question_words(false).1.contains("start a new game"));
        assert!(question_words(true).1.contains("stay as they are"));
    }

    /// A file that is no disc image is refused whole, with nothing written; a stop from the window ends preparing at
    /// once.
    #[test]
    fn a_refusal_writes_nothing() {
        let dir = temp("refused");
        let not_a_disc = dir.join("notes.txt");
        std::fs::write(&not_a_disc, "not a disc").unwrap();
        let data = dir.join("data");
        let told = std::cell::RefCell::new(Vec::new());
        let ended = crate::records::prepare(Some(&not_a_disc), &data, &|now| {
            told.borrow_mut().push(now);
            Ok(())
        });
        assert!(matches!(ended, Ended::Refused(convert::Refusal::NotAnImage(_))), "{ended:?}");
        assert_eq!(*told.borrow(), [Now::Checking]);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["notes.txt"], "nothing written beside it");
        let ended = crate::records::prepare(Some(&not_a_disc), &data, &|_| Err(STOPPED.into()));
        assert_eq!(ended, Ended::Failed(STOPPED.into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stop while the disc is read (`SH_DISC`) keeps nothing of the reading: no records, no stamp, nothing beside
    /// them, so the next open asks for the disc again and reads it from the start, as the Stopping words say. Run on
    /// purpose (`--ignored`): it reads the disc.
    #[test]
    #[ignore]
    fn a_stop_while_the_disc_is_read_keeps_nothing() {
        let disc = PathBuf::from(std::env::var_os("SH_DISC").expect("SH_DISC names the disc"));
        let dir = temp("stopped");
        let data = dir.join("data");
        let ended = crate::records::prepare(Some(&disc), &data, &|now| if matches!(now, Now::Reading(1, _)) { Err(STOPPED.into()) } else { Ok(()) });
        assert_eq!(ended, Ended::Failed(STOPPED.into()));
        assert!(!convert::is_current(&data) && !crate::records::prepared(&data) && !data.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing beside the records");
        assert!(stopping_words(true, Some(Now::Reading(1, 20))).contains("choose your game again"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole first open's preparing from the player's disc (`SH_DISC`) into a folder of the caller's
    /// (`FIRST_OPEN_DATA`, made fresh): every part told in order, each share growing, ending prepared. Uses the
    /// graphics card and takes minutes: run on purpose (`--ignored`).
    #[test]
    #[ignore]
    fn the_whole_preparing() {
        let disc = PathBuf::from(std::env::var_os("SH_DISC").expect("SH_DISC names the disc"));
        let data = PathBuf::from(std::env::var_os("FIRST_OPEN_DATA").expect("FIRST_OPEN_DATA names the folder"));
        assert!(!crate::records::prepared(&data));
        let told = std::cell::RefCell::new(Vec::new());
        let ended = crate::records::prepare(Some(&disc), &data, &|now| {
            let mut t = told.borrow_mut();
            if t.last() != Some(&now) {
                t.push(now);
            }
            Ok(())
        });
        assert_eq!(ended, Ended::Ready);
        assert!(crate::records::prepared(&data));
        let told = told.into_inner();
        let rank = |n: &Now| match n {
            Now::Checking => (0, 0),
            Now::Reading(d, _) => (1, *d),
            Now::Carried(d, _) => (2, *d),
            Now::Rooms(d, _) => (3, *d),
            Now::Objects(d, _) => (4, *d),
        };
        assert!(told.windows(2).all(|w| rank(&w[0]) < rank(&w[1])), "in order, each growing");
        assert_eq!(told.first(), Some(&Now::Checking));
        assert!(told.contains(&Now::Reading(21, 21)), "the records' 20 steps, then Sound: Original's set");
        assert!(matches!(told.last(), Some(Now::Objects(d, of) | Now::Carried(d, of)) if d == of));
        eprintln!("told: {} changes, the last of each part: {:?}", told.len(), told.iter().filter(|n| matches!(n, Now::Reading(d, o) | Now::Carried(d, o) | Now::Rooms(d, o) | Now::Objects(d, o) if d == o)).collect::<Vec<_>>());
    }

    /// Uninstall answered yes while preparing writes its records into the app folder (O49, F81), either way: the
    /// removal waits for the step under way to end (preparing stopped), then nothing of the app folder is left but, with
    /// Keep Saves, the saves and settings.txt as they were; with nothing preparing it is at once. (On the code before the
    /// fix the folder was removed while preparing still wrote, and made again.)
    #[test]
    fn uninstall_while_preparing_leaves_nothing() {
        use crate::uninstall::Way;
        use std::sync::atomic::Ordering;
        for way in [Way::Everything, Way::KeepSaves] {
            let dir = temp(&format!("uninstall-preparing-{way:?}"));
            let app = dir.join("app");
            std::fs::create_dir_all(app.join("saves")).unwrap();
            std::fs::write(app.join("saves/save-1.save"), b"save").unwrap();
            std::fs::write(app.join("settings.txt"), b"extras").unwrap();
            let into = app.join("data.part-1");
            let (made, writes) = (into.clone(), std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));
            let counted = writes.clone();
            let work = Work::spawn(move |tell| {
                for i in 0.. {
                    if let Err(e) = tell(Now::Reading(i, usize::MAX)) {
                        // (A stopped conversion removes its own part folder: convert's build_in_place.)
                        let _ = std::fs::remove_dir_all(&made);
                        return Ended::Failed(e);
                    }
                    let folder = made.join(format!("step{}", i % 7));
                    if std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(folder.join(format!("r{i}")), [0u8; 512])).is_ok() {
                        counted.fetch_add(1, Ordering::Relaxed);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Ended::Ready
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while writes.load(Ordering::Relaxed) < 20 && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(uninstall_after_preparing(way), "preparing runs: the removal waits for it");
            assert_eq!(uninstall_way(), way, "the way kept for after");
            assert!(into.exists(), "nothing removed yet");
            let ended = work.stop_and_end(|_| std::thread::sleep(std::time::Duration::from_millis(10)));
            assert_eq!(ended, Ended::Failed(STOPPED.into()));
            UNINSTALL.store(false, Ordering::Relaxed);
            let not_removed = crate::uninstall::remove_all(&app, uninstall_way(), None, None, None);
            assert!(not_removed.is_empty(), "{not_removed:?}");
            std::thread::sleep(std::time::Duration::from_millis(200));
            let mut left: Vec<String> = std::fs::read_dir(&app).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
            left.sort();
            let saves = (std::fs::read(app.join("saves/save-1.save")).ok(), std::fs::read(app.join("settings.txt")).ok());
            assert!(!uninstall_after_preparing(way), "nothing prepares: removed at once");
            let _ = std::fs::remove_dir_all(&dir);
            match way {
                Way::Everything => assert!(left.is_empty() && saves == (None, None), "{way:?}: {left:?}"),
                Way::KeepSaves => {
                    assert_eq!(left, ["saves", "settings.txt"], "{way:?}: nothing made again");
                    assert_eq!(saves, (Some(b"save".to_vec()), Some(b"extras".to_vec())));
                }
            }
        }
    }
}
