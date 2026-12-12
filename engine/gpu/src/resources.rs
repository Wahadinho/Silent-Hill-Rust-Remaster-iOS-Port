// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The renderer's lasting resources: meshes, pictures and skeletons by our record names (engine::assets, read through
//! engine::named), each read once and put on the card once by loader threads of their own (never the game's thread,
//! never the drawing's: the drawing only files what comes in under its lasting id). Nothing is put on the card again
//! per frame.
//!
//! The game's loads ask for the records it will draw where it reads their files (`Reader`, engine::loads `Drawing`),
//! and the step boundary waits for those, so they are on the card before the picture that names them. A mesh read
//! brings its pictures: it counts as in only once they are asked too. A thing named in a frame that no load asked for
//! is asked then and left out of that frame's picture; it appears once it is in, and nothing waits for it. The game's
//! 2D pictures (engine::draw2d `Textures`) are put on the card once when the canvas adds them, and let go when it
//! removes them.
//!
//! A picture is a texture array on the card: one layer per colour row, 8-bit red, green and blue as the disc reader
//! wrote them and the texel's mark in alpha (clear, see-through, solid), read texel by texel (nearest, never smoothed).
//! A 3D picture's marks are kept here too, so the renderer can tell once per mesh part whether any texel it can reach
//! is cut out (`Resources::part_whole`): a part with none is drawn without the cut, and the card skips its hidden
//! pixels before shading them. Likewise whether any texel a draw can reach is solid (`GpuPicture::any_solid`): a
//! draw of the solid texels alone that can reach none writes nothing, and is left out.
//!
//! A finer picture handed in (`set_finer`; docs/notes/clear-textures-hook.md): SH Studio's Clear Textures page hands
//! in one colour row of a 3D picture made finer, and the renderer draws it in place of that row while it is there.
//! The game hands none in: every picture is its own, exactly.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use engine::assets::{Material, Mesh, MeshPart, Picture, Skeleton};
use engine::draw2d::{self, TexId, TextureChange, Textures};
use engine::scene::Blend;

use crate::device::Gpu;

/// A mesh on the card, by a lasting number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshId(pub u32);

/// A picture on the card, by a lasting number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureId(pub u32);

/// A skeleton kept, by a lasting number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkeletonId(pub u32);

/// The bytes of one corner on the card: place (3 x f32), facing (3 x f32), texel place (2 x f32), shade (4 x u8),
/// bone (u32), its stack (u32).
pub const CORNER_BYTES: u64 = 44;
/// Where a corner's bone is among its bytes (an effect's corner names its draw's record there instead).
pub const CORNER_BONE_AT: usize = 36;

/// The corners' layout for the scene's shaders.
pub const CORNER_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x3,
    2 => Float32x2,
    3 => Unorm8x4,
    4 => Uint32,
    5 => Uint32,
];

/// One corner as the scene's shaders read it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub place: [f32; 2],
    pub shade: [u8; 4],
    pub bone: u32,
    /// How many faces lying in its face's plane the game draws before it (`Mesh::stacks`): drawn that many steps
    /// nearer in depth only; and above its low 8 bits, its face's sheet plus one (`Flat::sheet`; 0: none).
    pub stack: u32,
}

impl Corner {
    pub fn write(&self, out: &mut Vec<u8>) {
        for v in self.position.iter().chain(&self.normal).chain(&self.place) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.shade);
        out.extend_from_slice(&self.bone.to_le_bytes());
        out.extend_from_slice(&self.stack.to_le_bytes());
    }
}

/// How a material is drawn, its picture found.
#[derive(Clone, Debug)]
pub struct GpuMaterial {
    /// The picture, or None for a part with no picture (drawn in its shades alone).
    pub picture: Option<PictureId>,
    pub layer: u32,
    pub blend: Blend,
    pub see_through: bool,
    /// The game dithers it (laid 4 lower: scene.wgsl `laid`).
    pub dither: bool,
    /// The view depth of its fixed place of the game's drawing order (`Material::ordered_at`; 0: its own depth).
    pub ordered_at: f32,
    /// Drawn flat: its corners' own colour, no light, no fog (`Material::flat`).
    pub flat: bool,
}

/// A mesh on the card.
pub struct GpuMesh {
    pub corners: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    /// Its corners and each corner's face, as the shaders test the original's facing rule (facing.wgsl).
    pub faces: wgpu::BindGroup,
    pub parts: Vec<MeshPart>,
    pub materials: Vec<GpuMaterial>,
    pub bounds: [f32; 6],
    /// Its corners name bones of their own (a bent mesh's joints); otherwise the whole mesh takes its part's bone.
    pub own_bones: bool,
    /// Each part's texel places: least u, least v, most u, most v (None: a part with no corners).
    pub part_places: Vec<Option<[f32; 4]>>,
    /// The planes its faces lie in, for faces of two things lying in one plane (renderer.rs `InPlane`).
    pub flats: Vec<Flat>,
    /// How many sheets its faces make (`Flat::sheet`): each corner names its face's (scene.wgsl `stack_of`).
    pub sheets: u32,
    /// Each part's box around its corners, as `bounds` (None: a part with no corners).
    pub part_bounds: Vec<Option<[f32; 6]>>,
    /// Each part's cut-out check, made once its picture is in (`Resources::part_whole`).
    part_checks: Vec<Cell<u8>>,
}

/// `GpuMesh::part_checks`: each texel mode's check made, and its answer (every reachable texel drawn).
const CHECKED: [u8; 2] = [1, 4];
const WHOLE: [u8; 2] = [2, 8];

/// A picture on the card.
pub struct GpuPicture {
    pub group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// A 2D finer picture's texels across and down to each texel of the game's (draw2d `Textures::add_finer`); 1, 1
    /// for every other picture.
    pub detail: [u32; 2],
    /// Each texel's mark as the shaders read it (`MARK_CLEAR`, `MARK_SEE_THROUGH`, `MARK_SOLID`), layer after layer:
    /// kept for 3D pictures only (empty for the 2D ones).
    marks: Arc<[u8]>,
    /// Whether a span of a layer's texels holds a solid one (`any_solid`): each span looked at once, the first time a
    /// draw reaches it, and kept (a picture's texels never change once it is in).
    solid_in: RefCell<HashMap<(u32, [i64; 4]), bool>>,
}

/// A 3D picture's marks as kept (`GpuPicture`), shared: what the grounding reads of a picture off the drawing's
/// thread (gpu::ground's still models).
#[derive(Clone)]
pub(crate) struct Marks {
    width: u32,
    height: u32,
    layers: u32,
    marks: Arc<[u8]>,
}

/// One colour row (`layer`) of the 3D picture `picture` handed in finer (`Resources::set_finer`): a picture of one
/// layer on the card, `detail` of its texels across and down to each of the game's.
pub struct FinerPicture {
    pub picture: PictureId,
    pub layer: u32,
    pub group: wgpu::BindGroup,
    pub detail: u32,
}

/// The most texels across and down a finer picture has to each of the game's.
pub const FINEST: u32 = 8;

/// A texel's mark from its alpha byte, as the shaders take it (alpha / 255 below 0.25 clear, below 0.75 see-through).
const MARK_CLEAR: u8 = 0;
const MARK_SEE_THROUGH: u8 = 1;
const MARK_SOLID: u8 = 2;

fn mark_of(alpha: u8) -> u8 {
    match alpha {
        0..=63 => MARK_CLEAR,
        64..=191 => MARK_SEE_THROUGH,
        _ => MARK_SOLID,
    }
}

impl GpuPicture {
    /// Every texel of `layer` that a shape with texel places in `places` (least u, v, most u, v) can reach is drawn:
    /// none clear, or (`solid_only`) every one solid. A texel past the places' box by one is counted too (the
    /// shaders take the texel under the place, clamped to the picture), so a true answer is never wrong.
    pub fn all_drawn(&self, layer: u32, places: [f32; 4], solid_only: bool) -> bool {
        let Some([x0, y0, x1, y1]) = self.reached(layer, places) else { return false };
        let (w, h) = (self.width as i64, self.height as i64);
        let layer_start = layer as usize * (w * h) as usize;
        (y0..=y1).all(|y| {
            let row = layer_start + (y * w) as usize;
            self.marks[row + x0 as usize..=row + x1 as usize].iter().all(|&m| if solid_only { m == MARK_SOLID } else { m != MARK_CLEAR })
        })
    }

    /// Some texel of `layer` that a shape with texel places in `places` (least u, v, most u, v) can reach is solid, as
    /// `all_drawn` reaches them (a texel past the places' box by one counted too), so a draw of its solid texels can
    /// write a pixel; true where that is not known (no marks kept, a layer it lacks, a place not finite). Each span is
    /// looked at once and its answer kept (`solid_in`).
    pub fn any_solid(&self, layer: u32, places: [f32; 4]) -> bool {
        let Some(span) = self.reached(layer, places) else { return true };
        if let Some(&known) = self.solid_in.borrow().get(&(layer, span)) {
            return known;
        }
        let [x0, y0, x1, y1] = span;
        let (w, h) = (self.width as i64, self.height as i64);
        let layer_start = layer as usize * (w * h) as usize;
        let any = (y0..=y1).any(|y| {
            let row = layer_start + (y * w) as usize;
            self.marks[row + x0 as usize..=row + x1 as usize].contains(&MARK_SOLID)
        });
        self.solid_in.borrow_mut().insert((layer, span), any);
        any
    }

    /// The texels of `layer` a shape with texel places in `places` can reach (least x, y, most x, y, each included):
    /// the places' box and one texel more each way (the shaders take the texel under the place, or an effect's nearest
    /// to it, clamped to the picture). None where the marks cannot tell (none kept, a layer it lacks, a place not
    /// finite).
    fn reached(&self, layer: u32, places: [f32; 4]) -> Option<[i64; 4]> {
        if layer >= self.layers || self.marks.is_empty() || places.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let (w, h) = (self.width as i64, self.height as i64);
        let span = |least: f32, most: f32, size: i64| ((least.floor() as i64 - 1).clamp(0, size - 1), (most.floor() as i64 + 1).clamp(0, size - 1));
        let (x0, x1) = span(places[0], places[2], w);
        let (y0, y1) = span(places[1], places[3], h);
        Some([x0, y0, x1, y1])
    }

    /// (The looks' grounding: gpu::ground.) The share of the texels of `layer` within the texel places' box `places`
    /// (least u, v, most u, v) that are cut out (clear); 0 for a picture whose marks are not kept.
    pub fn clear_share(&self, layer: u32, places: [f32; 4]) -> f32 {
        self.marks().clear_share(layer, places)
    }

    /// Its marks, shared.
    pub(crate) fn marks(&self) -> Marks {
        Marks { width: self.width, height: self.height, layers: self.layers, marks: self.marks.clone() }
    }
}

impl Marks {
    /// The share of the texels of `layer` within the texel places' box `places` (least u, v, most u, v) that are cut
    /// out (clear); 0 for a picture whose marks are not kept.
    pub fn clear_share(&self, layer: u32, places: [f32; 4]) -> f32 {
        if layer >= self.layers || self.marks.is_empty() || places.iter().any(|v| !v.is_finite()) {
            return 0.0;
        }
        let (w, h) = (self.width as i64, self.height as i64);
        let span = |least: f32, most: f32, size: i64| (least.floor().clamp(0.0, (size - 1) as f32) as i64, (most.ceil() as i64 - 1).clamp(0, size - 1));
        let (x0, x1) = span(places[0], places[2], w);
        let (y0, y1) = span(places[1], places[3], h);
        let layer_start = layer as usize * (w * h) as usize;
        let (mut clear, mut all) = (0usize, 0usize);
        for y in y0..=y1 {
            let row = layer_start + (y * w) as usize;
            for &m in &self.marks[row + x0 as usize..=row + x1.max(x0) as usize] {
                clear += (m == MARK_CLEAR) as usize;
                all += 1;
            }
        }
        if all == 0 { 0.0 } else { clear as f32 / all as f32 }
    }
}

/// A skeleton kept: its rest pose on the card (12 numbers a bone, as the record holds it) and its parents.
pub struct GpuSkeleton {
    pub parents: Vec<i16>,
    pub rest: wgpu::Buffer,
}

enum Slot<T> {
    /// Asked for, not in yet.
    Wanted,
    Ready(T),
    /// No such record, or one that could not be read: never asked again.
    Missing,
}

impl<T> Slot<T> {
    fn ready(&self) -> Option<&T> {
        match self {
            Slot::Ready(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Mesh,
    Picture,
    Skeleton,
}

/// What the loader brought, on the card already: a mesh (its materials' pictures still by name), a picture, a skeleton.
enum Brought {
    Mesh(GpuMesh, Vec<Material>),
    Picture(GpuPicture),
    Skeleton(GpuSkeleton),
}

struct Loader {
    asks: Reader,
    brought: Receiver<(Kind, Arc<str>, Option<Brought>)>,
}

/// The card as the loader threads put things on it: the device, its queue, the layout of a picture's bind group.
#[derive(Clone)]
struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    picture_layout: wgpu::BindGroupLayout,
    face_layout: wgpu::BindGroupLayout,
}

/// Who asked a record of the loader threads: the game's loads (with the file it comes from: the step boundary waits for
/// it) or the drawing itself (a thing named that no load asked: it is left out until in, and nothing waits for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Loads,
    Drawing,
}

/// A record asked of the loader threads: whether a load asked it, whether it is brought, and (a mesh brought) the
/// pictures it brought with it.
struct AskedRecord {
    by: By,
    brought: bool,
    pictures: Vec<Arc<str>>,
}

/// The records asked of the loader threads, by the drawing or the game's loads alike: each name once.
#[derive(Default)]
struct Asked {
    records: HashMap<(Kind, Arc<str>), AskedRecord>,
    /// Asked by the loads and not brought yet: what the step boundary waits for.
    for_loads: usize,
    /// Asked by either and not brought yet (less `for_loads`: what a check's run waits for after a picture).
    out: usize,
}

impl Asked {
    /// Record `name` of `kind` now counted as the loads' (and, a mesh brought already, the pictures it brought).
    fn for_loads(&mut self, kind: Kind, name: &Arc<str>) {
        let Some(r) = self.records.get_mut(&(kind, name.clone())) else { return };
        if r.by == By::Loads {
            return;
        }
        r.by = By::Loads;
        if !r.brought {
            self.for_loads += 1;
            return;
        }
        for picture in std::mem::take(&mut r.pictures) {
            self.for_loads(Kind::Picture, &picture);
        }
    }
}

struct Shared {
    jobs: Mutex<Sender<(Kind, Arc<str>)>>,
    /// Records made in memory (engine::loads `Drawing::made`): their bytes, read in place of a file.
    made: Mutex<HashMap<Arc<str>, Arc<[u8]>>>,
    asked: Mutex<Asked>,
    /// Told each time a record is brought.
    brought: Condvar,
}

/// The records' reader as the game's loads hold it (engine::loads `Drawing`): asks by name from any thread, and waits
/// until those the loads asked are on the card.
#[derive(Clone)]
pub struct Reader(Arc<Shared>);

impl Reader {
    fn asked(&self) -> std::sync::MutexGuard<'_, Asked> {
        // A loader thread that stopped mid-way leaves the list as it was: still the list.
        self.0.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record `name` of `kind` asked by `by` (read once; asked again by the loads, it is theirs from then on).
    fn ask_kind(&self, kind: Kind, name: &str, by: By) {
        let mut asked = self.asked();
        self.ask_in(&mut asked, kind, Arc::from(name), by);
    }

    fn ask_in(&self, asked: &mut Asked, kind: Kind, name: Arc<str>, by: By) {
        if asked.records.contains_key(&(kind, name.clone())) {
            if by == By::Loads {
                asked.for_loads(kind, &name);
            }
            return;
        }
        let sent = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).send((kind, name.clone())).is_ok();
        // The threads gone: never coming, so nothing waits for it.
        asked.records.insert((kind, name), AskedRecord { by, brought: !sent, pictures: Vec::new() });
        if sent {
            asked.out += 1;
            asked.for_loads += usize::from(by == By::Loads);
        }
    }

    /// Record `name` of `kind` brought (on the card, or never coming); a mesh brings `pictures`, asked as it was, before
    /// it counts as brought.
    fn done(&self, kind: Kind, name: &Arc<str>, pictures: Vec<Arc<str>>) {
        let mut asked = self.asked();
        let by = asked.records.get(&(kind, name.clone())).map_or(By::Drawing, |r| r.by);
        for picture in &pictures {
            self.ask_in(&mut asked, Kind::Picture, picture.clone(), by);
        }
        if let Some(r) = asked.records.get_mut(&(kind, name.clone()))
            && !r.brought
        {
            r.brought = true;
            r.pictures = pictures;
            asked.out = asked.out.saturating_sub(1);
            if by == By::Loads {
                asked.for_loads = asked.for_loads.saturating_sub(1);
            }
        }
        drop(asked);
        self.0.brought.notify_all();
    }

    /// Waits until `left` (of the list) is none (up to `deadline`); how many were left when it began, and whether none is.
    fn wait(&self, deadline: Duration, left: fn(&Asked) -> usize) -> (usize, bool) {
        let until = Instant::now() + deadline;
        let mut asked = self.asked();
        let first = left(&asked);
        while left(&asked) > 0 {
            let time = until.saturating_duration_since(Instant::now());
            if time.is_zero() {
                return (first, false);
            }
            asked = self.0.brought.wait_timeout(asked, time).unwrap_or_else(|e| e.into_inner()).0;
        }
        (first, true)
    }
}

/// The kind of record `name` (`<kind>/<name>`) the drawing draws: a mesh, a 3D picture or a skeleton; none for another.
fn kind_of(name: &str) -> Option<Kind> {
    match name.split_once('/').map(|(kind, _)| kind) {
        Some(k) if k == <Mesh as engine::named::Record>::KIND => Some(Kind::Mesh),
        Some(k) if k == <Picture as engine::named::Record>::KIND => Some(Kind::Picture),
        Some(k) if k == <Skeleton as engine::named::Record>::KIND => Some(Kind::Skeleton),
        _ => None,
    }
}

impl Reader {
    /// Whether every record the game's loads asked is on the card now (what the step boundary waits for), looked at
    /// without waiting.
    pub fn loads_in(&self) -> bool {
        self.asked().for_loads == 0
    }
}

impl engine::loads::Drawing for Reader {
    /// A mesh, a 3D picture or a skeleton asked by the game's loads; any other kind is not the drawing's.
    fn ask(&self, name: &str) {
        if let Some(kind) = kind_of(name) {
            self.ask_kind(kind, name, By::Loads);
        }
    }

    /// A record made in memory: kept by its name (the first kept), then asked as the loads ask, so the step boundary
    /// waits for it.
    fn made(&self, name: &str, bytes: Vec<u8>) {
        let Some(kind) = kind_of(name) else { return };
        self.0.made.lock().unwrap_or_else(|e| e.into_inner()).entry(Arc::from(name)).or_insert_with(|| Arc::from(bytes));
        self.ask_kind(kind, name, By::Loads);
    }

    /// A mesh, a 3D picture or a skeleton asked for the drawing alone (the farther drawing's chunks): read as one the
    /// drawing names itself, nothing waiting for it.
    fn ask_drawn(&self, name: &str) {
        if let Some(kind) = kind_of(name) {
            self.ask_kind(kind, name, By::Drawing);
        }
    }

    fn settle(&self, deadline: Duration) -> usize {
        let (out, all) = self.wait(deadline, |a| a.for_loads);
        if !all {
            eprintln!("[gpu] {} records the loads asked not on the card after {deadline:?}: drawn once in", self.asked().for_loads);
        }
        out
    }
}

/// A job of a loader thread. However it ends it is told: brought (with the pictures a mesh brings) and handed to the
/// resources; or, the thread stopping mid-way (a panic in the card's driver), never coming. Either way nothing waits
/// for it any more.
struct Job<'a> {
    reader: &'a Reader,
    back: &'a Sender<(Kind, Arc<str>, Option<Brought>)>,
    kind: Kind,
    name: Arc<str>,
    /// Handed to the resources already.
    handed: bool,
}

impl Job<'_> {
    /// The record handed to the resources; false when they are gone.
    fn hand(mut self, record: Option<Brought>) -> bool {
        let pictures = match &record {
            // A mesh's pictures asked before the mesh counts as in, so it never is without them.
            Some(Brought::Mesh(_, materials)) => materials.iter().filter(|m| !m.picture.is_empty()).map(|m| Arc::from(m.picture.as_str())).collect(),
            _ => Vec::new(),
        };
        self.handed = true;
        let sent = self.back.send((self.kind, self.name.clone(), record)).is_ok();
        self.reader.done(self.kind, &self.name, pictures);
        sent
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        if !self.handed {
            let _ = self.back.send((self.kind, self.name.clone(), None));
            self.reader.done(self.kind, &self.name, Vec::new());
        }
    }
}

impl Loader {
    fn start(dir: PathBuf, card: Card) -> Loader {
        let (jobs, inbox) = mpsc::channel::<(Kind, Arc<str>)>();
        let inbox = Arc::new(Mutex::new(inbox));
        let (back, brought) = mpsc::channel();
        let asks = Reader(Arc::new(Shared { jobs: Mutex::new(jobs), made: Mutex::default(), asked: Mutex::new(Asked::default()), brought: Condvar::new() }));
        // As many threads as the game's loads have (engine::loads), so a map's records come in side by side.
        for _ in 0..engine::loads::loaders() {
            let (inbox, back, dir, card, asks) = (inbox.clone(), back.clone(), dir.clone(), card.clone(), asks.clone());
            std::thread::Builder::new()
                .name("gpu records".into())
                .spawn(move || {
                    loop {
                        // The next job (the inbox let go before it is read); none: the resources are gone.
                        let job = inbox.lock().unwrap_or_else(|e| e.into_inner()).recv().ok();
                        let Some((kind, name)) = job else { return };
                        let job = Job { reader: &asks, back: &back, kind, name: name.clone(), handed: false };
                        let made = asks.0.made.lock().unwrap_or_else(|e| e.into_inner()).get(&name).cloned();
                        if !job.hand(read(&dir, made.as_deref(), &card, kind, &name)) {
                            return;
                        }
                    }
                })
                .expect("the records thread starts");
        }
        Loader { asks, brought }
    }
}

/// Record `name` (`<kind>/<name>`) of `kind` read from under `dir` (or from `made`, its bytes made in memory) and put on
/// the card, or None (said once on the error stream).
fn read(dir: &Path, made: Option<&[u8]>, card: &Card, kind: Kind, name: &str) -> Option<Brought> {
    let bytes = match made {
        Some(b) => Ok(b.to_vec()),
        None => engine::named::file_of(dir, name).and_then(std::fs::read),
    };
    let record = bytes.and_then(|b| {
        Ok(match kind {
            Kind::Mesh => {
                let mesh: Mesh = engine::named::decode(&b)?;
                let on_card = mesh_on_card(&card.device, &card.face_layout, "mesh", &mesh);
                Brought::Mesh(on_card, mesh.materials)
            }
            Kind::Picture => {
                let picture: Picture = engine::named::decode(&b)?;
                let on_card = upload_picture(&card.device, &card.queue, &card.picture_layout, &picture, "picture");
                Brought::Picture(on_card.with_marks(&picture))
            }
            Kind::Skeleton => Brought::Skeleton(skeleton_on_card(&card.device, "skeleton", &engine::named::decode(&b)?)),
        })
    });
    match record {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("[gpu] {name}: not read ({e})");
            None
        }
    }
}

/// The renderer's lasting resources.
pub struct Resources {
    meshes: Vec<Slot<GpuMesh>>,
    pictures: Vec<Slot<GpuPicture>>,
    skeletons: Vec<Slot<GpuSkeleton>>,
    mesh_names: HashMap<Arc<str>, MeshId>,
    picture_names: HashMap<Arc<str>, PictureId>,
    skeleton_names: HashMap<Arc<str>, SkeletonId>,
    /// The records' reader (none: only what is added by hand).
    loader: Option<Loader>,
    /// (The looks' grounding: gpu::ground.) The records' folder, and the meshes added by hand, so a mesh's record can
    /// be read again whole.
    records_dir: Option<std::path::PathBuf>,
    by_hand: HashMap<MeshId, Mesh>,
    /// The game's 2D pictures on the card.
    pictures_2d: HashMap<TexId, GpuPicture>,
    /// The layout every picture's bind group has (one texture array).
    pub picture_layout: wgpu::BindGroupLayout,
    /// The layout every mesh's faces have (`GpuMesh::faces`).
    pub face_layout: wgpu::BindGroupLayout,
    /// A white picture with solid texels, and one with see-through texels: for parts and shapes with no picture.
    pub white_solid: GpuPicture,
    pub white_see_through: GpuPicture,
    /// What an effect with no picture is drawn from: one see-through texel of the game's 128 (128 = "as it is" against a
    /// corner's byte, so the corner's byte is its colour).
    pub untextured: GpuPicture,
    uploads: u64,
    /// The finer pictures handed in (`set_finer`): none in the game.
    finer: Vec<FinerPicture>,
}

impl Resources {
    /// Resources read from the records under `records` (none: only what is added by hand).
    pub fn new(gpu: &Gpu, records: Option<&Path>) -> Resources {
        let picture_layout = gpu.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("picture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let white = |mark: u8| {
            let picture = Picture { width: 1, height: 1, layers: 1, texels: vec![255, 255, 255, mark] };
            upload_picture(&gpu.device, &gpu.queue, &picture_layout, &picture, "white")
        };
        let white_solid = white(draw2d::Texel::SOLID);
        let white_see_through = white(draw2d::Texel::SEE_THROUGH);
        let untextured = upload_picture(
            &gpu.device,
            &gpu.queue,
            &picture_layout,
            &Picture { width: 1, height: 1, layers: 1, texels: vec![128, 128, 128, draw2d::Texel::SEE_THROUGH] },
            "untextured",
        );
        let face = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let face_layout = gpu.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("faces"),
            entries: &[face(0), face(1)],
        });
        let card = Card {
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
            picture_layout: picture_layout.clone(),
            face_layout: face_layout.clone(),
        };
        Resources {
            meshes: Vec::new(),
            pictures: Vec::new(),
            skeletons: Vec::new(),
            mesh_names: HashMap::new(),
            picture_names: HashMap::new(),
            skeleton_names: HashMap::new(),
            loader: records.map(|dir| Loader::start(dir.to_path_buf(), card)),
            records_dir: records.map(|dir| dir.to_path_buf()),
            by_hand: HashMap::new(),
            pictures_2d: HashMap::new(),
            picture_layout,
            face_layout,
            white_solid,
            white_see_through,
            untextured,
            uploads: 0,
            finer: Vec::new(),
        }
    }

    /// How many meshes, pictures and skeletons have been put on the card so far (each once).
    pub fn uploads(&self) -> u64 {
        self.uploads
    }

    /// How many records are asked for and not in yet.
    pub fn waiting(&self) -> usize {
        let wanted = |n: usize, is: &dyn Fn(usize) -> bool| (0..n).filter(|&i| is(i)).count();
        wanted(self.meshes.len(), &|i| matches!(self.meshes[i], Slot::Wanted))
            + wanted(self.pictures.len(), &|i| matches!(self.pictures[i], Slot::Wanted))
            + wanted(self.skeletons.len(), &|i| matches!(self.skeletons[i], Slot::Wanted))
    }

    // ---- Adding by hand (records made in memory) ----

    /// `mesh` put on the card under `name` (the name's earlier mesh, if any, kept: names are lasting).
    pub fn add_mesh(&mut self, gpu: &Gpu, name: &str, mesh: &Mesh) -> MeshId {
        if let Some(&id) = self.mesh_names.get(name)
            && self.meshes[id.0 as usize].ready().is_some()
        {
            return id;
        }
        let id = self.mesh_id(name, false);
        let on_card = mesh_on_card(&gpu.device, &self.face_layout, name, mesh);
        let ready = self.with_materials(on_card, &mesh.materials);
        self.meshes[id.0 as usize] = Slot::Ready(ready);
        self.by_hand.insert(id, mesh.clone());
        id
    }

    /// `picture` put on the card under `name`.
    pub fn add_picture(&mut self, gpu: &Gpu, name: &str, picture: &Picture) -> PictureId {
        if let Some(&id) = self.picture_names.get(name)
            && self.pictures[id.0 as usize].ready().is_some()
        {
            return id;
        }
        let id = self.picture_id(name, false);
        let on_card = upload_picture(&gpu.device, &gpu.queue, &self.picture_layout, picture, name);
        self.pictures[id.0 as usize] = Slot::Ready(on_card.with_marks(picture));
        self.uploads += 1;
        id
    }

    /// `skeleton` kept under `name`.
    pub fn add_skeleton(&mut self, gpu: &Gpu, name: &str, skeleton: &Skeleton) -> SkeletonId {
        if let Some(&id) = self.skeleton_names.get(name)
            && self.skeletons[id.0 as usize].ready().is_some()
        {
            return id;
        }
        let id = self.skeleton_id(name, false);
        self.skeletons[id.0 as usize] = Slot::Ready(skeleton_on_card(&gpu.device, name, skeleton));
        self.uploads += 1;
        id
    }

    // ---- A finer picture handed in (SH Studio's Clear Textures page) ----

    /// Colour row `layer` of the 3D picture `name` drawn from `finer` from now on: a picture of one layer, the game's
    /// width and height times `detail` (1 to `FINEST`), each texel's alpha its mark as a record's. None: the game's own
    /// row again. A picture of another size is not taken (said once on the error stream).
    pub fn set_finer(&mut self, gpu: &Gpu, name: &str, layer: u32, finer: Option<(&Picture, u32)>) {
        let id = self.picture_id(name, false);
        self.finer.retain(|f| !(f.picture == id && f.layer == layer));
        let Some((picture, detail)) = finer else { return };
        if detail == 0 || detail > FINEST || picture.layers != 1 || picture.texels.len() != (picture.width * picture.height * 4) as usize {
            eprintln!("[gpu] a finer picture of {name}: one layer at a detail of 1 to {FINEST} is taken; this one is not");
            return;
        }
        let on_card = upload_picture(&gpu.device, &gpu.queue, &self.picture_layout, picture, name);
        self.finer.push(FinerPicture { picture: id, layer, group: on_card.group, detail });
    }

    /// The finer picture handed in for colour row `layer` of picture `id`: its number (`finer`) and its detail.
    pub fn finer_of(&self, id: PictureId, layer: u32) -> Option<(u32, u32)> {
        self.finer.iter().position(|f| f.picture == id && f.layer == layer).map(|i| (i as u32, self.finer[i].detail))
    }

    pub fn finer(&self, number: u32) -> Option<&FinerPicture> {
        self.finer.get(number as usize)
    }

    // ---- By name, asked once ----

    /// Mesh `name`'s id; asked for from the records the first time.
    pub fn mesh_id(&mut self, name: &str, ask: bool) -> MeshId {
        if let Some(&id) = self.mesh_names.get(name) {
            return id;
        }
        let id = MeshId(self.meshes.len() as u32);
        let name: Arc<str> = Arc::from(name);
        self.meshes.push(self.ask(Kind::Mesh, &name, ask));
        self.mesh_names.insert(name, id);
        id
    }

    /// Picture `name`'s id; asked for from the records the first time.
    pub fn picture_id(&mut self, name: &str, ask: bool) -> PictureId {
        if let Some(&id) = self.picture_names.get(name) {
            return id;
        }
        let id = PictureId(self.pictures.len() as u32);
        let name: Arc<str> = Arc::from(name);
        self.pictures.push(self.ask(Kind::Picture, &name, ask));
        self.picture_names.insert(name, id);
        id
    }

    /// Skeleton `name`'s id; asked for from the records the first time.
    pub fn skeleton_id(&mut self, name: &str, ask: bool) -> SkeletonId {
        if let Some(&id) = self.skeleton_names.get(name) {
            return id;
        }
        let id = SkeletonId(self.skeletons.len() as u32);
        let name: Arc<str> = Arc::from(name);
        self.skeletons.push(self.ask(Kind::Skeleton, &name, ask));
        self.skeleton_names.insert(name, id);
        id
    }

    /// A new name's slot: asked of the loader threads (`ask`; nothing more when a load asked it already: it is filed
    /// once brought), or left wanted for a record added by hand.
    fn ask<T>(&self, kind: Kind, name: &Arc<str>, ask: bool) -> Slot<T> {
        match (&self.loader, ask) {
            (Some(loader), true) => {
                loader.asks.ask_kind(kind, name, By::Drawing);
                Slot::Wanted
            }
            (None, true) => Slot::Missing,
            (_, false) => Slot::Wanted,
        }
    }

    /// The records' reader for the game's loads (none: no records folder).
    pub fn reader(&self) -> Option<Reader> {
        self.loader.as_ref().map(|l| l.asks.clone())
    }

    /// Part `part` of `mesh`, drawn from layer `layer` of `picture` (None: a white one, never cut), has no texel cut
    /// out where it lies, for every texel drawn (`solid_only` false) or its solid texels only. Checked once per part
    /// and mode; false while its picture is not in. The one picture whose layer the game picks a step (the drains' wave)
    /// clears the same texels on every layer (convert's `every_wave_layer_clears_the_same_texels`), so the first layer's
    /// answer is every layer's.
    pub fn part_whole(&self, mesh: &GpuMesh, part: usize, picture: Option<PictureId>, layer: u32, solid_only: bool) -> bool {
        let Some(id) = picture else { return !solid_only };
        let mode = solid_only as usize;
        let Some(check) = mesh.part_checks.get(part) else { return false };
        let known = check.get();
        if known & CHECKED[mode] != 0 {
            return known & WHOLE[mode] != 0;
        }
        let Some(picture) = self.picture(id) else { return false };
        let whole = mesh.part_places[part].is_some_and(|places| picture.all_drawn(layer, places, solid_only));
        check.set(known | CHECKED[mode] | if whole { WHOLE[mode] } else { 0 });
        whole
    }

    // ---- A check's (tools/drawn-check): a thing's name, and whether its record is there at all ----

    /// (The looks' grounding: gpu::ground.) Mesh `id`'s record read again whole (its corners, faces and materials), or
    /// the mesh added by hand; none when there is none (a mesh made in memory by a load is read from its bytes).
    pub fn mesh_record(&self, id: MeshId) -> Option<Mesh> {
        if let Some(m) = self.by_hand.get(&id) {
            return Some(m.clone());
        }
        let name = self.mesh_name(id)?;
        let made = self.loader.as_ref().and_then(|l| l.asks.0.made.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned());
        let bytes = match made {
            Some(b) => b.to_vec(),
            None => engine::named::file_of(self.records_dir.as_ref()?, name).and_then(std::fs::read).ok()?,
        };
        engine::named::decode(&bytes).ok()
    }

    /// Mesh `name`'s id, if it was ever asked for (nothing asked).
    /// How many meshes are known by name so far (asked for or not).
    pub fn meshes_known(&self) -> usize {
        self.meshes.len()
    }

    pub fn mesh_known(&self, name: &str) -> Option<MeshId> {
        self.mesh_names.get(name).copied()
    }

    /// Mesh `id`'s record when it is kept in memory (added by hand, or made by the loader): none for one read from
    /// the records' folder (read it there off the drawing's thread).
    pub fn mesh_in_memory(&self, id: MeshId) -> Option<Mesh> {
        if let Some(m) = self.by_hand.get(&id) {
            return Some(m.clone());
        }
        let name = self.mesh_name(id)?;
        let made = self.loader.as_ref().and_then(|l| l.asks.0.made.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned())?;
        engine::named::decode(&made).ok()
    }

    /// The records' folder (none: only what is added by hand).
    pub fn records_dir(&self) -> Option<&Path> {
        self.records_dir.as_deref()
    }

    /// Mesh `id`'s record name.
    pub fn mesh_name(&self, id: MeshId) -> Option<&str> {
        self.mesh_names.iter().find(|&(_, &m)| m == id).map(|(name, _)| &**name)
    }

    /// Picture `id`'s record name.
    pub fn picture_name(&self, id: PictureId) -> Option<&str> {
        self.picture_names.iter().find(|&(_, &p)| p == id).map(|(name, _)| &**name)
    }

    /// Mesh `id` has no record that could be read (never coming).
    pub fn no_mesh(&self, id: MeshId) -> bool {
        matches!(self.meshes.get(id.0 as usize), Some(Slot::Missing))
    }

    /// Picture `id` has no record that could be read (never coming).
    pub fn no_picture(&self, id: PictureId) -> bool {
        matches!(self.pictures.get(id.0 as usize), Some(Slot::Missing))
    }

    pub fn mesh(&self, id: MeshId) -> Option<&GpuMesh> {
        self.meshes.get(id.0 as usize)?.ready()
    }

    pub fn picture(&self, id: PictureId) -> Option<&GpuPicture> {
        self.pictures.get(id.0 as usize)?.ready()
    }

    pub fn skeleton(&self, id: SkeletonId) -> Option<&GpuSkeleton> {
        self.skeletons.get(id.0 as usize)?.ready()
    }

    /// The game's 2D picture `id`, if on the card.
    pub fn picture_2d(&self, id: TexId) -> Option<&GpuPicture> {
        self.pictures_2d.get(&id)
    }

    // ---- What the loader brought ----

    /// Everything the loader has brought (on the card already) filed under its id (never waits).
    pub fn receive(&mut self) {
        loop {
            let Some(loader) = &self.loader else { return };
            match loader.brought.try_recv() {
                Ok(brought) => self.take(brought),
                Err(_) => return,
            }
        }
    }

    /// Waits until nothing the drawing itself asked for (no load asked it) is still out (up to `deadline`), then files
    /// all that came: for a check's run and for tests. What the loads asked is waited for at the step boundary
    /// (`Reader`'s `settle`), never here. True when none is out.
    pub fn wait(&mut self, deadline: Duration) -> bool {
        let Some(loader) = &self.loader else { return self.waiting() == 0 };
        let (_, all) = loader.asks.wait(deadline, |a| a.out - a.for_loads);
        self.receive();
        all
    }

    /// What the loader brought filed under its name's id (a name first asked by the game's loads gets its id now).
    fn take(&mut self, (kind, name, record): (Kind, Arc<str>, Option<Brought>)) {
        let i = match kind {
            Kind::Mesh => self.mesh_id(&name, false).0,
            Kind::Picture => self.picture_id(&name, false).0,
            Kind::Skeleton => self.skeleton_id(&name, false).0,
        } as usize;
        let ready = match kind {
            Kind::Mesh => self.meshes[i].ready().is_some(),
            Kind::Picture => self.pictures[i].ready().is_some(),
            Kind::Skeleton => self.skeletons[i].ready().is_some(),
        };
        if ready {
            // Added by hand while it was being read: kept as it is (the one brought let go).
            return;
        }
        match (kind, record) {
            (Kind::Mesh, Some(Brought::Mesh(mesh, materials))) => {
                self.meshes[i] = Slot::Ready(self.with_materials(mesh, &materials));
            }
            (Kind::Picture, Some(Brought::Picture(picture))) => {
                self.pictures[i] = Slot::Ready(picture);
                self.uploads += 1;
            }
            (Kind::Skeleton, Some(Brought::Skeleton(skeleton))) => {
                self.skeletons[i] = Slot::Ready(skeleton);
                self.uploads += 1;
            }
            (Kind::Mesh, _) => self.meshes[i] = Slot::Missing,
            (Kind::Picture, _) => self.pictures[i] = Slot::Missing,
            (Kind::Skeleton, _) => self.skeletons[i] = Slot::Missing,
        }
    }

    // ---- The game's 2D pictures ----

    /// The canvas's picture changes since last time: each added picture put on the card once, each removed let go.
    /// Whether there was any.
    pub fn sync_2d(&mut self, gpu: &Gpu, textures: &mut Textures) -> bool {
        let mut any = false;
        for change in textures.take_changes() {
            any = true;
            match change {
                TextureChange::Added(id) => {
                    if let Some(p) = textures.get(id) {
                        // (Its texels written from where the game keeps them: a finer map's picture is tens of
                        // megabytes, and each copy on this thread is a part of a picture's time.)
                        let mut on_card = upload_texels(&gpu.device, &gpu.queue, &self.picture_layout, [p.width, p.height, 1], p.texels.as_flattened(), "2d picture");
                        on_card.detail = textures.detail(id);
                        self.pictures_2d.insert(id, on_card);
                        self.uploads += 1;
                    }
                }
                TextureChange::Removed(id) => {
                    self.pictures_2d.remove(&id);
                }
            }
        }
        any
    }

    // ---- Uploads ----

    /// `mesh` (on the card already) with its materials, their pictures found by name (each asked for the first time).
    fn with_materials(&mut self, mut mesh: GpuMesh, materials: &[Material]) -> GpuMesh {
        mesh.materials = materials
            .iter()
            .map(|m| GpuMaterial {
                picture: (!m.picture.is_empty()).then(|| self.picture_id(&m.picture, true)),
                layer: m.layer,
                blend: m.blend,
                see_through: m.see_through,
                dither: m.dither,
                ordered_at: m.ordered_at,
                flat: m.flat,
            })
            .collect();
        self.uploads += 1;
        mesh
    }
}

/// A face's fourth corner when it is a triangle (facing.wgsl `NO_CORNER`).
const NO_CORNER: u32 = u32::MAX;

/// The faces of `mesh` as the card draws them (facing.wgsl): its indices, which of its corners each corner on the card
/// is, and each card corner's face (a quad's four corners, a triangle's three and `NO_CORNER`). A quad is two triangles
/// one after the other in a part, 0-1-2 then 2-1-3 of its four corners (as the converter writes the game's quads:
/// convert's meshes.rs `halves`); any other triangle is a face of its own. Each corner on the card belongs to one face:
/// a corner a face shares with one before it is copied for it (the converter's meshes share none, so none is copied).
pub(crate) fn faces_of(mesh: &Mesh, corners: usize) -> (Vec<u32>, Vec<u32>, Vec<[u32; 4]>) {
    let mut indices = mesh.indices.clone();
    let mut source: Vec<u32> = (0..corners as u32).collect();
    let mut faces: Vec<[u32; 4]> = (0..corners as u32).map(|i| [i, i, i, NO_CORNER]).collect();
    let mut owned = vec![false; corners];
    for part in &mesh.parts {
        let end = (part.first as usize + part.count as usize).min(indices.len());
        let mut t = part.first as usize;
        while t + 3 <= end {
            let [a, b, c] = [indices[t], indices[t + 1], indices[t + 2]];
            let quad = t + 6 <= end && indices[t + 3] == c && indices[t + 4] == b;
            let span = if quad { 6 } else { 3 };
            let named: &[u32] = if quad { &[a, b, c, indices[t + 5]] } else { &[a, b, c] };
            if named.iter().any(|&i| i as usize >= corners) {
                t += span;
                continue;
            }
            // Its corners on the card, each its own (a shared one copied).
            let mut face = [NO_CORNER; 4];
            for (k, &i) in named.iter().enumerate() {
                face[k] = match named[..k].iter().position(|&j| j == i) {
                    Some(earlier) => face[earlier],
                    None if !owned[i as usize] => {
                        owned[i as usize] = true;
                        i
                    }
                    None => {
                        source.push(i);
                        faces.push([0; 4]);
                        (source.len() - 1) as u32
                    }
                };
            }
            for index in &mut indices[t..t + span] {
                let k = named.iter().position(|&j| j == *index).unwrap_or(0);
                *index = face[k];
            }
            for &corner in &face[..named.len()] {
                faces[corner as usize] = face;
            }
            t += span;
        }
    }
    (indices, source, faces)
}

/// `mesh` put on the card (its materials left for `Resources::with_materials`, which finds their pictures), with its
/// faces (`faces_of`) bound by `face_layout`.
fn mesh_on_card(device: &wgpu::Device, face_layout: &wgpu::BindGroupLayout, name: &str, mesh: &Mesh) -> GpuMesh {
    use wgpu::util::DeviceExt;
    let (drawn, source, faces) = faces_of(mesh, mesh.positions.len() / 3);
    let (flats, sheet_of, sheets) = flats_of(mesh);
    let mut bytes = Vec::with_capacity(source.len() * CORNER_BYTES as usize);
    for &i in &source {
        let i = i as usize;
        let three = |v: &[f32]| -> [f32; 3] { std::array::from_fn(|k| v.get(i * 3 + k).copied().unwrap_or(0.0)) };
        let corner = Corner {
            position: three(&mesh.positions),
            normal: three(&mesh.normals),
            place: std::array::from_fn(|k| mesh.places.get(i * 2 + k).copied().unwrap_or(0.0)),
            shade: std::array::from_fn(|k| mesh.colours.get(i * 4 + k).copied().unwrap_or(128)),
            bone: mesh.bones.get(i).copied().unwrap_or(0) as u32,
            stack: u32::from(mesh.stacks.get(i).copied().unwrap_or(0)) | sheet_of.get(i).copied().unwrap_or(0) << 8,
        };
        corner.write(&mut bytes);
    }
    if bytes.is_empty() {
        bytes.resize(CORNER_BYTES as usize, 0);
    }
    let mut index_bytes: Vec<u8> = drawn.iter().flat_map(|i| i.to_le_bytes()).collect();
    if index_bytes.is_empty() {
        index_bytes.resize(4, 0);
    }
    let mut face_bytes: Vec<u8> = faces.iter().flatten().flat_map(|i| i.to_le_bytes()).collect();
    if face_bytes.is_empty() {
        face_bytes.resize(16, 0);
    }
    let corners = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(name),
        contents: &bytes,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(name),
        contents: &index_bytes,
        usage: wgpu::BufferUsages::INDEX,
    });
    let face_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(name),
        contents: &face_bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let faces = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(name),
        layout: face_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: corners.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: face_buffer.as_entire_binding() },
        ],
    });
    let part_places = mesh
        .parts
        .iter()
        .map(|part| {
            let range = part.first as usize..(part.first as usize + part.count as usize).min(mesh.indices.len());
            let mut places: Option<[f32; 4]> = None;
            for &i in mesh.indices.get(range).unwrap_or(&[]) {
                let i = i as usize;
                let uv = [mesh.places.get(i * 2).copied().unwrap_or(0.0), mesh.places.get(i * 2 + 1).copied().unwrap_or(0.0)];
                let p = places.get_or_insert([uv[0], uv[1], uv[0], uv[1]]);
                *p = [p[0].min(uv[0]), p[1].min(uv[1]), p[2].max(uv[0]), p[3].max(uv[1])];
            }
            places
        })
        .collect();
    let part_bounds = mesh
        .parts
        .iter()
        .map(|part| {
            let range = part.first as usize..(part.first as usize + part.count as usize).min(mesh.indices.len());
            let mut bounds: Option<[f32; 6]> = None;
            for &i in mesh.indices.get(range).unwrap_or(&[]) {
                let p: [f32; 3] = std::array::from_fn(|k| mesh.positions.get(i as usize * 3 + k).copied().unwrap_or(0.0));
                let b = bounds.get_or_insert([p[0], p[1], p[2], p[0], p[1], p[2]]);
                *b = std::array::from_fn(|k| if k < 3 { b[k].min(p[k]) } else { b[k].max(p[k - 3]) });
            }
            bounds
        })
        .collect();
    GpuMesh {
        corners,
        indices,
        faces,
        parts: mesh.parts.clone(),
        materials: Vec::new(),
        bounds: mesh.bounds,
        own_bones: mesh.bones.iter().any(|&b| b != 0),
        part_places,
        flats,
        sheets,
        part_bounds,
        part_checks: mesh.parts.iter().map(|_| Cell::new(0)).collect(),
    }
}

/// Faces this near one plane's offset lie in it (metres): a twentieth of the game's unit (1/256 m), as the converter's
/// stacks take it (convert's meshes.rs `IN_PLANE`).
pub(crate) const IN_PLANE: f32 = 0.05 / 256.0;
/// Faces whose ways are at least this alike face one way (the cosine between them; the converter's `SAME_WAY`).
pub(crate) const SAME_WAY: f32 = 0.9999;

/// One plane faces of one mesh lie in (of one bone: 0 for a mesh that is not bent): the way its faces face (by their
/// corners' turn: a mesh's face is seen from that side only, Version 1's `faces_camera`), its offset, the box its
/// faces lie in, and its patches.
#[derive(Clone, Debug, PartialEq)]
pub struct Flat {
    pub bone: u16,
    pub normal: [f32; 3],
    pub offset: f32,
    pub bounds: [f32; 6],
    pub patches: Vec<Patch>,
    /// Within each sheet, each patch of a farther place in the order under each of a nearer place (the sheet, the
    /// farther patch's unit, the nearer's): moved over another thing's faces, a patch takes the nearer patches of its
    /// sheet with it, so the mesh's own order (its stacks) holds.
    pub layered: Vec<(u32, u32, u32)>,
}

/// Faces of one plane of a mesh that overlap one another, of one place in the game's drawing order (`MeshPart::behind`):
/// their unit (`sheet`: drawn nearer together over another thing's faces they lie on, renderer.rs `InPlane`, and nothing
/// else of the mesh with them), the sheet they are of (`group`: the faces overlapping in the plane, of every place in
/// the order; their stacks order them among themselves), their box and their highest stack (`Mesh::stacks`). Each
/// patch moves on its own: where a mesh's sheet lies across another's, each one's nearer layer over the other's
/// farther (the two chunks' floors at a seam, each one's grating over the other's sand), one move for a whole sheet
/// cannot give both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub sheet: u32,
    pub group: u32,
    pub behind: u8,
    pub bounds: [f32; 6],
    pub top: u8,
}

/// The step of a plane's offset where it is looked up (`plane_key`): four times `IN_PLANE`.
pub(crate) const PLANE_CELL: f32 = IN_PLANE * 4.0;

/// Where a plane is looked up: its way to a 64th and its offset to `PLANE_CELL`.
pub(crate) fn plane_key(normal: [f32; 3], offset: f32) -> [i32; 4] {
    let n = normal.map(|v| (v * 64.0).round() as i32);
    [n[0], n[1], n[2], (offset / PLANE_CELL).floor() as i32]
}

/// Whether two triangles of one plane overlap (not only touch): their corners on the plane's two widest axes, each
/// drawn in a hundredth towards its middle, apart along none of their edges (the converter's stacks' test).
pub(crate) fn triangles_overlap(normal: [f64; 3], a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> bool {
    let most = (0..3).max_by(|&i, &j| normal[i].abs().total_cmp(&normal[j].abs())).unwrap_or(0);
    let (u, v) = match most {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let flat = |t: &[[f64; 3]; 3]| {
        let t = t.map(|p| [p[u], p[v]]);
        let mid = [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0];
        t.map(|p| [mid[0] + (p[0] - mid[0]) * 0.99, mid[1] + (p[1] - mid[1]) * 0.99])
    };
    let (a, b) = (flat(a), flat(b));
    for t in [&a, &b] {
        for i in 0..3 {
            let (p, q) = (t[i], t[(i + 1) % 3]);
            let axis = [p[1] - q[1], q[0] - p[0]];
            let span = |s: &[[f64; 2]; 3]| {
                let d = s.map(|x| x[0] * axis[0] + x[1] * axis[1]);
                (d[0].min(d[1]).min(d[2]), d[0].max(d[1]).max(d[2]))
            };
            let ((a0, a1), (b0, b1)) = (span(&a), span(&b));
            if a1 <= b0 || b1 <= a0 {
                return false;
            }
        }
    }
    true
}

/// A mesh's planes (`GpuMesh::flats`), each with its patches: its triangles by bone and plane (faces turned the other
/// way in one plane are another: they are never seen together, so never tie), those of a plane that overlap one
/// another a sheet. A triangle whose corners are placed by more than one bone (a bent joint) lies in no fixed plane
/// and is left out. With each corner's sheet plus one (its first face's; 0 for a bent one) and how many sheets there
/// are.
pub(crate) fn flats_of(mesh: &Mesh) -> (Vec<Flat>, Vec<u32>, u32) {
    struct Tri {
        p: [[f64; 3]; 3],
        normal: [f64; 3],
        offset: f64,
        bone: u16,
        behind: u8,
        top: u8,
        bounds: [f32; 6],
        corners: [u32; 3],
    }
    let at = |i: u32| -> [f64; 3] { std::array::from_fn(|a| f64::from(mesh.positions.get(i as usize * 3 + a).copied().unwrap_or(0.0))) };
    let bone = |i: u32| mesh.bones.get(i as usize).copied().unwrap_or(0);
    let mut tris: Vec<Tri> = Vec::new();
    for part in &mesh.parts {
        let range = part.first as usize..(part.first as usize + part.count as usize).min(mesh.indices.len());
        for t in mesh.indices.get(range).unwrap_or(&[]).chunks_exact(3) {
            if bone(t[0]) != bone(t[1]) || bone(t[0]) != bone(t[2]) {
                continue;
            }
            let p = [at(t[0]), at(t[1]), at(t[2])];
            let (u, v) = (std::array::from_fn::<f64, 3, _>(|a| p[1][a] - p[0][a]), std::array::from_fn::<f64, 3, _>(|a| p[2][a] - p[0][a]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if length < 1e-12 {
                continue;
            }
            let normal = n.map(|c| c / length);
            let offset = normal[0] * p[0][0] + normal[1] * p[0][1] + normal[2] * p[0][2];
            let top = t.iter().map(|&i| mesh.stacks.get(i as usize).copied().unwrap_or(0)).max().unwrap_or(0);
            let bounds = std::array::from_fn(|k| {
                let v = p.iter().map(|c| c[k % 3] as f32);
                if k < 3 { v.fold(f32::INFINITY, f32::min) } else { v.fold(f32::NEG_INFINITY, f32::max) }
            });
            tris.push(Tri { p, normal, offset, bone: bone(t[0]), behind: part.behind, top, bounds, corners: [t[0], t[1], t[2]] });
        }
    }
    // The planes: triangles of one bone lying in one plane (a plane's cell and its neighbours'), and in each plane the
    // sheets: triangles overlapping one another.
    fn find(root: &mut [usize], mut a: usize) -> usize {
        while root[a] != a {
            root[a] = root[root[a]];
            a = root[a];
        }
        a
    }
    let key = |t: &Tri| plane_key(t.normal.map(|c| c as f32), t.offset as f32);
    let mut cells: std::collections::HashMap<[i32; 4], Vec<usize>> = std::collections::HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        cells.entry(key(t)).or_default().push(i);
    }
    let in_plane = |a: &Tri, b: &Tri| {
        a.bone == b.bone
            && a.normal[0] * b.normal[0] + a.normal[1] * b.normal[1] + a.normal[2] * b.normal[2] >= f64::from(SAME_WAY)
            && (a.offset - b.offset).abs() <= f64::from(IN_PLANE)
    };
    let (mut plane, mut sheet): (Vec<usize>, Vec<usize>) = ((0..tris.len()).collect(), (0..tris.len()).collect());
    let mut keys: Vec<&[i32; 4]> = cells.keys().collect();
    keys.sort();
    for k in keys {
        // The cell's triangles with the next cell's, swept along an axis the plane runs along (not its way's largest).
        let mut list: Vec<usize> = cells[k].clone();
        list.extend(cells.get(&[k[0], k[1], k[2], k[3] + 1]).map_or(&[][..], |v| v.as_slice()));
        let way = tris[list[0]].normal;
        let x = if way[0].abs() >= way[1].abs() && way[0].abs() >= way[2].abs() { 1 } else { 0 };
        list.sort_by(|&a, &b| tris[a].bounds[x].total_cmp(&tris[b].bounds[x]).then(a.cmp(&b)));
        list.dedup();
        // Each triangle joined to the first of the planes met so far it lies in (a cell holds few).
        let mut planes: Vec<usize> = Vec::new();
        for &i in &list {
            match planes.iter().find(|&&r| in_plane(&tris[r], &tris[i])) {
                Some(&r) => {
                    let (ra, rb) = (find(&mut plane, r), find(&mut plane, i));
                    plane[ra.max(rb)] = ra.min(rb);
                }
                None => planes.push(i),
            }
        }
        for (n, &i) in list.iter().enumerate() {
            for &j in &list[n + 1..] {
                let (a, b) = (&tris[i], &tris[j]);
                if b.bounds[x] >= a.bounds[x + 3] {
                    break;
                }
                if !in_plane(a, b) {
                    continue;
                }
                let apart = (0..3).any(|x| a.bounds[x] >= b.bounds[x + 3] || b.bounds[x] >= a.bounds[x + 3]) && {
                    // Flat across an axis, a box has no width there: apart only by more than the plane's reach.
                    (0..3).any(|x| a.bounds[x] > b.bounds[x + 3] + IN_PLANE || b.bounds[x] > a.bounds[x + 3] + IN_PLANE)
                };
                if !apart && triangles_overlap(a.normal, &a.p, &b.p) {
                    let (ra, rb) = (find(&mut sheet, i), find(&mut sheet, j));
                    sheet[ra.max(rb)] = ra.min(rb);
                }
            }
        }
    }
    // Numbered in the triangles' order: planes, sheets, and each sheet's patches (one per place in the order).
    let mut flats: Vec<Flat> = Vec::new();
    let (mut flat_of, mut sheet_of) = (std::collections::HashMap::new(), std::collections::HashMap::new());
    let mut patch_of: std::collections::HashMap<(usize, u8), (usize, usize)> = std::collections::HashMap::new();
    let mut corners = vec![0u32; mesh.positions.len() / 3];
    for i in 0..tris.len() {
        let (rp, rs) = (find(&mut plane, i), find(&mut sheet, i));
        let t = &tris[i];
        let f = *flat_of.entry(rp).or_insert_with(|| {
            flats.push(Flat { bone: t.bone, normal: t.normal.map(|c| c as f32), offset: t.offset as f32, bounds: t.bounds, patches: Vec::new(), layered: Vec::new() });
            flats.len() - 1
        });
        let next = sheet_of.len() as u32;
        let s = *sheet_of.entry(rs).or_insert(next);
        let flat = &mut flats[f];
        flat.bounds = std::array::from_fn(|k| if k < 3 { flat.bounds[k].min(t.bounds[k]) } else { flat.bounds[k].max(t.bounds[k]) });
        let unit = match patch_of.get(&(rs, t.behind)) {
            Some(&(pf, pp)) => {
                let patch = &mut flats[pf].patches[pp];
                patch.top = patch.top.max(t.top);
                patch.bounds = std::array::from_fn(|k| if k < 3 { patch.bounds[k].min(t.bounds[k]) } else { patch.bounds[k].max(t.bounds[k]) });
                patch.sheet
            }
            None => {
                let unit = patch_of.len() as u32;
                patch_of.insert((rs, t.behind), (f, flat.patches.len()));
                flat.patches.push(Patch { sheet: unit, group: s, behind: t.behind, bounds: t.bounds, top: t.top });
                unit
            }
        };
        for &c in &t.corners {
            if let Some(c) = corners.get_mut(c as usize).filter(|c| **c == 0) {
                *c = unit + 1;
            }
        }
    }
    // Within each sheet, each farther patch under each nearer one.
    for flat in &mut flats {
        for a in &flat.patches {
            for b in &flat.patches {
                if a.group == b.group && a.behind > b.behind {
                    flat.layered.push((a.group, a.sheet, b.sheet));
                }
            }
        }
    }
    let count = patch_of.len() as u32;
    (flats, corners, count)
}

/// `skeleton` kept, its rest pose put on the card.
fn skeleton_on_card(device: &wgpu::Device, name: &str, skeleton: &Skeleton) -> GpuSkeleton {
    use wgpu::util::DeviceExt;
    let mut bytes: Vec<u8> = skeleton.rest.iter().flat_map(|v| v.to_le_bytes()).collect();
    if bytes.is_empty() {
        bytes.resize(4, 0);
    }
    let rest = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(name),
        contents: &bytes,
        usage: wgpu::BufferUsages::STORAGE,
    });
    GpuSkeleton { parents: skeleton.parents.clone(), rest }
}

/// A picture put on the card as a texture array (one layer per colour row), with its bind group.
fn upload_picture(device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, picture: &Picture, name: &str) -> GpuPicture {
    upload_texels(device, queue, layout, [picture.width, picture.height, picture.layers], &picture.texels, name)
}

/// A picture of `size` (across, down, layers) on the card from its `texels`, four bytes each (missing ones clear),
/// written to the card from where they are (copied only when some are missing).
fn upload_texels(device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, size: [u32; 3], texels: &[u8], name: &str) -> GpuPicture {
    let (width, height) = (size[0].max(1), size[1].max(1));
    let layers = size[2].max(1);
    let size = wgpu::Extent3d { width, height, depth_or_array_layers: layers };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let whole = (width * height * layers * 4) as usize;
    let texels: std::borrow::Cow<'_, [u8]> = if texels.len() >= whole {
        texels[..whole].into()
    } else {
        let mut padded = texels.to_vec();
        padded.resize(whole, 0);
        padded.into()
    };
    queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(name),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
    });
    GpuPicture { group, width, height, layers, detail: [1, 1], marks: Arc::from(Vec::new()), solid_in: RefCell::default() }
}

impl GpuPicture {
    /// The picture's marks kept (a 3D picture's), from the texels as put on the card (missing ones clear).
    fn with_marks(mut self, picture: &Picture) -> GpuPicture {
        let whole = (self.width * self.height * self.layers) as usize;
        self.marks = (0..whole).map(|i| mark_of(picture.texels.get(i * 4 + 3).copied().unwrap_or(0))).collect::<Vec<u8>>().into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(corners: usize, indices: Vec<u32>, parts: &[(u32, u32)]) -> Mesh {
        let parts = parts.iter().map(|&(first, count)| MeshPart { material: 0, first, count, group: 0, behind: 0 }).collect();
        Mesh { positions: vec![0.0; corners * 3], indices, parts, ..Mesh::default() }
    }

    #[test]
    fn a_quad_is_one_face_and_a_triangle_another() {
        // A quad's halves 0-1-2 and 2-1-3 as the converter writes them, then a triangle of its own.
        let m = mesh(7, vec![0, 1, 2, 2, 1, 3, 4, 5, 6], &[(0, 9)]);
        let (indices, source, faces) = faces_of(&m, 7);
        assert_eq!(indices, m.indices);
        assert_eq!(source, (0..7).collect::<Vec<u32>>());
        for face in &faces[..4] {
            assert_eq!(*face, [0, 1, 2, 3]);
        }
        for face in &faces[4..] {
            assert_eq!(*face, [4, 5, 6, NO_CORNER]);
        }
    }

    #[test]
    fn a_shared_corner_is_copied() {
        // Two triangles in two parts naming corners 2 and 1 both: two faces, the second's shared corners copied.
        let m = mesh(4, vec![0, 1, 2, 2, 1, 3], &[(0, 3), (3, 3)]);
        let (indices, source, faces) = faces_of(&m, 4);
        assert_eq!(indices, vec![0, 1, 2, 4, 5, 3]);
        assert_eq!(source, vec![0, 1, 2, 3, 2, 1]);
        assert_eq!(faces[0], [0, 1, 2, NO_CORNER]);
        assert_eq!(faces[3], [4, 5, 3, NO_CORNER]);
        assert_eq!(faces[4], [4, 5, 3, NO_CORNER]);
    }
}
