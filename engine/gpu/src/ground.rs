// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The grounding's data (engine::looks; looks.wgsl `ground_at`, trace.wgsl): how open each place of a room or a model
//! is, traced once against the real shapes and kept in an atlas the pixels read.
//!
//! **The atlas.** Every face of a baked mesh has a chart of its own: a small rectangle of texels laid over the face
//! (a quad's four corners on its four corners, a triangle's three on three), one texel every `TEXEL` metres, with a
//! texel round it (`GUTTER`) so the atlas read between texels at the face's edge reads the face's own. Each of the
//! mesh's corners on the card gets its place in the atlas (`ground_places`, one per corner, read by its number in
//! `vs_mesh_looks`); the mesh's own records stay as they are. The meshes' corners are never shared between faces
//! (convert's meshes.rs), so a corner belongs to one chart.
//!
//! **The trace, once, at the disc's conversion** (`Baker`, app/src/grounding.rs; the owner's rule, Nov 16: traced to
//! find the look, then baked into the rooms so it is cheap). Each texel sends rays over the face's side (trace.wgsl
//! `cs_bake`) through a tree of boxes round the shapes near it (`Tree`): the room's own triangles and those of the
//! chunks round it on its map's grid within the sky's reach. Its rays start from sixteen places spread evenly over
//! the texel's own area, so a contact line thinner than a texel comes out even, not in beads; a start lying within
//! a shape (under a paper on the floor) is left out, and a texel all within takes its seen neighbours' value
//! (`objects::seen_spread`), so the read between texels carries nothing from under a face out beside it. The same rule
//! as the still models', from the same code: each texel traced round its corners' own facing, as the game lights it
//! and the yardstick traces it, and a room's small things (a lamp, a bottle, a cup) and the faces they darken charted
//! finer, by the thing's size and the gap between them (`rooms`). A shape that lets light through casts
//! nothing: a part the game draws flat (a lamp), a see-through face the game blends, and a triangle whose texels are
//! mostly cut out (a fence, leaves). Each room's charts are laid into a picture of its own and written with its
//! corners' places (`write_room`).
//!
//! **The still models, at the conversion too** (`objects`, the owner, Nov 22: "ray tracing will help us to find areas
//! to bake, and then we'll do it"): each placement the game's own code fixes (game::map::placements) traced with the
//! model standing there: its own faces, and the room faces within reach it darkens, at a finer texel
//! (`objects::texel_of`: 2 cm, a small model's finer by its size; a room face finer still under a part lying a little
//! over it, `objects::face_texel`, and at the finest of the models that darken it, `Baker::stands`), each in a file of
//! its own.
//!
//! **While playing nothing is traced** (`Ground::load`): a room's file is read off the drawing's thread when it first
//! shows, and its picture laid whole into the atlas (a room or two a frame). A model standing still where a placement
//! was baked has its file read off the drawing's thread and laid, and taken off the step it goes (`still`); a model
//! that moves has none. What is read off the drawing's thread is laid in the order it was asked for, never as the
//! threads hand it in (`lay_in_order`): where each chart lies in the atlas changes how its places round, so the atlas
//! is laid out alike, and the picture drawn the same, on every run. Characters ground what is near them live
//! (looks.wgsl `open_to_occluders`). What changes in a frame is written to the card once (`flush_texels`,
//! `flush_places`), so a large model laid never holds a frame up.
//!
//! **The atlas's room** (`atlas`): it grows to `atlas::MOST_LAYERS`, then empties the layer least lately drawn from
//! for what comes; what it held is read again when it is drawn again.
//!
//! **The yardstick** (`looks.grounding.reference`): every pixel's nearest opaque surface traced at once against
//! everything the frame draws (rooms, models and posed characters) with many rays; slow, for pictures only.
//!
//! Fixed numbers, ours: the texel (6 cm; a room's small thing's and the still models' its largest side over 24, 5 mm
//! at least, the still models' 2 cm at most), the rays (256 a texel, and a pixel of the yardstick), the sky's reach
//! (4 m), the atlas's layers (2048 texels a side, 8 at most), a chart's largest side (254 texels).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use engine::assets::Mesh;
use engine::scene::{Blend, Frame, Transform};

use crate::device::Gpu;
use crate::resources::{Marks, MeshId, Resources};

mod atlas;
mod objects;
mod rooms;
mod still;

pub use objects::{PlacementGround, RoomTake, placement_file, read_placement, write_placement};

/// Metres a texel of the atlas covers.
pub(crate) const TEXEL: f32 = 0.06;
const GUTTER: u32 = 1;
/// A chart's numbers as the trace reads them (trace.wgsl `CHART_WORDS`, four each): its corners, facing, place and layer,
/// then its corners' own facings (`chart`).
pub(crate) const CHART: usize = 44;
/// A chart's largest side (texels): a room's face (at 6 cm, 15 m) and a still model's own...
const LARGEST: u32 = 254;
/// ...and a room face charted again for the still models (at their texel, a few millimetres under a thing lying a
/// little above it: objects.rs `face_texel`): half a layer's side, so the face keeps the texel the rule gives it.
pub(crate) const LARGEST_AGAIN: u32 = SIDE / 2 - 2 * GUTTER;
const SIDE: u32 = 2048;
pub(crate) const BAKE_RAYS: u32 = 256;
pub(crate) const REFERENCE_RAYS: u32 = 256;
/// The open sky's reach (metres).
pub(crate) const SKY_REACH: f32 = 4.0;
/// How far down a face looks (its facing's downward share) past which it looks down, not level: as the trace counts a
/// ray rising (trace.wgsl `rays_from`, about 3 degrees).
const LEVEL: f32 = 0.05;

/// The meshes (rooms and still models, by name) whose faces of some parts (each a group and its picture's name) have
/// the roof over them fade as they look down (`Ground::mark_fading`); the app names them (app/src/grounding.rs).
pub type SkyFades<'a> = &'a [(&'a str, &'a [(u16, &'a str)])];

/// Of `fades`, mesh `name`'s parts (by its name's last part; none for a mesh it does not name).
pub(crate) fn fades_of<'a>(fades: SkyFades<'a>, name: &str) -> &'a [(u16, &'a str)] {
    let name = name.rsplit('/').next().unwrap_or(name);
    fades.iter().find(|(mesh, _)| *mesh == name).map_or(&[], |(_, parts)| *parts)
}
/// The reach the rooms are traced to at the disc's conversion (app/src/grounding.rs), and the still models with them
/// (metres: the owner's accepted Recommended, Nov 16).
pub const REACH: f32 = 1.5;
/// The most texels traced in one go (each go its own submission, so no one runs long on the card).
const JOBS_A_GO: u32 = 1 << 17;
/// Of a triangle's texels, the share cut out past which it casts nothing.
const CUT_OUT: f32 = 0.3;
/// A room whose charts do not fit one picture has its texels finer than `TEXEL` made this much coarser, again until
/// they fit (`Ground::bake_room`).
const COARSER: f32 = 1.25;

// ---- The tree of boxes ----

/// A tree of boxes round triangles, as the card reads it (trace.wgsl `nearest`): each node two rows of four whole
/// numbers, its box's least corner (a float's bits each) with its first child (an inner node: the two children side by
/// side) or first triangle, and its most corner with its triangles' count (0: an inner node); each triangle three rows,
/// a corner and its two edges from it.
#[derive(Default)]
pub(crate) struct Tree {
    pub nodes: Vec<[u32; 8]>,
    pub triangles: Vec<[f32; 12]>,
}

const LEAF: usize = 4;
const BINS: usize = 12;

fn grow(b: &mut [f32; 6], p: [f32; 3]) {
    for k in 0..3 {
        b[k] = b[k].min(p[k]);
        b[k + 3] = b[k + 3].max(p[k]);
    }
}

const EMPTY: [f32; 6] = [f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];

fn area(b: &[f32; 6]) -> f32 {
    let d = [(b[3] - b[0]).max(0.0), (b[4] - b[1]).max(0.0), (b[5] - b[2]).max(0.0)];
    d[0] * d[1] + d[1] * d[2] + d[2] * d[0]
}

/// A node: its box, its first child or triangle, and its triangles' count.
fn node(b: [f32; 6], first: u32, count: u32) -> [u32; 8] {
    [b[0].to_bits(), b[1].to_bits(), b[2].to_bits(), first, b[3].to_bits(), b[4].to_bits(), b[5].to_bits(), count]
}

impl Tree {
    /// The tree of `triangles` (three corners each, metres), split where the boxes' surface is least (in bins); their
    /// lit sides not known.
    pub fn of(triangles: &[[[f32; 3]; 3]]) -> Tree {
        Tree::of_sided(triangles, &[])
    }

    /// The tree of `triangles` with each one's lit side (`sides`, as `Shapes::sides`; none: not known), so the trace
    /// knows a place that lies within a shape (trace.wgsl `WITHIN`).
    pub fn of_sided(triangles: &[[[f32; 3]; 3]], sides: &[f32]) -> Tree {
        let mut tree = Tree::default();
        if triangles.is_empty() {
            // One empty leaf: every ray meets nothing.
            tree.nodes.push(node([0.0, 0.0, 0.0, -1.0, -1.0, -1.0], 0, 0));
            return tree;
        }
        let boxes: Vec<[f32; 6]> = triangles
            .iter()
            .map(|t| {
                let mut b = EMPTY;
                t.iter().for_each(|&p| grow(&mut b, p));
                b
            })
            .collect();
        let middles: Vec<[f32; 3]> = boxes.iter().map(|b| [(b[0] + b[3]) / 2.0, (b[1] + b[4]) / 2.0, (b[2] + b[5]) / 2.0]).collect();
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        tree.nodes.push([0; 8]);
        let mut stack = vec![(0usize, 0usize, order.len())];
        while let Some((at, start, end)) = stack.pop() {
            let mut bounds = EMPTY;
            let mut spread = EMPTY;
            for &i in &order[start..end] {
                let b = &boxes[i as usize];
                grow(&mut bounds, [b[0], b[1], b[2]]);
                grow(&mut bounds, [b[3], b[4], b[5]]);
                grow(&mut spread, middles[i as usize]);
            }
            let n = end - start;
            let leaf = |tree: &mut Tree| {
                tree.nodes[at] = node(bounds, start as u32, n as u32);
            };
            if n <= LEAF {
                leaf(&mut tree);
                continue;
            }
            // The widest way the middles spread.
            let axis = (0..3).max_by(|&a, &b| (spread[a + 3] - spread[a]).total_cmp(&(spread[b + 3] - spread[b]))).unwrap_or(0);
            let (lo, hi) = (spread[axis], spread[axis + 3]);
            let mut mid = start + n / 2;
            if hi - lo > 1e-6 {
                let bin_of = |i: u32| (((middles[i as usize][axis] - lo) / (hi - lo) * BINS as f32) as usize).min(BINS - 1);
                let mut bins = [(EMPTY, 0usize); BINS];
                for &i in &order[start..end] {
                    let k = bin_of(i);
                    let b = &boxes[i as usize];
                    grow(&mut bins[k].0, [b[0], b[1], b[2]]);
                    grow(&mut bins[k].0, [b[3], b[4], b[5]]);
                    bins[k].1 += 1;
                }
                let mut best = (f32::INFINITY, 0usize);
                for split in 1..BINS {
                    let (mut left, mut right) = (EMPTY, EMPTY);
                    let (mut nl, mut nr) = (0, 0);
                    for (k, (b, c)) in bins.iter().enumerate() {
                        let side = if k < split { (&mut left, &mut nl) } else { (&mut right, &mut nr) };
                        if *c > 0 {
                            grow(side.0, [b[0], b[1], b[2]]);
                            grow(side.0, [b[3], b[4], b[5]]);
                            *side.1 += c;
                        }
                    }
                    if nl == 0 || nr == 0 {
                        continue;
                    }
                    let cost = area(&left) * nl as f32 + area(&right) * nr as f32;
                    if cost < best.0 {
                        best = (cost, split);
                    }
                }
                if best.1 > 0 {
                    let slice = &mut order[start..end];
                    let mut i = 0;
                    for j in 0..slice.len() {
                        if bin_of(slice[j]) < best.1 {
                            slice.swap(i, j);
                            i += 1;
                        }
                    }
                    if i > 0 && i < n {
                        mid = start + i;
                    }
                }
            } else if n <= LEAF * 4 {
                leaf(&mut tree);
                continue;
            }
            if mid == start + n / 2 && hi - lo > 1e-6 {
                order[start..end].sort_by(|&a, &b| middles[a as usize][axis].total_cmp(&middles[b as usize][axis]));
            }
            let first = tree.nodes.len();
            tree.nodes.push([0; 8]);
            tree.nodes.push([0; 8]);
            tree.nodes[at] = node(bounds, first as u32, 0);
            stack.push((first, start, mid));
            stack.push((first + 1, mid, end));
        }
        tree.triangles = order
            .iter()
            .map(|&i| {
                let [a, b, c] = triangles[i as usize];
                let side = sides.get(i as usize).copied().unwrap_or(0.0);
                [a[0], a[1], a[2], side, b[0] - a[0], b[1] - a[1], b[2] - a[2], 0.0, c[0] - a[0], c[1] - a[1], c[2] - a[2], 0.0]
            })
            .collect();
        tree
    }

    fn bytes(&self) -> (Vec<u8>, Vec<u8>) {
        let nodes = self.nodes.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let mut triangles: Vec<u8> = self.triangles.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        if triangles.is_empty() {
            triangles.resize(48, 0);
        }
        (nodes, triangles)
    }
}

// ---- A mesh's faces and casting triangles ----

/// A mesh as the grounding reads it from its record: its faces as the card draws them and the triangles that cast.
pub(crate) struct Shapes {
    /// Each face: its corners on the card (a triangle's fourth `None`), places (mesh metres) and facing.
    pub faces: Vec<Face>,
    /// The corners on the card.
    pub corners: usize,
    /// The triangles that cast (mesh metres).
    pub casting: Vec<[[f32; 3]; 3]>,
    /// Each casting triangle's lit side (its face's corners' side): 1 the side its edges' cross points to, -1 the other.
    pub sides: Vec<f32>,
    pub bounds: [f32; 6],
}

impl Shapes {
    /// The casting triangles placed at `world`, each with its lit side (turned over with a mirroring place).
    pub fn placed(&self, world: &Transform) -> impl Iterator<Item = ([[f32; 3]; 3], f32)> + '_ {
        let r = &world.rotation;
        let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
            + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
        let turn = if det < 0.0 { -1.0 } else { 1.0 };
        let world = *world;
        self.casting.iter().zip(&self.sides).map(move |(t, s)| (t.map(|p| moved(&world, p)), s * turn))
    }
}

#[derive(Clone)]
pub(crate) struct Face {
    pub corners: [u32; 4],
    /// The mesh's part it is drawn in (its group and material).
    pub part: u32,
    pub quad: bool,
    pub places: [[f32; 3]; 4],
    pub facing: [f32; 3],
    /// Each corner's own facing, one long (as the drawing spreads it over the face; a triangle's fourth the first's).
    pub normals: [[f32; 3]; 4],
}

/// How a mesh's material casts, as the grounding reads it: a part drawn flat (a lamp) casts nothing, a see-through
/// part the game blends casts nothing, and a triangle mostly cut out of its picture (`cut`: the picture's marks and
/// the material's layer) casts nothing.
#[derive(Clone)]
pub(crate) struct Surface {
    pub flat: bool,
    pub blended: bool,
    pub cut: Option<(Marks, u32)>,
}

/// Mesh `id`'s materials as the grounding reads them (`Surface`); none while it or a picture they need is not in.
pub(crate) fn surfaces(id: MeshId, resources: &Resources) -> Option<Vec<Surface>> {
    let gpu_mesh = resources.mesh(id)?;
    gpu_mesh
        .materials
        .iter()
        .map(|m| {
            let cut = match m.picture {
                Some(pid) => match resources.picture(pid) {
                    Some(p) => Some((p.marks(), m.layer)),
                    None if resources.no_picture(pid) => None,
                    None => return None,
                },
                None => None,
            };
            Some(Surface { flat: m.flat, blended: m.see_through && m.blend != Blend::Opaque, cut })
        })
        .collect()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn moved(t: &Transform, p: [f32; 3]) -> [f32; 3] {
    let r = &t.rotation;
    std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + t.translation[i])
}

impl Shapes {
    /// The faces and casting triangles of `mesh`, its materials read as `surfaces` (`surfaces`).
    pub fn of(mesh: &Mesh, surfaces: &[Surface]) -> Shapes {
        let (indices, source, card_faces) = crate::resources::faces_of(mesh, mesh.positions.len() / 3);
        let place = |i: u32| -> [f32; 3] {
            let s = source[i as usize] as usize;
            std::array::from_fn(|k| mesh.positions.get(s * 3 + k).copied().unwrap_or(0.0))
        };
        let normal = |i: u32| -> [f32; 3] {
            let s = source[i as usize] as usize;
            std::array::from_fn(|k| mesh.normals.get(s * 3 + k).copied().unwrap_or(0.0))
        };
        let uv = |i: u32| -> [f32; 2] {
            let s = source[i as usize] as usize;
            std::array::from_fn(|k| mesh.places.get(s * 2 + k).copied().unwrap_or(0.0))
        };
        let mut faces = Vec::new();
        let mut casting = Vec::new();
        let mut sides = Vec::new();
        for (part_no, part) in mesh.parts.iter().enumerate() {
            let surface = surfaces.get(part.material as usize);
            let flat = surface.is_some_and(|m| m.flat);
            let blended = surface.is_some_and(|m| m.blended);
            let cut = surface.and_then(|m| m.cut.as_ref());
            let end = (part.first + part.count).min(indices.len() as u32);
            let mut t = part.first;
            while t + 3 <= end {
                let i = &indices[t as usize..];
                let face = card_faces[i[0] as usize];
                let quad = face[3] != u32::MAX && t + 6 <= end && i[3] == i[2] && i[4] == i[1];
                let span: u32 = if quad { 6 } else { 3 };
                if !flat {
                    let corners = if quad { [i[0], i[1], i[2], i[5]] } else { [i[0], i[1], i[2], u32::MAX] };
                    let places: [[f32; 3]; 4] = std::array::from_fn(|k| if k < 3 || quad { place(corners[k]) } else { place(corners[0]) });
                    let mut n = [0.0f32; 3];
                    let mut normals = [[0.0f32; 3]; 4];
                    for k in 0..(if quad { 4 } else { 3 }) {
                        let m = normal(corners[k]);
                        n = [n[0] + m[0], n[1] + m[1], n[2] + m[2]];
                        let l = length(m);
                        normals[k] = if l > 0.0 { m.map(|v| v / l) } else { m };
                    }
                    if !quad {
                        normals[3] = normals[0];
                    }
                    let mut facing = cross(sub(places[1], places[0]), sub(places[2], places[0]));
                    let fl = length(facing);
                    if fl > 1e-9 {
                        facing = facing.map(|v| v / fl);
                        // Turned to the corners' own facing (the side the game lights).
                        if facing[0] * n[0] + facing[1] * n[1] + facing[2] * n[2] < 0.0 {
                            facing = facing.map(|v| -v);
                        }
                    } else {
                        let l = length(n).max(1e-9);
                        facing = n.map(|v| v / l);
                    }
                    faces.push(Face { corners, part: part_no as u32, quad, places, facing, normals });
                    // Its triangles cast, unless the light passes it.
                    if !blended {
                        // (A triangle alone at the mesh's end has no second.)
                        let second = if quad { [i[3], i[4], i[5]] } else { [i[0], i[1], i[2]] };
                        for tri in [[i[0], i[1], i[2]], second].iter().take(span as usize / 3) {
                            let share = match cut {
                                Some((marks, layer)) => {
                                    let uvs = tri.map(uv);
                                    let rect = [
                                        uvs.iter().map(|u| u[0]).fold(f32::INFINITY, f32::min),
                                        uvs.iter().map(|u| u[1]).fold(f32::INFINITY, f32::min),
                                        uvs.iter().map(|u| u[0]).fold(f32::NEG_INFINITY, f32::max),
                                        uvs.iter().map(|u| u[1]).fold(f32::NEG_INFINITY, f32::max),
                                    ];
                                    marks.clear_share(*layer, rect)
                                }
                                None => 0.0,
                            };
                            if share <= CUT_OUT {
                                let t = tri.map(place);
                                let edges = cross(sub(t[1], t[0]), sub(t[2], t[0]));
                                casting.push(t);
                                sides.push(if edges[0] * facing[0] + edges[1] * facing[1] + edges[2] * facing[2] < 0.0 { -1.0 } else { 1.0 });
                            }
                        }
                    }
                }
                t += span;
            }
        }
        Shapes { faces, corners: source.len(), casting, sides, bounds: mesh.bounds }
    }
}

// ---- The atlas ----

/// A charted mesh: where its corners' places begin among the places (in corners), its charts (as the trace reads them)
/// and their texels.
struct Baked {
    places_at: u32,
    charts: Vec<[f32; CHART]>,
    jobs: Vec<[u32; 2]>,
}

/// What a frame's room or model is baked by: its mesh and, for a room, its place (a model is baked in its own place).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    mesh: MeshId,
    at: [i32; 3],
}

/// The grounding's store on the card: the atlas, the corners' places, the bakes, and the tracing's pipelines.
pub(crate) struct Ground {
    pub atlas: wgpu::Texture,
    pub atlas_view: wgpu::TextureView,
    /// Which layer of the atlas holds what, and when each was last drawn from (`atlas`).
    room: atlas::Atlas<Owner>,
    /// The frames drawn.
    frame: u64,
    /// The corners' places (four floats each), on the card and kept here, and their runs taken and free.
    pub places: wgpu::Buffer,
    places_bytes: Vec<u8>,
    places_room: u64,
    /// The places' bytes changed since they were last written to the card (written once a frame: `flush_places`).
    places_changed: Vec<std::ops::Range<usize>>,
    /// Texels to write into the atlas with the frame's others (`flush_texels`): where, the size, the texels.
    texels_waiting: Vec<([u32; 3], [u32; 2], Vec<u8>)>,
    blocks: atlas::Blocks,
    baked: HashMap<Key, Baked>,
    /// The meshes' records as the grounding reads them (by id).
    shapes: HashMap<MeshId, Option<Arc<Shapes>>>,
    /// Each room's faces' texels where it stands (`rooms::face_texels`; the disc's conversion).
    room_texels: HashMap<Key, Arc<Vec<f32>>>,
    bake_pipeline: wgpu::ComputePipeline,
    reference_pipeline: wgpu::ComputePipeline,
    numbers: wgpu::Buffer,
    /// The places grew (the looks' group is made again).
    pub grew: bool,
    /// Each room's baked grounding by its mesh's name (`RoomAt`), and the rooms read waiting for room in the atlas.
    rooms: HashMap<String, RoomAt>,
    waiting: Vec<(String, RoomGround)>,
    /// The rooms read off the drawing's thread, as they come in, each with the number it was asked with.
    arrived: (std::sync::mpsc::Sender<(u64, String, Option<RoomGround>)>, std::sync::mpsc::Receiver<(u64, String, Option<RoomGround>)>),
    /// What came in off the drawing's thread (rooms and still placements read) by the number it was asked with, laid in
    /// that order (`lay_in_order`); the number the next ask takes, and the next to lay.
    came: BTreeMap<u64, Came>,
    next_ask: u64,
    next_lay: u64,
    /// The still models' grounding (`still`).
    still: still::Still,
}

/// What owns a chart in the atlas: a conversion's bake, a room, a still placement, or a room face charted again for
/// the still models on it.
#[derive(Clone, Debug, PartialEq)]
enum Owner {
    Bake,
    Room(String),
    Placement(still::Key),
    Face(Arc<str>, u32),
}

/// What came in off the drawing's thread: a room's file read (none: no file for it), or a still placement read.
enum Came {
    Room(String, Option<RoomGround>),
    Still(still::Done),
}

/// A room's baked grounding in the drawing: asked for (the frame it was last drawn in), laid (where its places begin,
/// how many, its layer), or none for it (no file).
#[derive(Clone, Copy, Debug, PartialEq)]
enum RoomAt {
    Asked(u64),
    In { places: u32, count: u32, layer: u32 },
    None,
}

/// A room's grounding as the disc's conversion bakes it (`Ground::bake_room`): its charts' picture (`width` by
/// `height` texels, two bytes each as baked and written: how open to contact, how open to the sky; four once read for
/// the drawing, as the atlas takes them) and each of its mesh's corners' place in that picture (texels).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomGround {
    pub width: u32,
    pub height: u32,
    pub texels: Vec<u8>,
    pub places: Vec<[f32; 2]>,
}

/// The disc's conversion's baker (app/src/grounding.rs): each room's grounding traced once on the card, against its
/// neighbours, and handed back to be written to the records (`write_room`).
pub struct Baker {
    gpu: Gpu,
    resources: Resources,
    ground: Ground,
    /// The finest texel of the still models that darken each room face (`stands`).
    finer: objects::FaceTexels,
}

impl Baker {
    /// A baker on the card with no window, reading the records under `records`.
    pub fn new(records: &std::path::Path) -> Result<Baker, String> {
        let gpu = Gpu::headless().map_err(|e| e.to_string())?;
        let resources = Resources::new(&gpu, Some(records));
        let ground = Ground::new(&gpu);
        Ok(Baker { gpu, resources, ground, finer: objects::FaceTexels::new() })
    }

    /// Room `room` (its mesh's name and its place in the world) traced against itself and its neighbours `near`
    /// within `reach`, the roof over its faces of the parts `fades` names for it fading as they look down
    /// (`Ground::mark_fading`): none when its records never come in (within `wait`), or its charts do not fit one
    /// picture.
    pub fn bake(&mut self, room: (&str, Transform), near: &[(&str, Transform)], reach: f32, wait: std::time::Duration, fades: SkyFades) -> Option<RoomGround> {
        let fades = fades_of(fades, room.0);
        let id = self.resources.mesh_id(room.0, true);
        let near: Vec<(MeshId, Transform)> = near.iter().map(|(n, w)| (self.resources.mesh_id(n, true), *w)).collect();
        let started = std::time::Instant::now();
        loop {
            let all = self.resources.wait(std::time::Duration::from_millis(250));
            let ready = self.resources.mesh(id).is_some() && near.iter().all(|(m, _)| self.resources.mesh(*m).is_some() || self.resources.no_mesh(*m));
            if ready && all {
                // (Its shapes: none while a picture they need is not in.)
                if let Some(r) = self.ground.bake_room(&self.gpu, &self.resources, (id, &room.1), &near, reach, fades) {
                    return Some(r);
                }
                if self.ground.shapes_of(id, &self.resources).is_some() {
                    return None;
                }
            }
            if self.resources.no_mesh(id) || started.elapsed() > wait {
                return None;
            }
        }
    }
}

impl Baker {
    /// (Before the still models' bakes, each once.) Still model `model` (its mesh's name and its place in the world)
    /// will stand among the rooms `rooms` (each its mesh's name and place): each room face it darkens within `reach`
    /// is charted, in every still model's bake that darkens it, at the finest of their texels, so their takes of it
    /// are alike and are laid together while playing. False: its records never come in (within `wait`).
    pub fn stands(&mut self, model: (&str, Transform), rooms: &[(&str, Transform)], reach: f32, wait: std::time::Duration) -> bool {
        let Some(faces) = self.placement_in(model, rooms, wait, |ground, _, resources, _, id, present| ground.faces_darkened(resources, (id, &model.1), present, reach)) else {
            return false;
        };
        for (face, texel) in faces {
            let t = self.finer.entry(face).or_insert(texel);
            *t = t.min(texel);
        }
        true
    }

    /// Whether the last bake (a room's or a still model's) had the roof over any of its faces fade as it looks down
    /// (`Ground::mark_fading`): one that had none is the bake as it was before the bus's roof.
    pub fn faded(&self) -> bool {
        self.ground.faded()
    }

    /// Still model `model` (its mesh's name and its place in the world) traced standing among the rooms `rooms` (each
    /// its mesh's name and place) within `reach`, the roof over the faces of the parts `fades` names (its own, and the
    /// rooms' it darkens) fading as they look down (`Ground::mark_fading`): none when the records never come in (within
    /// `wait`), or its charts do not fit the atlas.
    pub fn bake_placement(&mut self, model: (&str, Transform), rooms: &[(&str, Transform)], reach: f32, wait: std::time::Duration, fades: SkyFades) -> Option<PlacementGround> {
        let own = fades_of(fades, model.0);
        self.placement_in(model, rooms, wait, |ground, gpu, resources, finer, id, present| ground.bake_placement(gpu, resources, (id, &model.1), present, reach, finer, (own, fades)))
    }

    /// `go` with still model `model`'s mesh and the rooms among `rooms` whose mesh is in, once their records are in
    /// (within `wait`), tried until it answers or it is known it never will (every shape it needs is in).
    fn placement_in<T>(
        &mut self,
        model: (&str, Transform),
        rooms: &[(&str, Transform)],
        wait: std::time::Duration,
        go: impl Fn(&mut Ground, &Gpu, &Resources, &objects::FaceTexels, MeshId, &[(MeshId, Transform, String)]) -> Option<T>,
    ) -> Option<T> {
        let id = self.resources.mesh_id(model.0, true);
        let rooms: Vec<(MeshId, Transform, String)> = rooms.iter().map(|(n, w)| (self.resources.mesh_id(n, true), *w, n.to_string())).collect();
        let started = std::time::Instant::now();
        loop {
            let all = self.resources.wait(std::time::Duration::from_millis(250));
            let ready = self.resources.mesh(id).is_some() && rooms.iter().all(|(m, _, _)| self.resources.mesh(*m).is_some() || self.resources.no_mesh(*m));
            if ready && all {
                let present: Vec<(MeshId, Transform, String)> = rooms.iter().filter(|(m, _, _)| self.resources.mesh(*m).is_some()).cloned().collect();
                if let Some(p) = go(&mut self.ground, &self.gpu, &self.resources, &self.finer, id, &present) {
                    return Some(p);
                }
                if self.ground.shapes_of(id, &self.resources).is_some() && present.iter().all(|(m, _, _)| self.ground.shapes_of(*m, &self.resources).is_some()) {
                    return None;
                }
            }
            if self.resources.no_mesh(id) || started.elapsed() > wait {
                return None;
            }
        }
    }
}

/// The rooms laid into the atlas at most each frame (each a picture's upload).
const LOADS_A_FRAME: usize = 1;
/// A room read and waiting for room in the atlas is let go when it has not been drawn for this many frames (asked
/// again when it is).
const WAITS: u64 = 120;
/// The baked grounding's file's first bytes and its version (the bake's numbers: `TEXEL`, `BAKE_RAYS`, the reach).
const ROOM_MAGIC: &[u8; 8] = b"GROUND01";

/// The file of room `mesh`'s baked grounding under the records' folder `records` (`grounding/<its name>.bin`).
pub fn room_file(records: &std::path::Path, mesh: &str) -> std::path::PathBuf {
    let name = mesh.rsplit('/').next().unwrap_or(mesh);
    records.join("grounding").join(format!("{name}.bin"))
}

/// A room's baked grounding written (compressed) to `path`.
pub fn write_room(path: &std::path::Path, room: &RoomGround) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(16 + room.texels.len() + room.places.len() * 8);
    for v in [room.width, room.height, room.places.len() as u32] {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    raw.extend_from_slice(&room.texels);
    for p in &room.places {
        raw.extend_from_slice(&p[0].to_le_bytes());
        raw.extend_from_slice(&p[1].to_le_bytes());
    }
    let mut file = ROOM_MAGIC.to_vec();
    file.extend(zstd::encode_all(&raw[..], 9)?);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, file)
}

/// A room's baked grounding read from `path` (none: no file, or not this bake's).
pub fn read_room(path: &std::path::Path) -> Option<RoomGround> {
    let file = std::fs::read(path).ok()?;
    let raw = zstd::decode_all(file.strip_prefix(&ROOM_MAGIC[..])?).ok()?;
    let word = |at: usize| raw.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (width, height, corners) = (word(0)?, word(4)?, word(8)? as usize);
    let texels = raw.get(12..12 + (width * height * 2) as usize)?.to_vec();
    let at = 12 + texels.len();
    let places = (0..corners)
        .map(|i| {
            let f = |k: usize| raw.get(at + i * 8 + k * 4..at + i * 8 + k * 4 + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            Some([f(0)?, f(1)?])
        })
        .collect::<Option<Vec<_>>>()?;
    Some(RoomGround { width, height, texels, places })
}

const PLACE_BYTES: u64 = 16;

fn storage(gpu: &Gpu, label: &str, bytes: &[u8]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: if bytes.is_empty() { &[0u8; 16] } else { bytes },
        usage: wgpu::BufferUsages::STORAGE,
    })
}

impl Ground {
    pub fn new(gpu: &Gpu) -> Ground {
        let layers = 2;
        let (atlas, atlas_view) = Self::atlas(gpu, layers);
        let places_room = 1 << 20;
        let places = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ground places"),
            size: places_room,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("trace"),
            source: wgpu::ShaderSource::Wgsl(include_str!("trace.wgsl").into()),
        });
        let compute = |entry: &str| {
            gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let numbers = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("trace numbers"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ground {
            atlas,
            atlas_view,
            room: atlas::Atlas::new(layers, atlas::MOST_LAYERS),
            frame: 0,
            places,
            places_bytes: Vec::new(),
            places_room,
            places_changed: Vec::new(),
            texels_waiting: Vec::new(),
            blocks: atlas::Blocks::default(),
            baked: HashMap::new(),
            shapes: HashMap::new(),
            room_texels: HashMap::new(),
            bake_pipeline: compute("cs_bake"),
            reference_pipeline: compute("cs_reference"),
            numbers,
            grew: true,
            rooms: HashMap::new(),
            waiting: Vec::new(),
            arrived: std::sync::mpsc::channel(),
            came: BTreeMap::new(),
            next_ask: 0,
            next_lay: 0,
            still: still::Still::default(),
        }
    }

    fn atlas(gpu: &Gpu, layers: u32) -> (wgpu::Texture, wgpu::TextureView) {
        let atlas = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ground atlas"),
            size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = atlas.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        (atlas, view)
    }

    /// The shapes of mesh `id` (its record read once), none while a picture it needs is not in.
    fn shapes_of(&mut self, id: MeshId, resources: &Resources) -> Option<Arc<Shapes>> {
        if let Some(Some(s)) = self.shapes.get(&id) {
            return Some(s.clone());
        }
        if let Some(None) = self.shapes.get(&id) {
            return None;
        }
        if resources.mesh(id).is_none() {
            // Not in yet (asked again when it is), or never coming.
            if resources.no_mesh(id) {
                self.shapes.insert(id, None);
            }
            return None;
        }
        // (None while a picture it needs is not in: asked again then.)
        let surfaces = surfaces(id, resources)?;
        let Some(mesh) = resources.mesh_record(id) else {
            self.shapes.insert(id, None);
            return None;
        };
        let shapes = Arc::new(Shapes::of(&mesh, &surfaces));
        self.shapes.insert(id, Some(shapes.clone()));
        Some(shapes)
    }

    /// Room `id` placed at `world`: its key, and its faces' texels (`rooms::face_texels`, worked once).
    fn room_texels(&mut self, id: MeshId, world: &Transform, shapes: &Shapes) -> (Key, Arc<Vec<f32>>) {
        let key = Key { mesh: id, at: world.translation.map(|v| (v * 1000.0).round() as i32) };
        let texels = self.room_texels.entry(key).or_insert_with(|| Arc::new(rooms::face_texels(shapes, world))).clone();
        (key, texels)
    }

    /// Faces `faces` of a mesh of `corners` corners placed at `world` charted under `key` in the world, face `i` a
    /// texel every `texel(i)` metres (a chart's side at most `largest`, its texel coarser past that): each face's chart
    /// laid in the atlas, its texels the jobs to trace, and the corners' places after the others. Each texel is traced
    /// round its corners' own facing there, as the game lights it and the yardstick traces it.
    #[allow(clippy::too_many_arguments)]
    fn chart(&mut self, gpu: &Gpu, key: Key, faces: &[Face], corners: usize, world: &Transform, texel: impl Fn(usize) -> f32, largest: u32) {
        let mut charts = Vec::with_capacity(faces.len());
        let mut jobs = Vec::new();
        let mut places = vec![[0.0f32; 4]; corners];
        // Each face's chart's inside size, and the charts laid in rows, tallest first, each row as wide as a layer at
        // most and placed whole (a room's picture laid face after face, each on the first shelf with room, was half
        // empty).
        let sizes: Vec<(u32, u32)> = faces
            .iter()
            .enumerate()
            .map(|(i, face)| {
                let [a, b, c, d] = face.places;
                let texel = texel(i);
                let (wide, tall) = if face.quad {
                    (length(sub(b, a)).max(length(sub(d, c))), length(sub(c, a)).max(length(sub(d, b))))
                } else {
                    (length(sub(b, a)), length(sub(c, a)))
                };
                (((wide / texel).ceil() as u32).clamp(1, largest), ((tall / texel).ceil() as u32).clamp(1, largest))
            })
            .collect();
        let mut order: Vec<usize> = (0..faces.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse((sizes[i].1, sizes[i].0)));
        let mut rows: Vec<(u32, u32, Vec<(usize, u32)>)> = Vec::new();
        for i in order {
            let (cw, ch) = (sizes[i].0 + 2 * GUTTER, sizes[i].1 + 2 * GUTTER);
            match rows.last_mut() {
                Some((width, _, row)) if *width + cw <= SIDE => {
                    row.push((i, *width));
                    *width += cw;
                }
                _ => rows.push((cw, ch, vec![(i, 0)])),
            }
        }
        let mut laid = vec![[0u32; 3]; faces.len()];
        for (width, height, row) in rows {
            // (No room: the row marked past the atlas's last layer, so the bake knows it does not fit.)
            let [x, y, layer] = self.place_chart(gpu, width, height, Owner::Bake).unwrap_or([0, 0, atlas::MOST_LAYERS]);
            for (i, along) in row {
                laid[i] = [x + along, y, layer];
            }
        }
        for (i, face) in faces.iter().enumerate() {
            let [a, b, c, d] = face.places;
            let (w, h) = sizes[i];
            let (cw, ch) = (w + 2 * GUTTER, h + 2 * GUTTER);
            let [x, y, layer] = laid[i];
            let n = charts.len() as u32;
            let wa = moved(world, a);
            let wb = moved(world, b);
            let wc = moved(world, c);
            let wd = moved(world, d);
            let r = &world.rotation;
            let turned = |f: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| r[i][0] * f[0] + r[i][1] * f[1] + r[i][2] * f[2]) };
            let facing = turned(face.facing);
            let mut chart = [0.0f32; CHART];
            chart[0..3].copy_from_slice(&wa);
            chart[4..7].copy_from_slice(&wb);
            chart[8..11].copy_from_slice(&wc);
            chart[12..15].copy_from_slice(&wd);
            chart[16..19].copy_from_slice(&facing);
            chart[19] = face.quad as u8 as f32;
            chart[20..24].copy_from_slice(&[x as f32, y as f32, w as f32, h as f32]);
            chart[24] = layer as f32;
            for (k, n) in face.normals.iter().enumerate() {
                chart[28 + k * 4..31 + k * 4].copy_from_slice(&turned(*n));
                chart[31 + k * 4] = 1.0;
            }
            charts.push(chart);
            for ty in 0..ch {
                for tx in 0..cw {
                    jobs.push([n, tx | ty << 16]);
                }
            }
            for k in 0..(if face.quad { 4 } else { 3 }) {
                if let Some(p) = places.get_mut(face.corners[k] as usize) {
                    *p = corner_place([x, y, layer], [w, h], k);
                }
            }
        }
        // The places, on the card.
        let places_at = self.blocks.take(places.len() as u32);
        self.put_places(gpu, places_at, &places);
        self.baked.insert(key, Baked { places_at, charts, jobs });
    }

    /// Places `places` written from place `start` on, kept here and on the card (its buffer made larger, and written
    /// whole, when they pass it).
    fn put_places(&mut self, gpu: &Gpu, start: u32, places: &[[f32; 4]]) {
        let from = (start as u64 * PLACE_BYTES) as usize;
        let to = from + places.len() * PLACE_BYTES as usize;
        if self.places_bytes.len() < to {
            self.places_bytes.resize(to, 0);
        }
        for (i, p) in places.iter().enumerate() {
            for (k, v) in p.iter().enumerate() {
                let at = from + i * PLACE_BYTES as usize + k * 4;
                self.places_bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        if self.places_bytes.len() as u64 > self.places_room {
            self.write_places(gpu);
        } else if from < to {
            self.write_places_range(gpu, from..to);
        }
    }

    fn write_places(&mut self, gpu: &Gpu) {
        let size = self.places_bytes.len() as u64;
        if size > self.places_room {
            self.places_room = size.next_power_of_two();
            self.places = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ground places"),
                size: self.places_room,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.grew = true;
        }
        gpu.queue.write_buffer(&self.places, 0, &self.places_bytes);
    }

    /// The places' bytes `range` written to the card.
    fn write_places_range(&mut self, gpu: &Gpu, range: std::ops::Range<usize>) {
        gpu.queue.write_buffer(&self.places, range.start as u64, &self.places_bytes[range]);
    }

    /// The places' bytes `range` changed, written to the card with the frame's others (`flush_places`: a still model's
    /// room faces change a few corners each, hundreds at once for a large model).
    fn places_changed(&mut self, range: std::ops::Range<usize>) {
        self.places_changed.push(range);
    }

    /// The places' bytes changed this frame written to the card, runs near each other written as one.
    fn flush_places(&mut self, gpu: &Gpu) {
        if self.places_changed.is_empty() {
            return;
        }
        let mut runs = std::mem::take(&mut self.places_changed);
        runs.sort_unstable_by_key(|r| r.start);
        let mut run = runs[0].clone();
        for r in runs.into_iter().skip(1) {
            // (Runs a few kilobytes apart are written as one: one write costs more than the bytes between.)
            if r.start <= run.end + 4096 {
                run.end = run.end.max(r.end);
            } else {
                self.write_places_range(gpu, run.start..run.end.min(self.places_bytes.len()));
                run = r;
            }
        }
        self.write_places_range(gpu, run.start..run.end.min(self.places_bytes.len()));
    }

    /// Texels `texels` (`size`, four bytes each) written at `at` with the frame's others (`flush_texels`).
    fn texels_later(&mut self, at: [u32; 3], size: [u32; 2], texels: Vec<u8>) {
        self.texels_waiting.push((at, size, texels));
    }

    /// The texels waiting written into the atlas: one buffer, copied from in one submission (a large still model darkens
    /// hundreds of room faces, each a small chart: one write each costs more than its bytes).
    fn flush_texels(&mut self, gpu: &Gpu) {
        if self.texels_waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.texels_waiting);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        let mut at = Vec::with_capacity(waiting.len());
        let mut total = 0usize;
        for (_, size, _) in &waiting {
            let row = (size[0] as usize * 4).div_ceil(align) * align;
            at.push((total, row));
            total += row * size[1] as usize;
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ground texels"),
            size: total as u64,
            usage: wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        {
            let mut view = buffer.slice(..).get_mapped_range_mut();
            for ((_, size, texels), (start, row)) in waiting.iter().zip(&at) {
                let width = size[0] as usize * 4;
                for (y, line) in texels.chunks_exact(width).enumerate() {
                    view[start + y * row..start + y * row + width].copy_from_slice(line);
                }
            }
        }
        buffer.unmap();
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ground texels") });
        for ((place, size, _), (start, row)) in waiting.iter().zip(&at) {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: *start as u64, bytes_per_row: Some(*row as u32), rows_per_image: Some(size[1]) } },
                wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d { x: place[0], y: place[1], z: place[2] }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// Room for a chart `w` by `h` texels owned by `owner`: its first texel and layer (`atlas::Atlas::place`: the
    /// atlas made larger, its old layers copied over at once, before anything written after; or a layer not drawn from
    /// now emptied, what it held let go). None: no room.
    fn place_chart(&mut self, gpu: &Gpu, w: u32, h: u32, owner: Owner) -> Option<[u32; 3]> {
        let placed = self.room.place(w, h, self.frame, owner)?;
        // (The texels waiting written first, where their charts are now: before the atlas is copied larger or a layer
        // is emptied for others.)
        if placed.grew_from.is_some() || !placed.dropped.is_empty() {
            self.flush_texels(gpu);
        }
        if let Some(from) = placed.grew_from {
            let (atlas, view) = Self::atlas(gpu, self.room.layers);
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ground grows") });
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &atlas, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: from },
            );
            gpu.queue.submit([encoder.finish()]);
            self.atlas = atlas;
            self.atlas_view = view;
            self.grew = true;
        }
        for owner in placed.dropped {
            self.let_go(gpu, owner);
        }
        Some(placed.at)
    }

    /// What owned a chart of a layer emptied, let go: a room (asked again when it is drawn again), a still placement
    /// (read again when it stands again), a room face charted again (its room's own chart again).
    fn let_go(&mut self, gpu: &Gpu, owner: Owner) {
        match owner {
            Owner::Bake => {}
            Owner::Room(name) => {
                if let Some(RoomAt::In { places, count, .. }) = self.rooms.remove(&name) {
                    self.blocks.give(places, count);
                }
                self.room.forget(&Owner::Room(name.clone()));
                self.room_let_go(gpu, &name);
            }
            Owner::Placement(key) => self.placement_let_go(gpu, key),
            Owner::Face(room, face) => self.face_let_go(gpu, &room, face),
        }
    }

    /// The frame's grounding as stored: each room's as the disc's conversion baked it (`bake_room`, read from the
    /// records' `grounding` folder off the drawing's thread and laid into the atlas when it is in), and each still
    /// model's as traced the first time it stood where it stands (`still`): each room's and model's places' start
    /// (`u32::MAX`: none, or not in yet), in the frame's order. Nothing is traced on this thread.
    pub fn load(&mut self, gpu: &Gpu, frame: &Frame, resources: &Resources) -> (Vec<u32>, Vec<u32>) {
        self.frame += 1;
        // What the frame draws marked drawn first, so nothing it draws is let go to make room.
        for r in &frame.rooms {
            self.room_places(r.mesh.as_str(), resources);
        }
        self.still_drawn(frame, resources);
        // What came in since the last frame, laid into the atlas in the order it was asked for (at most a room and a
        // still placement a frame, so no frame waits long), and the rooms waiting for room tried again (let go when not
        // drawn lately).
        self.lay_in_order(gpu, LOADS_A_FRAME, still::LAID_A_FRAME);
        for (name, room) in std::mem::take(&mut self.waiting) {
            match self.rooms.get(&name) {
                Some(RoomAt::Asked(drawn)) if self.frame - drawn <= WAITS => self.lay(gpu, &name, room),
                Some(RoomAt::Asked(_)) => {
                    self.rooms.remove(&name);
                }
                _ => {}
            }
        }
        let rooms = frame.rooms.iter().map(|r| self.room_places(r.mesh.as_str(), resources)).collect();
        let models = self.still_frame(frame, resources);
        self.flush_texels(gpu);
        self.flush_places(gpu);
        (rooms, models)
    }

    /// Whether something the frames asked of the store is not laid yet (a room or a still placement being read, or in
    /// and waiting for its turn or for room in the atlas): the next `load` may lay it.
    pub fn coming(&self) -> bool {
        self.next_lay != self.next_ask || !self.waiting.is_empty()
    }

    /// A picture of a paused game waits for its grounding (gpu::Renderer `wait_for_records`): the models of the frame
    /// last drawn stand still (they are grounded as still ones), and every room and still model it asked for comes in,
    /// up to `deadline`. True when nothing is still out.
    pub fn settle(&mut self, gpu: &Gpu, resources: &Resources, deadline: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + deadline;
        self.hold_still();
        loop {
            self.lay_in_order(gpu, usize::MAX, usize::MAX);
            self.still_step(resources);
            for (name, room) in std::mem::take(&mut self.waiting) {
                self.lay(gpu, &name, room);
            }
            self.flush_texels(gpu);
            self.flush_places(gpu);
            let out = self.rooms.values().filter(|r| matches!(r, RoomAt::Asked(_))).count() + self.still_out();
            if out == 0 {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Room `name`'s places' start (`u32::MAX`: none, or not in yet), marked drawn this frame; its file asked for the
    /// first time it is drawn (and again after it was let go), read off this thread.
    fn room_places(&mut self, name: &str, resources: &Resources) -> u32 {
        let frame = self.frame;
        match self.rooms.get_mut(name) {
            Some(RoomAt::In { places, layer, .. }) => {
                let (places, layer) = (*places, *layer);
                self.room.drawn(layer, frame);
                places
            }
            Some(RoomAt::Asked(drawn)) => {
                *drawn = frame;
                u32::MAX
            }
            Some(RoomAt::None) => u32::MAX,
            None => {
                self.rooms.insert(name.to_string(), RoomAt::Asked(frame));
                let sent = self.arrived.0.clone();
                let file = resources.records_dir().map(|d| room_file(d, name));
                let name = name.to_string();
                let asked = self.next_ask;
                let reader = std::thread::Builder::new().name("ground in".into()).spawn(move || {
                    // (Its texels made the atlas's four bytes each here, off the drawing's thread.)
                    let room = file.and_then(|f| read_room(&f)).map(|mut r| {
                        r.texels = r.texels.chunks_exact(2).flat_map(|t| [t[0], t[1], 0, 255]).collect();
                        r
                    });
                    let _ = sent.send((asked, name, room));
                });
                if reader.is_ok() {
                    self.next_ask += 1;
                }
                u32::MAX
            }
        }
    }

    /// TEST ONLY (the headless run's `--small-between`; the window and every other run never call it): waits, up to
    /// `deadline`, until everything asked of the threads (the rooms' files, the still placements) has come in, so the
    /// picture that lays it never depends on how fast the threads were against the pictures' pace (small pictures go
    /// faster than the threads). Nothing is laid here: `load` lays it at its own rate, as ever. True when all is in.
    pub fn wait_in(&mut self, deadline: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + deadline;
        loop {
            while let Ok((asked, name, room)) = self.arrived.1.try_recv() {
                self.came.insert(asked, Came::Room(name, room));
            }
            if let Some((_, done)) = &self.still.worker {
                while let Ok(done) = done.try_recv() {
                    self.came.insert(done.asked, Came::Still(done));
                }
            }
            if self.next_lay + self.came.len() as u64 >= self.next_ask {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    /// What came in off the drawing's thread laid in the order it was asked for, never as the threads hand it in (where
    /// a chart lies in the atlas changes how its places round: the picture is the same on every run whatever the
    /// threads' timing): at most `rooms` rooms and `stills` still placements, none past the first not in yet.
    fn lay_in_order(&mut self, gpu: &Gpu, rooms: usize, stills: usize) {
        while let Ok((asked, name, room)) = self.arrived.1.try_recv() {
            self.came.insert(asked, Came::Room(name, room));
        }
        if let Some((_, done)) = &self.still.worker {
            while let Ok(done) = done.try_recv() {
                self.came.insert(done.asked, Came::Still(done));
            }
        }
        let (mut rooms, mut stills) = (rooms, stills);
        while let Some(first) = self.came.first_entry() {
            if *first.key() != self.next_lay {
                break;
            }
            let left = match first.get() {
                Came::Room(..) => &mut rooms,
                Came::Still(_) => &mut stills,
            };
            if *left == 0 {
                break;
            }
            *left -= 1;
            self.next_lay += 1;
            match first.remove() {
                Came::Room(name, room) => self.take_room(gpu, name, room),
                Came::Still(done) => self.lay_done(gpu, done),
            }
        }
    }

    /// A room's file come in, laid into the atlas (none: no file, so no grounding for it).
    fn take_room(&mut self, gpu: &Gpu, name: String, room: Option<RoomGround>) {
        match room {
            Some(room) => self.lay(gpu, &name, room),
            None => {
                self.rooms.insert(name, RoomAt::None);
            }
        }
    }

    /// Room `name`'s bake laid into the atlas (its picture placed whole, its corners' places in a run of their own),
    /// while it is asked for; waiting while the atlas has no room (every layer drawn from now); the still models'
    /// room faces on it laid again.
    fn lay(&mut self, gpu: &Gpu, name: &str, room: RoomGround) {
        if !matches!(self.rooms.get(name), Some(RoomAt::Asked(_))) {
            return;
        }
        if room.width == 0 || room.height == 0 || room.width > SIDE || room.height > SIDE {
            self.rooms.insert(name.to_string(), RoomAt::None);
            return;
        }
        let Some([x, y, layer]) = self.place_chart(gpu, room.width, room.height, Owner::Room(name.to_string())) else {
            self.waiting.push((name.to_string(), room));
            return;
        };
        // (Its texels made the atlas's four bytes each off this thread, when it was read: `read_room`.)
        self.write_texels(gpu, [x, y, layer], [room.width, room.height], &room.texels);
        let s = SIDE as f32;
        let places: Vec<[f32; 4]> = room.places.iter().map(|p| [(x as f32 + p[0]) / s, (y as f32 + p[1]) / s, layer as f32, 0.0]).collect();
        let count = places.len() as u32;
        let at = self.blocks.take(count);
        self.put_places(gpu, at, &places);
        self.rooms.insert(name.to_string(), RoomAt::In { places: at, count, layer });
        self.room_laid(name);
    }

    /// Texels `texels` (four bytes each) written into the atlas at `at` (x, y, layer), `size` texels.
    fn write_texels(&self, gpu: &Gpu, at: [u32; 3], size: [u32; 2], texels: &[u8]) {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d { x: at[0], y: at[1], z: at[2] }, aspect: wgpu::TextureAspect::All },
            texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: Some(size[1]) },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
    }

    /// (The disc's conversion: app/src/grounding.rs.) A room's grounding traced once, the room at `world` against its
    /// own triangles and its neighbours' (`near`, each a mesh and its place) within `reach` (and the sky's reach):
    /// its charts laid into a picture of its own, read back, with each corner's place in it. None: a mesh or a
    /// picture it needs is not in, or its charts do not fit one picture.
    ///
    /// The faces of the parts `fades` names (each a group and its picture's name) that look down past level have the
    /// roof over them fade as they look down (`mark_fading`, trace.wgsl `cs_bake`): all of it on a face looking level,
    /// none on one looking straight down. (The owner's word, Nov 28, of the bus's roof: "give me only the roof in that
    /// scene"; app/src/grounding.rs names it. Every other face is baked as before.)
    pub fn bake_room(&mut self, gpu: &Gpu, resources: &Resources, room: (MeshId, &Transform), near: &[(MeshId, Transform)], reach: f32, fades: &[(u16, &str)]) -> Option<RoomGround> {
        let own = self.shapes_of(room.0, resources)?;
        // Each face at its texel, every texel finer than the rooms' a quarter coarser while the charts do not fit one
        // picture.
        let (key, texels) = self.room_texels(room.0, room.1, &own);
        let mut texels = texels.to_vec();
        loop {
            self.fresh();
            self.chart(gpu, key, &own.faces, own.corners, room.1, |i| texels[i], LARGEST);
            if self.baked[&key].charts.iter().all(|c| c[24] == 0.0) {
                break;
            }
            if texels.iter().all(|&t| t >= TEXEL) {
                return None;
            }
            texels.iter_mut().for_each(|t| *t = (*t * COARSER).min(TEXEL));
        }
        self.mark_fading(resources, key, room.0, &own.faces, fades);
        let baked = &self.baked[&key];
        let places_at = baked.places_at;
        let (width, height) = baked.charts.iter().fold((1u32, 1u32), |(w, h), c| {
            (w.max(c[20] as u32 + c[22] as u32 + 2 * GUTTER), h.max(c[21] as u32 + c[23] as u32 + 2 * GUTTER))
        });
        // Every triangle with its lit side, so a texel under a face lying on another (a paper on the floor) is known
        // to lie within.
        let mut triangles: Vec<([[f32; 3]; 3], f32)> = own.placed(room.1).collect();
        // Its neighbours whose box comes within the reach (or the sky's) of its own.
        let mine = world_box(room.1, &own.bounds);
        for (id, world) in near {
            if let Some(s) = self.shapes_of(*id, resources)
                && near_box(&mine, &world_box(world, &s.bounds), reach.max(SKY_REACH))
            {
                triangles.extend(s.placed(world));
            }
        }
        let (tris, sides): (Vec<[[f32; 3]; 3]>, Vec<f32>) = triangles.into_iter().unzip();
        self.trace(gpu, &key, &Tree::of_sided(&tris, &sides), reach, false);
        // The picture read back, each chart's texels within a shape given their seen neighbours' value (the same rule
        // as the still models'), so the read between texels carries nothing from under a paper out beside it.
        let picture = self.read_back(gpu, 0, width, height);
        let mut texels: Vec<u8> = picture.chunks_exact(4).flat_map(|t| [t[0], t[1]]).collect();
        for c in &self.baked[&key].charts {
            let (x, y) = (c[20] as u32, c[21] as u32);
            let (cw, ch) = (c[22] as u32 + 2 * GUTTER, c[23] as u32 + 2 * GUTTER);
            let at = |tx: u32, ty: u32| ((y + ty) * width + x + tx) as usize;
            let mut chart = Vec::with_capacity((cw * ch) as usize);
            let mut within = Vec::with_capacity((cw * ch) as usize);
            for ty in 0..ch {
                for tx in 0..cw {
                    let i = at(tx, ty);
                    chart.push([texels[i * 2], texels[i * 2 + 1]]);
                    within.push(picture[i * 4 + 2] > 127);
                }
            }
            objects::seen_spread(&mut chart, &within, cw as usize);
            for ty in 0..ch {
                for tx in 0..cw {
                    let i = at(tx, ty);
                    let [a, b] = chart[(ty * cw + tx) as usize];
                    texels[i * 2] = a;
                    texels[i * 2 + 1] = b;
                }
            }
        }
        let s = SIDE as f32;
        let corners = own.corners;
        let from = (places_at as u64 * PLACE_BYTES) as usize;
        let places = self.places_bytes[from..from + corners * PLACE_BYTES as usize]
            .chunks_exact(PLACE_BYTES as usize)
            .map(|p| {
                let f = |i: usize| f32::from_le_bytes([p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]]);
                [f(0) * s, f(1) * s]
            })
            .collect();
        Some(RoomGround { width, height, texels, places })
    }

    /// The charts of bake `key` (a chart a face of `faces`, mesh `id`'s, in their order) of the parts `fades` names
    /// (each a group and its picture's name) that look down past level, marked so the roof over them fades as they look
    /// down (trace.wgsl `cs_bake`; the chart's word 25). Nothing marked when `fades` names none.
    pub(crate) fn mark_fading(&mut self, resources: &Resources, key: Key, id: MeshId, faces: &[Face], fades: &[(u16, &str)]) {
        if fades.is_empty() {
            return;
        }
        let Some(mesh) = resources.mesh_record(id) else {
            return;
        };
        let fading: Vec<bool> = mesh
            .parts
            .iter()
            .map(|p| {
                let picture = mesh.materials.get(p.material as usize).map_or("", |m| m.picture.rsplit('/').next().unwrap_or(""));
                fades.iter().any(|&(group, name)| p.group == group && picture == name)
            })
            .collect();
        if let Some(baked) = self.baked.get_mut(&key) {
            // (Its facing in the world in words 16 to 18; the world's up is -y.)
            for (chart, face) in baked.charts.iter_mut().zip(faces) {
                if fading.get(face.part as usize).copied().unwrap_or(false) && chart[17] > LEVEL {
                    chart[25] = 1.0;
                }
            }
        }
    }

    /// Whether a chart of the last bake had the roof over it fade as it looks down (`mark_fading`).
    pub(crate) fn faded(&self) -> bool {
        self.baked.values().any(|b| b.charts.iter().any(|c| c[25] > 0.5))
    }

    /// A picture of its own for the next bake: the atlas's first layer, empty, and no places.
    fn fresh(&mut self) {
        self.room.clear();
        self.blocks.clear();
        self.baked.clear();
        self.places_bytes.clear();
        self.places_changed.clear();
        self.texels_waiting.clear();
    }

    fn numbers(&self, gpu: &Gpu, reach: f32, first: u32, count: u32, size: [u32; 2], rays: u32, ways_out: bool) {
        let mut bytes = Vec::with_capacity(32);
        for v in [reach, SKY_REACH, first as f32, count as f32] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for v in [size[0], size[1], rays, ways_out as u32] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        gpu.queue.write_buffer(&self.numbers, 0, &bytes);
    }

    /// The bake `key`'s texels traced against `tree`, a go at a time. `ways_out`: a place closed in is kept when a way
    /// out along its face is open (trace.wgsl `way_out`: the room faces a still model darkens).
    fn trace(&self, gpu: &Gpu, key: &Key, tree: &Tree, reach: f32, ways_out: bool) {
        let baked = &self.baked[key];
        let (nodes, triangles) = tree.bytes();
        let nodes = storage(gpu, "tree nodes", &nodes);
        let triangles = storage(gpu, "tree triangles", &triangles);
        let charts = storage(gpu, "charts", &baked.charts.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        let jobs = storage(gpu, "jobs", &baked.jobs.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        let view = self.atlas.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let layout = self.bake_pipeline.get_bind_group_layout(0);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bake"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: nodes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: triangles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.numbers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: charts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: jobs.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&view) },
            ],
        });
        let total = baked.jobs.len() as u32;
        let mut first = 0;
        while first < total {
            let count = (total - first).min(JOBS_A_GO);
            self.numbers(gpu, reach, first, count, [0, 0], BAKE_RAYS, ways_out);
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("bake") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("bake"), timestamp_writes: None });
                pass.set_pipeline(&self.bake_pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
            }
            gpu.queue.submit([encoder.finish()]);
            crate::device::settle(&gpu.device);
            first += count;
        }
    }

    /// The atlas's layer `layer` read back, `width` by `height` texels from its first (four bytes each, row after row).
    fn read_back(&self, gpu: &Gpu, layer: u32, width: u32, height: u32) -> Vec<u8> {
        // (Rows of whole 256 bytes.)
        let row = (width * 4).div_ceil(256) * 256;
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ground read"),
            size: (row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ground read") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.atlas, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(height) } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        crate::device::settle(&gpu.device);
        let bytes = slice.get_mapped_range();
        let mut texels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            texels.extend_from_slice(&bytes[(y * row) as usize..][..(width * 4) as usize]);
        }
        drop(bytes);
        read.unmap();
        texels
    }

    /// The yardstick: the picture's places (`places`, `facings`: each pixel's nearest opaque surface) traced against
    /// everything the frame draws, into `traced`, a band of rows at a time.
    #[allow(clippy::too_many_arguments)]
    pub fn trace_picture(
        &self,
        gpu: &Gpu,
        triangles: &[[[f32; 3]; 3]],
        places: &wgpu::TextureView,
        facings: &wgpu::TextureView,
        traced: &wgpu::TextureView,
        size: [u32; 2],
        reach: f32,
    ) {
        let tree = Tree::of(triangles);
        let (nodes, tris) = tree.bytes();
        let nodes = storage(gpu, "tree nodes", &nodes);
        let tris = storage(gpu, "tree triangles", &tris);
        let layout = self.reference_pipeline.get_bind_group_layout(0);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("reference"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: nodes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tris.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.numbers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(places) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(facings) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(traced) },
            ],
        });
        let band = 32;
        let mut first = 0;
        while first < size[1] {
            let rows = (size[1] - first).min(band);
            self.numbers(gpu, reach, first, rows, size, REFERENCE_RAYS, false);
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("reference") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("reference"), timestamp_writes: None });
                pass.set_pipeline(&self.reference_pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(8), rows.div_ceil(8), 1);
            }
            gpu.queue.submit([encoder.finish()]);
            crate::device::settle(&gpu.device);
            first += rows;
        }
    }

    /// The frame's shapes in the world for the yardstick: its rooms' shown parts, its models and its characters as
    /// posed, each triangle that casts (`Shapes::casting`'s rule, the characters whole).
    pub fn frame_triangles(&mut self, frame: &Frame, resources: &mut Resources) -> Vec<[[f32; 3]; 3]> {
        let mut out = Vec::new();
        for r in &frame.rooms {
            let id = resources.mesh_id(r.mesh.as_str(), true);
            if let Some(s) = self.shapes_of(id, resources) {
                out.extend(s.casting.iter().map(|t| t.map(|p| moved(&r.world, p))));
            }
        }
        for m in &frame.models {
            let id = resources.mesh_id(m.mesh.as_str(), true);
            if let Some(s) = self.shapes_of(id, resources) {
                out.extend(s.casting.iter().map(|t| t.map(|p| moved(&m.world, p))));
            }
        }
        for c in &frame.characters {
            for part in &c.meshes {
                let id = resources.mesh_id(part.mesh.as_str(), true);
                let Some(mesh) = resources.mesh_record(id) else { continue };
                let bone_of = |i: usize| -> Option<&Transform> {
                    let own = mesh.bones.iter().any(|&b| b != 0);
                    let b = if own { mesh.bones.get(i).copied().unwrap_or(0) as usize } else { part.bone as usize };
                    c.bones.get(b)
                };
                for tri in mesh.indices.chunks_exact(3) {
                    let mut t = [[0.0f32; 3]; 3];
                    let mut ok = true;
                    for (k, &i) in tri.iter().enumerate() {
                        let i = i as usize;
                        let p: [f32; 3] = std::array::from_fn(|q| mesh.positions.get(i * 3 + q).copied().unwrap_or(0.0));
                        match bone_of(i) {
                            Some(b) => t[k] = moved(b, p),
                            None => ok = false,
                        }
                    }
                    if ok {
                        out.push(t);
                    }
                }
            }
        }
        out
    }
}

/// Corner `k` of a face's chart (its first texel `at`: x, y, layer; its inside `size` texels) as the atlas reads it:
/// a quad's four corners on its four, a triangle's three on three.
fn corner_place(at: [u32; 3], size: [u32; 2], k: usize) -> [f32; 4] {
    let (u, v) = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)][k];
    let (s, g) = (SIDE as f32, GUTTER as f32);
    [(at[0] as f32 + g + u * size[0] as f32) / s, (at[1] as f32 + g + v * size[1] as f32) / s, at[2] as f32, 0.0]
}

/// The world box of `bounds` placed by `world`.
fn world_box(world: &Transform, bounds: &[f32; 6]) -> [f32; 6] {
    let mut b = EMPTY;
    for k in 0..8 {
        let p = [bounds[if k & 1 == 0 { 0 } else { 3 }], bounds[if k & 2 == 0 { 1 } else { 4 }], bounds[if k & 4 == 0 { 2 } else { 5 }]];
        grow(&mut b, moved(world, p));
    }
    b
}

/// Two boxes come within `reach` of each other.
fn near_box(a: &[f32; 6], b: &[f32; 6], reach: f32) -> bool {
    (0..3).all(|k| a[k] - reach <= b[k + 3] && b[k] - reach <= a[k + 3])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ray down onto a floor of two triangles meets it; the tree holds every triangle once.
    #[test]
    fn the_tree_holds_every_triangle() {
        let mut tris = Vec::new();
        for i in 0..50 {
            let x = i as f32;
            tris.push([[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 0.0, 1.0]]);
            tris.push([[x + 1.0, 0.0, 0.0], [x + 1.0, 0.0, 1.0], [x, 0.0, 1.0]]);
        }
        let tree = Tree::of(&tris);
        assert_eq!(tree.triangles.len(), 100);
        let mut counted = 0;
        for n in &tree.nodes {
            counted += n[7] as usize;
        }
        assert_eq!(counted, 100);
    }
}
