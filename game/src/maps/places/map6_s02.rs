// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map6_s02's own code: the lighthouse on the lake.
//!
//! Harry climbs the spiral stairs (the camera follows him up the stairwell, the light circles with him, the stairs'
//! collision turns with him); at the top he sees Alessa, who fades away ("Wait!"), and the lighthouse is checked on the
//! town map. The save point is at the stairs' foot; the lighthouse's beam turns over the lake with its hum. With the
//! Channeling Stone used at the top ("What?", "That light!?"), the lights fly off and Harry has the stone back; with the
//! stone used at the four other places too, the UFO ending follows.
//!
//! Facts: Version 2's maps/map6_s02.rs and Version 1's (their maths, branches, order and values), the place's file on
//! the player's disc (its event table's functions, the voice commands, the lights' places and when each goes out).
//!
//! The UFO ending (events 5 and 6 of the file's list, and the two pictures the stone's scene asks for it) is
//! `map6_s02_ufo`'s.
//!
//! The beam: 8 layers of 16 by 16 glowing cells around the lamp, each layer drawn from the light's picture blurred once
//! more (`records::pictures3d::BEAM`, the blurring done once as the disc is read), and the last picture laid back over
//! the new one (`effects::draw_trail_in`: in the game's grey 112, this step's own picture on a camera cut).

use engine::Services;
use engine::scene::{Blend, Id, Shape, place_from_256ths};

use crate::camera::{self, flag as camera_flag};
use crate::chars::{self, Update};
use crate::effects::map_fx::{HOOK_AFTER_EFFECTS, item};
use crate::effects::shine;
use crate::environment;
use crate::events::{self, AnimCommand, FADE_AUTO, FADE_BLACK, FADE_CUTSCENE_BORDERS, FADE_SCREEN_BORDERS, FADE_START, FADE_WHITE, ItemCommand, Walker};
use crate::maps::doors;
use crate::maps::objects;
use crate::maps::places::{Hook, NONE, Place, map6_s02_ufo};
use crate::maps::script::{self, clear_flag, deg, flag, q12, set_flag, step};
use crate::maps::{self, MapState};
use crate::maths::{self, Vector};
use crate::play::MUSIC_FLAG_6;
use crate::records::pictures3d::BEAM;
use crate::sound::requests;
use crate::{PlayState, World, harry, map};

// ---- Story flags ----------------------------------------------------------------------------------------------------

/// Harry came round the stairs to the top (405; an event there needs it, done 406); he is at the stairs' foot (416).
const AT_THE_TOP: i32 = 405;
const TOP_EVENT_DONE: i32 = 406;
const AT_THE_FOOT: i32 = 416;
/// Harry stands at the top by the lamp, on its far side (407; Alessa's scene needs it, done 408); the scene seen (410);
/// the lighthouse checked on the town map.
const BY_THE_LAMP: i32 = 407;
const BY_THE_LAMP_DONE: i32 = 408;
const ALESSA_SEEN: i32 = 410;
const LIGHTHOUSE_CHECK: i32 = 1025;
/// The camera jumped this frame (412: the beam's blur starts again).
const CAMERA_CUT: i32 = 412;
/// The Channeling Stone used at the four other places (456-459), and so all of them (469: the UFO ending); used here
/// (460); its scene begun (417).
const STONE_PLACES: [i32; 4] = [456, 457, 458, 459];
const STONE_EVERYWHERE: i32 = 469;
const STONE_USED_HERE: i32 = 460;
const STONE_SCENE: i32 = 417;
/// The place visited.
const VISITED: i32 = 428;

// ---- The code's own values, read from the map's file ----------------------------------------------------------------

/// Sounds: the stone's hum and the beam's hum.
const STONE_HUM: i32 = 1467;
const BEAM_HUM: i32 = 1611;

/// Alessa's character, and the place she takes.
const ALESSA: i32 = 34;
const ALESSA_PLACE: usize = 0;

/// The stone's scene: its track; the voices of Alessa's scene and "What?"; the 15 lights and when each goes out without
/// the UFO ending; the place Harry looks at the lights from.
const STONE_TRACK: &str = "cutscenes/UFO5";
const SCENE_VOICES: [u16; 2] = [4560, 4540];
const STONE_VOICES: [u16; 1] = [4471];
const LIGHT_START: [Vector; 15] = [
    [17203, -77824, -66355],
    [15564, -77824, -57344],
    [16793, -77824, -74137],
    [12288, -77824, -65126],
    [11468, -77824, -57753],
    [11878, -77824, -74137],
    [8601, -77824, -65945],
    [9011, -77824, -58572],
    [7782, -77824, -71270],
    [4096, -77824, -64716],
    [4505, -77824, -59392],
    [4096, -77824, -71680],
    [409, -77824, -65536],
    [1228, -77824, -59392],
    [0, -77824, -69632],
];
const LIGHTS_OUT: [u16; 15] = [28672, 29081, 29491, 29900, 29081, 30310, 30720, 29900, 30310, 31129, 31539, 31129, 31948, 32358, 31539];
const LIGHTS_SEEN_FROM: Vector = [22077, -77824, -66928];

/// The Channeling Stone.
const CHANNELING_STONE: u8 = 88;
/// Harry's head.
const HEAD: usize = 2;

/// The save point at the stairs' foot.
const SAVE_POINT: &str = "PAD_NEAR";
const SAVE_POINT_AT: Vector = [q12(-18.85), q12(3.06), q12(-21.16)];
const SAVE_POINT_TURN: i16 = deg(111.6);

/// The characters on this place: Alessa (34).
const CHARACTERS: &[(i32, Update)] = &[(34, Update::Alessa)];

// ---- The place's state ----------------------------------------------------------------------------------------------

/// What an event's step does once its wait for the file queue is over.
const ALESSA_LOADED: u32 = 0;
const ALESSA_LAST: u32 = 1;

/// How many cells a glow layer has (16 by 16, 8 layers).
const GLOW_CELLS: usize = 256;
const GLOW_LAYERS: usize = 8;
/// The beam's grid: its middle (256ths of a metre), how much nearer than it lies the game sorts a cell (64 of its
/// depth's 256ths), and the cells' id kind.
const BEAM_MIDDLE: Vector = [60 * 256, 0, -20 * 256];
const BEAM_NEARER: f32 = 0.25;
const BEAM_ID: u16 = 96;

/// The place's own values from frame to frame.
#[derive(Clone, Debug)]
pub struct State {
    /// Which stairwell camera was used last: 0 above 3.2 m, 1 below, -1 none yet.
    pub stairs_shot: i32,
    /// Harry's turn round the stairs, 0 at the foot to 6 at the top, odd between two landings.
    pub stairs_turn: i8,
    /// The stairwell's light and camera set.
    pub stairs_lit: bool,
    /// The beam's state (0 off, 1 its picture made, 2 drawing) and the time its hum wavers by.
    pub beam: i8,
    pub hum_time: i16,
    /// The stone's scene: its sound's wavering time, its loudness (0-4080), the time since the lights flew, the 15 lights.
    pub stone_sound_time: i32,
    pub stone_sound_level: i16,
    pub lights_time: i32,
    pub lights: [Vector; 15],
    pub stone_voice_line: u8,
    /// Each of the beam's 16 by 16 cells' glow in its 8 layers (4096ths of its value), and each cell's speed.
    pub glow: Vec<i32>,
    pub glow_speed: [i32; GLOW_CELLS],
    /// The beam's cells drawn this step: the step's tick and each cell bright enough.
    pub shown: Option<(u32, Vec<Cell>)>,
    pub save_point_model: usize,
}

/// A cell of the beam as drawn: its layer, its place in the grid and its four corners' shades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub layer: u8,
    pub a: u8,
    pub b: u8,
    pub shades: [u8; 4],
}

impl State {
    fn start() -> State {
        State {
            stairs_shot: 0,
            stairs_turn: 0,
            stairs_lit: false,
            beam: 0,
            hum_time: 0,
            stone_sound_time: 0,
            stone_sound_level: 0,
            lights_time: 0,
            lights: LIGHT_START,
            stone_voice_line: 0,
            glow: vec![0; GLOW_LAYERS * GLOW_CELLS],
            glow_speed: [0; GLOW_CELLS],
            shown: None,
            save_point_model: 0,
        }
    }
}

/// The place's name.
pub const NAME: &str = "map6_s02";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    after_camera: Some(stairs_light as Hook),
    event: Some(event),
    waits_for_loads: Some(script::waits_for_loads),
    resume: Some(resume),
    after_effects: Some(beam_step),
    hand_over: Some(hand_over),
    characters: CHARACTERS,
    ..NONE
};

fn start_map_state() -> MapState {
    MapState::Map6S02(Box::new(State::start()))
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map6S02(_)) {
        w.maps = MapState::Map6S02(Box::new(State::start()));
    }
    match &mut w.maps {
        MapState::Map6S02(state) => state,
        _ => unreachable!(),
    }
}

/// The place's event function `index`.
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        3 => alessa_at_the_top(w, s),
        4 => channeling_stone(w, s),
        // The UFO ending and what follows it (events 5 and 6).
        _ => {
            map6_s02_ufo::event(w, s, index);
        }
    }
}

/// The tick resumed in an event's wait for the file queue.
fn resume(w: &mut World, s: &mut Services<'_>) -> bool {
    let Some(then) = script::resume_wait(w, s) else { return false };
    match then {
        ALESSA_LOADED => alessa_spawned(w),
        ALESSA_LAST => alessa_scene_over(w, s),
        _ => {}
    }
    true
}

// ---- The stairs ------------------------------------------------------------------------------------------------------

/// The stairwell's camera: above 3.2 m a fixed shot of the top; lower, from 3.56 m above Harry (at most up to -9.65)
/// straight down the well, jumping there when the shot changes (`reset`: as if none was used). While the view button
/// counts as pressed and the camera is Harry's eyes, the camera goes back to its own work.
fn stairs_camera(w: &mut World, s: &mut Services<'_>, reset: bool) {
    if reset {
        st(w).stairs_shot = -1;
    }
    let y = w.harry.position[1];
    let (camera_at, target, shot): (Vector, Vector, i32) = if y > q12(3.2) {
        ([q12(-19.05), q12(1.41), q12(-18.46)], [q12(-19.85), q12(3.46), q12(-21.8)], 0)
    } else {
        let height = y.wrapping_sub(q12(3.56)).max(q12(-9.65));
        ([q12(-20.0), height, q12(-20.01)], [q12(-20.0), height.wrapping_add(q12(2.0)), q12(-19.99)], 1)
    };
    let reversed = w.options.view_reversed;
    let pressed = reversed != (w.camera.flags & camera_flag::VIEW_HELD != 0);
    if pressed && w.options.self_view {
        let pressed_before = reversed != (w.camera.flags & camera_flag::VIEW_WAS_HELD != 0);
        script::back_to_auto(w, !pressed_before);
    } else {
        let warp = shot != st(w).stairs_shot;
        w.camera.move_to(camera_at, None, warp);
        w.camera.look_at(target, None, warp);
        if warp {
            camera::follow::follow_harry(w, s);
        }
    }
    st(w).stairs_shot = shot;
}

/// In the stairwell: the light circles the well's middle ahead of Harry, 1.6 m above him (at most 0.5 m up), pointing
/// down 40 degrees; brighter (0.7 to 1.1) toward the top; the camera follows him (set afresh on entering, with the
/// flashlight on).
fn stairs_light(w: &mut World, s: &mut Services<'_>) {
    let [x, y, z] = w.harry.position;
    if !(objects::in_chunk(x, 1, -1, -1, -1) && objects::in_chunk(z, 1, -1, -1, -1)) {
        st(w).stairs_lit = false;
        return;
    }
    if !st(w).stairs_lit {
        w.environment.flashlight_on(&mut w.save.item_toggles);
        stairs_camera(w, s, true);
        st(w).stairs_lit = true;
    }
    w.environment.attachment.strength = q12(0.7) as i16;
    let angle = if y > q12(2.84) {
        let brighter = y.wrapping_sub(q12(2.84)).wrapping_mul(q12(0.4)) / (q12(1.16) + 1);
        w.environment.attachment.strength = brighter.wrapping_add(q12(0.7)) as i16;
        0
    } else {
        maths::atan2(x.wrapping_add(q12(20.0)), z.wrapping_add(q12(20.0)))
    };
    stairs_camera(w, s, false);
    let ahead = angle.wrapping_add(i32::from(deg(70.0)));
    let (sine, cosine) = (maths::sin(&w.data, ahead), maths::cos(&w.data, ahead));
    let place = [
        (sine.wrapping_mul(q12(0.55)) >> 12).wrapping_sub(q12(20.0)),
        w.harry.position[1].wrapping_sub(q12(1.6)).min(q12(0.5)),
        (cosine.wrapping_mul(q12(0.55)) >> 12).wrapping_sub(q12(20.0)),
    ];
    let light = &mut w.environment.attachment;
    light.place = place;
    light.angles = [deg(-40.0), angle.wrapping_sub(i32::from(deg(150.0))) as i16, 0];
}

/// The stairs' collision by Harry's turn round the well: at the foot (turn 0, flag 416 while there) the foot's (258), on
/// to turn 1 between 0 and 90 degrees; then each landing's bit (1 << turn, plus 0x80). At turn 6 past -157.5 degrees he
/// is at the top (flag 405).
fn stairs_collision(w: &mut World) -> u16 {
    let [x, _, z] = w.harry.position;
    let angle = maths::atan2(x.wrapping_add(q12(20.0)), z.wrapping_add(q12(20.0)));
    let d = |a: f32| i32::from(deg(a));
    let turn = st(w).stairs_turn;
    if turn == 0 {
        set_flag(w, AT_THE_FOOT);
        if angle > 0 && angle < d(90.0) {
            st(w).stairs_turn = 1;
        }
        return 258;
    }
    if turn & 1 != 0 {
        if angle < d(-78.8) {
            st(w).stairs_turn = turn.wrapping_add(1);
        } else if (turn == 1 && angle > d(90.0)) || angle > d(78.8) {
            st(w).stairs_turn = turn.wrapping_sub(1);
        }
    } else {
        let step_by = if angle < 0 && angle > d(-78.8) {
            -1
        } else if angle > 0 && angle < d(78.8) {
            1
        } else {
            0
        };
        st(w).stairs_turn = turn.wrapping_add(step_by);
        if st(w).stairs_turn == 6 && angle < d(-157.5) {
            set_flag(w, AT_THE_TOP);
        }
    }
    clear_flag(w, AT_THE_FOOT);
    1i32.wrapping_shl(st(w).stairs_turn as u32).wrapping_add(0x80) as u16
}

// ---- Alessa at the top ------------------------------------------------------------------------------------------------

/// Harry `turn` round the lamp from 135 degrees, 0.9 m from its middle (60, -20), facing round it.
fn round_the_lamp(w: &mut World, turn: i32) {
    let angle = i32::from(deg(135.0)) - turn;
    let (sine, cosine) = (maths::sin(&w.data, angle), maths::cos(&w.data, angle));
    w.harry.position[0] = (sine.wrapping_mul(q12(0.9)) >> 12).wrapping_add(q12(60.0));
    w.harry.position[2] = (cosine.wrapping_mul(q12(0.9)) >> 12).wrapping_sub(q12(20.0));
    w.harry.rotation[1] = (i32::from(deg(45.0)) - turn) as i16;
}

/// Alessa fading out a quarter more a second.
fn fade_alessa(w: &mut World) {
    let by = maths::mul_fixed(w.clock.delta_time, q12(0.25)) as i16;
    if let Some(c) = w.chars.list.get_mut(ALESSA_PLACE) {
        c.fade = c.fade.wrapping_add(by);
    }
}

fn alessa_fade(w: &World) -> i32 {
    w.chars.list.get(ALESSA_PLACE).map_or(0, |c| i32::from(c.fade))
}

fn set_alessa_fade(w: &mut World, fade: i16) {
    if let Some(c) = w.chars.list.get_mut(ALESSA_PLACE) {
        c.fade = fade;
    }
}

fn alessa_spoken(w: &mut World, s: &mut Services<'_>, message: i32) {
    script::say_spoken(w, s, message, &SCENE_VOICES);
}

/// Alessa spawned, her loads over.
fn alessa_spawned(w: &mut World) {
    chars::spawn(w, ALESSA, 0, q12(60.0), q12(-23.0), 0, 3);
    script::next_step(w);
}

/// The scene's end once the queue is empty.
fn alessa_scene_over(w: &mut World, s: &mut Services<'_>) {
    script::back_to_auto(w, true);
    w.items.held.hidden = false;
    harry::restore_weapon(w);
    w.harry.position[0] = q12(59.0);
    w.harry.position[2] = q12(-19.5);
    w.harry.rotation[1] = deg(164.1);
    chars::despawn(w, ALESSA_PLACE);
    script::back_to_play(w, s, 1);
    events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
    script::next_step(w);
    alessa_scene_ended(w, s);
}

/// Back to the game: the scene seen, the lighthouse checked.
fn alessa_scene_ended(w: &mut World, s: &mut Services<'_>) {
    script::back_to_play(w, s, 0);
    set_flag(w, ALESSA_SEEN);
    clear_flag(w, BY_THE_LAMP);
    set_flag(w, LIGHTHOUSE_CHECK);
    events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
    script::back_to_auto(w, false);
}

/// Alessa at the top of the lighthouse: in the cutscene's borders, Harry (empty-handed, Alessa loading) walks round the
/// lamp until 140.7 degrees round, "...!"; he looks (1.5 s); Alessa stands beyond the lamp (2 s); she fades out while
/// Harry calls "Wait!" and reaches out; "Damn! I was too late?". Skippable from the third step to the twentieth: the
/// screen fades out, he is put by the lamp and Alessa is gone. Then the screen fades in on the game, the scene seen, the
/// lighthouse checked on the town map; the camera on the stairs again.
fn alessa_at_the_top(w: &mut World, s: &mut Services<'_>) {
    clear_flag(w, CAMERA_CUT);
    if (2..=19).contains(&step(w)) && script::skip_pressed(w) {
        script::set_step(w, 20);
    }
    let h = Walker::Harry;
    let alessa = Walker::Character(ALESSA_PLACE);
    let s0 = step(w);
    match s0 {
        0 => {
            harry::freeze(w, s);
            w.events.borders.step = events::BORDERS_SHOWN;
            crate::fade::fade_in_default_speed(w);
            w.items.held.hidden = true;
            harry::empty_hand(w);
            clear_flag(w, AT_THE_TOP);
            script::next_step(w);
            events::move_camera(w, None, q12(57.09), q12(-3.23), q12(-20.41), 0, 0, 0, 0, true);
            events::look_camera(w, None, q12(60.07), q12(-0.94), q12(-19.06), 0, 0, 0, 0, true);
            set_flag(w, CAMERA_CUT);
            let (sine, cosine) = (maths::sin(&w.data, i32::from(deg(135.0))), maths::cos(&w.data, i32::from(deg(135.0))));
            w.harry.position[0] = (sine.wrapping_mul(q12(0.9)) >> 12).wrapping_add(q12(60.0));
            w.harry.position[1] = q12(1.64);
            w.harry.position[2] = (cosine.wrapping_mul(q12(0.9)) >> 12).wrapping_sub(q12(20.0));
            w.harry.rotation[1] = deg(45.0);
        }
        1 | 2 => {
            if s0 == 1 {
                events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
                script::animate(w, h, 53);
                chars::free_models(w, s);
                chars::load_model(w, s, ALESSA);
                script::next_step(w);
            }
            let dt = w.clock.delta_time;
            w.states.play_step_data[0] = w.states.play_step_data[0].wrapping_add(dt);
            let turn = w.states.play_step_data[0] >> 2;
            round_the_lamp(w, turn);
            if turn > i32::from(deg(140.7)) {
                script::next_step(w);
            }
        }
        3 | 4 => {
            if s0 == 3 {
                script::animate(w, h, 52);
                script::next_step(w);
            }
            script::say(w, s, 15);
        }
        5 | 6 => {
            if s0 == 5 {
                script::animate(w, h, 71);
                script::next_step(w);
            }
            events::wait(w, q12(1.5), false);
        }
        7 => {
            if script::begin_wait(w, s, ALESSA_LOADED) {
                alessa_spawned(w);
            }
        }
        8 | 9 => {
            if s0 == 8 {
                events::move_camera(w, None, q12(56.79), q12(-7.9), q12(-27.3), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(57.96), q12(-5.03), q12(-24.77), 0, 0, 0, 0, true);
                w.harry.position[0] = q12(59.6);
                w.harry.position[2] = q12(-19.0);
                w.harry.rotation[1] = deg(180.0);
                script::animate(w, h, 51);
                script::animate(w, alessa, 1);
                set_flag(w, CAMERA_CUT);
                script::next_step(w);
            }
            events::wait(w, q12(2.0), false);
        }
        10 | 11 => {
            if s0 == 10 {
                events::move_camera(w, None, q12(57.42), q12(-2.48), q12(-16.58), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(59.23), q12(-1.24), q12(-19.93), 0, 0, 0, 0, true);
                w.harry.position[0] = q12(59.0);
                w.harry.position[2] = q12(-19.5);
                let at = w.chars.list.get(ALESSA_PLACE).map_or([0; 3], |c| c.position);
                w.harry.rotation[1] = maths::atan2(at[0].wrapping_sub(w.harry.position[0]), at[2].wrapping_sub(w.harry.position[2])) as i16;
                chars::set_see_through(w, ALESSA, true);
                set_flag(w, CAMERA_CUT);
                script::next_step(w);
            }
            events::wait(w, q12(0.5), false);
        }
        12 => {
            fade_alessa(w);
            events::wait(w, q12(0.3), false);
            alessa_spoken(w, s, 16);
        }
        13 | 14 => {
            if s0 == 13 {
                script::animate(w, h, 111);
                script::next_step(w);
            }
            alessa_spoken(w, s, 16);
            fade_alessa(w);
            if alessa_fade(w) > q12(1.0) {
                set_alessa_fade(w, q12(1.0) as i16);
            }
        }
        15 => {
            fade_alessa(w);
            if alessa_fade(w) > q12(1.0) {
                set_alessa_fade(w, q12(1.0) as i16);
                script::next_step(w);
            }
        }
        16 | 17 => {
            if s0 == 16 {
                chars::despawn(w, ALESSA_PLACE);
                script::next_step(w);
            }
            events::animate(w, AnimCommand::AwaitEnd, h, 0, false);
        }
        18 | 19 => {
            if s0 == 18 {
                events::move_camera(w, None, q12(64.87), q12(-5.4), q12(-14.82), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(62.29), q12(-3.36), q12(-17.09), 0, 0, 0, 0, true);
                script::animate(w, h, 51);
                w.items.held.hidden = false;
                harry::restore_weapon(w);
                set_flag(w, CAMERA_CUT);
                script::next_step(w);
            }
            alessa_spoken(w, s, 17);
            if step(w) != 19 {
                crate::end_play_steps(w);
            }
        }
        20 => script::fade(w, FADE_AUTO, true, FADE_BLACK),
        21 => {
            if script::begin_wait(w, s, ALESSA_LAST) {
                alessa_scene_over(w, s);
            }
        }
        _ => alessa_scene_ended(w, s),
    }
}

// ---- The Channeling Stone ---------------------------------------------------------------------------------------------

/// The 15 lights hovering, each by `spread`.
fn hover_lights(w: &mut World, spread: i32) {
    let lights = st(w).lights;
    for at in lights {
        shine::place(w, at, q12(0.5) as u16, spread as u16, 0);
    }
}

/// The Channeling Stone used at the top of the lighthouse. Its hum (wavering in pitch) rises a quarter a second, and
/// falls a half while the lights fly off. Harry stops (the stone used at the four other places too: the UFO ending), the
/// picture and the scene's track load; on the track he holds out the stone, "What?"; the cutscene runs 30 keyframes while
/// 15 lights hover; "That light!?"; he looks up at the lights (2.5 s). Then for 8 s the lights fly off (east, up and a
/// little north after 1.5 s), each going out at its time unless it is the UFO ending; without it, 2.5 s more and the
/// screen fades back on the game, Harry with the stone again and the beam's hum again; with it, after 4 s the screen
/// fades to white and the ending goes on (the beam's drawing off).
fn channeling_stone(w: &mut World, s: &mut Services<'_>) {
    let dt = w.clock.delta_time;
    let time = st(w).stone_sound_time;
    let pitch = maths::sin(&w.data, time >> 3)
        .wrapping_mul(2)
        .wrapping_add(maths::cos(&w.data, time >> 4))
        .wrapping_add(maths::sin(&w.data, maths::cos(&w.data, time >> 4)));
    st(w).stone_sound_time = time.wrapping_add(dt).wrapping_add(dt);
    let pitch = (pitch >> 9) as i8;
    let s0 = step(w);
    if s0 == 11 || s0 == 13 {
        let level = st(w).stone_sound_level.wrapping_sub(maths::mul_fixed(dt, q12(0.5)) as i16).max(0);
        st(w).stone_sound_level = level;
        requests::update_playing(w, s, STONE_HUM as u16, 0, !(i32::from(level) >> 4) as u8, pitch);
    } else if s0 > 0 {
        let level = st(w).stone_sound_level.wrapping_add(maths::mul_fixed(dt, q12(0.25)) as i16).min(4080);
        st(w).stone_sound_level = level;
        requests::update_playing(w, s, STONE_HUM as u16, 0, !(i32::from(level) >> 4) as u8, pitch);
    }
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                requests::stop(w, s, BEAM_HUM);
                if STONE_PLACES.iter().all(|&f| flag(w, f)) {
                    set_flag(w, STONE_EVERYWHERE);
                }
                st(w).stone_voice_line = 0;
                shine::read_picture(w, s);
                script::read_track(w, s, STONE_TRACK);
                w.track.time = -1;
                crate::fade::fade_in_default_speed(w);
                requests::request(w, s, STONE_HUM);
                requests::update_playing(w, s, STONE_HUM as u16, 0, 255, 0);
                st(w).stone_sound_level = 0;
                st(w).stone_sound_time = 0;
                set_flag(w, STONE_SCENE);
                st(w).lights_time = 0;
                script::next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => {
            if map::chunks_loaded(w, s) {
                script::next_step(w);
            }
        }
        3..=5 => {
            if s0 == 3 {
                script::take_track(w, s);
                w.track.time = 0;
                events::screen_fade(w, FADE_START, true, FADE_CUTSCENE_BORDERS, 0, false);
                w.items.held.hidden = true;
                harry::empty_hand(w);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                script::next_step(w);
            }
            if s0 <= 4 {
                script::fade(w, FADE_AUTO, false, FADE_BLACK);
            }
            let line = st(w).stone_voice_line;
            let after = events::show_spoken_message(w, s, 23, &STONE_VOICES, line);
            st(w).stone_voice_line = after;
        }
        6 => {
            script::advance_track(w, q12(40.0), 0, q12(30.0), true, true);
            hover_lights(w, q12(0.05));
        }
        7 | 8 => {
            if s0 == 7 {
                if flag(w, STONE_EVERYWHERE) {
                    map6_s02_ufo::ask_first_pictures(w, s);
                }
                script::next_step(w);
            }
            script::say(w, s, 24);
            hover_lights(w, q12(0.05));
        }
        9 => {
            let bone = w.harry.bones.world(HEAD);
            w.camera.look_from_bone(&w.data, &bone, [0, 0, 0], LIGHTS_SEEN_FROM);
            hover_lights(w, q12(0.15));
            events::wait(w, q12(2.5), false);
            if step(w) != 9 {
                set_flag(w, CAMERA_CUT);
            }
        }
        10 => {
            if st(w).lights_time > q12(8.0) {
                script::set_step(w, if flag(w, STONE_EVERYWHERE) { 12 } else { 11 });
            }
        }
        11 => {
            events::wait(w, q12(2.5), false);
            if step(w) != 11 {
                crate::end_play_steps(w);
            }
        }
        12 => {
            events::wait(w, q12(4.0), false);
            if step(w) != 12 {
                events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
            }
        }
        13 => events::screen_fade(w, FADE_AUTO, true, FADE_WHITE, q12(1.0), false),
        _ => {
            script::back_to_auto(w, true);
            set_flag(w, STONE_USED_HERE);
            events::item_command(w, s, ItemCommand::Add, CHANNELING_STONE, 1, false);
            w.items.held.hidden = false;
            harry::restore_weapon(w);
            w.track.time = -1;
            if flag(w, STONE_EVERYWHERE) {
                crate::set_play_state(w, PlayState::Gameplay);
                w.effects.map_fx.systems &= !HOOK_AFTER_EFFECTS;
            } else {
                events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
                script::back_to_play(w, s, 0);
                requests::request(w, s, BEAM_HUM);
                requests::stop(w, s, STONE_HUM);
            }
        }
    }
    let s0 = step(w);
    if s0 == 10 || s0 == 12 || s0 == 13 {
        let lights_time = st(w).lights_time.wrapping_add(dt);
        st(w).lights_time = lights_time;
        let everywhere = flag(w, STONE_EVERYWHERE);
        for i in 0..15 {
            if everywhere || lights_time < i32::from(LIGHTS_OUT[i]) {
                let at = st(w).lights[i];
                shine::place(w, at, q12(0.5) as u16, q12(0.05) as u16, 0);
                if lights_time > q12(1.5) {
                    let moved = [
                        at[0].wrapping_add(maths::mul_fixed(dt, q12(3.5))),
                        at[1].wrapping_add(maths::mul_fixed(dt, q12(1.2))),
                        at[2].wrapping_add(maths::mul_fixed(dt, q12(-0.2))),
                    ];
                    st(w).lights[i] = moved;
                }
            }
        }
    }
    let time = w.track.time;
    if time >= 0 {
        script::harry_on_track(w, time);
        script::camera_on_track(w, time);
    }
}

// ---- The lighthouse's beam --------------------------------------------------------------------------------------------

/// A cell's place in the beam's glow: `layer` * 256 + `a` + `b` * 16.
fn cell(a: usize, b: usize, layer: usize) -> usize {
    layer * GLOW_CELLS + a + b * 16
}

/// The beam's cells started: the first time as they are, else (`again`: looping sounds start again) all cleared first;
/// then each cell at random in a random layer (0-7: at 0-128 there, 128-256 in the layer below), at speed 256.
fn start_glow(w: &mut World, again: bool) {
    if again {
        st(w).glow.fill(0);
    }
    for i in 0..16 {
        for j in 0..16 {
            let roll = w.random.next_15_bits();
            let layer = roll & 0xF;
            let state = st(w);
            if layer < 8 {
                let start = (roll >> 4) & 0x7FFFF;
                state.glow[cell(i, j, layer as usize)] = start;
                if layer > 0 {
                    state.glow[cell(i, j, layer as usize - 1)] = start + 0x80000;
                }
            }
            state.glow_speed[i + j * 16] = 0x10_0000;
        }
    }
}

/// The beam, each frame its hook runs. The last picture is laid back over the new one in the game's grey 112, on the
/// floor of the screen's shade (the brightness, by how far a fade has come); on the frame of a camera cut the new
/// picture over itself. Then the glow: every layer's cells glow by their value, growing by their speed; past 128 a cell
/// may start the layer above (15 in 16, its random draw) and fades out to 256, where it dies. Each cell whose corners
/// are bright enough (one at 4 or more) is drawn. A cell that didn't glow this frame starts again at random (its chance
/// the frame's time in 32768) at a random speed.
fn beam_step(w: &mut World) {
    let shade = (w.options.brightness as i32) * 8 + 4;
    let floor = maths::mul_fixed(shade, crate::fade::fade_in_progress(w)) as u8;
    let cut = flag(w, CAMERA_CUT);
    crate::effects::draw_trail_in(w, floor, 112, cut);
    let dt = w.clock.delta_time;
    let mut glowed = [[0u8; 17]; 17];
    let mut cells = Vec::new();
    for layer in 0..GLOW_LAYERS {
        // Each grid point's shade in this layer, the grid's rim dark.
        let mut shades = [[0u8; 17]; 17];
        for i in 1..16 {
            for j in 1..16 {
                let mut value = st(w).glow[cell(j, i, layer)];
                if value <= 0 {
                    continue;
                }
                let grow = maths::mul_fixed(dt, st(w).glow_speed[i + j * 16]);
                glowed[j][i] = glowed[j][i].wrapping_add(1);
                if value > 0x80000 {
                    value = value.wrapping_add(grow);
                    if value > 0x10_0000 {
                        st(w).glow[cell(j, i, layer)] = 0;
                    } else {
                        st(w).glow[cell(j, i, layer)] = value;
                        shades[j][i] = (-(value >> 12)) as u8;
                    }
                } else {
                    value = value.wrapping_add(grow);
                    if layer < 7 && value > 0x80000 {
                        if w.random.next_15_bits() & 0xF != 0 {
                            let above = cell(j, i, layer + 1);
                            st(w).glow[above] = st(w).glow[above].wrapping_add(1);
                        }
                        shades[j][i] = (-(value >> 12)) as u8;
                    } else {
                        shades[j][i] = (value >> 12) as u8;
                    }
                    st(w).glow[cell(j, i, layer)] = value;
                }
            }
        }
        for i in 0..16 {
            for j in 0..16 {
                let corners = [shades[i][j], shades[i + 1][j], shades[i][j + 1], shades[i + 1][j + 1]];
                if corners.iter().any(|&c| c >= 4) {
                    cells.push(Cell { layer: layer as u8, a: i as u8, b: j as u8, shades: corners });
                }
            }
        }
    }
    let tick = w.clock.ticks;
    st(w).shown = Some((tick, cells));
    for i in 1..16 {
        for j in 1..16 {
            if glowed[j][i] == 0 && (w.random.next_15_bits() & 0x7FFF) <= dt {
                let at = cell(j, i, 0);
                st(w).glow[at] = st(w).glow[at].wrapping_add(1);
                let speed = (w.random.next_15_bits() & 0x7FFFF) + 0x10_0000;
                st(w).glow_speed[j + i * 16] = speed;
            }
        }
    }
}

/// The beam's cells of this step, handed over: a grid of 16 by 16 cells half a metre wide around the lamp's middle
/// (60, 0, -20), each layer 1/32 m above the one before, each cell a quad of its layer's picture (its 16 by 16 texels)
/// in its corners' shades, added to the picture; sorted a quarter metre nearer than it lies, as the game sorts it.
fn hand_over(w: &World, scene: &mut engine::scene::Frame) {
    let MapState::Map6S02(state) = &w.maps else { return };
    let Some((tick, cells)) = &state.shown else { return };
    if *tick != w.clock.ticks {
        return;
    }
    for c in cells {
        let (a, b, layer) = (i32::from(c.a), i32::from(c.b), i32::from(c.layer));
        let point = |a: i32, b: i32| place_from_256ths([BEAM_MIDDLE[0] + (a << 7) - 0x400, -8 * layer, BEAM_MIDDLE[2] + 0x400 - (b << 7)]);
        let corners = [point(a, b), point(a + 1, b), point(a, b + 1), point(a + 1, b + 1)];
        let (u, v) = ((a << 4) as f32, (b << 4) as f32);
        let places = [[u, v], [u + 15.0, v], [u, v + 15.0], [u + 15.0, v + 15.0]];
        let colours = c.shades.map(|s| [s; 3]);
        let id = Id::of(BEAM_ID, ((layer as u64) << 8) + ((a as u64) << 4) + b as u64);
        let mut it = item(id, Shape::Shaded { corners, places, colours }, BEAM, [128; 3], Blend::Add);
        it.layer = layer as u32;
        it.nearer = BEAM_NEARER;
        it.cut = true;
        // The lighthouse's glowing floor (HDR's kind of light).
        it.light = Some("lighthouse-floor");
        scene.hand_item(it);
    }
}

// ---- World objects ----------------------------------------------------------------------------------------------------

/// The place's objects: the save point at the stairs' foot; the stairs, the beam and the scene's marker reset; no light
/// on a bone; the lights set (presets 4 and 4); the place visited.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let save_point_model = map::set_model_name(w, SAVE_POINT);
    let state = st(w);
    state.save_point_model = save_point_model;
    state.stairs_turn = 0;
    state.beam = 0;
    state.stairs_lit = false;
    state.hum_time = 0;
    w.environment.attachment.bone = None;
    w.environment.attachment.turn_bone = None;
    w.environment.flare_off = true;
    environment::set_presets(w, 4, 4);
    set_flag(w, VISITED);
}

/// Each frame: in the stairwell's chunk the save point and the stairs' collision by Harry's turn (else flags 405 and 406
/// cleared). In the lamp room's chunk: within 1.4 m of the lamp on its far side, he is by the lamp (flag 407, turn 6); the
/// beam's light (2.8, at (60, -2.5, -20) pointing down) and cells are set with its hum the first frame, again when
/// looping sounds start again, and its drawing turned on the frame after; the hum wavers at random. Out of it, the beam
/// off (flags 407 and 408 cleared). Then the frame's collision.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    let mut triggers = 0;
    let [x, _, z] = w.harry.position;
    if objects::in_chunk(x, 1, -1, 0, 0) && objects::in_chunk(z, 1, -1, 0, 0) {
        triggers = stairs_collision(w);
    } else {
        clear_flag(w, AT_THE_TOP);
        clear_flag(w, TOP_EVENT_DONE);
    }
    // The save point drawn from its chunk, and from the chunks beside too while the ground under it is drawn
    // (decision FARTHER).
    if objects::drawn_from(w, SAVE_POINT_AT, objects::in_chunks_at((1, -1, 0, 0), (1, -1, 0, 0))) {
        let model = st(w).save_point_model;
        map::add_object(w, model, SAVE_POINT_AT, [0, SAVE_POINT_TURN, 0]);
    }
    if objects::in_chunk(x, 1, 2, -1, 2) && objects::in_chunk(z, 1, -1, 0, 0) {
        let (dx, dz) = (x.wrapping_sub(q12(60.0)), z.wrapping_add(q12(20.0)));
        if maps::distance_q6(dx, dz) < q12(1.4) && maths::atan2(dx, dz) > i32::from(deg(67.5)) {
            set_flag(w, BY_THE_LAMP);
            st(w).stairs_turn = 6;
        }
        if st(w).beam == 0 {
            let light = &mut w.environment.attachment;
            light.strength = q12(2.8) as i16;
            light.place = [q12(60.0), q12(-2.5), q12(-20.0)];
            light.angles = [deg(-90.0), 0, 0];
            w.environment.flare_off = true;
            // The light's picture read as the lamp room is entered (its blurs are in it, made as the disc was read).
            w.files.request::<engine::assets::Picture>(s.loads, &format!("pictures3d/{BEAM}"));
            start_glow(w, false);
            requests::request(w, s, BEAM_HUM);
            st(w).beam = 1;
        } else if w.sound.requests.music_flags & MUSIC_FLAG_6 != 0 {
            start_glow(w, true);
            st(w).beam = 1;
        } else if st(w).beam == 1 {
            st(w).beam = 2;
            w.effects.map_fx.systems |= HOOK_AFTER_EFFECTS;
        }
        let roll = w.random.next_15_bits() as u32 % 4096;
        let waver = maths::mul_fixed(roll as i32, w.clock.delta_time);
        let hum_time = st(w).hum_time.wrapping_add(waver as i16);
        st(w).hum_time = hum_time;
        let volume = ((maths::sin(&w.data, i32::from(hum_time)) >> 10) - 32) as u8;
        requests::update_playing(w, s, BEAM_HUM as u16, 0, volume, -64);
    } else {
        if st(w).beam != 0 {
            requests::stop(w, s, BEAM_HUM);
            st(w).beam = 0;
            w.effects.map_fx.systems &= !HOOK_AFTER_EFFECTS;
        }
        clear_flag(w, BY_THE_LAMP);
        clear_flag(w, BY_THE_LAMP_DONE);
    }
    w.map.physics.clear_flag_bits(0xFFFF);
    w.map.physics.set_flag_bits(triggers);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glow's cells: a cell's place, every layer's first cell apart by 256.
    #[test]
    fn the_cells() {
        assert_eq!(cell(0, 0, 1), 256);
        assert_eq!(cell(15, 15, 7), 7 * 256 + 255);
    }

    /// The lights' going-out times are in order of the file's table.
    #[test]
    fn the_lights() {
        assert_eq!(LIGHT_START.len(), LIGHTS_OUT.len());
    }
}
