// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The world's light as the rules keep it (gfx/env.rs's world light in V1 and V2): its kind, the ambient light, the
//! brightest shade, the world's tint, the screen's brightness, the tints overlapping, the fog, and the light itself
//! (its strength, lens flare, direction, place, angles and fall-off along each axis). `environment_update` sets it each
//! step from the current lighting; Harry reads the light's heading. `shade_at` and the colour rows are the game's
//! own light maths, whose results the hand-over carries.

use super::fog::Fog;
use super::presets::{Attachment, Lighting};
use crate::GameData;
use crate::maths::{self, Matrix, Transform, Vector};

/// The light's kinds: none, a point light, a spotlight.
pub const NO_LIGHT: u8 = 0;
pub const POINT_LIGHT: u8 = 1;
pub const SPOTLIGHT: u8 = 2;

/// The road's lens flare kinds the light reads: the default one (no light), the custom light (the flashlight or a
/// cutscene's spotlight).
const DEFAULT_FLARE: i32 = 0;
const CUSTOM_FLARE: i32 = 1;

/// The screen's brightness, 0-255 (the grey the game lays over the world), of a lighting whose brightness is `share`
/// (4096ths) at the brightness option `option` (0-7).
pub fn screen_brightness(share: i16, option: u8) -> i32 {
    ((share as i32).wrapping_mul(option as i32 * 8 + 4) >> 12).clamp(0, 255)
}

/// The world's light.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldLight {
    pub kind: u8,
    /// The ambient light (4096ths).
    pub ambient: i32,
    /// The brightest a shade goes.
    pub max_shade: u8,
    /// The world's tint (4096ths per channel), and as a colour (128 is 1.0).
    pub world_tint: [i16; 3],
    pub tint: [u8; 3],
    /// The screen's brightness, 0-255.
    pub brightness: i32,
    /// The light's colour and the world's tint over each other, and their colours as last set.
    pub tint_overlap: bool,
    pub light_tint: [u8; 3],
    pub overlap_tint: [u8; 3],
    pub fog: Fog,
    /// The light's strength (4096ths) and its lens flare's.
    pub strength: i32,
    pub lens_flare: i16,
    /// The way it points (4096ths) and its place (4096ths of a metre).
    pub direction: Vector,
    pub place: Vector,
    /// Its direction as angles: pitch, heading, 0.
    pub angles: [i16; 3],
    /// Its fall-off along each axis (x, y, z), in front then behind: where it starts, its height, its slope.
    pub falloff: [[i32; 6]; 3],
}

impl WorldLight {
    /// The light at the start of a session: no light, full ambient light, a neutral tint, no fog (white, 32 to 34
    /// metres along the fog's curve `fog_curve`), no strength or lens flare.
    pub fn start(fog_curve: &[i32; 17]) -> WorldLight {
        let mut light = WorldLight { kind: NO_LIGHT, ambient: 4096, tint: [128; 3], ..WorldLight::default() };
        light.fog.colour = [255; 3];
        light.fog.set_distance(32 * 4096, 34 * 4096, fog_curve);
        light
    }

    /// The world's lighting and fog from the lighting `lighting`: its light's kind, world light, darkness and tint;
    /// the screen's brightness by the brightness option `option` (0-7); the fog on (any mode but 0), its colour and
    /// distances (to a metre more) along `fog_curve`; the tints' overlap (their colours set only when on).
    pub fn apply(&mut self, lighting: &Lighting, option: u8, fog_curve: &[i32; 17]) {
        let p = &lighting.preset;
        self.kind = p.light_kind;
        self.ambient = p.world_light as i32;
        self.max_shade = p.darkness;
        self.brightness = screen_brightness(lighting.brightness, option);
        self.world_tint = p.world_tint;
        self.tint = p.world_tint.map(|c| (c as i32 >> 5) as u8);
        self.fog.on = p.fog_mode != 0;
        self.fog.colour = p.fog_colour;
        self.fog.set_distance(p.fog_distance, p.fog_distance.wrapping_add(4096), fog_curve);
        self.tint_overlap = p.tint_overlap != 0;
        if self.tint_overlap {
            self.light_tint = p.light_tint;
            self.overlap_tint = p.tint;
        }
    }

    /// Places the light: its strength and lens flare; its direction `direction` turned by the bone `turned_by` (none:
    /// as it is); its place `place` (4096ths of a metre) on the bone `placed_on` (none: in the world); then its angles
    /// and its fall-off along `falloff_shape`.
    #[allow(clippy::too_many_arguments)]
    pub fn place(&mut self, strength: i32, lens_flare: i16, direction: Vector, turned_by: Option<&Transform>, placed_on: Option<&Transform>, place: Vector, falloff_shape: &[i32; 3]) {
        self.strength = strength;
        self.lens_flare = lens_flare;
        self.direction = match turned_by {
            None => direction,
            Some(bone) => maths::rotate(&bone.rotation, direction),
        };
        self.place = match placed_on {
            None => place,
            Some(bone) => bone.apply(place.map(|c| (c >> 4) as i16 as i32)).map(|c| c.wrapping_shl(4)),
        };
        let (angles, _) = maths::to_angles(self.direction);
        self.angles = angles.map(|a| a as i16);
        self.set_falloff(falloff_shape);
    }

    /// The fall-off along each axis on both sides, by the light's direction and strength: the shape stretched by how
    /// far the light points that way.
    fn set_falloff(&mut self, shape: &[i32; 3]) {
        let strength = self.strength;
        for (axis, line) in self.falloff.iter_mut().enumerate() {
            let d = self.direction[axis];
            let front = (d.wrapping_add(5324) << 12).wrapping_div(9420);
            let back = (5324i32.wrapping_sub(d) << 12).wrapping_div(9420);
            let height = shape[1].wrapping_mul(strength) >> 12;
            let slope = |reach: i32| (shape[2].wrapping_mul(0x40_0000i32.wrapping_div(reach)) >> 10).wrapping_mul(strength) >> 12;
            *line = [
                shape[0].wrapping_mul(front) >> 12,
                height,
                slope(front),
                shape[0].wrapping_mul(back) >> 12,
                height,
                slope(back),
            ];
        }
    }

    /// The light's shade at (`x`, `y`, `z`) (4096ths of a metre): the nearest of its fall-off lines on each axis (none
    /// without a light), plus the ambient light, held in 0..=the brightest shade.
    pub fn shade_at(&self, x: i32, y: i32, z: i32) -> u8 {
        let mut shade = 0;
        if self.kind != NO_LIGHT {
            shade = 0xFF;
            for (axis, at) in [x, y, z].into_iter().enumerate() {
                let offset = (at >> 4).wrapping_sub(self.place[axis] >> 4);
                let (v, side) = if offset < 0 { (offset.wrapping_neg(), 3) } else { (offset, 0) };
                let f = &self.falloff[axis][side..side + 3];
                shade = shade.min(f[1].wrapping_add(f[2].wrapping_mul(v.wrapping_sub(f[0])) >> 12));
            }
        }
        shade = shade.wrapping_add(self.ambient >> 5);
        shade.max(0).min(self.max_shade as i32) as u8
    }

    /// The colour rows a lit model is coloured by: each row the world's tint's channel in every column.
    pub fn colour_rows(&self) -> Matrix {
        self.world_tint.map(|c| [c as i32; 3])
    }
}

/// How far the world is seen this step by its light (decision REACH, the owner's, Dec 11: nothing appears in front of
/// him), from the light's own values; the drawing alone asks it (map/chunks.rs). With the fog on: as far as the fog lets,
/// which the drawing's own areas already reach (the renderer cuts at the fog). With no fog, by whether a surface's shade
/// can reach the game's black cut (`BLACK_CUT` with a light, as the renderer blacks a corner under it; above none with no
/// light): the ambient light alone reaching it, everywhere; a point light, to the farthest place straight ahead whose
/// shade, facing it squarely, reaches it with the ambient light (`point_reach`); a light from one way reaching it at
/// all, everywhere (it does not fall with distance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightReach {
    /// The fog, or nothing seen: the drawing's own areas only.
    Areas,
    /// Within `reach` of the light at (`x`, `z`) on the ground (all 1/256 metre).
    Within { x: i32, z: i32, reach: i32 },
    /// Everything drawn is seen.
    Everywhere,
}

/// The game's black cut with a light and no fog: a corner whose shade is under 8 (of 128) is drawn black (Version 1's
/// gfx/mesh.rs `draw_lit_quad`; engine/gpu scene.wgsl `game_corner`).
const BLACK_CUT: i32 = 8;

/// Where the game's point-light projection holds its depth (64 metres, 1/256 metre): past it the shade no longer falls.
const HELD: i32 = 16384;

/// Nearer than this (0.75 metre, 1/256 metre) the projection holds its factor, and the shade rises with the distance.
const NEAREST: i32 = 192;

impl WorldLight {
    /// How far the world is seen by the light this step (`LightReach`).
    pub fn seen(&self) -> LightReach {
        if self.fog.on {
            return LightReach::Areas;
        }
        // (The ambient light in 128ths, as the renderer takes it.)
        let ambient = self.ambient >> 5;
        let cut = if self.kind == NO_LIGHT { 1 } else { BLACK_CUT };
        if ambient >= cut {
            return LightReach::Everywhere;
        }
        match self.kind {
            POINT_LIGHT => match point_reach(self.strength, cut - ambient) {
                None => LightReach::Everywhere,
                Some(0) => LightReach::Areas,
                Some(reach) => LightReach::Within { x: self.place[0] >> 4, z: self.place[2] >> 4, reach },
            },
            SPOTLIGHT if (self.strength.max(0) + self.ambient) >> 5 >= cut => LightReach::Everywhere,
            _ => LightReach::Areas,
        }
    }
}

/// The game's point-light shade (128ths, without the ambient light) at `d` (1/256 metre) straight ahead of a light of
/// strength `strength` (4096ths), facing it squarely: the renderer's formula, in its whole numbers and holds
/// (engine/gpu scene.wgsl `point_shade` and `light_reach`; Version 1's gfx/mesh.rs `shade_by_point_light`).
fn shade_ahead(strength: i32, d: i32) -> i32 {
    let s = f64::from(strength) / 4096.0;
    let d = f64::from(d.max(1));
    let depth = (d * d / 4096.0).floor().min(65535.0);
    let reach = if depth <= 8.0 { 131071.0 / 65536.0 } else { 16.0 / depth };
    let x = (reach * s * d).clamp(0.0, 2047.0).floor();
    let y = (reach * d).clamp(0.0, 2047.0).floor();
    let cue = (16.0 * reach * (16.0 * s).floor()).clamp(0.0, 4096.0).floor();
    let lit = (((x * y + y * (cue / 16.0).floor()) / 32.0).floor() - 16.0).max(0.0);
    (lit + ((x / 2.0).floor() + (cue / 4.0).floor()).min(48.0)) as i32
}

/// How far straight ahead (1/256 metre) a point light of strength `strength` (4096ths) gives a shade of at least
/// `needed` (128ths): the farthest such place (the shade falls from 0.75 to 64 metres); 0 when none does; None when it
/// still does where the projection holds (64 metres), as then it does everywhere farther too.
fn point_reach(strength: i32, needed: i32) -> Option<i32> {
    if shade_ahead(strength, HELD) >= needed {
        return None;
    }
    if shade_ahead(strength, NEAREST) < needed {
        return Some(0);
    }
    let (mut seen, mut unseen) = (NEAREST, HELD);
    while unseen - seen > 1 {
        let middle = (seen + unseen) / 2;
        if shade_ahead(strength, middle) >= needed {
            seen = middle;
        } else {
            unseen = middle;
        }
    }
    Some(seen)
}

/// Points the light: the custom light (the flashlight or a cutscene's spotlight) at the attachment's angles, turning
/// with its turn bone; unless the light is a spotlight and the camera's road has a lens flare kind of its own (0, 2-5):
/// then no turn bone and that kind's angles, the default kind (0) also with no strength. Returns the strength
/// (`spotlight`, or 0), the direction (4096ths) and the bone it turns with.
pub fn aim(data: &GameData, light_kind: u8, road_flare: i32, spotlight: i32, attachment: &Attachment) -> (i32, Vector, Option<usize>) {
    let flare = if light_kind != SPOTLIGHT { CUSTOM_FLARE } else { road_flare };
    let strength = if flare == DEFAULT_FLARE { 0 } else { spotlight };
    let bone = if flare == CUSTOM_FLARE || flare >= 6 { attachment.turn_bone } else { None };
    let (pitch, heading) = match flare {
        0 => (0, -0x400),
        2 => (-0xE3, 0x8AA),
        3 => (-0xE3, -0x355),
        4 => (-0xE3, 0xAA),
        5 => (-0xE3, 0x4AA),
        _ => (attachment.angles[0] as i32, attachment.angles[1] as i32),
    };
    let c = maths::cos(data, pitch);
    let direction = [
        (c.wrapping_mul(maths::sin(data, heading)) >> 12) as i16 as i32,
        maths::sin(data, pitch).wrapping_neg() as i16 as i32,
        (c.wrapping_mul(maths::cos(data, heading)) >> 12) as i16 as i32,
    ];
    (strength, direction, bone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::tables3d::Preset;

    const IDENTITY: Matrix = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];
    /// The light's fall-off shape as the player's disc holds it (convert/src/tables3d.rs's test).
    const SHAPE: [i32; 3] = [0, 204, -311];
    const CURVE: [i32; 17] = [0, 0, 38, 76, 94, 112, 133, 153, 176, 189, 209, 220, 230, 240, 245, 250, 255];

    fn data() -> GameData {
        let sine = (0..4096).map(|i| ((i as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i16).collect();
        GameData { sine, ..GameData::default() }
    }

    /// A session's start: no light, ambient 4096, tint 128, the fog off and white at 32 to 34 metres.
    #[test]
    fn at_a_sessions_start() {
        let l = WorldLight::start(&CURVE);
        assert_eq!((l.kind, l.ambient, l.tint, l.strength), (NO_LIGHT, 4096, [128; 3], 0));
        assert_eq!((l.fog.on, l.fog.colour, l.fog.near, l.fog.far, l.fog.intensity), (false, [255; 3], 32 * 256, 34 * 256, 0));
    }

    /// The lighting applied: the world light as the ambient, the darkness as the brightest shade, the tint by 32ths,
    /// the brightness (4096 x (3 x 8 + 4)) >> 12 = 28, the fog on by its mode and a metre deep; the overlap's colours
    /// kept from when it was last on.
    #[test]
    fn a_lighting_applied() {
        let preset = Preset {
            light_kind: 1,
            world_light: 1280,
            darkness: 200,
            world_tint: [4096, 2048, 0],
            fog_mode: 3,
            fog_distance: 8 * 4096,
            fog_colour: [60, 60, 68],
            tint_overlap: 1,
            light_tint: [24, 16, 32],
            tint: [85, 75, 75],
            ..Preset::default()
        };
        let mut lighting = Lighting::default();
        lighting.set(&preset);
        lighting.brightness = 4096;
        let mut l = WorldLight::default();
        l.apply(&lighting, 3, &CURVE);
        assert_eq!((l.kind, l.ambient, l.max_shade, l.tint, l.brightness), (1, 1280, 200, [128, 64, 0], 28));
        assert_eq!((l.fog.on, l.fog.colour, l.fog.near, l.fog.far), (true, [60, 60, 68], 2048, 2304));
        assert_eq!((l.tint_overlap, l.light_tint, l.overlap_tint), (true, [24, 16, 32], [85, 75, 75]));
        assert_eq!(l.colour_rows(), [[4096; 3], [2048; 3], [0; 3]]);
        lighting.preset.tint_overlap = 0;
        lighting.preset.light_tint = [0; 3];
        l.apply(&lighting, 7, &CURVE);
        assert_eq!((l.tint_overlap, l.light_tint, l.brightness), (false, [24, 16, 32], 60));
    }

    /// The custom light at the chest's pitch (-170): x 0, y -sin(-170) = 1056, z cos(-170) = 3958; a spotlight on a
    /// road's own kind: kind 0 points along -x with no strength and no bone, kind 3 at its angles.
    #[test]
    fn aiming_the_light() {
        let d = data();
        let chest = Attachment::on_chest();
        assert_eq!(aim(&d, POINT_LIGHT, 0, 3000, &chest), (3000, [0, 1056, 3958], Some(0)));
        assert_eq!(aim(&d, SPOTLIGHT, 1, 3000, &chest), (3000, [0, 1056, 3958], Some(0)));
        assert_eq!(aim(&d, SPOTLIGHT, 0, 3000, &chest), (0, [-4096, 0, 0], None));
        // Kind 3: pitch -227 (cos 3850, sin -1398), heading -853 (sin -3956, cos 1062): x (3850 x -3956) >> 12 = -3719,
        // y 1398, z (3850 x 1062) >> 12 = 998.
        assert_eq!(aim(&d, SPOTLIGHT, 3, 3000, &chest), (3000, [-3719, 1398, 998], None));
        // A kind past 5 turns with the bone, at the attachment's angles.
        assert_eq!(aim(&d, SPOTLIGHT, 6, 3000, &chest).2, Some(0));
    }

    /// Placing the light straight ahead (+z) at full strength on a bone moved to (1, 2, 3) metres: its place the bone's
    /// move plus the place's 256ths, back in 4096ths; its angles (0, 0); its fall-off: across (x, y) 2314 either way,
    /// slope ((-311 x (0x400000 / 2314)) >> 10) = -551; ahead (z) 4096 (slope -311), behind 533 (slope -2390).
    #[test]
    fn placing_the_light() {
        let mut l = WorldLight::default();
        let bone = Transform { rotation: IDENTITY, translation: [256, 512, 768] };
        l.place(4096, 7, [0, 0, 4096], None, Some(&bone), [4096, 0, -4096], &SHAPE);
        assert_eq!((l.strength, l.lens_flare, l.place, l.angles), (4096, 7, [(256 + 256) << 4, 512 << 4, (768 - 256) << 4], [0, 0, 0]));
        assert_eq!(l.falloff[0], [0, 204, -551, 0, 204, -551]);
        assert_eq!(l.falloff[2], [0, 204, -311, 0, 204, -2390]);
        // Turned a quarter about y by the bone: pointing along +x, heading 1024.
        let quarter: Matrix = [[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]];
        let turned = Transform { rotation: quarter, translation: [0; 3] };
        l.place(4096, 0, [0, 0, 4096], Some(&turned), None, [5, 6, 7], &SHAPE);
        assert_eq!((l.direction, l.place, l.angles), ([4096, 0, 0], [5, 6, 7], [0, 1024, 0]));
    }

    /// The shade: no light, the ambient's 32ths up to the brightest; with a light ahead, 1/4 m in front 204 - 78 = 126
    /// (the nearest line), 1/4 m behind below 0, so 0.
    #[test]
    fn the_shade_at_a_point() {
        let mut l = WorldLight { ambient: 40 << 5, max_shade: 128, ..WorldLight::default() };
        assert_eq!(l.shade_at(1, 2, 3), 40);
        l.max_shade = 30;
        assert_eq!(l.shade_at(1, 2, 3), 30);
        l.kind = POINT_LIGHT;
        l.ambient = 0;
        l.max_shade = 255;
        l.place(4096, 0, [0, 0, 4096], None, None, [0; 3], &SHAPE);
        assert_eq!(l.shade_at(0, 0, 1024 << 4), 126);
        assert_eq!(l.shade_at(0, 0, -1024 << 4), 0);
        assert_eq!(l.shade_at(0, 0, 0), 204);
    }

    /// The reach of the presets with a light and no fog, by the game's formula: the dark streets' flashlight (preset 3,
    /// spotlight 5324, no ambient light) about 20.8 m; the indoor flashlight (2867) about 11.2 m; the lighter (2048)
    /// about 8 m; preset 14 (2867, ambient 204) about 44.8 m; preset 16 (5734, ambient 204) everywhere (past the hold).
    #[test]
    fn seen_by_the_presets() {
        let at = |strength: i32, ambient: i32| {
            let l = WorldLight { kind: POINT_LIGHT, ambient, strength, ..WorldLight::default() };
            match l.seen() {
                LightReach::Within { reach, .. } => Some(reach as f64 / 256.0),
                LightReach::Everywhere => None,
                LightReach::Areas => Some(0.0),
            }
        };
        let near = |r: Option<f64>, m: f64| r.is_some_and(|r| (r - m).abs() < 0.5);
        assert!(near(at(5324, 0), 20.8), "{:?}", at(5324, 0));
        assert!(near(at(2867, 0), 11.2), "{:?}", at(2867, 0));
        assert!(near(at(2048, 0), 8.0), "{:?}", at(2048, 0));
        assert!(near(at(2867, 204), 44.8), "{:?}", at(2867, 204));
        assert_eq!(at(5734, 204), None);
        assert_eq!(at(7372, 614), None);
        let fog = WorldLight { kind: POINT_LIGHT, strength: 5324, fog: Fog { on: true, ..Fog::default() }, ..WorldLight::default() };
        assert_eq!(fog.seen(), LightReach::Areas);
    }

}
