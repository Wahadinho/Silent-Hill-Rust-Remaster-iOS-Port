// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map4_s02's own code: Central Silent Hill's streets in the other world. Its objects: the KIDN04 model by
//! (-119.8, 5.0, 107.9) m, solid while drawn; sixteen fans in four rows turning, their hum louder the nearer Harry is to the
//! two rows' ends and panned to where they are.
//!
//! Facts: Version 2's maps/map4_s02.rs and Version 1's. Events: 0 a jammed door, 1 a locked door, 2 none.

use engine::Services;

use crate::chars;
use crate::effects::snow_maps::SnowMap;
use crate::maps::doors;
use crate::maps::objects;
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{clear_flag, deg, flag, q12};
use crate::maps::MapState;
use crate::maths::{self, Vector};
use crate::sound::requests;
use crate::{World, map};

/// The alternative objects' collision on in chunk (-3, -2): story flag 346, set elsewhere, cleared once Harry is south of z -68 m.
const ALT_COLLISION: i32 = 346;
/// The fans' hum.
const FAN_HUM: i32 = 1542;

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    kidn04_model: usize,
    fan_model: usize,
    /// The fans' turning angles.
    fan_angles: [u16; 16],
    hum_on: bool,
}

pub const NAME: &str = "map4_s02";

pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    snow_and_rain: None::<SnowMap>,
    event: Some(event),
    characters: CHARACTERS,
    ..NONE
};

const CHARACTERS: &[(i32, chars::Update)] = &[
    (2, chars::Update::AirScreamer),
    (3, chars::Update::AirScreamer),
    (4, chars::Update::Groaner),
    (5, chars::Update::Groaner),
    (12, chars::Update::Romper),
];

fn start_map_state() -> MapState {
    MapState::Map4S02(Box::default())
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map4S02(_)) {
        w.maps = MapState::Map4S02(Box::default());
    }
    match &mut w.maps {
        MapState::Map4S02(state) => state,
        _ => unreachable!(),
    }
}

/// The place's event function `index` (its place in the file's list).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        _ => {}
    }
}

/// The map's objects: the hum off; KIDN04; the fans' model; the enemies' limit by difficulty.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let kidn04 = map::set_model_name(w, "KIDN04_H");
    let fan = map::set_model_name(w, "FAN0_HID");
    let state = st(w);
    state.hum_on = false;
    state.kidn04_model = kidn04;
    state.fan_model = fan;
    let limit = match w.save.difficulty {
        -1 => 3,
        0 => 4,
        _ => 5,
    };
    w.chars.limit = limit;
}

/// Each frame: every trigger cleared; KIDN04 drawn and solid in chunks (-3, 3) and (-4, 3); in chunk (-3, -2) the alternative
/// objects' collision while flag 346 is set (cleared once Harry is south of z -68 m), else the objects'; the sixteen fans
/// turning, drawn in chunk (2, 1), their stereo balances added up; the hum by the nearer row's end, started when heard.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    w.map.physics.clear_flag_bits(0xFFFF);
    let [x, _, z] = w.harry.position;
    // KIDN04 drawn from the chunks beside its own too while the ground under it is drawn (decision FARTHER); solid
    // only in its own.
    let kidn04_gate = |x, z| (crate::maps::harry_in_chunk(x, -3) || crate::maps::harry_in_chunk(x, -4)) && crate::maps::harry_in_chunk(z, 3);
    let kidn04_at = [-0x7_7CD4, q12(5.0), 0x6_BDC6];
    if objects::drawn_from(w, kidn04_at, kidn04_gate) {
        let kidn04 = st(w).kidn04_model;
        map::add_object(w, kidn04, kidn04_at, [0, 0, 0]);
    }
    if kidn04_gate(x, z) {
        w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
    }
    if crate::maps::harry_in_chunk(x, -3) && crate::maps::harry_in_chunk(z, -2) {
        if flag(w, ALT_COLLISION) {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS_ALT);
            if z < q12(-68.0) {
                clear_flag(w, ALT_COLLISION);
            }
        } else {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
        }
    }
    let mut balance: i32 = 0;
    let turn = maths::mul_fixed(w.clock.delta_time, deg(90.0) as i32);
    let fan = st(w).fan_model;
    let mut place: Vector = [0; 3];
    let mut rotation: [i16; 3] = [0; 3];
    let in_cell = |x, z| crate::maps::harry_in_chunk(x, 2) && objects::in_chunk(z, 0, 0, -1, 1);
    for i in 0..16usize {
        match i {
            0 => place = [q12(53.211), q12(-2.375), q12(32.5)],
            4 => place = [q12(56.575), q12(-2.875), q12(27.5)],
            7 => place = [q12(65.45), q12(-2.875), q12(27.5)],
            11 => place = [q12(68.8), q12(-2.375), q12(32.5)],
            _ => {}
        }
        if i == 0 {
            rotation = [0, 0, 0];
        } else if i == 7 {
            rotation[1] = deg(180.0);
        }
        let angle = &mut st(w).fan_angles[i];
        *angle = if i < 7 { angle.wrapping_sub(turn as u16) } else { angle.wrapping_add(turn as u16) };
        rotation[0] = *angle as i16;
        if objects::drawn_from(w, place, in_cell) {
            map::add_object(w, fan, place, rotation);
        }
        balance = balance.wrapping_add(requests::stereo_balance(w, place));
        place[2] = place[2].wrapping_sub(q12(5.0));
    }
    let near = |v: i32, centre: i32, within: i32| {
        let d = v.wrapping_sub(centre);
        if d >= 0 { d < within } else { centre.wrapping_sub(v) < within }
    };
    let loudness = if near(x, q12(61.0), q12(4.0)) && near(z, q12(22.5), q12(5.0)) {
        256
    } else {
        let to_north = crate::maps::distance_q6(x.wrapping_sub(q12(61.0)), z.wrapping_sub(q12(27.5)));
        let to_south = crate::maps::distance_q6(x.wrapping_sub(q12(61.0)), z.wrapping_sub(q12(17.5)));
        let nearest = to_north.min(to_south);
        if nearest <= q12(32.0) { 256 - (nearest >> 9) } else { 0 }
    };
    if loudness != 0 {
        if !st(w).hum_on {
            requests::request(w, s, FAN_HUM);
            st(w).hum_on = true;
        }
        requests::update_playing(w, s, FAN_HUM as u16, (balance >> 4) as i8, (-loudness) as u8, 0);
    } else if st(w).hum_on {
        requests::stop(w, s, FAN_HUM);
        st(w).hum_on = false;
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn street_world() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The enemies' limit by difficulty.
    #[test]
    fn limit_by_difficulty() {
        with_services(Path::new("/nonexistent"), |s| {
            for (difficulty, limit) in [(-1, 3), (0, 4), (1, 5)] {
                let mut w = street_world();
                w.save.difficulty = difficulty;
                init_world_objects(&mut w, s);
                assert_eq!(w.chars.limit, limit);
            }
        });
    }

    /// The fans turn a quarter turn a second each way, the first seven backwards.
    #[test]
    fn fans_turn() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = street_world();
            w.clock.delta_time = 136;
            update_world_objects(&mut w, s);
            let state = st(&mut w);
            assert_eq!(state.fan_angles[0], state.fan_angles[10].wrapping_neg());
            assert_ne!(state.fan_angles[0], 0);
        });
    }
}
