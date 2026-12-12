// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map4_s05's own code: the other world's streets by the Floatstinger.
//!
//! Harry comes up along a path to the edge; the Floatstinger is placed (KIDN05 drawn from then on in place of KIDN04) and
//! the game is saved. After the fight Harry stands where he is, the blood cleared, a sound swells three times while the
//! picture fades to white. The light in the sky: its cutscene and picture, a hum, "What?", "That light!?", Harry looks up
//! as it bobs and flies off; he is free with the Channeling Stone.
//!
//! Facts: Version 2's maps/map4_s05.rs and Version 1's; the place's file on the player's disc.

use engine::Services;

use crate::chars;
use crate::effects::{blood, shine};
use crate::events::{self, AnimCommand, BORDERS_SHOWN, FADE_AUTO, FADE_START, FADE_WAIT, ItemCommand, Walker};
use crate::maps::doors;
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, animate, back_to_play, clear_flag, deg, flag, next_step, q12, set_flag, step};
use crate::maps::MapState;
use crate::maths::{self, Vector};
use crate::play::Point;
use crate::sound::requests;
use crate::{World, environment, harry, map};

const FLOATSTINGER_COME: i32 = 348;
const ARRIVAL_OVER: i32 = 349;
const FIGHT_OVER: i32 = 350;
const AFTER_FIGHT: i32 = 351;
const AFTER_FIGHT_DONE: i32 = 352;
const LIGHT_SEEN: i32 = 457;
const ALT_COLLISION: i32 = 346;
const KOONTZ_CROSSING_MARK: i32 = 994;
const CRICHTON_KOONTZ_CROSSING_MARK: i32 = 1006;

const FLOATSTINGER: i32 = 15;
const SPAWN_FLAG_2: i32 = 4;

const EDGE_SOUND: i32 = 1574;
const SWELLING_SOUND: i32 = 1522;
const LIGHT_HUM: i32 = 1467;

const LIGHT_TRACK: &str = "cutscenes/UFO2";
const CHANNELING_STONE: u8 = 88;

const WHAT: i32 = 15;
const THAT_LIGHT: i32 = 16;

const WALK: i32 = 53;
const AT_THE_EDGE: i32 = 109;
const STAND: i32 = 52;

const HEAD_BONE: usize = 2;
const VOICES: [u16; 2] = [4471, 9315];
const EDGE_PLACE: Vector = [-473088, 8192, 452608];
const HEAD_VIEW: Vector = [632053, -63488, 98590];

#[derive(Clone, Debug, Default)]
pub struct State {
    /// The sound after the fight: its loudness (4.12) and the times it has played.
    swelling: i32,
    swells: u8,
    /// The hum's time and loudness (4.12).
    hum_time: i32,
    hum_loudness: i32,
    /// Where the light is and whether it is moving up.
    light_place: Vector,
    light_rising: bool,
    kidn04_model: usize,
    kidn05_model: usize,
    presets_set: bool,
}

pub const NAME: &str = "map4_s05";

pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    event: Some(event),
    characters: CHARACTERS,
    ..NONE
};

const CHARACTERS: &[(i32, chars::Update)] = &[(FLOATSTINGER, chars::Update::Floatstinger)];

fn start_map_state() -> MapState {
    MapState::Map4S05(Box::default())
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map4S05(_)) {
        w.maps = MapState::Map4S05(Box::default());
    }
    match &mut w.maps {
        MapState::Map4S05(state) => state,
        _ => unreachable!(),
    }
}

fn fade(w: &mut World, command: u32, out: bool, kind: i32, speed: i32) {
    events::screen_fade(w, command, out, kind, speed, false);
}

/// The place's event function `index`.
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        3 => floatstinger_comes(w, s),
        4 => after_the_fight(w, s),
        5 => light_in_the_sky(w, s),
        _ => {}
    }
}

// ---- The Floatstinger -------------------------------------------------------------------------------------------------

fn camera_beside_harry(w: &mut World, warp: bool) {
    let x = w.harry.position[0].wrapping_add(q12(4.0));
    events::move_camera_along(w, None, x, q12(-1.12), q12(113.08), crate::camera::Along::Goes("beside Harry"));
    let at = w.harry.position;
    events::look_camera(w, Some(at), 0, q12(-1.5), 0, 0, 0, 0, 0, warp);
}

/// The Floatstinger comes: see Version 2's `floatstinger_comes`.
pub fn floatstinger_comes(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 0 && step(w) < 12 && script::skip_pressed(w) {
        w.harry.position[0] = q12(-120.0);
        w.harry.position[2] = q12(109.0);
        w.harry.rotation[1] = 1024;
        let npc = crate::maps::first_character(w);
        npc.position[0] = q12(-114.5);
        npc.position[1] = q12(2.0);
        npc.position[2] = q12(108.0);
        script::back_to_auto(w, true);
        crate::end_play_steps(w);
        set_flag(w, FLOATSTINGER_COME);
    }
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                harry::freeze(w, s);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                w.harry.position = [q12(-115.5), q12(4.5), q12(106.65)];
                w.harry.rotation[1] = 0;
                w.events.borders.step = BORDERS_SHOWN;
                crate::maps::set_waypoint(w, true, false, 0, 0, q12(-115.5), q12(110.0));
                crate::maps::set_waypoint(w, true, false, 1, 0, q12(-115.6), q12(110.1));
                crate::maps::set_waypoint(w, true, false, 2, deg(-90.0), q12(-115.8), q12(110.5));
                crate::maps::set_waypoint(w, true, false, 3, deg(-90.0), q12(-115.9), q12(110.6));
                crate::maps::set_waypoint(w, true, false, 4, deg(-90.0), q12(-116.08), q12(110.7));
                events::move_camera(w, None, q12(-103.27), q12(2.02), q12(104.6), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-107.06), q12(2.18), q12(105.87), 0, 0, 0, 0, true);
                next_step(w);
            }
            events::walk_harry(w, WALK, 5, false);
            fade(w, FADE_AUTO, false, 0, 0);
        }
        2 => {
            events::walk_harry(w, WALK, 5, false);
            events::wait(w, q12(1.8), false);
        }
        3 | 4 => {
            if at_step == 3 {
                camera_beside_harry(w, true);
                next_step(w);
            }
            camera_beside_harry(w, false);
            events::walk_harry(w, WALK, 5, false);
        }
        5 => {
            events::wait(w, q12(0.8), false);
            crate::maps::set_waypoint(w, true, false, 0, deg(-112.5), q12(-120.0), q12(109.0));
        }
        6 => {
            camera_beside_harry(w, false);
            events::walk_harry(w, WALK, 1, false);
        }
        7 => events::wait(w, q12(0.2), false),
        8 | 9 => {
            if at_step == 8 {
                requests::play_at(w, s, EDGE_SOUND, EDGE_PLACE, 128, 0);
                next_step(w);
            }
            events::play_to_end(w, Walker::Harry, AT_THE_EDGE);
        }
        10 | 11 => {
            if at_step == 10 {
                w.harry.rotation[1] = deg(90.0);
                {
                    let npc = crate::maps::first_character(w);
                    npc.position = [q12(-114.5), q12(3.0), q12(108.0)];
                    npc.state_step = 1;
                }
                set_flag(w, FLOATSTINGER_COME);
                events::move_camera(w, None, q12(-122.73), q12(-0.2), q12(112.85), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-119.67), q12(0.23), q12(110.31), 0, 0, 0, 0, true);
                harry::unfreeze(w, s, 1);
                harry::freeze(w, s);
                next_step(w);
            }
            events::wait(w, q12(1.5), false);
        }
        _ => {
            back_to_play(w, s, 0);
            script::back_to_auto(w, false);
            fade(w, FADE_START, false, 2, 0);
            set_flag(w, ARRIVAL_OVER);
            crate::maps::first_character(w).state_step = 2;
            crate::saves::autosave(w);
        }
    }
}

/// After the fight: Harry stops; map point 14 moves to where he stands, facing his way (it is where the room's next change
/// puts him); the blood cleared; 3.5 s on, the picture fades to white. See Version 2's `after_the_fight`.
pub fn after_the_fight(w: &mut World, s: &mut Services<'_>) {
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                harry::freeze(w, s);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 | 3 => {
            if at_step == 2 {
                w.events.borders.step = BORDERS_SHOWN;
                let heading = ((maths::wrap_signed(w.harry.rotation[1] as i32) as u32).wrapping_add(q12(1.0) as u32) >> 4) as u8;
                let moved = Point { x: w.harry.position[0], z: w.harry.position[2], heading, ..events::map_point(w, 14) };
                w.track.moved_point = Some((14, moved));
                animate(w, Walker::Harry, STAND);
                events::move_camera(w, None, q12(-118.22), q12(1.46), q12(105.67), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-119.97), q12(-1.4), q12(107.85), 0, 0, 0, 0, true);
                blood::clear(w);
                let state = st(w);
                state.swelling = 0;
                state.swells = 0;
                next_step(w);
            }
            events::animate(w, AnimCommand::Lock, Walker::Harry, 0, false);
            events::wait(w, q12(3.5), false);
            w.harry.position = [q12(-120.0), q12(2.0), q12(104.0)];
            w.harry.rotation[1] = 0;
            let npc = crate::maps::first_character(w);
            npc.position = [q12(-120.0), q12(2.0), q12(108.0)];
            npc.rotation[1] = deg(180.0);
        }
        4 | 5 => {
            if at_step == 4 {
                set_flag(w, AFTER_FIGHT);
                fade(w, FADE_START, true, 1, q12(0.2));
                next_step(w);
            }
            events::wait(w, q12(2.0), false);
        }
        6 | 7 => {
            if at_step == 6 {
                fade(w, FADE_START, false, 2, 0);
                next_step(w);
            }
            fade(w, FADE_WAIT, true, 0, 0);
        }
        _ => {
            events::animate(w, AnimCommand::Unlock, Walker::Harry, 0, false);
            back_to_play(w, s, 0);
            set_flag(w, AFTER_FIGHT_DONE);
        }
    }
    if st(w).swelling == 0 {
        requests::request(w, s, SWELLING_SOUND);
        st(w).swells = st(w).swells.wrapping_add(1);
    }
    let dt = w.clock.delta_time;
    {
        let state = st(w);
        let up = state.swelling.wrapping_add(dt.wrapping_mul(2) / 3);
        state.swelling = up.min(q12(1.0));
    }
    let loudness = (st(w).swelling >> 4).wrapping_neg() as u8;
    requests::update_playing(w, s, SWELLING_SOUND as u16, 0, loudness, 0);
    let state = st(w);
    if state.swelling == q12(1.0) && state.swells < 3 {
        state.swelling = 0;
    }
}

// ---- The light in the sky ---------------------------------------------------------------------------------------------

fn draw_light(w: &mut World, size: f32, glow: f32, bright: u32) {
    let at = st(w).light_place;
    shine::place(w, at, q12(size) as u16, q12(glow) as u16, bright);
}

/// The light in the sky: see Version 2's `light_in_the_sky`.
pub fn light_in_the_sky(w: &mut World, s: &mut Services<'_>) {
    let time = st(w).hum_time;
    let half = time >> 1;
    let wave = maths::sin(&w.data, half);
    let slow_wave = maths::cos(&w.data, time >> 4);
    let pitch = (wave.wrapping_mul(2).wrapping_add(slow_wave).wrapping_add(maths::cos(&w.data, maths::cos(&w.data, half)))) >> 9;
    let dt = w.clock.delta_time;
    st(w).hum_time = time.wrapping_add(dt);
    if step(w) >= 10 {
        let state = st(w);
        state.hum_loudness = state.hum_loudness.wrapping_sub(maths::mul_fixed(dt, q12(0.5))).max(0);
        let loudness = !(state.hum_loudness >> 4) as u8;
        requests::update_playing(w, s, LIGHT_HUM as u16, 0, loudness, pitch as i8);
    } else if step(w) > 0 {
        let state = st(w);
        state.hum_loudness = state.hum_loudness.wrapping_add(maths::mul_fixed(dt, q12(0.25))).min(q12(0.9961));
        let loudness = !(state.hum_loudness >> 4) as u8;
        requests::update_playing(w, s, LIGHT_HUM as u16, 0, loudness, pitch as i8);
    }
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                harry::freeze(w, s);
                w.track.voice_line = 0;
                shine::read_picture(w, s);
                script::read_track(w, s, LIGHT_TRACK);
                w.track.time = -1;
                crate::fade::fade_in_default_speed(w);
                requests::request(w, s, LIGHT_HUM);
                requests::update_playing(w, s, LIGHT_HUM as u16, 0, 255, 0);
                let state = st(w);
                state.hum_loudness = 0;
                state.hum_time = 0;
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => {
            if map::chunks_loaded(w, s) && w.files.length() == 0 {
                next_step(w);
            }
        }
        3 | 4 => {
            if at_step == 3 {
                script::take_track(w, s);
                w.track.time = 0;
                fade(w, FADE_START, true, 3, 0);
                w.items.held.hidden = true;
                harry::empty_hand(w);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                let state = st(w);
                state.light_place = [q12(155.0), q12(-16.0), q12(28.0)];
                state.light_rising = false;
                next_step(w);
            }
            fade(w, FADE_AUTO, false, 0, 0);
        }
        5 => script::say_spoken(w, s, WHAT, &VOICES),
        6 => {
            script::advance_track(w, q12(40.0), 0, q12(30.0), true, true);
            draw_light(w, 0.6, 0.15, 0);
        }
        7 => {
            script::say(w, s, THAT_LIGHT);
            draw_light(w, 0.6, 0.15, 0);
        }
        8 => {
            let turn: Vector = [0; 3];
            let bone = w.harry.bones.list.get(HEAD_BONE).map(|b| b.world).unwrap_or_default();
            w.camera.look_from_bone(&w.data, &bone, turn, HEAD_VIEW);
            draw_light(w, 1.0, 0.2, 1);
            events::wait(w, q12(2.5), false);
        }
        9 => {
            draw_light(w, 0.6, 0.15, 0);
            w.states.play_step_data[0] = w.states.play_step_data[0].wrapping_add(dt);
            let elapsed = w.states.play_step_data[0];
            if elapsed > q12(1.5) {
                let rise = maths::mul_fixed(dt, q12(3.5));
                let state = st(w);
                if state.light_rising {
                    state.light_place[1] = state.light_place[1].wrapping_sub(rise);
                    if state.light_place[1] < q12(-17.5) {
                        state.light_rising = false;
                    }
                } else {
                    state.light_place[1] = state.light_place[1].wrapping_add(rise);
                    if state.light_place[1] > q12(-14.5) {
                        state.light_rising = true;
                    }
                }
            }
            if elapsed > q12(0.5) {
                let drift = maths::mul_fixed(dt, q12(2.5));
                let state = st(w);
                state.light_place[0] = state.light_place[0].wrapping_sub(drift);
            }
            if elapsed > q12(6.0) {
                next_step(w);
            }
        }
        10 => events::wait(w, q12(2.5), false),
        _ => {
            back_to_play(w, s, 0);
            fade(w, FADE_START, false, 2, 0);
            script::back_to_auto(w, true);
            set_flag(w, LIGHT_SEEN);
            events::item_command(w, s, ItemCommand::Add, CHANNELING_STONE, 1, false);
            w.items.held.hidden = false;
            harry::restore_weapon(w);
            w.track.time = -1;
        }
    }
    if w.track.time >= 0 {
        let t = w.track.time;
        script::harry_on_track(w, t);
        script::camera_on_track(w, t);
    }
}

// ---- World objects ----------------------------------------------------------------------------------------------------

const KIDN04_AT: Vector = [-0x7_7CD4, q12(5.0), 0x6_BDC6];
const KIDN05_AT: Vector = [-0x7_2E3D, q12(5.0), 0x6_C5C2];

/// The map's objects: the light presets not set; KIDN04 and KIDN05; the Floatstinger to come back when it has arrived but
/// the fight is not over.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let kidn04 = map::set_model_name(w, "KIDN04_H");
    let kidn05 = map::set_model_name(w, "KIDN05_H");
    let state = st(w);
    state.presets_set = false;
    state.kidn04_model = kidn04;
    state.kidn05_model = kidn05;
    if flag(w, ARRIVAL_OVER) && !flag(w, FIGHT_OVER) {
        chars::set_spawn_flags(w, FLOATSTINGER, 0, SPAWN_FLAG_2);
    }
}

/// Each frame (see Version 2's `update_world_objects`).
pub fn update_world_objects(w: &mut World, _s: &mut Services<'_>) {
    w.map.physics.clear_flag_bits(0xFFFF);
    let [x, _, z] = w.harry.position;
    if crate::maps::harry_in_chunk(z, 3) {
        if !st(w).presets_set {
            environment::set_presets(w, 6, 12);
            st(w).presets_set = true;
        }
        if flag(w, FLOATSTINGER_COME) {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS_ALT);
        } else {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
        }
    } else if crate::maps::harry_in_chunk(z, 6) {
        if flag(w, ALT_COLLISION) {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS_ALT);
            if z < q12(212.0) {
                clear_flag(w, ALT_COLLISION);
            }
        } else {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
        }
    } else {
        if crate::maps::harry_in_chunk(x, -3) && crate::maps::harry_in_chunk(z, 5) {
            set_flag(w, KOONTZ_CROSSING_MARK);
            set_flag(w, CRICHTON_KOONTZ_CROSSING_MARK);
        }
        w.map.physics.clear_flag_bits(0xFFFF);
    }
    // KIDN05 or KIDN04 drawn from its row of chunks, and from the rows beside too while the ground under it is drawn
    // (decision FARTHER); solid only in its own (above).
    let row_3 = |_x, z| crate::maps::harry_in_chunk(z, 3);
    let (model, at) = if flag(w, FLOATSTINGER_COME) { (st(w).kidn05_model, KIDN05_AT) } else { (st(w).kidn04_model, KIDN04_AT) };
    if crate::maps::objects::drawn_from(w, at, row_3) {
        map::add_object(w, model, at, [0, 0, 0]);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn streets_world() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// Crossing into chunk (-3, 5) marks the two crossings on the map.
    #[test]
    fn crossings_marked() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = streets_world();
            w.harry.position = [q12(-100.0), 0, q12(180.0)];
            update_world_objects(&mut w, s);
            assert!(flag(&w, KOONTZ_CROSSING_MARK) && flag(&w, CRICHTON_KOONTZ_CROSSING_MARK));
        });
    }

    /// The hum's loudness after the fight swells over 1.5 s, three times.
    #[test]
    fn swelling_three_times() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = streets_world();
            w.clock.delta_time = 2048;
            for _ in 0..12 {
                after_the_fight(&mut w, s);
            }
            assert!(st(&mut w).swells <= 3);
        });
    }
}
