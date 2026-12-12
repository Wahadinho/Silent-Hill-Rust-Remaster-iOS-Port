// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The rooms' grounding (engine::looks), traced once at the disc's conversion and kept with the records: the owner's
//! rule (Nov 16), "use that ray tracing to help us figure out the look, but then we'll bake it inside the environment so
//! it becomes cheap". Every map chunk (a room) is traced on the card against itself and the chunks round it on its
//! map's grid (the same tag, the eight places round it), into `grounding/<chunk>.bin` under the records (gpu::ground
//! `Baker`, `write_room`). While playing nothing is traced: the renderer reads each room's file off its thread when
//! the room first shows (gpu::ground `Ground::load`); only what moves (characters, models) grounds live.
//!
//! The bake is made beside the records and moved into place whole with its stamp, so a run cut short leaves nothing
//! half made and two runs never write over each other.
//!
//! **The still objects** (the owner, Nov 22: "the reason that we have ray tracing is that it will help us to bake
//! things into elements in the game"): every object the places' own code fixes at a spot (game::map::placements,
//! listed by rule from that code) is traced the same way with the object standing there, among its chunk and the
//! chunks round it, into a file of its own under `grounding-objects/` (gpu::ground `bake_placement`), stamped apart
//! from the rooms, so a folder whose rooms are baked gets only this part and the rooms' files stay as they are.
//!
//! **The bus's roof** (the owner, Nov 28, of the school bus's roof under the grounding: "give me only the roof in that
//! scene... I'm assuming that there is other places with roofs, but I'm not going to adjust them until I see that
//! there is a difference... So please, only this. Keep in mind, the grounding effects will be as is today"): in the
//! bus, the faces of its roof (those of its walls-and-roof pieces, in the roof's picture, that look down: the room's
//! middle of the bus, and the bus's front and back, still objects of that room) have the roof over them fade as they
//! look down (gpu::ground `Ground::mark_fading`, `SKY_FADES`), in their own bake and in what the still objects take of
//! them. The roof's slanted panels faced down, so the few rays that rose from them skimmed along the roof and counted it
//! as cover over them. Every other face of the bus, of every room and of every still object is baked as before.
//!
//! It came as a step of its own (the owner: "It was a surgical fix"): the bake's two versions are as they were, and
//! records baked before it get only what `SKY_FADES` touches baked again, with its own stamp (`FADES`): the bus's room,
//! and the still objects whose bake has a face of it fade (its own pieces, and those that darken the room's roof),
//! each file made beside the records and moved in whole; every other file stays as it is. A whole bake of the rooms
//! makes them as the bake's version does, then the step (`rooms`), so a new player's files are those of records
//! baked before it and given the step.
//!
//! **The bake the app carries** (the owner, Dec 1: "already have this information. Just take it... and then combine it
//! with the game. Why are you recomputing this... It's a plug-and-play application"): a bundle built with a prepared
//! records folder (tools/pack-app.sh) carries its two folders, stamps included, with the stamp of the records they were
//! traced from (`converted.txt`), as `records/` among the things it carries (inside.rs). A part not baked under the
//! records is put in from there instead of traced when it is exactly what this build would trace for them: the carried
//! part baked by this build's version with the bus's roof's step, from the same records as these (the disc's
//! fingerprint and the converter's version; the length of the disc's image does not count, a dump of another length
//! being the same disc and giving the same records). It is copied beside the records file by file and moved into
//! place whole with its stamps, as a trace's is; anything else (another disc, converter or version, or nothing carried:
//! the tree's target/release, the check tools) is traced as before.
//!
//! Fixed numbers, ours: the reach the rooms are traced to (1.5 m: the owner's accepted Recommended, Nov 16; the
//! Studio's Reach still sets how far characters and models ground live), and how long a room's records may take to
//! come in (60 s).

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use game::records::chunks::{Chunks, LIST, grid_place};
use gpu::ground::{Baker, SkyFades, placement_file, room_file, write_placement, write_room};

/// The reach the rooms are traced to (metres).
const REACH: f32 = 1.5;
/// The stamp of a whole bake, and its version: the bake's numbers (gpu::ground's texel, rays and file) and `REACH`.
const STAMP: &str = "baked";
pub(crate) const VERSION: &str = "grounding 5: texel 6 cm, a small thing's side / 24 down to 5 mm, a face at the gap to a thing rising in front of it down to its texel, by the corners' facing, 256 rays from 16 starts, reach 1.5 m, within when closed in left out";
/// The meshes (rooms and still objects, by name) whose faces of some parts (each a group and its picture's name) have
/// the roof over them fade as they look down: the bus's roof alone, the owner's word (Nov 28). The bus's room holds its
/// middle (the walls and roof its group 12); its back and front are objects of that room, two of each (the two ways the
/// game shows the bus), their walls and roof in the roof's picture. The window frames (the room's group 11, its objects
/// 15 to 18) are left as they are.
const SKY_FADES: &[(&str, &[(u16, &str)])] = &[
    ("ERFD00", &[(12, "ER_BUS2F")]),
    ("ERFD00.11", &[(0, "ER_BUS2F")]),
    ("ERFD00.12", &[(0, "ER_BUS2F")]),
    ("ERFD00.13", &[(0, "ER_BUS2F")]),
    ("ERFD00.14", &[(0, "ER_BUS2F")]),
];

const WAIT: Duration = Duration::from_secs(60);
/// The still objects' bake's folder and its stamp's version: the bake's numbers (gpu::ground's object texel, rays and
/// file), `REACH`, and its rule (each texel traced round its corners' own facing, as the game lights it).
pub(crate) const OBJECTS: &str = "grounding-objects";
pub(crate) const OBJECTS_VERSION: &str = "objects 7: texel 2 cm, a small model's side / 24 down to 5 mm, a room face a quarter of a part's height over it, at its models' finest and its room's own, 16 starts, closed in with no way out along the face";
/// The bus's roof's own stamp, in each of the two folders beside its bake's, and its version: the faces `SKY_FADES`
/// names baked fading. A folder baked by its version without it (the records as they were before the owner's word) gets
/// only the files of those faces baked again and moved in (`rooms`, `objects` with `Bake::Fading`); every other file
/// stays exactly as it is, and the bake's own version, unchanged, bakes nothing else again.
const FADES: &str = "bus-roof";
const FADES_VERSION: &str = "the bus's roof over it fading as it looks down (the owner's word, Nov 28)";
/// A chunk's side (1/256 metre), as a world place's chunk is found.
const CHUNK: i32 = 40 * 256;
/// The bake the app carries (inside.rs): a records folder holding only the bake's two folders and `RECORDS`.
const CARRIED: &str = "records";
/// The records' stamp (the disc's fingerprint and the converter's version, convert's), in the records and beside the
/// carried bake.
const RECORDS: &str = "converted.txt";

/// Whether the rooms' grounding under `data` is baked (by this version).
pub fn is_baked(data: &Path) -> bool {
    std::fs::read_to_string(data.join("grounding").join(STAMP)).is_ok_and(|s| s.trim() == VERSION)
}

/// Whether the still objects' grounding under `data` is baked (by this version).
pub fn objects_baked(data: &Path) -> bool {
    std::fs::read_to_string(data.join(OBJECTS).join(STAMP)).is_ok_and(|s| s.trim() == OBJECTS_VERSION)
}

/// Whether the bus's roof's part of the bake in `folder` under `data` is done (its own stamp).
fn fades_baked(data: &Path, folder: &str) -> bool {
    std::fs::read_to_string(data.join(folder).join(FADES).as_path()).is_ok_and(|s| s.trim() == FADES_VERSION)
}

/// What a bake makes: every file of its folder, moved in whole with both stamps; or only the files of the faces
/// `SKY_FADES` names, each moved in over the one there, then the bus's roof's stamp.
#[derive(Clone, Copy, PartialEq)]
enum Bake {
    Whole,
    Fading,
}

/// Whether mesh `name` (by its name's last part) is one `SKY_FADES` names.
fn fading(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name);
    SKY_FADES.iter().any(|(mesh, _)| *mesh == name)
}

/// The rooms' grounding baked under `data`, then the still objects', each once (nothing done for a part that already
/// is), and in a part baked before the bus's roof only what it touches.
pub fn ready(data: &Path) -> Result<(), String> {
    ready_told(data, &|_, _, _| Ok(()))
}

/// As `ready`, telling `tell` the part being baked, what of it is done and how much there is, after each room and
/// placement (the first open's window shows how far along it is). An error from `tell` stops the bake there: the part
/// being made is removed, the records are left as they were.
pub fn ready_told(data: &Path, tell: Tell<'_>) -> Result<(), String> {
    ready_from(data, crate::inside::file(CARRIED).as_deref(), tell)
}

/// As `ready_told`, the parts `carried` holds for these records put in first (`put_in`), the rest traced.
fn ready_from(data: &Path, carried: Option<&Path>, tell: Tell<'_>) -> Result<(), String> {
    if let Some(carried) = carried {
        put_in(data, carried, tell)?;
    }
    if !is_baked(data) {
        rooms(data, Bake::Whole, tell)?;
    } else if !fades_baked(data, "grounding") {
        rooms(data, Bake::Fading, tell)?;
    }
    if !objects_baked(data) {
        objects(data, Bake::Whole, tell)?;
    } else if !fades_baked(data, OBJECTS) {
        objects(data, Bake::Fading, tell)?;
    }
    Ok(())
}

/// What a bake tells as it goes: the part, what of it is done, how much there is (an error stops it).
pub type Tell<'a> = &'a dyn Fn(Part, usize, usize) -> Result<(), String>;

/// The parts of the bake, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The bake the app carries, put in file by file (no tracing).
    Carried,
    Rooms,
    Objects,
}

/// A bake's folder beside the records, removed when the bake ends whichever way (moved into place first when it is
/// done, so nothing is left).
struct Making(std::path::PathBuf);

/// The name of a bake's folder under the records for the part in `folder`, before the process's number.
fn making_name(folder: &str) -> String {
    format!("{folder}.making-")
}

/// The bake's folders under `data` that bakes cut hard (force quit, crash, power cut) left: those of a process that runs
/// no longer (`running`; a running one's are left to it), removed. What was found, said.
pub fn sweep(data: &Path, running: &dyn Fn(u32) -> bool) -> Vec<String> {
    ["grounding", OBJECTS]
        .iter()
        .flat_map(|folder| convert::left_by_ended_runs(data, &making_name(folder), running))
        .map(|made| match std::fs::remove_dir_all(&made) {
            Ok(()) => format!("removed {}, left by a bake cut short", made.display()),
            Err(e) => format!("{}, left by a bake cut short, not removed: {e}", made.display()),
        })
        .collect()
}

impl Drop for Making {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The parts of the bake `carried` holds put in under `data` as they are, each where it is exactly what this build would
/// trace for these records: a part not baked under `data`, baked in `carried` by this build's version with the bus's
/// roof's step, from the same records as these (`RECORDS`: the same disc and converter, `convert::same_records`; the
/// disc image's length does not count). Each is copied beside the records file by
/// file, telling `tell` how far along, and moved into place whole with its stamps; an error from `tell` stops it there,
/// the part being made removed. Any other part is left to the trace (said).
fn put_in(data: &Path, carried: &Path, tell: Tell<'_>) -> Result<(), String> {
    let wanted = [("grounding", !is_baked(data)), (OBJECTS, !objects_baked(data))];
    if wanted.iter().all(|(_, want)| !want) {
        return Ok(());
    }
    if !convert::same_records(carried, data) {
        eprintln!("[app] the grounding the app carries was traced from other records ({}): traced here instead", carried.join(RECORDS).display());
        return Ok(());
    }
    let mut parts = Vec::new();
    for (folder, want) in wanted {
        let baked = if folder == OBJECTS { objects_baked(carried) } else { is_baked(carried) };
        match (want, baked && fades_baked(carried, folder)) {
            (false, _) => {}
            (true, true) => {
                let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(carried.join(folder))
                    .map_err(|e| format!("{}: {e}", carried.join(folder).display()))?
                    .map(|f| f.map(|f| f.file_name()))
                    .collect::<Result<_, _>>()
                    .map_err(|e| format!("{}: {e}", carried.join(folder).display()))?;
                names.sort();
                parts.push((folder, names));
            }
            (true, false) => eprintln!("[app] the {folder} the app carries were baked by another version: traced here instead"),
        }
    }
    let all: usize = parts.iter().map(|(_, names)| names.len()).sum();
    let started = Instant::now();
    let mut done = 0;
    for (folder, names) in &parts {
        let making = data.join(format!("{}{}", making_name(folder), std::process::id()));
        let _ = std::fs::remove_dir_all(&making);
        std::fs::create_dir_all(making.join(folder)).map_err(|e| format!("{}: {e}", making.display()))?;
        let _making = Making(making.clone());
        for name in names {
            tell(Part::Carried, done, all)?;
            let from = carried.join(folder).join(name);
            std::fs::copy(&from, making.join(folder).join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
            done += 1;
        }
        let into = data.join(folder);
        let _ = std::fs::remove_dir_all(&into);
        let moved = std::fs::rename(making.join(folder), &into);
        let _ = std::fs::remove_dir_all(&making);
        moved.map_err(|e| format!("{}: {e}", into.display()))?;
    }
    if !parts.is_empty() {
        // (Each part is in place whole: a stop here is the next part's to see.)
        let _ = tell(Part::Carried, all, all);
        eprintln!("[app] the grounding the app carries put in: {all} files of {} in {:.1} s", parts.iter().map(|(f, _)| *f).collect::<Vec<_>>().join(" and "), started.elapsed().as_secs_f64());
    }
    Ok(())
}

/// For the window: records baked before the owner's word on the bus's roof get its step now, once, on a thread of
/// its own while the game starts (each file moves in whole; a room read before it does keeps the bake it had until
/// it is read again). Records with no bake, or with the step done, start nothing.
pub fn step_beside(data: &Path) {
    if !(is_baked(data) && objects_baked(data)) || (fades_baked(data, "grounding") && fades_baked(data, OBJECTS)) {
        return;
    }
    let data = data.to_path_buf();
    let step = move |stopped: &dyn Fn() -> bool| {
        let tell = |_: Part, _: usize, _: usize| if stopped() { Err(STOPPED_BESIDE.to_string()) } else { Ok(()) };
        if let Err(e) = ready_told(&data, &tell) {
            eprintln!("[app] the bus's roof's grounding: {e}");
        }
    };
    if let Err(e) = beside(step) {
        eprintln!("[app] the bus's roof's grounding: {e}");
    }
}

/// What the step beside the game ends with when Uninstall stops it.
const STOPPED_BESIDE: &str = "stopped for Uninstall";
/// The step beside the game (`step_beside`): its thread while it runs, and Uninstall's stop.
static BESIDE: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);
static STOP_BESIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `job` on a thread of its own beside the game, asking `stopped` at each of its steps whether Uninstall wants it
/// stopped (`stop_beside`).
fn beside(job: impl FnOnce(&dyn Fn() -> bool) + Send + 'static) -> std::io::Result<()> {
    STOP_BESIDE.store(false, std::sync::atomic::Ordering::Relaxed);
    let thread = std::thread::Builder::new()
        .name("grounding".into())
        .spawn(move || job(&|| STOP_BESIDE.load(std::sync::atomic::Ordering::Relaxed)))?;
    *BESIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(thread);
    Ok(())
}

/// For Uninstall (uninstall.rs), before anything is removed: the step beside the game, if it runs, stopped at the end of
/// the room or placement under way (the part being made removed, as a stopped bake's is) and ended, so nothing writes the
/// records after; waited for until `deadline` at most. False: still running at the deadline.
pub fn stop_beside(deadline: Duration) -> bool {
    STOP_BESIDE.store(true, std::sync::atomic::Ordering::Relaxed);
    let Some(thread) = BESIDE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return true };
    let until = Instant::now() + deadline;
    while !thread.is_finished() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = thread.join();
    true
}

/// The files made under `made` (a bake's folder beside the records) moved each over its own under `into`, then the
/// bus's roof's stamp written there: the files there before it stay.
fn move_in(made: &Path, into: &Path) -> Result<usize, String> {
    let mut moved = 0;
    if let Ok(files) = std::fs::read_dir(made) {
        for f in files.flatten() {
            std::fs::rename(f.path(), into.join(f.file_name())).map_err(|e| format!("{}: {e}", into.display()))?;
            moved += 1;
        }
    }
    std::fs::write(into.join(FADES), FADES_VERSION).map_err(|e| format!("the bus's roof's stamp: {e}"))?;
    Ok(moved)
}

/// Every chunk of the records' list by its tag (its name less the four hexadecimal digits of its place) and place.
fn chunks_placed(list: &Chunks) -> Vec<(String, String, i32, i32)> {
    let mut names: Vec<&str> = list.chunks.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names
        .iter()
        .filter_map(|&n| {
            let tag = n.get(..n.len().checked_sub(4)?)?;
            let (x, z) = grid_place(n, tag)?;
            Some((n.to_string(), tag.to_string(), x, z))
        })
        .collect()
}

/// The still objects' grounding baked under `data` (beside the records, moved into place whole with its stamps); or,
/// for `Bake::Fading`, only the placements whose bake has a face `SKY_FADES` names fade: of those the bus's roof may
/// touch (its own pieces, and every placement standing among its room) each is baked again, every room face it darkens
/// charted at the finest texel of every placement on it as in the whole bake, and those with a face faded are moved in
/// (one with none is the bake it has, kept as it is).
fn objects(data: &Path, bake: Bake, tell: Tell<'_>) -> Result<(), String> {
    // (How many is known once they are listed.)
    tell(Part::Objects, 0, 0)?;
    let started = Instant::now();
    let game_data = std::sync::Arc::new(game::GameData::read(data).map_err(|e| format!("the game's data: {e}"))?);
    let listing = game::map::placements::list(&game_data, data);
    eprintln!(
        "[app] the still objects listed from the places' code: {} placements in {:.1} s ({} models no library holds, {} places whose code stopped on some ways)",
        listing.placements.len(),
        started.elapsed().as_secs_f64(),
        listing.unfound.len(),
        listing.stopped.len()
    );
    let list: Chunks = engine::named::read_record(data, LIST).map_err(|e| format!("the chunks' list: {e}"))?;
    let placed = chunks_placed(&list);
    let making = data.join(format!("{}{}", making_name(OBJECTS), std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    std::fs::create_dir_all(making.join(OBJECTS)).map_err(|e| format!("{}: {e}", making.display()))?;
    let _making = Making(making.clone());
    let mut baker = Baker::new(data)?;
    // Each placement's rooms: the chunks of its map's tag round its own.
    let rooms_of = |p: &game::map::placements::Placement| -> Vec<(String, engine::scene::Transform)> {
        let (cx, cz) = (p.world.translation[0].div_euclid(CHUNK), p.world.translation[2].div_euclid(CHUNK));
        placed
            .iter()
            .filter(|(_, t, x, z)| *t == p.tag && (x - cx).abs() <= 1 && (z - cz).abs() <= 1)
            .map(|(n, _, x, z)| (format!("meshes/{n}"), game::map::chunk_world(*x, *z)))
            .collect()
    };
    // The placements baked: every one, or those the bus's roof may touch.
    let baked: Vec<&game::map::placements::Placement> =
        listing.placements.iter().filter(|p| bake == Bake::Whole || fading(&p.mesh) || rooms_of(p).iter().any(|(n, _)| fading(n))).collect();
    // Every placement's room faces first, so each face is charted at the finest texel of the models on it: every
    // placement standing among a room of those baked.
    let theirs: HashSet<String> = baked.iter().flat_map(|p| rooms_of(p)).map(|(n, _)| n).collect();
    let standing: Vec<&game::map::placements::Placement> =
        listing.placements.iter().filter(|p| bake == Bake::Whole || rooms_of(p).iter().any(|(n, _)| theirs.contains(n))).collect();
    // How far along: each placement charted, then each baked.
    let all = standing.len() + baked.len();
    for (done, p) in standing.iter().enumerate() {
        let rooms = rooms_of(p);
        let rooms: Vec<(&str, engine::scene::Transform)> = rooms.iter().map(|(n, w)| (n.as_str(), *w)).collect();
        baker.stands((&p.mesh, p.scene_world()), &rooms, REACH, WAIT);
        tell(Part::Objects, done + 1, all)?;
    }
    let mut made = 0;
    for (done, p) in baked.iter().enumerate() {
        tell(Part::Objects, standing.len() + done, all)?;
        let world = p.scene_world();
        let rooms = rooms_of(p);
        let rooms: Vec<(&str, engine::scene::Transform)> = rooms.iter().map(|(n, w)| (n.as_str(), *w)).collect();
        match baker.bake_placement((&p.mesh, world), &rooms, REACH, WAIT, SKY_FADES) {
            Some(_) if bake == Bake::Fading && !baker.faded() => {}
            Some(g) => {
                write_placement(&placement_file(&making, &p.mesh, &world), &p.mesh, &world, &g).map_err(|e| format!("{}: {e}", p.mesh))?;
                made += 1;
            }
            None => eprintln!("[app] grounding of {} in {}: not baked (its records, or its charts past the atlas)", p.mesh, p.place),
        }
    }
    tell(Part::Objects, all, all)?;
    let into = data.join(OBJECTS);
    if bake == Bake::Fading {
        let moved = move_in(&making.join(OBJECTS), &into);
        let _ = std::fs::remove_dir_all(&making);
        moved?;
        eprintln!(
            "[app] the bus's roof in the still objects' grounding: {made} placements baked again (of {} it may touch) in {:.1} s",
            baked.len(),
            started.elapsed().as_secs_f64()
        );
        return Ok(());
    }
    std::fs::write(making.join(OBJECTS).join(STAMP), OBJECTS_VERSION).map_err(|e| format!("the objects' grounding's stamp: {e}"))?;
    std::fs::write(making.join(OBJECTS).join(FADES), FADES_VERSION).map_err(|e| format!("the bus's roof's stamp: {e}"))?;
    let _ = std::fs::remove_dir_all(&into);
    let moved = std::fs::rename(making.join(OBJECTS), &into);
    let _ = std::fs::remove_dir_all(&making);
    moved.map_err(|e| format!("{}: {e}", into.display()))?;
    eprintln!("[app] the still objects' grounding traced: {made} of {} placements in {:.0} s", listing.placements.len(), started.elapsed().as_secs_f64());
    Ok(())
}

/// The rooms' grounding baked under `data`: every room as the bake's version makes it, then the bus's roof's step,
/// moved into place whole with its stamps; or, for `Bake::Fading`, the step alone (the rooms `SKY_FADES` names, the
/// bus's), each moved in over its file.
///
/// The step is baked apart, on a baker of its own, after the rooms: a bake lays each room's charts on one picture it
/// does not empty first, so the texels between the charts (read by no face) keep what the room baked before it left
/// there. Baked in passing, the bus's room left its roof's faded texels between the charts of the rooms after it, and
/// took the room's before it between its own where the step has its empty picture's; so a whole bake makes every file
/// as the records baked before the owner's word and given the step have it (Dec 1).
fn rooms(data: &Path, bake: Bake, tell: Tell<'_>) -> Result<(), String> {
    let list: Chunks = engine::named::read_record(data, LIST).map_err(|e| format!("the chunks' list: {e}"))?;
    // Every chunk by its tag (its name less the four hexadecimal digits of its place) and place.
    let mut names: Vec<&str> = list.chunks.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let placed: Vec<(&str, &str, i32, i32)> = names
        .iter()
        .filter_map(|&n| {
            let tag = n.get(..n.len().checked_sub(4)?)?;
            let (x, z) = grid_place(n, tag)?;
            Some((n, tag, x, z))
        })
        .collect();
    // The bake (every room, nothing fading), then the step (the rooms the bus's roof fades in, on a baker of its own).
    let passes: [(Vec<&(&str, &str, i32, i32)>, SkyFades); 2] = [
        (if bake == Bake::Whole { placed.iter().collect() } else { Vec::new() }, &[]),
        (placed.iter().filter(|(n, ..)| fading(n)).collect(), SKY_FADES),
    ];
    let all: usize = passes.iter().map(|(rooms, _)| rooms.len()).sum();
    let making = data.join(format!("{}{}", making_name("grounding"), std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    std::fs::create_dir_all(making.join("grounding")).map_err(|e| format!("{}: {e}", making.display()))?;
    let _making = Making(making.clone());
    eprintln!("[app] tracing the rooms' grounding once ({all} rooms, the bus's roof's step last)");
    let started = Instant::now();
    let (mut done, mut made) = (0, 0);
    for (rooms, fades) in &passes {
        if rooms.is_empty() {
            continue;
        }
        let mut baker = Baker::new(data)?;
        for &&(name, tag, x, z) in rooms {
            tell(Part::Rooms, done, all)?;
            done += 1;
            let near: Vec<(String, engine::scene::Transform)> = placed
                .iter()
                .filter(|&&(n, t, nx, nz)| t == tag && n != name && (nx - x).abs() <= 1 && (nz - z).abs() <= 1)
                .map(|&(n, _, nx, nz)| (format!("meshes/{n}"), game::map::chunk_world(nx, nz)))
                .collect();
            let near: Vec<(&str, engine::scene::Transform)> = near.iter().map(|(n, w)| (n.as_str(), *w)).collect();
            let mesh = format!("meshes/{name}");
            match baker.bake((&mesh, game::map::chunk_world(x, z)), &near, REACH, WAIT, fades) {
                Some(room) => {
                    write_room(&room_file(&making, &mesh), &room).map_err(|e| format!("{name}: {e}"))?;
                    made += 1;
                }
                None => eprintln!("[app] grounding of {name}: not baked (its records, or its charts past one picture)"),
            }
        }
    }
    tell(Part::Rooms, all, all)?;
    let into = data.join("grounding");
    if bake == Bake::Fading {
        let moved = move_in(&making.join("grounding"), &into);
        let _ = std::fs::remove_dir_all(&making);
        moved?;
        eprintln!("[app] the bus's roof in the rooms' grounding: {made} of {all} rooms baked again in {:.1} s", started.elapsed().as_secs_f64());
        return Ok(());
    }
    std::fs::write(making.join("grounding").join(STAMP), VERSION).map_err(|e| format!("the grounding's stamp: {e}"))?;
    std::fs::write(making.join("grounding").join(FADES), FADES_VERSION).map_err(|e| format!("the bus's roof's stamp: {e}"))?;
    let _ = std::fs::remove_dir_all(&into);
    let moved = std::fs::rename(making.join("grounding"), &into);
    let _ = std::fs::remove_dir_all(&making);
    moved.map_err(|e| format!("{}: {e}", into.display()))?;
    eprintln!("[app] the rooms' grounding traced: {made} bakes of {all} ({} rooms, then the bus's roof's step) in {:.0} s", placed.len(), started.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;

    fn folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("app-grounding-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const STAMPED: &str = "disc=1:2\nconverter=x\n";

    /// Uninstall stops the step beside the game before it removes anything: the step sees the stop at its next step,
    /// removes what it was making and ends, and stop_beside returns once it has; nothing is written after, so the
    /// records' folder removed stays removed. With nothing beside the game it returns at once.
    #[test]
    fn uninstall_stops_the_step_beside_the_game() {
        let dir = folder("beside");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let making = data.clone();
        beside(move |stopped| {
            for i in 0.. {
                let part = making.join("grounding.making-1");
                if stopped() {
                    let _ = std::fs::remove_dir_all(&part);
                    return;
                }
                let _ = std::fs::create_dir_all(&part).and_then(|_| std::fs::write(part.join(format!("r{i}")), [0u8; 256]));
                std::thread::sleep(Duration::from_millis(2));
            }
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(data.join("grounding.making-1").exists(), "the step writes");
        assert!(stop_beside(Duration::from_secs(10)), "ended before the deadline");
        std::fs::remove_dir_all(&data).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!data.exists(), "nothing written after");
        assert!(stop_beside(Duration::from_secs(10)), "nothing beside the game: at once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A carried bake as a preparation makes it (two folders, stamps included, the records' stamp beside them) and
    /// records stamped `records`, with no bake.
    fn carried_and_records(d: &Path, records: &str) -> (PathBuf, PathBuf) {
        let carried = d.join("carried");
        std::fs::create_dir_all(carried.join("grounding")).unwrap();
        std::fs::create_dir_all(carried.join(OBJECTS)).unwrap();
        std::fs::write(carried.join(RECORDS), STAMPED).unwrap();
        for (folder, version) in [("grounding", VERSION), (OBJECTS, OBJECTS_VERSION)] {
            std::fs::write(carried.join(folder).join(STAMP), version).unwrap();
            std::fs::write(carried.join(folder).join(FADES), FADES_VERSION).unwrap();
        }
        std::fs::write(carried.join("grounding/APU0000.bin"), [1, 2, 3]).unwrap();
        std::fs::write(carried.join("grounding/ERFD00.bin"), [4; 100]).unwrap();
        std::fs::write(carried.join(OBJECTS).join("ERFD00.11-0-0-0.bin"), [5; 7]).unwrap();
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(RECORDS), records).unwrap();
        (carried, data)
    }

    /// Every file under `dir` (by its path there) and its bytes.
    fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut all = Vec::new();
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap();
            let name = f.file_name().to_string_lossy().into_owned();
            if f.file_type().unwrap().is_dir() {
                all.extend(files(&f.path()).into_iter().map(|(n, b)| (format!("{name}/{n}"), b)));
            } else {
                all.push((name, std::fs::read(f.path()).unwrap()));
            }
        }
        all.sort();
        all
    }

    type Told = RefCell<Vec<(Part, usize, usize)>>;

    fn ready_recorded(data: &Path, carried: Option<&Path>, told: &Told, stop_at: Option<usize>) -> Result<(), String> {
        ready_from(data, carried, &|part, done, of| {
            told.borrow_mut().push((part, done, of));
            if stop_at == Some(done) { Err("stopped".into()) } else { Ok(()) }
        })
    }

    /// The carried bake for these records goes in as it is, file for file, stamps included, told as it goes, nothing
    /// traced and nothing left beside it; the next time, nothing is done.
    #[test]
    fn the_carried_bake_goes_in_as_it_is() {
        let d = folder("carried");
        let (carried, data) = carried_and_records(&d, STAMPED);
        let told = Told::default();
        ready_recorded(&data, Some(&carried), &told, None).unwrap();
        let mut want = files(&carried);
        want.retain(|(n, _)| n != RECORDS);
        let mut have = files(&data);
        have.retain(|(n, _)| n != RECORDS);
        assert_eq!(have, want, "file for file");
        assert!(is_baked(&data) && objects_baked(&data) && fades_baked(&data, "grounding") && fades_baked(&data, OBJECTS));
        let told = told.into_inner();
        assert!(told.iter().all(|(p, _, of)| *p == Part::Carried && *of == 7), "{told:?}");
        assert!(told.windows(2).all(|w| w[0].1 < w[1].1), "growing: {told:?}");
        assert_eq!(told.last(), Some(&(Part::Carried, 7, 7)));
        let again = Told::default();
        ready_recorded(&data, Some(&carried), &again, None).unwrap();
        assert!(again.into_inner().is_empty(), "baked: nothing done");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A stop halfway leaves no part half made: the part under way is removed, a part already in stays whole.
    #[test]
    fn a_stop_halfway_leaves_nothing_half_made() {
        let d = folder("stopped");
        let (carried, data) = carried_and_records(&d, STAMPED);
        assert_eq!(ready_recorded(&data, Some(&carried), &Told::default(), Some(2)), Err("stopped".into()));
        assert_eq!(files(&data), [(RECORDS.to_string(), STAMPED.as_bytes().to_vec())], "as it was");
        // (The rooms' four files are in by the fifth.)
        assert_eq!(ready_recorded(&data, Some(&carried), &Told::default(), Some(5)), Err("stopped".into()));
        assert!(is_baked(&data) && fades_baked(&data, "grounding"), "the rooms whole");
        assert!(!data.join(OBJECTS).exists());
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 2, "nothing else beside the records");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The same disc from a dump of another length (another tool's end of track; the reader takes it, every file of it
    /// checked) gives the same records: the carried bake goes in, nothing traced.
    #[test]
    fn a_dump_of_another_length_gets_the_carried_bake() {
        let d = folder("length");
        let (carried, data) = carried_and_records(&d, "disc=7:2\nconverter=x\n");
        let told = Told::default();
        ready_recorded(&data, Some(&carried), &told, None).unwrap();
        assert_eq!(told.into_inner().last(), Some(&(Part::Carried, 7, 7)), "put in, not traced");
        assert!(is_baked(&data) && objects_baked(&data) && fades_baked(&data, "grounding") && fades_baked(&data, OBJECTS));
        assert_eq!(std::fs::read_to_string(data.join(RECORDS)).unwrap(), "disc=7:2\nconverter=x\n", "the records' stamp as it was");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The bake a bundle carries (`CARRIED_RECORDS`: its `inside/records`, only read) put in for records made from a
    /// dump of another length of the same disc (`PADDED_STAMP`: the stamp the reader wrote for it), nothing traced:
    /// the parts are whole under a folder of the test's own. Run on purpose (`--ignored`).
    #[test]
    #[ignore = "reads a bundle's carried bake: CARRIED_RECORDS=<its inside/records> PADDED_STAMP=<a converted.txt>"]
    fn a_bundles_bake_for_a_dump_of_another_length() {
        let carried = PathBuf::from(std::env::var_os("CARRIED_RECORDS").expect("CARRIED_RECORDS names the carried records"));
        let stamp = std::fs::read(std::env::var_os("PADDED_STAMP").expect("PADDED_STAMP names the dump's stamp")).unwrap();
        assert_ne!(std::fs::read(carried.join(RECORDS)).unwrap(), stamp, "another length: the stamps differ");
        let d = folder("bundle-length");
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(RECORDS), &stamp).unwrap();
        let started = Instant::now();
        let told = Told::default();
        put_in(&data, &carried, &|part, done, of| {
            told.borrow_mut().push((part, done, of));
            Ok(())
        })
        .unwrap();
        let told = told.into_inner();
        eprintln!("put in: {:?} in {:.1} s", told.last(), started.elapsed().as_secs_f64());
        assert!(is_baked(&data) && objects_baked(&data) && fades_baked(&data, "grounding") && fades_baked(&data, OBJECTS), "the carried bake put in");
        assert!(told.last().is_some_and(|(p, done, of)| *p == Part::Carried && done == of));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Other records, another version's bake, or nothing carried: traced as before (here the trace stops at once on
    /// records with no chunks' list); a part of this version's for these records still goes in.
    #[test]
    fn anything_else_is_traced() {
        let tracing = |r: Result<(), String>| r.is_err_and(|e| e.starts_with("the chunks' list"));
        let d = folder("traced");
        let (carried, data) = carried_and_records(&d, "disc=1:3\nconverter=x\n");
        let told = Told::default();
        assert!(tracing(ready_recorded(&data, Some(&carried), &told, None)), "other records");
        assert!(told.into_inner().is_empty() && !data.join("grounding").exists() && !data.join(OBJECTS).exists());
        assert!(tracing(ready_recorded(&data, None, &Told::default(), None)), "nothing carried");
        std::fs::write(data.join(RECORDS), "disc=1:2\nconverter=y\n").unwrap();
        assert!(tracing(ready_recorded(&data, Some(&carried), &Told::default(), None)), "another converter's records");
        assert!(!data.join("grounding").exists() && !data.join(OBJECTS).exists());
        std::fs::write(data.join(RECORDS), STAMPED).unwrap();
        std::fs::write(carried.join("grounding").join(STAMP), "grounding 4").unwrap();
        assert!(tracing(ready_recorded(&data, Some(&carried), &Told::default(), None)), "the rooms of another version");
        assert!(!data.join("grounding").exists());
        assert!(objects_baked(&data) && fades_baked(&data, OBJECTS), "the objects of this version go in");
        std::fs::write(carried.join("grounding").join(STAMP), VERSION).unwrap();
        std::fs::remove_file(carried.join("grounding").join(FADES)).unwrap();
        assert!(tracing(ready_recorded(&data, Some(&carried), &Told::default(), None)), "the rooms with no bus's roof's step");
        assert!(!data.join("grounding").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
