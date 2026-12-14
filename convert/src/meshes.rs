// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The drawing data made ready for the graphics card, once (GUARD row "Reading the disc"; study 2 piece 2): every
//! model library's models and every chunk (a room) into `engine::assets::Mesh` records, and each character's bones
//! into an `engine::assets::Skeleton`, under the names the game asks for (game/src/map/meshes.rs):
//!
//! - `meshes/<library>.<model>`: model `model` of a model library (`library` its record's name: `BG-THR_GLB`,
//!   `CHARA-HERO`); `meshes/<library>.<model>.p<palette>` the same model with its pictures in a character's palette
//!   `palette` (1 on; one per palette its picture holds).
//! - `meshes/<chunk>`: a chunk whole, every group's instances merged into one mesh in the chunk's own space, each
//!   instance's model from the chunk's own library or, marked global, the map kind's global library by name (an
//!   instance whose model neither has is left out); its parts kept apart by the chunk's group numbers.
//! - `skeletons/<library>`: a character library's bones (from its kind's animation file).
//!
//! What a mesh holds, and who decided it:
//! - Positions: metres on the game's own axes (x right, y down, z forward, as the game's numbers are), the file's whole
//!   units / 256 (the game's scale: 256 units a metre). A model's corner is its file's integer exactly (an i16 / 256
//!   is exact in f32). A room's corner is its instance's rotation (4096 = 1) and place applied to the model's corner,
//!   worked out exactly and rounded once to f32: whole units exactly where the rotation turns by quarter turns.
//! - Corners of a primitive are its own (no corner shared between primitives: each carries its own texel place).
//!   A triangle is its three corners in the file's order; a quad (corners 0, 1, 2, 3 of the file) is the two triangles
//!   0-1-2 and 2-1-3, the diagonal 1-2 its own (the console's split), both wound as the file's corners are.
//! - Normals: at the game's own length (the file's over 128, `NORMAL_ONE`: 0.99 for nearly all, a tenth for a few
//!   models such as the alley's wheelchair wheel, which the game's light reaches by that share), facing out of the
//!   surface (the side it is seen and lit from: a road's points up, -y). The
//!   file's normals face into their surfaces: the game lights a corner by its normal times the light's way from the
//!   light to the corner (V2's gfx/mesh.rs `shade_by_point_light`: the normal times the corner's offset from the
//!   light; `set_point_light`: the light matrix the way from the light to the model), so a lit surface's file normal
//!   points away from the light. A mesh takes each the other way round, so a renderer lights it by its normal times
//!   the way to the light (the same number). A model lit by normals takes each corner's normal slot; a shaded (map)
//!   model takes the normal whose run holds the corner's shade slot. A flat model, or a corner with no normal in the
//!   file, takes its face's: the game's corner order on its axes makes (corner 1 - corner 0) x (corner 2 - corner 0)
//!   point into the surface as its normals do (a quad: (corner 3 - corner 0) x (corner 2 - corner 1)), so the face's
//!   is the other way round, (corner 2 - corner 0) x (corner 1 - corner 0), one long. A room's normals are turned with
//!   their instance, their length kept.
//! - Texel places: the file's whole texels in the material's picture, exactly.
//! - Colours: the corner's own shade in the original, 128 (the picture as it is) where the game's light shades it at
//!   run time (shaded and lit models); a flat model's fixed colour (modes 1 and 3 dark grey 0x38, mode 2 mid grey
//!   0x80: the game's flat modes).
//! - Bones: a character's library is one a kind of the game's character table names, or any of the characters'
//!   folder. A character part's corners are bent by its part's bone (the two digits its name starts with, the game's
//!   numbering). A joint corner (a slot below the part's first corner slot) is the corner of the part that last wrote
//!   that slot before it in the library's draw order, in that part's space and on that part's bone (the game draws
//!   the parts in that order into shared slots: the stitched joints). Map models and rooms: bone 0.
//! - Parts: one material each, ordered by group and then by the material's first use; rooms keep each group's runs.
//! - Materials: the picture (`pictures3d/<name>`, `.p<palette>` past palette 0: the game's own name for it,
//!   `game::records::pictures3d::in_palette`) and its layer (the primitive's colour
//!   row, the game's choice); the blend of a semi-transparent primitive's see-through texels by the game's number for
//!   the library (a map's, the items' and every library not a character's: 1; a character kind's: its table's
//!   `blend & 3`; a library of the characters' folder no kind names: 1, unchecked), read with the game's meaning of
//!   those numbers (0 average, 1 add, 2 subtract, 3 add a quarter); a
//!   flat model's own (modes 1 and 3 subtract, stopping at black; mode 2 add). An opaque primitive's see-through texels are drawn
//!   solid. Dither: the original dithered every shaded or tinted primitive it drew (its drawing mode has dithering on),
//!   and every model primitive is one, so every material is dithered (the renderer lays a dithered write by it).
//!
//! The exactness check runs on every mesh before it is written (`check_model`, `check_room`): a mesh whose corners or
//! texel places do not map back to the file's integers, or whose counts differ, is refused, never written.

use std::collections::HashMap;
use std::path::Path;

use engine::assets::{Material, Mesh, MeshPart, Skeleton};
use engine::named::{Record, write_record};
use engine::scene::Blend;
use game::records::anims::Anim;
use game::records::chunks::Chunk;
use game::records::models::{Drawing, Models, Primitive};
use game::records::pictures3d::{Pictures3d, in_palette};

use crate::Disc;

/// The game's whole units in a metre.
pub(crate) const UNITS_PER_METRE: f64 = 256.0;
/// An instance's rotation: 4096 is one.
const ROTATION_ONE: i64 = 4096;
/// The shade a corner keeps where the game's light shades it at run time: the picture as it is.
pub(crate) const AS_THE_PICTURE: u8 = 128;
/// A flat model's colours (the game's flat modes): modes 1 and 3 dark grey, mode 2 mid grey.
const FLAT_DARK: u8 = 0x38;
/// Where the game draws a model of flat mode 1 (the drains' water) whatever its depth: place 640 of its drawing order,
/// 8 of its units (1/256 of a metre) a place, as a view depth in metres.
const FLAT_PLACE: f32 = 640.0 * 8.0 / 256.0;
const FLAT_MID: u8 = 0x80;
/// The normal a corner takes when neither the file nor its face gives one (a face with no area): up, on the game's
/// axes (y down), facing out as every mesh normal does.
pub(crate) const UP: [f64; 3] = [0.0, -1.0, 0.0];

/// The game's blend numbers, by the game's meaning (its materials' blend bits): 0 average, 1 add, 2 subtract, 3 add a
/// quarter.
pub(crate) fn blend_of_number(n: u8) -> Blend {
    match n & 3 {
        0 => Blend::Average,
        1 => Blend::Add,
        2 => Blend::Subtract,
        _ => Blend::AddQuarter,
    }
}

/// The blend number the game loads a map's, the items' and any other library that is not a character's with.
pub(crate) const MAP_BLEND: u8 = 1;

/// How a library's materials are drawn: the blend of its see-through texels, each material's picture (by the picture
/// index; none without one) and how many palettes its pictures have.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    pub(crate) blend: Blend,
    pub(crate) pictures: Vec<Option<(String, u32)>>,
    pub(crate) palettes: u32,
    /// A character's library: its parts are bent by their bones.
    pub(crate) character: bool,
}

impl Look {
    /// The look of `lib` with the game's blend number `blend`, its pictures by its materials' names in `index`.
    pub(crate) fn of(lib: &Models, index: &Pictures3d, blend: u8, character: bool) -> Look {
        let pictures: Vec<_> =
            lib.materials.iter().map(|m| index.of_material(&m.name).map(|e| (e.name.clone(), e.rows))).collect();
        let palettes = if character {
            lib.materials.iter().filter_map(|m| index.of_material(&m.name)).map(|e| e.palettes).max().unwrap_or(1).max(1)
        } else {
            1
        };
        Look { blend: blend_of_number(blend), pictures, palettes, character }
    }
}

/// A corner slot's or a shade slot's writer: the model, its mesh and the entry in that mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) model: usize,
    pub(crate) mesh: usize,
    pub(crate) index: usize,
}

/// For each model, mesh and primitive: per corner, the corner it draws and the shade (or normal) slot it is lit
/// with, each found as the game's drawing finds it (`owners`). None: no part wrote that slot before.
#[derive(Clone, Debug, Default)]
pub(crate) struct Owners {
    pub(crate) corners: Vec<Vec<Vec<[Option<Slot>; 4]>>>,
    pub(crate) shades: Vec<Vec<Vec<[Option<Slot>; 4]>>>,
}

/// The slots every primitive of `lib` reads, as the game draws the library's models in its draw order: each mesh
/// writes its corners into the slots from its model's first corner slot (and its normals or shades from its first
/// normal slot), then its primitives read their slots; a slot below the model's own is what the last part drawn
/// before wrote there.
pub(crate) fn owners(lib: &Models) -> Owners {
    let mut out = Owners::default();
    for model in &lib.models {
        let empty = |m: &game::records::models::Mesh| vec![[None; 4]; m.primitives.len()];
        out.corners.push(model.meshes.iter().map(empty).collect());
        out.shades.push(model.meshes.iter().map(empty).collect());
    }
    let mut corner_slots: HashMap<u32, Slot> = HashMap::new();
    let mut shade_slots: HashMap<u32, Slot> = HashMap::new();
    for &m in lib.draw_order.iter() {
        let m = m as usize;
        let Some(model) = lib.models.get(m) else { continue };
        for (j, mesh) in model.meshes.iter().enumerate() {
            for i in 0..mesh.corners.len() {
                corner_slots.insert(model.first_corner + i as u32, Slot { model: m, mesh: j, index: i });
            }
            let shades = match model.drawing {
                Drawing::LitByNormals => mesh.normals.len(),
                _ => mesh.shaded_corners.len(),
            };
            for i in 0..shades {
                shade_slots.insert(model.first_normal + i as u32, Slot { model: m, mesh: j, index: i });
            }
            for (k, p) in mesh.primitives.iter().enumerate() {
                for c in 0..corner_count(p) {
                    out.corners[m][j][k][c] = corner_slots.get(&p.corners[c]).copied();
                    out.shades[m][j][k][c] = shade_slots.get(&p.shades[c]).copied();
                }
            }
        }
    }
    out
}

fn corner_count(p: &Primitive) -> usize {
    if p.triangle() { 3 } else { 4 }
}

/// The triangles of a primitive, as corner numbers: a triangle's three, a quad's 0-1-2 and 2-1-3.
fn halves(p: &Primitive) -> &'static [[usize; 3]] {
    if p.triangle() { &[[0, 1, 2]] } else { &[[0, 1, 2], [2, 1, 3]] }
}

/// The bone a part's corners are bent by: the two digits its name starts with (0 if not), the game's numbering.
pub(crate) fn bone_of(name: &str) -> u16 {
    let b = name.as_bytes();
    match (b.first(), b.get(1)) {
        (Some(t @ b'0'..=b'9'), Some(o @ b'0'..=b'9')) => u16::from(t - b'0') * 10 + u16::from(o - b'0'),
        _ => 0,
    }
}

/// The normal for the shade or normal slot `slot` (a model lit by normals: that normal; a shaded model: the normal
/// whose run holds that shade slot), at the game's own length (`NORMAL_ONE`) and facing out (the file's the other way
/// round: `out_of`); none for a flat model, a slot past the runs or a normal of no length.
fn file_normal(lib: &Models, slot: Slot) -> Option<[f64; 3]> {
    let model = &lib.models[slot.model];
    let mesh = &model.meshes[slot.mesh];
    let n = match model.drawing {
        Drawing::LitByNormals => mesh.normals.get(slot.index)?,
        Drawing::Shaded => {
            let mut start = 0;
            mesh.normals.iter().find(|n| {
                start += n.corners as usize;
                slot.index < start
            })?
        }
        Drawing::Flat(_) => return None,
    };
    let v = out_of([n.x, n.y, n.z]).map(|c| c / NORMAL_ONE);
    unit(v).map(|_| v)
}

/// A model file's normal one long: the game shifts each of its parts 5 bits up into the 3D maths' 4.12 before it lights
/// by it (V2's gfx/mesh.rs `shade_by_point_light`, `light_normals`), so 128 is one. The game takes the normal at its
/// length as it is: nearly every normal of the disc is 127 long (0.99), but a few models' are far shorter (the dark
/// alley's wheelchair wheel's about 12: a tenth), and the light that faces such a surface reaches it by that share. The
/// meshes keep that length (`Mesh::normals`); the renderer's game light takes it, its own light the way only.
pub(crate) const NORMAL_ONE: f64 = 128.0;

/// `v` turned to the way of `way`, at `v`'s own length (none when either has none).
fn at_length_of(way: [f64; 3], v: [f64; 3]) -> Option<[f64; 3]> {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    unit(way).map(|u| u.map(|c| c * length))
}

/// A file's normal (facing into its surface: the game lights by it times the way from the light) facing out.
fn out_of(n: [i8; 3]) -> [f64; 3] {
    n.map(|v| -f64::from(v))
}

pub(crate) fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 0.0).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A primitive's face normal from its corners' places, facing out: a triangle's (2 - 0) x (1 - 0), a quad's
/// (2 - 1) x (3 - 0) (the game's corner order the other way round points into the surface, as its normals do).
pub(crate) fn face_normal(p: &[[f64; 3]]) -> Option<[f64; 3]> {
    let n = if p.len() == 3 { cross(sub(p[2], p[0]), sub(p[1], p[0])) } else { cross(sub(p[2], p[1]), sub(p[3], p[0])) };
    unit(n)
}

/// The material a primitive of a model drawn as `drawing` is drawn with, in palette `palette`.
fn material_of(p: &Primitive, drawing: Drawing, look: &Look, palette: u32) -> Material {
    let picture = p
        .material
        .and_then(|m| look.pictures.get(m as usize).cloned().flatten())
        .map(|(name, _)| format!("pictures3d/{}", in_palette(&name, palette)))
        .unwrap_or_default();
    let (blend, see_through) = match drawing {
        Drawing::Flat(2) => (Blend::Add, true),
        // (The game's subtract stops at black: what a flat model takes away never darkens what is added after it.)
        Drawing::Flat(_) => (Blend::SubtractHeld, true),
        _ if p.semi => (look.blend, true),
        _ => (Blend::Opaque, false),
    };
    // Flat mode 1 is drawn at a fixed place of the game's order (Version 1's gfx/mesh.rs `draw_flat_mesh`).
    let ordered_at = if drawing == Drawing::Flat(1) { FLAT_PLACE } else { 0.0 };
    // A flat model is drawn in its corners' own colour: no light, no fog (Version 1's gfx/mesh.rs `draw_flat_mesh`).
    let flat = matches!(drawing, Drawing::Flat(_));
    Material { picture, layer: p.colours, blend, see_through, dither: true, ordered_at, flat }
}

/// A corner's colour in a model drawn as `drawing`.
fn colour_of(drawing: Drawing) -> [u8; 4] {
    match drawing {
        Drawing::Flat(2) => [FLAT_MID, FLAT_MID, FLAT_MID, AS_THE_PICTURE],
        Drawing::Flat(_) => [FLAT_DARK, FLAT_DARK, FLAT_DARK, AS_THE_PICTURE],
        _ => [AS_THE_PICTURE; 4],
    }
}

/// A mesh being built: its corners, its materials and its triangles by group and material (each with where it came
/// from, for the check).
pub(crate) struct Builder<S> {
    mesh: Mesh,
    runs: Vec<((u16, u32, u8), Vec<u32>, Vec<S>)>,
    run_of: HashMap<(u16, u32, u8), usize>,
}

impl<S> Builder<S> {
    pub(crate) fn new() -> Builder<S> {
        Builder { mesh: Mesh::default(), runs: Vec::new(), run_of: HashMap::new() }
    }

    pub(crate) fn material(&mut self, m: Material) -> u32 {
        match self.mesh.materials.iter().position(|x| *x == m) {
            Some(i) => i as u32,
            None => {
                self.mesh.materials.push(m);
                (self.mesh.materials.len() - 1) as u32
            }
        }
    }

    /// A corner: its place in metres, its normal, its texel place, its colour, its bone and its face's stack (`stacks`).
    pub(crate) fn corner(&mut self, position: [f32; 3], normal: [f64; 3], place: [u32; 2], colour: [u8; 4], bone: u16, stack: u8) -> u32 {
        let m = &mut self.mesh;
        let n = (m.bones.len()) as u32;
        m.positions.extend_from_slice(&position);
        m.normals.extend(normal.iter().map(|&v| v as f32));
        m.places.extend_from_slice(&[place[0] as f32, place[1] as f32]);
        m.colours.extend_from_slice(&colour);
        m.bones.push(bone);
        m.stacks.push(stack);
        n
    }

    /// A triangle of group `group`, drawn with `material`, its model `behind` steps back in the game's drawing order
    /// (`drawn_from`).
    pub(crate) fn triangle(&mut self, group: u16, behind: u8, material: u32, corners: [u32; 3], source: S) {
        let next = self.runs.len();
        let key = (group, material, behind);
        let run = *self.run_of.entry(key).or_insert(next);
        if run == next {
            self.runs.push((key, Vec::new(), Vec::new()));
        }
        self.runs[run].1.extend_from_slice(&corners);
        self.runs[run].2.push(source);
    }

    /// The mesh with its parts by group, then by material's first use, then by how far back the game draws them; and
    /// each triangle's source in the mesh's order.
    pub(crate) fn finish(mut self) -> (Mesh, Vec<S>) {
        self.runs.sort_by_key(|r| r.0);
        let mut sources = Vec::new();
        for ((group, material, behind), indices, from) in self.runs {
            let first = self.mesh.indices.len() as u32;
            self.mesh.parts.push(MeshPart { material, first, count: indices.len() as u32, group, behind });
            self.mesh.indices.extend(indices);
            sources.extend(from);
        }
        self.mesh.bounds = bounds(&self.mesh.positions);
        if self.mesh.stacks.iter().all(|&s| s == 0) {
            self.mesh.stacks.clear();
        }
        (self.mesh, sources)
    }
}

fn bounds(positions: &[f32]) -> [f32; 6] {
    if positions.is_empty() {
        return [0.0; 6];
    }
    let mut b = [f32::MAX, f32::MAX, f32::MAX, f32::MIN, f32::MIN, f32::MIN];
    for p in positions.chunks_exact(3) {
        for a in 0..3 {
            b[a] = b[a].min(p[a]);
            b[a + 3] = b[a + 3].max(p[a]);
        }
    }
    b
}

/// What the building found worth reporting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Corners from another part (joint corners).
    pub(crate) joint_corners: usize,
    /// Corners whose normal was built from the face (the file has none for them).
    pub(crate) built_normals: usize,
    /// Faces with no area (normal: up).
    pub(crate) flat_faces: usize,
    /// Primitives left out because a corner slot was written by no part before (nothing to draw there).
    pub(crate) unwritten: usize,
    /// Parts whose layer is past their picture's colour rows.
    pub(crate) layer_past: usize,
    /// Primitives with no picture (no material, or a material no picture is found for).
    pub(crate) no_picture: usize,
}

impl Found {
    pub(crate) fn add(&mut self, o: &Found) {
        self.joint_corners += o.joint_corners;
        self.built_normals += o.built_normals;
        self.flat_faces += o.flat_faces;
        self.unwritten += o.unwritten;
        self.layer_past += o.layer_past;
        self.no_picture += o.no_picture;
    }
}

/// A primitive's corners as the drawing reads them: each corner's file integer (its owner's model space), its normal
/// from the file (if any) and its bone; None when a slot was written by no part before.
#[allow(clippy::type_complexity)]
fn primitive_corners(
    lib: &Models,
    owners: &Owners,
    look: &Look,
    (m, j, k): (usize, usize, usize),
) -> Option<Vec<([i64; 3], Option<[f64; 3]>, u16, bool)>> {
    let p = &lib.models[m].meshes[j].primitives[k];
    (0..corner_count(p))
        .map(|c| {
            let at = owners.corners[m][j][k][c]?;
            let corner = lib.models[at.model].meshes[at.mesh].corners[at.index];
            let normal = owners.shades[m][j][k][c].and_then(|s| file_normal(lib, s));
            let bone = if look.character { bone_of(&lib.models[at.model].name) } else { 0 };
            Some(([i64::from(corner.x), i64::from(corner.y), i64::from(corner.z)], normal, bone, at.model != m))
        })
        .collect()
}

/// Where a model mesh's triangle came from: its mesh, its primitive and which of its triangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ModelSource {
    pub(crate) mesh: usize,
    pub(crate) primitive: usize,
    pub(crate) half: usize,
}

/// Model `m` of library `lib` as a mesh, its pictures in palette `palette`.
pub(crate) fn model_mesh(lib: &Models, owners: &Owners, look: &Look, m: usize, palette: u32) -> (Mesh, Vec<ModelSource>, Found) {
    let mut b = Builder::new();
    let mut found = Found::default();
    let model = &lib.models[m];
    // The model's faces in the game's order (one model: one layer), for which lies on which.
    let faces: Vec<Face> = model
        .meshes
        .iter()
        .enumerate()
        .flat_map(|(j, mesh)| (0..mesh.primitives.len()).map(move |k| (j, k)))
        .filter_map(|(j, k)| primitive_corners(lib, owners, look, (m, j, k)))
        .map(|corners| Face { corners: corners.iter().map(|c| c.0.map(|v| v * ROTATION_ONE)).collect(), layer: model.layer })
        .collect();
    let mut stack = stacks(&faces).into_iter();
    for (j, mesh) in model.meshes.iter().enumerate() {
        for (k, p) in mesh.primitives.iter().enumerate() {
            let Some(corners) = primitive_corners(lib, owners, look, (m, j, k)) else {
                found.unwritten += 1;
                continue;
            };
            let level = stack.next().unwrap_or(0);
            let places: Vec<[f64; 3]> = corners.iter().map(|c| c.0.map(|v| v as f64)).collect();
            let material = material_of(p, model.drawing, look, palette);
            found.no_picture += usize::from(material.picture.is_empty());
            let mat = b.material(material);
            let face = face_normal(&places);
            found.flat_faces += usize::from(face.is_none());
            let colour = colour_of(model.drawing);
            let ids: Vec<u32> = corners
                .iter()
                .enumerate()
                .map(|(c, &(pos, normal, bone, joint))| {
                    found.joint_corners += usize::from(joint);
                    let normal = if model.drawing == Drawing::Shaded || model.drawing == Drawing::LitByNormals {
                        normal
                    } else {
                        None
                    };
                    found.built_normals += usize::from(normal.is_none());
                    let n = normal.or(face).unwrap_or(UP);
                    let position = pos.map(|v| (v as f64 / UNITS_PER_METRE) as f32);
                    b.corner(position, n, p.places[c], colour, bone, level)
                })
                .collect();
            for (half, t) in halves(p).iter().enumerate() {
                b.triangle(0, drawn_from(model.layer), mat, t.map(|c| ids[c]), ModelSource { mesh: j, primitive: k, half });
            }
        }
    }
    let (mesh, sources) = b.finish();
    found.layer_past += layers_past(&mesh, look);
    (mesh, sources, found)
}

/// Parts whose layer is past the colour rows their picture has.
fn layers_past(mesh: &Mesh, look: &Look) -> usize {
    mesh.parts
        .iter()
        .filter(|part| {
            let m = &mesh.materials[part.material as usize];
            let rows = look.pictures.iter().flatten().find(|(name, _)| {
                m.picture.strip_prefix("pictures3d/").is_some_and(|p| p == name || p.starts_with(&format!("{name}.p")))
            });
            rows.is_some_and(|(_, rows)| m.layer >= *rows)
        })
        .count()
}

/// The f32 holding the exact whole number `v` of units, if it is one; the error otherwise.
pub(crate) fn whole_units(v: f32, what: &str) -> Result<i64, String> {
    let units = f64::from(v) * UNITS_PER_METRE;
    if units.fract() != 0.0 || units.abs() > f64::from(i32::MAX) {
        return Err(format!("{what} {v} m is not a whole number of units"));
    }
    Ok(units as i64)
}

pub(crate) fn whole_texel(v: f32, what: &str) -> Result<u32, String> {
    if v.fract() != 0.0 || !(0.0..=f32::from(u16::MAX)).contains(&v) {
        return Err(format!("{what} {v} is not a whole texel"));
    }
    Ok(v as u32)
}

/// The mesh's parts cover its indices once, each a run of whole triangles with a material it has, and every index
/// names a corner; every list is as long as the corners.
pub(crate) fn check_shape(mesh: &Mesh) -> Result<(), String> {
    let corners = mesh.bones.len();
    if mesh.positions.len() != corners * 3
        || mesh.normals.len() != corners * 3
        || mesh.places.len() != corners * 2
        || mesh.colours.len() != corners * 4
    {
        return Err("its corner lists are not one entry a corner".into());
    }
    let mut next = 0;
    for part in &mesh.parts {
        if part.first != next || part.count % 3 != 0 || part.material as usize >= mesh.materials.len() {
            return Err(format!("its part {part:?} is not the next run of whole triangles with a material"));
        }
        next += part.count;
    }
    if next as usize != mesh.indices.len() || mesh.indices.iter().any(|&i| i as usize >= corners) {
        return Err("its parts do not cover its indices, or an index names no corner".into());
    }
    Ok(())
}

/// Every triangle of model `m`'s mesh maps back to the file: as many triangles as the file's primitives make (one a
/// triangle, two a quad, each once), each corner's f32 place the whole units of the file's corner it draws, each
/// texel place the file's, each bone its part's.
pub(crate) fn check_model(lib: &Models, owners: &Owners, look: &Look, m: usize, mesh: &Mesh, sources: &[ModelSource]) -> Result<(), String> {
    check_shape(mesh)?;
    let model = &lib.models[m];
    let mut want = 0;
    for (j, me) in model.meshes.iter().enumerate() {
        for (k, p) in me.primitives.iter().enumerate() {
            if (0..corner_count(p)).all(|c| owners.corners[m][j][k][c].is_some()) {
                want += halves(p).len();
            }
        }
    }
    if sources.len() != want || mesh.indices.len() != want * 3 {
        return Err(format!("{} triangles, the file's primitives make {want}", mesh.indices.len() / 3));
    }
    let mut seen = std::collections::HashSet::new();
    for (t, s) in sources.iter().enumerate() {
        if !seen.insert(*s) {
            return Err(format!("triangle {s:?} twice"));
        }
        let p = &model.meshes[s.mesh].primitives[s.primitive];
        let half = halves(p).get(s.half).ok_or_else(|| format!("no triangle {s:?}"))?;
        for (i, &c) in half.iter().enumerate() {
            let v = mesh.indices[t * 3 + i] as usize;
            let at = owners.corners[m][s.mesh][s.primitive][c].ok_or("a corner no part wrote")?;
            let corner = lib.models[at.model].meshes[at.mesh].corners[at.index];
            let file = [i64::from(corner.x), i64::from(corner.y), i64::from(corner.z)];
            for a in 0..3 {
                let got = whole_units(mesh.positions[v * 3 + a], "a corner")?;
                if got != file[a] {
                    return Err(format!("corner {v} axis {a}: {got} units, the file's {}", file[a]));
                }
            }
            for a in 0..2 {
                let got = whole_texel(mesh.places[v * 2 + a], "a texel place")?;
                if got != p.places[c][a] {
                    return Err(format!("corner {v}'s texel place {a}: {got}, the file's {}", p.places[c][a]));
                }
            }
            let bone = if look.character { bone_of(&lib.models[at.model].name) } else { 0 };
            if mesh.bones[v] != bone {
                return Err(format!("corner {v}'s bone {}, its part's {bone}", mesh.bones[v]));
            }
        }
    }
    Ok(())
}

/// Where a room's triangle came from: its group, its instance in the group, the mesh, primitive and triangle of the
/// instance's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RoomSource {
    pub(crate) group: usize,
    pub(crate) instance: usize,
    pub(crate) mesh: usize,
    pub(crate) primitive: usize,
    pub(crate) half: usize,
}

/// A library, the slots its primitives read and its look.
pub(crate) struct Library<'a> {
    pub(crate) models: &'a Models,
    pub(crate) owners: &'a Owners,
    pub(crate) look: &'a Look,
}

/// The library and model an instance's model use names: the chunk's own, or marked global the global library's.
fn instance_model<'a>(chunk: &Chunk, model: u32, own: &'a Library<'a>, global: Option<&'a Library<'a>>) -> Option<(&'a Library<'a>, usize)> {
    let using = chunk.models.get(model as usize)?;
    let lib = if using.global { global? } else { own };
    let m = lib.models.models.iter().position(|x| x.name == using.name)?;
    Some((lib, m))
}

/// One of a mesh's faces as the game draws it: its corners (3 or 4, in 1/4096 of a unit) and its model's layer.
pub(crate) struct Face {
    pub(crate) corners: Vec<[i64; 3]>,
    pub(crate) layer: u8,
}

/// Where the game's drawing puts a model's layer in its order, nearest last: layer 1 at 0, 0 at 2, 2 at 4, 3 at 33, 4
/// at 66 and 5 at 99 steps of its depth order (any other as 0). A model of a farther layer is drawn first, so it lies
/// under whatever shares its place: a notepad (1) is drawn over the counter it lies on (0), a picture frame (1) over its
/// wall (0), the café's back walls (3) over the walls behind them (4). Within one mesh the stacks hold it (`stacks`);
/// each part carries it (`MeshPart::behind`) for faces of two things in one plane, which the renderer orders.
fn drawn_from(layer: u8) -> u8 {
    match layer {
        1 => 0,
        2 => 4,
        3 => 33,
        4 => 66,
        5 => 99,
        _ => 2,
    }
}

/// How far a face may stand off another's plane and still lie in it (1/4096 of a unit): a twentieth of the game's
/// unit, 0.2 mm; ours, from the disc (the faces the game lays on others lie on them exactly, or nearly where a turned
/// instance rounds).
const IN_PLANE: f64 = 0.05 * ROTATION_ONE as f64;
/// How nearly two faces' planes must face one way (or the other): within about 0.8 degrees.
const SAME_WAY: f64 = 0.9999;

/// The stack of each face (`Mesh::stacks`), in `faces`' order: where faces lie in one plane over each other, how many
/// of them the game draws before it there (0 the one beneath). The game's rule is its drawing order: a farther layer
/// first (`drawn_from`); in one layer, of two faces at one depth the one handed over later is drawn first (the game
/// links each face in front of those already at its depth), so the earlier lies on top. In a depth buffer two faces in
/// one plane have the same depth to within its rounding, and which is seen would change pixel by pixel and frame by
/// frame; the renderer draws each step of a stack nearer in depth only, so the one the game draws last is the one seen.
pub(crate) fn stacks(faces: &[Face]) -> Vec<u8> {
    // Each face's triangles (a quad's two halves as the game splits it) and their plane.
    let mut halves = Vec::new();
    for (f, face) in faces.iter().enumerate() {
        let c: Vec<[f64; 3]> = face.corners.iter().map(|c| c.map(|v| v as f64)).collect();
        let split: &[[usize; 3]] = if c.len() == 4 { &[[0, 1, 2], [2, 1, 3]] } else { &[[0, 1, 2]] };
        for t in split {
            let p = [c[t[0]], c[t[1]], c[t[2]]];
            let Some(mut normal) = unit(cross(sub(p[1], p[0]), sub(p[2], p[0]))) else { continue };
            // One way for both sides of a plane: its largest part positive.
            let most = (0..3).max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(0);
            if normal[most] < 0.0 {
                normal = normal.map(|v| -v);
            }
            let offset = normal[0] * p[0][0] + normal[1] * p[0][1] + normal[2] * p[0][2];
            halves.push(Half { face: f, p, normal, offset });
        }
    }
    // Planes looked up by their way and offset (a cell of the offset each side too).
    let key = |h: &Half| -> [i64; 4] {
        [(h.normal[0] * 64.0).round() as i64, (h.normal[1] * 64.0).round() as i64, (h.normal[2] * 64.0).round() as i64, (h.offset / (IN_PLANE * 4.0)).floor() as i64]
    };
    let mut cells: HashMap<[i64; 4], Vec<usize>> = HashMap::new();
    for (i, h) in halves.iter().enumerate() {
        cells.entry(key(h)).or_default().push(i);
    }
    let mut over: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    for (i, a) in halves.iter().enumerate() {
        let k = key(a);
        for dk in -1..=1 {
            let Some(list) = cells.get(&[k[0], k[1], k[2], k[3] + dk]) else { continue };
            for &j in list {
                let b = &halves[j];
                if j <= i || a.face == b.face || over[a.face].contains(&b.face) {
                    continue;
                }
                let way = a.normal[0] * b.normal[0] + a.normal[1] * b.normal[1] + a.normal[2] * b.normal[2];
                if way < SAME_WAY || (a.offset - b.offset).abs() > IN_PLANE || !overlap(a, b) {
                    continue;
                }
                over[a.face].push(b.face);
                over[b.face].push(a.face);
            }
        }
    }
    // The game's order: the farther layer first; in one layer the later face first.
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by_key(|&f| (std::cmp::Reverse(drawn_from(faces[f].layer)), std::cmp::Reverse(f)));
    let mut place = vec![0usize; faces.len()];
    for (n, &f) in order.iter().enumerate() {
        place[f] = n;
    }
    let mut stack = vec![0u8; faces.len()];
    for &f in &order {
        stack[f] = over[f].iter().filter(|&&g| place[g] < place[f]).map(|&g| stack[g].saturating_add(1)).max().unwrap_or(0);
    }
    stack
}

/// A triangle of a face, in its plane: the face it is of, its corners, and its plane's way (one way for both sides)
/// and offset.
struct Half {
    face: usize,
    p: [[f64; 3]; 3],
    normal: [f64; 3],
    offset: f64,
}

/// Whether two triangles in one plane cover some of the same area (more than an edge): seen along the plane's
/// largest way, no edge of either has both wholly on one side (each shrunk by a hundredth to its middle, so a
/// shared edge or corner does not count).
fn overlap(a: &Half, b: &Half) -> bool {
    let most = (0..3).max_by(|&i, &j| a.normal[i].abs().total_cmp(&a.normal[j].abs())).unwrap_or(0);
    let (u, v) = match most {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let flat = |h: &Half| {
        let t = h.p.map(|p| [p[u], p[v]]);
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

/// An instance's corner in the chunk, in 1/4096 of a unit, exactly: its rotation (4096 = 1, row by row) applied to
/// the model's corner, plus its place.
fn placed(rotation: &[i16; 9], position: &[i32; 3], c: [i64; 3]) -> [i64; 3] {
    let r = |i: usize| i64::from(rotation[i]);
    std::array::from_fn(|a| r(a * 3) * c[0] + r(a * 3 + 1) * c[1] + r(a * 3 + 2) * c[2] + i64::from(position[a]) * ROTATION_ONE)
}

fn turned(rotation: &[i16; 9], n: [f64; 3]) -> [f64; 3] {
    let r = |i: usize| f64::from(rotation[i]);
    std::array::from_fn(|a| r(a * 3) * n[0] + r(a * 3 + 1) * n[1] + r(a * 3 + 2) * n[2])
}

/// Metres from 1/4096 of a unit, rounded once.
fn metres_of_fine(v: i64) -> f32 {
    (v as f64 / (ROTATION_ONE as f64 * UNITS_PER_METRE)) as f32
}

/// A chunk whole as one mesh in its own space: every group's instances, each its model's primitives placed by its
/// rotation and place, kept apart by group; an instance whose model the library it names does not hold (the chunk's
/// own, or marked global the map kind's) is left out, as the game draws nothing for it (its model found nowhere,
/// translation gfx/world.rs: an instance with no model header is passed over), each one named.
pub(crate) fn room_mesh(chunk: &Chunk, own: &Library, global: Option<&Library>) -> (Mesh, Vec<RoomSource>, Found, Vec<String>) {
    let mut b = Builder::new();
    let mut found = Found::default();
    let mut left_out = Vec::new();
    // The room's faces in the game's order (its groups, their instances, each model's primitives), each with its
    // model's layer, for which lies on which.
    let mut faces = Vec::new();
    for group in &chunk.groups {
        for inst in &group.instances {
            let Some((lib, m)) = instance_model(chunk, inst.model, own, global) else { continue };
            let model = &lib.models.models[m];
            for (j, mesh) in model.meshes.iter().enumerate() {
                for k in 0..mesh.primitives.len() {
                    if let Some(corners) = primitive_corners(lib.models, lib.owners, lib.look, (m, j, k)) {
                        let corners = corners.iter().map(|c| placed(&inst.rotation, &inst.position, c.0)).collect();
                        faces.push(Face { corners, layer: model.layer });
                    }
                }
            }
        }
    }
    let mut stack = stacks(&faces).into_iter();
    for (g, group) in chunk.groups.iter().enumerate() {
        for (i, inst) in group.instances.iter().enumerate() {
            let Some((lib, m)) = instance_model(chunk, inst.model, own, global) else {
                left_out.push(chunk.models.get(inst.model as usize).map_or_else(|| format!("model use {}", inst.model), |u| u.name.clone()));
                continue;
            };
            let model = &lib.models.models[m];
            for (j, mesh) in model.meshes.iter().enumerate() {
                for (k, p) in mesh.primitives.iter().enumerate() {
                    let Some(corners) = primitive_corners(lib.models, lib.owners, lib.look, (m, j, k)) else {
                        found.unwritten += 1;
                        continue;
                    };
                    let level = stack.next().unwrap_or(0);
                    let fine: Vec<[i64; 3]> = corners.iter().map(|c| placed(&inst.rotation, &inst.position, c.0)).collect();
                    let places: Vec<[f64; 3]> = fine.iter().map(|c| c.map(|v| v as f64)).collect();
                    let material = material_of(p, model.drawing, lib.look, 0);
                    found.no_picture += usize::from(material.picture.is_empty());
                    let mat = b.material(material);
                    let face = face_normal(&places);
                    found.flat_faces += usize::from(face.is_none());
                    let colour = colour_of(model.drawing);
                    let ids: Vec<u32> = corners
                        .iter()
                        .zip(&fine)
                        .enumerate()
                        .map(|(c, (&(_, normal, _, joint), f))| {
                            found.joint_corners += usize::from(joint);
                            let normal = match model.drawing {
                                Drawing::Shaded | Drawing::LitByNormals => {
                                    normal.and_then(|n| at_length_of(turned(&inst.rotation, n), n))
                                }
                                Drawing::Flat(_) => None,
                            };
                            found.built_normals += usize::from(normal.is_none());
                            let n = normal.or(face).unwrap_or(UP);
                            b.corner(f.map(metres_of_fine), n, p.places[c], colour, 0, level)
                        })
                        .collect();
                    for (half, t) in halves(p).iter().enumerate() {
                        let source = RoomSource { group: g, instance: i, mesh: j, primitive: k, half };
                        b.triangle(g as u16, drawn_from(model.layer), mat, t.map(|c| ids[c]), source);
                    }
                }
            }
        }
    }
    let (mesh, sources) = b.finish();
    (mesh, sources, found, left_out)
}

/// How a room's corners map back to the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoomExactness {
    /// Corners (each counted once) on a whole unit on every axis: exactly the file's integer placed.
    pub(crate) whole: usize,
    /// Corners between whole units on an axis (a turned instance): the exact value rounded once to f32.
    pub(crate) between: usize,
}

/// Every triangle of a room maps back to the files: as many triangles as its kept instances' primitives make, each
/// once and in its own group's part; each corner the f32 nearest the exact place of the file's corner (its instance's
/// rotation and place applied to the model's integer), on a whole unit exactly when that place is one, and within one
/// unit of the game's whole-number result; each texel place the file's.
pub(crate) fn check_room(chunk: &Chunk, own: &Library, global: Option<&Library>, mesh: &Mesh, sources: &[RoomSource]) -> Result<RoomExactness, String> {
    check_shape(mesh)?;
    let mut want = 0;
    for group in &chunk.groups {
        for inst in &group.instances {
            if let Some((lib, m)) = instance_model(chunk, inst.model, own, global) {
                for (j, me) in lib.models.models[m].meshes.iter().enumerate() {
                    for (k, p) in me.primitives.iter().enumerate() {
                        if (0..corner_count(p)).all(|c| lib.owners.corners[m][j][k][c].is_some()) {
                            want += halves(p).len();
                        }
                    }
                }
            }
        }
    }
    if sources.len() != want || mesh.indices.len() != want * 3 {
        return Err(format!("{} triangles, its instances' primitives make {want}", mesh.indices.len() / 3));
    }
    let mut group_of = vec![0u16; sources.len()];
    for part in &mesh.parts {
        for t in part.first / 3..(part.first + part.count) / 3 {
            group_of[t as usize] = part.group;
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut counted = std::collections::HashSet::new();
    let mut exact = RoomExactness::default();
    for (t, s) in sources.iter().enumerate() {
        if !seen.insert(*s) {
            return Err(format!("triangle {s:?} twice"));
        }
        if usize::from(group_of[t]) != s.group {
            return Err(format!("triangle {s:?} in group {}'s part", group_of[t]));
        }
        let inst = &chunk.groups[s.group].instances[s.instance];
        let (lib, m) = instance_model(chunk, inst.model, own, global).ok_or("a triangle of a left-out instance")?;
        let p = &lib.models.models[m].meshes[s.mesh].primitives[s.primitive];
        let half = halves(p).get(s.half).ok_or_else(|| format!("no triangle {s:?}"))?;
        for (i, &c) in half.iter().enumerate() {
            let v = mesh.indices[t * 3 + i] as usize;
            let at = lib.owners.corners[m][s.mesh][s.primitive][c].ok_or("a corner no part wrote")?;
            let corner = lib.models.models[at.model].meshes[at.mesh].corners[at.index];
            let fine = placed(&inst.rotation, &inst.position, [i64::from(corner.x), i64::from(corner.y), i64::from(corner.z)]);
            let mut whole = true;
            for a in 0..3 {
                let got = mesh.positions[v * 3 + a];
                if got != metres_of_fine(fine[a]) {
                    return Err(format!("corner {v} axis {a}: {got} m, not the nearest f32 to {} / 4096 units", fine[a]));
                }
                let game = fine[a] >> 12;
                let units = f64::from(got) * UNITS_PER_METRE;
                if (units - game as f64).abs() > 1.0 {
                    return Err(format!("corner {v} axis {a}: {units} units, the game's whole number {game}"));
                }
                if fine[a] % ROTATION_ONE == 0 {
                    if units != game as f64 {
                        return Err(format!("corner {v} axis {a}: {units} units, exactly {game} in the files"));
                    }
                } else {
                    whole = false;
                }
            }
            if counted.insert(v) {
                if whole {
                    exact.whole += 1;
                } else {
                    exact.between += 1;
                }
            }
            for a in 0..2 {
                let got = whole_texel(mesh.places[v * 2 + a], "a texel place")?;
                if got != p.places[c][a] {
                    return Err(format!("corner {v}'s texel place {a}: {got}, the file's {}", p.places[c][a]));
                }
            }
        }
    }
    Ok(exact)
}

/// A character's skeleton from its animation file: each bone's parent (-1 a root) and its place at rest, the file's
/// first keyframe where the bone has values there, else its bind pose (no turn, its initial translation): rotations
/// in 1/128 as the file has them, translations shifted back by the file's scale, in metres (units / 256).
pub(crate) fn skeleton(anim: &Anim) -> Skeleton {
    let first = anim.keyframes.first();
    let mut s = Skeleton::default();
    for bone in &anim.bones {
        s.parents.push(i16::from(bone.parent.max(-1)));
        let rotation: [f32; 9] = match (first, usize::try_from(bone.rotation)) {
            (Some(k), Ok(r)) if r < anim.rotated_bones as usize => k.rotation(r).map(|v| f32::from(v) / 128.0),
            _ => [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        };
        let translation = match (first, usize::try_from(bone.translation)) {
            (Some(k), Ok(t)) if t < anim.translated_bones as usize => k.translation(t),
            _ => bone.initial_translation,
        };
        s.rest.extend_from_slice(&rotation);
        s.rest.extend(translation.map(|v| ((i32::from(v) << anim.scale_log2) as f64 / UNITS_PER_METRE) as f32));
    }
    s
}

/// What was written, counted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Written {
    pub(crate) libraries: usize,
    pub(crate) model_meshes: usize,
    pub(crate) rooms: usize,
    pub(crate) skeletons: usize,
    pub(crate) corners: usize,
    pub(crate) triangles: usize,
    /// The instances left out, their model in no library the game looks in: `<chunk> <model>`, each one.
    pub(crate) left_out: Vec<String>,
    pub(crate) rooms_without_kind: Vec<String>,
    /// Character libraries no kind of the character table names (drawn with the map's blend number, no skeleton).
    pub(crate) characters_not_in_table: Vec<String>,
    pub(crate) room_exactness: RoomExactness,
    pub(crate) found: Found,
}

/// A character library's facts: its blend number and its animation file (from the first kind of the character table
/// naming it; none for a character the game loads by its own code).
pub(crate) struct CharacterLibrary {
    pub(crate) blend: u8,
    pub(crate) animation: Option<String>,
    /// A kind of the character table names it.
    pub(crate) in_table: bool,
}

/// The model library record name of each file a character kind names as its model, with its kind's blend and
/// animation file (the first kind naming it); then every other library of the characters' folder, with the map's
/// blend number (no kind gives it one) and no animation file.
pub(crate) fn character_libraries(d: &Disc) -> Result<HashMap<String, CharacterLibrary>, String> {
    let tables = crate::tables3d::tables3d(d)?;
    let path_of = |n: i16| usize::try_from(n).ok().and_then(|n| d.state.table.get(n)).map(|e| e.path());
    let mut out = HashMap::new();
    for kind in &tables.characters {
        let Some(model) = path_of(kind.model_file) else { continue };
        out.entry(crate::banks::record_name(&model))
            .or_insert(CharacterLibrary { blend: kind.blend & 3, animation: path_of(kind.animation_file), in_table: true });
    }
    for path in crate::models::model_files(d).into_iter().filter(|p| p.starts_with(crate::pictures3d::CHARACTER_FOLDER)) {
        out.entry(crate::banks::record_name(&path)).or_insert(CharacterLibrary { blend: MAP_BLEND, animation: None, in_table: false });
    }
    Ok(out)
}

/// Writes every model library's models, every chunk as a room and every character library's skeleton, each checked
/// against the files before it is written.
pub(crate) fn convert(d: &Disc, data: &Path, index: &Pictures3d) -> Result<Written, String> {
    let mut w = Written::default();
    let characters = character_libraries(d)?;
    // Every model library: its models (in every palette of a character's), its skeleton.
    let mut libraries: HashMap<String, (Models, Owners, Look)> = HashMap::new();
    for path in crate::models::model_files(d) {
        let lib = crate::models::library(&d.file(&path)?).map_err(|e| format!("{path}: {e}"))?;
        let name = crate::banks::record_name(&path);
        let character = characters.get(&name);
        if character.is_some_and(|c| !c.in_table) {
            w.characters_not_in_table.push(name.clone());
        }
        let look = Look::of(&lib, index, character.map_or(MAP_BLEND, |c| c.blend), character.is_some());
        let owners = owners(&lib);
        for m in 0..lib.models.len() {
            for palette in 0..look.palettes {
                let (mut mesh, sources, found) = model_mesh(&lib, &owners, &look, m, palette);
                check_model(&lib, &owners, &look, m, &mesh, &sources).map_err(|e| format!("{name} model {m}: {e}"))?;
                let record = if palette == 0 { format!("{name}.{m}") } else { format!("{name}.{m}.p{palette}") };
                w.corners += mesh.bones.len();
                w.triangles += mesh.indices.len() / 3;
                if palette == 0 {
                    w.found.add(&found);
                }
                d.source(format!("{}/{record}", Mesh::KIND), &path);
                write_record(data, &record, &mut mesh).map_err(|e| format!("meshes/{record}: {e}"))?;
                w.model_meshes += 1;
            }
        }
        if let Some(path) = character.and_then(|c| c.animation.as_deref()) {
            let anim = crate::anims::anim(path, &d.file(path)?)?;
            d.source(format!("{}/{name}", Skeleton::KIND), path);
            write_record(data, &name, &mut skeleton(&anim)).map_err(|e| format!("skeletons/{name}: {e}"))?;
            w.skeletons += 1;
        }
        libraries.insert(name, (lib, owners, look));
        w.libraries += 1;
    }
    // Every chunk: a room, its global models from its map kind's global library, checked and written; and every
    // model of the chunk's own library, each its own mesh as a model library's are: the map's code finds an object's
    // model there (the alley's wheelchair wheel), and the scene draws it by `meshes/<chunk>.<model>`.
    eprintln!("[meshes] libraries done ({}), loading chunks...", w.libraries);
    let kinds = crate::maps::maps(d)?.kinds;
    for item in crate::chunks::chunks(d) {
        let (file, chunk) = item?;
        let kind = kinds
            .iter()
            .filter(|k| !k.tag.is_empty() && file.name.len() == k.tag.len() + 4)
            .filter(|k| game::records::chunks::grid_place(&file.name, &k.tag).is_some())
            .max_by_key(|k| k.tag.len());
        if kind.is_none() {
            w.rooms_without_kind.push(file.name.clone());
        }
        let global_name = kind
            .and_then(|k| usize::try_from(k.chunk_models_file).ok())
            .and_then(|n| d.state.table.get(n))
            .map(|e| crate::banks::record_name(&e.path()));
        let global = global_name.as_ref().and_then(|n| libraries.get(n));
        let global = global.map(|(models, owners, look)| Library { models, owners, look });
        let chunk_path = d.state.table[file.file as usize].path();
        let own_owners = owners(&chunk.library);
        let own_look = Look::of(&chunk.library, index, MAP_BLEND, false);
        let own = Library { models: &chunk.library, owners: &own_owners, look: &own_look };
        for m in 0..chunk.library.models.len() {
            let (mut mesh, sources, found) = model_mesh(&chunk.library, &own_owners, &own_look, m, 0);
            check_model(&chunk.library, &own_owners, &own_look, m, &mesh, &sources).map_err(|e| format!("{} model {m}: {e}", file.name))?;
            w.found.add(&found);
            w.corners += mesh.bones.len();
            w.triangles += mesh.indices.len() / 3;
            let record = format!("{}.{m}", file.name);
            d.source(format!("{}/{record}", Mesh::KIND), &chunk_path);
            write_record(data, &record, &mut mesh).map_err(|e| format!("meshes/{record}: {e}"))?;
            w.model_meshes += 1;
        }
        let (mut mesh, sources, found, left_out) = room_mesh(&chunk, &own, global.as_ref());
        let exact = check_room(&chunk, &own, global.as_ref(), &mesh, &sources).map_err(|e| format!("room {}: {e}", file.name))?;
        w.room_exactness.whole += exact.whole;
        w.room_exactness.between += exact.between;
        w.left_out.extend(left_out.into_iter().map(|m| format!("{} {m}", file.name)));
        w.found.add(&found);
        w.corners += mesh.bones.len();
        w.triangles += mesh.indices.len() / 3;
        d.source(format!("{}/{}", Mesh::KIND, file.name), &chunk_path);
        write_record(data, &file.name, &mut mesh).map_err(|e| format!("meshes/{}: {e}", file.name))?;
        w.rooms += 1;
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square (1/4096 of a unit) from (x0, z0) to (x1, z1) at height y, as a quad.
    fn square(x0: i64, z0: i64, x1: i64, z1: i64, y: i64, layer: u8) -> Face {
        Face { corners: vec![[x0, y, z0], [x1, y, z0], [x0, y, z1], [x1, y, z1]], layer }
    }

    /// The stacks follow the game's drawing order: a nearer layer lies over a farther one whatever order the faces
    /// come in (a notepad, layer 1, on its counter, layer 0); in one layer the face handed over first lies on top; a
    /// face that only shares an edge, or stands off the plane, or lies in another plane, is no stack; a third face over
    /// both is a step higher.
    #[test]
    fn stacks_follow_the_games_drawing_order() {
        let k = ROTATION_ONE;
        let counter = || square(0, 0, 10 * k, 10 * k, 0, 0);
        let pad = || square(2 * k, 2 * k, 4 * k, 4 * k, 0, 1);
        assert_eq!(stacks(&[counter(), pad()]), [0, 1]);
        assert_eq!(stacks(&[pad(), counter()]), [1, 0], "the nearer layer on top, handed over first or last");
        let one_layer = [square(0, 0, 4 * k, 4 * k, 0, 0), square(2 * k, 2 * k, 6 * k, 6 * k, 0, 0)];
        assert_eq!(stacks(&one_layer), [1, 0], "one layer: the face handed over first is drawn last");
        let beside = [square(0, 0, 4 * k, 4 * k, 0, 0), square(4 * k, 0, 8 * k, 4 * k, 0, 0)];
        assert_eq!(stacks(&beside), [0, 0], "an edge shared is no overlap");
        let above = [square(0, 0, 4 * k, 4 * k, 0, 0), square(0, 0, 4 * k, 4 * k, -k / 4, 0)];
        assert_eq!(stacks(&above), [0, 0], "a quarter of a unit (1 mm) off the plane is not in it");
        let wall = Face { corners: vec![[0, 0, 0], [4 * k, 0, 0], [0, -4 * k, 0], [4 * k, -4 * k, 0]], layer: 1 };
        assert_eq!(stacks(&[square(0, 0, 4 * k, 4 * k, 0, 0), wall]), [0, 0], "another plane");
        let three = [square(0, 0, 10 * k, 10 * k, 0, 4), square(k, k, 9 * k, 9 * k, 0, 0), square(2 * k, 2 * k, 3 * k, 3 * k, 0, 1)];
        assert_eq!(stacks(&three), [0, 1, 2]);
    }
    use crate::disc::test_disc;
    use engine::named::read_record;
    use game::records::chunks::{Group, Instance, ModelUse, Numbers};
    use game::records::models::{Corner, Material as LibMaterial, Mesh as LibMesh, Model, Normal};
    use game::records::pictures3d::Entry;

    fn quad_model(name: &str, drawing: Drawing, first: u32, corners: Vec<Corner>, prims: Vec<Primitive>, normals: Vec<Normal>) -> Model {
        Model {
            name: name.into(),
            drawing,
            layer: 0,
            first_corner: first,
            first_normal: first,
            meshes: vec![LibMesh { corners, normals, shaded_corners: Default::default(), primitives: prims }],
        }
    }

    /// A small library by hand: part "01A" drawn first owns slots 0-3; part "02B" drawn after it shares slot 2 (a
    /// joint corner: 01A's corner, on bone 1) and owns slots 4-5.
    fn joint_library() -> Models {
        let c = |x, y, z| Corner { x, y, z };
        let quad = Primitive { corners: [0, 1, 2, 3], triangle: false, shades: [0, 0, 0, 0], places: [[1, 2], [3, 4], [5, 6], [7, 8]], material: Some(0), colours: 2, semi: true };
        let tri = Primitive { corners: [4, 5, 2, 2], triangle: true, shades: [4, 5, 0, 0], places: [[9, 10], [11, 12], [13, 14], [0, 0]], material: Some(0), colours: 0, semi: false };
        let n = |x, y, z| Normal { x, y, z, corners: 0 };
        Models {
            materials: vec![LibMaterial { name: "TEX".into() }],
            models: vec![
                quad_model("02B", Drawing::LitByNormals, 4, vec![c(100, 0, 0), c(0, 100, 0)], vec![tri], vec![n(127, 0, 0), n(0, 127, 0)]),
                quad_model("01A", Drawing::LitByNormals, 0, vec![c(0, 0, 0), c(256, 0, 0), c(0, -256, 0), c(256, -256, 0)], vec![quad], vec![n(0, 0, -127)]),
            ],
            draw_order: game::records::chunks::Numbers(vec![1, 0]),
        }
    }

    fn index() -> Pictures3d {
        Pictures3d { pictures: vec![Entry { name: "tex".into(), material: "TEX".into(), rows: 4, palettes: 2 }] }
    }

    /// Positions in metres from the file's units, the quad split 0-1-2 / 2-1-3, the joint corner from the part drawn
    /// before on its bone, normals from the file, the material by the game's numbers; the check passes, and a changed
    /// corner, place or bone fails it.
    #[test]
    fn a_library_by_hand() {
        let lib = joint_library();
        let owners = owners(&lib);
        let look = Look::of(&lib, &index(), 2, true);
        assert_eq!((look.blend, look.palettes), (Blend::Subtract, 2));

        let (mesh, sources, found) = model_mesh(&lib, &owners, &look, 1, 0);
        assert_eq!(mesh.indices, [0, 1, 2, 2, 1, 3]);
        assert_eq!(&mesh.positions[3..6], &[1.0, 0.0, 0.0]);
        assert_eq!(&mesh.positions[6..9], &[0.0, -1.0, 0.0]);
        assert_eq!(&mesh.places[..4], &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(mesh.bones, [1, 1, 1, 1]);
        // The file's normal (0, 0, -127) faces into the wall, as its corner order does: the mesh's faces out, +z, at
        // the game's length (127 of 128).
        assert_eq!(&mesh.normals[..3], &[0.0, 0.0, 127.0 / 128.0]);
        assert_eq!(mesh.materials, [Material { picture: "pictures3d/tex".into(), layer: 2, blend: Blend::Subtract, see_through: true, dither: true, ordered_at: 0.0, flat: false }]);
        assert_eq!(mesh.bounds, [0.0, -1.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(found, Found::default());
        check_model(&lib, &owners, &look, 1, &mesh, &sources).unwrap();

        // Part 02B: its third corner is slot 2, 01A's corner (0, -256, 0) on bone 1; its own on bone 2.
        let (mesh, sources, found) = model_mesh(&lib, &owners, &look, 0, 1);
        assert_eq!(mesh.bones, [2, 2, 1]);
        assert_eq!(&mesh.positions[6..9], &[0.0, -1.0, 0.0]);
        assert_eq!(&mesh.normals[..3], &[-127.0 / 128.0, 0.0, 0.0]);
        assert_eq!(found.joint_corners, 1);
        assert_eq!(mesh.materials[0].picture, "pictures3d/tex.p1");
        assert_eq!((mesh.materials[0].blend, mesh.materials[0].see_through), (Blend::Opaque, false));
        check_model(&lib, &owners, &look, 0, &mesh, &sources).unwrap();

        let mut bad = mesh.clone();
        bad.positions[0] += 1.0 / 512.0;
        assert!(check_model(&lib, &owners, &look, 0, &bad, &sources).is_err());
        let mut bad = mesh.clone();
        bad.places[0] = 10.0;
        assert!(check_model(&lib, &owners, &look, 0, &bad, &sources).is_err());
        let mut bad = mesh.clone();
        bad.bones[2] = 2;
        assert!(check_model(&lib, &owners, &look, 0, &bad, &sources).is_err());
        assert!(check_model(&lib, &owners, &look, 0, &bad, &sources[..0]).is_err());
    }

    /// A room by hand: an instance turned a quarter turn about y lands on whole units, one turned by another angle
    /// between them (the nearest f32), both checked; an instance of a model neither library has is left out.
    #[test]
    fn a_room_by_hand() {
        let lib = joint_library();
        let owners = owners(&lib);
        let look = Look::of(&lib, &index(), MAP_BLEND, false);
        let own = Library { models: &lib, owners: &owners, look: &look };
        let quarter = [0, 0, 4096, 0, 4096, 0, -4096, 0, 0];
        let odd = [4000, 0, 879, 0, 4096, 0, -879, 0, 4000];
        let chunk = Chunk {
            models: vec![ModelUse { name: "01A".into(), global: false }, ModelUse { name: "NONE".into(), global: false }],
            groups: vec![
                Group { instances: vec![Instance { model: 0, rotation: quarter, position: [256, 0, -512] }], ..Group::default() },
                Group {
                    instances: vec![
                        Instance { model: 0, rotation: odd, position: [0, 0, 0] },
                        Instance { model: 1, rotation: quarter, position: [0, 0, 0] },
                    ],
                    ..Group::default()
                },
            ],
            ..Chunk::default()
        };
        let (mesh, sources, _, left_out) = room_mesh(&chunk, &own, None);
        assert_eq!(left_out.len(), 1);
        assert_eq!(mesh.parts.iter().map(|p| (p.group, p.count)).collect::<Vec<_>>(), [(0, 6), (1, 6)]);
        // Corner 1 (256, 0, 0) turned a quarter: (0, 0, -256), then placed at (256, 0, -512): (1, 0, -3) metres.
        assert_eq!(&mesh.positions[3..6], &[1.0, 0.0, -3.0]);
        // The material: a map's blend (add) for its see-through texels.
        assert_eq!(mesh.materials[0].blend, Blend::Add);
        let exact = check_room(&chunk, &own, None, &mesh, &sources).unwrap();
        assert_eq!(exact, RoomExactness { whole: 4 + 2, between: 2 });
        let mut bad = mesh.clone();
        bad.positions[3] = 1.0 + 1.0 / 256.0;
        assert!(check_room(&chunk, &own, None, &bad, &sources).is_err());
    }

    /// A road as the town holds it (THR0000's model THR0004: a level quad at y 0, its file normal (0, 127, 0)): its
    /// mesh normals face up (-y), from the file and from its face alike; the game's light (the file normal times the
    /// way from the light to the corner) and ours (the mesh normal times the way to the light) give the same number, so
    /// a light above lights it and one below does not, in both.
    #[test]
    fn a_roads_normal_faces_up_and_the_games_light_agrees() {
        let c = |x, y, z| Corner { x, y, z };
        let quad = Primitive { corners: [0, 1, 2, 3], triangle: false, shades: [0, 1, 2, 3], places: [[0, 0]; 4], material: None, colours: 0, semi: false };
        let file = Normal { x: 0, y: 127, z: 0, corners: 4 };
        let road = |drawing| Models {
            materials: vec![],
            models: vec![Model {
                name: "ROAD".into(),
                drawing,
                layer: 0,
                first_corner: 0,
                first_normal: 0,
                meshes: vec![LibMesh {
                    corners: vec![c(-6, 0, 2054), c(256, 0, 2054), c(-6, 0, 1792), c(256, 0, 1792)],
                    normals: vec![file],
                    shaded_corners: Numbers(vec![0, 1, 2, 3]),
                    primitives: vec![quad],
                }],
            }],
            draw_order: Numbers(vec![0]),
        };
        for drawing in [Drawing::Shaded, Drawing::Flat(2)] {
            let lib = road(drawing);
            let owners = owners(&lib);
            let look = Look::of(&lib, &Pictures3d::default(), MAP_BLEND, false);
            let (mesh, _, found) = model_mesh(&lib, &owners, &look, 0, 0);
            assert_eq!(found.built_normals, if drawing == Drawing::Shaded { 0 } else { 4 });
            // The file's at its length (127 of 128); a flat model's built from its face, one long.
            let up = if drawing == Drawing::Shaded { -127.0 / 128.0 } else { -1.0 };
            assert!(mesh.normals.chunks_exact(3).all(|n| n == [0.0, up, 0.0]), "{drawing:?}: {:?}", mesh.normals);
        }
        // A short normal (the alley's wheelchair wheel's are about 12 long) keeps its length: the game's light reaches
        // the surface by that share. Its way is the file's turned round, as every normal.
        let mut short = road(Drawing::Shaded);
        short.models[0].meshes[0].normals[0] = Normal { x: 0, y: 12, z: 0, corners: 4 };
        let look = Look::of(&short, &Pictures3d::default(), MAP_BLEND, false);
        let (mesh, _, _) = model_mesh(&short, &owners(&short), &look, 0, 0);
        assert!(mesh.normals.chunks_exact(3).all(|n| n == [0.0, -12.0 / 128.0, 0.0]), "{:?}", mesh.normals);
        let corner = [1.0, 0.0, 7.0];
        let ours = [0.0, -1.0, 0.0];
        let file = [0.0, f64::from(file.y) / 127.0, 0.0];
        for (light, lit) in [([1.5, -2.0, 8.0], true), ([1.5, 2.0, 8.0], false)] {
            let game = dot(file, sub(corner, light));
            let modern = dot(ours, sub(light, corner));
            assert_eq!(game, modern);
            assert_eq!(game > 0.0, lit, "a light at {light:?}");
        }
    }

    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    /// On the player's disc every normal faces out: the town's level faces (its roads and pavements) face up, THR0000's
    /// road corner at (1, 0, 7) m among them; Harry's normals point out of his parts.
    #[test]
    fn the_discs_normals_face_out() {
        let disc = test_disc();
        let index = Pictures3d::default();
        let library = |path: &str| {
            let lib = crate::models::library(&disc.file(path).unwrap()).unwrap();
            let owners = owners(&lib);
            let look = Look::of(&lib, &index, MAP_BLEND, false);
            (lib, owners, look)
        };
        // Harry: each corner's normal against its way out of its part's middle.
        let (hero, hero_owners, hero_look) = library("CHARA/HERO.ILM");
        let (mut out, mut into) = (0, 0);
        for m in 0..hero.models.len() {
            let own: Vec<[f64; 3]> = hero.models[m].meshes.iter().flat_map(|x| &x.corners).map(|c| [c.x, c.y, c.z].map(f64::from)).collect();
            let middle: [f64; 3] = std::array::from_fn(|a| own.iter().map(|c| c[a]).sum::<f64>() / own.len().max(1) as f64);
            let (mesh, _, _) = model_mesh(&hero, &hero_owners, &hero_look, m, 0);
            for (p, n) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
                let way = sub(std::array::from_fn(|a| f64::from(p[a]) * UNITS_PER_METRE), middle);
                if dot(std::array::from_fn(|a| f64::from(n[a])), way) > 0.0 { out += 1 } else { into += 1 }
            }
        }
        assert!(out > 20 * into, "Harry's normals out {out}, into {into}");

        // The town's rooms: every level face's normals, up or down.
        let kinds = crate::maps::maps(disc).unwrap().kinds;
        let thr = kinds.iter().find(|k| k.tag == "THR").unwrap();
        let global_path = disc.state.table[usize::try_from(thr.chunk_models_file).unwrap()].path();
        let (glib, gowners, glook) = library(&global_path);
        let global = Library { models: &glib, owners: &gowners, look: &glook };
        let (mut up, mut down, mut road) = (0, 0, 0);
        for (file, chunk) in crate::chunks::chunks(disc).unwrap() {
            if game::records::chunks::grid_place(&file.name, "THR").is_none() || file.name.len() != 7 {
                continue;
            }
            let own_owners = owners(&chunk.library);
            let own_look = Look::of(&chunk.library, &index, MAP_BLEND, false);
            let own = Library { models: &chunk.library, owners: &own_owners, look: &own_look };
            let (mesh, _, _, _) = room_mesh(&chunk, &own, Some(&global));
            for t in mesh.indices.chunks_exact(3) {
                let at = |k: usize| &mesh.positions[t[k] as usize * 3..t[k] as usize * 3 + 3];
                if !(at(0)[1] == at(1)[1] && at(1)[1] == at(2)[1]) {
                    continue;
                }
                for &v in t {
                    let (p, n) = (&mesh.positions[v as usize * 3..][..3], &mesh.normals[v as usize * 3..][..3]);
                    if n[1] < -0.9 { up += 1 } else if n[1] > 0.9 { down += 1 }
                    if file.name == "THR0000" && p == [1.0, 0.0, 7.0] {
                        // Up, at the game's length (its file normal is 127 long).
                        let size = [n[0].abs(), n[1].abs(), n[2].abs()];
                        assert_eq!(size, [0.0, 127.0 / 128.0, 0.0], "THR0000's road at (1, 0, 7) m: {n:?}");
                        assert!(n[1] < 0.0, "THR0000's road at (1, 0, 7) m faces up: {n:?}");
                        road += 1;
                    }
                }
            }
        }
        eprintln!("Harry's normals out {out}, into {into}; the town's level faces up {up}, down {down}");
        assert!(road > 0, "THR0000's road corner found");
        assert!(up > 10 * down, "the town's level faces: up {up}, down {down}");
    }

    #[test]
    fn bones_and_blends() {
        assert_eq!((bone_of("01CHEST_"), bone_of("17HEAD"), bone_of("LEAF_1"), bone_of("9")), (1, 17, 0, 0));
        let blends = [0, 1, 2, 3, 5].map(blend_of_number);
        assert_eq!(blends, [Blend::Average, Blend::Add, Blend::Subtract, Blend::AddQuarter, Blend::Add]);
    }

    /// Every library and chunk of the player's disc into meshes, each checked against the files as it is written;
    /// Harry's chest's first triangle as the file holds it, its joint corners on the part drawn before; a room read
    /// back as written.
    #[test]
    fn the_discs_meshes() {
        let disc = test_disc();
        let data = std::env::temp_dir().join(format!("sh-convert-meshes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let index = crate::pictures3d::convert(disc, &data).unwrap();
        let w = convert(disc, &data, &index).unwrap();
        eprintln!("{w:#?}");
        assert_eq!(w.libraries, 79);
        assert!(w.rooms > 400, "{} rooms", w.rooms);
        assert!(w.rooms_without_kind.len() < w.rooms / 10, "{:?}", w.rooms_without_kind);

        // Harry's chest (CHARA-HERO model 0): its first primitive the triangle of slots 67, 37, 35; slots 37 and 35
        // are below its first slot 50, written by the parts drawn before it.
        let hero: Mesh = read_record(&data, "CHARA-HERO.0").unwrap();
        let lib = crate::models::library(&disc.file("CHARA/HERO.ILM").unwrap()).unwrap();
        let owners = owners(&lib);
        let first = lib.models[0].meshes[0].primitives[0];
        assert_eq!(first.corners[..3], [67, 37, 35]);
        let own = lib.models[0].meshes[0].corners[67 - 50];
        assert!(hero.positions.chunks_exact(3).any(|p| p == [f32::from(own.x) / 256.0, f32::from(own.y) / 256.0, f32::from(own.z) / 256.0]));
        let joint = owners.corners[0][0][0][1].unwrap();
        assert_ne!(joint.model, 0);
        assert!(lib.draw_order.iter().position(|&m| m as usize == joint.model) < lib.draw_order.iter().position(|&m| m == 0));
        assert!(hero.bones.iter().any(|&b| b == 1) && hero.bones.iter().any(|&b| b != 1), "its own bone and a joint's");
        let skeleton: Skeleton = read_record(&data, "CHARA-HERO").unwrap();
        assert!(!skeleton.parents.is_empty() && skeleton.rest.len() == skeleton.parents.len() * 12);

        // A room of the town read back: its parts by group, every material's picture written.
        let room: Mesh = read_record(&data, "THRFF03").unwrap();
        assert!(!room.indices.is_empty());
        assert!(room.parts.windows(2).all(|p| p[0].group <= p[1].group));
        for m in &room.materials {
            if !m.picture.is_empty() {
                let name = m.picture.strip_prefix("pictures3d/").unwrap();
                let p: engine::assets::Picture = read_record(&data, name).unwrap();
                assert!(m.layer < p.layers, "{m:?}");
            }
        }

        // A chunk's own library's models are meshes of their own: the alley's wheelchair wheel, THRF906's WHEEL1_H
        // and WHEEL2_H (models 15 and 16), which map0_s00's code draws as the map's objects; every chunk's every own model.
        let chunks = crate::chunks::chunks(disc).unwrap();
        let alley = &chunks.iter().find(|(f, _)| f.name == "THRF906").unwrap().1;
        for (m, name) in [(15, "WHEEL1_H"), (16, "WHEEL2_H")] {
            assert_eq!(alley.library.models[m].name, name);
            let wheel: Mesh = read_record(&data, &format!("THRF906.{m}")).unwrap();
            assert!(!wheel.indices.is_empty(), "{name}");
            // Its normals are about a tenth long on the disc (12 to 13 of 128), and the game's light takes them so:
            // the mesh keeps that length.
            for n in wheel.normals.chunks_exact(3) {
                let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!((0.08..0.12).contains(&length), "{name}'s normal {n:?}: {length}");
            }
        }
        for (f, c) in &chunks {
            for m in 0..c.library.models.len() {
                assert!(read_record::<Mesh>(&data, &format!("{}.{m}", f.name)).is_ok(), "{} model {m}", f.name);
            }
        }

        // An instance is left out of a room only where the game finds no model either: its model's name is not in the
        // library the game looks in (the chunk's own file, or marked global its map kind's shared file, found here by
        // its name `<tag>_GLB.PLM`), translation world/ipd.rs `link_models`, gfx/world.rs (no header: passed over).
        let shared = |tag: &str| -> Vec<String> {
            let path = crate::models::model_files(disc).into_iter().find(|p| p.ends_with(&format!("/{tag}_GLB.PLM")));
            path.map(|p| crate::models::library(&disc.file(&p).unwrap()).unwrap().models.into_iter().map(|m| m.name).collect())
                .unwrap_or_default()
        };
        eprintln!("left out: {} instances", w.left_out.len());
        assert!(!w.left_out.is_empty());
        for l in &w.left_out {
            let (chunk_name, model) = l.split_once(' ').unwrap();
            let chunk = &chunks.iter().find(|(f, _)| f.name == chunk_name).unwrap().1;
            let using = chunk.models.iter().find(|u| u.name == model).unwrap();
            if using.global {
                // The tag: the name less its place's four characters (a kind with no shared file has none to find).
                let tag = &chunk_name[..chunk_name.len() - 4];
                assert!(!shared(tag).iter().any(|n| n == model), "{l}: its map kind's shared file has it");
            } else {
                assert!(!chunk.library.models.iter().any(|m| m.name == model), "{l}: its chunk has it");
            }
        }
        let _ = std::fs::remove_dir_all(&data);
    }
}
