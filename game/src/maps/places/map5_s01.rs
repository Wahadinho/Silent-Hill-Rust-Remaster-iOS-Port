// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map5_s01's own code: the resort area.
//!
//! The Kaufmann key opens a door; a door panel of twelve buttons (its picture, a cursor) opens with its four-button code; a
//! lock of four number dials (each 0 to 7) opens at 473, shown in 3D (the FOOK model's six parts: two ends and the four
//! dials, lit from the front, before a glowing disc); the Channeling Stone used at map point 39 brings a light into the
//! sky: "What?", the camera along a track as the light hangs there, "That light!?", the camera on Harry's head as the
//! light darts about, and the stone is back in the inventory. The room's music is `maps/music.rs`'s `sewer_exit` (a layer
//! that swells as Harry nears the middle of the area).
//!
//! Each event function is a play state's function run once a frame through its steps, as in the other places.
//!
//! Facts: Version 2's maps/map5_s01.rs and Version 1's (their maths, branches, order and values), the place's file on the
//! player's disc (its event table's functions, the panel's buttons and code, the pick-ups' places, the voice command).
//!
//! Left out, the console's: the drive's reads of the dial lock's model and picture and the wait for them (the model and
//! picture are the game's records; the view's meshes are named by the engine). The original's loop over the parts reuses
//! its counter for the inner loop over the dials, so only the first part's placement is cleared on set-up; the digits
//! shown keep their last values: both kept.

use engine::Services;
use engine::draw2d::{Blend, Corners, Draw, DrawKind, Point, Rgb, Shape};
use engine::scene::{Frame as SceneFrame, Id, ItemLight, MeshName, Shown, Transform};

use crate::effects::shine;
use crate::events::{self, CommonPickup, PictureCommand};
use crate::fade::PICTURE_LAYER;
use engine::controller::Buttons;
use crate::maps::doors;
use crate::maps::objects::LyingPickup;
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::resort;
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, deg, flag, next_step, q12, set_flag, set_step, step};
use crate::maps::{MapState, objects, shared};
use crate::maths::{self, Order, Vector};
use crate::sound::requests;
use crate::{World, chars, harry, items, map};

// ---- Story flags, items, messages, sounds ------------------------------------------------------------------------------

const DIAL_LOCK_OPEN: i32 = 371;
const DOOR_PANEL_OPEN: i32 = 387;
const KAUFMANN_KEY_USED: i32 = 394;
const STONE_USED: i32 = 458;
const MAP_TAKEN: i32 = 370;
const RIFLE_SHELLS_0_TAKEN: i32 = 707;
const HANDGUN_BULLETS_TAKEN: i32 = 708;
const FIRST_AID_KIT_TAKEN: i32 = 709;
const HEALTH_DRINK_TAKEN: i32 = 710;
const RIFLE_SHELLS_1_TAKEN: i32 = 711;

const DOOR_PANEL_PICTURE: i32 = 1828;
const LIGHT_TRACK: &str = "cutscenes/UFO3";

const KAUFMANN_KEY: u8 = 112;
const CHANNELING_STONE: u8 = 88;
const RESORT_MAP: i32 = 4;

const TAKE_MAP: i32 = 15;
const USED_KAUFMANN_KEY: i32 = 17;
const WHAT: i32 = 18;
const THAT_LIGHT: i32 = 19;

/// Sounds: the dial chosen, a dial turned, a panel button, the panel opening, the lock opening, the light's hum, a key
/// used.
const DIAL_CHOSEN: i32 = 1305;
const DIAL_TURNED: i32 = 1589;
const PANEL_BUTTON: i32 = 1586;
const PANEL_OPENS: i32 = 1587;
const LOCK_OPENS: i32 = 1588;
/// The dial lock's picture and model, as our disc reader names them (the items' folder's FOOK picture and model).
const DIAL_LOCK_PICTURE: &str = "FOOK";
const DIAL_LOCK_MODEL: &str = "ITEM-FOOK";
const HUM: i32 = 1467;
const USE_KEY: i32 = 1335;

/// "What?"'s voice command.
const VOICES: [u16; 1] = [4471];

/// The door panel's buttons' centres on its picture (x, y), and its code.
const PANEL_BUTTONS: [(u8, u8); 12] = [
    (136, 172), (84, 15), (136, 15), (188, 15), (84, 67), (136, 67), (188, 67), (84, 120), (136, 120), (188, 120), (84, 172), (188, 172),
];
const PANEL_CODE: [u8; 4] = [0, 8, 8, 6];
const NO_BUTTON: u8 = 10;

/// The light's first place; where the camera looks from on Harry's head (`Q12_VECTOR3(-196.53, -14.25, -9.73)`).
const LIGHT_START: Vector = [-812032, -58368, -38912];
const HEAD_VIEW: Vector = [-804986, -58368, -39854];
const HEAD_BONE: usize = 2;

/// The objects: the resort area's map, the dial lock; the pick-ups' models and places (the file's).
const MAP_OBJECT: (&str, Vector) = ("RSRMAP_H", [q12(-46.5), 0, q12(2.5)]);
const DIAL_LOCK_OBJECT: (&str, Vector, [i16; 3]) = ("FOOK_HID", [q12(52.15), q12(-1.359), q12(-57.925)], [0, 0, deg(5.8)]);

const GROUND_PICKUPS: [LyingPickup; 5] = [
    LyingPickup { x: (1, -2, -1, -2), z: (0, 0, -1, 1), taken: RIFLE_SHELLS_0_TAKEN, model: 4, at: [-246743, -614, 34897], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (0, 0, -1, 1), taken: HANDGUN_BULLETS_TAKEN, model: 3, at: [-252600, -614, 28917], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (0, 0, -1, 1), taken: FIRST_AID_KIT_TAKEN, model: 0, at: [-249200, -614, 57098], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -5, -1, -5), taken: HEALTH_DRINK_TAKEN, model: 1, at: [-268369, 5935, -713646], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -5, -1, -5), taken: RIFLE_SHELLS_1_TAKEN, model: 4, at: [-268546, 5935, -712642], turn: [0, 568, 0] },
];

const PICKUPS: [Pickup; 5] = [
    Pickup { point: 40, kind: CommonPickup::RifleShells, flag: RIFLE_SHELLS_0_TAKEN },
    Pickup { point: 41, kind: CommonPickup::HandgunBullets, flag: HANDGUN_BULLETS_TAKEN },
    Pickup { point: 42, kind: CommonPickup::FirstAidKit, flag: FIRST_AID_KIT_TAKEN },
    Pickup { point: 43, kind: CommonPickup::HealthDrink, flag: HEALTH_DRINK_TAKEN },
    Pickup { point: 44, kind: CommonPickup::RifleShells, flag: RIFLE_SHELLS_1_TAKEN },
];

/// The characters on this place: the Air Screamers (2, 3), the Groaners (4, 5), the Romper (12).
const CHARACTERS: &[(i32, chars::Update)] = &[
    (2, chars::Update::AirScreamer),
    (3, chars::Update::AirScreamer),
    (4, chars::Update::Groaner),
    (5, chars::Update::Groaner),
    (12, chars::Update::Romper),
];

// ---- The place's state ----------------------------------------------------------------------------------------------

/// The dial lock's state, as the game keeps it.
#[derive(Clone, Debug, Default)]
pub struct DialLock {
    /// The dial chosen (0 the lowest), the dials' digits (0 the units), the number they make, the digits and number shown.
    pub dial: i32,
    pub digits: [i8; 4],
    pub number: i32,
    pub shown_digits: [i8; 4],
    pub shown_number: i32,
    /// 0 fading in, 1 shown, 2 a dial turning; the frames in it.
    pub state: u8,
    pub frames: i8,
    /// The two ends' turn, then each dial's.
    pub part_turns: [i16; 6],
    /// Its parts' places (the game's 256ths), per part.
    pub part_places: [Vector; 6],
    /// Its lights' brightness (0-255), once faded in full.
    pub brightness: u8,
    /// Each step's parts shown, drawn on the steps its frame ran.
    pub shown_at: Option<u32>,
}

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// The door panel: the last four buttons pressed, the cursor (4096ths of a pixel from the centre), its picture
    /// asked as the panel starts.
    pub pressed: [u8; 4],
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub cursor_picture: Option<u32>,
    pub lock: DialLock,
    /// The light in the sky: its place, the voice line, its jumps, the hum's loudness and the time its pitch wavers by,
    /// the timeline (-1: none).
    pub light_place: Vector,
    pub voice_line: u8,
    pub jumps: u8,
    pub hum_loudness: i16,
    pub hum_time: i32,
    pub time: i32,
    pub map_model: usize,
    pub lock_model: usize,
    pub common_models: [usize; 6],
}

/// The place's name.
pub const NAME: &str = "map5_s01";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    hand_over: Some(hand_over),
    event: Some(event),
    waits_for_loads: Some(script::waits_for_loads),
    resume: Some(resume),
    characters: CHARACTERS,
    ..NONE
};

/// What an event does once its wait for the file queue is over: the resort map shown with its question, or the dial
/// lock's start.
const THEN_RESORT_MAP: u32 = 0;
const THEN_DIAL_LOCK: u32 = 1;

/// The tick resumed in an event's wait for the file queue; true once the event's function has ended.
fn resume(w: &mut World, s: &mut Services<'_>) -> bool {
    let Some(then) = script::resume_wait(w, s) else { return false };
    match then {
        THEN_RESORT_MAP => pickups::ask_about_paper_map(w, s, RESORT_MAP, TAKE_MAP),
        THEN_DIAL_LOCK => {
            dial_lock_start(w);
            events::wait(w, q12(1.0), false);
        }
        _ => {}
    }
    true
}

crate::place_state!(Map5S01);

// ---- The event functions ---------------------------------------------------------------------------------------------

/// The place's event function `index` (its place in the file's list).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        2 => pickups::take_pickup(w, s, &PICKUPS),
        3 => door_panel(w, s),
        4 => take_resort_map(w, s),
        5 => dial_lock(w, s),
        6 => use_kaufmann_key(w, s),
        7 => channeling_stone_light(w, s),
        _ => {}
    }
}

/// The Kaufmann key used on its door: its line with the key's sound at the event's map point.
fn use_kaufmann_key(w: &mut World, s: &mut Services<'_>) {
    let at = resort::event_point(w);
    items::inventory::remove(w, KAUFMANN_KEY, 1);
    events::show_message_with_sound(w, s, USED_KAUFMANN_KEY, USE_KEY, at);
    set_flag(w, KAUFMANN_KEY_USED);
}

/// The resort area's map ("There is a Resort area map. Take it?"): paper map 4; the wait for its picture is the tick's.
fn take_resort_map(w: &mut World, s: &mut Services<'_>) {
    if pickups::take_paper_map(w, s, RESORT_MAP, MAP_TAKEN, TAKE_MAP) && script::begin_wait(w, s, THEN_RESORT_MAP) {
        pickups::ask_about_paper_map(w, s, RESORT_MAP, TAKE_MAP);
    }
}

// ---- The door panel -------------------------------------------------------------------------------------------------

/// The door panel: its picture, a cursor the left stick moves; enter on a button clicks: buttons 0-10 join the last four
/// pressed; button 11 checks them against the code: right, the door opens after a wait; wrong, the four are cleared.
/// Cancel leaves. The radio stopped throughout; at the end its channels follow no enemy, so it picks again from the
/// nearest.
fn door_panel(w: &mut World, s: &mut Services<'_>) {
    requests::stop_radio(w, s);
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                script::fade(w, events::FADE_START, true, events::FADE_BLACK);
                let state = st(w);
                state.cursor_x = 0;
                state.cursor_y = 0;
                state.pressed = [NO_BUTTON; 4];
                if st(w).cursor_picture.is_none() {
                    let asked = shared::ask_panel_cursor(w, s);
                    st(w).cursor_picture = Some(asked);
                }
                next_step(w);
            }
            events::picture(w, s, PictureCommand::Auto, DOOR_PANEL_PICTURE, false);
        }
        2 => script::fade(w, events::FADE_WAIT, true, events::FADE_BLACK),
        3 => {
            script::fade_auto(w, false);
            events::draw_picture_sprites(w, s);
        }
        4 => {
            events::draw_picture_sprites(w, s);
            let pad = w.input.pads.first().cloned().unwrap_or_default();
            let (push_x, push_y) = crate::input::left_stick_push(w);
            let tilt = |push: i32| (push * 16384) / 75;
            let state = st(w);
            state.cursor_x = state.cursor_x.wrapping_add(tilt(push_x)).clamp(q12(-160.0), q12(160.0));
            state.cursor_y = state.cursor_y.wrapping_add(tilt(push_y)).clamp(q12(-120.0), q12(120.0));
            let (x, y) = (state.cursor_x >> 12, state.cursor_y >> 12);
            let raw = w.clock.delta_time_raw;
            w.save.count_play_time(raw);
            if let Some(asked) = st(w).cursor_picture {
                shared::draw_panel_cursor_of(w, s, asked, x + 8, y + 8);
            }
            let controls = w.options.controls;
            if pad.pressed.any(controls[1]) {
                set_step(w, 7);
                return;
            }
            if pad.pressed.any(controls[0]) {
                press_panel_button(w, s);
            }
        }
        5 => {
            events::wait(w, q12(0.6), false);
            events::draw_picture_sprites(w, s);
        }
        6 | 7 => {
            if s0 == 6 {
                requests::play(w, s, PANEL_OPENS, 0, 128);
                next_step(w);
            }
            events::draw_picture_sprites(w, s);
            script::fade_auto(w, true);
        }
        _ => {
            script::back_to_play(w, s, 0);
            script::fade(w, events::FADE_START, false, events::FADE_BLACK);
            crate::sound::radio::reset(w);
        }
    }
}

/// The first button under the cursor pressed: 0-10 join the last four, 11 checks the code.
fn press_panel_button(w: &mut World, s: &mut Services<'_>) {
    let (cx, cy) = (st(w).cursor_x >> 12, st(w).cursor_y >> 12);
    for (i, &(x, y)) in PANEL_BUTTONS.iter().enumerate() {
        let (x, y) = (x as i32, y as i32);
        if x - 160 > cx || x - 114 < cx {
            continue;
        }
        if y - 120 > cy || y - 74 < cy {
            continue;
        }
        requests::play(w, s, PANEL_BUTTON, 0, 128);
        if i < 11 {
            let state = st(w);
            state.pressed.rotate_left(1);
            state.pressed[3] = i as u8;
            return;
        }
        if st(w).pressed == PANEL_CODE {
            set_flag(w, DOOR_PANEL_OPEN);
            next_step(w);
        } else {
            st(w).pressed = [NO_BUTTON; 4];
        }
        return;
    }
}

// ---- The dial lock --------------------------------------------------------------------------------------------------

/// The dial lock: Harry put before it, the camera on it; the picture fades out, the lock shows (the music paused), the
/// dials turned until they make 473 (the lock opens with its sound) or cancel is pressed; the picture fades with the lock
/// still drawn, and back to the automatic camera.
fn dial_lock(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 2 {
        requests::stop_radio(w, s);
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                load_dial_lock(w, s);
                if !script::begin_wait(w, s, THEN_DIAL_LOCK) {
                    return;
                }
                dial_lock_start(w);
            }
            events::wait(w, q12(1.0), false);
        }
        2 => script::fade_auto(w, true),
        3 | 4 => {
            if s0 == 3 && map::chunks_loaded(w, s) {
                resort::pause_music(w);
                set_up_dial_lock(w);
                next_step(w);
            }
            resort::pause_music(w);
            script::fade_auto(w, false);
        }
        5 => {
            let raw = w.clock.delta_time_raw;
            w.save.count_play_time(raw);
            resort::pause_music(w);
            let number = dial_lock_frame(w, s);
            let pad = w.input.pads.first().cloned().unwrap_or_default();
            if !pad.pressed.any(w.options.controls[1]) {
                if number != 473 {
                    return;
                }
                set_flag(w, DIAL_LOCK_OPEN);
                requests::play(w, s, LOCK_OPENS, 0, 128);
            }
            next_step(w);
        }
        6 => {
            resort::pause_music(w);
            dial_lock_frame(w, s);
            script::fade_auto(w, true);
        }
        _ => {
            if s0 == 7 {
                script::fade_auto(w, false);
            }
            script::fade(w, events::FADE_START, false, events::FADE_SCREEN_BORDERS);
            script::back_to_auto(w, true);
            script::back_to_play(w, s, 0);
            crate::sound::radio::reset(w);
        }
    }
}

/// The dial lock's picture and model read through the file queue (the event then waits for them: Version 1's
/// map5_s01.rs:438-443); its six parts are drawn from our own records by their names.
fn load_dial_lock(w: &mut World, s: &mut Services<'_>) {
    w.files.read::<engine::assets::Picture>(s.loads, &format!("pictures3d/{DIAL_LOCK_PICTURE}"));
    w.files.read::<engine::assets::Mesh>(s.loads, &format!("meshes/{DIAL_LOCK_MODEL}.0"));
}

/// The dial lock's first step once its files are in: the borders, the picture fading out, Harry put before it and the
/// camera on it.
fn dial_lock_start(w: &mut World) {
    w.events.borders.step = events::BORDERS_SHOWN;
    script::fade(w, events::FADE_START, true, events::FADE_SCREEN_BORDERS);
    resort::put_harry(w, q12(52.0), q12(-57.8), deg(107.6));
    resort::cut_to(w, [q12(49.8), q12(-1.5), q12(-60.0)], [q12(52.5), q12(-1.3), q12(-57.9)]);
    next_step(w);
}

/// The lock set up: fading in, the top dial chosen; the dials turned to their digits; the parts placed.
fn set_up_dial_lock(w: &mut World) {
    let digits = st(w).lock.digits;
    let lock = &mut st(w).lock;
    lock.state = 0;
    lock.frames = 0;
    lock.dial = 3;
    lock.part_turns[0] = deg(292.5);
    lock.part_turns[5] = deg(292.5);
    for i in 1..5 {
        lock.part_turns[i] = ((digits[i - 1] as i32) << 9).wrapping_add(deg(247.5) as i32) as i16;
    }
    for i in 0..6 {
        lock.part_places[i] = part_place(i);
    }
}

/// Part `i`'s place: the ends at -52 and -20, the dials stacked up.
fn part_place(i: usize) -> Vector {
    let y = match i {
        0 => -52,
        5 => -20,
        _ => 398 - i as i32 * 106,
    };
    [0, y, -8320]
}

/// One frame of the dial lock: up and down choose a dial, held left and right turns it (the game's directions: the
/// direction buttons' and the left stick's, as Version 1 reads them here); the arrows by the dial chosen, the dials
/// turned toward their digits, the parts drawn (handed over), the glowing disc behind. The number the dials make once
/// shown, else 0.
fn dial_lock_frame(w: &mut World, s: &mut Services<'_>) -> i32 {
    let pad = w.input.pads.first().cloned().unwrap_or_default();
    if st(w).lock.state == 1 && step(w) == 5 {
        if pad.repeated.any(Buttons::MOVE_DOWN) {
            st(w).lock.dial = st(w).lock.dial.wrapping_add(3);
            requests::play(w, s, DIAL_CHOSEN, 0, 64);
        }
        if pad.repeated.any(Buttons::MOVE_UP) {
            st(w).lock.dial = st(w).lock.dial.wrapping_add(1);
            requests::play(w, s, DIAL_CHOSEN, 0, 64);
        }
        st(w).lock.dial &= 3;
        let dial = st(w).lock.dial as usize;
        if pad.held.any(Buttons::MOVE_LEFT) {
            requests::play(w, s, DIAL_TURNED, 0, 64);
            let digit = &mut st(w).lock.digits[dial];
            *digit = digit.wrapping_add(1);
            if *digit == 8 {
                *digit = 0;
            }
        }
        if pad.held.any(Buttons::MOVE_RIGHT) {
            requests::play(w, s, DIAL_TURNED, 0, 64);
            let digit = &mut st(w).lock.digits[dial];
            *digit = digit.wrapping_sub(1);
            if *digit == -1 {
                *digit = 7;
            }
        }
    }
    let d = st(w).lock.digits;
    st(w).lock.number = d[0] as i32 + d[1] as i32 * 10 + d[2] as i32 * 100 + d[3] as i32 * 1000;
    draw_arrows(w, s);
    turn_dials(w);
    let ticks = w.clock.ticks;
    st(w).lock.shown_at = Some(ticks);
    draw_backdrop(w, s);
    let lock = &st(w).lock;
    if lock.state == 1 { lock.number as i16 as i32 } else { 0 }
}

/// The lock's state, a frame: fading in (32 frames, the parts' lights brightening), shown (the number changed: a dial
/// turns), a dial turning (16 frames, toward its new digit the short way round). Each dial turned to its digit shown (an
/// eighth of a turn a digit), the one turning part of the way toward its digit.
fn turn_dials(w: &mut World) {
    let number = st(w).lock.number;
    let lock = &mut st(w).lock;
    let dial = lock.dial as usize;
    let mut direction = 0;
    match lock.state {
        0 => {
            lock.brightness = (lock.frames as i32 * 0xFF / 32) as u8;
            lock.frames = lock.frames.wrapping_add(1);
            if lock.frames >= 32 {
                lock.state = 1;
                lock.frames = 0;
            }
        }
        1 => {
            lock.brightness = 255;
            if lock.shown_number != number {
                lock.state = 2;
            }
            for i in 0..6 {
                lock.part_places[i] = part_place(i);
            }
        }
        2 => {
            lock.frames = lock.frames.wrapping_add(1);
            let (shown, digit) = (lock.shown_digits[dial], lock.digits[dial]);
            direction = if (shown < digit && (shown != 0 || digit != 7)) || (shown == 7 && digit == 0) { 1 } else { -1 };
            if lock.frames >= 16 {
                lock.state = 1;
                lock.frames = 0;
                lock.shown_number = number;
                lock.shown_digits = lock.digits;
                direction = 0;
            }
        }
        _ => {}
    }
    let turned = direction * ((lock.frames as i32) << 9);
    lock.part_turns[0] = deg(292.5);
    lock.part_turns[5] = deg(292.5);
    for i in 1..5 {
        let shown = lock.shown_digits[i - 1];
        let mut angle = (shown as i32) << 9;
        if shown != lock.digits[i - 1] {
            angle += turned / 16;
        }
        lock.part_turns[i] = angle.wrapping_add(deg(247.5) as i32) as i16;
    }
}

/// The point at `step` of a sixteenth of a turn on a circle of `radius` pixels round the centre.
fn on_circle(w: &World, step: i32, radius: i32) -> (i32, i32) {
    let x = maths::sin(&w.data, step << 8).wrapping_mul(radius) >> 12;
    let y = maths::cos(&w.data, step << 8).wrapping_mul(radius) >> 12;
    (x, y)
}

/// HDR's kind of light of the lock's lit disc and dial arrows (Version 1's light.rs, kind 17: the untextured added
/// shapes of map 30).
const LIGHT: &str = "lock";

/// The two arrows either side of the dial chosen, orange to red, at the screen's front.
fn draw_arrows(w: &mut World, s: &mut Services<'_>) {
    let dial = st(w).lock.dial;
    let y = -(dial.wrapping_mul(20));
    let canvas = &mut *s.canvas;
    for i in 0..2 {
        let p = |x: i32, y_: i32| crate::fade::at(canvas, x, y_);
        let corners = Corners::Three([p(-48 + 96 * i, y + 29), p(-48 + 96 * i, y + 45), p(-64 + 128 * i, y + 37)]);
        canvas.add_light(
            Draw {
                layer: 9,
                blend: Blend::Add,
                dither: true,
                kind: DrawKind(151),
                shape: Shape::Shaded { corners, rgb: [Rgb { r: 192, g: 128, b: 0 }, Rgb { r: 192, g: 128, b: 0 }, Rgb { r: 255, g: 64, b: 0 }, Rgb::default()] },
            },
            LIGHT,
        );
    }
}

/// The glowing disc behind the lock: a disc of radius 90 (16 triangles, lighter at the centre) inside a ring out to 180
/// fading to black (16 quads), additive, brightening as the lock fades in.
fn draw_backdrop(w: &mut World, s: &mut Services<'_>) {
    let (state, frames) = (st(w).lock.state, st(w).lock.frames as i32);
    let scale = |full: i32, f: i32, div: i32| if state == 0 { f * full / div } else { full };
    let centre = Rgb { r: scale(128, frames, 32) as u8, g: scale(128, frames, 32) as u8, b: scale(112, frames, 32) as u8 };
    let rim = Rgb { r: scale(98, frames, 32) as u8, g: scale(98, frames, 32) as u8, b: scale(84, frames, 32) as u8 };
    let ring = Rgb { r: scale(96, frames, 32) as u8, g: scale(96, frames, 32) as u8, b: scale(84, frames, 32) as u8 };
    let points: Vec<[(i32, i32); 4]> = (0..16).map(|i| [on_circle(w, i, 90), on_circle(w, i + 1, 90), on_circle(w, i, 180), on_circle(w, i + 1, 180)]).collect();
    let canvas = &mut *s.canvas;
    let middle = canvas.screen();
    let pt = |x: i32, y: i32| Point { x: x + (middle.width / 2) as i32, y: y + (middle.height / 2) as i32 };
    for p in &points {
        let corners = Corners::Three([pt(0, 0), pt(p[0].0, p[0].1), pt(p[1].0, p[1].1)]);
        canvas.add_light(Draw { layer: 10, blend: Blend::Add, dither: true, kind: DrawKind(152), shape: Shape::Shaded { corners, rgb: [centre, rim, rim, Rgb::default()] } }, LIGHT);
    }
    for p in &points {
        let corners = Corners::Four([pt(p[0].0, p[0].1), pt(p[1].0, p[1].1), pt(p[2].0, p[2].1), pt(p[3].0, p[3].1)]);
        canvas.add_light(Draw { layer: 10, blend: Blend::Add, dither: true, kind: DrawKind(152), shape: Shape::Shaded { corners, rgb: [ring, ring, Rgb::default(), Rgb::default()] } }, LIGHT);
    }
}

/// The ambient light under the dial lock (4.12).
const LOCK_AMBIENT: i32 = 256;
/// The first light's distance before each part; the id space of the lock's parts in the item view.
const FIRST_LIGHT_AHEAD: i32 = 20000;
const SHOWN_ID: u16 = 0x140;

/// The lock's six parts, shown in the item view on the steps its frame ran.
fn hand_over(w: &World, scene: &mut SceneFrame) {
    let MapState::Map5S01(state) = &w.maps else { return };
    let lock = &state.lock;
    if lock.shown_at != Some(w.clock.ticks) {
        return;
    }
    let shown = (0..6).map(|i| {
        let rotation = maths::rotation(&w.data, [deg(90.0) as i32, lock.part_turns[i] as i32, 0], Order::ZxyInverse);
        let scaled = rotation.map(|row| row.map(|v| (v as i64 * 2) as i32));
        let colour = engine::scene::colour_from_bytes([lock.brightness; 3]);
        let place = lock.part_places[i];
        let front = [place[0] as f32, place[1] as f32, (place[2] + FIRST_LIGHT_AHEAD) as f32];
        let n = (front[0] * front[0] + front[1] * front[1] + front[2] * front[2]).sqrt();
        let direction = if n > 0.0 { [front[0] / n, front[1] / n, front[2] / n] } else { [0.0; 3] };
        Shown {
            id: Id::of(SHOWN_ID, i as u64),
            mesh: MeshName::new(&format!("meshes/{DIAL_LOCK_MODEL}.{i}")),
            world: Transform::from_256ths(scaled, place),
            lights: vec![ItemLight { direction, colour }, ItemLight { direction: [0.0; 3], colour }],
            see_through: false,
        }
    }).collect();
    let view = items::view::view_with(w, w.view.distance as f32, LOCK_AMBIENT, shown, PICTURE_LAYER);
    scene.item_view = Some(view);
}

// ---- The light in the sky -------------------------------------------------------------------------------------------

/// The Channeling Stone used here: see the file's header.
fn channeling_stone_light(w: &mut World, s: &mut Services<'_>) {
    let time = st(w).hum_time;
    let sin = |a: i32| maths::sin(&w.data, a);
    let cos = |a: i32| maths::cos(&w.data, a);
    let (a, b) = (sin(time >> 2), sin(time >> 3));
    let pitch = a.wrapping_mul(2).wrapping_add(b).wrapping_add(sin(cos(time >> 4))) >> 8;
    let dt = w.clock.delta_time;
    st(w).hum_time = st(w).hum_time.wrapping_add(dt);
    if step(w) >= 10 {
        let loudness = st(w).hum_loudness as i32;
        let next = loudness.wrapping_sub(maths::mul_fixed(dt, q12(0.5))).max(0) as i16;
        st(w).hum_loudness = next;
        requests::update_playing(w, s, HUM as u16, 0, !((next as i32) >> 4) as u8, pitch as i8);
    } else if step(w) > 0 {
        let loudness = st(w).hum_loudness as i32;
        let next = loudness.wrapping_add(maths::mul_fixed(dt, q12(0.25))).min(q12(0.9961)) as i16;
        st(w).hum_loudness = next;
        requests::update_playing(w, s, HUM as u16, 0, !((next as i32) >> 4) as u8, pitch as i8);
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                shine::read_picture(w, s);
                script::read_track(w, s, LIGHT_TRACK);
                st(w).time = -1;
                crate::fade::fade_in_default_speed(w);
                requests::request(w, s, HUM);
                requests::update_playing(w, s, HUM as u16, 0, 255, 0);
                let state = st(w);
                state.hum_loudness = 0;
                state.hum_time = 0;
                state.jumps = 0;
                state.light_place = LIGHT_START;
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => {
            if map::chunks_loaded(w, s) {
                next_step(w);
            }
        }
        3 | 4 => {
            if s0 == 3 {
                st(w).time = 0;
                script::fade(w, events::FADE_START, true, events::FADE_CUTSCENE_BORDERS);
                script::take_track(w, s);
                resort::show_held_item(w, false);
                harry::empty_hand(w);
                resort::flashlight_on(w);
                st(w).voice_line = 0;
                next_step(w);
            }
            script::fade_auto(w, false);
        }
        5 => {
            let voice = st(w).voice_line;
            let after = events::show_spoken_message(w, s, WHAT, &VOICES, voice);
            st(w).voice_line = after;
        }
        6 => {
            let time = st(w).time;
            let time = events::advance_cutscene_timer(w, time, q12(40.0), 0, q12(30.0), true, true);
            st(w).time = time;
            draw_light(w, q12(0.5), q12(0.05), 0);
        }
        7 => {
            script::say(w, s, THAT_LIGHT);
            draw_light(w, q12(0.5), q12(0.05), 0);
        }
        8 => {
            let bone = w.harry.bones.list.get(HEAD_BONE).map(|b| b.world).unwrap_or_default();
            let data = std::sync::Arc::clone(&w.data);
            w.camera.look_from_bone(&data, &bone, [0, 0, 0], HEAD_VIEW);
            draw_light(w, q12(1.0), q12(0.1), 1);
            events::wait(w, q12(2.5), false);
        }
        9 => dart_light(w),
        10 => events::wait(w, q12(2.5), false),
        _ => {
            script::back_to_play(w, s, 0);
            script::fade(w, events::FADE_START, false, events::FADE_SCREEN_BORDERS);
            script::back_to_auto(w, true);
            set_flag(w, STONE_USED);
            events::item_command(w, s, events::ItemCommand::Add, CHANNELING_STONE, 1, false);
            resort::show_held_item(w, true);
            harry::restore_weapon(w);
            st(w).time = -1;
            requests::stop(w, s, HUM);
        }
    }
    let time = st(w).time;
    if time >= 0 {
        script::harry_on_track(w, time);
        w.harry.position[0] = w.harry.position[0].wrapping_sub(q12(20.0));
        script::camera_on_track(w, time);
        let target = [w.track.camera_target[0].wrapping_sub(q12(20.0)), w.track.camera_target[1], w.track.camera_target[2]];
        let look = [w.track.look_target[0].wrapping_sub(q12(20.0)), w.track.look_target[1], w.track.look_target[2]];
        // Still the track's placement, moved aside (`script::camera_on_track`'s, which this replaces).
        match w.track.cutscene.as_ref().map(|t| crate::camera::Along::track(t, time)) {
            Some(along) => {
                w.camera.move_along(target, None, along);
                w.camera.look_along(look, None, along);
            }
            None => {
                w.camera.move_to(target, None, true);
                w.camera.look_at(look, None, true);
            }
        }
    }
}

/// The light drawn at its place (the map's shared light drawing).
fn draw_light(w: &mut World, size: i32, glow: i32, asks: u32) {
    let at = st(w).light_place;
    shine::place(w, at, size as u16, glow as u16, asks);
}

/// The light darting about, a frame: its way through tenths of a second (still, then side to side and back as it climbs,
/// two jumps, a sweep away), at four times the speeds; past 6 s the next step.
fn dart_light(w: &mut World) {
    let dt = w.clock.delta_time;
    w.states.play_step_data[0] = w.states.play_step_data[0].wrapping_add(dt);
    let elapsed = w.states.play_step_data[0];
    let (left, right) = (q12(-1.2), q12(1.2));
    let (x_speed, z_speed) = match elapsed / q12(0.1) {
        0..=3 => (0, 0),
        4..=6 | 11..=13 | 18..=20 => (q12(-0.9), q12(1.0)),
        7..=10 | 14..=17 | 21..=24 => (right, q12(1.0)),
        tenth @ (25..=27 | 31..=33 | 37..=39 | 43..=45) => {
            if tenth == 25 && st(w).jumps == 0 {
                let state = st(w);
                state.light_place[1] = q12(-13.0);
                state.light_place[2] = q12(2.5);
                state.jumps = state.jumps.wrapping_add(1);
            }
            (left, left)
        }
        28..=30 | 34..=36 | 40..=42 => (right, left),
        tenth @ (46 | 59) => {
            if tenth == 46 && st(w).jumps == 1 {
                let state = st(w);
                state.light_place[1] = q12(-15.75);
                state.light_place[2] = q12(-12.25);
                state.jumps = state.jumps.wrapping_add(1);
            }
            (0, q12(-1.6))
        }
        47..=49 | 56..=58 => (q12(0.6), q12(-1.6)),
        50..=55 => (q12(-0.6), q12(-1.6)),
        _ => {
            next_step(w);
            (0, 0)
        }
    };
    let state = st(w);
    state.light_place[1] = state.light_place[1].wrapping_add(maths::mul_fixed(dt, x_speed * 4));
    state.light_place[2] = state.light_place[2].wrapping_add(maths::mul_fixed(dt, z_speed * 4));
    draw_light(w, q12(0.5), q12(0.05), 0);
}

// ---- World objects --------------------------------------------------------------------------------------------------

/// The place's objects named; how many enemies may be out by difficulty: 3 on easy, 4 on normal, 5 on hard.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let map_model = map::set_model_name(w, MAP_OBJECT.0);
    let lock_model = map::set_model_name(w, DIAL_LOCK_OBJECT.0);
    let common_models = resort::name_common(w);
    let state = st(w);
    state.map_model = map_model;
    state.lock_model = lock_model;
    state.common_models = common_models;
    state.time = -1;
    state.lock.dial = 3;
    w.chars.limit = match w.save.difficulty {
        -1 => 3,
        0 => 4,
        _ => 5,
    };
}

/// Each frame: the resort area's map until taken, the dial lock until opened, the pick-ups not taken.
pub fn update_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let (map_model, lock_model, common) = {
        let state = st(w);
        (state.map_model, state.lock_model, state.common_models)
    };
    // Each drawn from its chunks, and from the chunks beside too while the ground under it is drawn (decision FARTHER).
    let (a, b) = (objects::in_chunks_at((1, -2, -1, -2), (0, 0, -1, 1)), objects::in_chunks_at((1, -2, -1, -2), (1, -1, 0, 0)));
    if objects::drawn_from(w, MAP_OBJECT.1, |x, z| a(x, z) || b(x, z)) && !flag(w, MAP_TAKEN) {
        map::add_object(w, map_model, MAP_OBJECT.1, [0, 0, 0]);
    }
    if objects::drawn_from(w, DIAL_LOCK_OBJECT.1, objects::in_chunks_at((1, 2, -1, 2), (1, -2, -1, -2))) && !flag(w, DIAL_LOCK_OPEN) {
        map::add_object(w, lock_model, DIAL_LOCK_OBJECT.1, DIAL_LOCK_OBJECT.2);
    }
    objects::show_pickups(w, &common, &GROUND_PICKUPS);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn area() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The door panel's code, typed into its last four: the door opens.
    #[test]
    fn the_door_panel_code() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = area();
            st(&mut w).pressed = [NO_BUTTON; 4];
            // Buttons in the code's order.
            for &button in &PANEL_CODE {
                let (x, y) = PANEL_BUTTONS[button as usize];
                st(&mut w).cursor_x = (x as i32 - 137) * 4096;
                st(&mut w).cursor_y = (y as i32 - 97) * 4096;
                press_panel_button(&mut w, s);
            }
            assert_eq!(st(&mut w).pressed, PANEL_CODE);
            let (x, y) = PANEL_BUTTONS[11];
            st(&mut w).cursor_x = (x as i32 - 137) * 4096;
            st(&mut w).cursor_y = (y as i32 - 97) * 4096;
            press_panel_button(&mut w, s);
            assert!(flag(&w, DOOR_PANEL_OPEN));
        });
    }

    /// The door panel's and the dial lock's last step: the radio's static stopped, and its two channels set to follow no
    /// enemy, so the next radio step picks again from the nearest (Version 1's reset_radio at their end; O5).
    #[test]
    fn the_panel_and_the_lock_reset_the_radio() {
        for event in [door_panel as fn(&mut World, &mut Services<'_>), dial_lock] {
            with_services(Path::new("/nonexistent"), |s| {
                let mut w = area();
                w.sound.requests.radio_noise[0] = crate::sound::radio::Channel { previous: 3, npc: 3, nearest: 1 };
                w.sound.requests.radio_noise[1] = crate::sound::radio::Channel { previous: 5, npc: 5, nearest: 0 };
                w.states.play_steps[0] = 8;
                event(&mut w, s);
                for channel in w.sound.requests.radio_noise {
                    assert_eq!((channel.previous, channel.npc, channel.nearest), (-1, -1, -1));
                }
            });
        }
    }

    /// The panel's cursor is drawn in this place, which keeps no shared script: its picture is asked as the panel
    /// starts, and the step that moves and draws it runs.
    #[test]
    fn the_door_panel_cursor() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = area();
            door_panel(&mut w, s);
            assert!(st(&mut w).cursor_picture.is_some());
            w.states.play_steps[0] = 4;
            door_panel(&mut w, s);
            assert_eq!(w.states.play_steps[0], 4);
        });
    }

    /// The lock's lit disc and dial arrows are HDR's light of the lock's kind, every draw of them.
    #[test]
    fn the_locks_disc_and_arrows_are_hdrs_light() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = area();
            draw_backdrop(&mut w, s);
            draw_arrows(&mut w, s);
            assert_eq!(s.canvas.draws().len(), 34);
            assert_eq!(s.canvas.lights().len(), 34);
            assert!(s.canvas.lights().iter().all(|(_, kind)| *kind == "lock") && engine::hdr::KINDS.contains(&LIGHT));
        });
    }

    /// The dials make 473 when their digits read 4, 7, 3.
    #[test]
    fn the_dials() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = area();
            let lock = &mut st(&mut w).lock;
            lock.digits = [3, 7, 4, 0];
            lock.state = 1;
            lock.shown_digits = [3, 7, 4, 0];
            lock.shown_number = 473;
            assert_eq!(dial_lock_frame(&mut w, s), 473);
        });
    }

    /// The resort map comes up (its sub-step 2): the tick waits for its picture, then shows the map with its question,
    /// the world standing still under it, in that same tick (Version 1's take_paper_map waits, draws and asks there).
    #[test]
    fn the_resort_map_waits_for_its_picture() {
        fn frame(w: &mut World, s: &mut Services<'_>, f: fn(&mut World, &mut Services<'_>)) {
            s.loads.settle();
            w.files.new_frame();
            f(w, s);
            w.files.finish_in(s.loads, s.textures);
        }
        fn resumed(w: &mut World, s: &mut Services<'_>) {
            resume(w, s);
        }
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = area();
            w.states.play_steps[1] = 2;
            frame(&mut w, s, take_resort_map);
            let mut waited = 0;
            while script::waits_for_loads(&w) {
                assert!(waited < 2, "waited {waited}");
                frame(&mut w, s, resumed);
                waited += 1;
            }
            assert_eq!(w.states.play_steps[1], 3);
            assert_eq!(w.items.paper_map, Some(crate::items::PaperMapShown { map: RESORT_MAP, level: 88 }));
            assert_ne!(w.sound.requests.music_flags & crate::play::MUSIC_PAUSE, 0, "the world stands still under the map");
        });
    }
}
