// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The player's disc into our own records, once, off the game's thread (design section 3): the disc identified in
//! layers (`Disc::identify`), the program files checked by size and hash before any table is read from them by its
//! byte offset in that file (a fact of the file's layout, named per table), and our records built into a folder beside
//! `data/`, stamped with the disc and the converter's version (`data/converted.txt`), then moved into place whole
//! (`convert`). The app's start reads the stamp alone (`is_current`): the disc is needed only to convert. No load
//! address exists anywhere. It reads nothing but the disc.

mod anims;
mod banks;
pub mod card_saves;
mod chunks;
mod demos;
mod disc;
mod envelopes;
mod extract;
mod files;
mod font;
mod index;
mod items;
mod maps;
mod meshes;
mod models;
mod movie_pictures;
mod movies;
mod original_set;
mod credits;
mod items_text;
mod paper_maps;
mod pictures;
mod pictures3d;
mod songs;
mod sound_settings;
mod tables;
mod tables3d;
pub mod v1_saves;
mod xa;

use std::path::{Path, PathBuf};

pub use disc::Refusal;

/// The player's disc image, opened and identified; while converting, the file each record the game reads through
/// its file queue was made from (`source`).
pub struct Disc {
    state: disc::State,
    sources: std::sync::Mutex<Vec<files::Source>>,
}

impl Disc {
    /// Opens the .cue/.bin at `path` and identifies it in layers (image, size, fingerprint, every file's hash); a
    /// refusal names the layer that refused it.
    pub fn identify(path: &Path) -> Result<Disc, Refusal> {
        Ok(Disc { state: disc::open(path)?, sources: Default::default() })
    }

    /// Opens and identifies the disc at `path`, a refusal as its text.
    pub fn open(path: &Path) -> Result<Disc, String> {
        Disc::identify(path).map_err(|r| r.to_string())
    }

    /// A file's bytes by its path on the disc (BODYPROG decrypted).
    pub fn file(&self, path: &str) -> Result<Vec<u8>, String> {
        extract::file(&self.state, path)
    }

    /// The disc's files, as its index lists them.
    pub fn files(&self) -> Vec<String> {
        index::files(&self.state)
    }

    /// The record `record` (`<kind>/<name>`) was made from the file at `path`: listed in the file table's sources.
    pub(crate) fn source(&self, record: String, path: &str) {
        if let Some(file) = self.state.table.iter().position(|e| e.path() == path) {
            self.sources.lock().unwrap_or_else(|e| e.into_inner()).push(files::Source { record, file: file as u32 });
        }
    }
}

/// Whether `data` holds a whole conversion by this converter: its stamp alone, so the app starts without the disc.
pub fn is_current(data: &Path) -> bool {
    disc::is_current(data)
}

/// Whether the records under `a` and under `b` are the same records: both stamped whole, made from the same disc (its
/// fingerprint) by the same converter. The disc image's length does not count: a dump with other sectors after its
/// last file is the same disc, every file of it checked, and gives the same records.
pub fn same_records(a: &Path, b: &Path) -> bool {
    disc::records_of(a).is_some_and(|records| Some(records) == disc::records_of(b))
}

/// Converts the disc at `disc` into the records under `data`, once: identified first, built into a folder beside
/// `data` and moved into place only when every record is written and stamped. A failed or cut conversion leaves
/// `data` as it was (none, or the earlier conversion whole).
pub fn convert(disc: &Path, data: &Path) -> Result<(), String> {
    let d = Disc::identify(disc).map_err(|r| r.to_string())?;
    convert_told(&d, data, &|_, _| Ok(()))
}

/// As `convert`, for the disc `d` already identified, telling `tell` each step done and the steps in all after each
/// one (the first open's window shows how far along it is). An error from `tell` stops the conversion there, as a
/// failed one: `data` is left as it was.
pub fn convert_told(d: &Disc, data: &Path, tell: &dyn Fn(usize, usize) -> Result<(), String>) -> Result<(), String> {
    build_in_place(data, |into| {
        convert_into(d, into, tell)?;
        disc::mark_converted(&d.state, into)
    })
}

/// Converts the disc at `disc` into the data set for "Sound: Original" under `out` (`original_set`), a step of its own
/// beside the records, which it leaves as they are: identified first, built beside `out` and moved into place whole.
pub fn convert_original(disc: &Path, out: &Path) -> Result<(), String> {
    let d = Disc::identify(disc).map_err(|r| r.to_string())?;
    convert_set(&d, out)
}

/// As `convert_original`, for the disc `d` already identified: the set built beside `out` and moved into place whole
/// (a failed or cut build leaves `out` as it was).
pub fn convert_set(d: &Disc, out: &Path) -> Result<(), String> {
    build_in_place(out, |into| original_set::convert(d, into))
}

/// A step of the conversion: some records of the disc under the folder.
type Step = fn(&Disc, &Path) -> Result<(), String>;

/// The conversion's steps, in order.
const STEPS: [Step; 20] = [
    pictures::convert,
    font::convert,
    files::convert,
    demos::convert,
    tables::convert,
    songs::convert,
    banks::convert,
    models::convert,
    chunks::convert,
    anims::convert,
    xa::convert,
    movies::convert,
    maps::convert,
    tables3d::convert,
    |d, data| {
        eprintln!("[convert] 15a: pictures3d...");
        let index = pictures3d::convert(d, data)?;
        eprintln!("[convert] 15b: meshes...");
        let meshes = meshes::convert(d, data, &index)?;
        eprintln!("[convert] 15c: items::pictures_listed...");
        if !meshes.left_out.is_empty() {
            eprintln!(
                "[convert] {} room instances left out, their model in no library the game looks in (it draws nothing there): {}",
                meshes.left_out.len(),
                meshes.left_out.join(", ")
            );
        }
        items::pictures_listed(&index)
    },
    |d, data| items::convert(d, data).map(|_| ()),
    items_text::convert,
    paper_maps::convert,
    credits::convert,
    |d, data| {
        let sources = std::mem::take(&mut *d.sources.lock().unwrap_or_else(|e| e.into_inner()));
        files::convert_sources(data, sources)
    },
];

/// Every record of the disc `d` under `data`, step by step, each told to `tell`.
fn convert_into(d: &Disc, data: &Path, tell: &dyn Fn(usize, usize) -> Result<(), String>) -> Result<(), String> {
    tell(0, STEPS.len())?;
    for (done, step) in STEPS.iter().enumerate() {
        step(d, data)?;
        tell(done + 1, STEPS.len())?;
    }
    Ok(())
}

/// A folder beside `data`: its name and `.<what>-<this process>`.
fn beside(data: &Path, what: &str) -> PathBuf {
    data.with_file_name(format!("{}{}", beside_name(data, what), std::process::id()))
}

/// The name of a folder beside `data` before its process's number: `data`'s name and `.<what>-`.
fn beside_name(data: &Path, what: &str) -> String {
    let name = data.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "data".into());
    format!("{name}.{what}-")
}

/// The folders in `dir` named `<prefix><a process's number>` (the app's names for a folder of one run's own) whose
/// process is not this one and runs no longer (`running`): what runs cut hard (force quit, crash, power cut) left.
/// Folders only, never a link; no other name is looked at.
pub fn left_by_ended_runs(dir: &Path, prefix: &str, running: &dyn Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut left: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let pid = name.to_str().and_then(|n| n.strip_prefix(prefix)).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            pid.and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|pid| pid != std::process::id() && !running(pid) && e.file_type().is_ok_and(|t| t.is_dir()))
        })
        .map(|e| e.path())
        .collect();
    left.sort();
    left
}

/// What reads cut hard (force quit, crash, power cut) left beside `data`: `build_in_place`'s folders of a process that
/// runs no longer (`running`; a running one's, another copy's or a command line's read, are left to it). A part folder
/// (a read not finished) is removed; an old folder (the earlier records, a read cut between its two moves) is removed
/// while `data` is there, else kept (then it may be the only whole copy). The same inside `data` for Sound: Original's
/// set (`game::sound::original_set::FOLDER`, built the same way). What was found, said.
pub fn sweep(data: &Path, running: &dyn Fn(u32) -> bool) -> Vec<String> {
    let mut said = sweep_beside(data, running);
    if data.is_dir() {
        said.extend(sweep_beside(&data.join(game::sound::original_set::FOLDER), running));
    }
    said
}

/// `sweep` for the folders beside one folder built whole (`data`).
fn sweep_beside(data: &Path, running: &dyn Fn(u32) -> bool) -> Vec<String> {
    let dir = data.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut said = Vec::new();
    for what in ["part", "old"] {
        for folder in left_by_ended_runs(dir, &beside_name(data, what), running) {
            if what == "old" && !data.exists() {
                said.push(format!("{} kept, left by a read cut short: no {} beside it", folder.display(), data.display()));
                continue;
            }
            said.push(match std::fs::remove_dir_all(&folder) {
                Ok(()) => format!("removed {}, left by a read cut short", folder.display()),
                Err(e) => format!("{}, left by a read cut short, not removed: {e}", folder.display()),
            });
        }
    }
    said
}

/// Builds `data` whole: `build` writes into a new folder beside it, which then takes `data`'s place (the earlier
/// `data` removed after). On a failed build the new folder is removed and `data` is left as it was.
fn build_in_place(data: &Path, build: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let shown = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let part = beside(data, "part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| shown(&part, e))?;
    if let Err(e) = build(&part) {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    let old = beside(data, "old");
    let _ = std::fs::remove_dir_all(&old);
    let had = data.exists();
    if had {
        std::fs::rename(data, &old).map_err(|e| shown(data, e))?;
    }
    if let Err(e) = std::fs::rename(&part, data) {
        if had {
            let _ = std::fs::rename(&old, data);
        }
        return Err(shown(data, e));
    }
    if had {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build lands whole in place of the earlier data (its files gone); a failed build leaves the earlier data
    /// whole and nothing beside it.
    #[test]
    fn built_whole_or_not_at_all() {
        let root = std::env::temp_dir().join(format!("sh-convert-in-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        build_in_place(&data, |into| std::fs::write(into.join("a"), "first").map_err(|e| e.to_string())).unwrap();
        assert_eq!(std::fs::read_to_string(data.join("a")).unwrap(), "first");
        build_in_place(&data, |into| std::fs::write(into.join("b"), "second").map_err(|e| e.to_string())).unwrap();
        assert!(!data.join("a").exists(), "the earlier data's files are gone");
        assert_eq!(std::fs::read_to_string(data.join("b")).unwrap(), "second");
        let failed = build_in_place(&data, |into| {
            std::fs::write(into.join("c"), "half").unwrap();
            Err("cut".into())
        });
        assert_eq!(failed, Err("cut".to_string()));
        assert_eq!(std::fs::read_to_string(data.join("b")).unwrap(), "second");
        assert!(!data.join("c").exists());
        let left: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["data"], "nothing beside the data");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What reads cut hard left beside the data (a folder of a process that runs no longer) is removed; a running
    /// process's (another copy's), this process's, any other name, a file or a link, and the data itself are left; an
    /// earlier copy of the records is kept while no data stands beside it.
    #[test]
    fn what_cut_reads_left_is_swept() {
        let root = std::env::temp_dir().join(format!("sh-convert-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        let make = |name: &str| {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("a"), "x").unwrap();
        };
        let own = std::process::id();
        let running = |pid: u32| pid == 4242;
        for name in ["data.part-17", "data.old-17", "data.part-4242", &format!("data.part-{own}"), "data.part-", "data.part-x1", "data.making-17", "other.part-17"] {
            make(name);
        }
        // With no data beside it, the earlier copy stays.
        assert_eq!(sweep(&data, &running).len(), 2);
        let mut left: Vec<String> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let mut kept = vec!["data.making-17", "data.old-17", "data.part-", "data.part-4242", "data.part-x1", "other.part-17"];
        let own_part = format!("data.part-{own}");
        kept.push(&own_part);
        kept.sort();
        assert_eq!(left, kept);
        make("data");
        std::fs::write(root.join("data.part-18"), "a file").unwrap();
        std::os::unix::fs::symlink(root.join("data"), root.join("data.part-19")).unwrap();
        sweep(&data, &running);
        assert!(!root.join("data.old-17").exists(), "the earlier copy goes once data is there");
        assert!(root.join("data").join("a").exists() && root.join("data.part-18").exists() && root.join("data.part-19").exists());
        assert!(root.join("data.part-4242").exists() && root.join(&own_part).exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
