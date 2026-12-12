// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The active chunks around Harry, chosen and replaced by the game's rule; loaded chunk data kept once read (decisions
//! NOCAP, LOADS, MOVE, CHUNKLIB, CHUNKVIEW, CHARSIN).
//!
//! Each frame two points are chosen: one around Harry, pushed ahead along his heading the faster he moves, and one where
//! the camera looks (with fog, up to 6 metres ahead of the camera along its heading, nearer when it looks down; without
//! fog, a metre in front of Harry). In a small room both points stay inside the 2.5-metre cell Harry is in. The chunks
//! around Harry's point are read, each into the active chunk the game's rule picks; how many chunks are active at once
//! is the map kind's own number (`active_chunk_count`). A chunk read is kept whole with its own model library (its
//! meshes named once its pictures are in: map/meshes.rs) until another takes its place. The groups shown each step are
//! the ones the game's own cells and areas pick; each is handed over with its lamp glows (`glows`, decision GLOWS).
//! What the camera sees of them is the graphics card's: the console's box cull (groups past 25 m, the screen's edges)
//! is gone.
//!
//! The drawing goes farther than the game's own (decision FARTHER, the owner's, Dec 10: things drawn from about twice as
//! far, the fog and the dark untouched): each group shows while the camera's point is inside its areas grown by 8 m
//! (the streets' own 8 m margin round their 8 m pieces doubled), and outdoors the chunks around the camera's point that
//! no active chunk holds are read for the drawing alone (`Drawn`, `Loads::request_drawn`: never the file queue, never
//! waited for). The game's rules read none of it: the active chunks, their states, the file queue and every wait stay
//! the game's own.
//!
//! Every read of the game's own goes through the game's file queue, so a wait for the queue waits for it too. The maths, branches, order
//! and values are the translation's (port/v2/native/src/world/chunks.rs, gfx/world.rs, gfx/view.rs); the state is ours.
//!
//! Units: world places in 1/4096 metre, chunk places and the chunks' own data in 1/256 metre (a world place `>> 4`).

use std::collections::HashMap;
use std::sync::Arc;

use engine::Services;
use engine::loads::{LoadId, Loads};

use crate::files::Queue;
use crate::maths::{self, length};
use crate::physics::{Placed, Under};
use crate::records::chunks::{Chunk, Group, grid_place};
use crate::records::models::Models;
use crate::records::pictures3d::{self, Pictures3d};
use crate::environment::LightReach;
use crate::{GameData, World};

use super::glows::{self, Glows};
use super::meshes;

/// The map kind of the town's streets (its main street pins Harry's point).
const TOWN: usize = 0;

/// A map kind's flags: one or two chunks active at a time, indoors. Indoors with few chunks is a small room.
const FEW_CHUNKS: u8 = 1 | 2;
const INDOORS: u8 = 4;

/// A small room's cells: 2.5 metres (1/4096 metre).
const ROOM_CELL: i32 = 10240;

/// How far ahead the camera's point may go on each axis (6 m), and where it goes when it ends up more than 16 m from
/// Harry (14 m along the camera's heading) (1/4096 metre).
const NEAR: i32 = 6 * 4096;
const TOO_FAR: i32 = 16 * 4096;
const FAR: i32 = 14 * 4096;

/// The farthest Harry's point is pushed ahead (5.5 m), reached at a speed of 3.91 m/s (1/4096 metre).
const AHEAD: i32 = 22528;
const AHEAD_SPEED: i32 = 16015;

/// A chunk: 40 metres; a chunk's drawing cell: 8 metres (1/256 metre).
const CHUNK: i32 = 10240;
const DRAW_CELL: i32 = 2048;

/// The cells of a chunk on each side.
#[cfg(test)]
const CELLS: i32 = 5;

/// How near the camera's point a chunk must be for the drawing to wait for it: 4.5 metres (1/256 metre).
const NEEDED_NOW: i32 = 1152;

/// A metre (1/4096 metre): the padding outdoors.
const METRE: i32 = 4096;

/// How much farther the drawing reaches than the game's own (decision FARTHER): every group's areas grown by 8 metres,
/// so a street piece (8 m, its area 8 m past it) is drawn from 16 m instead of 8 (1/256 metre).
const FARTHER: i32 = DRAW_CELL;


/// How many chunks map kind `kind` keeps active at once: the game's own number for each kind (the town, the other
/// streets, the resort and the sewers four; the school, the hospital, the other rooms two). A new map kind adds its
/// own; None for a kind with none.
pub fn active_chunk_count(kind: usize) -> Option<usize> {
    match kind {
        // THR, SPR and its upper kind, RSR, RSU, APR, APU, DR, DRU, XXX.
        0 | 3..=8 | 11 | 12 | 15 => Some(4),
        // SC, SU, ER (both kinds), HP, HU.
        1 | 2 | 9 | 10 | 13 | 14 => Some(2),
        _ => None,
    }
}

/// Indoors with one or two chunks at a time: a small room.
fn small_interior(flags: u8) -> bool {
    flags & INDOORS != 0 && flags & FEW_CHUNKS != 0
}

/// A read through the file queue: none asked, asked (its request number and its load), or read with nothing to take
/// (the empty global library the map starts with).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Entry {
    #[default]
    None,
    Asked {
        number: u32,
        load: LoadId,
    },
    Read,
}

/// A read's state: no read, being read, read.
const NO_ENTRY: u8 = 0;
const READING: u8 = 1;
pub(super) const READ: u8 = 2;

impl Entry {
    pub(super) fn state(self, files: &Queue) -> u8 {
        match self {
            Entry::None => NO_ENTRY,
            Entry::Asked { number, .. } if !files.is_done(number) => READING,
            _ => READ,
        }
    }
}

/// A chunk's or the global library's state: nothing, being read, read but not ready, ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Readiness {
    Nothing,
    Loading,
    NotReady,
    Ready,
}

/// Asks the file queue for the record `name`, made as a `T`.
pub(super) fn ask<T: engine::loads::FromRecord>(files: &mut Queue, loads: &mut Loads, name: &str) -> Entry {
    let number = files.request::<T>(loads, name);
    match files.entries.back() {
        Some(e) if e.number == number => Entry::Asked { number, load: e.load },
        _ => Entry::Read,
    }
}

/// The record of a read once it is in (None: nothing to take, or not converted).
pub(super) fn take<T: engine::loads::FromRecord>(loads: &mut Loads, entry: Entry, what: &str) -> Option<T> {
    let Entry::Asked { load, .. } = entry else { return None };
    let record = loads.take::<T>(load);
    if record.is_none() {
        eprintln!("[map] {what}: no record; kept empty");
    }
    record
}

/// A model library set up: its name (its meshes' names start with it: map/meshes.rs), its models, the pictures its
/// materials are drawn with (once the picture index is in), whether its meshes are made (each of its pictures in), and
/// whether its materials are loaded (released while its chunk is away from both points).
#[derive(Clone, Debug)]
pub(super) struct Library {
    pub(super) name: String,
    pub(super) models: Arc<Models>,
    pictures: Option<Vec<String>>,
    pub(super) made: bool,
    held: bool,
}

impl Library {
    fn new(name: String, models: Models) -> Library {
        Library { name, models: Arc::new(models), pictures: None, made: false, held: true }
    }

    /// An empty library, ready: no materials, no models.
    fn empty() -> Library {
        Library { name: String::new(), models: Arc::default(), pictures: Some(Vec::new()), made: true, held: true }
    }

    /// Its materials loaded and every picture of theirs in.
    fn textures_in(&self) -> bool {
        self.held && self.made
    }

    /// Its own materials whose names end in 'H'.
    fn h_materials(&self) -> usize {
        self.models.materials.iter().filter(|m| m.name.ends_with('H')).count()
    }
}

/// The map's global model library: its file (-1: none), its read, and the library once set up.
#[derive(Clone, Debug)]
struct Global {
    file: i32,
    entry: Entry,
    library: Option<Library>,
}

impl Global {
    /// Its library's name (its record's).
    fn name(&self, data: &GameData) -> String {
        meshes::library_name(&models_record(data, self.file))
    }
}

impl Default for Global {
    /// No file, read, empty and ready.
    fn default() -> Global {
        Global { file: -1, entry: Entry::Read, library: Some(Library::empty()) }
    }
}

/// The items' model library (BG_ITEM, decision ITEMMODELS): its read through the file queue and the library once its
/// record is taken, kept as the global one is; set up in the same pass as the global library, never dropped with a
/// map.
#[derive(Clone, Debug, Default)]
pub struct ItemModels {
    entry: Entry,
    name: String,
    library: Option<Library>,
}

/// Asks the file queue for the model library in file `file` as the items' models (its old library dropped).
pub fn read_item_models(w: &mut World, s: &mut Services<'_>, file: i32) {
    let World { map, files, data, .. } = w;
    let record = models_record(data, file);
    map.objects.items = ItemModels { entry: ask::<Models>(files, s.loads, &record), name: meshes::library_name(&record), library: None };
}

/// Where an instance's model is: the global library's model, or the chunk's own library's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    Global(usize),
    Own(usize),
}

/// A chunk read and set up: its name, its data, its own library, and where each of its instances' models is (None: in
/// neither library).
#[derive(Clone, Debug)]
pub(super) struct Kept {
    pub(super) name: String,
    pub(super) chunk: Chunk,
    pub(super) library: Library,
    uses: Vec<Option<Use>>,
}

/// An active chunk: its read, which chunk of the map's grid, its distances (padded outdoors) from the two points, its
/// own materials whose names end in 'H', how many frames running it has been away from both points, its file, and its
/// data once read and set up.
#[derive(Clone, Debug, Default)]
struct Active {
    entry: Entry,
    x: i32,
    z: i32,
    distance_0: i32,
    distance_1: i32,
    h_materials: usize,
    frames_away: i32,
    file: i32,
    kept: Option<Kept>,
}

impl Active {
    /// Away from both points.
    fn away(&self) -> bool {
        self.distance_0 > 0 && self.distance_1 > 0
    }

    /// Its data dropped.
    fn drop_kept(&mut self) {
        self.kept = None;
    }
}

/// A picture of the map's materials: asked for, in, or not converted. (The engine loads it by its name for the meshes
/// drawn with it; the game reads it through its file queue, as the game's own loads go.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picture {
    Asked(Entry),
    In,
    Missing,
}

/// The active chunks and what they are read from.
#[derive(Clone, Debug)]
pub struct Chunks {
    /// The map kind set (None before any) and its flags.
    kind: Option<usize>,
    flags: u8,
    exterior: bool,
    /// The map's tag (the start of its chunk files' names) and the first file its grid is made from.
    tag: String,
    first_file: u32,
    /// The map's grid: the chunk file at each grid place.
    grid: HashMap<(i32, i32), i32>,
    global: Global,
    /// The active chunks, as many as the map kind keeps.
    active: Vec<Active>,
    /// The camera's point and its chunk.
    camera_x: i32,
    camera_z: i32,
    camera_chunk_x: i32,
    camera_chunk_z: i32,
    /// The picture index's read and the index once in.
    index_entry: Entry,
    index: Option<Arc<Pictures3d>>,
    /// The materials' pictures, by name.
    pictures: HashMap<String, Picture>,
    /// The lamps' glows' places, picture and meshes, made once.
    pub(super) glows: Glows,
    /// The chunks read for the drawing alone (decision FARTHER).
    drawn: Vec<Drawn>,
    /// The surfaces carried on past their end for the wide picture's sides (map/carried.rs): the drawing's alone.
    carried: super::carried::Carried,
}

/// A chunk read for the drawing alone (decision FARTHER): outdoors, a chunk of the 3 x 3 around the camera's point's
/// that no active chunk holds. Its grid place and file, its read (`Loads::request_drawn`), and once in, its name and its
/// groups (with their areas and glows). Nothing of it reaches the game's rules.
#[derive(Clone, Debug)]
struct Drawn {
    x: i32,
    z: i32,
    file: i32,
    load: Option<LoadId>,
    name: String,
    groups: Option<Arc<Vec<Group>>>,
}

impl Default for Chunks {
    /// The game's start: no map, outdoors, no active chunk, the empty global library.
    fn default() -> Chunks {
        Chunks {
            kind: None,
            flags: 0,
            exterior: true,
            tag: String::new(),
            first_file: 0,
            grid: HashMap::new(),
            global: Global::default(),
            active: Vec::new(),
            camera_x: 0,
            camera_z: 0,
            camera_chunk_x: 0,
            camera_chunk_z: 0,
            index_entry: Entry::None,
            index: None,
            pictures: HashMap::new(),
            glows: Glows::default(),
            drawn: Vec::new(),
            carried: super::carried::Carried::default(),
        }
    }
}

impl Chunks {
    /// The set-up active chunks with collision, in the map's order, each where its collision is on the map: its own
    /// place moved to its grid place.
    pub fn placed(&self) -> Vec<Placed<'_>> {
        self.active
            .iter()
            .filter_map(|a| {
                let kept = a.kept.as_ref()?;
                let c = &kept.chunk;
                let x = c.collision.x.wrapping_add(a.x.wrapping_sub(c.file_x as i32).wrapping_mul(CHUNK));
                let z = c.collision.z.wrapping_add(a.z.wrapping_sub(c.file_z as i32).wrapping_mul(CHUNK));
                Some(Placed { name: &kept.name, collision: &c.collision, x, z })
            })
            .collect()
    }

    /// What lies at (`x`, `z`) (1/4096 metre): the set-up active chunk there (its place in `placed`), a chunk of the
    /// map's grid not read yet, or none.
    pub fn under(&self, x: i32, z: i32) -> Under {
        let (cx, cz) = (chunk_of(x >> 4), chunk_of(z >> 4));
        for (i, a) in self.active.iter().filter(|a| a.kept.is_some()).enumerate() {
            if a.x == cx && a.z == cz {
                return Under::Chunk(i);
            }
        }
        if self.grid.contains_key(&(cx, cz)) { Under::NotRead } else { Under::NoChunk }
    }

    /// Whether active chunk `i` is ready.
    pub(super) fn is_ready(&self, files: &Queue, i: usize) -> bool {
        chunk_state(self, files, i) >= Readiness::Ready
    }

    /// The library of an object's model found at `place`, while that place still holds a set-up library.
    pub(super) fn library_at<'a>(&'a self, items: &'a ItemModels, place: super::objects::Location) -> Option<&'a Library> {
        let lib = match place {
            super::objects::Location::Items => items.library.as_ref()?,
            super::objects::Location::Global => self.global.library.as_ref()?,
            super::objects::Location::Chunk(i) => &self.active.get(i)?.kept.as_ref()?.library,
            _ => return None,
        };
        Some(lib)
    }

    /// Where the model named `name` is for an object at (`x`, `z`) (1/4096 metre): in the global library, else in a
    /// set-up active chunk's own (indoors the chunk at that point; outdoors the neighbouring chunks, nearest first),
    /// else among the items' models once their record is taken; the last model of that name in each library, with its number there.
    pub(super) fn object_model(&self, items: &ItemModels, files: &Queue, name: &str, x: i32, z: i32) -> Option<(super::objects::Location, usize)> {
        let global = if self.global.entry.state(files) >= READ { self.global.library.as_ref() } else { None };
        let set_up = self.active.iter().enumerate().filter_map(|(i, a)| {
            let kept = a.kept.as_ref().filter(|_| a.entry.state(files) >= READ)?;
            Some((i, a.x, a.z, &kept.library))
        });
        find_model(global, set_up, self.exterior, items.library.as_ref(), name, x, z)
    }
}

/// Where the model named `name` is for an object at (`x`, `z`) (1/4096 metre): in the global library `global`, else in
/// a set-up chunk's own (`chunks`: each its number among the active, its grid place and its library; indoors the
/// chunk at that point; outdoors the neighbouring chunks, nearest first), else among the items' models `items`; the
/// last model of that name in each library, with its number there. (`Chunks::object_model`'s rule; the grounding's
/// listing finds its models by it too, map/placements.rs.)
pub(super) fn find_model<'a>(
    global: Option<&Library>,
    chunks: impl Iterator<Item = (usize, i32, i32, &'a Library)>,
    exterior: bool,
    items: Option<&Library>,
    name: &str,
    x: i32,
    z: i32,
) -> Option<(super::objects::Location, usize)> {
    use super::objects::Location;
    let (gx, gz) = (x >> 4, z >> 4);
    if let Some(lib) = global
        && let Some(i) = lib.models.models.iter().rposition(|m| m.name == name)
    {
        return Some((Location::Global, i));
    }
    let (cx, cz) = (chunk_of(gx), chunk_of(gz));
    let (mut nearest, mut distances): (Vec<(usize, &Library)>, Vec<i32>) = (Vec::new(), Vec::new());
    for (i, ax, az, lib) in chunks {
        if !exterior {
            if ax == cx && az == cz {
                nearest.push((i, lib));
                break;
            }
        } else if ax >= cx.wrapping_sub(1) && cx.wrapping_add(1) >= ax && az >= cz.wrapping_sub(1) && cz.wrapping_add(1) >= az {
            let distance = distance_to_chunk(gx, gz, ax, az);
            let at = distances.iter().take_while(|&&d| distance >= d).count();
            distances.insert(at, distance);
            nearest.insert(at, (i, lib));
        }
    }
    nearest
        .into_iter()
        .find_map(|(i, lib)| lib.models.models.iter().rposition(|m| m.name == name).map(|m| (Location::Chunk(i), m)))
        .or_else(|| {
            let lib = items?;
            lib.models.models.iter().rposition(|m| m.name == name).map(|m| (Location::Items, m))
        })
}

/// Which chunk a coordinate (1/256 metre) is in.
fn chunk_of(v: i32) -> i32 {
    if v >= 0 { v / CHUNK } else { v.wrapping_sub(CHUNK - 1) / CHUNK }
}

/// `a * b >> 12` on the 64-bit product.
fn mul_q12_precise(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 12) as i32
}

/// `v` held in `min..=max`: below `min` gives `min`, else above `max` gives `max`.
fn clamp(v: i32, min: i32, max: i32) -> i32 {
    if v < min {
        min
    } else if v > max {
        max
    } else {
        v
    }
}

/// The two points the active chunks are kept around: Harry's (x, z) and the camera's (x, z).
fn points(w: &World) -> (i32, i32, i32, i32) {
    let (data, harry, chunks) = (&*w.data, &w.harry, &w.map.chunks);
    let sin = |a: i32| maths::sin(data, a);
    let cos = |a: i32| maths::cos(data, a);
    let [hx, _, hz] = harry.position;
    let (mut x, mut z) = (hx, hz);
    let ahead = (harry.move_speed.wrapping_mul(AHEAD) / AHEAD_SPEED).clamp(0, AHEAD);
    x = x.wrapping_add(mul_q12_precise(ahead, sin(harry.heading as i32)));
    z = z.wrapping_add(mul_q12_precise(ahead, cos(harry.heading as i32)));

    // On the town's main street the point stays at its start (z 200 m) along a stretch of it.
    if chunks.kind == Some(TOWN) && (-40 * 4096..=40 * 4096).contains(&hx) && (200 * 4096..=240 * 4096).contains(&hz) {
        z = 200 * 4096;
    }

    let small = small_interior(chunks.flags);
    let (mut cx, mut cz);
    if w.light.fog.on {
        let camera = &w.view.camera_world;
        let position = camera.translation.map(|v| v << 4);
        let angles = maths::to_angles_yxz(&camera.rotation);
        let reach = if small { 0 } else { cos(angles[0]).wrapping_mul(9 * 4096) >> 12 };
        let heading = angles[1];
        let dx = (reach.wrapping_mul(sin(heading)) >> 12).clamp(-NEAR, NEAR);
        let dz = (reach.wrapping_mul(cos(heading)) >> 12).clamp(-NEAR, NEAR);
        cx = position[0].wrapping_add(dx);
        cz = position[2].wrapping_add(dz);
        if length(cx.wrapping_sub(hx), 0, cz.wrapping_sub(hz)) > TOO_FAR {
            cx = hx.wrapping_add(sin(heading).wrapping_mul(FAR) >> 12);
            cz = hz.wrapping_add(cos(heading).wrapping_mul(FAR) >> 12);
        }
    } else {
        let heading = harry.rotation[1] as i32;
        cx = hx.wrapping_add(sin(heading).wrapping_mul(4096) >> 12);
        cz = hz.wrapping_add(cos(heading).wrapping_mul(4096) >> 12);
    }

    if small {
        let cell_start = |v: i32| (v / ROOM_CELL - (v < 0) as i32).wrapping_mul(ROOM_CELL);
        let (left, near) = (cell_start(hx), cell_start(hz));
        let inside_x = |v: i32| clamp(v, left.wrapping_add(1), left.wrapping_add(ROOM_CELL - 1));
        let inside_z = |v: i32| clamp(v, near.wrapping_add(1), near.wrapping_add(ROOM_CELL - 1));
        x = inside_x(x);
        z = inside_z(z);
        cx = inside_x(cx);
        cz = inside_z(cz);
    }
    (x, z, cx, cz)
}

/// Chooses the two points the active chunks are kept around, and keeps the chunks around them read.
pub(super) fn choose_chunks(w: &mut World, s: &mut Services<'_>) {
    let (x, z, cx, cz) = points(w);
    keep_loaded(w, s, x, z, cx, cz);
}

/// Chooses the chunks to read, and says whether the models of the active chunks are all in.
pub fn choose_chunks_and_check(w: &mut World, s: &mut Services<'_>) -> bool {
    choose_chunks(w, s);
    models_loaded(&w.map.chunks, &w.files)
}

/// The file queue empty and the active chunks' models in. The asking itself is told to the attract mode's demo, which
/// takes no recorded frame on a step the game asked this (Version 1 the same: reference/v1/native/src/fs/queue.rs:
/// 242-250).
pub fn chunks_loaded(w: &mut World, s: &mut Services<'_>) -> bool {
    w.demo.loading_chunks = true;
    w.files.length() == 0 && choose_chunks_and_check(w, s)
}

/// The state of active chunk `i`: ready once read, set up and its pictures in.
fn chunk_state(c: &Chunks, files: &Queue, i: usize) -> Readiness {
    let a = &c.active[i];
    match a.entry.state(files) {
        READING => Readiness::Loading,
        READ if a.kept.as_ref().is_some_and(|k| k.library.textures_in()) => Readiness::Ready,
        READ => Readiness::NotReady,
        _ => Readiness::Nothing,
    }
}

/// The global library's state, the same way.
fn global_state(c: &Chunks, files: &Queue) -> Readiness {
    match c.global.entry.state(files) {
        READING => Readiness::Loading,
        READ if c.global.library.as_ref().is_some_and(|l| l.textures_in()) => Readiness::Ready,
        READ => Readiness::NotReady,
        _ => Readiness::Nothing,
    }
}

/// The record name of the model library in file `file`.
fn models_record(data: &GameData, file: i32) -> String {
    let f = usize::try_from(file).ok().and_then(|f| data.files.get(f));
    f.map_or_else(String::new, |f| format!("models/{}-{}", f.folder, f.name))
}

/// The record name of the chunk in file `file`.
fn chunk_record(data: &GameData, file: i32) -> String {
    let f = usize::try_from(file).ok().and_then(|f| data.files.get(f));
    f.map_or_else(String::new, |f| format!("chunks/{}", f.name))
}

/// The chunks' state for a session: no map, the empty global library, no active chunk. The pictures already in are
/// kept for the next map's; the glows' places, picture and meshes are made the first time and kept.
pub fn init_chunks(w: &mut World, s: &mut Services<'_>) {
    let World { map, files, data, .. } = w;
    glows::make(&mut map.chunks.glows, data, files, s.loads);
    let c = &mut map.chunks;
    for a in &mut c.active {
        a.drop_kept();
    }
    let (index_entry, index, pictures) = (c.index_entry, c.index.take(), std::mem::take(&mut c.pictures));
    let glows = std::mem::take(&mut c.glows);
    // (The drawing's own chunks kept: one being read is let go once it is in, one another map does not want dropped.)
    let drawn = std::mem::take(&mut c.drawn);
    // (And the surfaces carried on: made once, their names lasting.)
    let carried = std::mem::take(&mut c.carried);
    *c = Chunks { index_entry, index, pictures, glows, drawn, carried, ..Chunks::default() };
}

/// Sets the map kind `kind`: its tag, its global library (none: keep the one there), how many chunks are active at
/// once, outdoors or not. A new global library drops the old one; a new tag or chunk count drops the chunks and makes
/// the grid again (from the first file).
pub fn set_map(w: &mut World, _s: &mut Services<'_>, kind: usize) {
    let data = Arc::clone(&w.data);
    let Some(info) = data.maps.kinds.get(kind) else {
        eprintln!("[map] map kind {kind}: not in the maps' record");
        return;
    };
    let Some(count) = active_chunk_count(kind) else {
        eprintln!("[map] map kind {kind}: no active chunk count");
        return;
    };
    let c = &mut w.map.chunks;
    c.kind = Some(kind);
    c.flags = info.flags;
    c.exterior = info.flags & INDOORS == 0;
    let file = info.chunk_models_file as i32;
    if file != -1 && file != c.global.file {
        c.global = Global { file, entry: Entry::None, library: None };
    }
    if c.active.len() != count || c.tag != info.tag {
        clear_chunks(c, count);
        c.first_file = 0;
        c.tag = info.tag.clone();
        make_grid(c, &data);
    }
}

/// Drops every active chunk and keeps `count` active from now on.
fn clear_chunks(c: &mut Chunks, count: usize) {
    for a in &mut c.active {
        a.drop_kept();
        a.entry = Entry::None;
        a.distance_1 = i32::MAX;
        a.frames_away = 0;
    }
    c.active.resize_with(count, || Active { distance_1: i32::MAX, ..Active::default() });
}

/// A map kind's libraries: the global one, each chunk's own with its place on the grid, and whether the kind is
/// outdoors (`kind_libraries`).
pub(super) type KindLibraries = (Option<Library>, Vec<(i32, i32, Library)>, bool);

/// The libraries map kind `kind`'s objects are found in, read whole from the records under `records` (the grounding's
/// listing, map/placements.rs; the game reads them through its file queue as Harry nears them): the global library,
/// each chunk's own on the kind's grid (with `extra`, a grid file put at a place as `set_grid_file` puts it) by its grid
/// place, and whether the kind is outdoors. None: no such kind.
pub(super) fn kind_libraries(data: &GameData, records: &std::path::Path, kind: usize, extra: Option<(i32, i32, i32)>) -> Option<KindLibraries> {
    let info = data.maps.kinds.get(kind)?;
    let read = |name: &str| std::fs::read(engine::named::file_of(records, name).ok()?).ok();
    let mut c = Chunks { tag: info.tag.clone(), ..Chunks::default() };
    make_grid(&mut c, data);
    if let Some((file, x, z)) = extra {
        if file == -1 {
            c.grid.remove(&(x, z));
        } else {
            c.grid.insert((x, z), file);
        }
    }
    let file = info.chunk_models_file as i32;
    let global = (file != -1).then(|| {
        let record = models_record(data, file);
        let models = read(&record).and_then(|b| engine::named::decode::<Models>(&b).ok()).unwrap_or_default();
        Library::new(meshes::library_name(&record), models)
    });
    let mut grid: Vec<((i32, i32), i32)> = c.grid.iter().map(|(&p, &f)| (p, f)).collect();
    grid.sort_unstable();
    let chunks = grid
        .into_iter()
        .filter_map(|((x, z), file)| {
            let name = data.files.get(usize::try_from(file).ok()?)?.name.clone();
            let chunk = engine::named::decode::<Chunk>(&read(&chunk_record(data, file))?).ok()?;
            Some((x, z, Library::new(name, chunk.library)))
        })
        .collect();
    Some((global, chunks, info.flags & INDOORS == 0))
}

/// The items' library (decision ITEMMODELS) read whole from the records under `records`, from file `file` (the
/// grounding's listing; the game reads it through its file queue, `read_item_models`).
pub(super) fn items_library(data: &GameData, records: &std::path::Path, file: i32) -> Option<Library> {
    let record = models_record(data, file);
    let bytes = std::fs::read(engine::named::file_of(records, &record).ok()?).ok()?;
    Some(Library::new(meshes::library_name(&record), engine::named::decode::<Models>(&bytes).ok()?))
}

/// Makes the map's grid: each chunk file from the first on whose name starts with the map's tag, at the place the two
/// hexadecimal numbers after the tag name (x, then z); a later file at a place takes it.
fn make_grid(c: &mut Chunks, data: &GameData) {
    c.grid.clear();
    for (file, f) in data.files.iter().enumerate().skip(c.first_file as usize) {
        if f.kind == "IPD"
            && let Some(place) = grid_place(&f.name, &c.tag)
        {
            c.grid.insert(place, file as i32);
        }
    }
}

/// Puts chunk file `file` (-1: none) at grid place (`x`, `z`); an active chunk there is dropped.
pub fn set_grid_file(w: &mut World, _s: &mut Services<'_>, file: i32, x: i32, z: i32) {
    let c = &mut w.map.chunks;
    if file == -1 {
        c.grid.remove(&(x, z));
    } else {
        c.grid.insert((x, z), file);
    }
    for a in &mut c.active {
        if a.x == x && a.z == z {
            a.drop_kept();
            a.entry = Entry::None;
        }
    }
}

/// Keeps the chunks around Harry's point (`x0`, `z0`) and the camera's (`x1`, `z1`) read: starts the global library's
/// read, reads the chunks needed, sets the global library up once read (and the items' library once theirs is in),
/// and sets up each active chunk read; then the pictures their materials are drawn with, and their meshes sent to the
/// GPU once those are in.
pub fn keep_loaded(w: &mut World, s: &mut Services<'_>, x0: i32, z0: i32, x1: i32, z1: i32) {
    let wide = w.picture.widescreen.on();
    let World { map, files, data, .. } = w;
    let super::Map { chunks: c, objects, .. } = map;
    let items = &mut objects.items;
    c.camera_x = x1;
    c.camera_z = z1;
    if c.global.entry == Entry::None {
        c.global.entry = ask::<Models>(files, s.loads, &models_record(data, c.global.file));
    }
    load_chunks(c, files, data, s.loads, x0, z0, x1, z1);
    if c.global.entry.state(files) >= READ && c.global.library.is_none() {
        let models = take::<Models>(s.loads, c.global.entry, "the global model library").unwrap_or_default();
        c.global.library = Some(Library::new(c.global.name(data), models));
    }
    if items.entry.state(files) >= READ && items.library.is_none() {
        let models = take::<Models>(s.loads, items.entry, "the items' model library").unwrap_or_default();
        items.library = Some(Library::new(items.name.clone(), models));
    }
    for i in 0..c.active.len() {
        if c.active[i].entry.state(files) >= READ && c.active[i].kept.is_none() {
            set_up(c, i, data, s.loads);
        }
    }
    update_pictures(c, items, files, s.loads);
    glows::update(&mut c.glows, files, s.loads);
    keep_drawn(c, files, data, s.loads);
    // (The surfaces carried on past their end, of the chunks around: a hole mended always, a piece for the wide
    // picture's sides with Widescreen on alone.)
    let Chunks { active, drawn, carried, .. } = c;
    let around = active.iter().filter_map(|a| a.kept.as_ref()).map(|k| k.name.as_str()).chain(drawn.iter().filter(|d| d.groups.is_some()).map(|d| d.name.as_str()));
    super::carried::keep(carried, around, s.loads, wide);
}

/// The chunks read for the drawing alone kept (decision FARTHER): outdoors, each chunk of the map's grid in the 3 x 3
/// around the camera's point's chunk that no active chunk holds is read (`Loads::request_drawn`: never the file queue,
/// never waited for), its groups kept once in; one no longer wanted is dropped (one still being read, once it is in).
/// Indoors none: only the camera's chunk is drawn there, the game's own.
fn keep_drawn(c: &mut Chunks, files: &Queue, data: &GameData, loads: &mut Loads) {
    // Wanted: outdoors, in the 3 x 3, in the grid, and no active chunk there drawn (one being read is drawn from here
    // until it is).
    let wanted = |c: &Chunks, x: i32, z: i32| -> Option<i32> {
        let held = (0..c.active.len()).any(|i| c.active[i].x == x && c.active[i].z == z && drawable(c, files, i));
        if !c.exterior || (x - c.camera_chunk_x).abs() > 1 || (z - c.camera_chunk_z).abs() > 1 || held {
            return None;
        }
        c.grid.get(&(x, z)).copied()
    };
    // Those in: their groups taken (or let go when no longer wanted).
    for i in 0..c.drawn.len() {
        let d = &c.drawn[i];
        let Some(id) = d.load.filter(|&id| loads.is_done(id)) else { continue };
        let keep = wanted(c, d.x, d.z) == Some(d.file);
        let d = &mut c.drawn[i];
        d.load = None;
        if keep {
            d.groups = loads.take::<Chunk>(id).map(|chunk| Arc::new(chunk.groups));
        } else {
            loads.let_go(id);
        }
    }
    let kept: Vec<Drawn> = std::mem::take(&mut c.drawn).into_iter().filter(|d| d.load.is_some() || wanted(c, d.x, d.z) == Some(d.file)).collect();
    c.drawn = kept;
    if !c.exterior {
        return;
    }
    for dz in -1..=1 {
        for dx in -1..=1 {
            let (x, z) = (c.camera_chunk_x.wrapping_add(dx), c.camera_chunk_z.wrapping_add(dz));
            let Some(file) = wanted(c, x, z) else { continue };
            // (Not read twice: one the game reads already is its own.)
            if is_active(c, x, z) || c.drawn.iter().any(|d| d.x == x && d.z == z && d.file == file) {
                continue;
            }
            let name = usize::try_from(file).ok().and_then(|f| data.files.get(f)).map_or_else(String::new, |f| f.name.clone());
            let load = Some(loads.request_drawn::<Chunk>(&chunk_record(data, file)));
            c.drawn.push(Drawn { x, z, file, load, name, groups: None });
        }
    }
}

/// Sets up active chunk `i` once read: its data kept, its own library apart, each instance's model found in its own
/// library or the global one.
fn set_up(c: &mut Chunks, i: usize, data: &GameData, loads: &mut Loads) {
    let a = &c.active[i];
    let name = usize::try_from(a.file).ok().and_then(|f| data.files.get(f)).map_or_else(String::new, |f| f.name.clone());
    let mut chunk = take::<Chunk>(loads, a.entry, &format!("chunk {name}")).unwrap_or_default();
    let own = std::mem::take(&mut chunk.library);
    let global = c.global.library.as_ref().map(|l| &l.models);
    let uses = chunk
        .models
        .iter()
        .map(|m| {
            if m.global {
                global.and_then(|g| g.models.iter().position(|x| x.name == m.name)).map(Use::Global)
            } else {
                own.models.iter().position(|x| x.name == m.name).map(Use::Own)
            }
        })
        .collect();
    c.active[i].kept = Some(Kept { library: Library::new(name.clone(), own), name, chunk, uses });
}

/// The picture index read once; each library's pictures (the global one's, the items', the active chunks') asked for
/// once the index is in; each picture taken once in; a library's meshes made (named for the engine) once each of its
/// pictures is in.
fn update_pictures(c: &mut Chunks, items: &mut ItemModels, files: &mut Queue, loads: &mut Loads) {
    let Chunks { global, active, index_entry, index, pictures, .. } = c;
    if *index_entry == Entry::None {
        *index_entry = ask::<Pictures3d>(files, loads, &format!("pictures3d/{}", pictures3d::INDEX));
    }
    if index.is_none() && index_entry.state(files) >= READ {
        *index = Some(Arc::new(take::<Pictures3d>(loads, *index_entry, "the picture index").unwrap_or_default()));
    }
    let Some(index) = index.as_ref() else { return };
    let mut libraries: Vec<&mut Library> = global.library.iter_mut().chain(items.library.iter_mut()).collect();
    libraries.extend(active.iter_mut().filter_map(|a| a.kept.as_mut().map(|k| &mut k.library)));
    for lib in &mut libraries {
        if lib.pictures.is_none() {
            let names = picture_names(&lib.models, index);
            for name in &names {
                if !pictures.contains_key(name) {
                    let entry = ask::<engine::assets::Picture>(files, loads, &format!("pictures3d/{name}"));
                    pictures.insert(name.clone(), Picture::Asked(entry));
                }
            }
            lib.pictures = Some(names);
        }
    }
    for (name, picture) in pictures.iter_mut() {
        if let Picture::Asked(entry) = *picture
            && entry.state(files) >= READ
        {
            let made = take::<engine::assets::Picture>(loads, entry, &format!("picture {name}"));
            *picture = if made.as_ref().is_some_and(pictures3d::is_in) { Picture::In } else { Picture::Missing };
        }
    }
    for lib in libraries {
        let Some(names) = &lib.pictures else { continue };
        if lib.made || names.iter().any(|n| matches!(pictures.get(n), Some(Picture::Asked(_)) | None)) {
            continue;
        }
        lib.made = true;
    }
}

/// The pictures a library's materials are drawn with, each once, whole (a picture's colour rows are its layers), in
/// the order of the library's materials: the game's walk over a library's materials when it reads their pictures, one
/// read per picture file (translation gfx/material.rs:248-261).
pub(super) fn picture_names(models: &Models, index: &Pictures3d) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for material in &models.materials {
        if let Some(name) = meshes::material_picture(material, index, 0)
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

/// The distance from (`x`, `z`) (1/4096 metre) to chunk (`cx`, `cz`); outdoors a metre less, at least 0.
fn padded_distance(x: i32, z: i32, cx: i32, cz: i32, exterior: bool) -> i32 {
    let distance = distance_to_chunk(x >> 4, z >> 4, cx, cz);
    if exterior { distance.wrapping_sub(METRE).max(0) } else { distance }
}

/// The distance from (`x`, `z`) (1/256 metre) to the edge of chunk (`cx`, `cz`), 0 inside it.
fn distance_to_chunk(x: i32, z: i32, cx: i32, cz: i32) -> i32 {
    let outside = |v: i32, min: i32| {
        let max = min.wrapping_add(CHUNK);
        if v < min {
            min.wrapping_sub(v)
        } else if max <= v {
            v.wrapping_sub(max)
        } else {
            0
        }
    };
    let dx = outside(x, cx.wrapping_mul(CHUNK));
    let dz = outside(z, cz.wrapping_mul(CHUNK));
    length(dx, 0, dz)
}

/// Reads the chunks needed: measures the active ones, releases the materials of those away from both points and loads
/// those near one, then for the chunks around Harry's point (all nine outdoors, his own indoors) that are in the grid,
/// near and not active, reads each into the chunk best replaced. The last read's request number (None: none).
#[allow(clippy::too_many_arguments)]
fn load_chunks(
    c: &mut Chunks,
    files: &mut Queue,
    data: &GameData,
    loads: &mut Loads,
    x0: i32,
    z0: i32,
    x1: i32,
    z1: i32,
) -> Option<u32> {
    let mut last = None;
    let (cx0, cz0) = (chunk_of(x0 >> 4), chunk_of(z0 >> 4));
    c.camera_chunk_x = chunk_of(x1 >> 4);
    c.camera_chunk_z = chunk_of(z1 >> 4);
    measure_chunks(c, files, x0, z0, x1, z1);
    apply_chunk_materials(c, files);
    for dz in -1..=1 {
        for dx in -1..=1 {
            if !c.exterior && (dx != 0 || dz != 0) {
                continue;
            }
            let (x, z) = (cx0.wrapping_add(dx), cz0.wrapping_add(dz));
            let file = c.grid.get(&(x, z)).copied().unwrap_or(-1);
            if file == -1 || padded_distance(x0, z0, x, z, c.exterior) > 0 || is_active(c, x, z) {
                continue;
            }
            // The game always finds one here: a chunk at distance 0 from Harry's point is never taken, and at most
            // the chunks it lies in or beside are.
            let Some(i) = chunk_to_replace(c) else { continue };
            let entry = start_loading(c, i, files, data, loads, file, x, z, x0, z0, x1, z1);
            if let Entry::Asked { number, .. } = entry {
                last = Some(number);
            }
        }
    }
    last
}

/// Measures the active chunks: their distances from both points (none for a chunk without a read), their own 'H'
/// materials, and how many frames running they have been away from both.
fn measure_chunks(c: &mut Chunks, files: &Queue, x0: i32, z0: i32, x1: i32, z1: i32) {
    let exterior = c.exterior;
    for a in &mut c.active {
        if a.entry == Entry::None {
            a.distance_0 = i32::MAX;
            a.distance_1 = i32::MAX;
        } else {
            measure_chunk(a, x0, z0, x1, z1, exterior);
        }
        a.h_materials = match &a.kept {
            Some(k) if a.entry.state(files) >= READ => k.library.h_materials(),
            _ => 0,
        };
        if a.away() {
            a.frames_away = a.frames_away.wrapping_add(1);
        } else {
            a.frames_away = 0;
        }
    }
}

/// A chunk's distances from the two points.
fn measure_chunk(a: &mut Active, x0: i32, z0: i32, x1: i32, z1: i32, exterior: bool) {
    a.distance_0 = padded_distance(x0, z0, a.x, a.z, exterior);
    a.distance_1 = padded_distance(x1, z1, a.x, a.z, exterior);
}

/// Releases the materials of the set-up active chunks away from both points, then loads (again) those of the ones
/// near either.
fn apply_chunk_materials(c: &mut Chunks, files: &Queue) {
    for a in &mut c.active {
        if a.entry.state(files) >= READ
            && a.away()
            && let Some(k) = &mut a.kept
        {
            k.library.held = false;
        }
    }
    for a in &mut c.active {
        if a.entry.state(files) >= READ
            && !a.away()
            && let Some(k) = &mut a.kept
        {
            k.library.held = true;
        }
    }
}

/// Whether an active chunk with a read is chunk (`x`, `z`).
fn is_active(c: &Chunks, x: i32, z: i32) -> bool {
    c.active.iter().any(|a| a.entry != Entry::None && a.x == x && a.z == z)
}

/// The active chunk a new one is read into. Indoors: the first without a read, else the one away longest. Outdoors:
/// one without a read if none has 'H' materials, else the one with the most 'H' materials, the farthest from Harry
/// among equals (one at distance 0 is never taken). None if none qualifies.
fn chunk_to_replace(c: &Chunks) -> Option<usize> {
    let mut best = None;
    let (mut longest_away, mut most_materials, mut farthest) = (0u32, 0usize, 0i32);
    for (i, a) in c.active.iter().enumerate() {
        if !c.exterior {
            if a.entry == Entry::None {
                best = Some(i);
                break;
            }
            if longest_away < a.frames_away as u32 {
                longest_away = a.frames_away as u32;
                best = Some(i);
            }
        } else {
            let candidate = if a.entry == Entry::None {
                if most_materials == 0 { Some((0, i32::MAX)) } else { None }
            } else if a.distance_0 != 0 {
                Some((a.h_materials, a.distance_0))
            } else {
                None
            };
            if let Some((materials, distance)) = candidate
                && (most_materials < materials || (materials == most_materials && farthest < distance))
            {
                farthest = distance;
                best = Some(i);
                most_materials = materials;
            }
        }
    }
    best
}

/// Starts reading chunk file `file` into active chunk `i` as chunk (`x`, `z`) (its data there before dropped), and
/// measures it. The read.
#[allow(clippy::too_many_arguments)]
fn start_loading(
    c: &mut Chunks,
    i: usize,
    files: &mut Queue,
    data: &GameData,
    loads: &mut Loads,
    file: i32,
    x: i32,
    z: i32,
    x0: i32,
    z0: i32,
    x1: i32,
    z1: i32,
) -> Entry {
    let exterior = c.exterior;
    let a = &mut c.active[i];
    a.drop_kept();
    a.x = x;
    a.z = z;
    a.file = file;
    a.entry = ask::<Chunk>(files, loads, &chunk_record(data, file));
    measure_chunk(a, x0, z0, x1, z1, exterior);
    a.entry
}

/// Whether the models needed are in: the global library not being read or not ready, and every active chunk near a
/// point ready (or without a read).
fn models_loaded(c: &Chunks, files: &Queue) -> bool {
    if matches!(global_state(c, files), Readiness::Loading | Readiness::NotReady) {
        return false;
    }
    (0..c.active.len()).all(|i| matches!(chunk_state(c, files, i), Readiness::Nothing | Readiness::Ready) || c.active[i].away())
}

/// Whether a chunk near a point, not ready yet, in the camera's chunk (or outdoors), is within 4.5 metres of the
/// camera's point: the drawing waits for it.
pub(super) fn chunk_needed_now(c: &Chunks, files: &Queue) -> bool {
    (0..c.active.len()).any(|i| {
        let a = &c.active[i];
        let state = chunk_state(c, files, i);
        state != Readiness::Nothing
            && state != Readiness::Ready
            && !a.away()
            && in_camera_chunk(c, a)
            && distance_to_chunk(c.camera_x >> 4, c.camera_z >> 4, a.x, a.z) <= NEEDED_NOW
    })
}

/// Whether a chunk is the camera's chunk (outdoors every chunk counts).
fn in_camera_chunk(c: &Chunks, a: &Active) -> bool {
    (c.camera_chunk_x == a.x && c.camera_chunk_z == a.z) || c.exterior
}

/// Whether the chunk at (`x`, `z`) (1/4096 metre) is near the camera's point: outdoors within 4.5 metres of it,
/// indoors the camera's chunk (Version 1 the same: reference/v1/native/src/world/chunks.rs:928-939). A demo asks it
/// of the place an enemy would appear at.
pub fn near_camera(w: &World, x: i32, z: i32) -> bool {
    let c = &w.map.chunks;
    let (cx, cz) = (chunk_of(x >> 4), chunk_of(z >> 4));
    if c.exterior {
        return distance_to_chunk(c.camera_x >> 4, c.camera_z >> 4, cx, cz) <= NEEDED_NOW;
    }
    cx == c.camera_chunk_x && cz == c.camera_chunk_z
}

/// Drops the map's world for a fresh entry: a small room's whole state (its global library, chunks and pictures),
/// else the chunks and the pictures no library uses.
pub fn reset_map(w: &mut World, _s: &mut Services<'_>) {
    let c = &mut w.map.chunks;
    if small_interior(c.flags) {
        c.global = Global::default();
        let count = c.active.len();
        clear_chunks(c, count);
    } else {
        let count = c.active.len();
        clear_chunks(c, count);
    }
    clear_unused_pictures(&mut w.map.chunks, &w.map.objects.items);
}

/// The pictures no kept library (the items' included) is drawn with, let go (asked again when a library needs them).
fn clear_unused_pictures(c: &mut Chunks, items: &ItemModels) {
    let mut used: Vec<&String> = c.global.library.iter().chain(&items.library).filter_map(|l| l.pictures.as_ref()).flatten().collect();
    used.extend(c.active.iter().filter_map(|a| a.kept.as_ref()?.library.pictures.as_ref()).flatten());
    let unused: Vec<String> = c.pictures.keys().filter(|n| !used.contains(n)).cloned().collect();
    for name in unused {
        c.pictures.remove(&name);
    }
}

/// A room shown this step: its chunk's grid place, the active chunk it is (its place among them; none: a chunk read for
/// the drawing alone, decision FARTHER), and its groups shown (the game's group numbers).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ShownRoom {
    pub(super) x: i32,
    pub(super) z: i32,
    pub(super) slot: Option<usize>,
    pub(super) groups: Vec<u16>,
    /// The groups whose lamp glows are handed: those the areas show, or all shown where everything is seen (decision
    /// REACH: a glow, lit by itself, is not drawn farther in the dark than the areas reach).
    pub(super) glowing: Vec<u16>,
}

/// Whether active chunk `i` can be drawn: read, set up and its meshes made (decision FARTHER: one away from both
/// points, its materials let go by the game's rule, is drawn too; nothing of it is let go on the card).
fn drawable(c: &Chunks, files: &Queue, i: usize) -> bool {
    let a = &c.active[i];
    a.entry.state(files) >= READ && a.kept.as_ref().is_some_and(|k| k.library.made)
}

/// The rooms shown this step, once the global library is set up or there is none: the active chunks that can be drawn
/// (all outdoors, the camera's indoors), each with the groups whose areas, grown by `FARTHER`, hold the camera's point,
/// and those the step's light lets be seen (`seen`, decision REACH); then, outdoors, the chunks read for the drawing
/// alone at places no active chunk drawn holds, each with any group shown (decision FARTHER).
pub(super) fn shown_chunks(c: &Chunks, files: &Queue, seen: LightReach) -> Vec<ShownRoom> {
    let state = c.global.entry.state(files);
    if state == READING || !(state == NO_ENTRY || (state == READ && c.global.library.is_some())) {
        return Vec::new();
    }
    let mut rooms: Vec<ShownRoom> = (0..c.active.len())
        .filter(|&i| drawable(c, files, i) && in_camera_chunk(c, &c.active[i]))
        .filter_map(|slot| {
            let a = &c.active[slot];
            // (A chunk with no cells is not drawn, as the game's own cell lookup finds none.)
            let kept = a.kept.as_ref().filter(|k| !k.chunk.cells.is_empty())?;
            let (groups, glowing) = shown_groups(&kept.chunk.groups, a.x, a.z, c.camera_x, c.camera_z, seen);
            // (One away from both points, not ready by the game's rule, is handed only with a group shown.)
            let ready = chunk_state(c, files, slot) >= Readiness::Ready;
            (ready || !groups.is_empty()).then_some(ShownRoom { x: a.x, z: a.z, slot: Some(slot), groups, glowing })
        })
        .collect();
    if c.exterior {
        for d in &c.drawn {
            let Some(groups) = &d.groups else { continue };
            if rooms.iter().any(|r| r.x == d.x && r.z == d.z) {
                continue;
            }
            let (groups, glowing) = shown_groups(groups, d.x, d.z, c.camera_x, c.camera_z, seen);
            if !groups.is_empty() {
                rooms.push(ShownRoom { x: d.x, z: d.z, slot: None, groups, glowing });
            }
        }
    }
    rooms
}

/// The groups of the chunk at grid place (`cx`, `cz`) shown from (`x`, `z`) (1/4096 metre): those with the point inside
/// one of their areas grown by `FARTHER` (decision FARTHER), and those the step's light lets be seen (`seen_by_light`,
/// decision REACH); and of them the ones whose glows are handed (`ShownRoom::glowing`). (The game's cells list, for
/// each 8 m cell, exactly the groups whose areas reach into it: a filter of the same areas, which the grown areas reach
/// past.)
fn shown_groups(groups: &[Group], cx: i32, cz: i32, x: i32, z: i32, seen: LightReach) -> (Vec<u16>, Vec<u16>) {
    let (left, near) = (cx.wrapping_mul(CHUNK), cz.wrapping_mul(CHUNK));
    let (px, pz) = ((x >> 4).wrapping_sub(left), (z >> 4).wrapping_sub(near));
    let by_areas: Vec<u16> = (0..groups.len()).filter(|&g| in_area(&groups[g], px, pz)).map(|g| g as u16).collect();
    if seen == LightReach::Areas {
        return (by_areas.clone(), by_areas);
    }
    let shown: Vec<u16> = (0..groups.len())
        .filter(|&g| by_areas.contains(&(g as u16)) || seen_by_light(groups[g].min_x, groups[g].max_x, groups[g].min_z, groups[g].max_z, left, near, seen))
        .map(|g| g as u16)
        .collect();
    let glowing = if seen == LightReach::Everywhere { shown.clone() } else { by_areas };
    (shown, glowing)
}

/// Whether the box on the ground from (`min_x`, `min_z`) to (`max_x`, `max_z`) in the chunk whose corner is at
/// (`left`, `near`) (all 1/256 metre) is seen by the step's light (decision REACH): everywhere, or any of it within the
/// light's reach of the light on the ground (the game's own box of a group, the one its box cull tested).
fn seen_by_light(min_x: i16, max_x: i16, min_z: i16, max_z: i16, left: i32, near: i32, seen: LightReach) -> bool {
    match seen {
        LightReach::Areas => false,
        LightReach::Everywhere => true,
        LightReach::Within { x, z, reach } => {
            // (How far the light is outside the box along one axis: none when within its sides.)
            let gap = |at: i32, corner: i32, min: i16, max: i16| {
                let (low, high) = (corner.wrapping_add(min as i32), corner.wrapping_add(max as i32));
                i64::from(low.wrapping_sub(at).max(at.wrapping_sub(high)).max(0))
            };
            let (gx, gz) = (gap(x, left, min_x, max_x), gap(z, near, min_z, max_z));
            gx * gx + gz * gz <= i64::from(reach) * i64::from(reach)
        }
    }
}

/// The groups of the chunk at grid place (`x`, `z`), from the active chunk at place `slot` or the chunk read there for
/// the drawing alone, with the chunk's name.
fn room_groups<'a>(c: &'a Chunks, room: &ShownRoom) -> Option<(&'a str, &'a [Group])> {
    match room.slot {
        Some(slot) => {
            let a = c.active.get(slot).filter(|a| a.x == room.x && a.z == room.z)?;
            let kept = a.kept.as_ref()?;
            Some((&kept.name, &kept.chunk.groups))
        }
        None => {
            let d = c.drawn.iter().find(|d| d.x == room.x && d.z == room.z && d.groups.is_some())?;
            Some((&d.name, d.groups.as_deref()?))
        }
    }
}

impl Chunks {
    /// Whether the map kind is outdoors.
    pub fn exterior(&self) -> bool {
        self.exterior
    }

    /// Whether a thing lying at (`x`, `z`) (1/4096 metre) is within the farther drawing's reach (decision FARTHER):
    /// outdoors, the camera's point inside the 8 m street piece it lies on grown as a piece's area is (8 m, and
    /// `FARTHER`), or that piece seen by the step's light (`seen`, decision REACH), so it is drawn while the ground
    /// under it is. Indoors never.
    pub fn within_farther_reach(&self, x: i32, z: i32, seen: LightReach) -> bool {
        if !self.exterior {
            return false;
        }
        let margin = DRAW_CELL + FARTHER;
        let piece = |thing: i32| (thing >> 4).div_euclid(DRAW_CELL).wrapping_mul(DRAW_CELL);
        let near = |thing: i32, point: i32| {
            let p = point >> 4;
            piece(thing).wrapping_sub(margin) < p && p < piece(thing).wrapping_add(DRAW_CELL + margin)
        };
        (near(x, self.camera_x) && near(z, self.camera_z))
            || seen_by_light(0, DRAW_CELL as i16, 0, DRAW_CELL as i16, piece(x), piece(z), seen)
    }
}

/// Where the chunk at grid place (`x`, `z`) stands in the world (its mesh placed whole there, unturned).
pub fn chunk_world(x: i32, z: i32) -> engine::scene::Transform {
    engine::scene::Transform::from_256ths([[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]], [x.wrapping_mul(CHUNK), 0, z.wrapping_mul(CHUNK)])
}

/// The rooms shown handed over, each a chunk whole at its place (map/meshes.rs) with its groups shown, and the glows of
/// kinds 0 and 1 of each group shown (drawn as the glows' tables' kinds 1 and 2).
pub(super) fn hand_over(w: &World, rooms: &[ShownRoom], scene: &mut engine::scene::Frame) {
    let c = &w.map.chunks;
    // (A surface carried on is handed only into a picture wider than the game's screen, with Widescreen on.)
    let wide = w.picture.widescreen.on() && w.drawn_columns() > w.view.screen.width as i32;
    for room in rooms {
        let Some((name, groups)) = room_groups(c, room) else { continue };
        let (left, near) = (room.x.wrapping_mul(CHUNK), room.z.wrapping_mul(CHUNK));
        let world = chunk_world(room.x, room.z);
        scene.hand_room(engine::scene::Room {
            id: meshes::room_id(room.x, room.z),
            mesh: meshes::room_mesh(name),
            world,
            groups: room.groups.clone(),
        });
        super::carried::hand_over(&c.carried, name, room.x, room.z, &room.groups, wide, scene);
        for &g in &room.glowing {
            let Some(group) = groups.get(g as usize) else { continue };
            for (n, glow) in group.glows.iter().enumerate() {
                if glow.kind == 0 || glow.kind == 1 {
                    let point = [
                        (glow.x as i32).wrapping_add(left) << 4,
                        (glow.y as i32) << 4,
                        (glow.z as i32).wrapping_add(near) << 4,
                    ];
                    let id = |quad| meshes::glow_id(room.x, room.z, g as usize, n, quad);
                    glows::hand_over(scene, &c.glows, &w.data.tables3d.glows, glow.kind as usize + 1, point, &w.light, &w.view, &id);
                }
            }
        }
    }
}

/// The cell of chunk (`cx`, `cz`) the point (`x`, `z`) (1/4096 metre) is in, the nearest one when outside: its place
/// in the chunk's cells (z * 5 + x).
#[cfg(test)]
fn cell_index(cx: i32, cz: i32, x: i32, z: i32) -> usize {
    let cell = |v: i32| (if v >= 0 { v / DRAW_CELL } else { v.wrapping_sub(DRAW_CELL - 1) / DRAW_CELL }).clamp(0, CELLS - 1);
    let (left, near) = (cx.wrapping_mul(CHUNK), cz.wrapping_mul(CHUNK));
    (cell((z >> 4).wrapping_sub(near)) * CELLS + cell((x >> 4).wrapping_sub(left))) as usize
}

/// Whether the point (`x`, `z`) in its chunk (1/256 metre) is inside one of `group`'s areas grown by `FARTHER`.
fn in_area(group: &Group, x: i32, z: i32) -> bool {
    group.areas.iter().any(|area| {
        (area.min_x as i32 - FARTHER) < x && x < (area.max_x as i32 + FARTHER) && (area.min_z as i32 - FARTHER) < z && z < (area.max_z as i32 + FARTHER)
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::data::FileInfo;
    use crate::records::chunks::{Area, Cell, Collision, Instance, ModelUse, Numbers};
    use crate::records::maps::MapKind;
    use crate::maths::Transform;
    use crate::records::models::{Corner, Material, Mesh, Model, Normal, Primitive};

    const IDENTITY: maths::Matrix = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];

    /// The game's sine table as it is shaped.
    fn sine() -> Vec<i16> {
        (0..4096).map(|i| ((i as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i16).collect()
    }

    /// The map kinds THR (the town, outdoors, no global library in these tests) and SC (indoors, two chunks), and chunk
    /// files THR0000, THRFF03, THR0001, THR0100 and SC0000 (files 0 to 4).
    fn data() -> GameData {
        let file = |name: &str| FileInfo { folder: "BG".into(), name: name.into(), kind: "IPD".into(), size: 0 };
        let mut d = GameData { sine: sine(), ..GameData::default() };
        d.files = ["THR0000", "THRFF03", "THR0001", "THR0100", "SC0000"].map(file).to_vec();
        d.maps.kinds = vec![
            MapKind { chunk_models_file: -1, tag: "THR".into(), flags: 0, ..MapKind::default() },
            MapKind { chunk_models_file: -1, tag: "SC".into(), flags: 6, ..MapKind::default() },
        ];
        d
    }

    fn with_services<R>(data: &Path, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = Loads::new(data);
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut scene = engine::scene::Frame::default();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut s = Services {
            pace: &mut pace,
            loads: &mut loads,
            canvas: &mut canvas,
            textures: &mut textures,
            scene: &mut scene,
            mixer: None,
            settings: &mut settings,
            saves: &mut saves,
        };
        f(&mut s)
    }

    /// What the map hands over this step.
    fn handed(w: &World) -> engine::scene::Frame {
        with_services(Path::new("/nonexistent"), |s| {
            crate::map::hand_over_view(w, s);
            crate::map::hand_over_world(w, s);
            s.scene.clone()
        })
    }

    /// An active chunk read and set up at grid place (`x`, `z`), its library holding the model `model`.
    fn kept(name: &str, x: i32, z: i32, collision_x: i32) -> Active {
        let chunk = Chunk { file_x: x as i8, file_z: z as i8, collision: Collision { x: collision_x, ..Collision::default() }, ..Chunk::default() };
        let library = Library::new(name.into(), Models::default());
        Active { entry: Entry::Read, x, z, kept: Some(Kept { name: name.into(), chunk, library, uses: Vec::new() }), ..Active::default() }
    }

    /// Harry's point: pushed ahead along his heading by his speed (at 3.91 m/s and more 5.5 m), pinned at z 200 m on the
    /// town's main street; the camera's point without fog a metre ahead along Harry's rotation y.
    #[test]
    fn points_ahead_of_harry() {
        let mut w = World::new(Arc::new(data()));
        w.map.chunks.kind = Some(TOWN);
        w.harry.position = [q(10), 0, q(100)];
        // Half the speed of the farthest push, heading along +x (a quarter turn): 22528 x 8007 / 16015 = 11263 ahead.
        w.harry.move_speed = AHEAD_SPEED / 2;
        w.harry.heading = 1024;
        // Rotation y half a turn: the camera's point a metre toward -z.
        w.harry.rotation = [0, 2048, 0];
        assert_eq!(points(&w), (q(10) + 11263, q(100), q(10), q(100) - 4096));
        // Faster than 3.91 m/s: 5.5 m; backward (negative speed): no push.
        w.harry.move_speed = 3 * AHEAD_SPEED;
        assert_eq!(points(&w).0, q(10) + AHEAD);
        w.harry.move_speed = -AHEAD_SPEED;
        assert_eq!(points(&w).0, q(10));
        // On the main street (x within 40 m, z 200 to 240 m) z stays at 200 m, ahead or not.
        w.harry.position = [q(-40), 0, q(240)];
        w.harry.move_speed = AHEAD_SPEED;
        w.harry.heading = 0;
        assert_eq!(points(&w).1, q(200));
        w.harry.position = [q(-41), 0, q(240)];
        assert_eq!(points(&w).1, q(240) + AHEAD);
        // Another map kind: no pin.
        w.map.chunks.kind = Some(1);
        w.harry.position = [0, 0, q(220)];
        assert_eq!(points(&w).1, q(220) + AHEAD);
    }

    const fn q(metres: i32) -> i32 {
        metres * 4096
    }

    /// With fog: the camera's point from its world system (its move times 16), 9 m times the cosine of its pitch ahead
    /// along its heading, each axis held within 6 m; more than 16 m from Harry, 14 m from him along that heading. In a
    /// small room both points stay in Harry's 2.5-metre cell, the camera's own place.
    #[test]
    fn camera_point_with_fog() {
        let mut w = World::new(Arc::new(data()));
        w.light.fog.on = true;
        // Looking along +z, level: 9 m ahead held to 6 m.
        w.view.camera_world = Transform { rotation: IDENTITY, translation: [256, 0, 512] };
        let (_, _, cx, cz) = points(&w);
        assert_eq!((cx, cz), (4096, 8192 + NEAR));
        // Turned a quarter about Y (heading along +x) and pitched down 45 degrees: 9 m x cos 512 = 26065, along x held
        // at 6 m; z unchanged (cos 1024 = 0).
        let (s, c) = (2896, 2896);
        let pitch_down = [[4096, 0, 0], [0, c, s], [0, -s, c]];
        let quarter_y = [[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]];
        let rotation = crate::maths::mul(&quarter_y, &pitch_down);
        w.view.camera_world = Transform { rotation, translation: [0, 0, 0] };
        let angles = maths::to_angles_yxz(&rotation);
        assert_eq!(angles[1], 1024);
        let reach = maths::cos(&w.data, angles[0]).wrapping_mul(9 * 4096) >> 12;
        assert!(reach > NEAR, "{reach}");
        let (_, _, cx, cz) = points(&w);
        assert_eq!((cx, cz), (NEAR, 0));
        // The camera 20 m from Harry: 14 m from him along the camera's heading.
        w.view.camera_world = Transform { rotation: IDENTITY, translation: [0, 0, q(20) >> 4] };
        let (_, _, cx, cz) = points(&w);
        assert_eq!((cx, cz), (0, FAR));
        // A small room: no reach, both points in Harry's cell (x 0..2.5 m, z 0..2.5 m), held one inside its edges.
        w.map.chunks.flags = 6;
        w.harry.position = [4096, 0, 4096];
        w.harry.move_speed = AHEAD_SPEED;
        let (x, z, cx, cz) = points(&w);
        assert_eq!((x, z), (4096, ROOM_CELL - 1));
        // The camera far from Harry: 14 m ahead of him, then held in his cell.
        assert_eq!((cx, cz), (4096, ROOM_CELL - 1));
    }

    /// The town keeps four chunks active, the school two (the map kind's own number); a new tag or count makes the grid
    /// from the chunk files' names.
    #[test]
    fn active_chunks_by_map_kind() {
        assert_eq!(active_chunk_count(0), Some(4));
        assert_eq!(active_chunk_count(1), Some(2));
        assert_eq!(active_chunk_count(9), Some(2));
        assert_eq!(active_chunk_count(15), Some(4));
        assert_eq!(active_chunk_count(16), None);
        let mut w = World::new(Arc::new(data()));
        with_services(Path::new("/nonexistent"), |s| {
            set_map(&mut w, s, 0);
            let c = &w.map.chunks;
            assert_eq!((c.active.len(), c.exterior, c.tag.as_str()), (4, true, "THR"));
            assert_eq!(c.grid.get(&(-1, 3)), Some(&1));
            assert_eq!(c.grid.get(&(1, 0)), Some(&3));
            assert_eq!(c.grid.len(), 4);
            set_map(&mut w, s, 1);
            let c = &w.map.chunks;
            assert_eq!((c.active.len(), c.exterior), (2, false));
            assert_eq!(c.grid.keys().collect::<Vec<_>>(), vec![&(0, 0)]);
            // The ground swap: a file put in the grid, and taken out.
            set_grid_file(&mut w, s, 2, -7, 6);
            assert_eq!(w.map.chunks.grid.get(&(-7, 6)), Some(&2));
            set_grid_file(&mut w, s, -1, -7, 6);
            assert_eq!(w.map.chunks.grid.get(&(-7, 6)), None);
        });
    }

    /// The chunk a new one replaces. Outdoors: the most 'H' materials, the farthest from Harry among equals, never one
    /// at distance 0, one without a read only while none has 'H' materials. Indoors: the first without a read, else
    /// the one away longest.
    #[test]
    fn chunk_replaced_by_h_materials() {
        let mut c = Chunks::default();
        let read = |h: usize, d: i32| Active { entry: Entry::Read, h_materials: h, distance_0: d, ..Active::default() };
        c.active = vec![read(1, 500), read(2, 100), read(2, 300), read(5, 0)];
        assert_eq!(chunk_to_replace(&c), Some(2));
        c.active[3].distance_0 = 1;
        assert_eq!(chunk_to_replace(&c), Some(3));
        c.active = vec![Active::default(), read(0, 100), read(0, 0), Active::default()];
        assert_eq!(chunk_to_replace(&c), Some(0));
        c.active = vec![read(1, 100), Active::default()];
        assert_eq!(chunk_to_replace(&c), Some(0));
        c.active = vec![read(0, 0), read(0, 0)];
        assert_eq!(chunk_to_replace(&c), None);
        c.exterior = false;
        let away = |n: i32| Active { entry: Entry::Read, frames_away: n, ..Active::default() };
        c.active = vec![away(3), away(9), away(4)];
        assert_eq!(chunk_to_replace(&c), Some(1));
        c.active = vec![away(3), Active::default(), away(9)];
        assert_eq!(chunk_to_replace(&c), Some(1));
        // The 'H' materials counted from the chunk's own library's names.
        let mut lib = Library::new(String::new(), Models::default());
        let names = ["THR0001F", "THR0002H", "THRAB_H", "H0001F"];
        Arc::make_mut(&mut lib.models).materials = names.iter().map(|n| Material { name: (*n).into() }).collect();
        assert_eq!(lib.h_materials(), 2);
        let mut c = Chunks::default();
        c.active = vec![Active { entry: Entry::Read, ..kept("THR0000", 0, 0, 0) }];
        c.active[0].kept.as_mut().unwrap().library = lib;
        measure_chunks(&mut c, &Queue::default(), q(100), q(100), q(100), q(100));
        assert_eq!(c.active[0].h_materials, 2);
        assert!(c.active[0].away());
        assert_eq!(c.active[0].frames_away, 1);
    }

    /// The cell drawn: the one of the camera's point in its chunk (8 metres a side), the nearest one when outside.
    #[test]
    fn cell_of_the_camera_point() {
        // Chunk (-1, 3): x -40..0 m, z 120..160 m. The point at x -1 m, z 121 m: cell (4, 0).
        assert_eq!(cell_index(-1, 3, q(-1), q(121)), 4);
        // x -39 m, z 159 m: cell (0, 4); x -16 m, z 136 m: cell (3, 2).
        assert_eq!(cell_index(-1, 3, q(-39), q(159)), 20);
        assert_eq!(cell_index(-1, 3, q(-16), q(136)), 2 * 5 + 3);
        // Outside: the nearest cell.
        assert_eq!(cell_index(-1, 3, q(-100), q(500)), 20);
        assert_eq!(cell_index(-1, 3, q(10), q(0)), 4);
    }

    /// While a chunk's record is asked and not in, the chunks are not loaded; the chunk around Harry's point is asked
    /// for at once, into an active chunk.
    #[test]
    fn not_loaded_while_a_chunk_is_asked() {
        let mut w = World::new(Arc::new(data()));
        with_services(Path::new("/nonexistent"), |s| {
            set_map(&mut w, s, 0);
            w.harry.position = [q(-20), 0, q(130)];
            assert!(!chunks_loaded(&mut w, s));
            let asked: Vec<_> = w.map.chunks.active.iter().filter(|a| a.entry != Entry::None).map(|a| (a.x, a.z, a.file)).collect();
            assert_eq!(asked, vec![(-1, 3, 1)]);
            assert!(w.files.length() > 0);
            assert!(!chunks_loaded(&mut w, s));
        });
    }

    /// The set-up active chunks with collision in the map's order, each placed at its grid place; what lies at a point.
    #[test]
    fn placed_and_under() {
        let mut c = Chunks::default();
        c.grid.insert((0, 0), 0);
        c.grid.insert((-1, 3), 1);
        c.grid.insert((5, 5), 2);
        let mut moved = kept("THRFF03", -1, 3, -10240);
        // Its file names place (-2, 3): placed one chunk east of where its collision says.
        moved.kept.as_mut().unwrap().chunk.file_x = -2;
        c.active = vec![Active { entry: Entry::None, ..Active::default() }, moved, kept("THR0000", 0, 0, 0)];
        let placed = c.placed();
        let got: Vec<_> = placed.iter().map(|p| (p.name, p.x, p.z)).collect();
        assert_eq!(got, vec![("THRFF03", 0, 0), ("THR0000", 0, 0)]);
        assert_eq!(c.under(q(-20), q(130)), Under::Chunk(0));
        assert_eq!(c.under(q(1), q(1)), Under::Chunk(1));
        assert_eq!(c.under(q(210), q(210)), Under::NotRead);
        assert_eq!(c.under(q(100), q(100)), Under::NoChunk);
    }

    /// A quad 64 wide facing the camera.
    fn quad() -> Mesh {
        let c = |x, y| Corner { x, y, z: 0 };
        Mesh {
            corners: vec![c(-32, -32), c(32, -32), c(-32, 32), c(32, 32)],
            normals: vec![Normal { x: 0, y: 0, z: -127, corners: 4 }],
            shaded_corners: crate::records::chunks::Numbers(vec![0, 1, 2, 3]),
            primitives: vec![Primitive { corners: [0, 1, 2, 3], shades: [0, 1, 2, 3], material: Some(0), ..Primitive::default() }],
        }
    }

    /// THRFF03's THR5907 (a model of its own library) is found there when the chunk is read, its meshes made once its
    /// pictures are in, and the chunk handed over whole as a room from the camera's point, its group shown; then a chunk
    /// away from both points releases its materials and is not shown. While the chunk (the camera's, the camera's point
    /// in it) is asked and not in it is needed now and no room is shown; once it is in it is not needed (decision
    /// CHUNKWAIT).
    #[test]
    fn own_library_model_drawn() {
        let dir = std::env::temp_dir().join(format!("sh-world-chunks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let library = Models {
            materials: vec![Material { name: "THR5901F".into() }],
            models: vec![
                Model { name: "5906_5_N".into(), meshes: vec![quad()], ..Model::default() },
                Model { name: "THR5907".into(), meshes: vec![quad()], ..Model::default() },
            ],
            draw_order: crate::records::chunks::Numbers(vec![0, 1]),
        };
        // One group seen from all of the chunk, its box 8 m wide around x -20 m, 8 to 16 m in; one instance of
        // THR5907 at x -20 m, 12 m in (1/256 metre in the chunk).
        let group = Group {
            instances: vec![Instance { model: 1, rotation: [4096, 0, 0, 0, 4096, 0, 0, 0, 4096], position: [5120, 0, 3072] }],
            areas: vec![Area { min_x: -1, max_x: 10241, min_z: -1, max_z: 10241 }],
            min_x: 4096,
            max_x: 6144,
            min_z: 2048,
            max_z: 4096,
            ..Group::default()
        };
        let mut chunk = Chunk {
            file_x: -1,
            file_z: 3,
            models: vec![ModelUse { name: "5906_5_N".into(), global: false }, ModelUse { name: "THR5907".into(), global: false }],
            library,
            groups: vec![group],
            cells: vec![Cell { groups: Numbers(vec![0]) }; 25],
            ..Chunk::default()
        };
        engine::named::write_record(&dir, "THRFF03", &mut chunk).unwrap();
        let mut index = Pictures3d { pictures: vec![pictures3d::Entry { name: "THR5901F".into(), material: "THR5901F".into(), rows: 1, palettes: 1 }] };
        engine::named::write_record(&dir, pictures3d::INDEX, &mut index).unwrap();
        let mut picture = engine::assets::Picture { width: 1, height: 1, layers: 1, texels: vec![1, 2, 3, 255] };
        engine::named::write_record(&dir, "THR5901F", &mut picture).unwrap();

        let mut w = World::new(Arc::new(data()));
        with_services(&dir, |s| {
            set_map(&mut w, s, 0);
            // Harry and the camera in the chunk, at x -20 m, 4 m in, looking along +z.
            w.harry.position = [q(-20), 0, q(124)];
            w.view.set_camera(Transform { rotation: IDENTITY, translation: [q(-20) >> 4, 0, q(124) >> 4] });
            assert!(!chunks_loaded(&mut w, s));
            assert!(crate::map::chunk_needed_now(&w));
            // Before the world is drawn this step: nothing handed, no screen effects.
            assert!(!handed(&w).screen_effects);
            // No room shown; the camera handed over, and the world's screen effects with its drawing.
            crate::map::draw_world_chunks(&mut w);
            let scene = handed(&w);
            assert!(scene.rooms.is_empty());
            assert_eq!(scene.camera.world.translation, [-20.0, 0.0, 124.0]);
            assert!(scene.screen_effects);
            let mut frames = 0;
            while !chunks_loaded(&mut w, s) {
                s.loads.settle();
                w.files.update(s.loads, s.textures);
                w.files.new_frame();
                frames += 1;
                assert!(frames < 100_000, "the chunk is not loaded");
            }
            assert!(!crate::map::chunk_needed_now(&w));
            let a = &w.map.chunks.active.iter().find(|a| a.x == -1 && a.z == 3).unwrap().clone();
            let k = a.kept.as_ref().unwrap();
            assert_eq!(k.name, "THRFF03");
            assert_eq!(k.uses, vec![Some(Use::Own(0)), Some(Use::Own(1))]);
            assert_eq!(k.library.pictures.as_deref(), Some(&["THR5901F".to_string()][..]));
            assert!(k.library.made);
            assert_eq!(w.map.chunks.pictures.get("THR5901F"), Some(&Picture::In));
            crate::map::draw_world_chunks(&mut w);
            let world = engine::scene::Transform::from_256ths(IDENTITY, [-CHUNK, 0, 3 * CHUNK]);
            let room = engine::scene::Room { id: meshes::room_id(-1, 3), mesh: "meshes/THRFF03".into(), world, groups: vec![0] };
            assert_eq!(handed(&w).rooms, [room]);
            // Far from both points: its materials released, not ready, and none of its groups reaching the camera's
            // point (decision FARTHER: an away chunk is drawn while a group's grown areas hold it): not shown.
            keep_loaded(&mut w, s, q(300), q(300), q(300), q(300));
            let i = w.map.chunks.active.iter().position(|a| a.x == -1 && a.z == 3).unwrap();
            assert!(!w.map.chunks.is_ready(&w.files, i));
            crate::map::draw_world_chunks(&mut w);
            assert!(handed(&w).rooms.is_empty());
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// THRFF03's three glows (kind 0, in groups 10, 12 and 14, the groups cell (2, 3) names, each holding the camera's
    /// point in its area) are each handed over as the glows' kind 1 with their group: its 12 quads, one decal each, each
    /// with its own id (the camera in that cell, 1 m up, looking along +x toward the lamps).
    #[test]
    fn thrff03_glows_linked() {
        let glow = |x, y, z| crate::records::chunks::Glow { x, y, z, kind: 0 };
        let group = |glows, area: Area, box_: [i16; 4]| Group {
            glows,
            areas: vec![area],
            min_x: box_[0],
            max_x: box_[1],
            min_z: box_[2],
            max_z: box_[3],
            ..Group::default()
        };
        let area = |min_z, max_z| Area { min_x: 4096, max_x: 10239, min_z, max_z };
        let mut groups = vec![Group::default(); 16];
        groups[10] = group(vec![glow(7808, -640, 4992)], area(2048, 8191), [6144, 8191, 4096, 6143]);
        groups[12] = group(vec![glow(7936, -768, 6784)], area(4096, 10239), [6144, 8191, 6144, 8191]);
        groups[14] = group(vec![glow(7680, -589, 9088)], area(6144, 12287), [6144, 8191, 8192, 10239]);
        let mut cells = vec![Cell::default(); 25];
        cells[17] = Cell { groups: Numbers(vec![10, 12, 14]) };
        let chunk = Chunk { file_x: -1, file_z: 3, groups, cells, ..Chunk::default() };
        let mut a = kept("THRFF03", -1, 3, 0);
        a.kept.as_mut().unwrap().chunk = chunk;
        a.kept.as_mut().unwrap().library.made = true;
        let mut data = GameData { sine: sine(), ..GameData::default() };
        let mut tables = crate::records::tables3d::GlowTables::default();
        let quad = |rise, distance, angle, half_width, height| crate::records::tables3d::GlowQuad { rise, distance, angle, half_width, height };
        tables.quads = vec![
            quad(89, 102, 1820, 542, 387),
            quad(21, 306, 3413, 573, 356),
            quad(4, 306, 682, 558, 356),
            quad(-30, 289, 2275, 527, 418),
            quad(-64, 255, 3072, 527, 465),
            quad(-115, 306, 341, 449, 387),
            quad(-200, 289, 1137, 589, 465),
            quad(-285, 221, 2048, 496, 387),
            quad(-370, 272, 2844, 465, 387),
            quad(-455, 255, 3413, 449, 387),
            quad(-642, 170, 0, 418, 310),
            quad(-727, 136, 910, 387, 310),
        ];
        let kind = |first_quad, count| crate::records::tables3d::GlowKind { first_quad, count, light_rise: 0, left: 0, top: 128, right: 63, bottom: 191 };
        tables.kinds = vec![kind(1, 3), kind(0, 12), kind(0, 1)];
        let places = glows::places(&data, &tables);
        data.tables3d.glows = tables;
        let mut w = World::new(Arc::new(data));
        let c = &mut w.map.chunks;
        c.active = vec![a];
        c.glows.places = Some(places);
        c.glows.made = Some(true);
        // The camera at x 5000, z 7000 in the chunk (cell (2, 3)), 1 m up, turned a quarter about Y: looking along +x.
        let (cx, cz) = (5000 - CHUNK, 7000 + 3 * CHUNK);
        (c.camera_x, c.camera_z) = (cx << 4, cz << 4);
        let quarter_y = [[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]];
        w.view.set_camera(Transform { rotation: quarter_y, translation: [cx, -256, cz] });
        crate::map::draw_world_chunks(&mut w);
        let scene = handed(&w);
        assert_eq!(scene.rooms.len(), 1);
        assert_eq!(scene.rooms[0].groups, [10, 12, 14]);
        assert_eq!(scene.items.len(), 36, "each glow's 12 quads");
        let mut ids: Vec<_> = scene.items.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 36, "each quad its own id");
        assert!(scene.items.iter().all(|i| i.picture.as_str() == "pictures3d/glow"));
    }
    /// An object's model is the last of its name in the global library and in a chunk's own, as in the items'; an object
    /// added again this frame is matched on its full place and turn against the kept ones, so one whose heading does
    /// not fit 12 bits is added again (decision MOVE).
    #[test]
    fn last_model_of_name_and_full_match() {
        use super::super::objects::Location;
        let named = |names: &[&str]| Models {
            models: names.iter().map(|n| Model { name: (*n).into(), ..Model::default() }).collect(),
            ..Models::default()
        };
        let files = Queue::default();
        let items = ItemModels::default();
        let mut c = Chunks::default();
        c.global.library = Some(Library::new("BG-THR_GLB".into(), named(&["WHEEL", "SEAT", "WHEEL"])));
        assert_eq!(c.object_model(&items, &files, "WHEEL", 0, 0), Some((Location::Global, 2)));
        c.global.library = Some(Library::empty());
        let mut a = kept("THR0000", 0, 0, 0);
        a.kept.as_mut().unwrap().library = Library::new("THR0000".into(), named(&["WHEEL", "SEAT", "WHEEL"]));
        c.active = vec![a];
        assert_eq!(c.object_model(&items, &files, "WHEEL", q(1), q(1)), Some((Location::Chunk(0), 2)));

        let mut w = World::new(Arc::new(data()));
        w.map.chunks = c;
        w.harry.position = [q(1), 0, q(1)];
        let model = crate::map::set_model_name(&mut w, "WHEEL");
        crate::map::add_object(&mut w, model, [q(1), 0, q(1)], [0, 1024, 0]);
        crate::map::add_object(&mut w, model, [q(1), 0, q(1)], [0, 1024, 0]);
        assert_eq!(w.map.objects.frame.len(), 1);
        crate::map::add_object(&mut w, model, [q(1), 0, q(1)], [0, 2048, 0]);
        crate::map::add_object(&mut w, model, [q(1), 0, q(1)], [0, 2048, 0]);
        assert_eq!(w.map.objects.frame.len(), 3);
        assert_eq!(w.map.objects.frame[2].heading, -2048);
    }

    /// The items' models (decision ITEMMODELS): file 197's record is models/BG-BG_ITEM; asked by read_item_models, the
    /// record is taken in the chunks' pass once in, its pictures TIM00 and BG_ETC asked in the same pass as the global
    /// library's and its meshes made once they are in. A model only the items hold is not found before their record is
    /// taken, then found there (Location::Items, the last model of that name) and drawn.
    #[test]
    fn item_models() {
        use super::super::objects::Location;
        let dir = std::env::temp_dir().join(format!("sh-world-items-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let with_material = |m: u32| {
            let mut q = quad();
            q.primitives[0].material = Some(m);
            q
        };
        let mut items = Models {
            materials: vec![Material { name: "TIM00".into() }, Material { name: "BG_ETC".into() }],
            models: vec![
                Model { name: "AIDKIT_N".into(), meshes: vec![with_material(0)], ..Model::default() },
                Model { name: "SHELL_NE".into(), meshes: vec![with_material(1)], ..Model::default() },
                Model { name: "AIDKIT_N".into(), meshes: vec![with_material(1)], ..Model::default() },
            ],
            draw_order: crate::records::chunks::Numbers(vec![0, 1, 2]),
        };
        engine::named::write_record(&dir, "BG-BG_ITEM", &mut items).unwrap();
        let entry = |n: &str| pictures3d::Entry { name: n.into(), material: n.into(), rows: 1, palettes: 1 };
        let mut index = Pictures3d { pictures: vec![entry("TIM00"), entry("BG_ETC")] };
        engine::named::write_record(&dir, pictures3d::INDEX, &mut index).unwrap();
        for name in ["TIM00", "BG_ETC"] {
            let mut picture = engine::assets::Picture { width: 1, height: 1, layers: 1, texels: vec![1, 2, 3, 255] };
            engine::named::write_record(&dir, name, &mut picture).unwrap();
        }
        let mut d = data();
        d.files.resize(197, FileInfo::default());
        d.files.push(FileInfo { folder: "BG".into(), name: "BG_ITEM".into(), kind: "PLM".into(), size: 0 });
        assert_eq!(models_record(&d, 197), "models/BG-BG_ITEM");

        let mut w = World::new(Arc::new(d));
        with_services(&dir, |s| {
            set_map(&mut w, s, 0);
            // Harry far from every chunk of the grid: no chunk is read.
            w.harry.position = [q(400), 0, q(400)];
            w.view.set_camera(Transform { rotation: IDENTITY, translation: [q(400) >> 4, 0, q(396) >> 4] });
            let model = crate::map::set_model_name(&mut w, "AIDKIT_N");
            crate::map::read_item_models(&mut w, s, 197);
            assert!(w.files.length() > 0);
            crate::map::add_object(&mut w, model, [q(400), 0, q(400)], [0; 3]);
            assert_eq!(w.map.objects.models[model].location, Location::NotFound);
            assert!(w.map.objects.frame.is_empty());
            let mut frames = 0;
            loop {
                choose_chunks_and_check(&mut w, s);
                if let Some(lib) = &w.map.objects.items.library {
                    // Taken: its pictures asked in the same pass once the picture index is in.
                    assert_eq!(lib.pictures.is_some(), w.map.chunks.index.is_some());
                    if lib.pictures.is_some() {
                        assert_eq!(lib.pictures.as_deref(), Some(&["TIM00".to_string(), "BG_ETC".to_string()][..]));
                        assert!(w.map.chunks.pictures.contains_key("TIM00") && w.map.chunks.pictures.contains_key("BG_ETC"));
                    }
                    if lib.made {
                        break;
                    }
                }
                s.loads.settle();
                w.files.update(s.loads, s.textures);
                w.files.new_frame();
                frames += 1;
                assert!(frames < 100_000, "the items' models are not in");
            }
            assert_eq!(w.map.chunks.pictures.get("TIM00"), Some(&Picture::In));
            assert_eq!(w.map.chunks.pictures.get("BG_ETC"), Some(&Picture::In));
            let lib = w.map.objects.items.library.as_ref().unwrap();
            assert_eq!((lib.models.models.len(), lib.name.as_str()), (3, "BG-BG_ITEM"));
            crate::map::add_object(&mut w, model, [q(400), 0, q(400)], [0; 3]);
            let m = &w.map.objects.models[model];
            assert_eq!((m.location, m.model), (Location::Items, 2));
            assert_eq!(w.map.objects.frame.len(), 1);
            let added = w.map.objects.frame.clone();
            crate::map::draw_world_objects(&mut w);
            assert!(w.map.objects.frame.is_empty());
            assert_eq!(w.map.objects.drawn, added, "the frame's objects kept as drawn, for the check");
            let models = handed(&w).models;
            assert_eq!(models.len(), 1);
            assert_eq!((models[0].id, models[0].mesh.as_str()), (meshes::object_id(model, 0, 0), "meshes/BG-BG_ITEM.2"));
            assert_eq!(models[0].world.translation, [400.0, 0.0, 400.0]);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// (Draw distance trial, data check; run with SH_RECORDS=<the converted records> and --ignored.) Each chunk's cell
    /// lists, against its groups' areas: every group whose area reaches into a cell is listed by it (missed), and every
    /// group a cell lists reaches into it (extra). Printed per map tag.
    #[test]
    #[ignore]
    fn cells_list_the_groups_whose_areas_reach_them() {
        let Some(dir) = std::env::var_os("SH_RECORDS") else { return };
        let dir = std::path::PathBuf::from(dir).join("chunks");
        let mut by_tag: std::collections::BTreeMap<String, [usize; 6]> = Default::default();
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
        names.sort();
        for path in names {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Ok(chunk) = engine::named::decode::<Chunk>(&bytes) else { continue };
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let tag: String = stem[..stem.len().saturating_sub(4)].to_string();
            let e = by_tag.entry(tag).or_default();
            e[0] += 1;
            e[1] += chunk.groups.len();
            for (ci, cell) in chunk.cells.iter().enumerate() {
                let (cx, cz) = ((ci as i32 % CELLS) * DRAW_CELL, (ci as i32 / CELLS) * DRAW_CELL);
                for (g, group) in chunk.groups.iter().enumerate() {
                    let reaches = group.areas.iter().any(|a| (a.min_x as i32) < cx + DRAW_CELL && cx < a.max_x as i32 && (a.min_z as i32) < cz + DRAW_CELL && cz < a.max_z as i32);
                    let listed = cell.groups.0.contains(&(g as u32));
                    if reaches && !listed { e[2] += 1; }
                    if listed && !reaches { e[3] += 1; }
                    if listed { e[4] += 1; }
                }
            }
            let one_tile = chunk.groups.iter().filter(|g| g.areas.len() == 1 && {
                let a = &g.areas[0];
                (a.min_x as i32, a.max_x as i32, a.min_z as i32, a.max_z as i32) == (g.min_x as i32 - DRAW_CELL, g.max_x as i32 + DRAW_CELL, g.min_z as i32 - DRAW_CELL, g.max_z as i32 + DRAW_CELL)
            }).count();
            e[5] += one_tile;
        }
        for (tag, [chunks, groups, missed, extra, listed, margin8]) in by_tag {
            eprintln!("{tag}: chunks {chunks}, groups {groups}, listed {listed}, missed {missed}, extra {extra}, groups with one area exactly 8 m past their bounds {margin8}");
        }
    }


    /// (Draw distance trial, data check; SH_RECORDS and --ignored.) Each place's map kind, its tag and whether it is
    /// outdoors.
    #[test]
    #[ignore]
    fn places_and_their_kinds() {
        let Some(dir) = std::env::var_os("SH_RECORDS") else { return };
        let data = GameData::read(std::path::Path::new(&dir)).unwrap();
        for m in &data.maps.maps {
            let kind = usize::try_from(m.kind).ok().and_then(|k| data.maps.kinds.get(k));
            eprintln!("PLACE {} kind {} tag {} outdoors {}", m.name, m.kind, kind.map_or("-", |k| k.tag.as_str()), kind.is_some_and(|k| k.flags & INDOORS == 0));
        }
    }


    /// (Draw distance trial, data check; SH_RECORDS and --ignored.) Outdoors, the model names found in more than one
    /// chunk's own library of a kind and not in its global library: where an object's model could be found in another
    /// chunk than its own when looked for from Harry's place.
    #[test]
    #[ignore]
    fn outdoor_models_in_two_chunks() {
        let Some(dir) = std::env::var_os("SH_RECORDS") else { return };
        let dir = std::path::Path::new(&dir);
        let data = GameData::read(dir).unwrap();
        for (k, kind) in data.maps.kinds.iter().enumerate() {
            if kind.flags & INDOORS != 0 || kind.tag.is_empty() {
                continue;
            }
            let Some((global, chunks, _)) = kind_libraries(&data, dir, k, None) else { continue };
            let in_global = |n: &str| global.as_ref().is_some_and(|g| g.models.models.iter().any(|m| m.name == n));
            let mut count: std::collections::BTreeMap<String, Vec<(i32, i32)>> = Default::default();
            for (x, z, lib) in &chunks {
                let mut names: Vec<&str> = lib.models.models.iter().map(|m| m.name.as_str()).collect();
                names.sort();
                names.dedup();
                for n in names {
                    if !in_global(n) {
                        count.entry(n.to_string()).or_default().push((*x, *z));
                    }
                }
            }
            let twice: Vec<String> = count.iter().filter(|(_, v)| v.len() > 1).map(|(n, v)| format!("{n}x{}", v.len())).collect();
            eprintln!("KIND {k} {}: {} names in two chunks or more: {}", kind.tag, twice.len(), twice.join(" "));
        }
    }


    /// The farther drawing (decision FARTHER): a group shows while the camera's point is inside its areas grown by 8 m,
    /// every group of the chunk (the cells no longer filter), and not a step past that.
    #[test]
    fn a_group_shows_from_8_metres_farther() {
        let area = Area { min_x: 2048, max_x: 4096 + 2048, min_z: 2048, max_z: 4096 + 2048 };
        let groups = vec![Group { areas: vec![area], ..Group::default() }, Group::default()];
        // The point in 1/4096 metre, the chunk at grid place (0, 0); the area's own edge at x 8 m (2048), grown to 0.
        let at = |x256: i32, z256: i32| shown_groups(&groups, 0, 0, x256 << 4, z256 << 4, LightReach::Areas).0;
        assert_eq!(at(3000, 3000), [0]);
        assert_eq!(at(1, 3000), [0], "inside the grown area: shown");
        assert_eq!(at(-1, 3000), Vec::<u16>::new(), "past it: not");
        assert_eq!(at(4096 + 2048 + 2047, 4096 + 2048 + 2047), [0]);
        assert_eq!(at(4096 + 4096, 3000), Vec::<u16>::new());
    }

    /// A thing outdoors is within the farther drawing's reach while the camera's point is inside the grown area of the
    /// 8 m piece it lies on (16 m past it); indoors never.
    #[test]
    fn things_within_the_farther_reach() {
        let mut c = Chunks { exterior: true, ..Chunks::default() };
        // A thing on the piece from 8 to 16 m (x and z): within reach from -8 m to 32 m along x.
        let thing = q(10);
        c.camera_x = q(31) + q(9) / 10;
        c.camera_z = q(10);
        assert!(c.within_farther_reach(thing, thing, LightReach::Areas));
        c.camera_x = q(32) + q(1) / 10;
        assert!(!c.within_farther_reach(thing, thing, LightReach::Areas));
        c.camera_x = q(-7) - q(9) / 10;
        assert!(c.within_farther_reach(thing, thing, LightReach::Areas));
        c.camera_x = q(-8) - q(1) / 10;
        assert!(!c.within_farther_reach(thing, thing, LightReach::Areas));
        c.camera_x = q(10);
        c.exterior = false;
        assert!(!c.within_farther_reach(thing, thing, LightReach::Areas));
    }

    /// The step's light (decision REACH): with a light reaching 24 m, a group whose box lies within 24 m of the light is
    /// shown whatever its areas, and its glows are not handed (the areas alone hand them); everywhere, every group and
    /// its glows; the areas' own groups always.
    #[test]
    fn groups_seen_by_the_light() {
        let area = Area { min_x: 0, max_x: 2048, min_z: 0, max_z: 2048 };
        let near = Group { areas: vec![area], min_x: 0, max_x: 2048, min_z: 0, max_z: 2048, ..Group::default() };
        // Boxes from 30 to 38 m and from 40 to 48 m along x.
        let lit = Group { min_x: 30 * 256, max_x: 38 * 256, min_z: 0, max_z: 2048, ..Group::default() };
        let dark = Group { min_x: 40 * 256, max_x: 48 * 256, min_z: 0, max_z: 2048, ..Group::default() };
        let groups = vec![near, lit, dark];
        let light = LightReach::Within { x: 8 * 256, z: 4 * 256, reach: 24 * 256 };
        let at = |seen| shown_groups(&groups, 0, 0, 4 * 4096, 4 * 4096, seen);
        assert_eq!(at(LightReach::Areas), (vec![0], vec![0]));
        assert_eq!(at(light), (vec![0, 1], vec![0]));
        assert_eq!(at(LightReach::Everywhere), (vec![0, 1, 2], vec![0, 1, 2]));
        // A thing on the piece from 32 to 40 m: within the light's reach; on the piece from 40 m: not.
        let c = Chunks { exterior: true, camera_x: q(4), camera_z: q(4), ..Chunks::default() };
        assert!(c.within_farther_reach(q(33), q(4), light));
        assert!(!c.within_farther_reach(q(41), q(4), light));
        assert!(c.within_farther_reach(q(41), q(4), LightReach::Everywhere));
        assert!(!Chunks { exterior: false, ..c.clone() }.within_farther_reach(q(5), q(4), LightReach::Everywhere));
    }

    /// A place's object drawn from its cell (the game's rule) and, outdoors, from the cells beside it while within the
    /// farther drawing's reach; indoors, and out of reach, only from its own (maps::objects::drawn_from).
    #[test]
    fn objects_drawn_from_the_cells_beside() {
        use crate::maps::objects::{drawn_from, in_cells, cell_at};
        let mut w = World::new(Arc::new(data()));
        let thing = [q(42), 0, q(10)];
        let own = cell_at(thing[0], thing[2]);
        // Harry 2 m west of the 40 m line, in the cell beside; the camera's point 6 m ahead of him, toward it.
        w.harry.position = [q(38), 0, q(10)];
        w.map.chunks.exterior = true;
        w.map.chunks.camera_x = q(44);
        w.map.chunks.camera_z = q(10);
        assert!(drawn_from(&w, thing, in_cells(&[own])));
        // Out of reach: not drawn from beside.
        w.map.chunks.camera_x = q(10);
        assert!(!drawn_from(&w, thing, in_cells(&[own])));
        // Indoors: only from its own cell.
        w.map.chunks.camera_x = q(44);
        w.map.chunks.exterior = false;
        assert!(!drawn_from(&w, thing, in_cells(&[own])));
        w.harry.position = [q(41), 0, q(10)];
        assert!(drawn_from(&w, thing, in_cells(&[own])));
    }


    /// (Draw distance trial, data check; SH_SAVES=<a saves folder> and --ignored.) The old town's ground pick-ups near
    /// the doghouse (flags 642 to 646) taken or not in each of the doghouse saves.
    #[test]
    #[ignore]
    fn doghouse_pickups_in_the_saves() {
        let Some(dir) = std::env::var_os("SH_SAVES") else { return };
        for n in [8, 61, 69, 73, 74, 75, 24, 26] {
            let Ok(bytes) = std::fs::read(std::path::Path::new(&dir).join(format!("save-{n}.save"))) else { continue };
            let Ok(save) = crate::saves::record::Save::from_bytes(&bytes) else { eprintln!("SAVE {n}: not read"); continue };
            let taken: Vec<String> = (642..=646).map(|f| format!("{f}:{}", if save.story_flag(f) { "taken" } else { "lying" })).collect();
            eprintln!("SAVE {n}: {}", taken.join(" "));
        }
    }


    /// (Draw distance trial; SH_SAVES, SH_SAVE_OUT and --ignored.) A copy of the doghouse save 8 with the two boxes of
    /// handgun bullets beside its save point lying again (flags 643 and 644 cleared), written to SH_SAVE_OUT: the place
    /// as the player first finds it, for the before-and-after pictures. His saves only read.
    #[test]
    #[ignore]
    fn doghouse_save_with_the_bullets_lying() {
        let (Some(dir), Some(out)) = (std::env::var_os("SH_SAVES"), std::env::var_os("SH_SAVE_OUT")) else { return };
        let bytes = std::fs::read(std::path::Path::new(&dir).join("save-8.save")).unwrap();
        let mut save = crate::saves::record::Save::from_bytes(&bytes).unwrap();
        save.clear_story_flag(643);
        save.clear_story_flag(644);
        let out = std::path::Path::new(&out);
        std::fs::create_dir_all(out).unwrap();
        std::fs::write(out.join("save-8.save"), save.to_bytes().unwrap()).unwrap();
        let back = crate::saves::record::Save::from_bytes(&std::fs::read(out.join("save-8.save")).unwrap()).unwrap();
        eprintln!("WROTE save-8: 643 {} 644 {}", back.story_flag(643), back.story_flag(644));
    }


    /// (Draw distance trial; SH_RECORDS and --ignored.) The light presets of the dark streets: the ambient light, the
    /// light's kind and the fog.
    #[test]
    #[ignore]
    fn dark_street_presets() {
        let Some(dir) = std::env::var_os("SH_RECORDS") else { return };
        let data = GameData::read(std::path::Path::new(&dir)).unwrap();
        for (i, p) in data.tables3d.light.presets.iter().enumerate() {
            eprintln!("PRESET {i}: {p:?}");
        }
    }

}
