// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map5_s00's own code: the sewer.
//!
//! Harry climbs down into the sewer (the game saves). Two ladders lead between its levels, each with a climb up and a climb
//! down. The Sewer key lies in the tunnels; the Sewer exit key lies in the water of a drain, marked by a shimmer on the water
//! (kept by `effects/shimmer.rs`). Taking it: a picture of the key in the drain, the question; yes, and three Hanged
//! Scratchers come for him, one jumping off the wall, one rising out of the water with a splash, one dropping from the
//! ceiling. The keys open two doors (map points 10 and 14).
//!
//! The splash: 200 drops fly up from the water and fall, each marking the cell of a grid of 41 by 81 cells (2 by 2 of
//! the game's pixels each, centred on the splash's place on screen) it is over with its brightness, which fades; the
//! grid is blurred and dims every frame, and is drawn as shaded quads whose corners take their colours from the cells'
//! brightness, added, at the splash's own depth (the game's place for it in its drawing order: what rises nearer
//! covers it). Its random draws stay in the rule's order; the hand-over reads what the step left.
//!
//! Each event function is a play state's function run once a frame through its steps, as in the other places.
//!
//! Facts: Version 2's maps/map5_s00.rs and Version 1's (their maths, branches, order and values), the place's file on the
//! player's disc (its event table's functions, the pick-ups' places, the splash's colour ramps).

use engine::Services;
use engine::scene::{self, Blend, Id};

use crate::chars::hanged_scratcher;
use crate::effects::map_fx::untextured;
use crate::effects::{flare, ids, shimmer};
use crate::events::{self, CommonPickup, FADE_AUTO, FADE_BLACK, FADE_SCREEN_BORDERS, FADE_START, FADE_WAIT, ItemCommand, PictureCommand, Walker};
use crate::maps::objects::LyingPickup;
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::resort::{self, cut_to, in_chunks};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, clear_flag, deg, flag, next_step, q12, set_flag, set_step, step};
use crate::maps::{MapState, objects};
use crate::maths::{self, Vector};
use crate::play::MUSIC_PAUSE;
use crate::sound::requests;
use crate::{World, chars, harry, map};

// ---- Story flags ----------------------------------------------------------------------------------------------------

const SEWER_KEY_TAKEN: i32 = 353;
const EXIT_KEY_TAKEN: i32 = 354;
const ARRIVED: i32 = 355;
const LADDER_1_UP: i32 = 356;
const LADDER_1_DOWN: i32 = 357;
const LADDER_2_UP: i32 = 358;
const LADDER_2_DOWN: i32 = 359;
const FLAG_360: i32 = 360;
const MAP_TAKEN: i32 = 361;
const SOUND_HEARD: i32 = 368;
const SHOTGUN_SHELLS_TAKEN: i32 = 699;
const HEALTH_DRINK_0_TAKEN: i32 = 700;
const HANDGUN_BULLETS_0_TAKEN: i32 = 701;
const RIFLE_SHELLS_TAKEN: i32 = 702;
const FIRST_AID_KIT_0_TAKEN: i32 = 703;
const FIRST_AID_KIT_1_TAKEN: i32 = 704;
const HEALTH_DRINK_1_TAKEN: i32 = 705;
const HANDGUN_BULLETS_1_TAKEN: i32 = 706;
/// A mark on the sewer's map: one Hanged Scratcher waits elsewhere once it is there.
const MAP_MARK_527: i32 = 1391;

// ---- Names ----------------------------------------------------------------------------------------------------------

const HANGED_SCRATCHER: i32 = 10;
const CREEPER: i32 = 11;
const SPAWN_0: i32 = 1;
const SPAWN_1: i32 = 2;
const SPAWN_2: i32 = 4;
const SPAWN_3: i32 = 8;
/// A Hanged Scratcher's control step for hunting Harry.
const HUNTING: u32 = 17;
/// The game's difficulties.
const EASY: i32 = -1;
const HARD: i32 = 1;
const SEWER_MAP: i32 = 13;
const ONCE_SOUND: i32 = 1585;
const SEWER_KEY: u8 = 77;
const SEWER_EXIT_KEY: u8 = 87;
const DRAINKEY_PICTURE: i32 = 1829;
const LOCKED: i32 = 12;
const UNLOCKED: i32 = 13;
const USED_SEWER_KEY: i32 = 15;
const USED_EXIT_KEY: i32 = 16;
const SEWER_KEY_HERE: i32 = 17;
const EXIT_KEY_HERE: i32 = 18;
const TAKE_MAP: i32 = 20;
const DOOR_RATTLE: i32 = 1576;
const USE_KEY: i32 = 1335;
const DOOR_UNLOCKED: i32 = 1342;
const SCRATCHERS_COME: i32 = 1575;
/// The music's mute flag.
const MUSIC_MUTE: u32 = 2;

/// The game's "the sound heard once in the sewer" place (from its file).
const SOUND_PLACE: Vector = [-376627, 0, -336691];

/// The objects: the sewer's map on the wall, the two save points; the pick-ups (the file's places).
const MAP_NAME: &str = "MAP_NEAR";
const MAP_AT: (Vector, [i16; 3]) = ([q12(41.2), q12(-0.7), q12(-48.7)], [0, deg(-100.1), 0]);
const SAVE_POINT_0: (Vector, [i16; 3]) = ([q12(40.503), q12(-0.709), q12(-48.7925)], [0, deg(5.7), 0]);
const SAVE_POINT_1: (Vector, [i16; 3]) = ([q12(-86.469), q12(-1.041), q12(-103.4905)], [0, deg(206.3), 0]);
const GROUND_PICKUPS: [LyingPickup; 8] = [
    LyingPickup { x: (1, 2, -1, 2), z: (0, 0, -1, 1), taken: SHOTGUN_SHELLS_TAKEN, model: 5, at: [239083, 0, 53780], turn: [0, 0, 0] },
    LyingPickup { x: (1, 2, -1, 2), z: (0, 0, -1, 1), taken: HEALTH_DRINK_0_TAKEN, model: 1, at: [231424, 0, 55500], turn: [0, 0, 0] },
    LyingPickup { x: (1, 2, -1, 2), z: (0, 0, -1, 1), taken: HANDGUN_BULLETS_0_TAKEN, model: 3, at: [234700, 0, 56156], turn: [0, 0, 0] },
    LyingPickup { x: (1, 2, -1, 2), z: (0, 0, -1, 1), taken: RIFLE_SHELLS_TAKEN, model: 4, at: [194027, 0, 56975], turn: [0, 0, 0] },
    LyingPickup { x: (1, -1, 0, 0), z: (1, -1, 0, 0), taken: FIRST_AID_KIT_0_TAKEN, model: 0, at: [-119152, 0, -71229], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -1, 0, 0), taken: FIRST_AID_KIT_1_TAKEN, model: 0, at: [-173711, 0, -26992], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -3, -1, -3), taken: HEALTH_DRINK_1_TAKEN, model: 1, at: [-241541, -4096, -393912], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -3, -1, -3), taken: HANDGUN_BULLETS_1_TAKEN, model: 3, at: [-249405, -4096, -394362], turn: [0, 0, 0] },
];
const PICKUPS: [Pickup; 8] = [
    Pickup { point: 38, kind: CommonPickup::ShotgunShells, flag: SHOTGUN_SHELLS_TAKEN },
    Pickup { point: 39, kind: CommonPickup::HealthDrink, flag: HEALTH_DRINK_0_TAKEN },
    Pickup { point: 40, kind: CommonPickup::HandgunBullets, flag: HANDGUN_BULLETS_0_TAKEN },
    Pickup { point: 41, kind: CommonPickup::RifleShells, flag: RIFLE_SHELLS_TAKEN },
    Pickup { point: 42, kind: CommonPickup::FirstAidKit, flag: FIRST_AID_KIT_0_TAKEN },
    Pickup { point: 43, kind: CommonPickup::FirstAidKit, flag: FIRST_AID_KIT_1_TAKEN },
    Pickup { point: 44, kind: CommonPickup::HealthDrink, flag: HEALTH_DRINK_1_TAKEN },
    Pickup { point: 45, kind: CommonPickup::HandgunBullets, flag: HANDGUN_BULLETS_1_TAKEN },
];

/// The characters on this place: the Hanged Scratchers (10) and the Creepers (11).
const CHARACTERS: &[(i32, chars::Update)] = &[(HANGED_SCRATCHER, chars::Update::HangedScratcher), (CREEPER, chars::Update::Creeper)];

/// The grid: 41 columns, 81 rows, with a row above and below held empty.
const COLUMNS: usize = 41;
const ROWS: usize = 81;
const DROPS: usize = 200;

/// The splash's colour ramps by a cell's brightness (the file's own table: red, and green with blue).
const SPLASH_RED: [u8; 256] = [
    0, 0, 1, 1, 2, 3, 3, 4, 5, 5, 6, 7, 7, 8, 9, 9,
    10, 11, 11, 12, 13, 13, 14, 15, 15, 16, 17, 17, 18, 19, 19, 20,
    21, 21, 22, 23, 23, 24, 25, 25, 26, 27, 27, 28, 29, 29, 30, 31,
    31, 32, 33, 33, 34, 35, 35, 36, 37, 37, 38, 39, 39, 40, 41, 41,
    42, 43, 43, 44, 45, 45, 46, 47, 47, 48, 49, 49, 50, 51, 51, 52,
    53, 53, 54, 55, 55, 56, 57, 57, 58, 59, 59, 60, 61, 61, 62, 63,
    63, 64, 65, 65, 66, 67, 67, 68, 69, 69, 70, 71, 71, 72, 73, 73,
    74, 74, 75, 76, 76, 77, 78, 78, 79, 80, 80, 81, 82, 82, 83, 84,
    84, 85, 86, 86, 87, 88, 88, 89, 90, 90, 91, 92, 92, 93, 94, 94,
    95, 96, 96, 97, 98, 98, 99, 100, 100, 101, 102, 102, 103, 104, 104, 105,
    106, 106, 107, 108, 108, 109, 110, 110, 111, 112, 112, 113, 114, 114, 115, 116,
    116, 117, 118, 118, 119, 120, 120, 121, 122, 122, 123, 124, 124, 125, 126, 126,
    127, 128, 128, 129, 130, 130, 131, 132, 132, 133, 134, 134, 135, 136, 136, 137,
    138, 138, 139, 140, 140, 141, 142, 142, 143, 144, 144, 145, 146, 146, 147, 148,
    149, 150, 151, 152, 153, 154, 155, 157, 158, 159, 160, 161, 162, 163, 164, 166,
    167, 168, 169, 170, 171, 172, 173, 175, 176, 177, 178, 179, 180, 181, 182, 184,
];
const SPLASH_GREEN_BLUE: [u8; 256] = [
    0, 0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6, 7, 7, 8,
    9, 9, 10, 10, 11, 11, 12, 13, 13, 14, 14, 15, 15, 16, 17, 17,
    18, 18, 19, 19, 20, 21, 21, 22, 22, 23, 23, 24, 25, 25, 26, 26,
    27, 27, 28, 29, 29, 30, 30, 31, 31, 32, 33, 33, 34, 34, 35, 35,
    36, 37, 37, 38, 38, 39, 39, 40, 41, 41, 42, 42, 43, 43, 44, 44,
    45, 46, 46, 47, 47, 48, 48, 49, 50, 50, 51, 51, 52, 52, 53, 54,
    54, 55, 55, 56, 56, 57, 58, 58, 59, 59, 60, 60, 61, 62, 62, 63,
    63, 64, 64, 65, 66, 66, 67, 67, 68, 68, 69, 70, 70, 71, 71, 72,
    72, 73, 74, 74, 75, 75, 76, 76, 77, 78, 78, 79, 79, 80, 80, 81,
    82, 82, 83, 83, 84, 84, 85, 85, 86, 87, 87, 88, 88, 89, 89, 90,
    91, 91, 92, 92, 93, 93, 94, 95, 95, 96, 96, 97, 97, 98, 99, 99,
    100, 100, 101, 101, 102, 103, 103, 104, 104, 105, 105, 106, 107, 107, 108, 108,
    109, 109, 110, 111, 111, 112, 112, 113, 113, 114, 115, 115, 116, 116, 117, 117,
    118, 119, 119, 120, 120, 121, 121, 122, 123, 123, 124, 124, 125, 125, 126, 127,
    127, 128, 129, 130, 130, 131, 132, 133, 134, 134, 135, 136, 137, 137, 138, 139,
    140, 141, 141, 142, 143, 144, 144, 145, 146, 147, 148, 148, 149, 150, 151, 152,
];

/// One drop of the splash.
#[derive(Clone, Copy, Debug, Default)]
struct Droplet {
    position: Vector,
    velocity: [i16; 3],
    brightness: i32,
    delay: i32,
}

/// The splash's work: where it is (256ths of a metre), how long before it starts, the grid (with its rows above and
/// below), the drops; and the step it was last drawn on, with its place on the game's screen (from the middle) and its
/// view depth (256ths of a metre) then.
#[derive(Clone, Debug)]
pub struct Splash {
    place: Vector,
    delay: i32,
    cells: Vec<u8>,
    drops: Vec<Droplet>,
    shown: Option<(u32, (i32, i32), i32)>,
}

impl Default for Splash {
    fn default() -> Splash {
        Splash { place: [0; 3], delay: 0, cells: vec![0; COLUMNS * (ROWS + 2)], drops: vec![Droplet::default(); DROPS], shown: None }
    }
}

// ---- The place's state ----------------------------------------------------------------------------------------------

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// The exit key cutscene's clock, from -0.5 s (4096ths of a second at 0.6 speed).
    pub clock: i32,
    /// The Hanged Scratchers' places in the characters' list.
    pub scratchers: [usize; 3],
    pub splash: Splash,
    pub map_model: usize,
    pub save_point_model: usize,
    pub common_models: [usize; 6],
}

/// The place's name.
pub const NAME: &str = "map5_s00";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    spawn: Some(set_scratcher_spawns as Hook),
    event: Some(event),
    waits_for_loads: Some(script::waits_for_loads),
    resume: Some(resume),
    hand_over: Some(hand_over),
    characters: CHARACTERS,
    ..NONE
};

crate::place_state!(Map5S00);

/// The tick resumed in the sewer map's wait for its picture.
fn resume(w: &mut World, s: &mut Services<'_>) -> bool {
    if script::resume_wait(w, s).is_none() {
        return false;
    }
    pickups::ask_about_paper_map(w, s, SEWER_MAP, TAKE_MAP);
    true
}

/// A wait for an event's fade on the screen's or the picture's fades (`speed` none: the default).
fn fade_with(w: &mut World, command: u32, fade_out: bool, kind: i32, speed: i32) {
    events::screen_fade(w, command, fade_out, kind, speed, false);
}

/// Harry put at (`x`, `y`, `z`) facing `heading`.
fn place_harry(w: &mut World, at: Vector, heading: i16) {
    w.harry.position = at;
    w.harry.rotation[1] = heading;
}

/// Harry moved up or down the ladder at `speed` (4096ths a second, down positive).
fn climb(w: &mut World, speed: i32) {
    let dt = w.clock.delta_time;
    w.harry.position[1] = w.harry.position[1].wrapping_add(maths::mul_fixed(dt, speed));
}

/// The place's event function `index` (its place in the file's list).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => door_jammed_other_sound(w, s),
        1 => door_locked(w, s),
        2 => unlock_door(w, s),
        3 => pickups::take_pickup(w, s, &PICKUPS),
        4 => events::take_item(w, s, SEWER_KEY, 1, SEWER_KEY_TAKEN, SEWER_KEY_HERE),
        5 => take_sewer_exit_key(w, s),
        6 => climb_down_into_sewer(w, s),
        7 => climb_up_ladder_1(w, s),
        8 => climb_down_ladder_1(w, s),
        9 => climb_up_ladder_2(w, s),
        10 => climb_down_ladder_2(w, s),
        11 => take_sewer_map(w, s),
        _ => {}
    }
}

/// The sewer's map: paper map 13; the wait for its picture is the tick's.
fn take_sewer_map(w: &mut World, s: &mut Services<'_>) {
    if pickups::take_paper_map(w, s, SEWER_MAP, MAP_TAKEN, TAKE_MAP) && script::begin_wait(w, s, 0) {
        pickups::ask_about_paper_map(w, s, SEWER_MAP, TAKE_MAP);
    }
}

/// "The door is jammed" with another sound (in the file's list, called by no event).
fn door_jammed_other_sound(w: &mut World, s: &mut Services<'_>) {
    let door = events::door_jammed(w);
    events::show_message_with_sound(w, s, door.message, DOOR_RATTLE, door.place);
}

/// A locked door: its message, the rattle at the event's map point.
fn door_locked(w: &mut World, s: &mut Services<'_>) {
    let at = resort::event_point(w);
    events::show_message_with_sound(w, s, LOCKED, DOOR_RATTLE, at);
}

/// A door unlocked by the event's map point: the Sewer key used up at point 10, the Sewer exit key at 14, any other
/// "unlocked".
fn unlock_door(w: &mut World, s: &mut Services<'_>) {
    let at = resort::event_point(w);
    match w.play.event.map_or(0, |e| e.map_point) {
        10 => {
            crate::items::inventory::remove(w, SEWER_KEY, 1);
            events::show_message_with_sound(w, s, USED_SEWER_KEY, USE_KEY, at);
        }
        14 => {
            crate::items::inventory::remove(w, SEWER_EXIT_KEY, 1);
            events::show_message_with_sound(w, s, USED_EXIT_KEY, USE_KEY, at);
        }
        _ => events::show_message_with_sound(w, s, UNLOCKED, DOOR_UNLOCKED, at),
    }
}

/// The Sewer exit key in the drain: see the file's header.
fn take_sewer_exit_key(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                st(w).clock = q12(-0.5);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => events::play_to_end(w, Walker::Harry, pickups::BEND_DOWN),
        3 | 4 => {
            if s0 == 3 {
                script::fade(w, FADE_START, true, FADE_BLACK);
                next_step(w);
            }
            script::fade(w, FADE_WAIT, true, FADE_BLACK);
        }
        5 => {
            w.sound.requests.music_flags |= MUSIC_PAUSE;
            events::picture(w, s, PictureCommand::Auto, DRAINKEY_PICTURE, false);
        }
        6..=8 => {
            if s0 == 6 {
                script::fade(w, FADE_START, false, FADE_BLACK);
                next_step(w);
            }
            if s0 <= 7 {
                next_step(w);
            }
            events::draw_picture(w, s);
            script::fade(w, FADE_WAIT, false, FADE_BLACK);
        }
        9 => {
            events::draw_picture(w, s);
            events::set_silent_yes(w, true);
            script::ask(w, s, EXIT_KEY_HERE, 10, 11);
        }
        10 | 11 => {
            if s0 == 10 {
                set_flag(w, EXIT_KEY_TAKEN);
                events::item_command(w, s, ItemCommand::Add, SEWER_EXIT_KEY, 1, false);
                w.harry.position[0] = q12(-92.0);
                w.harry.position[2] = q12(7.7);
                w.harry.rotation[1] = 0;
                for i in 0..3 {
                    let place = chars::spawn(w, HANGED_SCRATCHER, i, q12(-93.3), q12(7.1), deg(180.0), (18 + i) as u32).unwrap_or(0);
                    st(w).scratchers[i as usize] = place;
                }
                if w.save.difficulty != EASY {
                    chars::spawn(w, HANGED_SCRATCHER, 14, q12(-94.3), q12(-5.5), 0, 7);
                }
                w.events.borders.step = events::BORDERS_SHOWN;
                requests::play(w, s, SCRATCHERS_COME, 0, 128);
                next_step(w);
            }
            events::fade_out_picture(w, s, 0, 0);
        }
        12 => events::branch_on_flag(w, EXIT_KEY_TAKEN, 13, 16, false),
        13 | 14 => {
            if s0 == 13 {
                cut_to(w, [q12(-88.04), q12(-1.29), q12(6.26)], [q12(-91.77), q12(-0.89), q12(7.63)]);
                w.environment.attachment.strength = q12(2.0) as i16;
                next_step(w);
                start_splash(w, [q12(-91.3), q12(0.3), q12(8.5)]);
            }
            let dt = w.clock.delta_time;
            let time = st(w).clock;
            if time < q12(1.5) && time.wrapping_add(dt) > q12(1.5) {
                script::animate(w, Walker::Harry, 114);
            }
            st(w).clock = st(w).clock.wrapping_add(maths::mul_fixed(dt, q12(0.6)));
            let time = st(w).clock;
            let entering = if time > q12(3.55) {
                next_step(w);
                None
            } else if time > q12(2.5) {
                Some(2)
            } else if time > q12(1.25) {
                Some(1)
            } else if time > q12(-0.1) {
                Some(0)
            } else {
                None
            };
            if let Some(i) = entering {
                let place = st(w).scratchers[i];
                if let Some(c) = w.chars.list.get_mut(place) {
                    hanged_scratcher::start_entrance(c);
                }
            }
            update_splash(w);
        }
        15 => {
            script::back_to_auto(w, true);
            w.environment.attachment.strength = q12(1.0) as i16;
            script::fade(w, FADE_START, false, FADE_SCREEN_BORDERS);
            let places = [(q12(-0.1878), q12(0.245), deg(112.5)), (q12(1.8128), q12(0.799), deg(180.0)), (q12(0.6531), q12(-1.2493), deg(0.0))];
            for (i, (dx, dz, heading)) in places.into_iter().enumerate() {
                let place = st(w).scratchers[i];
                if let Some(c) = w.chars.list.get_mut(place) {
                    c.control_state = 0;
                    c.state_step = HUNTING as u8;
                    c.position[0] = c.position[0].wrapping_add(dx);
                    c.position[2] = c.position[2].wrapping_add(dz);
                    c.rotation[1] = heading;
                }
            }
            w.harry.position[2] = w.harry.position[2].wrapping_add(q12(-1.2));
            script::back_to_play(w, s, 1);
        }
        16 => events::play_to_end(w, Walker::Harry, pickups::STAND_UP),
        _ => script::back_to_play(w, s, 0),
    }
}

/// Where the Hanged Scratchers wait: with the exit key taken, those of spawn points 0-2, 11 (not on Easy), 12 (moved once
/// the map has mark 527) and 13; with the Sewer key taken, the one of point 6.
fn set_scratcher_spawns(w: &mut World, _s: &mut Services<'_>) {
    if flag(w, EXIT_KEY_TAKEN) {
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 0, SPAWN_1 | SPAWN_2);
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 1, SPAWN_1 | SPAWN_2);
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 2, SPAWN_1 | SPAWN_2);
        if w.save.difficulty != EASY {
            chars::set_spawn_flags(w, HANGED_SCRATCHER, 11, SPAWN_1 | SPAWN_2);
        }
        if flag(w, MAP_MARK_527) {
            chars::move_spawn(w, HANGED_SCRATCHER, 12, q12(-90.3), q12(-92.9));
        }
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 12, SPAWN_1 | SPAWN_2);
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 13, SPAWN_1 | SPAWN_2);
    }
    if flag(w, SEWER_KEY_TAKEN) {
        chars::set_spawn_flags(w, HANGED_SCRATCHER, 6, SPAWN_0 | SPAWN_3);
    }
}

// ---- The ladders ----------------------------------------------------------------------------------------------------

/// Harry climbs down into the sewer, at the first ladder (3.8 s, the picture fading in and out), and the game saves with
/// him at the ladder's foot. Skipped (steps 1-2): a fade in at once, the same end.
fn climb_down_into_sewer(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 0 && step(w) < 3 && script::skip_pressed(w) {
        crate::fade::fade_in_default_speed(w);
        crate::end_play_steps(w);
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                place_harry(w, [q12(56.789), q12(-2.02), q12(60.02)], deg(-90.0));
                resort::flashlight_on(w);
                cut_to(w, [q12(58.49), q12(1.18), q12(59.07)], [q12(56.67), q12(-2.3), q12(59.86)]);
                script::animate(w, Walker::Harry, 88);
                fade_with(w, FADE_START, false, FADE_BLACK, q12(1.5));
                next_step(w);
            }
            climb(w, q12(0.4));
            events::wait(w, q12(3.8), false);
        }
        2 => {
            fade_with(w, FADE_AUTO, true, FADE_BLACK, q12(1.5));
            climb(w, q12(0.4));
        }
        _ => {
            script::back_to_play(w, s, 1);
            place_harry(w, [q12(16.7), 0, q12(52.0)], deg(90.0));
            script::back_to_auto(w, true);
            script::fade(w, FADE_START, false, FADE_BLACK);
            set_flag(w, ARRIVED);
            crate::saves::autosave(w);
        }
    }
}

/// A ladder climbed: Harry stops, a fade out (`hold` waits a second more in the dark), Harry put on the ladder at `start`
/// facing -90 degrees with the camera at `eye` looking at `target`, his climbing animation `animation`; he climbs at
/// `speed` for 3.8 s (then `speed2` as the picture fades out). `muted` keeps the music muted. Skipped (steps 1-5): a fade
/// in at once, the end. True once its steps are done.
#[allow(clippy::too_many_arguments)]
fn climb_ladder(
    w: &mut World,
    s: &mut Services<'_>,
    hold: bool,
    muted: bool,
    fade_first: bool,
    start: Vector,
    eye: Vector,
    target: Vector,
    animation: i32,
    speed: (i32, i32),
) -> bool {
    if step(w) > 0 && step(w) < 6 && script::skip_pressed(w) {
        crate::fade::fade_in_default_speed(w);
        crate::end_play_steps(w);
    }
    if muted {
        w.sound.requests.music_flags |= MUSIC_MUTE;
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                if fade_first {
                    script::fade(w, FADE_START, true, FADE_BLACK);
                } else {
                    crate::fade::fade_in_default_speed(w);
                }
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => {
            script::fade(w, FADE_WAIT, true, FADE_BLACK);
            if hold && step(w) == 2 {
                let raw = w.clock.delta_time_raw;
                w.states.play_step_data[0] = w.states.play_step_data[0].wrapping_add(raw);
                if w.states.play_step_data[0] > q12(1.0) {
                    set_step(w, 3);
                }
            }
        }
        3 | 4 => {
            if s0 == 3 {
                place_harry(w, start, deg(-90.0));
                resort::flashlight_on(w);
                cut_to(w, eye, target);
                script::animate(w, Walker::Harry, animation);
                fade_with(w, FADE_START, false, FADE_BLACK, q12(1.5));
                next_step(w);
            }
            climb(w, speed.0);
            events::wait(w, q12(3.8), false);
        }
        5 => {
            fade_with(w, FADE_AUTO, true, FADE_BLACK, q12(1.5));
            climb(w, speed.1);
        }
        _ => return true,
    }
    false
}

/// Harry climbs up the first ladder.
fn climb_up_ladder_1(w: &mut World, s: &mut Services<'_>) {
    let start = [q12(56.773), q12(-1.444), q12(60.036)];
    if climb_ladder(w, s, true, false, true, start, [q12(57.29), q12(-0.86), q12(59.36)], [q12(55.07), q12(-4.0), q12(60.29)], 87, (q12(-0.4), q12(-0.4))) {
        script::back_to_play(w, s, 1);
        set_flag(w, LADDER_1_UP);
        clear_flag(w, LADDER_1_DOWN);
    }
}

/// Harry climbs down the first ladder.
fn climb_down_ladder_1(w: &mut World, s: &mut Services<'_>) {
    let start = [q12(56.769), q12(-2.07), q12(60.012)];
    if climb_ladder(w, s, true, false, true, start, [q12(57.09), q12(-5.76), q12(60.59)], [q12(55.96), q12(-2.01), q12(59.78)], 88, (q12(0.4), q12(0.4))) {
        script::back_to_play(w, s, 1);
        set_flag(w, LADDER_1_DOWN);
        clear_flag(w, LADDER_1_UP);
    }
}

/// Harry climbs up the second ladder, the music muted.
fn climb_up_ladder_2(w: &mut World, s: &mut Services<'_>) {
    let start = [q12(-22.234), q12(-1.734), q12(60.508)];
    if climb_ladder(w, s, false, true, true, start, [q12(-20.39), q12(-3.84), q12(63.99)], [q12(-22.56), q12(-2.83), q12(60.78)], 87, (q12(-0.4), q12(-0.4))) {
        script::back_to_play(w, s, 0);
        set_flag(w, LADDER_2_UP);
        clear_flag(w, LADDER_2_DOWN);
    }
}

/// Harry climbs down the second ladder (no fade out first; a little slower until the picture fades out).
fn climb_down_ladder_2(w: &mut World, s: &mut Services<'_>) {
    let start = [q12(-22.245), q12(-2.439), q12(60.488)];
    if climb_ladder(w, s, false, false, false, start, [q12(-21.29), q12(-0.04), q12(62.13)], [q12(-22.91), q12(-3.23), q12(60.34)], 88, (q12(0.37), q12(0.4))) {
        script::back_to_play(w, s, 0);
        clear_flag(w, FLAG_360);
        clear_flag(w, LADDER_2_UP);
        set_flag(w, LADDER_2_DOWN);
    }
}

// ---- The splash -----------------------------------------------------------------------------------------------------

/// Starts the splash at `at` (4096ths) in 2.4 s: the grid cleared, the drops set; the game's random draws in its order.
fn start_splash(w: &mut World, at: Vector) {
    let splash = &mut st(w).splash;
    splash.place = at.map(|v| v >> 4);
    splash.delay = q12(2.4);
    splash.cells.iter_mut().for_each(|c| *c = 0);
    for i in 0..DROPS {
        let random = |w: &mut World| w.random.next_15_bits();
        let delay = (random(w) as u32 % 4915) as i32;
        let angle = random(w);
        let sine = maths::sin(&w.data, angle);
        let up = if sine < 0 { sine } else { -sine };
        let out = maths::cos(&w.data, angle);
        let direction = random(w);
        let x = maths::sin(&w.data, direction).wrapping_mul(out) >> 12;
        let z = maths::cos(&w.data, direction).wrapping_mul(out) >> 12;
        let velocity = [maths::mul_fixed(x, q12(1.8)) as i16, maths::mul_fixed(up, q12(4.4)) as i16, maths::mul_fixed(z, q12(1.8)) as i16];
        st(w).splash.drops[i] = Droplet { position: [0; 3], velocity, brightness: 255, delay };
    }
}

/// The splash's frame after its delay: its place on screen and its depth, the drops moved, the grid blurred; drawn
/// this step (`hand_over`).
fn update_splash(w: &mut World) {
    let dt = w.clock.delta_time;
    if st(w).splash.delay > 0 {
        st(w).splash.delay = st(w).splash.delay.wrapping_sub(dt);
        return;
    }
    let place = st(w).splash.place;
    let origin = w.view.view_of(&crate::maths::Transform { rotation: IDENTITY, translation: place });
    let seen = w.view.see_view(origin.translation);
    let screen = (seen.x, seen.y);
    for i in 0..DROPS {
        let drop = st(w).splash.drops[i];
        if drop.delay < 0 {
            let [x, y, z] = drop.position;
            let point = [x >> 8, y >> 8, z >> 8];
            let turned = maths::rotate(&origin.rotation, point);
            let v = [turned[0].wrapping_add(origin.translation[0]), turned[1].wrapping_add(origin.translation[1]), turned[2].wrapping_add(origin.translation[2])];
            let seen = w.view.see_view(v);
            mark_cell(&mut st(w).splash.cells, seen.x, seen.y, drop.brightness, screen);
            let moved = [
                x.wrapping_add(drop.velocity[0] as i32),
                y.wrapping_add(drop.velocity[1] as i32).wrapping_add(q12(1.2)),
                z.wrapping_add(drop.velocity[2] as i32),
            ];
            let drop = &mut st(w).splash.drops[i];
            drop.position = moved;
            drop.brightness = drop.brightness.wrapping_sub(20).max(0);
        } else {
            st(w).splash.drops[i].delay = drop.delay.wrapping_sub(dt);
        }
    }
    blur(w);
    st(w).splash.shown = Some((w.clock.ticks, screen, origin.translation[2]));
}

/// The identity turn.
const IDENTITY: maths::Matrix = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];

/// The cell under (`x`, `y`) marked with `brightness`, if it is inside the grid (not its first row or column).
fn mark_cell(cells: &mut [u8], x: i32, y: i32, brightness: i32, screen: (i32, i32)) {
    let column = x.wrapping_add(41).wrapping_sub(screen.0) as i16;
    let row = y.wrapping_add(81).wrapping_sub(screen.1) as i16;
    let column = (column.wrapping_add(if column > 0 { 1 } else { -1 }) as i32 / 2) as i16 as i32;
    let row = (row.wrapping_add(if row > 0 { 1 } else { -1 }) as i32 / 2) as i16 as i32;
    if column > 0 && column < COLUMNS as i32 && row > 0 && row < ROWS as i32 {
        cells[COLUMNS * (row as usize + 1) + column as usize] = brightness as u8;
    }
}

/// The grid blurred in place, each cell a quarter of its four neighbours' sum less 3 (the original's order of resets:
/// the first column's sum keeps only the cell below, the last's likewise), and one in 4096 put out at random.
fn blur(w: &mut World) {
    let mut cells = std::mem::take(&mut st(w).splash.cells);
    for i in 0..ROWS {
        let row = COLUMNS * (i + 1);
        for j in 0..COLUMNS {
            let mut sum = cells[row + j - COLUMNS] as i32;
            if j == 0 {
                sum = 0;
            } else {
                sum += cells[row + j - 1] as i32;
            }
            if j == COLUMNS - 1 {
                sum = 0;
            } else {
                sum += cells[row + j + 1] as i32;
            }
            sum += cells[row + j + COLUMNS] as i32;
            let value = (sum >> 2) - 3;
            cells[row + j] = if value <= 0 { 0 } else { value as u8 };
            if (w.random.next_15_bits() as u32) % 4096 == 0 {
                cells[row + j] = 0;
            }
        }
    }
    st(w).splash.cells = cells;
}

/// The splash handed over on the step its rules drew it: a shaded quad per 2 by 2 of the game's pixels whose four
/// corners aren't all black, added, the quads' diagonals alternating, on the plane facing the camera at the splash's
/// depth (Version 1's maps/map5_s00.rs `draw_splash` links them there in its drawing order).
fn hand_over(w: &World, scene: &mut scene::Frame) {
    let MapState::Map5S00(state) = &w.maps else { return };
    let Some((tick, screen, depth)) = state.splash.shown else { return };
    if tick != w.clock.ticks || depth <= 0 {
        return;
    }
    let cells = &state.splash.cells;
    let colour = |column: i32, row: i32| {
        let n = cells[COLUMNS * (row as usize + 1) + column as usize] as usize;
        [SPLASH_RED[n], SPLASH_GREEN_BLUE[n], SPLASH_GREEN_BLUE[n]]
    };
    let (left, top) = (screen.0 - 41, screen.1 - 81);
    let at = |x: i32, y: i32| flare::on_plane(&w.view, depth, x, y);
    for i in 1..ROWS as i32 {
        let mut above = colour(0, i - 1);
        let mut here = colour(0, i);
        for j in 1..COLUMNS as i32 {
            let (above_left, left_colour) = (above, here);
            above = colour(j, i - 1);
            here = colour(j, i);
            if above_left == [0; 3] && above == [0; 3] && left_colour == [0; 3] && here == [0; 3] {
                continue;
            }
            let (x, y) = (left + j * 2, top + i * 2);
            let (corners, colours) = if (j + i) & 1 != 0 {
                ([at(x, y), at(x + 2, y), at(x, y + 2), at(x + 2, y + 2)], [above_left, above, left_colour, here])
            } else {
                ([at(x + 2, y), at(x, y), at(x + 2, y + 2), at(x, y + 2)], [above, above_left, here, left_colour])
            };
            scene.hand_item(untextured(Id::of(ids::SEWER_SPLASH, (i * COLUMNS as i32 + j) as u64), corners, colours, Blend::Add));
        }
    }
}

// ---- World objects --------------------------------------------------------------------------------------------------

/// The place's objects named; the exit key's shimmer started; the Creepers' points by difficulty; how many enemies may be
/// out; the common pick-ups' models.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let map_model = map::set_model_name(w, MAP_NAME);
    shimmer::start(w);
    let save_point_model = map::set_model_name(w, resort::SAVE_POINT);
    let difficulty = w.save.difficulty;
    if difficulty == EASY {
        for point in [0, 1, 4, 7, 12] {
            chars::set_spawn_flags(w, CREEPER, point, 0);
        }
        w.chars.limit = 3;
    } else if difficulty == HARD {
        chars::set_spawn_flags(w, CREEPER, 5, SPAWN_2 | SPAWN_3);
        chars::set_spawn_flags(w, CREEPER, 6, SPAWN_2 | SPAWN_3);
        chars::set_spawn_flags(w, CREEPER, 7, 0);
        chars::set_spawn_flags(w, CREEPER, 8, SPAWN_0 | SPAWN_2 | SPAWN_3);
        chars::set_spawn_flags(w, CREEPER, 9, SPAWN_0 | SPAWN_2 | SPAWN_3);
        w.chars.limit = 4;
    } else {
        w.chars.limit = 4;
    }
    let common_models = resort::name_common(w);
    let state = st(w);
    state.map_model = map_model;
    state.save_point_model = save_point_model;
    state.common_models = common_models;
}

/// Each frame, by the 40 m chunk Harry is in: the sewer's map until taken and the save point by it; the other save point;
/// once the exit key is taken, a sound heard once anywhere when Harry first goes north of z -66 m in its chunk. Then the
/// pick-ups not taken.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    let (map_model, save_point, common) = {
        let state = st(w);
        (state.map_model, state.save_point_model, state.common_models)
    };
    // Each drawn from its chunk, and from the chunks beside too while the ground under it is drawn (decision FARTHER).
    let by_map = objects::in_chunks_at((1, 2, -1, 2), (1, -2, -1, -2));
    if !flag(w, MAP_TAKEN) && objects::drawn_from(w, MAP_AT.0, &by_map) {
        map::add_object(w, map_model, MAP_AT.0, MAP_AT.1);
    }
    if objects::drawn_from(w, SAVE_POINT_0.0, &by_map) {
        map::add_object(w, save_point, SAVE_POINT_0.0, SAVE_POINT_0.1);
    }
    if objects::drawn_from(w, SAVE_POINT_1.0, objects::in_chunks_at((1, -3, -1, -3), (1, -3, -1, -3))) {
        map::add_object(w, save_point, SAVE_POINT_1.0, SAVE_POINT_1.1);
    }
    if in_chunks(w, (1, -3, -1, -3), (1, -2, -1, -2)) && !flag(w, SOUND_HEARD) && flag(w, EXIT_KEY_TAKEN) && w.harry.position[2] < q12(-66.0) {
        requests::play_at(w, s, ONCE_SOUND, SOUND_PLACE, 255, requests::ANY_DISTANCE);
        set_flag(w, SOUND_HEARD);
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

    fn sewer() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The event table's functions past the last do nothing.
    #[test]
    fn functions_past_the_end() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = sewer();
            event(&mut w, s, 12);
            assert!(!w.harry.control_disabled);
        });
    }

    /// A cell is marked once: its neighbours blur it and it fades, each cell clamped to none; the grid's edges stay
    /// outside what a mark reaches.
    #[test]
    fn the_splash_cells() {
        let mut cells = vec![0u8; COLUMNS * (ROWS + 2)];
        mark_cell(&mut cells, 0, 0, 200, (0, 0));
        assert_eq!(cells[COLUMNS * 42 + 21], 200);
        let mut w = sewer();
        st(&mut w).splash.cells = cells;
        blur(&mut w);
        assert_eq!(st(&mut w).splash.cells[COLUMNS * 42 + 20], 47);
        assert_eq!(st(&mut w).splash.cells[COLUMNS * 42 + 21], 20);
    }

    /// The splash's colour ramp starts black: nothing added where nothing is marked.
    #[test]
    fn the_ramp_starts_black() {
        assert_eq!((SPLASH_RED[0], SPLASH_GREEN_BLUE[0]), (0, 0));
        assert_eq!((SPLASH_RED[255], SPLASH_GREEN_BLUE[255]), (184, 152));
    }

    /// The sewer map comes up (its sub-step 2): the tick waits for its picture, then shows the map with its question,
    /// the world standing still under it, in that same tick (Version 1's take_paper_map waits, draws and asks there).
    #[test]
    fn the_sewer_map_waits_for_its_picture() {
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
            let mut w = sewer();
            w.states.play_steps[1] = 2;
            frame(&mut w, s, take_sewer_map);
            let mut waited = 0;
            while script::waits_for_loads(&w) {
                assert!(waited < 2, "waited {waited}");
                frame(&mut w, s, resumed);
                waited += 1;
            }
            assert_eq!(w.states.play_steps[1], 3);
            assert_eq!(w.items.paper_map, Some(crate::items::PaperMapShown { map: SEWER_MAP, level: 88 }));
            assert_ne!(w.sound.requests.music_flags & crate::play::MUSIC_PAUSE, 0, "the world stands still under the map");
        });
    }
}
