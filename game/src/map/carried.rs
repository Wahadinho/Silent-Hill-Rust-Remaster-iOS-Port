// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The set carried on past its end (the owner's verdicts of Dec 11 and 12 on the Widescreen scans;
//! docs/notes/widescreen-fixes.md, "Where the set ends" and "Holes mended").
//!
//! Some of the game's cameras stand outside the set, just behind a wall that faces into the place: by the game's
//! facing rule that wall is not drawn, so the camera looks through it. A surface that meets that wall ends at it, and
//! the game's own screen was framed so its end stayed out of sight (in the church, under the cutscene's bar). A wider
//! picture looks past the end, behind the set, where nothing was built: a flat patch of the fog's colour. And in a few
//! places the set has a hole the game's own screen shows too: a wall panel left out behind a box, the ground ending
//! at a fence. Here such a surface is carried on in its own plane: past each of its end edges a strip as wide as its
//! last row of faces (or as wide as the row says: a gap's width), the surface's own picture mirrored at the edge (so
//! it joins without a seam; then back again, and so on), as real set at its real depth, lit and fogged as its room.
//!
//! Two kinds, kept apart (`Kind`):
//! - `Sides`: a piece for the wide picture's sides alone. With Widescreen on alone; handed over as a room shown only in
//!   the picture's sides (`Frame::hand_room_beside`): the renderer cuts it at the game's own screen's sides, pixel for
//!   pixel, so the picture's middle, the game's 4:3, is never drawn over. Nothing read or made with Widescreen off.
//! - `Whole`: a hole in the set mended for every picture, with Widescreen off too (the owner's choice, Dec 12: a
//!   deliberate change of ours from the original, docs/plan/what-we-changed.md). Handed over as a room that mends
//!   (`Frame::hand_room_mended`), drawn everywhere.
//! Either way for the drawing alone: the chunk's own converted mesh is read for the drawing (`Loads::request_drawn`:
//! never the file queue, never waited for), the pieces are made from its faces once and handed to the drawing as
//! records made in memory (`Loads::hand_made`); nothing of them reaches the game's rules, casts a shadow or is part of
//! the game's question about a pixel. A piece has no baked grounding.
//!
//! The places are the owner's verdicts on the scans (work/wide-scan, work/wide-scan-2: fix these; the windows, the
//! open fog, the hospital's entrance, Nowhere's dark ends and the house's two halls stay), not a tuned look: each row
//! names what was read from its chunk's mesh (the surface, its last row of faces, its end edge). A rule that finds
//! such surfaces by itself is not built: docs/notes/widescreen-fixes.md, "A rule instead of the list".

use std::collections::HashMap;

use engine::assets::{Mesh, MeshPart};
use engine::loads::{LoadId, Loads};
use engine::scene::{Frame, MeshName, Room};

use super::meshes;

/// A piece's kind: for the wide picture's sides alone, or a hole mended for every picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sides,
    Whole,
}

/// A surface carried on: the chunks it is in (the same set in more than one chunk file), its kind, the plane it lies
/// in (`plane`: its normal and offset, normal . place = offset; none: every face in the box that holds the way it is
/// carried on, a wall of several sections), the box its last row of faces lies in, the way it is carried on (along
/// the surface, away from the row), how many strips are laid and how wide a strip is (`reach`; none: as deep as the
/// row's faces that end there, the least of them; never more than that: a strip's picture is read back out of its
/// own face) (all in the chunk's own space, metres). A row also takes the strips the rows of its kind before it laid
/// in its chunk, where they lie in its plane and box: so two rows fill a corner.
struct Carry {
    chunks: &'static [&'static str],
    kind: Kind,
    plane: Option<([f32; 3], f32)>,
    within: [f32; 6],
    along: [f32; 3],
    strips: u32,
    reach: Option<f32>,
}

/// The surfaces carried on, each as read from its chunk's mesh.
///
/// The owner's verdicts of Dec 11 (the first scan), for the picture's sides:
/// - The yard's narrow passage (the town, THRFB07; play). The camera stands half a metre behind the passage's end wall
///   (on z 23, facing into the passage). The surface: the slanted wall on the picture's left (the plane x + z = 36), its
///   last column of five 1 m squares from (14, 22) to (13, 23). Its end edge: the upright edge at (13, 23), where it
///   meets the end wall. Carried on along the wall, once (a metre and a half: past any picture's side).
/// - The hospital's kitchen (HP0001; play, the plastic bottle). The camera stands a third of a metre behind the wall on
///   x 23.5. The surface: the sink's steel rim in the worktop (the plane y = -0.898), its strip along that wall (x
///   23.352 to 23.5, z 18.449 to 20.051). Its end edge: the rim's edge on x 23.5. Carried on toward the camera, four
///   times its 15 cm (to behind the camera).
/// - The church (ER0000; Dahlia's talk, the close shots looking up at the altar wall). The room has no ceiling: its
///   walls end at their top, y -5.09, which the game's own screen kept under the cutscene's upper bar. The surface: the
///   altar wall's sections (z 24.7 to 26.3, the whole wall across), their top row of faces (y -5.09 to -3.82). Its end
///   edge: the walls' top. Carried on upward, twice the row's 1.3 m (to under the bar).
///
/// His verdicts of Dec 12 (the second scan), for every picture (holes mended, with Widescreen off too):
/// - The school by day, the narrow hall with the double doors (SCFEFF; play). The camera stands a metre behind the end
///   of the wall on its right (the plane z = 21.199). The surface: that wall's last column of faces (x 17.801 to 18.598,
///   floor to ceiling). Its end edge: the upright edge at x 17.801. Carried on along the wall, twice its 0.8 m (past the
///   camera). Whole, on the lead's word: the patch reaches a few columns into the game's own screen.
/// - A shop, behind its counter (ER0301; play). Three ends, each read from the mesh: (1) the wall on x 14.008 has one
///   panel left out, the one a box stands against (y -1.008 to 0, z 22.059 to 22.855): the panel above it (y -2.016 to
///   -1.008) is carried on downward, once. (2) The floor's edge along that wall lies a 256th of a metre short of it (x
///   14.012): the floor's row along the wall (x 14.012 to 14.812, z 15.6 to 25.3) is carried on to behind the wall, 3
///   256ths. (3) The cabinet's side on z 19.488 ends the same 256th short of the wall: carried on the same way. Not
///   mended: the shelf let into the far wall has no back, and nothing lies in that plane to carry on.
/// - The elevator's car seen from above, the same car in the hospital after the change (HU0001) and in Nowhere
///   (ERFDFE: the same corners). (1) The car's wall on x 20.703 ends at its top (y -3.199), below the camera: its top
///   row (y -3.199 to -2.398) is carried on upward, twice its 0.8 m. (2) Between the car's door frame and the hall's is
///   a gap of 10 cm (x 17.25 to 17.352), seen from above as a flat slab beside each jamb: the car's jamb faces on z
///   17.902 and on z 20.301 (x 17.352 to 17.5, the two rows from the floor to y -1.602) are carried on across the gap,
///   0.102 m. (3) For the picture's sides: the hall's floor outside the car ends at x 13.953 and at z 16.703 and 21.5;
///   its edge rows are carried on three times their 0.8 m (the corners by the second and third rows taking the first's
///   strips).
/// - The alley behind the cafe, its camera from above (the town's THRF905 and THRF906, by day and in the opening;
///   play). Nothing was built round the alley: the camera above it sees past its fences and walls. "Extend the ground
///   there": the alley's ground (the plane y = 0) is carried on. THRF905: past its west edge (x 14.5; the row x 14.5
///   to 17.5, z 22 to 37) five times its 3 m; past its south end (z 22; the row z 22 to 27, with the west strips: the
///   corner) four times 4 m. THRF906, past the wall with the wire at the alley's north end: the ground's last rows
///   there (their edges on z 6, 7 and 9), eight metres on.
const CARRIES: [Carry; 19] = [
    Carry { chunks: &["THRFB07"], kind: Kind::Sides, plane: Some(([1.0, 0.0, 1.0], 36.0)), within: [13.0, -9.0, 22.0, 14.0, 1.0, 23.0], along: [-1.0, 0.0, 1.0], strips: 1, reach: None },
    Carry { chunks: &["HP0001"], kind: Kind::Sides, plane: Some(([0.0, 1.0, 0.0], -0.898)), within: [23.352, -2.0, 18.449, 23.5, 1.0, 20.051], along: [1.0, 0.0, 0.0], strips: 4, reach: None },
    Carry { chunks: &["ER0000"], kind: Kind::Sides, plane: None, within: [11.7, -5.1, 24.7, 28.3, -3.8, 26.3], along: [0.0, -1.0, 0.0], strips: 2, reach: None },
    Carry { chunks: &["SCFEFF"], kind: Kind::Whole, plane: Some(([0.0, 0.0, 1.0], 21.199)), within: [17.801, -9.0, 21.1, 18.598, 1.0, 21.3], along: [-1.0, 0.0, 0.0], strips: 2, reach: None },
    Carry { chunks: &["ER0301"], kind: Kind::Whole, plane: Some(([1.0, 0.0, 0.0], 14.008)), within: [13.9, -2.016, 22.059, 14.1, -1.008, 22.855], along: [0.0, 1.0, 0.0], strips: 1, reach: None },
    Carry { chunks: &["ER0301"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [14.012, -0.01, 15.6, 14.812, 0.01, 25.3], along: [-1.0, 0.0, 0.0], strips: 1, reach: Some(3.0 / 256.0) },
    Carry { chunks: &["ER0301"], kind: Kind::Whole, plane: Some(([0.0, 0.0, 1.0], 19.488)), within: [14.012, -1.13, 19.4, 14.391, 0.01, 19.6], along: [-1.0, 0.0, 0.0], strips: 1, reach: Some(3.0 / 256.0) },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Whole, plane: Some(([1.0, 0.0, 0.0], 20.703)), within: [20.6, -3.2, 17.4, 20.8, -2.39, 20.8], along: [0.0, -1.0, 0.0], strips: 2, reach: None },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Whole, plane: Some(([0.0, 0.0, 1.0], 17.902)), within: [17.352, -1.61, 17.8, 17.5, 0.01, 18.0], along: [-1.0, 0.0, 0.0], strips: 1, reach: Some(0.102) },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Whole, plane: Some(([0.0, 0.0, 1.0], 20.301)), within: [17.352, -1.61, 20.2, 17.5, 0.01, 20.4], along: [-1.0, 0.0, 0.0], strips: 1, reach: Some(0.102) },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Sides, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [13.953, -0.01, 16.7, 14.75, 0.01, 21.5], along: [-1.0, 0.0, 0.0], strips: 3, reach: None },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Sides, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [11.5, -0.01, 20.703, 17.0, 0.01, 21.5], along: [0.0, 0.0, 1.0], strips: 3, reach: None },
    Carry { chunks: &["HU0001", "ERFDFE"], kind: Kind::Sides, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [11.5, -0.01, 16.703, 17.0, 0.01, 17.5], along: [0.0, 0.0, -1.0], strips: 3, reach: None },
    Carry { chunks: &["THRF905"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [14.5, -0.01, 22.0, 17.5, 0.01, 37.1], along: [-1.0, 0.0, 0.0], strips: 5, reach: None },
    Carry { chunks: &["THRF905"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [-0.6, -0.01, 22.0, 21.1, 0.01, 27.1], along: [0.0, 0.0, -1.0], strips: 4, reach: None },
    Carry { chunks: &["THRF906"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [18.0, -0.01, 5.0, 20.0, 0.01, 6.0], along: [0.0, 0.0, 1.0], strips: 9, reach: None },
    Carry { chunks: &["THRF906"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [20.0, -0.01, 6.0, 23.75, 0.01, 7.0], along: [0.0, 0.0, 1.0], strips: 8, reach: None },
    Carry { chunks: &["THRF906"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [23.75, -0.01, 5.0, 24.0, 0.01, 6.0], along: [0.0, 0.0, 1.0], strips: 9, reach: None },
    Carry { chunks: &["THRF906"], kind: Kind::Whole, plane: Some(([0.0, 1.0, 0.0], 0.0)), within: [24.0, -0.01, 3.0, 28.5, 0.01, 9.0], along: [0.0, 0.0, 1.0], strips: 6, reach: None },
];

/// How far from its plane, its box or its end a face's corner may lie (metres: the meshes' corners are whole 256ths).
const ON_IT: f32 = 0.01;

/// A piece made: its mesh's name and the groups its surfaces are of.
#[derive(Clone, Debug)]
struct Made {
    mesh: MeshName,
    groups: Vec<u16>,
}

/// A chunk's pieces: its mesh being read; made (one of each kind it has rows for, and whether a step has passed since:
/// they are on the card by then); or none to make.
#[derive(Clone, Debug)]
enum Piece {
    Asked(LoadId),
    Made { sides: Option<Made>, whole: Option<Made>, ready: bool },
    None,
}

/// The pieces, by their chunks' names.
#[derive(Clone, Debug, Default)]
pub(super) struct Carried {
    pieces: HashMap<&'static str, Piece>,
}

/// Chunk `name` as the rows name it, when it has a row to make now: a hole mended, or (with Widescreen on, `wide`) a
/// surface carried on for the sides.
fn carried(name: &str, wide: bool) -> Option<&'static str> {
    CARRIES.iter().filter(|c| wide || c.kind == Kind::Whole).flat_map(|c| c.chunks.iter().copied()).find(|&c| c == name)
}

/// The pieces of the chunks around (`names`) kept: each one's mesh read for the drawing alone, and its pieces of both
/// kinds made from it once it is in. A chunk whose rows are all for the sides is left alone with Widescreen off.
pub(super) fn keep<'a>(c: &mut Carried, names: impl Iterator<Item = &'a str>, loads: &mut Loads, wide: bool) {
    for name in names.filter_map(|n| carried(n, wide)) {
        match c.pieces.get_mut(name) {
            None => {
                let load = loads.request_drawn::<Mesh>(meshes::room_mesh(name).as_str());
                c.pieces.insert(name, Piece::Asked(load));
            }
            Some(Piece::Asked(load)) if loads.is_done(*load) => {
                let piece = match loads.take::<Mesh>(*load) {
                    Some(mesh) => {
                        let mut made = |kind: Kind, tail: &str| {
                            let (piece, groups) = piece_of(name, kind, &mesh)?;
                            let made = format!("{}.{tail}", meshes::room_mesh(name).as_str());
                            loads.hand_made(&made, piece);
                            Some(Made { mesh: MeshName::new(&made), groups })
                        };
                        match (made(Kind::Sides, "carried-on"), made(Kind::Whole, "mended")) {
                            (None, None) => Piece::None,
                            (sides, whole) => Piece::Made { sides, whole, ready: false },
                        }
                    }
                    None => Piece::None,
                };
                c.pieces.insert(name, piece);
            }
            Some(Piece::Made { ready, .. }) => *ready = true,
            _ => {}
        }
    }
}

/// The pieces of the room shown at grid place (`x`, `z`), chunk `name`, handed over, each with those of its groups
/// that are shown (a strip is of the group of the face it is laid past, and shown with it): the hole mended as a room
/// that mends; the piece for the sides as a room shown only in the picture's sides, with Widescreen on a picture wider
/// than the game's screen (`wide`).
pub(super) fn hand_over(c: &Carried, name: &str, x: i32, z: i32, shown: &[u16], wide: bool, scene: &mut Frame) {
    let Some(Piece::Made { sides, whole, ready: true }) = c.pieces.get(name) else { return };
    let room = |made: &Made, id| {
        let groups: Vec<u16> = made.groups.iter().copied().filter(|g| shown.contains(g)).collect();
        (!groups.is_empty()).then(|| Room { id, mesh: made.mesh.clone(), world: super::chunk_world(x, z), groups })
    };
    if let Some(room) = whole.as_ref().and_then(|made| room(made, meshes::mended_id(x, z))) {
        scene.hand_room_mended(room);
    }
    if let Some(room) = sides.as_ref().filter(|_| wide).and_then(|made| room(made, meshes::carried_id(x, z))) {
        scene.hand_room_beside(room);
    }
}

/// A face's corner: its place, normal, place in its picture, shade and stack.
#[derive(Clone, Copy, Debug)]
struct Corner {
    p: [f32; 3],
    n: [f32; 3],
    t: [f32; 2],
    c: [u8; 4],
    stack: u8,
}

/// A face: its part's material and place in the order, its group (a strip's: the group of the face it is laid past),
/// its corners (a quad's four: its halves are 0-1-2 and 2-1-3).
#[derive(Clone, Debug)]
struct Face {
    material: u32,
    behind: u8,
    group: u16,
    corners: Vec<Corner>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn less(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(u: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    a.map(|v| v / dot(a, a).sqrt())
}

/// The piece of kind `kind` of chunk `name` made from its mesh `mesh`, and the groups its surfaces are of. For each of
/// the chunk's rows of that kind, in their order: the faces lying in the row's plane (or, with no plane, holding its
/// way) inside its box (whole faces: a quad's two halves together), of the mesh and of the strips laid by the rows
/// before; the farthest they reach along the way is the surface's end, and how far they reach back from it the row's
/// width. Past each edge of a face that lies on the end a plain strip is laid, `strips` times, each as wide as the row
/// (or its `reach`): its picture is the face's own, read from the edge back into the face as far as the strip goes
/// out (mirrored at the edge), then back again for the next strip, so a notch in the row (an arch) is not carried
/// over; its corners keep the edge's shades and normals, and it faces the way its face does (the facing rule sees it
/// from the same side). None when no strip is laid.
fn piece_of(name: &str, kind: Kind, mesh: &Mesh) -> Option<(Mesh, Vec<u16>)> {
    let mut groups: Vec<u16> = Vec::new();
    let mut laid: Vec<Face> = Vec::new();
    let corner = |i: u32| -> Option<Corner> {
        let i = i as usize;
        Some(Corner {
            p: [*mesh.positions.get(i * 3)?, *mesh.positions.get(i * 3 + 1)?, *mesh.positions.get(i * 3 + 2)?],
            n: std::array::from_fn(|k| mesh.normals.get(i * 3 + k).copied().unwrap_or(0.0)),
            t: std::array::from_fn(|k| mesh.places.get(i * 2 + k).copied().unwrap_or(0.0)),
            c: std::array::from_fn(|k| mesh.colours.get(i * 4 + k).copied().unwrap_or(128)),
            stack: mesh.stacks.get(i).copied().unwrap_or(0),
        })
    };
    for carry in CARRIES.iter().filter(|c| c.kind == kind && c.chunks.contains(&name)) {
        let along = unit(carry.along);
        let plane = carry.plane.map(|(normal, offset)| (unit(normal), offset / dot(normal, normal).sqrt()));
        let on_it = |p: [f32; 3]| {
            plane.is_none_or(|(normal, offset)| (dot(normal, p) - offset).abs() < ON_IT)
                && (0..3).all(|k| p[k] > carry.within[k] - ON_IT && p[k] < carry.within[k + 3] + ON_IT)
        };
        // (With no plane given: a face that holds the way it is carried on, its own normal square to it.)
        let holds_the_way = |f: &Face| {
            let n = cross(less(f.corners[1].p, f.corners[0].p), less(f.corners[2].p, f.corners[0].p));
            let length = dot(n, n).sqrt();
            length > 0.0 && (dot(n, along) / length).abs() < ON_IT
        };
        let taken = |f: &Face| f.corners.iter().all(|c| on_it(c.p)) && (plane.is_some() || holds_the_way(f));
        // The surface's faces: the mesh's, part by part, and the strips laid before.
        let mut found: Vec<Face> = Vec::new();
        for part in &mesh.parts {
            let end = (part.first as usize + part.count as usize).min(mesh.indices.len());
            let mut t = part.first as usize;
            while t + 3 <= end {
                let [a, b, c] = [mesh.indices[t], mesh.indices[t + 1], mesh.indices[t + 2]];
                let quad = t + 6 <= end && mesh.indices[t + 3] == c && mesh.indices[t + 4] == b;
                let d = quad.then(|| mesh.indices[t + 5]);
                t += if quad { 6 } else { 3 };
                // (Its first corner looked at before the face is made: most faces of a chunk are nowhere near.)
                if !corner(a).is_some_and(|c| on_it(c.p)) {
                    continue;
                }
                let Some(corners) = [Some(a), Some(b), Some(c), d].into_iter().flatten().map(corner).collect::<Option<Vec<Corner>>>() else { continue };
                let face = Face { material: part.material, behind: part.behind, group: part.group, corners };
                if taken(&face) {
                    found.push(face);
                }
            }
        }
        found.extend(laid.iter().filter(|f| taken(f)).cloned());
        // Its end (the farthest it reaches along its way), its row's width and its strips'.
        let reach = |c: &Corner| dot(along, c.p);
        let all = || found.iter().flat_map(|f| f.corners.iter());
        let end = all().map(reach).fold(f32::NEG_INFINITY, f32::max);
        let width = end - all().map(reach).fold(f32::INFINITY, f32::min);
        if found.is_empty() || width.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        // (A strip as wide as the faces that end there are deep along the way, the least of them, or as the row says.)
        let ends_there = |f: &&Face| f.corners.iter().filter(|c| reach(c) > end - ON_IT).count() >= 2;
        let depth = found.iter().filter(ends_there).map(|f| end - f.corners.iter().map(reach).fold(f32::INFINITY, f32::min)).fold(width, f32::min);
        let out_by = carry.reach.map_or(depth, |r| r.min(depth));
        if out_by.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        for face in &found {
            let [c0, c1, c2] = [face.corners[0], face.corners[1], face.corners[2]];
            // How the face's picture runs back from the end into the face: its texels a metre (the face's own laying
            // of its picture, from its first three corners).
            let (e1, e2, back) = (less(c1.p, c0.p), less(c2.p, c0.p), along.map(|v| -v));
            let (a11, a12, a22) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
            let det = a11 * a22 - a12 * a12;
            if det.partial_cmp(&1e-12) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let (b1, b2) = (dot(e1, back), dot(e2, back));
            let (alpha, beta) = ((b1 * a22 - b2 * a12) / det, (b2 * a11 - b1 * a12) / det);
            let run: [f32; 2] = std::array::from_fn(|k| alpha * (c1.t[k] - c0.t[k]) + beta * (c2.t[k] - c0.t[k]));
            let facing = cross(e1, e2);
            // Its edges, round the face (a quad's corners go 0, 1, 3, 2).
            let round: &[(usize, usize)] = if face.corners.len() == 4 { &[(0, 1), (1, 3), (3, 2), (2, 0)] } else { &[(0, 1), (1, 2), (2, 0)] };
            for &(i, j) in round {
                let (mut a, mut b) = (face.corners[i], face.corners[j]);
                if reach(&a) < end - ON_IT || reach(&b) < end - ON_IT || dot(less(b.p, a.p), less(b.p, a.p)) == 0.0 {
                    continue;
                }
                // (The strip faces as its face does: its first triangle turns the same way round.)
                if dot(cross(less(b.p, a.p), along), facing) < 0.0 {
                    (a, b) = (b, a);
                }
                if !groups.contains(&face.group) {
                    groups.push(face.group);
                }
                for strip in 1..=carry.strips {
                    // (Out from the edge, the picture read back into the face; the next strip, back to the edge's.)
                    let (near, far) = ((strip - 1) as f32 * out_by, strip as f32 * out_by);
                    let (read_near, read_far) = if strip % 2 == 1 { (0.0, out_by) } else { (out_by, 0.0) };
                    let moved = |c: Corner, out: f32, read: f32| Corner {
                        p: std::array::from_fn(|k| c.p[k] + along[k] * out),
                        t: std::array::from_fn(|k| c.t[k] + run[k] * read),
                        ..c
                    };
                    let corners = vec![moved(a, near, read_near), moved(b, near, read_near), moved(a, far, read_far), moved(b, far, read_far)];
                    laid.push(Face { material: face.material, behind: face.behind, group: face.group, corners });
                }
            }
        }
    }
    if laid.is_empty() {
        return None;
    }
    // The strips as a mesh: a part for each material, place in the order and group (a strip is of its face's group,
    // and shown with it).
    let mut out = Mesh { materials: mesh.materials.clone(), ..Mesh::default() };
    let mut runs: Vec<(u32, u8, u16, Vec<u32>)> = Vec::new();
    for face in &laid {
        let at = match runs.iter().position(|r| r.0 == face.material && r.1 == face.behind && r.2 == face.group) {
            Some(at) => at,
            None => {
                runs.push((face.material, face.behind, face.group, Vec::new()));
                runs.len() - 1
            }
        };
        let base = (out.positions.len() / 3) as u32;
        for c in &face.corners {
            out.positions.extend(c.p);
            out.normals.extend(c.n);
            out.places.extend(c.t);
            out.colours.extend(c.c);
            out.bones.push(0);
            if !mesh.stacks.is_empty() {
                out.stacks.push(c.stack);
            }
        }
        runs[at].3.extend([0, 1, 2, 2, 1, 3].map(|k| base + k));
    }
    for (material, behind, group, indices) in runs {
        out.parts.push(MeshPart { material, first: out.indices.len() as u32, count: indices.len() as u32, group, behind });
        out.indices.extend(indices);
    }
    for k in 0..3 {
        out.bounds[k] = out.positions.iter().skip(k).step_by(3).copied().fold(f32::INFINITY, f32::min);
        out.bounds[k + 3] = out.positions.iter().skip(k).step_by(3).copied().fold(f32::NEG_INFINITY, f32::max);
    }
    Some((out, groups))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall of two 1 m squares side by side on the yard's slanted plane (x + z = 36), from (15, 21) to (13, 23): a
    /// quad each, the second one inside the yard's box; its picture runs 31 texels a metre along it and up it.
    fn wall() -> Mesh {
        let mut m = Mesh::default();
        for x in [14.0f32, 13.0] {
            let base = (m.positions.len() / 3) as u32;
            // (The quad's corners: its halves 0-1-2 and 2-1-3.)
            for (dx, y) in [(0.0, -1.0), (0.0, -2.0), (1.0, -1.0), (1.0, -2.0)] {
                m.positions.extend([x + dx, y, 36.0 - (x + dx)]);
                m.normals.extend([-0.7, 0.0, -0.7]);
                m.places.extend([dx * 31.0, -y * 31.0]);
                m.colours.extend([128, 128, 128, 255]);
                m.bones.push(0);
            }
            m.indices.extend([0, 1, 2, 2, 1, 3].map(|k| base + k));
        }
        m.parts.push(MeshPart { material: 0, first: 0, count: 12, group: 1, behind: 0 });
        m.materials.push(engine::assets::Material::default());
        m
    }

    /// The yard's piece: past the last square's end edge (the one in the box, at (13, 23)) one strip as wide as the
    /// square: its corners on the edge and a square's width past it, its picture's places at the far side those of the
    /// square's own far side (mirrored at the edge), one part of the wall's material, facing as the wall does. It is a
    /// piece for the sides: the chunk has no hole mended.
    #[test]
    fn a_strip_is_laid_past_the_end_edge_with_the_picture_mirrored() {
        let (piece, groups) = piece_of("THRFB07", Kind::Sides, &wall()).expect("the piece");
        assert_eq!(groups, vec![1]);
        assert_eq!(piece.positions.len(), 4 * 3, "one strip");
        assert_eq!(piece.parts, vec![MeshPart { material: 0, first: 0, count: 6, group: 1, behind: 0 }], "of its face's group");
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let at = |i: usize| [piece.positions[i * 3], piece.positions[i * 3 + 1], piece.positions[i * 3 + 2]];
        for i in 0..4 {
            let (p, t) = (at(i), [piece.places[i * 2], piece.places[i * 2 + 1]]);
            // (On the edge the picture's place is the edge's own, 0 across; a width past it, the square's far side's, 31.)
            let on_edge = near(p[0], 13.0) && near(p[2], 23.0) && near(t[0], 0.0);
            let past_it = near(p[0], 12.0) && near(p[2], 24.0) && near(t[0], 31.0);
            assert!(on_edge || past_it, "corner {i}: {p:?} {t:?}");
            assert!(near(t[1], -p[1] * 31.0), "the picture up the wall as the wall's: {p:?} {t:?}");
        }
        // (Its first triangle turns the way the wall's does: the same side faces.)
        let turn = |m: &Mesh, t: &[u32]| {
            let p = |i: u32| [m.positions[i as usize * 3], m.positions[i as usize * 3 + 1], m.positions[i as usize * 3 + 2]];
            cross(less(p(t[1]), p(t[0])), less(p(t[2]), p(t[0])))
        };
        assert!(dot(turn(&piece, &piece.indices[..3]), turn(&wall(), &wall().indices[..3])) > 0.0);
        assert_eq!(piece.indices, vec![0, 1, 2, 2, 1, 3], "a quad: its halves 0-1-2 and 2-1-3");
        assert!(piece_of("THRFB07", Kind::Whole, &wall()).is_none(), "no hole mended in the yard's chunk");
        assert!(piece_of("THR0000", Kind::Sides, &wall()).is_none(), "a chunk with no surface carried on");
        assert_eq!(carried("THRFB07", false), None, "a piece for the sides: nothing with Widescreen off");
        assert_eq!(carried("THRFB07", true), Some("THRFB07"));
    }
}
