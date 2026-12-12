// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The park's objects: the merry-go-round turning with its horses, fence and centre, the Ferris wheel with its gondolas
//! swinging, the swing ride, the sounds of the park and the save on arrival.

use engine::Services;

use super::fight::{CENTRE_X, CENTRE_Z, MOTOR, fight_camera};
use super::glow;
use super::*;
use crate::map::{add_object, add_one_of, set_model_name};
use crate::maps::{box_in_picture, box_on_screen};
use crate::sound::requests;
use crate::physics::FLAG_OBJECTS;

/// The merry-go-round's ten horses' places from its centre and which way each faces (the file's tables).
const HORSE_X: [i32; 10] = [16384, 26624, 10240, -16384, -26624, -10240, 3276, 12288, -3276, -12288];
const HORSE_Z: [i32; 10] = [21299, -3481, -24780, -21299, 3481, 24780, 12492, -3276, -12492, 3276];
const HORSE_HEADINGS: [i16; 10] = [427, 1109, 1792, 2475, 3157, 3840, 171, 1195, 2219, 3243];

/// The park's two sound loops, and where they play.
const PARK_LOOP: i32 = 1616;
const SECOND_LOOP: i32 = 1615;
const LOOP_PLACE: Vector = [35635, -10240, -114688];
const SECOND_LOOP_PLACE: Vector = [-65536, -6144, -262144];

/// The map's models, by name, in the file's order: two horses; the hut, its frame, the fence's gate; a fence post; a pole;
/// its centre's two parts; the chair; the Ferris wheel's three parts at the back, its two gondolas, a seat of the swing ride.
const NAMES: [&str; 16] = [
    "UMA1_HID", "UMA2_HID", "MGR_KOYA", "MGR_STR_", "SAKU2_BA", "SAK_POL_", "ROT_POL2", "MGR_DRL_", "DRL2_ILI", "CHAIR_HI",
    "FW1_BACK", "FW2_BACK", "FW3WIR_H", "FWBOX1_B", "FWBOX2_B", "WHEEL_BA",
];
/// The save point's notepad in the park (the game's common object 1, its save point), where and how it is turned.
const SAVE_POINT: &str = "PAD_NEAR";
const SAVE_POINT_AT: (Vector, [i16; 3]) = ([q12(-13.6), q12(-1.0), q12(-28.3)], [0, deg(-165.0), 0]);

/// A map chunk's side (40 m).
const CHUNK: i32 = q12(40.0);

/// The map's objects: the sound loops off and centred, the merry-go-round still with its chair, the models named, the glow
/// and the gathering light reset; the place's three characters.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let models = NAMES.map(|name| set_model_name(w, name));
    let save_point = set_model_name(w, SAVE_POINT);
    let state = st(w);
    state.loop_balance = 0;
    state.loop_loudness = 0;
    state.loops_playing = false;
    state.loop_mode = 0;
    state.drift = 0;
    state.chair_gone = false;
    state.turn = 0;
    state.horses = [models[0], models[1]];
    state.hut = [models[2], models[3], models[4]];
    state.fence_post = models[5];
    state.rotating_pole = models[6];
    state.hub = [models[7], models[8]];
    state.chair = models[9];
    state.wheel_back = [models[10], models[11], models[12]];
    state.gondolas = [models[13], models[14]];
    state.wheel = models[15];
    state.save_point = save_point;
    state.glow = Glow::start();
    w.chars.limit = 3;
}

/// Each frame: the game saves on arrival. On the merry-go-round's chunk: the merry-go-round, its objects collide once the
/// fight began, the fight's camera unless an event runs, the park's loops stopped. Elsewhere: the save point's notepad on its chunk; the
/// Ferris wheel turning while near it and in sight, until 452; else, until Alessa is seen, the swing ride near (-16, -64) in
/// sight; the Flauros lying once fallen; the park's two loops started and kept up. Then the triggers and the glow.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    let mut triggers = 0;
    if !flag(w, SAVED_ON_ARRIVAL) {
        set_flag(w, SAVED_ON_ARRIVAL);
        crate::saves::autosave(w);
    }
    let [x, _, z] = w.harry.position;
    let column = x / CHUNK + if x > 0 { 17 } else { 15 };
    let row = z / CHUNK + if z > 0 { 17 } else { 15 };
    let cell = column + (row << 8);
    if cell == 17 + (19 << 8) {
        run_merry_go_round(w, s);
        if flag(w, FIGHT_BEGAN) {
            triggers = FLAG_OBJECTS;
            if w.states.play_state != PlayState::EventCall {
                fight_camera(w, false);
            }
        }
        if st(w).loops_playing {
            requests::stop(w, s, PARK_LOOP);
            requests::stop(w, s, SECOND_LOOP);
            st(w).loops_playing = false;
        }
    } else {
        // The save point drawn from its cell, and from the cells beside too while the ground under it is drawn
        // (decision FARTHER).
        if crate::maps::objects::drawn_from(w, SAVE_POINT_AT.0, crate::maps::objects::in_cells(&[15 + (15 << 8)])) {
            let (at, turn) = SAVE_POINT_AT;
            let model = st(w).save_point;
            add_object(w, model, at, turn);
        }
        let [hx, _, hz] = w.harry.position;
        // The Ferris wheel turns, and takes the game's random numbers for its gondolas' swings, only while on the game's
        // own screen (the game's rule: with Widescreen on the game must play as with it off); in the picture's sides
        // alone it is drawn as it stands. The swing ride (its turn read by nothing else, no random number) turns while
        // in the picture; with Widescreen off both tests are the game's, the swing ride only when the wheel does not run.
        let wheel_near = !flag(w, FLAG_452) && near(hx, q12(8.0), q12(20.0)) && near(hz, q12(-28.0), q12(22.0));
        if wheel_near && box_on_screen(&w.view, q12(7.0), q12(11.0), q12(-14.0), 0, q12(-36.0), q12(-20.0)) {
            run_ferris_wheel(w);
        } else {
            if wheel_near && box_in_picture(w, q12(7.0), q12(11.0), q12(-14.0), 0, q12(-36.0), q12(-20.0)) {
                draw_ferris_wheel(w);
            }
            if !flag(w, ALESSA_SEEN)
                && near(hx, q12(-16.0), q12(20.0))
                && near(hz, q12(-64.0), q12(20.0))
                && box_in_picture(w, q12(-22.0), q12(-9.0), q12(-8.0), 0, q12(-69.0), q12(-58.0))
            {
                run_swing_ride(w);
            }
        }
        if flag(w, FLAUROS_LYING) {
            let state = st(w);
            let (model, at, angles) = (state.flauros_model, state.flauros_at, state.flauros_angles);
            if let Some(model) = model {
                add_object(w, model, at, angles);
            }
        }
        if !st(w).loops_playing {
            requests::request(w, s, PARK_LOOP);
            requests::request(w, s, SECOND_LOOP);
            st(w).loops_playing = true;
        }
        let (loudness, mode) = (st(w).loop_loudness as i32, st(w).loop_mode as i32);
        update_loop(w, s, PARK_LOOP, LOOP_PLACE, loudness, q12(32.0), mode);
        requests::update_with_falloff(w, s, SECOND_LOOP, SECOND_LOOP_PLACE, 128, q12(32.0), 0);
    }
    w.map.physics.clear_flag_bits(0xFFFF);
    w.map.physics.set_flag_bits(triggers);
    glow::update_glow(w, s);
}

/// The merry-go-round, until the fight began and while it is on: it turns by its speed and its slow turn. While Monster Cybil
/// is in control state 1 it spins up (to -455) while she lives, the motor starting, and down when she is dead; else it spins
/// up (to -227) while she turns it (her action 12) and down otherwise, Harry's feet hurt when it starts or stops under him
/// running (his speed over 3), the motor and flag 455 following. The motor's sound by the speed. Each object drawn when in
/// sight: the ten horses bobbing, the height of the one Monster Cybil rides kept; the hut and the frame turning; the fence
/// (eight parts, the gate first); the centre's two parts; the chair until gone.
fn run_merry_go_round(w: &mut World, s: &mut Services<'_>) {
    if flag(w, FIGHT_BEGAN) && !flag(w, FIGHT_ON) {
        return;
    }
    let dt = w.clock.delta_time;
    let state = st(w);
    let was = state.turn_speed;
    state.turn = state.turn.wrapping_add(maths::mul_fixed(dt, state.turn_speed) as i16);
    state.turn = (maths::mul_fixed(dt, state.drift as i32).wrapping_add(state.turn as i32) & 0xFFF) as i16;
    let cybil_control = w.chars.list.first().map_or(0, |c| c.npc.control_state);
    let cybil_health = w.chars.list.first().map_or(0, |c| c.health);
    if cybil_control == 1 {
        if st(w).turn_speed == 0 && cybil_health > 0 {
            requests::request(w, s, MOTOR);
        }
        let step = if cybil_health > 0 { -50 } else { 50 };
        let state = st(w);
        state.turn_speed = state.turn_speed.wrapping_add(step).clamp(-455, 0);
    } else {
        if chars::monster_cybil::lower_action(w, 0) == 12 {
            let state = st(w);
            state.turn_speed = state.turn_speed.wrapping_sub(50);
            if was == 0 && state.turn_speed < 0 {
                feet_hurt_if_running(w, s);
                requests::request(w, s, MOTOR);
                set_flag(w, MERRY_GO_ROUND_TURNING);
            }
        } else {
            let state = st(w);
            state.turn_speed = state.turn_speed.wrapping_add(50);
            if was < 0 && state.turn_speed >= 0 {
                feet_hurt_if_running(w, s);
                requests::stop(w, s, MOTOR);
                clear_flag(w, MERRY_GO_ROUND_TURNING);
            }
        }
        let state = st(w);
        state.turn_speed = state.turn_speed.clamp(-227, 0);
    }
    let speed = st(w).turn_speed;
    if speed != 0 {
        let level = speed.abs() >> 2;
        requests::update_with_falloff(w, s, MOTOR, [q12(20.0), q12(1.0), q12(100.0)], level, q12(16.0), level as i8);
    }
    let turn = st(w).turn as i32;
    let data = std::sync::Arc::clone(&w.data);
    let sin = |a: i32| maths::sin(&data, a);
    let cos = |a: i32| maths::cos(&data, a);

    let horses = st(w).horses;
    for i in 0..10 {
        let (x, z) = (HORSE_X[i].wrapping_add(CENTRE_X), HORSE_Z[i].wrapping_add(CENTRE_Z));
        // (Drawn while in the picture, its sides too with Widescreen; the ridden horse's height, a rule of Monster
        // Cybil's, still only while on the game's screen.)
        if box_in_picture(w, x - q12(1.0), x + q12(1.0), q12(-2.0), 0, z - q12(1.0), z + q12(1.0)) {
            let on_screen = box_on_screen(&w.view, x - q12(1.0), x + q12(1.0), q12(-2.0), 0, z - q12(1.0), z + q12(1.0));
            let n = i as i32;
            let (bob, model) = if i < 6 {
                (sin(turn * 4 + q12(1.0) * n / 3), 1)
            } else {
                (sin(turn * 4 + q12(1.0) * n / 2 + q12(0.5)), 0)
            };
            let y = (q12(-1.0) - bob) / 5;
            add_one_of(w, horses[model], i, [x, y, z], [0, HORSE_HEADINGS[i], 0]);
            if on_screen && w.chars.list.first().is_some_and(|c| c.kind == MONSTER_CYBIL) && n == chars::monster_cybil::ridden_horse(w, 0) {
                chars::monster_cybil::set_horse_height(w, 0, y);
            }
        }
    }

    let (hut, hub, fence_post, chair, chair_gone) = {
        let state = st(w);
        (state.hut, state.hub, state.fence_post, state.chair, state.chair_gone)
    };
    let centre: Vector = [CENTRE_X, q12(1.0), CENTRE_Z];
    let hut_x = (sin(turn + deg(180.0) as i32).wrapping_mul(q12(8.0)) >> 12).wrapping_add(centre[0]);
    let hut_z = (cos(turn + deg(180.0) as i32).wrapping_mul(q12(8.0)) >> 12).wrapping_add(centre[2]);
    if box_in_picture(w, hut_x - q12(4.5), hut_x + q12(4.5), q12(-2.0), 0, hut_z - q12(4.5), hut_z + q12(4.5)) {
        add_object(w, hut[0], centre, [0, turn as i16, 0]);
        add_object(w, hut[1], centre, [0, (turn as i16).wrapping_add(deg(11.25)), 0]);
    }

    // The fence: eight corners 7.5 m out, each part drawn when the box over its two ends (0.2 m wider) is in sight.
    let mut heading = (turn + deg(90.0) as i32) as i16;
    let mut y = q12(-0.3);
    let (mut xs, mut zs) = ([0i32; 8], [0i32; 8]);
    let mut angle = deg(90.0) as i32;
    for i in 0..8 {
        xs[i] = (sin(heading as i32 + angle).wrapping_mul(q12(7.5)) >> 12).wrapping_add(centre[0]);
        zs[i] = (cos(heading as i32 + angle).wrapping_mul(q12(7.5)) >> 12).wrapping_add(centre[2]);
        angle += deg(45.0) as i32;
    }
    for i in 0..8 {
        let (x0, x1, z0, z1) = (xs[i], xs[(i + 1) & 7], zs[i], zs[(i + 1) & 7]);
        if box_in_picture(w, x0.min(x1) - q12(0.2), x0.max(x1) + q12(0.2), q12(-2.0), 0, z0.min(z1) - q12(0.2), z0.max(z1) + q12(0.2)) {
            add_one_of(w, if i != 0 { fence_post } else { hut[2] }, i, [centre[0], y, centre[2]], [0, heading, 0]);
        }
        y = 0;
        heading = heading.wrapping_add(deg(45.0));
    }

    // The centre: four corners 0.8 m out, both parts drawn for each side in sight (0.4 m wider).
    let mut heading = turn as i16;
    let mut angle = deg(90.0) as i32;
    for i in 0..4 {
        xs[i] = (sin(heading as i32 + angle).wrapping_mul(q12(0.8)) >> 12).wrapping_add(centre[0]);
        zs[i] = (cos(heading as i32 + angle).wrapping_mul(q12(0.8)) >> 12).wrapping_add(centre[2]);
        angle += deg(90.0) as i32;
    }
    for i in 0..4 {
        let (x0, x1, z0, z1) = (xs[i], xs[(i + 1) & 3], zs[i], zs[(i + 1) & 3]);
        if box_in_picture(w, x0.min(x1) - q12(0.4), x0.max(x1) + q12(0.4), q12(-2.0), 0, z0.min(z1) - q12(0.4), z0.max(z1) + q12(0.4)) {
            add_one_of(w, hub[0], i, [CENTRE_X, 0, CENTRE_Z], [0, heading, 0]);
            add_one_of(w, hub[1], i, [CENTRE_X, 0, CENTRE_Z], [0, heading, 0]);
        }
        heading = heading.wrapping_add(deg(90.0));
    }

    if !chair_gone {
        add_object(w, chair, [q12(22.8), 0, q12(96.6)], [0, 0xFE1F_u16 as i16, 0]);
    }
}

/// Harry's feet hurt if he runs as the merry-go-round starts or stops (the game's own move speed over 3).
fn feet_hurt_if_running(w: &mut World, s: &mut Services<'_>) {
    if w.harry.speed as i32 > q12(3.0) {
        const FEET_HURT_FRONT: i32 = 27;
        const FEET_HURT_SOUND: i32 = 1317;
        let at = w.harry.position;
        requests::play_at(w, s, FEET_HURT_SOUND, at, 32, 0);
        harry::set_state(&mut w.harry, FEET_HURT_FRONT);
    }
}

/// The Ferris wheel turning (45.511 degrees a second): every 307.2 degrees a step, the gondolas' swings passed on to the next
/// and the first still. A still gondola swings out after a random while; a swinging one swings back (accelerating up to
/// 34.13 degrees a second), bouncing at half speed, still once slow. Drawn: the back of the wheel at five spokes, and the
/// gondolas in sight on them (the two models in turn), tilted by their swing.
fn run_ferris_wheel(w: &mut World) {
    let dt = w.clock.delta_time;
    let time = maths::mul_fixed(dt, q12(45.511));
    let state = st(w);
    state.wheel_turn = state.wheel_turn.wrapping_add(time as u32);
    if state.wheel_turn > q12(307.2) as u32 {
        state.wheel_turn = state.wheel_turn.wrapping_sub(q12(307.2) as u32);
        state.wheel_steps = state.wheel_steps.wrapping_add(1);
        for i in (1..4).rev() {
            state.swings[i] = state.swings[i - 1];
            state.swing_speeds[i] = state.swing_speeds[i - 1];
        }
        state.swing_speeds[0] = 0;
        state.swings[0] = 0;
    }
    for i in 0..4 {
        let (swing, speed) = (st(w).swings[i], st(w).swing_speeds[i]);
        let (mut swing, mut speed) = (swing, speed);
        if speed == 0 {
            swing = swing.wrapping_add(time);
            if swing > q12(45.511) {
                let random = w.random.next_15_bits();
                if random % q12(45.511) + q12(45.511) < swing {
                    speed = speed.wrapping_sub(1);
                }
            }
        } else if swing > 0 {
            speed = speed.wrapping_add(maths::mul_fixed(dt, q12(-68.2667)));
            speed = speed.max(q12(-34.1334));
            swing = swing.wrapping_add(maths::mul_fixed(dt, speed));
            if swing < 0 {
                if speed > q12(-22.7554) {
                    speed = 0;
                    swing = 0;
                } else {
                    speed >>= 1;
                }
            }
        } else {
            speed = speed.wrapping_add(maths::mul_fixed(dt, q12(68.2667)));
            speed = speed.min(q12(34.1334));
            swing = swing.wrapping_add(maths::mul_fixed(dt, speed));
            if swing > 0 {
                if speed < q12(22.7554) {
                    speed = 0;
                    swing = 0;
                } else {
                    speed >>= 1;
                }
            }
        }
        let state = st(w);
        state.swings[i] = swing;
        state.swing_speeds[i] = speed;
    }
    draw_ferris_wheel(w);
}

/// The Ferris wheel drawn as it stands: its five spokes in sight and their gondolas (`run_ferris_wheel` turns it first).
fn draw_ferris_wheel(w: &mut World) {
    let state = st(w);
    let (wheel_turn, steps, swings, wheel_back, gondolas) = (state.wheel_turn, state.wheel_steps, state.swings, state.wheel_back, state.gondolas);
    let data = std::sync::Arc::clone(&w.data);
    let sin = |a: i32| maths::sin(&data, a);
    let cos = |a: i32| maths::cos(&data, a);
    let mut offset = q12(-65.0);
    for i in 0..5 {
        let angle = ((wheel_turn >> 12) as i32).wrapping_add(offset / 360) as i16;
        let spoke: Vector = [q12(8.7), (cos(angle as i32).wrapping_mul(q12(10.0)) >> 12).wrapping_sub(q12(13.8)), (sin(angle as i32).wrapping_mul(q12(10.0)) >> 12).wrapping_sub(q12(28.0))];
        // Which spoke and gondola of the wheel: the wheel steps back a spoke as its steps count on (each gondola's
        // swing passed to the next place), so the one at place i is number i less the steps.
        let which = (i as u8).wrapping_sub(steps) as usize;
        for part in wheel_back {
            add_one_of(w, part, which, spoke, [angle, 0, 0]);
        }
        let gondola: Vector = [q12(8.7), (cos(angle as i32).wrapping_mul(q12(11.25)) >> 12).wrapping_sub(q12(13.8)), (sin(angle as i32).wrapping_mul(q12(11.25)) >> 12).wrapping_sub(q12(28.0))];
        // The fifth gondola has no swing of its own: it hangs still (the original read past the array here).
        let tilt = swings.get(i as usize).map_or(0, |swing| (swing >> 12) as i16);
        let [x, y, z] = gondola;
        if box_in_picture(w, x - q12(1.0), x + q12(1.0), y + q12(-0.2), y + q12(2.0), z - q12(1.0), z + q12(1.0)) {
            add_one_of(w, gondolas[((steps as i32 + i) & 1) as usize], which, gondola, [tilt, 0, 0]);
        }
        offset += q12(27.0);
    }
}

/// The swing ride at the park's end turning (99 degrees a second): 12 seats a twelfth of a turn apart on 4 m arms around
/// (-16, -64), 1.5 m up, each arm rising and falling up to 12 degrees on its own phase.
fn run_swing_ride(w: &mut World) {
    let dt = w.clock.delta_time;
    let state = st(w);
    state.ride_sway = state.ride_sway.wrapping_add(maths::mul_fixed(dt, q12(0.197) + 1) as i16);
    state.ride_turn = state.ride_turn.wrapping_add(maths::mul_fixed(dt, q12(0.275)) as i16);
    let (sway, ride_turn, wheel) = (state.ride_sway as i32, state.ride_turn as i32, state.wheel);
    let data = std::sync::Arc::clone(&w.data);
    let sin = |a: i32| maths::sin(&data, a);
    let cos = |a: i32| maths::cos(&data, a);
    for i in 0..12 {
        let tilt = (sin(sway.wrapping_add(i << 10)) / 30) as i16;
        let y = (sin(tilt as i32).wrapping_mul(q12(4.0)) >> 12).wrapping_sub(q12(1.5));
        let reach = cos(tilt as i32).wrapping_mul(q12(4.0)) >> 12;
        let heading = ride_turn.wrapping_add((i << 12) / 12) as i16;
        let x = (reach.wrapping_mul(sin(heading as i32)) >> 12).wrapping_sub(q12(16.0));
        let z = (reach.wrapping_mul(cos(heading as i32)) >> 12).wrapping_sub(q12(64.0));
        add_object(w, wheel, [x, y, z], [tilt.wrapping_neg(), heading, 0]);
    }
}

/// Keeps up a looping sound at `at`: its balance as heard (`mode` 0), halved and following at 0.75 a second (1), or centred
/// (2); its loudness (0 for 128, halved unless `mode` 0) falling with the distance to Harry over `falloff`, silent at that
/// distance.
fn update_loop(w: &mut World, s: &mut Services<'_>, sound: i32, at: Vector, loudness: i32, falloff: i32, mode: i32) {
    let mut balance = requests::stereo_balance(w, at);
    let dt = w.clock.delta_time;
    let state = st(w);
    if mode == 2 {
        balance = 0;
    } else if mode == 1 {
        balance >>= 1;
        if (state.loop_balance as i32) < balance {
            let limit = maths::mul_fixed(dt, 0xC0).wrapping_add(state.loop_balance as i32);
            state.loop_balance = balance.min(limit) as i8;
        }
        if balance < state.loop_balance as i32 {
            let limit = (state.loop_balance as i32).wrapping_sub(maths::mul_fixed(dt, 0xC0));
            state.loop_balance = balance.max(limit) as i8;
        }
        balance = state.loop_balance as i32;
    }
    state.loop_balance = balance as i8;
    let mut loudness = if loudness == 0 { 0x80 } else { loudness };
    if mode != 0 {
        loudness >>= 1;
    }
    let [hx, hy, hz] = w.harry.position;
    let d = |a: i32, b: i32| a.wrapping_sub(b) >> 6;
    let (dx, dy, dz) = (d(hx, at[0]), d(hy, at[1]), d(hz, at[2]));
    let distance = (maths::sqrt(dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)).wrapping_add(dz.wrapping_mul(dz)) as u32) as i32) << 6;
    let scaled = glow::div(loudness.wrapping_mul(distance), falloff);
    let over = scaled.wrapping_sub(loudness.wrapping_sub(255));
    let level = if over >= 255 || over >= 0 {
        if over < 255 { scaled.wrapping_sub(loudness.wrapping_add(1)) } else { 255 }
    } else {
        0
    };
    requests::update_playing(w, s, sound as u16, balance as i8, level as u8, 0);
}
