// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The light's lens flare (Version 1's and Version 2's gfx/fx/flare.rs, its flare half; gfx/env.rs's cone; the main
//! loop's call after the frame).
//!
//! While the place's light is a point light with a lens flare (the dark places with the flashlight on) and no script
//! has hidden it, `place` runs where the world is drawn each step: it works out where the light's cone is seen (the
//! light's point on the screen with its depth, the cone's turn on the screen and how far it points away from the
//! camera). In front of the camera (deeper than half the projection distance) the flare is placed: its target strength
//! is set (three of the game's lines multiplied: by the light's flare value, by the depth and by how far the cone
//! points away), and, with the point on the screen and the cone turned toward the camera, the picture is asked whether
//! the light's place is in sight. `update` runs at the end of every pass: with the flare placed and on, the strength
//! moves halfway toward the target when the step before asked and its picture answered "in sight", else
//! halfway toward nothing (nothing at all on a step the camera jumped), and the step's pieces are made: a halo and a core (in front
//! of everything while the light is in sight, else at the light's depth, a little farther when the cone points away), a
//! glow toward the cone's direction, and with any strength sixteen rays, two ghosts mirrored through the screen's
//! middle and a spot taken away at the point. `hand_over` hands the pieces and the question to the scene.
//!
//! The rules are the game's, in its integers and its order. The fixed numbers, and who decided them: the four tables
//! (the game's data: the three lines of the strength and the rays' angles), each line's range, the cone's 0x354 and
//! 0x400, every piece's size, colour, texels and colour row, the most strength (1.5), the screen's 512 pixels of
//! margin, the 7 depth steps: the game's. A depth step is 8 of the game's depth units (256ths of a metre): the
//! console's drawing order was that coarse. A hidden halo and core are drawn by that order, as the console drew them
//! (`hand_over`): each face of the scene covers them whole or not at all, by its own place in the order, never cut by
//! the depth of each of its pixels.
//!
//! The question, as the console asked it: a white pixel of the game's screen at the flare's point, 2 of the game's depth
//! units (256ths of a metre) behind it in its drawing order, everything the world draws nearer drawn over it, read back
//! after the frame: still white, the light is in sight. Here the step hands that pixel over (`scene::Frame::sight`: its
//! place in the world, on the line through the game's screen pixel at its depth), the renderer asks the step's own
//! scene the same of that one pixel of the game's screen, whatever the size of the picture, and the game takes the
//! answer of the step that asked as each frame starts (`take_answer`). One still being drawn then is waited for only
//! where the flare reads it, its step at the end of the next pass, as the console read its pixel there after waiting for
//! its drawing; the answer is the one the frame's start would have taken (Nov 22: the frame after a question used to wait
//! for the card at its start, a frame with no pass, holding the window's picture).
//! What changed, and why: the question's depth steps of 8 units and its copy through screen memory (removed, the
//! console's); with no picture drawn (a rules-only run) nothing answers, and the light counts as hidden; where the step
//! before asked nothing the console read a stale pixel, here that is "hidden". Listed in
//! docs/notes/differences-from-the-original.md.

use engine::scene::{self, Blend, IN_FRONT, Id, Shape, metres_from_256ths};

use crate::World;
use crate::camera::{mode, polyline};
use crate::environment::{POINT_LIGHT, View};
use crate::maths::{self, PICTURE_ASPECT, Transform, Vector};

use super::map_fx::{div, item};

/// The effects' picture (the file the flies, the bugs and the lamps' glow are drawn from), a layer a colour row, and
/// the rows the flare's pieces are drawn with: the glow's (the halo, the core, the glow, the spot), the rays', the
/// ghosts'.
const PICTURE: &str = "BG_ETC";
const GLOW_ROW: u32 = 6;
const RAY_ROW: u32 = 5;
const GHOST_ROW: u32 = 7;

/// The strength by the light's flare value (over 0 to 1), by the flare's depth (over 0.8 to 13 metres, in 256ths) and
/// by how far the cone points away (over 853 to 1900 of 4096 a turn): the game's lines' points.
const BY_INTENSITY: [i32; 2] = [0, 4096];
const BY_DEPTH: [i32; 7] = [16384, 5324, 3686, 2867, 2048, 1433, 819];
const BY_TILT: [i32; 7] = [614, 819, 1024, 1228, 1433, 2048, 5324];
/// The sixteen rays' angles around the flare.
const RAYS: [i16; 16] = [-1991, -1911, -1479, -1308, -682, -568, -170, -22, 56, 398, 455, 682, 1251, 1615, 1672, 1763];
/// A ray's corners before it is turned.
const RAY_SHAPE: [(i32, i32); 4] = [(-4, 0), (43, -47), (43, 47), (90, 0)];

/// The cone turned toward the camera by more than this is asked about.
const SEEN_TILT: i32 = 0x354;
/// The cone pointing at most this far away: the hidden halo lies `FARTHER` deeper.
const AWAY_TILT: i32 = 0x400;
/// 7 of the console's depth steps of 8 (256ths of a metre).
const FARTHER: i32 = 7 * 8;
/// The question's white pixel stands this far behind the light (256ths of a metre): the game's.
const PROBE_BEHIND: i32 = 2;
/// The white pixel's number among the flare's items (after the pieces').
const WHITE_PIXEL: u64 = 64;
/// At most this strong (1.5).
const MOST: i32 = 6144;
/// How far off the screen the point may be and the flare still drawn (the game's pixels).
const MARGIN: i32 = 512;

/// The texels a piece spans: the glow's, a ray's, a ghost's (top left, top right, bottom left, bottom right).
const WHOLE: [[u8; 2]; 4] = [[0, 0], [63, 0], [0, 63], [63, 63]];
const RAY: [[u8; 2]; 4] = [[32, 64], [63, 64], [32, 95], [63, 95]];
const GHOST: [[u8; 2]; 4] = [[64, 0], [127, 0], [64, 63], [127, 63]];

/// One piece of the flare as the step made it: its corners on the screen from the screen's middle (the game's pixels;
/// top left, top right, bottom left, bottom right), its texels, its colour row, its colour and its blend; and where it
/// lies in depth: in front of everything (none), or at the light's depth and this much farther (256ths of a metre).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    corners: [[i32; 2]; 4],
    texels: [[u8; 2]; 4],
    row: u32,
    colour: [u8; 3],
    blend: Blend,
    farther: Option<i32>,
}

/// The flare: placed this step or not, how strong it should be and how strong it is (4096ths), where the light's cone
/// is seen (its point on the screen from the middle with its depth in 256ths of a metre, the cone's turn on the screen
/// and how far it points away from the camera); the question to the picture (the step that asks, the newest step that
/// asked) and the newest picture's answer (in sight or not), set by whoever draws before each step; the pieces the
/// step made and the step they are of. (Whether a script has hidden it is `environment.flare_off`.)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flare {
    pub placed: bool,
    pub target: i16,
    pub strength: i16,
    pub point: Vector,
    pub turn: i32,
    pub tilt: i32,
    asks: Option<u32>,
    asked: Option<u32>,
    pub answer: bool,
    /// The answer was still being drawn at the frame's start (`take_answer`): the question then asked (the step that
    /// last asked), taken where the flare needs it.
    due: Option<Option<u32>>,
    pieces: Vec<Piece>,
    drawn: Option<u32>,
}

/// The drawing's answers to the question, as the game takes them (the app's renderer; none: nothing answers, a
/// rules-only run or a check that hands each answer itself with `answered`).
pub trait Answers {
    /// The newest answer if every question asked is back, none while one is still being drawn. Never waits.
    fn now(&mut self) -> Option<Option<(u64, bool)>>;
    /// The newest answer once every question asked is back, waiting for the card.
    fn wait(&mut self) -> Option<(u64, bool)>;
}

impl Flare {
    /// On, not placed, at no strength: a session's start.
    pub fn reset(&mut self) {
        self.placed = false;
        self.strength = 0;
    }
}

/// The newest answer to the question (`scene::Frame::sight`), given before a step by whoever draws: the step it is of
/// and whether the light's place was in sight in that step's picture. Only the answer of the step that last asked
/// counts; any other, or none, is "hidden".
pub fn answered(w: &mut World, answer: Option<(u64, bool)>) {
    let f = &mut w.effects.flare;
    f.due = None;
    f.answer = of_question(answer, f.asked);
}

/// Whether `answer` says the question of step `asked` was in sight.
fn of_question(answer: Option<(u64, bool)>, asked: Option<u32>) -> bool {
    matches!((answer, asked), (Some((step, true)), Some(asked)) if step == u64::from(asked))
}

/// The frame's start, with the drawing's answers (`World::answers`): the newest answer taken if it is back; else the
/// question then asked kept, and the answer taken where the flare reads it (`update`), the card waited for only there.
pub fn take_answer(w: &mut World) {
    let Some(answers) = w.answers.as_mut() else { return };
    match answers.now() {
        Some(answer) => answered(w, answer),
        None => w.effects.flare.due = Some(w.effects.flare.asked),
    }
}

/// The answer still being drawn at the frame's start, taken now (waiting for the card) as the frame's start would have.
fn settle_answer(w: &mut World) {
    let Some(asked) = w.effects.flare.due.take() else { return };
    let answer = w.answers.as_mut().and_then(|a| a.wait());
    w.effects.flare.answer = of_question(answer, asked);
}

/// The step's flare for the light, where the world is drawn (flare.rs `place`, called by the frame's screen effects
/// while the light is a point light with a lens flare): unless a script has hidden it, the cone kept; behind the camera
/// nothing more this step (the water's shine neither); else placed, its target strength set and the picture asked.
/// Then the light's shine on water. The step's shine is only what this finds (none before it, whatever an earlier step
/// left, as on a step that resumes a held one).
pub fn place(w: &mut World) {
    super::water::begin_shine(w);
    if !(w.light.kind == POINT_LIGHT && w.light.lens_flare != 0) {
        return;
    }
    if !w.environment.flare_off {
        let (point, turn, tilt) = aim_cone(w);
        let (distance, screen, tick, intensity) = (w.view.distance, w.view.screen, w.clock.ticks, w.light.lens_flare);
        // (The question asked over the picture's own columns: with Widescreen its sides too; drawing alone.)
        let columns = w.drawn_columns().max(screen.width as i32);
        let f = &mut w.effects.flare;
        (f.point, f.turn, f.tilt) = (point, turn, tilt);
        if distance >> 1 >= point[2] {
            return;
        }
        f.placed = true;
        f.target = target_strength(intensity, point[2], tilt) as i16;
        // The question: only with the point on the screen, in front, the cone turned toward the camera.
        let [x, y, z] = point;
        let (sw, sh) = (columns, screen.height as i32);
        let seen = x >= (-sw >> 1) && (sw >> 1) >= x && y >= (-sh >> 1) && (sh >> 1) >= y && z >= 0 && tilt as i16 as i32 > SEEN_TILT;
        f.asks = seen.then_some(tick);
    }
    super::water::step_shine(w);
}

/// Where the light's cone is seen (gfx/env.rs `aim_cone`): the light's place and direction in the view, the turn from
/// the one to the other (its turn on the screen, how far it points away), and its point on the screen.
fn aim_cone(w: &World) -> (Vector, i32, i32) {
    let one = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];
    let seen = w.view.view_of(&Transform { rotation: one, translation: w.light.place.map(|c| c >> 4) });
    let at = seen.translation;
    let toward = maths::rotate(&seen.rotation, w.light.direction);
    let (turn, tilt) = maths::rotation_between(at, toward);
    (project_cone(at, toward, w.view.distance), turn, tilt)
}

/// The light's point on the screen from its middle, with its depth (gfx/env.rs `project_cone`): its view place `at`
/// projected at the distance `distance`; nearer than half the distance, moved along `toward` up to there first.
fn project_cone(at: Vector, toward: Vector, distance: i32) -> Vector {
    let half = distance / 2;
    let v = if half < at[2] {
        at
    } else {
        let z = if toward[2] != 0 { toward[2] } else { 1 };
        let gap = half.wrapping_sub(at[2]);
        [div(gap.wrapping_mul(toward[0]), z).wrapping_add(at[0]), div(gap.wrapping_mul(toward[1]), z).wrapping_add(at[1]), half]
    };
    [div(v[0].wrapping_mul(distance), v[2]), div(v[1].wrapping_mul(distance), v[2]), v[2]]
}

/// How strong the flare should be (4096ths, at most 1.5): by the light's flare value, by the flare's depth and by how
/// far the cone points away.
pub fn target_strength(intensity: i16, depth: i32, tilt: i32) -> i32 {
    let a = polyline(&BY_INTENSITY, intensity as i32, 0, 4096);
    let b = polyline(&BY_DEPTH, depth, 204, 3328);
    let strength = polyline(&BY_TILT, tilt, 853, 1900).wrapping_mul(a.wrapping_mul(b) >> 12) >> 12;
    strength.min(MOST)
}

/// After the pass (flare.rs `update`, the main loop's call): the question's turn taken; with the flare placed and on,
/// its strength a half step toward its target when the step before asked and the newest picture answered "in sight",
/// else toward nothing; none, and hidden, on a step the camera jumped; and the step's pieces.
pub fn update(w: &mut World) {
    let f = &mut w.effects.flare;
    let before = std::mem::replace(&mut f.asked, f.asks.take());
    if !f.placed {
        return;
    }
    f.placed = false;
    if w.environment.flare_off {
        return;
    }
    if before.is_some() {
        settle_answer(w);
    }
    let f = &mut w.effects.flare;
    let mut clear = before.is_some() && f.answer;
    let strength = f.strength as i32;
    let step = if clear { f.target as i32 - strength } else { -strength };
    f.strength = f.strength.wrapping_add((step >> 1) as i16);
    if w.camera.moved_smoothly() == mode::CHASE {
        f.strength = 0;
        clear = false;
    }
    let (strength, point, turn, tilt) = (f.strength as i32, f.point, f.turn, f.tilt);
    let pieces = pieces(w, clear, strength, point, turn, tilt);
    let f = &mut w.effects.flare;
    f.pieces = pieces;
    f.drawn = Some(w.clock.ticks);
}

/// The square of half side `r` around (`x`, `y`), each corner kept to the game's 16 bits.
fn square(x: i32, y: i32, r: i32) -> [[i32; 2]; 4] {
    [[x - r, y - r], [x + r, y - r], [x - r, y + r], [x + r, y + r]].map(|c| c.map(|v| v as i16 as i32))
}

/// A colour's three bytes, each kept to the game's byte.
fn bytes(r: i32, g: i32, b: i32) -> [u8; 3] {
    [r as u8, g as u8, b as u8]
}

/// The flare's pieces at `point` (when within 512 pixels of the screen) at `strength` (flare.rs `draw`), in the order
/// the game makes them: the halo and the core (in front while the light is `clear`, else at the light's depth, 7 depth
/// steps farther when the cone points at most 0x400 away), the glow toward the cone's direction; with any strength the
/// sixteen rays (turning with the flare's place and the cone's tilt, each as bright as its angle and a flicker make
/// it), a ghost on the flare's side of the middle, one across it, and the spot. Every piece adds to the picture but
/// the spot, which takes away: the game draws the pieces last made first, so the spot is taken from the scene
/// (stopping at black, as every write does) before the light is added over it.
fn pieces(w: &World, clear: bool, strength: i32, point: Vector, turn: i32, tilt: i32) -> Vec<Piece> {
    let (sw, sh) = (w.view.screen.width as i32, w.view.screen.height as i32);
    let [x, y, z] = point;
    if x < (-sw >> 1) - MARGIN || (sw >> 1) + MARGIN < x || y < (-sh >> 1) - MARGIN || (sh >> 1) + MARGIN < y {
        return Vec::new();
    }
    let (sin, cos) = (|a: i32| maths::sin(&w.data, a), |a: i32| maths::cos(&w.data, a));
    let dx = (sin(tilt).wrapping_mul(cos(turn)) >> 12) as i16 as i32;
    let dy = (sin(tilt).wrapping_mul(sin(turn)) >> 12) as i16 as i32;
    let hidden = if clear {
        None
    } else if tilt > AWAY_TILT {
        Some(0)
    } else {
        Some(FARTHER)
    };
    let piece = |corners, texels, row, colour, blend, farther| Piece { corners, texels, row, colour, blend, farther };
    let mut out = Vec::with_capacity(22);

    // The halo.
    let size = (strength + 12288) >> 2;
    let grey = size.wrapping_mul(40) >> 12;
    let r = size.wrapping_mul(30) >> 12;
    out.push(piece(square(x + ((dx * 5) >> 12), y + ((dy * 5) >> 12), r), WHOLE, GLOW_ROW, bytes(grey, grey, grey), Blend::Add, hidden));

    // The core.
    out.push(piece(square(x, y, 11), WHOLE, GLOW_ROW, [16; 3], Blend::Add, hidden));

    // The glow toward the light's direction.
    let grey = strength.wrapping_mul(2).min(4096).wrapping_mul(48) >> 12;
    let r = size.wrapping_mul(48) >> 12;
    out.push(piece(square(x + ((dx * 9) >> 11), y + ((dy * 9) >> 11), r), WHOLE, GLOW_ROW, bytes(grey, grey, grey), Blend::Add, None));

    if strength == 0 {
        return out;
    }

    // The rays.
    let base = (-tilt >> 1).wrapping_add((x + y).wrapping_mul(4)).wrapping_add(0x2AA);
    let flicker = z.wrapping_mul(4).wrapping_add((x + y).wrapping_mul(16));
    for ray in RAYS {
        let angle = (ray as i32).wrapping_add(base) as i16 as i32;
        let along = cos(angle - turn) + 6963;
        let wave = (cos(angle.wrapping_mul(12).wrapping_add(flicker)) + 4096) >> 1;
        let length = ((along.wrapping_mul(wave) >> 12) as i16 as i32).min(MOST);
        let (s, c) = (sin(angle) as i16 as i32, cos(angle) as i16 as i32);
        let grey = strength.wrapping_mul(length) >> 18;
        let corners = RAY_SHAPE.map(|(vx, vy)| [(x + ((vx * c - vy * s) >> 12)) as i16 as i32, (y + ((vx * s + vy * c) >> 12)) as i16 as i32]);
        out.push(piece(corners, RAY, RAY_ROW, bytes(grey, grey, grey), Blend::Add, None));
    }

    // A ghost on the flare's side of the middle.
    let size = (strength + 0x3000) >> 2;
    let colour = bytes(strength.wrapping_mul(32) >> 12, strength.wrapping_mul(48) >> 12, strength.wrapping_mul(32) >> 12);
    out.push(piece(square(x.wrapping_mul(0x333) >> 12, y.wrapping_mul(0x333) >> 12, size.wrapping_mul(16) >> 12), GHOST, GHOST_ROW, colour, Blend::Add, None));

    // A ghost across the middle.
    let blue = strength.wrapping_mul(24) >> 12;
    let s = strength as u32;
    let colour = bytes((s.wrapping_mul(7) >> 9) as i32, (s.wrapping_mul(19) >> 11) as i32, blue);
    out.push(piece(square(x.wrapping_mul(-0x4CC) >> 12, y.wrapping_mul(-0x4CC) >> 12, size.wrapping_mul(28) >> 12), GHOST, GHOST_ROW, colour, Blend::Add, None));

    // The spot.
    let colour = bytes((s >> 6) as i32, blue, (s.wrapping_mul(47) >> 11) as i32);
    out.push(piece(square(x, y, 10), WHOLE, GLOW_ROW, colour, Blend::SubtractHeld, None));
    out
}

/// Where the game's screen place (`x`, `y` from the middle, its pixels) lies in the world on the plane facing the
/// camera at view depth `depth` (256ths of a metre): the view's place there, turned by the camera, its height taken
/// back from the picture's aspect (`maths::world_to_view` takes a world height at it before the camera's turn).
pub(crate) fn on_plane(view: &View, depth: i32, x: i32, y: i32) -> [f32; 3] {
    on_plane_at(view, depth, x as f64, y as f64)
}

/// `on_plane` at a screen place between the game's whole pixels.
fn on_plane_at(view: &View, depth: i32, x: f64, y: f64) -> [f32; 3] {
    let (d, h) = (depth as f64, view.distance.max(1) as f64);
    let v = [x * d / h, y * d / h, d];
    let (r, t) = (&view.camera_world.rotation, &view.camera_world.translation);
    std::array::from_fn(|k| {
        let turned = (r[k][0] as f64 * v[0] + r[k][1] as f64 * v[1] + r[k][2] as f64 * v[2]) / 4096.0;
        let turned = if k == 1 { turned * 4096.0 / PICTURE_ASPECT as f64 } else { turned };
        ((t[k] as f64 + turned) / 256.0) as f32
    })
}

/// The step's flare handed over (its picture, the effects', on the card since the game read its file: game::files
/// `drawn_with_their_files`): the white pixel asked about on a step that asks; the step's pieces, each on the plane facing the camera at the light's depth, where
/// it covers the game's own pixels: in front of everything, or, a hidden halo and core, at their place in the game's
/// drawing order (the light's depth, 7 steps farther when the cone points away), drawn by that order alone.
/// In the order the game draws them (the last made first: the spot, the ghosts, the rays, the glow, the core, the
/// halo), each under the number of its making.
pub fn hand_over(w: &World, scene: &mut scene::Frame) {
    let f = &w.effects.flare;
    let tick = Some(w.clock.ticks);
    if f.asked == tick {
        // The white pixel: the game's screen pixel at the flare's point, 2 depth units behind it. The game draws it in
        // the world's picture, which shows it (what stands nearer covers it, the pieces add over it): an opaque white
        // square covering that pixel of the game's screen, at that depth. The question asks the same pixel.
        let [x, y, z] = f.point;
        let depth = z + PROBE_BEHIND;
        scene.sight = Some(scene::Probe { place: on_plane(&w.view, depth, x, y) });
        let (x, y) = (x as f64, y as f64);
        let corners = [[x - 0.5, y - 0.5], [x + 0.5, y - 0.5], [x - 0.5, y + 0.5], [x + 0.5, y + 0.5]].map(|[x, y]| on_plane_at(&w.view, depth, x, y));
        let mut it = item(Id::of(super::ids::FLARE, WHITE_PIXEL), Shape::Decal { corners, places: [[0.0; 2]; 4] }, "", [255; 3], Blend::Opaque);
        it.picture = scene::PictureName::new("");
        it.dither = false;
        scene.hand_item(it);
    }
    if f.drawn != tick {
        return;
    }
    let depth = f.point[2];
    for (n, p) in f.pieces.iter().enumerate().rev() {
        let corners = p.corners.map(|[x, y]| on_plane(&w.view, depth, x, y));
        let places = p.texels.map(|[u, v]| [u as f32, v as f32]);
        let mut it = item(Id::of(super::ids::FLARE, n as u64), Shape::Decal { corners, places }, PICTURE, p.colour, p.blend);
        it.layer = p.row;
        it.nearer = p.farther.map_or(IN_FRONT, |farther| -metres_from_256ths(farther));
        // The flashlight's light (HDR's kind of light; in the room of TV screens, its own there).
        it.light = Some(if w.map.name == "map4_s03" { "tv-room-flashlight" } else { "flashlight" });
        // A hidden halo or core: drawn as the game draws it, by its place in the drawing order alone (`nearer`: the
        // light's depth, 7 steps farther when the cone points away), over each face the game draws before it there
        // and under each it draws after it, each face whole (the game links them after the frame's drawing: Version
        // 1's main loop, `after_update`). By each pixel's depth a wall slanting away crossed that depth inside the
        // halo and cut it on a straight line, which the game never shows (the owner's report, Dec 1).
        if p.farther.is_some() {
            scene.hand_item_in_order(it);
        } else {
            scene.hand_item(it);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Effects;

    fn sine() -> Vec<i16> {
        (0..4096).map(|i| ((i as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i16).collect()
    }

    /// A dark place: the camera at the origin looking along z, the flashlight 4 metres ahead pointing back at it.
    fn world() -> World {
        let mut w = World::default();
        w.data = std::sync::Arc::new(crate::data::GameData { sine: sine(), ..Default::default() });
        w.light.kind = POINT_LIGHT;
        w.light.lens_flare = 4096;
        w.light.place = [0, 0, 4 * 4096];
        w.light.direction = [0, 0, -4096];
        w.camera.smooth = mode::SETTLE;
        w.clock.ticks = 10;
        w
    }

    /// One step: placed, updated, with the answer of the step before's picture.
    fn step(w: &mut World, in_sight: bool) {
        let before = u64::from(w.clock.ticks);
        answered(w, Some((before, in_sight)));
        w.clock.ticks += 1;
        place(w);
        update(w);
    }

    /// The game's lines: the depth's falls from 4 at 0.8 m over its seven points, the tilt's rises to 1.3 at 1900; full
    /// on and near the result is held at 1.5; no flare value, none.
    #[test]
    fn the_target_strength() {
        assert_eq!(target_strength(4096, 204, 1900), MOST);
        assert_eq!(target_strength(4096, 3328, 853), (614 * 819) >> 12);
        assert_eq!(target_strength(4096, 1024, 2048), (5324 * polyline(&BY_DEPTH, 1024, 204, 3328)) >> 12);
        assert_eq!(target_strength(0, 1024, 2048), 0);
        assert_eq!(target_strength(2048, 3328, 2048), (5324 * ((2048 * 819) >> 12)) >> 12);
    }

    /// The light ahead pointing back at the camera: its point the screen's middle at its depth, the cone a half turn
    /// away; the flare placed, its target set, the picture asked this step.
    #[test]
    fn the_light_facing_the_camera_is_placed_and_asked() {
        let mut w = world();
        place(&mut w);
        let f = &w.effects.flare;
        assert_eq!((f.point, f.tilt), ([0, 0, 1024], 2048));
        assert!(f.placed);
        assert_eq!(f.target as i32, target_strength(4096, 1024, 2048));
        assert_eq!(f.asks, Some(10));
        // The light to the right and below: its point right of and below the middle (224 x 256 / 1024, the height at
        // 3822 of 4096).
        w.light.place = [4096, 2048, 4 * 4096];
        place(&mut w);
        assert_eq!(w.effects.flare.point, [56, (128 * 3822 / 4096) * 224 / 1024, 1024]);
    }

    /// Behind the camera, without a flare value, or hidden by a script: not placed, nothing asked, the cone kept only
    /// while it is on.
    #[test]
    fn not_placed_behind_the_camera_or_hidden() {
        let mut w = world();
        w.light.place = [0, 0, -4 * 4096];
        place(&mut w);
        assert!(!w.effects.flare.placed && w.effects.flare.asks.is_none());
        assert_eq!(w.effects.flare.point[2], 112, "kept at half the distance");
        let mut w = world();
        w.light.lens_flare = 0;
        place(&mut w);
        assert_eq!(w.effects.flare, Flare::default());
        let mut w = world();
        w.environment.flare_off = true;
        place(&mut w);
        assert_eq!(w.effects.flare, Flare::default());
    }

    /// The cone turned away from the camera: placed, but the picture is not asked, and the flare stays at nothing.
    #[test]
    fn a_light_pointing_away_is_not_asked() {
        let mut w = world();
        w.light.direction = [0, 0, 4096];
        place(&mut w);
        assert!(w.effects.flare.placed);
        assert_eq!((w.effects.flare.tilt, w.effects.flare.asks), (0, None));
        update(&mut w);
        assert_eq!(w.effects.flare.strength, 0);
    }

    /// The strength moves halfway to its target on each step the newest picture answered "in sight" to the step
    /// before's question, halfway to nothing otherwise (nothing asked the step before: hidden, whatever the picture
    /// says); the camera's jump takes it all.
    #[test]
    fn the_strength_goes_by_halves() {
        let mut w = world();
        let target = target_strength(4096, 1024, 2048);
        step(&mut w, true);
        assert_eq!(w.effects.flare.strength, 0, "nothing asked the step before");
        step(&mut w, true);
        assert_eq!(w.effects.flare.strength as i32, target >> 1);
        step(&mut w, true);
        assert_eq!(w.effects.flare.strength as i32, (target >> 1) + ((target - (target >> 1)) >> 1));
        let was = w.effects.flare.strength as i32;
        step(&mut w, false);
        assert_eq!(w.effects.flare.strength as i32, was + (-was >> 1));
        // The step before asked nothing (the cone turned away): hidden, whatever the newest picture says.
        w.light.direction = [0, 0, 4096];
        step(&mut w, true);
        w.light.direction = [0, 0, -4096];
        let was = w.effects.flare.strength as i32;
        step(&mut w, true);
        assert_eq!(w.effects.flare.strength as i32, was + (-was >> 1));
        step(&mut w, true);
        assert!(w.effects.flare.strength > 0);
        w.camera.smooth = mode::CHASE;
        step(&mut w, true);
        assert_eq!(w.effects.flare.strength, 0);
    }

    /// The answer to the step before's question is waited for only where the flare reads it, its step at the end of a
    /// pass, never as a frame starts (Nov 22, the fight with Cybil: the frame after each question waited for the card at
    /// its start, a frame with no pass, holding the window's picture): a frame starting while the answer is still being
    /// drawn goes on; the flare's step then waits once and takes the answer the frame's start would have taken. An answer
    /// back as the frame starts is taken there, with no wait.
    #[test]
    fn the_answer_is_waited_for_only_where_the_flare_reads_it() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Drawing {
            back: Rc<Cell<bool>>,
            answer: Rc<Cell<Option<(u64, bool)>>>,
            waits: Rc<Cell<u32>>,
        }
        impl Answers for Drawing {
            fn now(&mut self) -> Option<Option<(u64, bool)>> {
                self.back.get().then(|| self.answer.get())
            }
            fn wait(&mut self) -> Option<(u64, bool)> {
                self.waits.set(self.waits.get() + 1);
                self.back.set(true);
                self.answer.get()
            }
        }
        let target = target_strength(4096, 1024, 2048);
        let (back, answer, waits) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(None)), Rc::new(Cell::new(0)));
        let mut w = world();
        step(&mut w, true);
        assert_eq!(w.effects.flare.asked, Some(11), "step 11 asked");
        w.answers = Some(Box::new(Drawing { back: back.clone(), answer: answer.clone(), waits: waits.clone() }));
        let pass = |w: &mut World| {
            w.clock.ticks += 1;
            place(w);
            update(w);
        };
        // Step 11's answer still being drawn: a frame with no pass waits for nothing; the next frame starts the same,
        // and its pass waits once, taking "in sight".
        (back.set(false), answer.set(Some((11, true))));
        take_answer(&mut w);
        assert_eq!(waits.get(), 0, "no wait as a frame starts");
        take_answer(&mut w);
        assert_eq!(waits.get(), 0, "no wait as a frame starts");
        pass(&mut w);
        assert_eq!((waits.get(), w.effects.flare.strength as i32), (1, target >> 1), "waited once, where the flare reads it");
        // Step 12's answer back as the frame starts: taken there, no wait.
        (back.set(true), answer.set(Some((12, true))));
        take_answer(&mut w);
        pass(&mut w);
        assert_eq!(waits.get(), 1, "no wait for an answer back");
        assert_eq!(w.effects.flare.strength as i32, (target >> 1) + ((target - (target >> 1)) >> 1));
        // Still being drawn at the start and "hidden": the same as taken at the start.
        (back.set(false), answer.set(Some((13, false))));
        take_answer(&mut w);
        let was = w.effects.flare.strength as i32;
        pass(&mut w);
        assert_eq!((waits.get(), w.effects.flare.strength as i32), (2, was + (-was >> 1)));
    }

    /// The pieces: with no strength the halo, the core and the glow only, the first two at the light's depth; with some,
    /// in sight, all 22, the halo and core in front, the spot the only one taken away, the ghosts mirrored through the
    /// middle.
    #[test]
    fn the_pieces_by_strength_and_sight() {
        let mut w = world();
        w.light.place = [4096, 0, 4 * 4096];
        step(&mut w, false);
        let p = &w.effects.flare.pieces;
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].farther, p[1].farther, p[2].farther), (Some(0), Some(0), None));
        // The halo at no strength: 30 x 3072 / 4096 = 22 pixels each way, grey 30; the core 11 pixels, grey 16.
        assert_eq!((p[0].corners[3][0] - p[0].corners[0][0], p[0].colour), (44, [30; 3]));
        assert_eq!((p[1].corners, p[1].colour), (square(56, 0, 11), [16; 3]));
        step(&mut w, true);
        step(&mut w, true);
        let f = &w.effects.flare;
        let p = &f.pieces;
        assert_eq!(p.len(), 22);
        assert_eq!((p[0].farther, p[1].farther), (None, None));
        assert!(p[..21].iter().all(|q| q.blend == Blend::Add) && p[21].blend == Blend::SubtractHeld);
        assert!(p[3..19].iter().all(|q| q.row == RAY_ROW && q.texels == RAY));
        assert!(p[19].row == GHOST_ROW && p[20].row == GHOST_ROW && p[21].row == GLOW_ROW);
        let middle = |q: &Piece| (q.corners[0][0] + q.corners[3][0]) / 2;
        assert_eq!((middle(&p[19]), middle(&p[20])), ((56 * 0x333) >> 12, (56 * -0x4CC) >> 12));
        let s = f.strength as i32;
        assert_eq!(p[21].colour, [(s >> 6) as u8, ((s * 24) >> 12) as u8, ((s * 47) >> 11) as u8]);
        // Far off the screen: nothing.
        assert!(pieces(&w, true, s, [700, 0, 1024], 0, 2048).is_empty());
    }

    /// A light hidden while its cone points away from the camera lies 7 depth steps farther.
    #[test]
    fn a_hidden_halo_lies_farther_when_the_cone_points_away() {
        let w = world();
        let p = pieces(&w, false, 0, [0, 0, 1024], 0, 0x400);
        assert_eq!(p[0].farther, Some(56));
        let p = pieces(&w, false, 0, [0, 0, 1024], 0, 0x401);
        assert_eq!(p[0].farther, Some(0));
    }

    /// The hand-over: the light's place asked about on the step that asks; each piece a quad of the effects' picture in
    /// its colour row on the plane at the light's depth, covering the game's pixels there; in front, or in depth.
    #[test]
    fn the_hand_over() {
        let mut w = world();
        w.light.place = [4096, 0, 4 * 4096];
        step(&mut w, false);
        let mut frame = scene::Frame::default();
        hand_over(&w, &mut frame);
        // The white pixel: the game's pixel 56 right of the middle, 2/256 m behind the light's 4 m.
        let probe = frame.sight.expect("asked").place;
        let d = 4.0 + 2.0 / 256.0;
        assert!((probe[0] - 56.0 * d / 224.0).abs() < 1e-5 && probe[1] == 0.0 && (probe[2] - d).abs() < 1e-5, "{probe:?}");
        assert_eq!(frame.items.len(), 4);
        // The white pixel shown: opaque white with no picture, covering the game's pixel round 56 at the probe's depth.
        let white = &frame.items[0];
        assert_eq!((white.picture.as_str(), white.blend, white.colour, white.nearer, white.dither), ("", Blend::Opaque, [255.0 / 128.0; 3], 0.0, false));
        let Shape::Decal { corners, .. } = white.shape else { panic!("a quad") };
        assert!((corners[0][0] - 55.5 * d / 224.0).abs() < 1e-5 && (corners[3][0] - 56.5 * d / 224.0).abs() < 1e-5, "{corners:?}");
        assert!(corners.iter().all(|c| (c[2] - d).abs() < 1e-5), "{corners:?}");
        let core = &frame.items[2];
        assert_eq!((core.picture.as_str(), core.layer, core.blend, core.nearer), ("pictures3d/BG_ETC", GLOW_ROW, Blend::Add, 0.0));
        assert_eq!((frame.items[1].nearer, frame.items[1].id), (IN_FRONT, Id::of(crate::effects::ids::FLARE, 2)), "the glow, the first piece drawn");
        // The hidden core and halo drawn by the game's drawing order alone, each face whole; the glow in front of all.
        assert_eq!(frame.in_order, vec![2, 3]);
        // The core's 11 pixels each way around pixel 56 at 4 metres: (56 - 11) x 4 / 224 metres across, its height the
        // same pixels over the picture's aspect.
        let Shape::Decal { corners, places } = core.shape else { panic!("a quad") };
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(corners[0][0], 45.0 * 4.0 / 224.0) && close(corners[1][0], 67.0 * 4.0 / 224.0), "{corners:?}");
        assert!(close(corners[0][1], -11.0 * 4.0 / 224.0 * 4096.0 / 3822.0) && close(corners[0][2], 4.0), "{corners:?}");
        assert_eq!(places[3], [63.0, 63.0]);
        // The step after, nothing placed: nothing handed over.
        w.clock.ticks += 1;
        w.light.lens_flare = 0;
        place(&mut w);
        update(&mut w);
        let mut frame = scene::Frame::default();
        hand_over(&w, &mut frame);
        assert!(frame.sight.is_none() && frame.items.is_empty());
    }

    /// Only the answer of the step that asked counts: another step's, or none, is "hidden".
    #[test]
    fn an_answer_counts_for_its_own_step_only() {
        let mut w = world();
        w.effects.flare.asked = Some(12);
        answered(&mut w, Some((12, true)));
        assert!(w.effects.flare.answer);
        answered(&mut w, Some((11, true)));
        assert!(!w.effects.flare.answer, "an older picture's");
        answered(&mut w, Some((12, false)));
        assert!(!w.effects.flare.answer);
        answered(&mut w, None);
        assert!(!w.effects.flare.answer);
        w.effects.flare.asked = None;
        answered(&mut w, Some((12, true)));
        assert!(!w.effects.flare.answer, "nothing asked");
    }

    /// A session's start: on, not placed, at no strength.
    #[test]
    fn reset_for_a_session() {
        let mut fx = Effects::default();
        fx.flare.placed = true;
        fx.flare.strength = 900;
        fx.flare.reset();
        assert_eq!((fx.flare.placed, fx.flare.strength), (false, 0));
    }
}
