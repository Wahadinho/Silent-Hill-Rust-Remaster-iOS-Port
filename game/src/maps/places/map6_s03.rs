// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map6_s03's own code: the sewer between the resort town and the amusement park.
//!
//! Harry climbs down the ladder into the sewer; part of the floor gives way (two floor models, before and after, and the
//! enemies on it gone); a body hangs from the ceiling, swaying and rising at random; past x 48 m two Hanged Scratchers
//! drop in out of sight. The sewer map and three pick-ups lie by the way; at the far end he climbs a ladder up and out.
//!
//! Facts: Version 2's maps/map6_s03.rs and Version 1's (their maths, branches, order and values), the place's file on
//! the player's disc (its event table's functions, the pick-ups' places, the Scratchers' cry). The sewer's room music is
//! `maps::music`'s `sewer_deep`.

use engine::Services;

use crate::chars::{self, Update};
use crate::events::{self, AnimCommand, CommonPickup, FADE_AUTO, FADE_BLACK, FADE_START, FADE_WAIT, Walker};
use crate::maps::objects::{self, LyingPickup};
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, deg, flag, q12, set_flag, step};
use crate::maps::{MapState, box_on_screen};
use crate::maths::{self, Vector};
use crate::physics::FLAG_OBJECTS;
use crate::sound::requests;
use crate::{World, harry, map, saves};

// ---- Story flags ----------------------------------------------------------------------------------------------------

/// The game saved once Harry got past the foot of the ladder; the event's trigger there.
const SAVED_BELOW: i32 = 429;
const PAST_LADDER_FOOT: i32 = 432;
/// The floor gave way; its sound played and the enemies on it gone.
const FLOOR_FELL: i32 = 435;
const FLOOR_FALL_HEARD: i32 = 430;
/// Climbed down into the sewer; started and finished climbing out.
const CLIMBED_DOWN: i32 = 431;
const CLIMBING_OUT: i32 = 437;
const CLIMBED_OUT: i32 = 433;
/// The Hanged Scratchers dropped in.
const SCRATCHERS_IN: i32 = 439;
/// The sewer map taken; the pick-ups taken.
const SEWER_MAP_TAKEN: i32 = 436;
const DRINK_0: i32 = 725;
const BULLETS: i32 = 726;
const DRINK_1: i32 = 727;

// ---- The code's own values, read from the map's file ----------------------------------------------------------------

/// The floor's two models, before and after it fell, and where it is.
const FLOOR_NAMES: [&str; 2] = ["YUKABFO1", "YUKAAFT1"];
const FLOOR_AT: Vector = [q12(-20.0), 0, q12(34.0)];
/// The hanging body and the sewer map.
const BODY_NAME: &str = "SITAI_NE";
const BODY_AT: Vector = [q12(75.0), q12(0.5), q12(19.7)];
const SEWER_MAP_NAME: &str = "MP_DRNBK";
const SEWER_MAP_AT: Vector = [q12(-22.0), 0, q12(26.4)];
/// The common pick-ups' models, in the game's order.
const COMMON_MODELS: [&str; 6] = ["AIDKIT_N", "DRINK_NE", "AMPULE_N", "BULLET_N", "SHELL_NE", "SHOT_NEA"];
/// The three pick-ups lying on the ground: a health drink, bullets, a health drink (the file's places; each its model).
const GROUND_PICKUPS: [LyingPickup; 3] = [
    LyingPickup { x: (0, 0, -1, 1), z: (1, 2, -1, 2), taken: DRINK_0, model: 1, at: [85483, 0, 309329], turn: [0, 0, 0] },
    LyingPickup { x: (0, 0, -1, 1), z: (1, 2, -1, 2), taken: BULLETS, model: 3, at: [76226, 0, 307896], turn: [0, 0, 0] },
    LyingPickup { x: (0, 0, -1, 1), z: (1, 2, -1, 2), taken: DRINK_1, model: 1, at: [107970, 0, 246415], turn: [0, 0, 0] },
];

/// Sounds: the floor falling and the Scratchers' cry; a sound heard at any distance; where the cry is heard from.
const FLOOR_SOUND: i32 = 1614;
const CRY_SOUND: i32 = 1585;
const ANY_DISTANCE: i32 = 1 << 1;
const CRY_AT: Vector = [-170393, 0, 81920];

/// Collision triggers: the fallen floor's two (objects' one is shared).
const FALLEN_FLOOR_TRIGGERS: u16 = (1 << 2) | (1 << 3);

/// The Hanged Scratcher, the spawn flags it is given.
const HANGED_SCRATCHER: i32 = 10;
const SCRATCHER_SPAWN_FLAGS: i32 = (1 << 1) | (1 << 2);

/// The pick-ups lying about, by map point (10-12).
const PICKUPS: [Pickup; 3] = [
    Pickup { point: 10, kind: CommonPickup::HealthDrink, flag: DRINK_0 },
    Pickup { point: 11, kind: CommonPickup::HandgunBullets, flag: BULLETS },
    Pickup { point: 12, kind: CommonPickup::HealthDrink, flag: DRINK_1 },
];

/// The sewer's paper map and its message.
const SEWER_PAPER: i32 = 15;
const SEWER_MAP_MESSAGE: i32 = 15;

/// The characters on this place: the grey children (kinds 7-9) and the Hanged Scratcher (10).
const CHARACTERS: &[(i32, Update)] = &[(7, Update::Stalker), (8, Update::Stalker), (9, Update::Stalker), (10, Update::HangedScratcher)];

// ---- The place's state ----------------------------------------------------------------------------------------------

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub floor_models: [usize; 2],
    pub body_model: usize,
    pub sewer_map_model: usize,
    pub common_models: [usize; 6],
    /// The body's sway (an angle) and rise (4096ths of a metre, 0 or more), and how fast each moves (-2 to 2).
    pub sway: i16,
    pub rise: i16,
    pub sway_speed: i8,
    pub rise_speed: i8,
}

/// The place's name.
pub const NAME: &str = "map6_s03";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    event: Some(event),
    waits_for_loads: Some(script::waits_for_loads),
    resume: Some(resume),
    characters: CHARACTERS,
    ..NONE
};

fn start_map_state() -> MapState {
    MapState::Map6S03(Box::default())
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map6S03(_)) {
        w.maps = MapState::Map6S03(Box::default());
    }
    match &mut w.maps {
        MapState::Map6S03(state) => state,
        _ => unreachable!(),
    }
}

/// The place's event function `index` (its place in the file's list; 0 and 1 name none).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        2 => pickups::take_pickup(w, s, &PICKUPS),
        3 => climb_down_ladder(w, s),
        4 => climb_out(w, s),
        5 => take_sewer_map(w, s),
        _ => {}
    }
}

/// The tick resumed in the sewer map's wait for its picture.
fn resume(w: &mut World, s: &mut Services<'_>) -> bool {
    if script::resume_wait(w, s).is_none() {
        return false;
    }
    pickups::ask_about_paper_map(w, s, SEWER_PAPER, SEWER_MAP_MESSAGE);
    true
}

/// The sewer map by the way ("There is a Sewer map... Take it?").
fn take_sewer_map(w: &mut World, s: &mut Services<'_>) {
    if pickups::take_paper_map(w, s, SEWER_PAPER, SEWER_MAP_TAKEN, SEWER_MAP_MESSAGE) && script::begin_wait(w, s, 0) {
        pickups::ask_about_paper_map(w, s, SEWER_PAPER, SEWER_MAP_MESSAGE);
    }
}

// ---- Events ---------------------------------------------------------------------------------------------------------

/// Harry climbing down the ladder: once he stops he is put on it (facing south) with the flashlight on and the camera
/// below, climbing down 0.4 m a second while the screen fades in; after 3.8 s (or a skip) the screen fades out as he goes
/// on down. Then he is free, the climb is done and the game saves itself.
fn climb_down_ladder(w: &mut World, s: &mut Services<'_>) {
    if step(w) == 3 && script::skip_pressed(w) {
        script::set_step(w, 4);
    }
    fn climb(w: &mut World) {
        let by = maths::mul_fixed(w.clock.delta_time, q12(0.4));
        w.harry.position[1] = w.harry.position[1].wrapping_add(by);
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                crate::fade::fade_in_default_speed(w);
                script::next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 | 3 => {
            if s0 == 2 {
                w.harry.position = [q12(-20.0486), q12(-4.07), q12(24.7134)];
                w.harry.rotation[1] = deg(180.0);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                events::move_camera(w, None, q12(-19.66), q12(0.17), q12(26.3), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-20.49), q12(-3.23), q12(24.37), 0, 0, 0, 0, true);
                events::animate(w, AnimCommand::SetState, Walker::Harry, 88, false);
                events::screen_fade(w, FADE_START, false, FADE_BLACK, q12(1.5), false);
                script::next_step(w);
            }
            climb(w);
            events::wait(w, q12(3.8), false);
        }
        4 => {
            events::screen_fade(w, FADE_AUTO, true, FADE_BLACK, q12(1.5), false);
            climb(w);
        }
        _ => {
            script::back_to_play(w, s, 1);
            set_flag(w, CLIMBED_DOWN);
            saves::autosave(w);
        }
    }
}

/// Harry climbing out at the far end: once he stops the screen fades out (climbing out begun); he is put on the ladder
/// (facing east) with the flashlight on and the camera below, climbing up 0.415 m a second while the screen fades in;
/// after 5 s (or a skip) the screen fades out as he goes on up (0.41 m a second). Then he is free and out.
fn climb_out(w: &mut World, s: &mut Services<'_>) {
    if step(w) == 4 && script::skip_pressed(w) {
        script::set_step(w, 5);
    }
    fn climb(w: &mut World, speed: i32) {
        let by = maths::mul_fixed(w.clock.delta_time, speed);
        w.harry.position[1] = w.harry.position[1].wrapping_sub(by);
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                events::screen_fade(w, FADE_START, true, FADE_BLACK, 0, false);
                set_flag(w, CLIMBING_OUT);
                script::next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => events::screen_fade(w, FADE_WAIT, true, FADE_BLACK, 0, false),
        3 | 4 => {
            if s0 == 3 {
                w.harry.position = [q12(89.9092), q12(-0.0733), q12(18.8875)];
                w.harry.rotation[1] = deg(90.0);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                events::move_camera(w, None, q12(88.92), q12(-1.64), q12(20.16), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(90.98), q12(-4.45), q12(18.2), 0, 0, 0, 0, true);
                events::animate(w, AnimCommand::SetState, Walker::Harry, 87, false);
                events::screen_fade(w, FADE_START, false, FADE_BLACK, q12(1.5), false);
                script::next_step(w);
            }
            climb(w, q12(0.415));
            events::wait(w, q12(5.0), false);
        }
        5 => {
            events::screen_fade(w, FADE_AUTO, true, FADE_BLACK, q12(1.5), false);
            climb(w, q12(0.41));
        }
        _ => {
            script::back_to_play(w, s, 1);
            set_flag(w, CLIMBED_OUT);
        }
    }
}

// ---- World objects --------------------------------------------------------------------------------------------------

/// The place's objects named; on easy, three enemy places.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let floor_models = FLOOR_NAMES.map(|name| map::set_model_name(w, name));
    let body_model = map::set_model_name(w, BODY_NAME);
    let sewer_map_model = map::set_model_name(w, SEWER_MAP_NAME);
    let common_models = COMMON_MODELS.map(|name| map::set_model_name(w, name));
    let state = st(w);
    state.floor_models = floor_models;
    state.body_model = body_model;
    state.sewer_map_model = sewer_map_model;
    state.common_models = common_models;
    state.sway = 0;
    state.rise = 0;
    state.sway_speed = 0;
    state.rise_speed = 0;
    if w.save.difficulty == -1 {
        w.chars.limit = 3;
    }
}

/// One step of a random walk: the value one up (`speed` over 0) or down, more likely the faster.
fn step_toward(value: &mut i16, speed: i8, roll: i32, base: i32) {
    let old = *value;
    let new = if roll < (i32::from(speed).abs() << 6) + base {
        if speed <= 0 { old.wrapping_sub(1) } else { old.wrapping_add(1) }
    } else {
        old
    };
    *value = new;
}

/// The body hanging from the ceiling: its sway turns back past a random 32-63 (or at random, to a random speed), its
/// rise falls back past a random 16-47 plus half the sway; each moves a unit a frame now and then, the rise not below 0;
/// it hangs turned by its sway, raised by its rise.
fn sway_body(w: &mut World) {
    let roll = (w.random.next_15_bits() & 0x1F) + 0x20;
    let (speed, sway) = (st(w).sway_speed, i32::from(st(w).sway));
    if speed > 0 && sway > 0 && roll < sway {
        let draw = w.random.next_15_bits() & 1;
        st(w).sway_speed = (-draw - 1) as i8;
    } else if speed < 0 && sway < 0 && roll < -sway {
        let draw = w.random.next_15_bits() & 1;
        st(w).sway_speed = (draw + 1) as i8;
    } else if st(w).sway_speed == 0 || w.random.next_15_bits() & 0x1F == 0 {
        let draw = w.random.next_15_bits() % 5;
        st(w).sway_speed = (draw - 2) as i8;
    }
    let roll = w.random.next_15_bits() & 0xFF;
    {
        let state = st(w);
        let speed = state.sway_speed;
        step_toward(&mut state.sway, speed, roll, 0x40);
    }
    let turn = (i32::from(st(w).sway) + 0x800) as i16;

    let roll = (w.random.next_15_bits() & 0x1F) + 0x10;
    let (rise, half_sway) = (i32::from(st(w).rise), i32::from(st(w).sway) >> 1);
    if st(w).rise_speed > 0 && roll < rise + half_sway.abs() {
        let draw = w.random.next_15_bits() & 1;
        st(w).rise_speed = (-draw - 1) as i8;
    } else if st(w).rise_speed == 0 || w.random.next_15_bits() & 0x3F == 0 {
        let draw = w.random.next_15_bits() % 5;
        st(w).rise_speed = (draw - 2) as i8;
    }
    let roll = w.random.next_15_bits() & 0xFF;
    {
        let state = st(w);
        let speed = state.rise_speed;
        step_toward(&mut state.rise, speed, roll, 0x60);
        state.rise = state.rise.max(0);
    }
    let z = i32::from(st(w).rise).wrapping_add(q12(19.7));
    let model = st(w).body_model;
    map::add_object(w, model, [BODY_AT[0], BODY_AT[1], z], [0, turn, 0]);
}

/// Whether Harry stands in the chunks given for x and z (each the game's four numbers).
fn in_chunks(w: &World, x: (i32, i32, i32, i32), z: (i32, i32, i32, i32)) -> bool {
    let [hx, _, hz] = w.harry.position;
    objects::in_chunk(hx, x.0, x.1, x.2, x.3) && objects::in_chunk(hz, z.0, z.1, z.2, z.3)
}

/// Each frame: the game saves once past the ladder's foot. West of x 0, the floor (fallen or not, with its collision):
/// the first frame there after it fell, its sound and the enemies on it gone for good. Around the body, it sways; by the
/// sewer map, the map until taken. Past x 48, once the room ahead is out of sight, the enemies behind leave and two
/// Hanged Scratchers drop in with a cry. Then the pick-ups not taken.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    if !flag(w, SAVED_BELOW) && flag(w, PAST_LADDER_FOOT) {
        set_flag(w, SAVED_BELOW);
        saves::autosave(w);
    }
    w.map.physics.clear_flag_bits(0xFFFF);
    if w.harry.position[0] <= 0 {
        if !flag(w, FLOOR_FALL_HEARD) && flag(w, FLOOR_FELL) {
            requests::play_at(w, s, FLOOR_SOUND, FLOOR_AT, 128, 0);
            set_flag(w, FLOOR_FALL_HEARD);
            for who in 0..w.chars.list.len() {
                let c = &w.chars.list[who];
                if c.kind != chars::NONE && c.position[2] < q12(36.5) {
                    w.chars.list[who].kind = chars::NONE;
                    chars::mark_enemy_killed(w, who);
                }
            }
        }
        let fallen = flag(w, FLOOR_FELL);
        w.map.physics.set_flag_bits(if fallen { FALLEN_FLOOR_TRIGGERS } else { FLAG_OBJECTS });
    }
    // The floor drawn west of x 0, and from 40 m east of it too while the ground under it is drawn (decision FARTHER);
    // its collision and its fall only west of x 0.
    if objects::drawn_from(w, FLOOR_AT, |x, _| x <= 0) {
        let fallen = flag(w, FLOOR_FELL);
        let model = st(w).floor_models[usize::from(fallen)];
        map::add_object(w, model, FLOOR_AT, [0, 0, 0]);
    }
    if in_chunks(w, (1, 2, -1, 2), (0, 0, -1, 1)) {
        sway_body(w);
    }
    if objects::drawn_from(w, SEWER_MAP_AT, objects::in_chunks_at((1, -1, 0, 0), (0, 0, -1, 1))) && !flag(w, SEWER_MAP_TAKEN) {
        let model = st(w).sewer_map_model;
        map::add_object(w, model, SEWER_MAP_AT, [0, 0, 0]);
    }
    if !flag(w, SCRATCHERS_IN) && w.harry.position[0] > q12(48.0) && !box_on_screen(&w.view, 40, 44, -2, 0, 18, 22) {
        set_flag(w, SCRATCHERS_IN);
        for who in 0..w.chars.list.len() {
            let c = &w.chars.list[who];
            if c.position[0] < q12(32.0) && c.kind != chars::NONE {
                chars::despawn(w, who);
            }
        }
        chars::spawn(w, HANGED_SCRATCHER, 9, q12(42.2), q12(20.9), deg(90.0), 6);
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 9, SCRATCHER_SPAWN_FLAGS);
        chars::spawn(w, HANGED_SCRATCHER, 10, q12(41.1), q12(19.0), deg(90.0), 6);
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 10, SCRATCHER_SPAWN_FLAGS);
        requests::play_at(w, s, CRY_SOUND, CRY_AT, 0xFF, ANY_DISTANCE);
    }
    let common = st(w).common_models;
    objects::show_pickups(w, &common, &GROUND_PICKUPS);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn sewer() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The hanging body's walk: the rise never goes below 0, the model stays on the body's place.
    #[test]
    fn the_body_sways() {
        let mut w = sewer();
        for _ in 0..2000 {
            sway_body(&mut w);
            assert!(st(&mut w).rise >= 0);
        }
    }

    /// One more place's kinds as the game's table names them.
    #[test]
    fn the_kinds() {
        assert!(matches!(PLACE.characters[3], (10, Update::HangedScratcher)));
    }
}
