// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map Harry is in: entering it, the chunks chosen around him, its rooms, and what of the world exists each step
//! handed over (`hand_over`): the camera, the light and fog, the rooms shown with their glows, the map's objects.

mod carried;
mod chunks;
pub use chunks::chunk_world;
mod enter;
#[cfg(test)]
mod first_map_pictures;
mod glows;
mod loading_screen;
pub(crate) mod meshes;
mod objects;
pub mod placements;
pub(crate) mod rooms;

use engine::Services;
use engine::scene::{self, Frame, Id, Light, LightKind};

use crate::World;
use crate::environment::{Attachment, POINT_LIGHT, RAMP_STEPS, SPOTLIGHT};

pub use enter::{Entering, init_world, load_map, new_save, start_new_game};
pub(crate) use enter::start_map_read;
pub(crate) use enter::load_hold_place;
pub use chunks::{
    Chunks, ItemModels, active_chunk_count, choose_chunks_and_check, chunks_loaded, init_chunks, keep_loaded, near_camera,
    read_item_models, reset_map, set_grid_file, set_map,
};
pub(crate) use enter::start_up;
pub use objects::{Objects, ShownObject, add_object, add_one_of, forget_models, found_model, set_model_name};
#[cfg(test)]
pub(crate) use objects::take_all_as_found;
pub use rooms::room_at;

/// The map's state.
#[derive(Clone, Debug, Default)]
pub struct Map {
    /// The running map's name (`map0_s00`), set by the map's entry; empty before any.
    pub name: String,
    /// What the collision keeps from frame to frame, apart from the chunks so one is borrowed beside the other.
    pub physics: crate::physics::Physics,
    /// The active chunks, each read once and kept while active.
    pub chunks: Chunks,
    /// The world objects the map's code places, and the frame's list of them to draw.
    pub objects: Objects,
    /// Map entry's own state from frame to frame.
    pub entering: Entering,
    /// The rooms shown, and the tick they were shown in (the hand-over hands them in that tick only).
    shown: (Option<u32>, Vec<chunks::ShownRoom>),
}

/// Entering a map, one frame's work: the loading state's (the main loading screen and its steps).
pub fn enter_step(w: &mut World, s: &mut Services<'_>) {
    enter::enter_step(w, s)
}

/// The chunks kept active around Harry, chosen each frame: around a point ahead of him and around the point the camera
/// looks at.
pub fn choose_chunks(w: &mut World, s: &mut Services<'_>) {
    chunks::choose_chunks(w, s)
}

/// The frame's world objects shown (before the wait for a chunk needed now, decision CHUNKWAIT): kept for the step's
/// hand-over.
pub fn draw_world_objects(w: &mut World) {
    objects::draw_all(w);
}

/// Whether a chunk the camera needs now is not in yet: near a point, not ready, in the camera's chunk (or outdoors),
/// within 4.5 metres of the camera's point. The in-game frame holds its tick while it is, choosing the chunks again
/// and waiting for the file queue (decision CHUNKWAIT); map/ runs no loop of its own.
pub fn chunk_needed_now(w: &World) -> bool {
    chunks::chunk_needed_now(&w.map.chunks, &w.files)
}

/// The rooms shown (once no chunk is needed now; a chunk not ready is left out): kept for the step's hand-over. (The
/// screen effects drawn after them, the fog's box, the brightness and the tints' overlap, are the renderer's from the
/// handed light and fog.)
pub fn draw_world_chunks(w: &mut World) {
    let rooms = chunks::shown_chunks(&w.map.chunks, &w.files, w.light.seen());
    w.map.shown = (Some(w.clock.ticks), rooms);
}

/// Whether the world is handed over this step: anything of it was drawn in the step (the rooms, the map's objects, a
/// character or the item in Harry's hand).
fn world_drawn(w: &World) -> bool {
    let tick = Some(w.clock.ticks);
    w.map.shown.0 == tick || w.map.objects.shown.0 == tick || w.chars.drawn.any_in_tick(w.clock.ticks)
}

/// The world's view handed over, once anything of it was drawn in the step (`world_drawn`): the camera, the light and
/// the fog. Before anything that is drawn (`hand_over_world`, the characters, the effects).
pub fn hand_over_view(w: &World, s: &mut Services<'_>) {
    if !world_drawn(w) {
        return;
    }
    crate::camera::hand_over(w, s.scene);
    hand_over_light(w, s.scene);
}

/// What of the world exists this step handed over, after the characters and the effects as Version 1 draws its world
/// last (game_states.rs:171, gfx/world.rs `draw`): the objects, then the rooms shown, each with its glows; and, only on a
/// step that drew the world's rooms, its screen effects (the sky and the Brightness Level's grey: Version 1 lays them
/// in the world's drawing alone, gfx/world.rs:41, so the loading screen's Harry running has neither).
pub fn hand_over_world(w: &World, s: &mut Services<'_>) {
    if !world_drawn(w) {
        return;
    }
    let rooms = w.map.shown.0 == Some(w.clock.ticks);
    let scene = &mut *s.scene;
    objects::hand_over(w, scene);
    if rooms {
        chunks::hand_over(w, &w.map.shown.1, scene);
    }
    scene.screen_effects = rooms;
    scene.place.clone_from(&w.map.name);
    scene.added_light = added_light(&w.map.name);
    scene.streets = rooms && STREETS.contains(&w.map.name.as_str());
    if rooms {
        lay_grey(w.light.brightness, s.canvas);
    }
}

/// The light a place's flat added models are, by HDR's name for that kind of light (Version 1's light.rs `model`: a
/// model drawn in the game's flat add mode is a light layer, its kind by the map): the boiler room's red and green
/// lamps (the school), the light the TVs cast on their room (the other world's streets and their rooms), the resort
/// area's other side's floor, the lighthouse's floor, the carousel's lights (the amusement park).
fn added_light(map: &str) -> Option<&'static str> {
    match map {
        "map1_s00" | "map1_s01" | "map1_s06" => Some("boiler-lamps"),
        "map4_s02" | "map4_s03" | "map4_s05" => Some("tv-light"),
        "map6_s00" => Some("resort-floor"),
        "map6_s02" => Some("lighthouse-floor"),
        "map6_s04" | "map6_s05" => Some("carousel"),
        _ => None,
    }
}

/// The kinds of light (engine::hdr `KINDS`) the effects' area keeps out as today (engine::scene
/// `Frame::dots_kept_today`): every other kind the game hands to HDR alone (a place's flat added models, `added_light`;
/// an effect handed as a light, `hand_light`) or draws as a 2D light (`Canvas::add_light`, `add_plain_light`) is in the
/// area as Version 1's light layers are, so Original Dither, Fine and Large draw it in the original's dots
/// (docs/notes/effects-fine-study.md). The owner's choice in SH Studio's study (Nov 28): Version 1's for the final boss's
/// halo, the Flauros and the carousel's lights, and (Nov 28, evening) the TVs' light; these, not yet chosen, as today.
pub const DOTS_KEPT_TODAY: &[&str] = &["flashlight", "lighthouse-floor", "boiler-lamps", "resort-floor", "lock", "nowhere-glow"];

/// The flat added light models that keep today's drawing (engine::scene `Frame::lights_kept_today`) where the others are
/// drawn in Version 1's drawing order over what they light, by their meshes' names. The game has five such models
/// (drawn flat and added, Version 1's flat mode 2), each a mesh of its own, the lighthouse's floor also in its room's
/// mesh: the boiler switch's red light "meshes/SC00FF.12" (R_HIDE_I) and the boiler's green light "meshes/SC00FF.11"
/// (G_HIDE_I), the school; the TVs' light on the floor "meshes/SPU0401.29" (REF_NEAR), the room of TV screens; the
/// lighthouse's glowing floor "meshes/RSU01FF.9" (FLOOR4_I) and its room "meshes/RSU01FF"; the carousel's lights
/// "meshes/APU0002.13" (DRL2_ILI), the amusement park. Version 1's order only where it changes what the owner sees,
/// the boiler's red and green lights (his first report: the red glow read brown); the others as today, the order a few
/// edge pixels there (the owner, Nov 28: "as long as ... 99% of it looks the same, then what's the issue?").
pub const LIGHTS_KEPT_TODAY: &[&str] = &["meshes/SPU0401.29", "meshes/RSU01FF.9", "meshes/RSU01FF", "meshes/APU0002.13"];

/// The town's streets (Version 1's Black Level keeps their fog as drawn: reference/v1/frontend/src/lit_places.rs
/// `OUTDOOR_TOWN`): the snowy streets of the opening, Old Silent Hill's, Central Silent Hill's and the other world's
/// there, the streets by the Floatstinger, the resort area's and the other world's there.
const STREETS: [&str; 7] = ["map0_s00", "map2_s00", "map2_s02", "map4_s02", "map4_s05", "map5_s01", "map6_s00"];

/// The Brightness Level's grey (gfx/env.rs `draw_screen_effects`): when the place's light has one, a quad of it
/// added over the screen, shaded (dithered), in its place among the 2D (`fade::GREY_LAYER`). Its corners reach past
/// the screen; the screen's edge cuts it. `brightness`: the screen's brightness, 0-255 (`WorldLight::brightness`).
pub(crate) fn lay_grey(brightness: i32, canvas: &mut engine::draw2d::Canvas) {
    use engine::draw2d::{Blend, Corners, Draw, Rgb, Shape};
    let grey = brightness.clamp(0, 255) as u8;
    if grey == 0 {
        return;
    }
    let top_left = crate::fade::at(canvas, -160, -112);
    let corners = Corners::Four(crate::fade::corners(top_left.x, top_left.y, 320, 224));
    canvas.add(Draw {
        layer: crate::fade::GREY_LAYER,
        blend: Blend::Add,
        dither: true,
        kind: GREY,
        shape: Shape::Shaded { corners, rgb: [Rgb { r: grey, g: grey, b: grey }; 4] },
    });
}

/// What the grey is among the 2D draws.
pub(crate) const GREY: engine::draw2d::DrawKind = engine::draw2d::DrawKind(160);

/// The world's light and fog handed over, the game's values: the ambient light (its 32ths of a shade: 4096 the picture
/// as it is), the world's tint, the brightest a shade goes (its darkness), the fog (on, its near and far distances,
/// its colour, its ramp with the depth each step covers, its intensity, and Harry's middle, which the characters' fog
/// is taken toward), the screen's brightness (the grey of the Brightness Level, its 0-255 as a share); and the light
/// (the flashlight or the scene's, none when there is no light): what the game's own light formula takes, its kind,
/// place, direction, colour (the world's tint, the rows a lit thing is coloured by) and strength as the game set it.
/// (The fall-off lines the game keeps beside it light only its effects, which hand over their own colours.)
fn hand_over_light(w: &World, scene: &mut Frame) {
    let l = &w.light;
    let fog = &l.fog;
    scene.environment = scene::Environment {
        ambient: scene::fraction_from_q12(l.ambient),
        tint: scene::tint_from_bytes(l.tint),
        brightest: l.max_shade as f32 / SHADE_ONE,
        fog: scene::Fog {
            on: fog.on,
            near: scene::metres_from_256ths(fog.near),
            far: scene::metres_from_256ths(fog.far),
            colour: scene::colour_from_bytes(fog.colour),
            ramp: fog.ramp.iter().map(|&v| v as f32 / 255.0).collect(),
            step: scene::metres_from_256ths(1i32.wrapping_shl(fog.shift as u32)) / RAMP_STEPS as f32,
            intensity: scene::fraction_from_q12(fog.intensity).clamp(0.0, 1.0),
            focus: Some(harry_middle(w)),
        },
        brightness: l.brightness.clamp(0, 255) as f32 / 255.0,
    };
    let kind = match l.kind {
        POINT_LIGHT => LightKind::Point,
        SPOTLIGHT => LightKind::Spot,
        _ => return,
    };
    let d = l.direction.map(scene::fraction_from_q12);
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let direction = if length > 0.0 { d.map(|c| c / length) } else { d };
    scene.lights.push(Light {
        id: Id::of(meshes::WORLD_LIGHT, 0),
        kind,
        place: scene::place_from_4096ths(l.place),
        direction,
        colour: l.world_tint.map(|c| scene::fraction_from_q12(c as i32)),
        strength: scene::fraction_from_q12(l.strength),
        source: light_source(w, kind),
        // (The looks' shadows: a light on Harry's body is shadowed by his arms and what he holds, never by his body.)
        carried: w.environment.attachment.bone.map(|bone| scene::Carried { by: Id::of(meshes::HARRY, 0), casting_bones: HARRY_ARMS, held: Id::of(meshes::HELD, 0), bone: bone as u32 }),
    });
}

/// A light a scene places in the world beside the step's own (the owner's addition: the light above Alessa in the park,
/// maps/places/map6_s04/scenes.rs): handed after the step's light and only beside one (the renderer takes the frame's
/// first light as the game's), pointed by the game's rule for a light's angles (`environment::aim`), in the world's
/// tint, at the strength the scene set.
pub(crate) fn hand_over_second_light(w: &World, light: &Attachment, scene: &mut Frame) {
    if scene.lights.is_empty() {
        return;
    }
    let d = crate::environment::aim(&w.data, POINT_LIGHT, 0, 0, light).1.map(scene::fraction_from_q12);
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let direction = if length > 0.0 { d.map(|c| c / length) } else { d };
    scene.lights.push(Light {
        id: Id::of(meshes::WORLD_LIGHT, 1),
        kind: LightKind::Point,
        place: scene::place_from_4096ths(light.place),
        direction,
        colour: w.light.world_tint.map(|c| scene::fraction_from_q12(c as i32)),
        strength: scene::fraction_from_q12(i32::from(light.strength)),
        source: "place",
        carried: None,
    });
}

/// Harry's arms and hands among his bones (his left upper arm, forearm and hand: 4 to 6; his right: 8 to 10;
/// harry/upper_body.rs, harry/weapon.rs).
const HARRY_ARMS: u64 = 0b111_0111_0000;

/// What the step's light is, by HDR's name for its source (engine::hdr `SOURCES`): a light from one way is the
/// day's; the flash of a weapon fired in the dark; a light placed in the world rather than on Harry (a place's lamp or
/// fire, a cutscene's light); the lighter where the preset uses it; else the flashlight (in the room of TV screens, its
/// own).
fn light_source(w: &World, kind: LightKind) -> &'static str {
    let env = &w.environment;
    if kind == LightKind::Spot {
        "daylight"
    } else if env.flash_lit {
        "gunfire-flash"
    } else if env.attachment.bone.is_none() {
        "place"
    } else if env.current.preset.flags & crate::environment::USE_LIGHTER != 0 {
        "lighter"
    } else if w.map.name == "map4_s03" {
        "tv-room-flashlight"
    } else {
        "flashlight"
    }
}

/// A shade of 128 is the picture as it is.
const SHADE_ONE: f32 = 128.0;

/// Harry's middle, the place the characters' fog box is taken toward: his place, raised by his second bone's own
/// height (kept within 2 metres up; V2's anim/skeleton.rs:327-329).
fn harry_middle(w: &World) -> [f32; 3] {
    let lift = w.harry.bones.list.get(1).map_or(0, |b| b.local.translation[1]).clamp(-512, 0);
    let p = w.harry.position;
    [scene::metres_from_4096ths(p[0]), scene::metres_from_4096ths(p[1]) + scene::metres_from_256ths(lift), scene::metres_from_4096ths(p[2])]
}

/// The room Harry is in, updated.
pub fn update_room(w: &mut World, _s: &mut Services<'_>) {
    rooms::update_room(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's Brightness Level as it shows on the world: its 0-255 grey handed over as a share of the colour range
    /// (Level 3 where the place allows it: 3 x 8 + 4 = 28); none where the place's light has no brightness.
    #[test]
    fn the_brightness_is_handed_over() {
        let mut w = World::default();
        let mut scene = Frame::default();
        w.light.brightness = 28;
        hand_over_light(&w, &mut scene);
        assert_eq!(scene.environment.brightness, 28.0 / 255.0);
        w.light.brightness = 0;
        hand_over_light(&w, &mut scene);
        assert_eq!(scene.environment.brightness, 0.0);
    }

    /// The world's screen effects (the sky, the Brightness Level's grey) go with the world's drawing only: a step that
    /// draws a character and no world (the loading screen's Harry running), or only the item in his hand, hands its
    /// view and light, and neither.
    #[test]
    fn the_places_flat_added_models_are_hdrs_lights() {
        // (Version 1's light.rs `model`: the five groups of maps, each its own kind.)
        let places = [("map1_s00", "boiler-lamps"), ("map4_s03", "tv-light"), ("map6_s00", "resort-floor"), ("map6_s02", "lighthouse-floor"), ("map6_s04", "carousel")];
        for (map, kind) in places {
            assert_eq!(added_light(map), Some(kind));
            assert!(engine::hdr::KINDS.contains(&kind), "{kind}");
        }
        assert_eq!(added_light("map0_s00"), None);
    }

    /// The kinds of light the effects' area keeps as today are HDR's kinds, and not the four the owner approved.
    #[test]
    fn the_kinds_kept_out_of_the_area_are_hdrs() {
        assert!(DOTS_KEPT_TODAY.iter().all(|kind| engine::hdr::KINDS.contains(kind)));
        assert!(["boss-halo", "flauros", "carousel", "tv-light"].iter().all(|kind| !DOTS_KEPT_TODAY.contains(kind)));
    }

    #[test]
    fn the_screen_effects_only_with_the_world() {
        let mut w = World::default();
        w.clock.ticks = 4;
        w.chars.drawn = crate::chars::Drawn { tick: Some(4), list: vec![Default::default()], held: None };
        let handed = |w: &World| {
            crate::chars::testing::with_services(std::path::Path::new("/nonexistent"), |s| {
                hand_over_view(w, s);
                hand_over_world(w, s);
                (s.scene.camera.distance > 0.0, s.scene.screen_effects)
            })
        };
        assert_eq!(handed(&w), (true, false), "a character alone: the view, no screen effects");
        let held = crate::chars::DrawnHeld { mesh: super::meshes::model_mesh("ITEM-KNIFE", 0, 0), world: Default::default() };
        w.chars.drawn = crate::chars::Drawn { tick: Some(4), list: Vec::new(), held: Some(held) };
        assert_eq!(handed(&w), (true, false), "the item in Harry's hand alone: its view too");
        w.chars.drawn.held = None;
        assert_eq!(handed(&w), (false, false), "nothing drawn: nothing handed");
        draw_world_chunks(&mut w);
        assert_eq!(handed(&w), (true, true), "the world drawn: its screen effects too");
    }

    /// The light is handed over at the game's own place, with the lighter as with the flashlight (the lighter's flame
    /// is the lighter's effect, never the light's place).
    #[test]
    fn the_light_is_handed_over_at_the_games_own_place() {
        let mut w = World::default();
        w.light.kind = POINT_LIGHT;
        w.light.place = [4096, 8192, 12288];
        let light = |w: &World| {
            let mut scene = Frame::default();
            hand_over_light(w, &mut scene);
            scene.lights[0]
        };
        assert_eq!(light(&w).place, [1.0, 2.0, 3.0]);
        w.environment.current.preset.flags = crate::environment::USE_LIGHTER;
        w.effects.lighter.place = [256, 512, 768];
        w.effects.lighter.shown = Some(w.clock.ticks);
        assert_eq!(light(&w).place, [1.0, 2.0, 3.0]);
    }
}
