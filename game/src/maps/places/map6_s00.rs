// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map6_s00's own code: the resort town's streets, where reality becomes the nightmare.
//!
//! As Harry comes in, the ground cracks open around him and the rain comes, the last frame drawn over the picture, a
//! rumble, two sounds swelling. The place's objects are a window, the door of a building (open or shut by the story) and
//! three pick-ups.
//!
//! Facts: Version 2's maps/map6_s00.rs and Version 1's (their maths, branches, order and values), the place's file on
//! the player's disc (its event table's functions, the character kinds, the pick-ups' places, the voice commands).
//!
//! The cracking ground: a 17 by 17 grid of points a metre apart where the street opens, each going from the street
//! through three stages of crumbling at its own time (`CRACK_TIMES`, the file's table), drawn each frame of the scene as
//! up to five layers of quads from the ground's picture (`records::pictures3d::GROUND_CRACKS`, a layer per stage's
//! colours), lit by the world's light there, added to the picture.

use engine::Services;
use engine::scene::{Blend, Id, Shape, place_from_256ths};

use crate::chars::{self, Update};
use crate::chars::twinfeeler::dirt::shade_up;
use crate::effects::map_fx::item;
use crate::effects::shine;
use crate::environment::Attachment;
use crate::events::{self, CommonPickup, FADE_AUTO, FADE_BLACK, FADE_SCREEN_BORDERS, FADE_START, Walker};
use crate::harry;
use crate::maps::objects::{self, LyingPickup};
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, clear_flag, flag, q12, set_flag, step};
use crate::maps::{self, MapState};
use crate::maths::{self, Vector};
use crate::physics::FLAG_OBJECTS;
use crate::play::SESSION_CUTSCENE;
use crate::records::pictures3d::GROUND_CRACKS;
use crate::sound::requests;
use crate::{World, map, saves};

// ---- Story flags ----------------------------------------------------------------------------------------------------

/// The game saved once 403 is set; the ground opened; set during the scene (413 as Harry stumbles, 414 while the ground
/// falls away, 415 at the end); the building's door open; the flashlight to turn on as the place starts. The pick-ups
/// taken.
const SAVED: i32 = 401;
const GROUND_OPENED: i32 = 402;
const FLAG_403: i32 = 403;
const FLAG_413: i32 = 413;
const GROUND_FALLING: i32 = 414;
const FLAG_415: i32 = 415;
const DOOR_OPEN: i32 = 424;
const FLASHLIGHT_ON_ENTRY: i32 = 428;
const DRINK_TAKEN: i32 = 719;
const SHELLS_TAKEN: i32 = 720;
const FIRST_AID_KIT_TAKEN: i32 = 721;

// ---- The code's own values, read from the map's file ----------------------------------------------------------------

/// The scene's track and the voice commands of its spoken messages.
const NIGHTMARE_TRACK: &str = "cutscenes/RSU";
const VOICES: [u16; 4] = [4544, 4564, 4566, 4555];

/// The scene's two sounds (swelling) and the sound command that ends a cutscene's sounds.
const FIRST_SOUND: i32 = 1522;
const SECOND_SOUND: i32 = 1599;
const CUTSCENE_SOUNDS_END: i32 = 19;

/// The scene's step the skip button jumps to.
const SKIPPED: i32 = 19;

/// When each of the ground's 17 by 17 points starts and ends crumbling, in quarters of the crack time (the file's table:
/// a row for each x, the points along z in it).
#[rustfmt::skip]
const CRACK_TIMES: [[(i16, i16); 17]; 17] = [
    [(113, 6144), (256, 5499), (676, 5581), (1044, 5929), (820, 6256), (994, 6481), (1505, 6799), (1761, 6789), (1822, 7096), (984, 6114), (1484, 6215), (891, 6410), (687, 6164), (1249, 5663), (932, 5663), (953, 5745), (605, 5458)],
    [(912, 5981), (728, 5848), (799, 6216), (1475, 6860), (1955, 6308), (1556, 6891), (2273, 7229), (2109, 7249), (2140, 6983), (1792, 7290), (1556, 6676), (1229, 6768), (1536, 6278), (1853, 7014), (1434, 6288), (1076, 6676), (1014, 5929)],
    [(1690, 6810), (2129, 6677), (1639, 7158), (1967, 7424), (1936, 7158), (1977, 6810), (2744, 7710), (2222, 7710), (2580, 8110), (2058, 7997), (2273, 7495), (1680, 6943), (2488, 7536), (1782, 7393), (1905, 6759), (2191, 6534), (1833, 6759)],
    [(2141, 6943), (2120, 6912), (2693, 7578), (2274, 8058), (2141, 8161), (3092, 8140), (2509, 7690), (2826, 8038), (3092, 7976), (3164, 7751), (2417, 7966), (2846, 7864), (2161, 7629), (2223, 7578), (2253, 7772), (1956, 7312), (2448, 7731)],
    [(2939, 7967), (2540, 7977), (2765, 7814), (2448, 8100), (3032, 8172), (2970, 7834), (3143, 8325), (3430, 8908), (3921, 8427), (3911, 8622), (3758, 8509), (3297, 8273), (3276, 7824), (3440, 7824), (2550, 8059), (2776, 8018), (3123, 8202)],
    [(3144, 7977), (3676, 8664), (3758, 8970), (3819, 8182), (3564, 8305), (3901, 8489), (4075, 9256), (4044, 8734), (4116, 8980), (3737, 9021), (3635, 8592), (4075, 8867), (3655, 8674), (3093, 8960), (3185, 8448), (3144, 8714), (3052, 8387)],
    [(3288, 8571), (3359, 8397), (4280, 9277), (4321, 9308), (3922, 9533), (3820, 9574), (4587, 8950), (4321, 9053), (4997, 9728), (4076, 9359), (4004, 9881), (4035, 9615), (3625, 8766), (4280, 9176), (3677, 9267), (3666, 8909), (3410, 9267)],
    [(4117, 9554), (4127, 9155), (4189, 9595), (4689, 9503), (4568, 9861), (4782, 9554), (4383, 10321), (5017, 10424), (4608, 10229), (5171, 10137), (5191, 9748), (5222, 9902), (4792, 9809), (4056, 9206), (4608, 9891), (3994, 9073), (4219, 9677)],
    [(5049, 10240), (4803, 9698), (4578, 9964), (4619, 10311), (4885, 10598), (5447, 10659), (5601, 10844), (4977, 10997), (6021, 10362), (5273, 10118), (5713, 10506), (5345, 10629), (5304, 10056), (5498, 9872), (5171, 9810), (4916, 9728), (4864, 9544)],
    [(4803, 10281), (5551, 10589), (4998, 10537), (5376, 10578), (5151, 10854), (5315, 10496), (5959, 11243), (6072, 11438), (5877, 11581), (6400, 10823), (5571, 10548), (6164, 10712), (5816, 10772), (5141, 10578), (5672, 10159), (5662, 10813), (4895, 10046)],
    [(5827, 11111), (5284, 11294), (6093, 11448), (6266, 11550), (6032, 11264), (6686, 11868), (6799, 11049), (6584, 11929), (6144, 11458), (6789, 11929), (6277, 11468), (6707, 11796), (6246, 11745), (5878, 10783), (6256, 11366), (6063, 11193), (5202, 11304)],
    [(5745, 11500), (6360, 11643), (6063, 11847), (6042, 11909), (6360, 11705), (6349, 12072), (7342, 12482), (6737, 12226), (6636, 12113), (6686, 12339), (6881, 12042), (7116, 11909), (7075, 11531), (6206, 11806), (6626, 11725), (6676, 11736), (6441, 11715)],
    [(6861, 12227), (6677, 12410), (6800, 12217), (6554, 11981), (7015, 12002), (6800, 12748), (7025, 12053), (7485, 12574), (7464, 13076), (7843, 13086), (7618, 12728), (6923, 12094), (7598, 12135), (7331, 12207), (7434, 12258), (6872, 11613), (7148, 12268)],
    [(6872, 12790), (7363, 12237), (7884, 12237), (7997, 13045), (7435, 13086), (7650, 12452), (7558, 12647), (8028, 12719), (7650, 13168), (8304, 13619), (7680, 13025), (8069, 13045), (7609, 12585), (7353, 12340), (7527, 12698), (7220, 12626), (7537, 11981)],
    [(7936, 12616), (7455, 12831), (7834, 13118), (8499, 12954), (8601, 13783), (8796, 13363), (8867, 13711), (8652, 13721), (8837, 14213), (8121, 13783), (8284, 13138), (8744, 13312), (8141, 12841), (7568, 13404), (8243, 13352), (7486, 12995), (8141, 12524)],
    [(7916, 13763), (8162, 13987), (8612, 13087), (8182, 13548), (8724, 13425), (8816, 14274), (8438, 13743), (9175, 13834), (9390, 14336), (8960, 14643), (9072, 13620), (8694, 13446), (8714, 14274), (8377, 13364), (8857, 13712), (8551, 13005), (8684, 13528)],
    [(8469, 13794), (9012, 14070), (8960, 13988), (8817, 14142), (9687, 14663), (9267, 14643), (9349, 14878), (9267, 14899), (9461, 14581), (9830, 15175), (9155, 14653), (9748, 14469), (9625, 14479), (8704, 14356), (9359, 13640), (9287, 13988), (8571, 13712)],
];

/// The side of a layer's tile in the ground's picture, less one; the width of one of the picture's three parts.
const TILE: i32 = 0x2F;
const PART: i32 = 256;
/// How much farther than it lies the game sorts a quad of the ground (128 of its depth's 256ths): what stands on it is
/// drawn over it.
const GROUND_FARTHER: f32 = 0.5;
/// The quads' id kind.
pub(crate) const GROUND_ID: u16 = 97;

/// The window, the door's two halves open, the door shut, as named and placed.
const WINDOW: (&str, Vector) = ("WINDOW_H", [q12(-155.0), q12(3.0), q12(20.0)]);
const DOOR_OPEN_1: (&str, Vector) = ("DROPEN1_", [q12(-190.5), 0, q12(132.5)]);
const DOOR_OPEN_2: (&str, Vector) = ("DROPEN2_", [q12(-190.5), q12(-0.05), q12(132.214)]);
const DOOR_SHUT: (&str, Vector) = ("DRCLOSE_", [q12(-189.5), 0, q12(132.5)]);

/// The common pick-ups' models, in the game's order.
const COMMON_MODELS: [&str; 6] = ["AIDKIT_N", "DRINK_NE", "AMPULE_N", "BULLET_N", "SHELL_NE", "SHOT_NEA"];
/// The pick-ups lying on the ground: the drink, the shells, the first aid kit (the file's places, each its model).
const GROUND_PICKUPS: [LyingPickup; 3] = [
    LyingPickup { x: (1, -2, -1, -2), z: (1, 4, -1, 4), taken: DRINK_TAKEN, model: 1, at: [-182517, 0, 586956], turn: [0, 0, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, 4, -1, 4), taken: SHELLS_TAKEN, model: 5, at: [-177643, 0, 583434], turn: [0, 0, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, -2, -1, -2), taken: FIRST_AID_KIT_TAKEN, model: 0, at: [-671088, 8192, -312565], turn: [0, 0, 0] },
];

/// The pick-ups lying about, by map point (22-24).
const PICKUPS: [Pickup; 3] = [
    Pickup { point: 22, kind: CommonPickup::HealthDrink, flag: DRINK_TAKEN },
    Pickup { point: 23, kind: CommonPickup::ShotgunShells, flag: SHELLS_TAKEN },
    Pickup { point: 24, kind: CommonPickup::FirstAidKit, flag: FIRST_AID_KIT_TAKEN },
];

/// The characters on this place: the Air Screamer (kinds 2 and 3), the Groaner (4 and 5), the Romper (12).
const CHARACTERS: &[(i32, Update)] = &[
    (2, Update::AirScreamer),
    (3, Update::AirScreamer),
    (4, Update::Groaner),
    (5, Update::Groaner),
    (12, Update::Romper),
];

// ---- The place's state ----------------------------------------------------------------------------------------------

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// How far the ground has cracked (4096ths, up to 16).
    pub cracks: i32,
    /// How far the scene's two sounds have swelled (4096ths, up to 1).
    pub swell: i16,
    /// The ground's quads drawn this step: the step's tick and each quad, in the game's order.
    pub ground: Option<(u32, Vec<GroundQuad>)>,
    pub window_model: usize,
    pub door_open_models: [usize; 2],
    pub door_shut_model: usize,
    pub common_models: [usize; 6],
}

/// A quad of the cracking ground as drawn: its four corners (256ths of a metre), each one's texel in the picture and
/// its colour, and the layer (the stage whose colours it is drawn in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundQuad {
    pub corners: [Vector; 4],
    pub places: [[i32; 2]; 4],
    pub colours: [[u8; 3]; 4],
    pub layer: u8,
}

/// The place's name.
pub const NAME: &str = "map6_s00";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    event: Some(event),
    waits_for_loads: Some(script::waits_for_loads),
    resume: Some(resume),
    hand_over: Some(hand_over),
    characters: CHARACTERS,
    ..NONE
};

fn start_map_state() -> MapState {
    MapState::Map6S00(Box::default())
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map6S00(_)) {
        w.maps = MapState::Map6S00(Box::default());
    }
    match &mut w.maps {
        MapState::Map6S00(state) => state,
        _ => unreachable!(),
    }
}

/// The place's event function `index` (0 and 1 name none).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        2 => pickups::take_pickup(w, s, &PICKUPS),
        3 => reality_becomes_nightmare(w, s),
        _ => {}
    }
}

/// The tick resumed in the scene's wait for its track: the track taken, the scene set up.
fn resume(w: &mut World, s: &mut Services<'_>) -> bool {
    if script::resume_wait(w, s).is_none() {
        return false;
    }
    script::take_track(w, s);
    set_up_scene(w, s);
    script::fade(w, FADE_AUTO, false, FADE_BLACK);
    advance(w, q12(12.5), 0, q12(22.0), false);
    scene_rest(w, s);
    true
}

/// The cutscene's timeline moved on.
fn advance(w: &mut World, rate: i32, start: i32, end: i32, then_next: bool) {
    script::advance_track(w, rate, start, end, true, then_next);
}

/// The scene's set-up, once its track is in: Harry's weapon away, his animation, the flashlight, the snow settled and
/// the rain coming, the two sounds asked.
fn set_up_scene(w: &mut World, s: &mut Services<'_>) {
    w.items.held.hidden = true;
    harry::empty_hand(w);
    w.track.voice_line = 0;
    st(w).cracks = 0;
    w.track.time = 0;
    script::animate(w, Walker::Harry, 53);
    w.environment.flashlight_on(&mut w.save.item_toggles);
    maps::particle_weather(w, 2, 127);
    maps::run_particles(w, s, 0);
    w.weather.change(6, true, true);
    requests::request(w, s, FIRST_SOUND);
    requests::request(w, s, SECOND_SOUND);
    st(w).swell = 0;
    script::next_step(w);
}

/// Reality becomes the nightmare (the skip button ends it from step 2): Harry stops, the scene's track read, his weapon
/// put away, windy light snow turning to rain, the two sounds starting. Harry (53) along the track to keyframe 22 as the
/// picture fades in; "What's this!"; to 43, the last frame drawn over the picture and a rumble from here; the ground
/// opens (cracking from 3.4, a second a second), the rain at once; then the rest of the scene ("Not again...!?"). The two
/// sounds swell with the scene and fade at its end. Then Harry is free with his weapon, the picture fades in, the ground
/// opened, the rain at once.
fn reality_becomes_nightmare(w: &mut World, s: &mut Services<'_>) {
    if (2..SKIPPED).contains(&step(w)) && script::skip_pressed(w) {
        script::set_step(w, SKIPPED);
    }
    if (5..13).contains(&step(w)) {
        shine::light_picture(w);
    }
    let dt = w.clock.delta_time;
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                crate::fade::fade_in_default_speed(w);
                w.events.borders.step = events::BORDERS_SHOWN;
                w.play.session_flags |= SESSION_CUTSCENE;
                script::read_track(w, s, NIGHTMARE_TRACK);
                if !script::begin_wait(w, s, 0) {
                    return;
                }
                script::take_track(w, s);
                set_up_scene(w, s);
            }
            script::fade(w, FADE_AUTO, false, FADE_BLACK);
            advance(w, q12(12.5), 0, q12(22.0), false);
        }
        2 => advance(w, q12(12.5), 0, q12(22.0), true),
        3 | 4 => {
            if s0 == 3 {
                w.track.time = q12(23.0);
                script::animate(w, Walker::Harry, 52);
                script::next_step(w);
            }
            script::say_spoken(w, s, 15, &VOICES);
        }
        5 | 6 => {
            if s0 == 5 {
                script::animate(w, Walker::Harry, 126);
                set_flag(w, FLAG_413);
                script::next_step(w);
            }
            script::say_spoken(w, s, 16, &VOICES);
            advance(w, q12(18.0), q12(23.0), q12(43.0), false);
        }
        7 => advance(w, q12(18.0), q12(23.0), q12(43.0), true),
        8 | 9 => {
            if s0 == 8 {
                script::animate(w, Walker::Harry, 133);
                script::next_step(w);
            }
            advance(w, q12(4.2), q12(44.0), q12(47.0), true);
        }
        10..=12 => {
            if s0 == 10 {
                script::animate(w, Walker::Harry, 114);
                set_flag(w, GROUND_OPENED);
                rain_now(w, s);
                set_flag(w, GROUND_FALLING);
                st(w).cracks = q12(3.4);
                script::next_step(w);
            }
            if s0 <= 11 {
                script::say_spoken(w, s, 17, &VOICES);
            }
            advance(w, q12(4.0), q12(48.0), q12(57.0), true);
            crack(w, dt, q12(1.0));
        }
        13..=15 => {
            if s0 == 13 {
                st(w).cracks = q12(5.2);
                script::next_step(w);
            }
            if s0 <= 14 {
                script::say_spoken(w, s, 18, &VOICES);
            }
            advance(w, q12(4.0), q12(58.0), q12(67.0), true);
            crack(w, dt, q12(0.7));
        }
        16 => {
            events::wait(w, q12(2.2), false);
            crack(w, dt, q12(0.7));
        }
        17 | 18 => {
            if s0 == 17 {
                script::animate(w, Walker::Harry, 127);
                set_flag(w, FLAG_415);
                script::next_step(w);
            }
            events::show_message(w, s, false, 19, 0, 0, 0, false);
            advance(w, q12(2.5), q12(68.0), q12(143.0), false);
            crack(w, dt, q12(0.4));
            let state = st(w);
            state.cracks = state.cracks.min(q12(16.0));
        }
        SKIPPED => script::fade(w, FADE_AUTO, true, FADE_BLACK),
        _ => {
            script::back_to_play(w, s, 0);
            script::back_to_auto(w, true);
            script::fade(w, FADE_START, false, FADE_SCREEN_BORDERS);
            w.track.time = -1;
            set_flag(w, GROUND_OPENED);
            clear_flag(w, GROUND_FALLING);
            requests::request(w, s, CUTSCENE_SOUNDS_END);
            w.items.held.hidden = false;
            harry::restore_weapon(w);
            requests::stop(w, s, FIRST_SOUND);
            requests::stop(w, s, SECOND_SOUND);
            rain_now(w, s);
        }
    }
    scene_rest(w, s);
}

/// The rest of the scene's tick, after its step: the two sounds swelling or fading, the rumble, Harry and the camera on
/// the track.
fn scene_rest(w: &mut World, s: &mut Services<'_>) {
    let cracks = st(w).cracks;
    let quads = cracking_ground(w, cracks);
    let tick = w.clock.ticks;
    st(w).ground = Some((tick, quads));
    // The two sounds: swelling an eighth of the step's time each frame up to 1 (from step 2), louder on a quarter sine
    // and a quarter cosine; fading the same way at the end. Their loudness is the complement of the level.
    fn level(v: i32) -> i32 {
        v.min(255)
    }
    let dt = w.clock.delta_time;
    let s0 = step(w);
    if (1..17).contains(&s0) {
        if s0 >= 2 {
            st(w).swell = st(w).swell.wrapping_add((dt >> 3) as i16);
        }
        if i32::from(st(w).swell) > q12(1.0) {
            st(w).swell = q12(1.0) as i16;
        }
        let swell = i32::from(st(w).swell);
        let sine = maths::sin(&w.data, swell >> 2);
        let first = level(swell.wrapping_add(sine) >> 5);
        requests::update_playing(w, s, FIRST_SOUND as u16, 0, !first as u8, 0);
        let cosine = maths::cos(&w.data, swell >> 2);
        let second = level(q12(1.0).wrapping_sub(cosine) >> 4);
        requests::update_playing(w, s, SECOND_SOUND as u16, 0, !second as u8, 0);
    } else if (17..20).contains(&s0) {
        st(w).swell = st(w).swell.wrapping_sub((dt >> 3) as i16).max(0);
        let swell = i32::from(st(w).swell);
        let first = level(swell >> 4);
        requests::update_playing(w, s, FIRST_SOUND as u16, 0, !first as u8, 0);
        let second = level(swell >> 4);
        requests::update_playing(w, s, SECOND_SOUND as u16, 0, !second as u8, 0);
    }
    if (5..10).contains(&step(w)) {
        crate::input::feel::because(w, crate::input::feel::Cause::Ground); // the controller feel's note
        crate::input::rumble_strong(w);
    }
    if w.track.time >= 0 {
        let time = w.track.time;
        script::harry_on_track(w, time);
        script::camera_on_track(w, time);
    }
}

/// A point of the ground at crack time `time` between its `start` and `end` (quarters of the crack time): its stage (0
/// before its start, 3 after its end, between them the quarter it is in, the last quarter's end at its middle) and its
/// weight, how far it still is from the next stage (of 128).
fn stage_at(time: i32, start: i32, end: i32) -> (i32, i32) {
    if time < start * 4 {
        return (0, 0x80);
    }
    if time >= end * 4 {
        return (3, 0);
    }
    let t1 = time.wrapping_sub(start * 4);
    let t2 = (end - start) * 4;
    let t3 = t2 >> 2;
    if t1 < t3 {
        return (0, ((t3 - t1) << 7) / t3);
    }
    let t4 = t2 >> 1;
    if t1 < t4 {
        return (1, ((t4 - t1) << 7) / (t4 - t3));
    }
    let t3 = t2.wrapping_mul(3) >> 2;
    if t1 < t3 {
        return (2, ((t3 - t1) << 7) / (t3 - t4));
    }
    let t2 = t2 - ((t2 - t3) >> 1);
    if t2 < t1 { (3, 0) } else { (3, ((t2 - t1) << 7) / (t2 - t3)) }
}

/// A layer's tile for the quad at row `i`, column `j`: its corner in the picture's part and its sides (negative:
/// mirrored), and whether the quad's corners are turned. Layer 0 a plain tile; layers 1-3 tiles mirrored by the quad's
/// place in an 8 by 8 pattern; layer 4 the edges of the pattern's blocks, turned for the blocks' outer corners.
fn tile(layer: i32, i: i32, j: i32) -> (i32, i32, i32, i32, bool) {
    if layer == 0 {
        return (0, 0, TILE, TILE, false);
    }
    if layer == 4 {
        let t1 = i32::from((i & 7) > 0) + i32::from((i & 7) == 7);
        let t2 = i32::from((j & 7) > 0) + i32::from((j & 7) == 7);
        let u = match (t1 == 1, t2 == 1) {
            (true, true) => 0,
            (true, false) => 0x90,
            (false, true) => 0x30,
            (false, false) => 0x60,
        };
        let (v, dv) = if t1 >= 2 { (TILE, -TILE) } else { (0, TILE) };
        let (u, du) = if t2 <= 0 { (u + TILE, -TILE) } else { (u, TILE) };
        return (u, v, du, dv, t1 != t2 && t1 != 1 && t2 != 1);
    }
    let (u, du) = if j & 4 != 0 { (0xBF - (j & 3) * 0x30, -TILE) } else { ((j & 3) * 3 * 0x10, TILE) };
    let (v, dv) = if i & 4 != 0 { ((i & 3) * 0x30 + 0x40, TILE) } else { (0xFF - (i & 3) * 0x30, -TILE) };
    (u, v, du, dv, false)
}

/// The cracking ground at crack time `time`: the grid's points a metre apart (x from -20 to -4, z from 248 down to
/// 232, on the ground; kept as the game counts them, from Harry's metre in 16 bits), each with its stage and two
/// colours, the world's tint under the light there weighed by its weight and by the rest. Each of the 16 by 16 quads in
/// up to five layers: layer `n` takes each corner's first colour where its stage is `n`, its second where it is
/// `n` - 1, else black, and is drawn unless all four are black, from the layer's tile (layers 0 and 1 in the picture's
/// first part, 2 in its second, 3 and 4 in its third).
fn cracking_ground(w: &World, time: i32) -> Vec<GroundQuad> {
    let metre = w.harry.position.map(|p| p >> 12);
    let point = |n: i32| -> Vector {
        let x = (((n % 17) << 8).wrapping_sub(0x1400).wrapping_sub((metre[0] << 8) as u16 as i32)) as i16 as i32;
        let y = (metre[1] << 8).wrapping_neg() as i16 as i32;
        let z = ((-0x800i32).wrapping_sub((metre[2] << 8) as u16 as i32).wrapping_sub((n / 17) << 8)) as i16 as i32;
        [x + (metre[0] << 8), y + (metre[1] << 8), z + (metre[2] << 8)]
    };
    let mut stages = [[0i32; 17]; 17];
    let mut colours = [[[[0u8; 3]; 2]; 17]; 17];
    for i in 0..17 {
        for j in 0..17 {
            let (start, end) = CRACK_TIMES[j][i];
            let (stage, weight) = stage_at(time, i32::from(start), i32::from(end));
            stages[i][j] = stage;
            // The light on the point: the grid's own place (-12, 0, 240), the point from it, its normal straight up.
            let at = [-3072 + ((j as i32) << 8) - 0x800, 0, 61440 + 0x800 - ((i as i32) << 8)];
            let shade = shade_up(&w.light, at);
            let tint = w.light.tint.map(|c| ((i32::from(c) * shade) >> 7).clamp(0, 255));
            colours[i][j] = [weight, 0x80 - weight].map(|by| tint.map(|c| ((c * by) >> 7).min(0xFF) as u8));
        }
    }
    let mut quads = Vec::new();
    for i in 0..16usize {
        for j in 0..16usize {
            let index = (i * 17 + j) as i32;
            for layer in 0..5 {
                let corner = |a: usize, b: usize| -> [u8; 3] {
                    let stage = stages[i + a][j + b];
                    if stage == layer {
                        colours[i + a][j + b][0]
                    } else if stage + 1 == layer {
                        colours[i + a][j + b][1]
                    } else {
                        [0; 3]
                    }
                };
                let lit = [corner(0, 0), corner(0, 1), corner(1, 0), corner(1, 1)];
                if lit.iter().all(|c| *c == [0; 3]) {
                    continue;
                }
                let part = (i32::from(layer >= 2) + i32::from(layer >= 3)) * PART;
                let (u, v, du, dv, turned) = tile(layer, i as i32, j as i32);
                // The corners' order: across the row first, or (turned) the row's ends swapped.
                let (order, from, u0) = if turned {
                    ([index + 1, index, index + 18, index + 17], [1, 0, 3, 2], u + du)
                } else {
                    ([index, index + 1, index + 17, index + 18], [0, 1, 2, 3], u)
                };
                let u1 = if turned { u0 - du } else { u0 + du };
                quads.push(GroundQuad {
                    corners: order.map(point),
                    places: [[part + u0, v], [part + u1, v], [part + u0, v + dv], [part + u1, v + dv]],
                    colours: from.map(|k: usize| lit[k]),
                    layer: layer as u8,
                });
            }
        }
    }
    quads
}

/// The ground's quads of this step, handed over: each added to the picture in its layer's colours, the last the game
/// links drawn first (its dark fifth layer under the others), sorted half a metre farther than it lies.
fn hand_over(w: &World, scene: &mut engine::scene::Frame) {
    let MapState::Map6S00(state) = &w.maps else { return };
    let Some((tick, quads)) = &state.ground else { return };
    if *tick != w.clock.ticks {
        return;
    }
    for (n, q) in quads.iter().enumerate().rev() {
        let shape = Shape::Shaded { corners: q.corners.map(place_from_256ths), places: q.places.map(|p| [p[0] as f32, p[1] as f32]), colours: q.colours };
        let mut it = item(Id::of(GROUND_ID, n as u64), shape, GROUND_CRACKS, [128; 3], Blend::Add);
        it.layer = u32::from(q.layer);
        it.nearer = -GROUND_FARTHER;
        it.cut = true;
        scene.hand_item(it);
    }
}

/// The crack time moved on by `rate` a second.
fn crack(w: &mut World, dt: i32, rate: i32) {
    let by = maths::mul_fixed(dt, rate);
    let state = st(w);
    state.cracks = state.cracks.wrapping_add(by);
}

/// The rain at once.
fn rain_now(w: &mut World, s: &mut Services<'_>) {
    maps::particle_weather(w, 6, 127);
    maps::run_particles(w, s, 0);
}

// ---- World objects --------------------------------------------------------------------------------------------------

/// The place's objects named; the flashlight's lens flare and Harry's light at full strength; 4 enemy places on normal,
/// 3 on easy, 5 on hard; the flashlight on if the place was entered so; the common pick-ups' models.
pub fn init_world_objects(w: &mut World, s: &mut Services<'_>) {
    // Until the ground has opened, its picture is read as the place starts.
    if !flag(w, GROUND_OPENED) {
        w.files.request::<engine::assets::Picture>(s.loads, &format!("pictures3d/{GROUND_CRACKS}"));
    }
    let window_model = map::set_model_name(w, WINDOW.0);
    let door_open_models = [map::set_model_name(w, DOOR_OPEN_1.0), map::set_model_name(w, DOOR_OPEN_2.0)];
    let door_shut_model = map::set_model_name(w, DOOR_SHUT.0);
    w.environment.flare_off = false;
    w.environment.attachment = Attachment::on_chest();
    w.environment.attachment.strength = q12(1.0) as i16;
    w.chars.limit = match w.save.difficulty {
        0 => 4,
        -1 => 3,
        _ => 5,
    };
    if flag(w, FLASHLIGHT_ON_ENTRY) {
        clear_flag(w, FLASHLIGHT_ON_ENTRY);
        w.environment.flashlight_on(&mut w.save.item_toggles);
    }
    let common_models = COMMON_MODELS.map(|name| map::set_model_name(w, name));
    let state = st(w);
    state.window_model = window_model;
    state.door_open_models = door_open_models;
    state.door_shut_model = door_shut_model;
    state.common_models = common_models;
}

/// Each frame: the game saved once 403 is set; in the chunk where the ground opens the objects' triggers until it has
/// opened; the window; the building's door, its halves open with the objects' triggers or shut; the pick-ups not taken.
pub fn update_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let mut triggers: u16 = 0;
    if !flag(w, SAVED) && flag(w, FLAG_403) {
        set_flag(w, SAVED);
        saves::autosave(w);
    }
    let [x, _, z] = w.harry.position;
    let in_x = |a, b, c, d| objects::in_chunk(x, a, b, c, d);
    let in_z = |a, b, c, d| objects::in_chunk(z, a, b, c, d);
    if in_x(1, -1, 0, 0) && in_z(1, 7, -1, 7) && !flag(w, GROUND_OPENED) {
        triggers |= FLAG_OBJECTS;
    }
    // The window and the door drawn from their chunks, and from the chunks beside too while the ground under them is
    // drawn (decision FARTHER); the door's triggers only in its own.
    let by_window = |x, z| objects::in_chunk(z, 0, 0, -1, 1) && (objects::in_chunk(x, 1, -4, -1, -4) || objects::in_chunk(x, 1, -5, -1, -5));
    let by_door = |x, z| objects::in_chunk(x, 1, -5, -1, -5) && (objects::in_chunk(z, 1, 4, -1, 4) || objects::in_chunk(z, 1, 3, -1, 3));
    if objects::drawn_from(w, WINDOW.1, by_window) {
        let model = st(w).window_model;
        map::add_object(w, model, WINDOW.1, [0, 0, 0]);
    }
    if flag(w, DOOR_OPEN) {
        if objects::drawn_from(w, DOOR_OPEN_1.1, by_door) {
            let [first, second] = st(w).door_open_models;
            map::add_object(w, first, DOOR_OPEN_1.1, [0, 0, 0]);
            map::add_object(w, second, DOOR_OPEN_2.1, [0, 0, 0]);
        }
        if by_door(x, z) {
            triggers |= FLAG_OBJECTS;
        }
    } else if objects::drawn_from(w, DOOR_SHUT.1, by_door) {
        let model = st(w).door_shut_model;
        map::add_object(w, model, DOOR_SHUT.1, [0, 0, 0]);
    }
    w.map.physics.clear_flag_bits(0xFFFF);
    w.map.physics.set_flag_bits(triggers);
    let common = st(w).common_models;
    objects::show_pickups(w, &common, &GROUND_PICKUPS);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn street() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The place's objects and limits: harder difficulties, more enemies at once.
    #[test]
    fn the_enemy_places() {
        for (difficulty, limit) in [(0, 4), (-1, 3), (1, 5)] {
            let mut w = street();
            w.save.difficulty = difficulty;
            crate::chars::testing::with_services(std::path::Path::new("/nonexistent"), |s| init_world_objects(&mut w, s));
            assert_eq!(w.chars.limit, limit);
        }
    }

    /// The crack time moves on and clamps at 16.
    #[test]
    fn the_crack_time() {
        let mut w = street();
        st(&mut w).cracks = q12(15.9);
        crack(&mut w, q12(1.0), q12(0.4));
        assert!(st(&mut w).cracks > q12(16.0), "only the last part clamps it");
    }

    #[test]
    fn uses_characters_named() {
        assert!(matches!(PLACE.characters[4], (12, chars::Update::Romper)));
    }
}
