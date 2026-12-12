// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! A light's shine (Version 1's and Version 2's gfx/fx/shine.rs; the lights of the other world's visions and the
//! hovering lights, in maps 1_s03, 4_s05, 5_s01, 6_s01 and 6_s02).
//!
//! `place` puts one in an effect slot (kind 35) for one step; the slots' step (`step`) draws it and frees the slot: four
//! glowing quads at the light, the first on it, the other three scattered around it by its spread, each the upper or
//! lower half of the glow's picture. When asked (bit 0), the picture first gets lit over itself (a frame operation
//! handed to the renderer): the picture of the step before drawn over this one at half (`Frame::relit`); where the step
//! before drew nothing, this step's picture stays.
//!
//! The picture lit over itself is also asked by a map's own script (`light_picture`: map1_s05's light going out,
//! map4_s01's vision, map6_s00's ground opening, map6_s04's Alessa and the Flauros scene), in the play state, before the
//! effects' step. The game draws it into the picture of the step that asks, whichever part of the step asks it, so the
//! request is the step's (`Effects::relit`, the step's tick, as the other frame operations) and is handed over with
//! that step's picture; nothing clears it in between.
//!
//! The rules run in the game's order: the screen test decides how many of the four glows take their random numbers
//! (the game stops at the first glow off the screen), so it stays in the rule (its depth and 200 and 160 are the
//! game's). The hand-over draws the glows the step made, read from the World only.
//!
//! The fixed numbers, and who decided them: the slot kind, 4 glows, a quarter brightness each, their scatter, the glow's
//! picture and its two halves, the screen test: the game's. The picture lit over itself, the game drew through the
//! console's mask bit on the last frame's pixels: here the last picture is drawn at half over this one, once a step.
//!
//! What changed from the original, and why: the original's first frame of the picture lit over itself draws the frame
//! before whole (no mask bit on it yet), a one-frame hitch of the console's display buffers: here the first step draws at
//! half like the rest. Listed in docs/notes/differences-from-the-original.md.

use engine::Services;
use engine::scene::{self, Blend, Id, Shape, metres_from_256ths};

use crate::World;
use crate::maths::depth as held_depth;
use crate::maths::Vector;
use crate::records::pictures3d::SHINE;

use super::map_fx::{Picture, div, item, rem};
use super::slots::{Frame, Slot};

/// The slot kind of a shine.
pub const KIND: u8 = 35;
/// What the light's slot asks for: the picture lit over itself.
pub const LIGHT_PICTURE: u8 = 1 << 0;
/// The game's own screen test: how deep, how far along x and y from the screen's centre.
const FAR_EIGHTHS: i32 = 2048;
const OFF_X: u32 = 200;

/// How far along x a glint is drawn: the game's 200 (its 160 and 40 more), with Widescreen the picture's own half width
/// and the same 40 (drawing alone: `World::drawn_columns`).
pub(crate) fn off_x(w: &World) -> u32 {
    OFF_X + (w.drawn_columns() as u32).saturating_sub(320) / 2
}
const OFF_Y: u32 = 160;
/// A glow's colour: a quarter brightness.
const GLOW: u8 = 0x40;

/// A light (an effect slot): its place (256ths of a metre; y as the game holds it), what it asks for, its size (4.12,
/// halved) and its spread (256ths of a metre).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Light {
    pub x: i32,
    pub y: i16,
    pub z: i32,
    pub asks: u8,
    pub size: u16,
    pub spread: u16,
}

/// The shine's state: the glows the step made, for the hand-over; the glow's picture as the map's script asks for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shine {
    glows: Vec<Glow>,
    pub picture: Picture,
}

/// One glow the step made: its place (256ths of a metre), its size (the light's: a 16th of it is its half width, in 256ths
/// of a metre) and which half of the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Glow {
    at: [i32; 3],
    size: u16,
    v: u8,
}

impl Shine {
    /// A new step of the effects: no glows yet.
    pub(super) fn begin_step(&mut self) {
        self.glows.clear();
    }
}

/// The glow's picture asked through the game's file queue (the scene that shows the light reads it: its map's script).
pub fn read_picture(w: &mut World, s: &mut Services<'_>) {
    w.effects.map_fx.shine.picture.read(&mut w.files, s, SHINE);
}

/// A light put at `at` (4096ths of a metre) for this step, of size `size` and spread `spread` (4.12), asking `asks`
/// (shine.rs:74-85).
pub fn place(w: &mut World, at: Vector, size: u16, spread: u16, asks: u32) {
    let light = Light { x: at[0] >> 4, y: (at[1] >> 4) as i16, z: at[2] >> 4, asks: asks as u8, size: size / 2, spread: spread >> 4 };
    w.effects.slots.take(Slot::Shine(light));
}

/// Light `i` stepped and its slot freed (shine.rs:88-147's rules): with the picture lit when asked, then up to four
/// glows, the first on the light; the others scattered by its spread; the game stops at the first one off the screen,
/// so a light off the screen takes fewer random numbers.
pub fn step(w: &mut World, f: &Frame, i: usize) {
    let Slot::Shine(l) = w.effects.slots.list[i] else { return };
    w.effects.slots.list[i] = Slot::Free;
    if l.asks & LIGHT_PICTURE != 0 {
        light_picture(w);
    }
    let spread = l.spread as i32;
    // (Widescreen: a glow past the game's own screen edge but inside the wider picture is drawn too. From there on the
    // glows take numbers of the drawing's own, a copy never written back: the game's random numbers are taken exactly
    // as its own screen test has them taken, whatever the picture's shape.)
    let mut own: Option<crate::maths::Random> = None;
    for glow in 0..4 {
        let (mut x, mut y, mut z) = (l.x, l.y as i32, l.z);
        let v = if glow != 0 {
            let random = own.as_mut().unwrap_or(&mut w.random);
            let mut scatter = || rem(random.next_15_bits(), spread).wrapping_sub(spread >> 1);
            x = x.wrapping_add(scatter());
            y = y.wrapping_add(scatter());
            z = z.wrapping_add(scatter());
            ((random.next_15_bits() as u32 % 2 == 0) as u8) << 6
        } else {
            0
        };
        // The game's offset from the reference point, in its 16 bits.
        let offset = [(x as u16 as i32).wrapping_sub(f.origin[0] as u16 as i32) as i16 as i32, y.wrapping_sub(f.origin[1]) as i16 as i32, z.wrapping_sub(f.origin[2]) as i16 as i32];
        let view = f.view.apply(offset);
        let depth = held_depth(view[2]);
        let seen = w.view.see_view(view);
        if depth <= 0 || (depth >> 3) >= FAR_EIGHTHS || seen.x.unsigned_abs() > off_x(w) || seen.y.unsigned_abs() > OFF_Y {
            return;
        }
        if seen.x.unsigned_abs() > OFF_X && own.is_none() {
            own = Some(w.random.clone());
        }
        // Its half size on the screen, as the game divides it (the same size seen at its depth in the 3D scene).
        let _ = div((l.size as i32).wrapping_mul(f.distance), depth) >> 4;
        w.effects.map_fx.shine.glows.push(Glow { at: [x, y, z], size: l.size, v });
    }
}

/// The glows the step made, handed over: each a square at its place, facing the camera, a quarter brightness, added, the
/// upper or lower half of the glow's picture.
pub fn hand_over_glows(w: &World, scene: &mut scene::Frame) {
    for (n, g) in w.effects.map_fx.shine.glows.iter().enumerate() {
        let side = metres_from_256ths(g.size as i32) / 16.0 * 2.0;
        let (v, last) = (g.v as f32, g.v as f32 + 63.0);
        let places = [[0.0, v], [127.0, v], [0.0, last], [127.0, last]];
        let at = g.at.map(metres_from_256ths);
        let shape = Shape::Sprite { place: at, size: [side, side], places, from_corner: false };
        let mut it = item(Id::of(super::ids::SHINE, n as u64), shape, SHINE, [GLOW; 3], Blend::Add);
        it.cut = true;
        // A light of its own (HDR's kind of light: the Channeling Stone's on the school's roof is the one tuned).
        it.light = Some("ufo-light");
        scene.hand_item(it);
    }
}

/// The picture lit over itself handed to the renderer on the step that asked it, whoever asked it (a light's slot in the
/// effects' step, a map's script in the play state before it).
pub fn hand_over_picture_lit(w: &World, scene: &mut scene::Frame) {
    if w.effects.relit == Some(w.clock.ticks) {
        scene.relit = true;
    }
}

/// The picture lit over itself asked for this step: by a light's slot, or by a map's own script (map1_s05, map4_s01,
/// map6_s00, map6_s04), in whichever part of the step.
pub fn light_picture(w: &mut World) {
    w.effects.relit = Some(w.clock.ticks);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::slots;
    use crate::maths::Transform;

    const ONE: [[i32; 3]; 3] = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];

    fn world() -> World {
        let mut w = World::default();
        w.effects.slots.reset_to(16);
        w.view.set_camera(Transform { rotation: ONE, translation: [0; 3] });
        w.random.seed = 0x1234_5678;
        w.clock.delta_time = 136;
        w
    }

    /// A light put for the step: its slot taken, its place in 256ths, its size halved and its spread in 256ths.
    #[test]
    fn place_takes_a_slot() {
        let mut w = world();
        place(&mut w, [4096, -8192, 2048], 2048, 204, 1);
        let Slot::Shine(l) = w.effects.slots.list[0] else { panic!() };
        assert_eq!(l, Light { x: 256, y: -512, z: 128, asks: 1, size: 1024, spread: 12 });
        assert_eq!(w.effects.slots.next, 1);
    }

    /// A light ahead of the camera: four glows, the first on it; three random numbers and one more for each of the other
    /// three; the slot is free again, the picture lit when asked; a light off the screen makes none and takes none.
    #[test]
    fn the_step_makes_four_glows_and_frees_the_slot() {
        let mut w = world();
        place(&mut w, [0, 0, 4 * 4096], 2048, 205, 1);
        let f = slots::begin(&mut w);
        let seed = w.random.seed;
        step(&mut w, &f, 0);
        assert_eq!(w.effects.slots.list[0], Slot::Free);
        let shine = &w.effects.map_fx.shine;
        assert_eq!(shine.glows.len(), 4);
        assert_eq!((shine.glows[0].at, shine.glows[0].v), ([0, 0, 1024], 0));
        assert_eq!(w.effects.relit, Some(w.clock.ticks));
        let mut r = w.random.clone();
        r.seed = seed;
        for _ in 0..12 {
            r.next_15_bits();
        }
        assert_eq!(r.seed, w.random.seed, "the three other glows' three scatters and a half each");
        // Behind the camera: the first glow is off the screen, no glow and no random number taken.
        let mut w = world();
        place(&mut w, [0, 0, -4 * 4096], 2048, 205, 0);
        let f = slots::begin(&mut w);
        let seed = w.random.seed;
        step(&mut w, &f, 0);
        assert_eq!((w.effects.map_fx.shine.glows.len(), w.random.seed), (0, seed));
        assert_eq!(w.effects.slots.list[0], Slot::Free);
    }

    /// The hand-over: a glow's size the game's at its depth, a quarter brightness added, from the glow's picture; the
    /// frame's picture lit where asked.
    #[test]
    fn the_glows_are_handed_over() {
        let mut w = world();
        place(&mut w, [0, 0, 4 * 4096], 2048, 205, 1);
        let f = slots::begin(&mut w);
        step(&mut w, &f, 0);
        let mut scene = scene::Frame::default();
        hand_over_picture_lit(&w, &mut scene);
        hand_over_glows(&w, &mut scene);
        assert!(scene.relit);
        assert_eq!(scene.items.len(), 4);
        let Shape::Sprite { size, .. } = scene.items[0].shape else { panic!() };
        assert!((size[0] - 2.0 * 64.0 / 256.0).abs() < 0.02, "half 1024/16 = 64/256 of a metre: {}", size[0]);
        assert_eq!((scene.items[0].blend, scene.items[0].picture.as_str()), (Blend::Add, "pictures3d/shine"));
    }

    /// A map's script asks the picture lit over itself in the play state, before the effects' step begins its own: the
    /// request is the step's and is handed over with that step's picture; the next step, which does not ask, hands over
    /// none.
    #[test]
    fn a_scripts_request_lasts_to_its_steps_picture() {
        let mut w = world();
        light_picture(&mut w);
        let f = slots::begin(&mut w);
        slots::step(&mut w, &f);
        let mut scene = scene::Frame::default();
        hand_over_picture_lit(&w, &mut scene);
        assert!(scene.relit, "asked before the effects' step, handed over after it");
        w.clock.ticks += 1;
        let f = slots::begin(&mut w);
        slots::step(&mut w, &f);
        let mut scene = scene::Frame::default();
        hand_over_picture_lit(&w, &mut scene);
        assert!(!scene.relit, "the next step did not ask");
    }
}
