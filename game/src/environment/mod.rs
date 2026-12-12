// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The game's own light, weather and view (their rules, as V1 and V2 hold their
//! facts in gfx/env.rs, gfx/view.rs and maps/particles.rs): the light presets and their transitions, the flashlight,
//! the weather, the world's light and fog as the rules read them, and the camera's view in the game's integers. They
//! live in `World` as `environment`, `weather`, `light` and `view`; the hand-over hands their values to the renderer.
//!
//! Each step `environment_update` runs the rules in the game's order: the flashlight's fade; with fog mode 3 the fog's
//! distance from the light's depth; the transition's blend and the current lighting; a flash; the world's light and
//! fog from it; the light aimed and placed (its angles, which Harry reads); the fog's intensity. (The lighter's flame,
//! drawn where the preset uses the lighter, is the hand-over's.)

mod fog;
mod light;
mod presets;
mod view;
mod weather;

pub use fog::{Fog, RAMP_STEPS, toward};
pub use light::{NO_LIGHT, POINT_LIGHT, SPOTLIGHT, LightReach, WorldLight, aim, screen_brightness};
pub use presets::{
    Attachment, BRIGHTNESS_ON, DARK, Environment, FLASH_PRESET, FLASHLIGHT_ALLOWED, FLASHLIGHT_OFF, LENS_FLARE_ON, Lighting,
    Transition, USE_LIGHTER, blend, progress,
};
pub use view::{LOGICAL_SCREEN, Projection, Seen, View, held_depth, projection_scale};
pub use weather::Weather;

use crate::World;
use crate::anim::Bones;
use crate::maths::{self, Transform};

/// A map kind's flags: one or two chunks at a time, indoors.
const FEW_CHUNKS: u8 = 1 | 2;
const INDOORS: u8 = 4;

/// The map's presets: the pair its light kind picks (1 in a small room: the second; 2 in a small room: the fourth,
/// elsewhere the third; 3: the seventh; any other: the first), applied at once.
pub fn set_map_presets(w: &mut World) {
    let data = &w.data;
    let map = data.maps.map(&w.map.name);
    let light_kind = map.map_or(0, |m| m.light_kind);
    let kind = map.map_or(0, |m| m.kind);
    let flags = usize::try_from(kind).ok().and_then(|k| data.maps.kinds.get(k)).map_or(0, |k| k.flags);
    let small_room = flags & INDOORS != 0 && flags & FEW_CHUNKS != 0;
    let pair = match light_kind {
        1 if small_room => 1,
        2 if small_room => 3,
        2 => 2,
        3 => 6,
        _ => 0,
    };
    let pair = data.tables3d.light.preset_pairs.get(pair).cloned().unwrap_or_default();
    set_presets(w, pair.off as i32, pair.on as i32);
}

/// Changes to presets `off` and `on` (flashlight off and on) at once, and applies them (the loading screen's and a
/// map's).
pub fn set_presets(w: &mut World, off: i32, on: i32) {
    w.environment.change_presets(&w.data.tables3d.light, off, on, None);
    environment_update(w);
}

/// The step's environment, in the game's order (see the module's notes).
pub fn environment_update(w: &mut World) {
    let value = crate::maps::light_value(w);
    let tables = &w.data.tables3d.light;
    let env = &mut w.environment;
    let attachment = env.attachment;
    env.fade_flashlight(w.clock.delta_time);
    let lit = (env.flashlight_fade != 0) as usize;
    if env.chosen[lit].preset.fog_mode == 3 {
        // The fog reaches as far as the light: its place on its bone, seen from the camera, its depth.
        let bone = bone_world(&mut w.harry.bones, attachment.bone);
        let view = w.view.view_of(&bone);
        let moved = maths::rotate(&view.rotation, attachment.place);
        env.chosen[lit].fog_distance = moved[2].wrapping_add(view.translation[2].wrapping_shl(4));
    }
    env.blend_step(value);
    env.take_flash(tables);
    let current = env.current.clone();
    w.light.apply(&current, w.options.brightness, &tables.fog_curve);
    let p = &current.preset;
    let (spot, direction, turn_bone) = aim(&w.data, p.light_kind, w.camera.lens_flare(), p.spotlight as i32, &attachment);
    let strength = spot.wrapping_mul(attachment.strength as i32) >> 12;
    let turned_by = turn_bone.map(|b| bone_world(&mut w.harry.bones, Some(b)));
    let placed_on = attachment.bone.map(|b| bone_world(&mut w.harry.bones, Some(b)));
    w.light.place(strength, current.lens_flare, direction, turned_by.as_ref(), placed_on.as_ref(), attachment.place, &tables.falloff_shape);
    w.light.fog.set_intensity(current.fog_distance);
    // The lighter's flame, last (the game's order): its jitter takes random numbers while the lighter is in use.
    crate::effects::lighter::step(w);
}

/// Harry's bone `bone`'s world matrix (the bones grown to hold it); none: no turn, no move.
fn bone_world(bones: &mut Bones, bone: Option<usize>) -> Transform {
    match bone {
        Some(b) => {
            bones.fit(b + 1);
            bones.world(b)
        }
        None => Transform { rotation: [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]], translation: [0; 3] },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::GameData;
    use crate::records::tables3d::{Preset, PresetPair};

    /// A world whose light tables hold presets of darkness 10 + their number (preset 2 the flashlight allowed, with
    /// a spotlight of 4096 and fog mode 1 at 8 metres) and pairs (n, n + 1), the game's sine and the fog's curve;
    /// Harry's bones unturned.
    fn world() -> World {
        let mut d = GameData { sine: (0..4096).map(|i| ((i as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i16).collect(), ..GameData::default() };
        let light = &mut d.tables3d.light;
        light.presets = (0..21).map(|i| Preset { darkness: 10 + i, ..Preset::default() }).collect();
        light.presets[2] = Preset { flags: FLASHLIGHT_ALLOWED, darkness: 12, light_kind: 1, spotlight: 4096, fog_mode: 1, fog_distance: 8 * 4096, ..Preset::default() };
        light.preset_pairs = (0..10).map(|i| PresetPair { off: i, on: i + 1 }).collect();
        light.fog_curve = [0, 0, 38, 76, 94, 112, 133, 153, 176, 189, 209, 220, 230, 240, 245, 250, 255];
        light.falloff_shape = [0, 204, -311];
        let mut w = World::new(Arc::new(d));
        w.harry.bones.fit(18);
        for bone in &mut w.harry.bones.list {
            bone.local.rotation = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];
        }
        w
    }

    /// The presets set at once: no transition, the chosen and blended lightings the presets', the current one the
    /// flashlight's state's (off), the world's light from it.
    #[test]
    fn presets_set_at_once() {
        let mut w = world();
        set_presets(&mut w, 3, 3);
        let env = &w.environment;
        assert_eq!((env.chosen[0].preset.darkness, env.chosen[1].preset.darkness, env.no_flashlight), (13, 13, true));
        assert_eq!((env.transition, env.blended[1].preset.darkness, env.current.preset.darkness), (None, 13, 13));
        assert_eq!((w.light.kind, w.light.max_shade, w.light.fog.on), (NO_LIGHT, 13, false));
    }

    /// A map with no record takes the first pair (0, 1).
    #[test]
    fn a_maps_presets() {
        let mut w = world();
        set_map_presets(&mut w);
        let env = &w.environment;
        assert_eq!((env.chosen[0].preset.darkness, env.chosen[1].preset.darkness, env.no_flashlight), (10, 11, false));
    }

    /// With the flashlight on, the step fades it in (a 30th of a second: 544), blends the current lighting a little
    /// toward preset 2's, and places the light on Harry's chest at the chest's pitch: its heading 0, its pitch from
    /// the direction (0, 1056, 3958), strength (spotlight x strength) >> 12; the fog's intensity by the current fog
    /// distance.
    #[test]
    fn a_step_with_the_flashlight() {
        let mut w = world();
        w.environment.attachment = Attachment::on_chest();
        set_presets(&mut w, 2, 2);
        w.environment.flashlight_on = true;
        w.clock.delta_time = 136;
        environment_update(&mut w);
        assert_eq!(w.environment.flashlight_fade, 544);
        assert_eq!((w.light.kind, w.light.strength), (POINT_LIGHT, 4096));
        assert_eq!((w.light.direction, w.light.angles[1]), ([0, 1056, 3958], 0));
        assert_eq!((w.light.fog.on, w.light.fog.near), (true, 2048));
        assert_eq!(w.light.fog.intensity, 4096 - w.light.fog.amount(8 * 4096));
    }
}
