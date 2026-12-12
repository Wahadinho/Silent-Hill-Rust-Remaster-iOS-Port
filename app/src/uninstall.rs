// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The app's Uninstall (the owner, Dec 2: "when I uninstall the game ... the file stays on the Mac. Why? It should just
//! remove them"; "make sure it acts like a normal Mac application when we uninstall it, install it"): an item in the app
//! menu, "Uninstall <APP_NAME>…", that asks once and then removes the app and what it left on this Mac, and quits.
//!
//! Two ways (the owner, Dec 12: "one option will delete the entirety of the game, but will keep the save files. Another
//! option will delete everything, including the save files"): the question offers Cancel (Return and Escape), Remove
//! Game, Keep Saves, and Remove Everything. Remove Everything asks a second time before anything goes (his word: "when
//! they press it, are you sure this will remove your saves and settings?"): it says the saves and the settings, with the
//! extras unlocked, are deleted for good; Cancel is again what Return and Escape choose, and only its yes removes.
//! Keeping the saves needs no second question. The first question says where the kept saves stay (`question`).
//!
//! What goes (`remove_all`, in that order): the app folder (`~/Library/Application Support/<APP_NAME>`, or the one given
//! with --app-dir: the prepared game in `data/`, the saves, `settings.txt`, the player's answers to the saves question,
//! Harry's designs' copies), whole, or with Keep Saves all in it but the saves folder and the settings.txt beside it
//! (`KEPT`: the extras unlocked live there, and a later install, or Bring Saves from a settings.txt beside a folder named
//! saves, saves_import.rs, finds both); the Mac's store of the app's compiled graphics programs (the user's cache folder
//! under the app's bundle id, `prepared.txt` with it); the other places the Mac keeps for an app by its id if they
//! exist (its Caches folder, its saved window state, its web storage, its preferences file); last the app itself (where
//! the player put it). Nothing else: the player's disc image and the saves they brought in from elsewhere were only
//! read, and stay. Records given with --records outside the app folder are not the app's and stay.
//!
//! Every place is this user's (another user of the Mac keeps theirs: they uninstall in their own account first, the
//! question says). The app quits straight after removing, so nothing of it writes its folder again (the game keeps its
//! options in settings.txt). What could not be removed (an app on a read-only disk image, say) is said with its place,
//! for the player to drag to the Trash. Anything of the app still writing its folder is stopped first: the first open's
//! preparing (first_open.rs), the bus's roof's step beside the game (grounding.rs `stop_beside`). Never a folder that holds the home folder (a --app-dir given wrongly; with Keep
//! Saves, nothing in it either), never a bundle that is not an app.

use std::path::{Path, PathBuf};

/// What the player chose to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The app and all it keeps on this Mac but the saves folder and the settings.txt beside it (`KEPT`).
    KeepSaves,
    /// Everything, the saves and settings.txt too.
    Everything,
}

/// What Keep Saves leaves in the app folder: the saves folder and the settings file beside it.
const KEPT: [&str; 2] = ["saves", "settings.txt"];

/// The question's buttons: Cancel on the right (Return and Escape), then the two ways, Remove Everything marked red.
const BUTTONS: [&str; 3] = ["Cancel", "Remove Game, Keep Saves", "Remove Everything"];
const KEEP_SAVES: usize = 1;
const EVERYTHING: usize = 2;
/// The second question's, asked of Remove Everything alone: Cancel on the right (Return and Escape), the yes marked red.
const SURE: [&str; 2] = ["Cancel", "Remove Everything"];
const YES: usize = 1;

/// The item in the app menu, for the app folder `app_dir`. Main thread, once the app has started.
#[cfg(target_os = "macos")]
pub fn add_to_menu(app_dir: PathBuf) {
    let title = format!("Uninstall {}…", crate::APP_NAME);
    if let Err(e) = platform::menu::add_app_item(&title, move || chosen(&app_dir)) {
        eprintln!("[uninstall] no Uninstall item in the app menu: {e}");
    }
}

/// The words of the question, for the app folder `app_dir` (where the kept saves stay, said from the home folder
/// `home` as `~`).
fn question(app_dir: &Path, home: Option<&Path>) -> (String, String) {
    (
        format!("Uninstall {}?", crate::APP_NAME),
        format!(
            "{keep} removes the app and the game it prepared from your disc, with everything else it keeps on this Mac. Your \
             saves and settings.txt, which holds the extras you unlocked, stay in this folder, where a new install finds \
             them:\n\n{folder}\n\n{all} deletes them too.\n\nYour disc image, and any saves you brought in from elsewhere, \
             are not touched. Another user of this Mac who played chooses Uninstall in their own account first.",
            keep = BUTTONS[KEEP_SAVES],
            all = BUTTONS[EVERYTHING],
            folder = shown(app_dir, home),
        ),
    )
}

/// The words of the second question, asked of Remove Everything alone.
fn sure() -> (String, String) {
    (
        "Remove your saves and settings too?".to_string(),
        format!(
            "Your saves and your settings, with the extras you unlocked, are deleted for good. Nothing can bring them \
             back.\n\nTo keep them, choose Cancel, then Uninstall again and {}.",
            BUTTONS[KEEP_SAVES]
        ),
    )
}

/// `path` as the player reads it: from the home folder `home` as `~`.
fn shown(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// The way chosen, from the first question's answer `first` and, for Remove Everything alone, the second's (`again`,
/// asked then): none for Cancel, Escape, a question not asked, or Cancel at the second question.
fn way_chosen(first: Result<usize, String>, again: impl FnOnce() -> Result<usize, String>) -> Option<Way> {
    match first {
        Ok(KEEP_SAVES) => Some(Way::KeepSaves),
        Ok(EVERYTHING) => {
            let answer = again();
            eprintln!("[uninstall] the second question answered: {answer:?}");
            match answer {
                Ok(YES) => Some(Way::Everything),
                Ok(_) => None,
                Err(e) => {
                    eprintln!("[uninstall] the second question could not be asked: {e}: nothing removed");
                    None
                }
            }
        }
        Ok(_) => None,
        Err(e) => {
            eprintln!("[uninstall] the question could not be asked: {e}: nothing removed");
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn chosen(app_dir: &Path) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (headline, words) = question(app_dir, home.as_deref());
    let answer = platform::menu::ask(&headline, &words, &BUTTONS, Some(EVERYTHING));
    eprintln!("[uninstall] the question answered: {answer:?}");
    let again = || {
        let (headline, words) = sure();
        platform::menu::ask(&headline, &words, &SURE, Some(YES))
    };
    let Some(way) = way_chosen(answer, again) else { return };
    if crate::first_open::uninstall_after_preparing(way) {
        eprintln!("[uninstall] the first open is preparing: removed once the step under way has ended ({way:?})");
        return;
    }
    remove_and_quit(app_dir, way)
}

/// What `way` removes, removed (`remove_all`), what could not be said, and the app quits. Main thread, nothing of the
/// app writing its folder any more (the first open's preparing stopped first: first_open.rs).
#[cfg(target_os = "macos")]
pub fn remove_and_quit(app_dir: &Path, way: Way) -> ! {
    // (The bus's roof's step beside the game writes the records: stopped and ended first, grounding.rs.)
    if !crate::grounding::stop_beside(std::time::Duration::from_secs(30)) {
        eprintln!("[uninstall] the grounding's step beside the game still runs after 30 s: removed anyway");
    }
    let bundle = platform::menu::bundle();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let cache = platform::menu::user_cache_folder();
    let left: Vec<String> = remove_all(app_dir, way, bundle.as_ref().map(|(p, id)| (p.as_path(), id.as_str())), cache.as_deref(), home.as_deref())
        .into_iter()
        .map(|(p, e)| format!("{}: {}", p.display(), plain(&e)))
        .collect();
    if !left.is_empty() {
        let words = format!("Everything else is removed. These could not be:\n\n{}", left.join("\n"));
        let _ = platform::menu::ask(&format!("{} is almost uninstalled", crate::APP_NAME), &words, &["Quit"], None);
    }
    eprintln!("[uninstall] done: the app quits");
    std::process::exit(0);
}

/// Why a place could not be removed, in the player's words: an app opened straight from the downloaded disk image sits
/// on that image, which nothing can change.
fn plain(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::ReadOnlyFilesystem => "it is on a disk image or a disk that cannot be changed (eject the disk image, then move its downloaded file to the Trash)".into(),
        std::io::ErrorKind::PermissionDenied => "this Mac's user may not remove it (drag it to the Trash and give your password)".into(),
        _ => e.to_string(),
    }
}

/// What `way` removes, each removed (`remove`), in order: the app folder `app_dir` (whole; with Keep Saves all in it but
/// `KEPT`, nothing of it when the folder itself would be refused), then the places by the bundle's id and the bundle
/// last (`leftovers`). What could not be removed, with why.
pub(crate) fn remove_all(
    app_dir: &Path,
    way: Way,
    bundle: Option<(&Path, &str)>,
    cache: Option<&Path>,
    home: Option<&Path>,
) -> Vec<(PathBuf, std::io::Error)> {
    let mut left = Vec::new();
    let in_app_folder = match way {
        Way::Everything => vec![app_dir.to_path_buf()],
        Way::KeepSaves => match refused(app_dir, home).map_or_else(|| all_but_kept(app_dir), Err) {
            Ok(list) => list,
            Err(e) => {
                left.push((app_dir.to_path_buf(), e));
                Vec::new()
            }
        },
    };
    for p in in_app_folder.into_iter().chain(leftovers(bundle, cache, home)) {
        match remove(&p, home) {
            Ok(true) => eprintln!("[uninstall] removed {}", p.display()),
            Ok(false) => {}
            Err(e) => {
                eprintln!("[uninstall] not removed {}: {e}", p.display());
                left.push((p, e));
            }
        }
    }
    if way == Way::KeepSaves {
        eprintln!("[uninstall] kept: {} and {} in {}", KEPT[0], KEPT[1], app_dir.display());
    }
    left
}

/// All in the app folder `app_dir` but `KEPT`, by name (none: no folder there).
fn all_but_kept(app_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(app_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut list = Vec::new();
    for e in entries {
        let e = e?;
        if !KEPT.iter().any(|k| e.file_name() == *k) {
            list.push(e.path());
        }
    }
    list.sort();
    Ok(list)
}

/// What the app leaves on the Mac beside its folder, in the order removed (each only where it exists): for the bundle
/// id, the Mac's store of compiled programs in the user's cache folder `cache`, then in the home folder the app's Caches
/// folder, its saved window state, its web storage and its preferences file (only the file: the system's store of
/// preferences sees it go and forgets the app; asked through the system instead, it writes an empty file back after the
/// app has quit); last the bundle itself.
pub fn leftovers(bundle: Option<(&Path, &str)>, cache: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Some((_, id)) = bundle
        && !id.is_empty()
        && !id.contains('/')
    {
        if let Some(cache) = cache {
            list.push(cache.join(id));
        }
        if let Some(home) = home {
            let library = home.join("Library");
            list.push(library.join("Caches").join(id));
            list.push(library.join("Saved Application State").join(format!("{id}.savedState")));
            list.push(library.join("HTTPStorages").join(id));
            list.push(library.join("Preferences").join(format!("{id}.plist")));
        }
    }
    if let Some((path, _)) = bundle {
        list.push(path.to_path_buf());
    }
    list
}

/// Why `p` is never removed: the root, a folder holding the home folder `home`, a top folder. None: it may be.
fn refused(p: &Path, home: Option<&Path>) -> Option<std::io::Error> {
    (p.components().count() < 3 || home.is_some_and(|h| h.starts_with(p)))
        .then(|| std::io::Error::other("not removed: it holds the home folder or is a top folder"))
}

/// `p` gone, a folder with all inside it (done again a few times while something still writes in it: the first open's
/// preparing, say). Whether it was there. Refused: the root, a folder holding the home folder, a top folder.
pub(crate) fn remove(p: &Path, home: Option<&Path>) -> std::io::Result<bool> {
    if let Some(e) = refused(p, home) {
        return Err(e);
    }
    let meta = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !meta.is_dir() {
        return std::fs::remove_file(p).map(|()| true);
    }
    // A folder this user may not take out of its parent (an app copied into /Applications with an administrator's
    // password, say, or on a disk image) is left whole: emptied, it would stay behind as an app that does not open (S77).
    if let Some(parent) = p.parent() {
        writable(parent)?;
    }
    let mut tries = 0;
    loop {
        match std::fs::remove_dir_all(p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(_) if tries < 3 => tries += 1,
            done => return done.map(|()| true),
        }
    }
}

/// Whether this user may change the folder `folder` (add to it, take out of it); the system's reason when not.
fn writable(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: access reads the NUL-ended path given and nothing else.
    if unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sh-uninstall-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every place the Mac keeps for the app beside its folder, by its id, the bundle last; with no bundle, none.
    #[test]
    fn the_leftovers() {
        let list = leftovers(Some((Path::new("/Applications/Game.app"), "local.game")), Some(Path::new("/var/f/C")), Some(Path::new("/Users/p")));
        let want: Vec<PathBuf> = [
            "/var/f/C/local.game",
            "/Users/p/Library/Caches/local.game",
            "/Users/p/Library/Saved Application State/local.game.savedState",
            "/Users/p/Library/HTTPStorages/local.game",
            "/Users/p/Library/Preferences/local.game.plist",
            "/Applications/Game.app",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(list, want);
        assert!(leftovers(None, Some(Path::new("/var/f/C")), Some(Path::new("/Users/p"))).is_empty());
        assert_eq!(leftovers(Some((Path::new("/A/G.app"), "")), Some(Path::new("/var/f/C")), None), vec![PathBuf::from("/A/G.app")], "no id: no place by id");
    }

    /// A folder with everything in it goes, a file goes, what is not there is done; nothing beside them is touched.
    #[test]
    fn removes_only_what_is_named() {
        let dir = temp("remove");
        let folder = dir.join("app folder");
        std::fs::create_dir_all(folder.join("saves")).unwrap();
        std::fs::write(folder.join("saves/save-1.save"), b"x").unwrap();
        std::fs::write(folder.join("settings.txt"), b"y").unwrap();
        // (The saves question's answer and the menu's Bring Saves…, first_open.rs: in the app folder, gone with it.)
        std::fs::write(folder.join("saves-skipped.txt"), b"s").unwrap();
        std::fs::write(folder.join("saves-asked.txt"), b"a").unwrap();
        let file = dir.join("prefs.plist");
        std::fs::write(&file, b"z").unwrap();
        let beside = dir.join("beside.txt");
        std::fs::write(&beside, b"kept").unwrap();
        assert!(remove(&folder, None).unwrap());
        assert!(remove(&file, None).unwrap());
        assert!(!remove(&dir.join("never there"), None).unwrap());
        assert!(!folder.exists() && !file.exists());
        assert_eq!(std::fs::read(&beside).unwrap(), b"kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Never the home folder, a folder above it, or a top folder; with Keep Saves, nothing inside such a folder either.
    #[test]
    fn never_the_home_folder() {
        let dir = temp("home");
        let home = dir.join("home");
        std::fs::create_dir_all(home.join("Library")).unwrap();
        std::fs::write(home.join("notes.txt"), b"mine").unwrap();
        assert!(remove(&home, Some(&home)).is_err());
        assert!(remove(&dir, Some(&home)).is_err());
        assert!(remove(Path::new("/Users"), None).is_err());
        for way in [Way::KeepSaves, Way::Everything] {
            let left = remove_all(&home, way, None, None, Some(&home));
            assert_eq!(left.len(), 1, "{way:?}: {left:?}");
            assert_eq!(left[0].0, home);
        }
        assert!(home.join("Library").exists() && home.join("notes.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One player's Mac, planted in a folder of the test's own: the app folder (the prepared game, the saves, the
    /// settings with the extras, the player's answers, the lock, Harry's designs' copies), the Mac's places by the
    /// app's id, the app; and what is not the app's (the disc image, saves kept elsewhere, another app's cache).
    struct Mac {
        dir: PathBuf,
        home: PathBuf,
        app_dir: PathBuf,
        cache: PathBuf,
        bundle: PathBuf,
    }

    const ID: &str = "local.test.game";
    const SAVES: [(&str, &[u8]); 3] = [("saves/save-1.save", b"first save"), ("saves/save-12.save", b"twelfth save"), ("settings.txt", b"game.extras=7\nhdr=on\n")];

    impl Mac {
        fn planted(name: &str) -> Mac {
            let dir = temp(name);
            let home = dir.join("home");
            let app_dir = home.join("Library/Application Support/Game");
            let cache = dir.join("var/C");
            let bundle = dir.join("Applications/Game.app");
            let mac = Mac { dir, home, app_dir, cache, bundle };
            let files: Vec<(PathBuf, &[u8])> = vec![
                (mac.app_dir.join("data/converted.txt"), b"converter=81"),
                (mac.app_dir.join("data/grounding/baked"), b"g"),
                (mac.app_dir.join("data/original-sound/version.txt"), b"s"),
                (mac.app_dir.join("data.part-17/x"), b"p"),
                (mac.app_dir.join("saves-skipped.txt"), b"skip"),
                (mac.app_dir.join("running.lock"), b"123"),
                (mac.app_dir.join("on-harry/lamp/item.txt"), b"h"),
                (mac.cache.join(ID).join("com.apple.metal/functions.data"), b"m"),
                (mac.cache.join(ID).join("prepared.txt"), b"p"),
                (mac.home.join("Library/Caches").join(ID).join("c"), b"c"),
                (mac.home.join("Library/Saved Application State").join(format!("{ID}.savedState")).join("w"), b"w"),
                (mac.home.join("Library/HTTPStorages").join(ID).join("h"), b"h"),
                (mac.home.join("Library/Preferences").join(format!("{ID}.plist")), b"p"),
                (mac.bundle.join("Contents/MacOS/game"), b"program"),
            ];
            for (path, bytes) in files.into_iter().chain(SAVES.iter().map(|(p, b)| (mac.app_dir.join(p), *b))).chain(mac.not_the_apps()) {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, bytes).unwrap();
            }
            mac
        }

        /// What is not the app's, with its bytes.
        fn not_the_apps(&self) -> Vec<(PathBuf, &'static [u8])> {
            vec![
                (self.home.join("Documents/Silent Hill (USA).cue"), b"disc"),
                (self.home.join("Desktop/my saves/save-1.save"), b"brought in from here"),
                (self.home.join("Library/Caches/other.app/c"), b"other"),
                (self.cache.join("other.app/prepared.txt"), b"other"),
            ]
        }

        fn remove(&self, way: Way) -> Vec<(PathBuf, std::io::Error)> {
            remove_all(&self.app_dir, way, Some((&self.bundle, ID)), Some(&self.cache), Some(&self.home))
        }

        /// The app's places beside its folder, none left.
        fn places_gone(&self) -> bool {
            leftovers(Some((&self.bundle, ID)), Some(&self.cache), Some(&self.home)).iter().all(|p| std::fs::symlink_metadata(p).is_err())
        }

        fn others_kept(&self) -> bool {
            self.not_the_apps().iter().all(|(p, b)| std::fs::read(p).is_ok_and(|r| r == *b))
        }

        fn saves_kept(&self) -> bool {
            SAVES.iter().all(|(p, b)| std::fs::read(self.app_dir.join(p)).is_ok_and(|r| r == *b))
        }
    }

    impl Drop for Mac {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Keep Saves: the saves folder and settings.txt stay byte for byte, the only things left in the app folder; the
    /// prepared game, the player's answers, the lock, the Mac's places for the app and the app itself go; nothing that is
    /// not the app's is touched.
    #[test]
    fn keep_saves_keeps_the_saves_and_settings_alone() {
        let mac = Mac::planted("keep");
        let left = mac.remove(Way::KeepSaves);
        assert!(left.is_empty(), "{left:?}");
        assert!(mac.saves_kept(), "the saves and settings.txt as they were");
        let mut in_folder: Vec<String> = std::fs::read_dir(&mac.app_dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        in_folder.sort();
        assert_eq!(in_folder, ["saves", "settings.txt"]);
        assert!(mac.places_gone() && !mac.bundle.exists(), "the rest of the app gone");
        assert!(mac.others_kept());
        // (Done again, as a later Uninstall of a new install: the saves still stay.)
        assert!(mac.remove(Way::KeepSaves).is_empty());
        assert!(mac.saves_kept());
    }

    /// Remove Everything: the app folder goes whole, the saves and settings.txt with it, and every place of the app's;
    /// nothing that is not the app's is touched.
    #[test]
    fn remove_everything_removes_the_saves_too() {
        let mac = Mac::planted("everything");
        let left = mac.remove(Way::Everything);
        assert!(left.is_empty(), "{left:?}");
        assert!(!mac.app_dir.exists(), "the app folder, saves and settings.txt with it");
        assert!(mac.places_gone() && !mac.bundle.exists());
        assert!(mac.others_kept());
    }

    /// The questions' answers, as `chosen` takes them, each on a planted Mac: Cancel (Return, Escape) removes nothing
    /// and asks nothing more; Keep Saves removes with no second question; Remove Everything asks the second, whose
    /// Cancel (Return, Escape), or a question not asked, removes nothing; only its yes removes everything.
    #[test]
    fn only_the_answers_remove() {
        let cancel = BUTTONS.iter().position(|b| *b == "Cancel");
        assert_eq!(cancel, Some(0), "Cancel first: on the right, Return's, and Escape's by its title (platform::menu::ask)");
        assert_eq!(SURE.iter().position(|b| *b == "Cancel"), Some(0), "the second question's Cancel the same");
        let not_asked = || -> Result<usize, String> { panic!("the second question asked") };
        let run = |name: &str, first: Result<usize, String>, again: &dyn Fn() -> Result<usize, String>| {
            let mac = Mac::planted(name);
            if let Some(way) = way_chosen(first, again) {
                assert!(mac.remove(way).is_empty());
            }
            (mac.app_dir.exists(), mac.saves_kept(), mac.bundle.exists(), mac.others_kept())
        };
        assert_eq!(run("a-cancel", Ok(0), &not_asked), (true, true, true, true), "Cancel");
        assert_eq!(run("a-failed", Err("no alert".into()), &not_asked), (true, true, true, true), "a question not asked");
        assert_eq!(run("a-keep", Ok(KEEP_SAVES), &not_asked), (true, true, false, true), "Keep Saves: no second question");
        assert_eq!(run("a-sure-cancel", Ok(EVERYTHING), &|| Ok(0)), (true, true, true, true), "Cancel at the second question");
        assert_eq!(run("a-sure-failed", Ok(EVERYTHING), &|| Err("no alert".into())), (true, true, true, true), "the second not asked");
        assert_eq!(run("a-sure-yes", Ok(EVERYTHING), &|| Ok(YES)), (false, false, false, true), "its yes alone removes the saves");
        assert_eq!(way_chosen(Ok(7), not_asked), None, "no such button");
    }

    /// Keep Saves with nothing to keep (no saves yet, no settings) or no app folder at all: the rest goes, said as done.
    #[test]
    fn keep_saves_with_nothing_to_keep() {
        let dir = temp("nothing");
        let app_dir = dir.join("Game");
        assert!(remove_all(&app_dir, Way::KeepSaves, None, None, None).is_empty(), "no app folder");
        std::fs::create_dir_all(app_dir.join("data")).unwrap();
        std::fs::write(app_dir.join("saves-skipped.txt"), b"skip").unwrap();
        assert!(remove_all(&app_dir, Way::KeepSaves, None, None, None).is_empty());
        assert_eq!(std::fs::read_dir(&app_dir).unwrap().count(), 0, "the folder left empty");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The question names both ways by their buttons, says where the kept saves stay (from the home folder as ~), that
    /// settings.txt with the extras stays with them, and what another user of the Mac does (O78).
    #[test]
    fn the_question_says_where_the_saves_stay() {
        let home = Path::new("/Users/p");
        let app_dir = home.join("Library/Application Support").join(crate::APP_NAME);
        let (headline, words) = question(&app_dir, Some(home));
        assert!(headline.starts_with("Uninstall "));
        assert!(words.contains(BUTTONS[KEEP_SAVES]) && words.contains(BUTTONS[EVERYTHING]), "{words}");
        assert!(words.contains(&format!("~/Library/Application Support/{}", crate::APP_NAME)), "{words}");
        assert!(words.contains("settings.txt") && words.contains("extras"), "{words}");
        assert!(words.contains("Another user"), "{words}");
        let (_, words) = question(Path::new("/Volumes/x/Game"), Some(home));
        assert!(words.contains("/Volumes/x/Game"), "a folder given elsewhere, said whole: {words}");
    }

    /// The second question says plainly that the saves and the settings, with the extras, are deleted for good.
    #[test]
    fn the_second_question_says_the_saves_go() {
        let (headline, words) = sure();
        assert!(headline.contains("saves") && headline.contains("settings"), "{headline}");
        assert!(words.contains("saves") && words.contains("settings") && words.contains("extras") && words.contains("for good"), "{words}");
    }

    /// An app whose folder this user may not remove (its parent not writable for them) is left whole, never emptied
    /// into a shell that does not open (S77).
    #[test]
    fn an_app_that_cannot_go_is_left_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("shell");
        let parent = dir.join("Applications");
        let app = parent.join("Game.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/game"), b"x").unwrap();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555)).unwrap();
        let removed = remove(&app, None);
        let whole = app.join("Contents/MacOS/game").exists();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(removed.is_err(), "{removed:?}");
        assert!(whole, "the app left whole");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
