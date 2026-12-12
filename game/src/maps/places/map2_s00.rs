// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map2_s00's own code: Old Silent Hill's streets after the café.
//!
//! The story here: leaving the café ("Where could Cheryl have gone?", the town map zooming in to the alley), Cheryl's
//! sketchbook in the street (the paper map zooming to the school: "She's at the school..."), the doghouse on Levin St.
//! (its note, the house key inside), the three keys (Lion, Woodman, Scarecrow) for the Door of Eclipse's three locks,
//! the darkness coming down again through that door, the map on the wall that marks the keys, the drawbridge's control
//! room, the reservoir's worn lock, the water works. Also 32 pick-ups lying about, which of three enemy sets the
//! streets have, the drawbridge's axles and the reservoir's gate. The town's music by room is game/src/maps/music.rs
//! `old_town`, reading this file's limits.
//!
//! Each event function is a play state's function run once a frame through its steps, as in the other places. The
//! place's values from frame to frame are `State`'s, held in `w.maps`.
//!
//! Facts: Version 2's maps/map2_s00.rs and Version 1's (their maths, branches, order and values), the place's file on
//! the player's disc (its event table's functions, the character kinds, the places and voice commands the code reads).
//!
//! Left out, with who decided it (GUARD.md question 3, the console's): the drive's seek before a paper map's picture,
//! the screen memory a picture covered kept aside and put back, and the interlaced screen's buffer swaps (a picture is
//! our own 2D drawing by its number; a paper map one picture).

use engine::Services;

use crate::chars::{self, PADLOCK};
use crate::effects::snow_maps::SnowMap;
use crate::environment::{self, Transition};
use crate::events::{
    self, AnimCommand, BORDERS_SHOWN, CommonPickup, FADE_AUTO, FADE_BLACK, FADE_CUTSCENE_BORDERS, FADE_SCREEN_BORDERS,
    FADE_START, ItemCommand, PictureCommand, Walker, set_story_flag, story_flag,
};
use crate::items;
use crate::maps::doors::{self, KeyUse};
use crate::maps::inspect::{self, Looked};
use crate::maps::objects::{self, ByFlag, LyingPickup, cell};
use crate::maps::pickups::{self, BEND_DOWN, Pickup, STAND_UP};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::{MapState, clear_story_flag};
use crate::maths::{self, Vector};
use crate::play::{SESSION_CUTSCENE, SESSION_NO_ENEMY_SPAWN};
use crate::screens::paper_map::{self, Links, ONE_MARK, SET_MARKS};
use crate::sound::requests;
use crate::{PlayState, World, fade, harry, input, map};

/// `x` in 4096ths, as the game writes it (`x * 4096` in single precision, cut toward zero).
const fn q12(x: f32) -> i32 {
    (x * 4096.0) as i32
}

/// `degrees` as an angle (4096 to a turn), the same way.
const fn deg(degrees: f32) -> i16 {
    (degrees / 360.0 * 4096.0) as i32 as i16
}

// ---- Story flags ----------------------------------------------------------------------------------------------------

/// Items taken: the chainsaw, the rock drill, the house key, the three keys, the steel pipe, the town map, the health
/// drink in Harry's car.
const CHAINSAW_TAKEN: i32 = 63;
const ROCK_DRILL_TAKEN: i32 = 64;
const HOUSE_KEY_TAKEN: i32 = 149;
const KEY_OF_LION_TAKEN: i32 = 150;
const KEY_OF_WOODMAN_TAKEN: i32 = 151;
const KEY_OF_SCARECROW_TAKEN: i32 = 152;
const STEEL_PIPE_TAKEN: i32 = 161;
const TOWN_MAP_TAKEN: i32 = 171;
const CAR_DRINK_TAKEN: i32 = 175;
/// The doghouse's note found; the three locks open and the Door of Eclipse open; K. Gordon's door open; the water
/// works seen.
const DOGHOUSE_NOTE_FOUND: i32 = 148;
const LOCK_OF_LION_OPEN: i32 = 154;
const LOCK_OF_WOODMAN_OPEN: i32 = 155;
const LOCK_OF_SCARECROW_OPEN: i32 = 156;
const DOOR_OF_ECLIPSE_OPEN: i32 = 157;
const K_GORDON_DOOR_OPEN: i32 = 162;
const WATER_WORKS_SEEN: i32 = 34;
/// The chainsaw and rock drill are near; flags of the story elsewhere read here; the sketchbook seen; through the Door
/// of Eclipse; the drawbridge's trigger, switched on, running and down; the reservoir's lock seen, its door opened, its
/// chain broken; the enemy set chosen.
const CHAINSAW_NEAR: i32 = 65;
const ROCK_DRILL_NEAR: i32 = 66;
const FLAG_131: i32 = 131;
const FLAG_132: i32 = 132;
const FLAG_134: i32 = 134;
const FLAG_146: i32 = 146;
const SKETCHBOOK_SEEN: i32 = 147;
const THROUGH_ECLIPSE: i32 = 159;
const BRIDGE_TRIGGER: i32 = 163;
const BRIDGE_SWITCHED_ON: i32 = 164;
const BRIDGE_RUNNING: i32 = 165;
const BRIDGE_DOWN: i32 = 166;
const RESERVOIR_LOCK_SEEN: i32 = 167;
const RESERVOIR_DOOR_OPEN: i32 = 168;
const RESERVOIR_CHAIN_HIT: i32 = 169;
const RESERVOIR_CHAIN_GONE: i32 = 170;
const ENEMY_SET_0: i32 = 172;
const ENEMY_SET_1: i32 = 173;
const ENEMY_SET_2: i32 = 174;
const FLAG_181: i32 = 181;
const FLAG_193: i32 = 193;
/// Paper map marks (each a story flag).
const MARK_CAFE_ARROW: i32 = 870;
const MARK_CAFE_SIGN: i32 = 872;
const MARK_CHERYL: i32 = 874;
const MARK_11: i32 = 875;
const MARK_BRADBURY_CROSS: i32 = 886;
const MARK_BACHMAN_CROSS: i32 = 888;
const MARK_ELROY_CROSS: i32 = 890;
const MARK_BOTTOM_RIGHT_COMBO: i32 = 892;
const MARK_BLOCH_LEFT_CROSS: i32 = 900;
const MARK_LEVIN_TOP_CROSS: i32 = 902;
const MARK_BLOCH_RIGHT_CROSS: i32 = 904;
const MARK_LEVIN_BOTTOM_CROSS: i32 = 906;
const MARK_LEVIN_BLOCH_COMBO: i32 = 908;
const MARK_DOGHOUSE_ARROWS: i32 = 912;
const MARK_K_GORDON_ARROWS: i32 = 914;
const MARK_FINNEY_KEY_ARROW: i32 = 916;
const MARK_53: i32 = 917;
const MARK_DOG_YARD_KEY_LINE: i32 = 918;
const MARK_55: i32 = 919;
const MARK_ELLROY_KEY_CIRCLE: i32 = 920;
const MARK_57: i32 = 921;
const MARK_BRIDGE_CROSS: i32 = 922;
const MARK_BRIDGE_CORRECTION: i32 = 923;
const MARK_BRIDGE_ARROW: i32 = 924;
const MARK_61: i32 = 925;
const MARK_SCHOOL_CIRCLE: i32 = 930;
const MARK_DOGHOUSE_DOT: i32 = 934;

// ---- The code's own values, read from the map's file ----------------------------------------------------------------

/// The paper map of the town (its picture is the town's, the game's paper map 1).
const TOWN_PAPER_MAP: i32 = 1;

/// The voice commands of the sketchbook's spoken message.
const VOICE_COMMANDS: [u16; 2] = [4173, 4161];

/// The pictures looked at: the "To school" note, the sketchbook's cover, the doghouse's note, the doghouse's inside, the
/// map on the wall.
const TO_SCHOOL_PICTURE: i32 = 1981;
const SKETCHBOOK_PICTURE: i32 = 1945;
const NOTE_PICTURE: i32 = 1947;
const DOGHOUSE_PICTURE: i32 = 1865;
const KEY_MAP_PICTURE: i32 = 1869;
/// The Door of Eclipse's lock pictures, by the locks open (4 Lion, 2 Woodman, 1 Scarecrow): DOOR_ABC, DOOR_ABX, DOOR_AXC,
/// DOOR_AXX, DOOR_XBC, DOOR_XBX, DOOR_XXC, DOOR_XXX.
const LOCK_PICTURES: [i32; 8] = [1820, 1821, 1822, 1823, 1824, 1825, 1826, 1827];

/// Items and the common pick-ups.
const HEALTH_DRINK_ITEM: u8 = 32;
const HOUSE_KEY: u8 = 65;
const KEY_OF_LION: u8 = 66;
const KEY_OF_WOODMAN: u8 = 67;
const KEY_OF_SCARECROW: u8 = 68;
const K_GORDON_KEY: u8 = 71;
const NOTE_TO_SCHOOL: u8 = 83;
const NOTE_DOGHOUSE: u8 = 84;
const STEEL_PIPE: u8 = 129;
const ROCK_DRILL_ITEM: u8 = 130;
const CHAINSAW_ITEM: u8 = 133;

/// The Door of Eclipse's three locks, by the keys that open them: the key taken, the lock open, its message, the key.
struct EclipseKey {
    taken: i32,
    open: i32,
    used: i32,
    key: u8,
}

const ECLIPSE_KEYS: [EclipseKey; 3] = [
    EclipseKey { taken: KEY_OF_LION_TAKEN, open: LOCK_OF_LION_OPEN, used: 32, key: KEY_OF_LION },
    EclipseKey { taken: KEY_OF_WOODMAN_TAKEN, open: LOCK_OF_WOODMAN_OPEN, used: 33, key: KEY_OF_WOODMAN },
    EclipseKey { taken: KEY_OF_SCARECROW_TAKEN, open: LOCK_OF_SCARECROW_OPEN, used: 34, key: KEY_OF_SCARECROW },
];

/// Sounds.
const LOCKED_GATE_SOUND: i32 = 1349;
const LOCK_OPEN_SOUND: i32 = 1390;
const DOOR_CREAK: i32 = 1393;
const DOOR_SWING_SOUND: i32 = 1394;
const SWITCH_SOUND: i32 = 1481;
const MACHINERY: i32 = 1482;
const SWITCH_PRESSED: i32 = 1483;
const BRIDGE_MOVING: i32 = 1484;
const BRIDGE_STOPS: i32 = 1485;

/// Sound places in the file: the bridge's switch, the bridge, its machinery near and far, the door's creak and swing.
const SWITCH_PLACE: Vector = [-170295, -14823, 1417183];
const BRIDGE_PLACE: Vector = [-143360, 0, 1441792];
const MACHINERY_NEAR: Vector = [-176128, -4096, 1417216];
const MACHINERY_FAR: Vector = [970752, -4096, 1417216];
const DOOR_CREAK_PLACE: Vector = [-1073057, -409, -427155];
const DOOR_SWING_PLACE: Vector = [-1077248, -5120, -425984];

/// The characters on this place: the Air Screamer (kinds 2 and 3), the Groaner (4 and 5).
const CHARACTERS: &[(i32, chars::Update)] = &[
    (2, chars::Update::AirScreamer),
    (3, chars::Update::AirScreamer),
    (4, chars::Update::Groaner),
    (5, chars::Update::Groaner),
];

/// The common pick-ups' models the place names, in the game's order: first aid kit, health drink, ampoule, bullets,
/// shells, shotgun shells; a save point's.
const COMMON_MODELS: [&str; 6] = ["AIDKIT_N", "DRINK_NE", "AMPULE_N", "BULLET_N", "SHELL_NE", "SHOT_NEA"];
const SAVE_POINT: &str = "PAD_NEAR";

// ---- Objects by flag -----------------------------------------------------------------------------------------------

/// The objects the place shows by flags and where Harry stands, in the game's order within a cell (P23).
const OBJECTS: &[ByFlag] = &[
    ByFlag { name: "SKB2_NEA", at: [-0xBAAE1, -1978, 0x12CD43], turn: [0x2E, -842, -108], cells: &[cell(11, 24)], needs: 0, hidden_by: SKETCHBOOK_SEEN },
    ByFlag { name: "IRONPIPE", at: [-0xBB974, -380, 0x12C456], turn: [0x32, 0x1A2, 32], cells: &[cell(11, 24)], needs: 0, hidden_by: STEEL_PIPE_TAKEN },
    ByFlag { name: "PPR1_NEA", at: [-0x9A8F5, 0, 7290], turn: [0, -588, 0], cells: &[cell(12, 17), cell(12, 15)], needs: 0, hidden_by: DOGHOUSE_NOTE_FOUND },
    ByFlag { name: "PPR2_NEA", at: [-0x9A999, 0, 9093], turn: [0, 0x34D, 0], cells: &[cell(12, 17), cell(12, 15)], needs: 0, hidden_by: DOGHOUSE_NOTE_FOUND },
    ByFlag { name: "MAP_NEAR", at: [-0x2BB1A, -13035, 0x159C39], turn: [0x4C, 0x45, 0], cells: &[cell(14, 25)], needs: 0, hidden_by: TOWN_MAP_TAKEN },
    ByFlag { name: "KEY_HIDE", at: [0xB9C28, -2416, 0x741EB], turn: [0, 0, 0], cells: &[cell(21, 19)], needs: 0, hidden_by: KEY_OF_LION_TAKEN },
    ByFlag { name: "KEY_NEAR", at: [-0xBE6B8, 0, 0x178A14], turn: [0, 0x299, 0], cells: &[cell(11, 26)], needs: 0, hidden_by: KEY_OF_WOODMAN_TAKEN },
    ByFlag { name: "KEY_NEAR", at: [0x63666, -1433, -0x21428], turn: [18, 0, 10], cells: &[cell(19, 15)], needs: 0, hidden_by: KEY_OF_SCARECROW_TAKEN },
];

/// The Door of Eclipse's three locks (unturned), their models' names and heights, each shown until its lock is open.
const LOCKS: [(&str, i32, i32); 3] =
    [("JO0A_HID", -3317, LOCK_OF_LION_OPEN), ("JO0B_HID", -2334, LOCK_OF_WOODMAN_OPEN), ("JO0C_HID", -1310, LOCK_OF_SCARECROW_OPEN)];
const LOCKS_AT: [i32; 2] = [0x6FF0A, 0xD8400];
/// The rock drill's and the chainsaw's places.
const ROCK_DRILL: (&str, Vector, [i16; 3]) = ("DRILL_NE", [0xECB71, -1150, 0x1590BC], [0x1F, 0x55, -2053]);
const CHAINSAW: (&str, Vector, [i16; 3]) = ("CHAINSAW", [-0x524CC, -2867, -0x5B999], [-0xC1, 0xCD, -82]);
/// The save points in the streets: their places and turns.
const SAVE_POINT_AT_ECLIPSE: (Vector, [i16; 3]) = ([0x75AE8, -4136, 0xD8435], [0, 0x899, 0]);
const SAVE_POINT_AT_CHURCH: (Vector, [i16; 3]) = ([0x744D2, -3706, 0x12B1D2], [0, 0x3C2, 0]);
const SAVE_POINT_AT_ANTIQUE: (Vector, [i16; 3]) = ([-0x2C3BE, -14143, 0x159333], [0, 0x800, 0]);
/// The drawbridge's axles (their two models each place), where they stand.
const AXLE_NAMES: [&str; 2] = ["AXIS1_HI", "AXIS2_BA"];
const AXLE_PLACES: [Vector; 2] = [[q12(205.0), 0, q12(-80.0)], [q12(-35.0), 0, q12(360.0)]];
/// The reservoir's gate and its chains.
const DOOR_NAME: &str = "DOOR1_BA";
const DOOR_PLACE: Vector = [q12(-263.0), 0, q12(-104.0)];
const CHAIN_NAMES: [&str; 3] = ["CHAIN1_1", "CHAIN1_2", "CHAIN1_3"];
const CHAIN_BROKEN_NAMES: [&str; 4] = ["CHAIN2_1", "CHAIN2_2", "CHAIN2_3", "CHAIN2_4"];
const CHAIN_PLACES: [Vector; 2] = [[q12(-262.0), 0, q12(-104.0)], [q12(-263.0), 0, q12(-104.0)]];

/// The pick-ups lying about, by map point: what, and its flag; first aid kit where a point names none.
const PICKUPS: [Pickup; 32] = [
    pickup(139, CommonPickup::FirstAidKit, 636),
    pickup(140, CommonPickup::HandgunBullets, 637),
    pickup(141, CommonPickup::HandgunBullets, 638),
    pickup(142, CommonPickup::HealthDrink, 639),
    pickup(143, CommonPickup::HandgunBullets, 640),
    pickup(144, CommonPickup::ShotgunShells, 641),
    pickup(145, CommonPickup::HealthDrink, 642),
    pickup(146, CommonPickup::HandgunBullets, 643),
    pickup(147, CommonPickup::HandgunBullets, 644),
    pickup(148, CommonPickup::HandgunBullets, 645),
    pickup(149, CommonPickup::HandgunBullets, 646),
    pickup(150, CommonPickup::HandgunBullets, 647),
    pickup(151, CommonPickup::HandgunBullets, 648),
    pickup(152, CommonPickup::HealthDrink, 649),
    pickup(153, CommonPickup::HealthDrink, 650),
    pickup(154, CommonPickup::HealthDrink, 651),
    pickup(155, CommonPickup::HandgunBullets, 652),
    pickup(156, CommonPickup::HealthDrink, 653),
    pickup(157, CommonPickup::HandgunBullets, 654),
    pickup(158, CommonPickup::HealthDrink, 655),
    pickup(159, CommonPickup::HealthDrink, 656),
    pickup(160, CommonPickup::HealthDrink, 657),
    pickup(161, CommonPickup::HealthDrink, 658),
    pickup(162, CommonPickup::HealthDrink, 659),
    pickup(163, CommonPickup::HealthDrink, 660),
    pickup(164, CommonPickup::ShotgunShells, 661),
    pickup(165, CommonPickup::FirstAidKit, 662),
    pickup(166, CommonPickup::HandgunBullets, 663),
    pickup(167, CommonPickup::HandgunBullets, 664),
    pickup(168, CommonPickup::HandgunBullets, 665),
    pickup(169, CommonPickup::HandgunBullets, 666),
    pickup(170, CommonPickup::FirstAidKit, 667),
];

const fn pickup(point: u8, kind: CommonPickup, flag: i32) -> Pickup {
    Pickup { point, kind, flag }
}

/// The pick-ups lying on the ground: their chunks, flags, common model and place.
const GROUND_PICKUPS: [LyingPickup; 32] = [
    LyingPickup { x: (1, -2, -1, -2), z: (1, -1, 0, 0), taken: 636, model: 0, at: [-256081, 0, -133160], turn: [0, 1774, 0] },
    LyingPickup { x: (1, 2, -1, 2), z: (1, -1, 0, 0), taken: 637, model: 3, at: [227737, 0, -142745], turn: [0, 102, 0] },
    LyingPickup { x: (1, 2, -1, 2), z: (1, -1, 0, 0), taken: 638, model: 3, at: [226508, 0, -141926], turn: [0, 216, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, -1, 0, 0), taken: 639, model: 1, at: [404930, -4710, -145612], turn: [0, 1228, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, -4, -1, -4), taken: 640, model: 3, at: [396574, 0, -525926], turn: [0, 318, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, -4, -1, -4), taken: 641, model: 5, at: [394854, 0, -529612], turn: [0, 273, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, 6, -1, 6), taken: 642, model: 1, at: [462110, -4096, 897884], turn: [0, 0, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, 6, -1, 6), taken: 643, model: 3, at: [481656, -3727, 898805], turn: [0, 341, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, 6, -1, 6), taken: 644, model: 3, at: [473989, -4096, 886005], turn: [0, 682, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, 8, -1, 8), taken: 645, model: 3, at: [462163, -4096, 1225150], turn: [0, 0, 0] },
    LyingPickup { x: (1, 3, -1, 3), z: (1, 8, -1, 8), taken: 646, model: 3, at: [471646, -4096, 1213911], turn: [0, 147, 0] },
    LyingPickup { x: (1, -7, -1, -7), z: (1, 4, -1, 4), taken: 647, model: 3, at: [-1020928, -614, 591872], turn: [0, 682, 0] },
    LyingPickup { x: (1, 5, -1, 5), z: (1, 3, -1, 3), taken: 648, model: 3, at: [758988, 0, 470220], turn: [0, 284, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, 9, -1, 9), taken: 649, model: 1, at: [-170598, -12697, 1421762], turn: [0, 1433, 0] },
    LyingPickup { x: (1, -7, -1, -7), z: (1, 4, -1, 4), taken: 650, model: 1, at: [-1019289, -614, 594841], turn: [0, 227, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, -1, 0, 0), taken: 651, model: 1, at: [-724357, 0, -130441], turn: [0, 0, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, -2, -1, -2), taken: 652, model: 3, at: [-763269, 0, -228724], turn: [0, 364, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -5, -1, -5), taken: 653, model: 1, at: [-292896, -2580, -772722], turn: [0, 170, 0] },
    LyingPickup { x: (1, -2, -1, -2), z: (1, -4, -1, -4), taken: 654, model: 3, at: [-239435, 0, -599797], turn: [0, 420, 0] },
    LyingPickup { x: (1, -3, -1, -3), z: (1, -2, -1, -2), taken: 655, model: 1, at: [-399069, -4505, -211423], turn: [0, 1444, 0] },
    LyingPickup { x: (1, -3, -1, -3), z: (1, -4, -1, -4), taken: 656, model: 1, at: [-401031, -4096, -537804], turn: [0, 0, 0] },
    LyingPickup { x: (1, 4, -1, 4), z: (1, 10, -1, 10), taken: 657, model: 1, at: [590254, -3121, 1562263], turn: [0, 0, 0] },
    LyingPickup { x: (1, 4, -1, 4), z: (1, 10, -1, 10), taken: 658, model: 1, at: [593240, -3121, 1560174], turn: [0, 0, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, 10, -1, 10), taken: 659, model: 1, at: [-773734, -4710, 1538457], turn: [0, 0, 0] },
    LyingPickup { x: (0, 0, -1, 1), z: (0, 0, -1, 1), taken: 660, model: 1, at: [86425, -4710, 72908], turn: [0, 0, 0] },
    LyingPickup { x: (1, 4, -1, 4), z: (1, -3, -1, -3), taken: 661, model: 5, at: [601292, 2621, -392396], turn: [0, 1809, 0] },
    LyingPickup { x: (1, 4, -1, 4), z: (1, -3, -1, -3), taken: 662, model: 0, at: [598630, 4259, -389120], turn: [0, 762, 0] },
    LyingPickup { x: (0, 0, -1, 1), z: (1, 2, -1, 2), taken: 663, model: 3, at: [88453, -2490, 260038], turn: [0, 273, 0] },
    LyingPickup { x: (0, 0, -1, 1), z: (1, 2, -1, 2), taken: 664, model: 3, at: [91885, -2490, 259993], turn: [0, 136, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, 8, -1, 8), taken: 665, model: 3, at: [-780083, 0, 1234739], turn: [0, 682, 0] },
    LyingPickup { x: (1, -5, -1, -5), z: (1, 8, -1, 8), taken: 666, model: 3, at: [-781516, 0, 1233715], turn: [0, 341, 0] },
    LyingPickup { x: (1, 4, -1, 4), z: (1, 6, -1, 6), taken: 667, model: 0, at: [520847, -4096, 895422], turn: [0, 113, 0] },
];

// ---- The place's state ----------------------------------------------------------------------------------------------

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// Leaving the café: the town map's zoom (Q12), a skip waiting for the fade, its marking's fade.
    pub cafe_zoom: i16,
    pub cafe_skipping: bool,
    pub cafe_marking: i32,
    /// The sketchbook: a skip waiting for the fade (1 before the map, 2 during it), its marking's fade and zoom.
    pub sketchbook_skipping: u8,
    pub sketchbook_marking: i32,
    pub sketchbook_zoom: i32,
    /// The voice line of the running spoken message.
    pub voice_line: u8,
    /// The Door of Eclipse's lock pictures: the one shown and the next one's reads, the message showing.
    pub lock_shown: Option<u32>,
    pub lock_next: Option<u32>,
    pub lock_message: i32,
    /// The darkness through the Door of Eclipse (Q12, 0 to 100).
    pub eclipse_darkness: i32,
    /// The drawbridge: the machinery's sound (1 playing, -1 fading in, 0 off), its loudness, the bridge's lowering, its
    /// axles' turn.
    pub bridge_sound: i8,
    pub bridge_loudness: i16,
    pub bridge_lowering: i16,
    pub axle_turn: i16,
    /// The reservoir's gate: its swing's speed and its turn.
    pub door_swing: i16,
    pub door_turn: i16,
    /// The lighting set last: 1 street, 2 the drawbridge, 3 the church.
    pub lighting: u8,
    /// The objects' models, by table; the fixed ones.
    pub models: Vec<usize>,
    pub lock_models: [usize; 3],
    pub axle_models: [usize; 4],
    pub door_model: usize,
    pub chain_models: [usize; 3],
    pub broken_chain_models: [usize; 4],
    pub rock_drill_model: usize,
    pub chainsaw_model: usize,
    pub save_point_model: usize,
    pub common_models: [usize; 6],
    /// The event waiting for the file queue inside its tick.
    pub loads_wait: Option<AfterLoads>,
}

/// What an event's step does once its wait for the file queue is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterLoads {
    /// The picture and its markings in: the leaving café's step goes on.
    LeavingCafe,
    /// The same for the sketchbook's.
    Sketchbook,
    /// The same for the water works'.
    WaterWorks,
    /// The Door of Eclipse's first lock picture in.
    Locks,
    /// The town map's picture picked up in: the map asked about.
    TownMap,
}

impl State {
    /// The values the place has as its file is read.
    pub fn start() -> State {
        State::default()
    }
}

// ---- The place's row ------------------------------------------------------------------------------------------------

/// The place's name.
pub const NAME: &str = "map2_s00";

/// The place's row in the place table.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    light_value: Some(light_value),
    snow_and_rain: Some(SnowMap::Map2S00),
    event: Some(event),
    waits_for_loads: Some(waits_for_loads),
    resume: Some(resume_after_loads),
    characters: CHARACTERS,
    ..NONE
};

/// The place's state as its file is read.
fn start_map_state() -> MapState {
    MapState::Map2S00(Box::new(State::start()))
}

/// The place's state (made at its start values if the place's file read has not made it).
fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map2S00(_)) {
        w.maps = MapState::Map2S00(Box::new(State::start()));
    }
    match &mut w.maps {
        MapState::Map2S00(state) => state,
        _ => unreachable!(),
    }
}

/// The value driving the light's change through the Door of Eclipse.
fn light_value(w: &World) -> i32 {
    match &w.maps {
        MapState::Map2S00(state) => state.eclipse_darkness,
        _ => 0,
    }
}

// ---- Helpers ----------------------------------------------------------------------------------------------------------

fn flag(w: &World, f: i32) -> bool {
    story_flag(w, f)
}

fn step(w: &World) -> i32 {
    w.states.play_steps[0]
}

fn next_step(w: &mut World) {
    crate::next_play_step(w);
}

/// Harry given his control back and play going on (`idle`: he stands idle).
fn back_to_play(w: &mut World, s: &mut Services<'_>, idle: u32) {
    harry::unfreeze(w, s, idle);
    crate::set_play_state(w, PlayState::Gameplay);
}

/// Back to the automatic camera, with the logical screen's projection.
fn back_to_auto(w: &mut World, warp: bool) {
    let height = w.view.screen.height as i32;
    w.camera.back_to_auto(warp, height);
}

/// A fade on the event's counters: the picture to black (or back), on the step.
fn fade_auto(w: &mut World, out: bool) {
    events::screen_fade(w, FADE_AUTO, out, FADE_BLACK, 0, false);
}

/// A map message with no choice.
fn say(w: &mut World, s: &mut Services<'_>, message: i32) {
    events::show_message(w, s, false, message, 0, 0, 0, false);
}

/// A still picture command, on the step.
fn picture(w: &mut World, s: &mut Services<'_>, command: PictureCommand, file: i32) {
    events::picture(w, s, command, file, false);
}

/// Whether the enter or cancel button was pressed this frame.
fn confirm_pressed(w: &World) -> bool {
    let pressed = w.input.pads.first().map(|p| p.pressed).unwrap_or_default();
    pressed.any(w.options.controls[0] | w.options.controls[1])
}

/// Whether the skip button was pressed this frame.
fn skip_pressed(w: &World) -> bool {
    crate::xnote::skippable(true);
    let pressed = w.input.pads.first().map(|p| p.pressed).unwrap_or_default();
    pressed.any(w.options.controls[SKIP])
}

/// The skip button's place in the controls.
const SKIP: usize = 2;

/// The paper map of the town drawn at a scroll and scale, with its markings.
fn draw_town(w: &mut World, links: &mut Links, x: u16, y: u16, scale: u16) {
    paper_map::draw_map(w, links, x, y, scale);
    paper_map::draw_markings(w, links, SET_MARKS, TOWN_PAPER_MAP, 0, 0, x, y, scale);
}

/// The town's picture and markings read, the screen the paper map's 448 lines; the tick then waits for the file queue
/// (`after_loads` with the step's own continuation).
fn load_town_map(w: &mut World, s: &mut Services<'_>) {
    paper_map::read_map_picture(w, s, TOWN_PAPER_MAP);
    paper_map::read_markings(w, s, TOWN_PAPER_MAP);
    fade::init_screen(w, s.canvas, paper_map::MAP_SCREEN);
}

/// The town's paper map put away: play's screen again.
fn unload_town_map(w: &mut World, s: &mut Services<'_>) {
    fade::init_screen(w, s.canvas, paper_map::PLAY_SCREEN);
}

/// The event's wait for the file queue inside its tick; true once over (as the café's).
fn after_loads(w: &mut World, s: &mut Services<'_>) -> bool {
    loop {
        if !crate::frame::wait_for_loads(w, s) {
            return false;
        }
        chars::finish_loads(w, s);
        if w.files.length() != 0 {
            continue;
        }
        return true;
    }
}

/// The tick resumed in an event's wait for the file queue: the wait, then the rest of the event's step and of its
/// function. True once the event's function has ended.
pub fn resume_after_loads(w: &mut World, s: &mut Services<'_>) -> bool {
    if !after_loads(w, s) {
        return false;
    }
    match st(w).loads_wait.take() {
        Some(AfterLoads::LeavingCafe) => leaving_cafe_steps(w, s),
        Some(AfterLoads::Sketchbook) => sketchbook_steps(w, s),
        Some(AfterLoads::WaterWorks) => at_water_works(w, s),
        Some(AfterLoads::Locks) => {}
        Some(AfterLoads::TownMap) => pickups::ask_about_paper_map(w, s, TOWN_MAP_PAPER, TOWN_MAP_MESSAGE),
        None => {}
    }
    true
}

/// An event waiting for the file queue inside its tick.
pub fn waits_for_loads(w: &World) -> bool {
    matches!(&w.maps, MapState::Map2S00(state) if state.loads_wait.is_some())
}

/// The event's wait entered: the next frames' resumes pick it up.
fn begin_wait(w: &mut World, s: &mut Services<'_>, wait: AfterLoads) -> bool {
    st(w).loads_wait = Some(wait);
    if after_loads(w, s) {
        st(w).loads_wait = None;
        true
    } else {
        false
    }
}

/// The place's event function `index` (its place in the file's list).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        2 => take_pickup(w, s),
        3 => harrys_car(w, s),
        4 => at_water_works(w, s),
        5 => take_rock_drill(w, s),
        6 => take_chainsaw(w, s),
        7 => take_steel_pipe(w, s),
        8 => leaving_cafe(w, s),
        9 => cheryls_sketchbook(w, s),
        10 => sketchbook_cover(w, s),
        11 => doghouse_note(w, s),
        12 => take_house_key(w, s),
        13 => take_key_of_lion(w, s),
        14 => take_key_of_woodman(w, s),
        15 => take_key_of_scarecrow(w, s),
        16 => use_house_key(w, s),
        17 => door_of_eclipse_locks(w, s),
        18 => through_door_of_eclipse(w, s),
        19 => map_on_wall(w, s),
        20 => use_k_gordon_key(w, s),
        21 => drawbridge_first_time(w, s),
        22 => drawbridge_switch(w, s),
        23 => reservoir_lock(w, s),
        24 => reservoir_gate_opens(w, s),
        25 => take_town_map(w, s),
        26 => choose_enemies_event(w, 0),
        27 => choose_enemies_event(w, 1),
        28 => choose_enemies_event(w, 2),
        29 => control_room_nothing(w, s),
        _ => {}
    }
}

// ---- Items ----------------------------------------------------------------------------------------------------------

/// A pick-up in the streets, by the event's map point.
fn take_pickup(w: &mut World, s: &mut Services<'_>) {
    pickups::take_pickup(w, s, &PICKUPS);
}

/// Harry's car: "My car... too banged up to drive. Where's Cheryl? Hope she's safe.", then the health drink in it
/// (message 6). While an enemy is alive nearby the frame takes no time.
pub fn harrys_car(w: &mut World, s: &mut Services<'_>) {
    let enemy_alive = w.chars.list.iter().any(|c| (1..=24).contains(&c.kind) && c.health > 0);
    if enemy_alive {
        w.clock.delta_time = 0;
    }
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                next_step(w);
            }
            say(w, s, 46);
        }
        2 => events::take_item(w, s, HEALTH_DRINK_ITEM, 1, CAR_DRINK_TAKEN, 6),
        _ => {}
    }
}

fn take_rock_drill(w: &mut World, s: &mut Services<'_>) {
    events::take_item(w, s, ROCK_DRILL_ITEM, 1, ROCK_DRILL_TAKEN, 73);
}

fn take_chainsaw(w: &mut World, s: &mut Services<'_>) {
    events::take_item(w, s, CHAINSAW_ITEM, 1, CHAINSAW_TAKEN, 76);
}

/// The town map message; its paper map picked up.
const TOWN_MAP_PAPER: i32 = 2;
const TOWN_MAP_MESSAGE: i32 = 60;

/// The shopping district's paper map taken (paper map 2, message 60).
fn take_town_map(w: &mut World, s: &mut Services<'_>) {
    if pickups::take_paper_map(w, s, TOWN_MAP_PAPER, TOWN_MAP_TAKEN, TOWN_MAP_MESSAGE) {
        st(w).loads_wait = Some(AfterLoads::TownMap);
        if after_loads(w, s) {
            st(w).loads_wait = None;
            pickups::ask_about_paper_map(w, s, TOWN_MAP_PAPER, TOWN_MAP_MESSAGE);
        }
    }
}

/// The steel pipe: Harry bends down while its model loads, it turns in view with "Take it?"; yes: his; no: left; he
/// stands up.
pub fn take_steel_pipe(w: &mut World, s: &mut Services<'_>) {
    const TAKE: i32 = 5;
    const LEAVE: i32 = 6;
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                events::item_command(w, s, ItemCommand::ReadModel, STEEL_PIPE, 0, false);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => events::play_to_end(w, Walker::Harry, BEND_DOWN),
        3 => events::item_command(w, s, ItemCommand::AwaitModel, STEEL_PIPE, 0, false),
        4 => {
            set_story_flag(w, STEEL_PIPE_TAKEN);
            if items::picked_up::animate(w) {
                events::show_message(w, s, true, 15, TAKE, LEAVE, 0, false);
            }
        }
        TAKE => {
            events::item_command(w, s, ItemCommand::Add, STEEL_PIPE, 1, false);
            crate::set_play_step(w, 7);
        }
        LEAVE | 7 => {
            if s0 == LEAVE {
                clear_story_flag(w, STEEL_PIPE_TAKEN);
                next_step(w);
            }
            events::play_to_end(w, Walker::Harry, STAND_UP);
        }
        _ => back_to_play(w, s, 0),
    }
}

/// A key on the ground, and when taken a map mark if the key's spot was marked.
fn take_key(w: &mut World, s: &mut Services<'_>, key: u8, taken: i32, message: i32, marked: i32, mark: i32) {
    events::take_item(w, s, key, 1, taken, message);
    if flag(w, taken) && flag(w, marked) {
        set_story_flag(w, mark);
    }
}

fn take_key_of_lion(w: &mut World, s: &mut Services<'_>) {
    take_key(w, s, KEY_OF_LION, KEY_OF_LION_TAKEN, 28, MARK_FINNEY_KEY_ARROW, MARK_53);
}

fn take_key_of_scarecrow(w: &mut World, s: &mut Services<'_>) {
    take_key(w, s, KEY_OF_SCARECROW, KEY_OF_SCARECROW_TAKEN, 30, MARK_ELLROY_KEY_CIRCLE, MARK_57);
}

/// The Key of Woodman in the dog yard: as the steel pipe (Harry bends down, the key turns in view, "Take it?").
fn take_key_of_woodman(w: &mut World, s: &mut Services<'_>) {
    const TAKE: i32 = 6;
    const LEAVE: i32 = 7;
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                events::item_command(w, s, ItemCommand::ReadModel, KEY_OF_WOODMAN, 0, false);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 | 3 => {
            if s0 == 2 {
                events::animate(w, AnimCommand::SetState, Walker::Harry, BEND_DOWN, false);
                next_step(w);
            }
            events::item_command(w, s, ItemCommand::AwaitModel, KEY_OF_WOODMAN, 0, false);
        }
        4 => events::animate(w, AnimCommand::AwaitEnd, Walker::Harry, 0, false),
        5 => {
            if items::picked_up::animate(w) {
                events::show_message(w, s, true, 29, TAKE, LEAVE, 0, false);
            }
            set_story_flag(w, KEY_OF_WOODMAN_TAKEN);
        }
        TAKE => {
            events::item_command(w, s, ItemCommand::Add, KEY_OF_WOODMAN, 1, false);
            if flag(w, MARK_DOG_YARD_KEY_LINE) {
                set_story_flag(w, MARK_55);
            }
            crate::set_play_step(w, 8);
        }
        LEAVE | 8 => {
            if s0 == LEAVE {
                clear_story_flag(w, KEY_OF_WOODMAN_TAKEN);
                next_step(w);
            }
            events::play_to_end(w, Walker::Harry, STAND_UP);
        }
        _ => back_to_play(w, s, 0),
    }
}

/// The keys used on the streets' doors (their flags are their door's and their mark's), per the place's key table.
const HOUSE_KEY_USE: KeyUse = KeyUse { key: HOUSE_KEY, message: 31, flags: &[MARK_DOGHOUSE_DOT] };
const K_GORDON_KEY_USE: KeyUse = KeyUse { key: K_GORDON_KEY, message: 39, flags: &[K_GORDON_DOOR_OPEN, MARK_K_GORDON_ARROWS] };

/// The house key used on the doghouse's house, and its mark on the map.
fn use_house_key(w: &mut World, s: &mut Services<'_>) {
    doors::use_key(w, s, &HOUSE_KEY_USE);
}

/// K. Gordon's key used: his door open, its mark.
fn use_k_gordon_key(w: &mut World, s: &mut Services<'_>) {
    doors::use_key(w, s, &K_GORDON_KEY_USE);
}

// ---- Cutscenes and pictures -----------------------------------------------------------------------------------------

/// Leaving the café: the camera on Harry outside, "Where could Cheryl have gone?", then the town map fades in and
/// zooms into the alley (boxes closing in, then the map scrolling to it at half scale), the alley's mark fades in; the
/// skip button jumps to the end (from the message straight; during the map after a fade). Then Harry is free, enemies
/// may spawn, and the game saves.
pub fn leaving_cafe(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    let skipping = st(w).cafe_skipping;
    if (s0 == 2 || (!skipping && s0 > 5 && s0 < 11)) && skip_pressed(w) {
        if s0 == 2 {
            crate::set_play_step(w, 13);
        } else if !skipping && s0 > 5 && s0 < 11 {
            events::screen_fade(w, FADE_START, true, FADE_BLACK, 0, false);
            st(w).cafe_skipping = true;
        }
    }
    if st(w).cafe_skipping && fade::faded_out(w) {
        st(w).cafe_skipping = false;
        crate::set_play_step(w, 12);
    }
    leaving_cafe_steps(w, s);
}

/// The steps of the event leaving the café.
fn leaving_cafe_steps(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0..=2 => {
            if s0 == 0 {
                harry::freeze(w, s);
                w.events.borders.step = BORDERS_SHOWN;
                let state = st(w);
                state.cafe_zoom = 0;
                state.cafe_marking = 0;
                state.cafe_skipping = false;
                set_story_flag(w, MARK_CAFE_ARROW);
                set_story_flag(w, MARK_CAFE_SIGN);
                next_step(w);
            }
            if s0 <= 1 {
                events::move_camera(w, None, q12(15.54), q12(-1.5), q12(55.64), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(19.42), q12(-1.75), q12(56.6), 0, 0, 0, 0, true);
                next_step(w);
            }
            say(w, s, 16);
        }
        3 | 4 => {
            if s0 == 3 {
                next_step(w);
            }
            fade_auto(w, true);
        }
        5 | 6 => {
            if s0 == 5 {
                load_town_map(w, s);
                next_step(w);
                if !begin_wait(w, s, AfterLoads::LeavingCafe) {
                    return;
                }
            }
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 0, 4096);
            links.flush(s.canvas);
            fade_auto(w, false);
        }
        7 => {
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 0, 4096);
            st(w).cafe_zoom = st(w).cafe_zoom.wrapping_add(q12(0.008) as i16);
            let zoom = st(w).cafe_zoom;
            paper_map::draw_closing_frames(&mut links, zoom, -160, -224, 319, 447, -88, -192, 159, 223);
            links.flush(s.canvas);
            if zoom as i32 == q12(1.0) {
                next_step(w);
            }
        }
        8 => {
            st(w).cafe_zoom = st(w).cafe_zoom.wrapping_sub(64);
            let zoom = st(w).cafe_zoom as i32;
            let x = (72 - maths::mul_fixed(zoom, 72)) as u16;
            let y = (16 - maths::mul_fixed(zoom, 16)) as u16;
            let scale = ((zoom >> 1) + q12(0.5)) as u16;
            let mut links = Links::default();
            draw_town(w, &mut links, x, y, scale);
            let progress = ((zoom << 12) / (zoom + q12(1.0))).wrapping_neg();
            paper_map::draw_closing_frames(&mut links, progress as i16, -160, -224, 319, 447, -16, -160, 0, 0);
            links.flush(s.canvas);
            if st(w).cafe_zoom == 0 {
                next_step(w);
            }
        }
        9 => {
            let mut links = Links::default();
            draw_town(w, &mut links, 72, 16, q12(0.5) as u16);
            links.flush(s.canvas);
            events::wait(w, q12(1.0), false);
        }
        10 => {
            let mut links = Links::default();
            let marking = st(w).cafe_marking;
            draw_town(w, &mut links, 72, 16, q12(0.5) as u16);
            paper_map::draw_markings(w, &mut links, ONE_MARK, TOWN_PAPER_MAP, 0x36A, marking, 72, 16, q12(0.5) as u16);
            links.flush(s.canvas);
            st(w).cafe_marking += 1;
            if st(w).cafe_marking >= 128 {
                if confirm_pressed(w) {
                    next_step(w);
                }
                events::wait(w, q12(1.5), false);
                if w.states.play_steps[0] > 11 {
                    w.states.play_steps[0] = 11;
                }
                st(w).cafe_marking = 128;
            }
        }
        11 => {
            let mut links = Links::default();
            draw_town(w, &mut links, 72, 16, q12(0.5) as u16);
            paper_map::draw_markings(w, &mut links, ONE_MARK, TOWN_PAPER_MAP, 0x36A, 128, 72, 16, q12(0.5) as u16);
            links.flush(s.canvas);
            fade_auto(w, true);
        }
        12 | 13 => {
            if s0 == 12 {
                unload_town_map(w, s);
                st(w).cafe_skipping = false;
                next_step(w);
            }
            fade_auto(w, true);
        }
        _ => {
            if s0 == 14 {
                events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
                next_step(w);
            }
            back_to_play(w, s, 0);
            set_story_flag(w, MARK_CHERYL);
            back_to_auto(w, false);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
            w.play.session_flags &= !SESSION_NO_ENEMY_SPAWN;
            crate::saves::autosave(w);
        }
    }
}

/// Cheryl's sketchbook in the street: Harry bends down, the picture "To school" fades in, "Isn't this Cheryl's
/// sketchbook? Hmm... She's at the school...", then the town map zooms to the school and its circle fades in; he
/// stands up with the note in his inventory and the game saves. The skip button skips the picture or the map part.
pub fn cheryls_sketchbook(w: &mut World, s: &mut Services<'_>) {
    let skipping = st(w).sketchbook_skipping;
    if skipping == 0 && skip_pressed(w) {
        let s0 = step(w);
        if s0 > 1 && s0 < 10 {
            events::screen_fade(w, FADE_START, true, FADE_BLACK, 0, false);
            st(w).sketchbook_skipping = 1;
        } else if s0 > 10 && s0 < 16 {
            events::screen_fade(w, FADE_START, true, FADE_BLACK, 0, false);
            st(w).sketchbook_skipping = 2;
        }
    }
    let skipping = st(w).sketchbook_skipping;
    if skipping != 0 && fade::faded_out(w) {
        crate::set_play_step(w, if skipping == 1 { 21 } else { 22 });
        st(w).sketchbook_skipping = 0;
    }
    sketchbook_steps(w, s);
}

/// The steps of the sketchbook's event.
fn sketchbook_steps(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                set_story_flag(w, MARK_11);
                picture(w, s, PictureCommand::Read, TO_SCHOOL_PICTURE);
                let state = st(w);
                state.voice_line = 0;
                state.sketchbook_marking = 0;
                state.sketchbook_zoom = 0;
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => events::play_to_end(w, Walker::Harry, BEND_DOWN),
        3 => fade_auto(w, true),
        4 => picture(w, s, PictureCommand::AwaitRead, 0),
        5 => {
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, false);
        }
        6 => {
            picture(w, s, PictureCommand::Draw, 0);
            say(w, s, 18);
        }
        7 => {
            w.events.pictures.level = Some(inspect::DIMMED);
            picture(w, s, PictureCommand::Draw, 0);
            let line = st(w).voice_line;
            let after = events::show_spoken_message(w, s, 19, &VOICE_COMMANDS, line);
            st(w).voice_line = after;
        }
        8 | 9 => {
            if s0 == 8 {
                next_step(w);
            }
            w.events.pictures.level = Some(inspect::DIMMED);
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, true);
        }
        10 | 11 => {
            if s0 == 10 {
                load_town_map(w, s);
                set_story_flag(w, SKETCHBOOK_SEEN);
                next_step(w);
                if !begin_wait(w, s, AfterLoads::Sketchbook) {
                    return;
                }
            }
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 0, 4096);
            links.flush(s.canvas);
            fade_auto(w, false);
        }
        12 => {
            st(w).sketchbook_zoom = st(w).sketchbook_zoom.wrapping_add(0x20);
            let zoom = st(w).sketchbook_zoom;
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 0, 4096);
            paper_map::draw_closing_frames(&mut links, zoom as i16, -160, -224, 319, 447, -160, 8, 159, 223);
            links.flush(s.canvas);
            if zoom == q12(1.0) {
                next_step(w);
            }
        }
        13 => {
            st(w).sketchbook_zoom = st(w).sketchbook_zoom.wrapping_sub(0x40);
            let zoom = st(w).sketchbook_zoom;
            let y = (116 - maths::mul_fixed(zoom, 116)) as u16;
            let scale = ((zoom >> 1) + q12(0.5)) as u16;
            let mut links = Links::default();
            draw_town(w, &mut links, 0, y, scale);
            let progress = ((zoom << 12) / (zoom + q12(1.0))).wrapping_neg() as i16;
            paper_map::draw_closing_frames(&mut links, progress, -160, -224, 319, 447, -160, 240, 0, 0);
            links.flush(s.canvas);
            if zoom == 0 {
                next_step(w);
            }
        }
        14 => {
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 116, q12(0.5) as u16);
            links.flush(s.canvas);
            events::wait(w, q12(1.0), false);
        }
        15 => {
            let mut links = Links::default();
            let marking = st(w).sketchbook_marking;
            draw_town(w, &mut links, 0, 116, q12(0.5) as u16);
            paper_map::draw_markings(w, &mut links, ONE_MARK, TOWN_PAPER_MAP, 0x3A2, marking, 0, 116, q12(0.5) as u16);
            links.flush(s.canvas);
            st(w).sketchbook_marking += 1;
            if st(w).sketchbook_marking >= 128 {
                if confirm_pressed(w) {
                    next_step(w);
                }
                events::wait(w, q12(1.5), false);
                if w.states.play_steps[0] > 16 {
                    w.states.play_steps[0] = 16;
                }
                st(w).sketchbook_marking = 0x80;
            }
        }
        16 => {
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 116, q12(0.5) as u16);
            paper_map::draw_markings(w, &mut links, ONE_MARK, TOWN_PAPER_MAP, 0x3A2, 128, 0, 116, q12(0.5) as u16);
            links.flush(s.canvas);
            fade_auto(w, true);
        }
        17 | 18 => {
            if s0 == 17 {
                unload_town_map(w, s);
                set_story_flag(w, MARK_SCHOOL_CIRCLE);
                st(w).sketchbook_skipping = 0;
                next_step(w);
            }
            fade_auto(w, false);
        }
        19 => events::play_to_end(w, Walker::Harry, STAND_UP),
        _ => {
            if s0 == 21 || s0 == 22 {
                // Skipped (22: during the map): what the skipped part would have set.
                if s0 == 22 {
                    unload_town_map(w, s);
                }
                set_story_flag(w, SKETCHBOOK_SEEN);
                set_story_flag(w, MARK_SCHOOL_CIRCLE);
                events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
                back_to_play(w, s, 1);
            }
            back_to_play(w, s, 0);
            events::item_command(w, s, ItemCommand::Add, NOTE_TO_SCHOOL, 1, false);
            crate::saves::autosave(w);
        }
    }
}

/// The sketchbook's cover: "Sketchbook cover. This picture... it's me."
fn sketchbook_cover(w: &mut World, s: &mut Services<'_>) {
    inspect::look_at_picture(w, s, &Looked { picture: SKETCHBOOK_PICTURE, message: 21, flag: 0, item: 0, fades_out: false });
}

/// The doghouse's note: "Doghouse Levin st.", the note in Harry's items.
pub fn doghouse_note(w: &mut World, s: &mut Services<'_>) {
    inspect::look_at_picture(w, s, &Looked { picture: NOTE_PICTURE, message: 23, flag: DOGHOUSE_NOTE_FOUND, item: NOTE_DOGHOUSE, fades_out: true });
}

/// The house key in the doghouse: "House key was hidden in the dog house. Take it?"; yes: the key, the note gone.
pub fn take_house_key(w: &mut World, s: &mut Services<'_>) {
    const PROMPT: i32 = 7;
    const TAKE: i32 = 8;
    const LEAVE: i32 = 9;
    if inspect::bend_and_read(w, s, DOGHOUSE_PICTURE) {
        return;
    }
    let s0 = step(w);
    match s0 {
        5 => {
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, false);
        }
        6 | PROMPT => {
            if s0 == 6 {
                next_step(w);
            }
            picture(w, s, PictureCommand::Draw, 0);
            events::show_message(w, s, true, 27, TAKE, LEAVE, 0, false);
        }
        TAKE | LEAVE => {
            if s0 == TAKE {
                events::item_command(w, s, ItemCommand::Add, HOUSE_KEY, 1, false);
                set_story_flag(w, HOUSE_KEY_TAKEN);
                items::inventory::remove(w, NOTE_DOGHOUSE, 1);
                next_step(w);
            }
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, true);
        }
        10 => fade_auto(w, false),
        11 => events::play_to_end(w, Walker::Harry, STAND_UP),
        _ => back_to_play(w, s, 0),
    }
}

/// The map on the wall in the house: "Something is written on the map... Copied it to the map." (only "Something is
/// written" once copied); the three keys' places marked.
pub fn map_on_wall(w: &mut World, s: &mut Services<'_>) {
    w.events.pictures.level = Some(72);
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                picture(w, s, PictureCommand::Read, KEY_MAP_PICTURE);
                next_step(w);
            }
            fade_auto(w, true);
        }
        2 => picture(w, s, PictureCommand::AwaitRead, 0),
        3 => {
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, false);
        }
        4 => {
            let message = if flag(w, MARK_FINNEY_KEY_ARROW) { 54 } else { 52 };
            say(w, s, message);
            picture(w, s, PictureCommand::Draw, 0);
        }
        5 => {
            picture(w, s, PictureCommand::Draw, 0);
            fade_auto(w, true);
        }
        _ => {
            back_to_play(w, s, 0);
            events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
            set_story_flag(w, MARK_FINNEY_KEY_ARROW);
            set_story_flag(w, MARK_DOG_YARD_KEY_LINE);
            set_story_flag(w, MARK_ELLROY_KEY_CIRCLE);
        }
    }
}

/// The picture of the Door of Eclipse's locks for the locks open now.
fn locks_picture(w: &World) -> i32 {
    let mut i = 0;
    if flag(w, LOCK_OF_LION_OPEN) {
        i += 4;
    }
    if flag(w, LOCK_OF_WOODMAN_OPEN) {
        i += 2;
    }
    if flag(w, LOCK_OF_SCARECROW_OPEN) {
        i += 1;
    }
    LOCK_PICTURES[i]
}

/// The file `file` read into the lock pictures' place, the shown one's if `first`, else the next one's.
fn read_lock_picture(w: &mut World, s: &mut Services<'_>, file: i32, first: bool) {
    let name = w.data.record_name(file);
    let read = Some(w.files.request_picture(s.loads, &name));
    if first {
        st(w).lock_shown = read;
    } else {
        st(w).lock_next = read;
    }
}

/// The lock picture shown.
fn draw_locks(w: &mut World, s: &mut Services<'_>) {
    let shown = st(w).lock_shown;
    events::draw_read_picture(w, s, shown);
}

/// The Door of Eclipse's locks: the picture of the locks; each key Harry has goes into its lock in turn (the message,
/// the lock's sound, the next picture cross-fading in, confirm to go on); without a key left, how many locks are left
/// ("It's unlocked." opens the door and marks it).
pub fn door_of_eclipse_locks(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    let message = st(w).lock_message;
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                let file = locks_picture(w);
                read_lock_picture(w, s, file, true);
                next_step(w);
            }
            events::screen_fade(w, FADE_AUTO, true, FADE_BLACK, 0, false);
        }
        2 => {
            next_step(w);
            if !begin_wait(w, s, AfterLoads::Locks) {
                return;
            }
        }
        3 => {
            events::screen_fade(w, FADE_AUTO, false, FADE_BLACK, 0, false);
            draw_locks(w, s);
        }
        4 => {
            draw_locks(w, s);
            let key = ECLIPSE_KEYS.iter().find(|k| flag(w, k.taken) && !flag(w, k.open)).map(|k| (k.open, k.used, k.key));
            if let Some((open, used, item)) = key {
                set_story_flag(w, open);
                st(w).lock_message = used;
                items::inventory::remove(w, item, 1);
                crate::set_play_step(w, 5);
            } else {
                let mut left = 3;
                if flag(w, LOCK_OF_LION_OPEN) {
                    left = 2;
                }
                if flag(w, LOCK_OF_WOODMAN_OPEN) {
                    left -= 1;
                }
                if flag(w, LOCK_OF_SCARECROW_OPEN) {
                    left -= 1;
                }
                let message = match left {
                    0 => {
                        set_story_flag(w, DOOR_OF_ECLIPSE_OPEN);
                        set_story_flag(w, MARK_DOGHOUSE_ARROWS);
                        13 // "It's unlocked."
                    }
                    1 => 58,
                    2 => 57,
                    _ => 56,
                };
                st(w).lock_message = message;
                crate::set_play_step(w, 11);
            }
        }
        5 => {
            say(w, s, message);
            draw_locks(w, s);
            requests::play(w, s, LOCK_OPEN_SOUND, 0, 128);
            next_step(w);
        }
        6 | 7 => {
            if s0 == 6 {
                let file = locks_picture(w);
                read_lock_picture(w, s, file, false);
                next_step(w);
            }
            draw_locks(w, s);
            say(w, s, message);
        }
        8 => {
            draw_locks(w, s);
            picture(w, s, PictureCommand::AwaitRead, 0);
        }
        9 => {
            let (from, to) = (st(w).lock_shown, st(w).lock_next);
            let alpha = w.states.play_step_data[0];
            events::cross_fade_pictures(w, s, from, to, alpha);
            w.states.play_step_data[0] = alpha.wrapping_add(128);
            if w.states.play_step_data[0] > q12(1.0) {
                let state = st(w);
                std::mem::swap(&mut state.lock_shown, &mut state.lock_next);
                next_step(w);
            }
        }
        10 => {
            draw_locks(w, s);
            events::wait(w, q12(1.0), false);
            if confirm_pressed(w) {
                next_step(w);
            }
            if w.states.play_steps[0] != 10 {
                crate::set_play_step(w, 4);
            }
        }
        11 => {
            draw_locks(w, s);
            say(w, s, message);
        }
        12 => {
            draw_locks(w, s);
            events::screen_fade(w, FADE_AUTO, true, FADE_BLACK, 0, false);
        }
        _ => {
            back_to_play(w, s, 0);
            events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
        }
    }
}

/// Through the Door of Eclipse: Harry placed beyond it, the darkness rises over 6 s along a cosine ("What? It's getting
/// dark again?"), the flashlight off, "What's going on!?", the night's lighting with the flashlight on; then he is free.
pub fn through_door_of_eclipse(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                environment::set_presets(w, 1, 1);
                w.environment.change_presets(&w.data.tables3d.light, 6, 6, Some(Transition { from: 0, to: q12(100.0) }));
                w.harry.position[0] = q12(147.7);
                w.harry.position[2] = q12(376.5);
                w.harry.rotation[1] = q12(-0.25) as i16;
                w.events.borders.step = BORDERS_SHOWN;
                w.play.session_flags |= SESSION_CUTSCENE;
                events::screen_fade(w, FADE_START, false, FADE_BLACK, 0, false);
                next_step(w);
            }
            w.states.play_step_data[0] = w.states.play_step_data[0].wrapping_add(w.clock.delta_time);
            let t = w.states.play_step_data[0];
            let rise = q12(1.0) - maths::cos(&w.data, t / 12);
            st(w).eclipse_darkness = maths::mul_fixed(rise, q12(60.0)).wrapping_add(q12(40.0));
            if t > q12(1.5) && t < q12(4.5) {
                say(w, s, 35);
            }
            events::wait(w, q12(6.0), false);
        }
        2 => {
            st(w).eclipse_darkness = q12(100.0);
            w.environment.flashlight_off(&mut w.save.item_toggles);
            events::wait(w, q12(0.2), false);
        }
        3 => say(w, s, 36),
        4 | 5 => {
            if s0 == 4 {
                environment::set_presets(w, 6, 3);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                next_step(w);
            }
            events::wait(w, q12(1.2), false);
        }
        _ => {
            back_to_play(w, s, 0);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
            set_story_flag(w, THROUGH_ECLIPSE);
            back_to_auto(w, false);
        }
    }
}

/// At the water works: the town map at half scale with the water works marked, then the camera outside it, "This must
/// be that water works Lisa was talking about."; enemies spawn again.
pub fn at_water_works(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0..=3 => {
            if s0 == 0 {
                harry::freeze(w, s);
                w.harry.position[0] = q12(-255.78);
                w.harry.position[2] = q12(-107.46);
                w.harry.rotation[1] = deg(-45.0);
                fade::fade_in_default_speed(w);
                load_town_map(w, s);
                choose_enemies(w, 1);
                next_step(w);
                if !begin_wait(w, s, AfterLoads::WaterWorks) {
                    return;
                }
            }
            let mut links = Links::default();
            draw_town(w, &mut links, 0, 120, q12(0.5) as u16);
            paper_map::draw_harry(w, &mut links, TOWN_PAPER_MAP, 0, 120, q12(0.5) as u16);
            links.flush(s.canvas);
            match step(w) {
                2 => {
                    events::wait(w, q12(3.5), false);
                    if step(w) == 2 && confirm_pressed(w) {
                        crate::set_play_step(w, 3);
                    }
                }
                3 => events::screen_fade(w, FADE_AUTO, true, FADE_BLACK, q12(1.0), false),
                1 => events::screen_fade(w, FADE_AUTO, false, FADE_BLACK, q12(1.0), false),
                _ => {}
            }
        }
        4 | 5 => {
            if s0 == 4 {
                w.events.borders.step = BORDERS_SHOWN;
                unload_town_map(w, s);
                events::move_camera(w, None, q12(-254.15), q12(-1.95), q12(-109.3), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-257.0398), q12(-1.94), q12(-106.54), 0, 0, 0, 0, true);
                next_step(w);
            }
            events::screen_fade(w, FADE_AUTO, false, FADE_BLACK, q12(1.0), false);
        }
        6 => say(w, s, 78),
        _ => {
            back_to_play(w, s, 0);
            back_to_auto(w, false);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
            set_story_flag(w, WATER_WORKS_SEEN);
            w.play.session_flags &= !SESSION_NO_ENEMY_SPAWN;
        }
    }
}

// ---- The drawbridge and the reservoir ------------------------------------------------------------------------------

/// The bridge coming down, each frame: its machinery's loudness falls as it lowers, the axles turn at 136 a second until
/// the bridge is down, then the machinery stops with a last sound. True when down.
fn lower_bridge(w: &mut World, s: &mut Services<'_>) -> bool {
    if st(w).bridge_lowering as i32 > q12(1.0) {
        st(w).bridge_lowering = q12(1.0) as i16;
    }
    let balance = requests::stereo_balance(w, BRIDGE_PLACE);
    let level = st(w).bridge_lowering as i32 >> 4;
    let volume = if 255 - level >= 0 { !level & 255 } else { 0 };
    requests::update_playing(w, s, BRIDGE_MOVING as u16, balance as i8, volume as u8, 0);
    let delta_time = w.clock.delta_time;
    let state = st(w);
    state.axle_turn = state.axle_turn.wrapping_add(maths::mul_fixed(delta_time, 136) as i16);
    if st(w).axle_turn > 0 {
        st(w).axle_turn = 0;
        requests::stop(w, s, BRIDGE_MOVING);
        requests::play(w, s, BRIDGE_STOPS, balance, 0);
        return true;
    }
    false
}

/// The bridge down: its flags, and the map's mark corrected if it was crossed out.
fn bridge_down(w: &mut World) {
    set_story_flag(w, BRIDGE_RUNNING);
    set_story_flag(w, BRIDGE_DOWN);
    if flag(w, MARK_BRIDGE_CROSS) {
        set_story_flag(w, MARK_BRIDGE_CORRECTION);
        set_story_flag(w, MARK_BRIDGE_ARROW);
    }
}

/// The question the bridge's switch asks, with "yes" chosen silently.
fn ask_switch(w: &mut World, s: &mut Services<'_>, yes_step: i32) {
    events::set_silent_yes(w, true);
    events::show_message(w, s, true, 44, yes_step, -1, 0, false);
}

/// The drawbridge's control room, the first time: the key turned, the machinery starts, the question; yes: the switch,
/// the bridge lowers. The controller hums while the machinery runs.
pub fn drawbridge_first_time(w: &mut World, s: &mut Services<'_>) {
    const PRESS: i32 = 5;
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                events::screen_fade(w, FADE_START, true, FADE_CUTSCENE_BORDERS, 0, false);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 | 3 => {
            if s0 == 2 {
                requests::play_at(w, s, SWITCH_SOUND, SWITCH_PLACE, 128, 0);
                set_story_flag(w, BRIDGE_SWITCHED_ON);
                requests::request(w, s, MACHINERY);
                st(w).bridge_sound = -1;
                next_step(w);
            }
            events::wait(w, q12(2.0), false);
        }
        4 => ask_switch(w, s, PRESS),
        PRESS | 6 => {
            if s0 == PRESS {
                requests::play_at(w, s, SWITCH_PRESSED, SWITCH_PLACE, 128, 0);
                next_step(w);
            }
            events::wait(w, q12(0.5), false);
        }
        7 | 8 => {
            if s0 == 7 {
                requests::request(w, s, BRIDGE_MOVING);
                st(w).bridge_lowering = 0;
                next_step(w);
            }
            let step_low = (w.clock.delta_time as u16 as i32 * 4) as i16;
            let state = st(w);
            state.bridge_lowering = state.bridge_lowering.wrapping_add(step_low);
            if lower_bridge(w, s) {
                next_step(w);
            }
        }
        _ => {
            if s0 == 9 {
                bridge_down(w);
                next_step(w);
            }
            back_to_play(w, s, 0);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
        }
    }
    if flag(w, BRIDGE_SWITCHED_ON) {
        let strength = if step(w) > 4 { 0x90 } else { 0x70 };
        crate::input::feel::because(w, crate::input::feel::Cause::Machine); // the controller feel's note
        input::rumble(w, strength);
    }
}

/// The drawbridge's control room afterwards: the switch again; yes: the bridge lowers.
pub fn drawbridge_switch(w: &mut World, s: &mut Services<'_>) {
    const PRESS: i32 = 3;
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => ask_switch(w, s, PRESS),
        PRESS..=5 => {
            if s0 == PRESS {
                events::screen_fade(w, FADE_START, true, FADE_CUTSCENE_BORDERS, 0, false);
                next_step(w);
            }
            if s0 <= 4 {
                requests::play_at(w, s, SWITCH_PRESSED, SWITCH_PLACE, 128, 0);
                next_step(w);
            }
            events::wait(w, q12(0.5), false);
        }
        6 | 7 => {
            if s0 == 6 {
                requests::request(w, s, BRIDGE_MOVING);
                st(w).bridge_lowering = 0;
                next_step(w);
            }
            let delta_time = w.clock.delta_time as i16;
            let state = st(w);
            state.bridge_lowering = state.bridge_lowering.wrapping_add(delta_time);
            if lower_bridge(w, s) {
                next_step(w);
            }
        }
        _ => {
            if s0 == 8 {
                bridge_down(w);
                events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
                next_step(w);
            }
            back_to_play(w, s, 0);
        }
    }
    let strength = if step(w) > 3 { 0x90 } else { 0x70 };
    crate::input::feel::because(w, crate::input::feel::Cause::Machine); // the controller feel's note
    input::rumble(w, strength);
}

/// The control room's other side: "Nothing special."; the controller hums with the machinery.
fn control_room_nothing(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => say(w, s, 61),
        _ => back_to_play(w, s, 0),
    }
    crate::input::feel::because(w, crate::input::feel::Cause::Machine); // the controller feel's note
    input::rumble(w, 96);
}

/// The reservoir's gate: the lock rattles, "It's locked.", then a close look at it, Harry's weapon put away meanwhile.
pub fn reservoir_lock(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                let at = doors::event_door(w);
                requests::play_at(w, s, LOCKED_GATE_SOUND, at, 128, 0);
                next_step(w);
            }
            events::wait(w, q12(0.2), false);
        }
        2 => events::wait_until_harry_stops(w),
        3 => say(w, s, DOOR_LOCKED_MESSAGE),
        4 | 5 => {
            if s0 == 4 {
                events::move_camera(w, None, q12(-261.27), q12(-2.11), q12(-105.46), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-262.74), q12(0.07), q12(-102.45), 0, 0, 0, 0, true);
                w.harry.position[0] = q12(-262.39);
                w.harry.position[2] = q12(-104.33);
                w.harry.rotation[1] = deg(45.0);
                items::held::show(w, false);
                harry::empty_hand(w);
                next_step(w);
            }
            events::screen_fade(w, FADE_AUTO, true, FADE_SCREEN_BORDERS, 0, false);
        }
        6 => events::wait(w, q12(1.0), false),
        7 => say(w, s, 50),
        8 => events::wait(w, q12(0.5), false),
        _ => {
            back_to_play(w, s, 0);
            back_to_auto(w, true);
            items::held::show(w, true);
            harry::restore_weapon(w);
            set_story_flag(w, RESERVOIR_LOCK_SEEN);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
        }
    }
}

/// The map message of a locked door.
const DOOR_LOCKED_MESSAGE: i32 = 12;

/// The reservoir's gate broken open: the lock gives, the camera on the gate with Harry hidden, it swings open; then
/// Harry is free, his weapon's attack back to a plain one.
pub fn reservoir_gate_opens(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                requests::play_at(w, s, DOOR_CREAK, DOOR_CREAK_PLACE, 128, 0);
                next_step(w);
            }
            fade_auto(w, true);
        }
        2 => events::wait_until_harry_stops(w),
        3 | 4 => {
            if s0 == 3 {
                events::move_camera(w, None, q12(-263.03), q12(-3.43), q12(-105.37), 0, 0, 0, 0, true);
                events::look_camera(w, None, q12(-261.58), q12(-0.08), q12(-103.73), 0, 0, 0, 0, true);
                st(w).door_swing = 0;
                set_story_flag(w, RESERVOIR_CHAIN_HIT);
                w.events.borders.step = BORDERS_SHOWN;
                w.harry.anim.visible = false;
                next_step(w);
            }
            fade_auto(w, false);
        }
        5 => events::wait(w, q12(0.8), false),
        6 | 7 => {
            if s0 == 6 {
                requests::play_at(w, s, DOOR_SWING_SOUND, DOOR_SWING_PLACE, 128, 0);
                next_step(w);
            }
            events::wait(w, q12(2.0), false);
            let delta_time = w.clock.delta_time;
            let state = st(w);
            state.door_swing = state.door_swing.wrapping_add(maths::mul_fixed(delta_time, q12(-0.0277)) as i16);
            state.door_swing = (state.door_swing as i32).max(q12(-0.0137)) as i16;
            state.door_turn = state.door_turn.wrapping_add(maths::mul_fixed(delta_time, state.door_swing as i32) as i16);
            if (state.door_turn as i32) < q12(-0.02222) {
                state.door_turn = q12(-0.02222) as i16;
            }
        }
        _ => {
            back_to_play(w, s, 0);
            events::screen_fade(w, FADE_START, false, FADE_SCREEN_BORDERS, 0, false);
            w.harry.anim.visible = true;
            // An attack below the handgun's first one keeps only its weapon.
            if (w.items.weapon.attack as i32) < 32 {
                w.items.weapon.attack %= 10;
            }
            back_to_auto(w, true);
        }
    }
}

// ---- Enemy sets ------------------------------------------------------------------------------------------------------

/// Chooses enemy set `set` (0-2: its flag only) and puts it in the place.
pub fn choose_enemies(w: &mut World, set: i32) {
    for (i, f) in [ENEMY_SET_0, ENEMY_SET_1, ENEMY_SET_2].into_iter().enumerate() {
        if set == i as i32 {
            set_story_flag(w, f);
        } else {
            clear_story_flag(w, f);
        }
    }
    use_enemy_set(w);
}

/// An event choosing an enemy set, then back to play.
fn choose_enemies_event(w: &mut World, set: i32) {
    choose_enemies(w, set);
    crate::set_play_state(w, PlayState::Gameplay);
}

/// The enemy set in use: by its flag (none chosen: set 0, chosen now); set 1 counts as 2 between flags 131 and 181.
pub fn enemy_set(w: &mut World) -> usize {
    let mut set = 0;
    if !flag(w, ENEMY_SET_0) {
        if flag(w, ENEMY_SET_1) {
            set = 1;
        } else if flag(w, ENEMY_SET_2) {
            set = 2;
        } else {
            set_story_flag(w, ENEMY_SET_0);
        }
    }
    if flag(w, FLAG_131) && !flag(w, FLAG_181) && set == 1 {
        set = 2;
    }
    set
}

/// This place's number among the save's enemy words.
const ENEMY_WORD: usize = 10;

/// The enemy set in use put in the place: its spawn points in place of the place's own, and its enemies' states (the
/// save's word numbered by the set) into the place's word.
pub fn use_enemy_set(w: &mut World) {
    let set = enemy_set(w);
    w.chars.spawn_set = Some(set);
    if let Some(word) = w.save.enemy_states.get(set).copied() {
        if let Some(place) = w.save.enemy_states.get_mut(ENEMY_WORD) {
            *place = word;
        }
    }
}

/// The place's enemy states (its word) kept in the word the place's file names for the enemy set in use (a set the
/// file has none of: the place's own word).
pub fn keep_enemy_states(w: &mut World) {
    let set = enemy_set(w);
    let kept = w.data.maps.map(NAME).and_then(|m| m.spawn_sets.get(set)).map_or(ENEMY_WORD, |s| s.save_word as usize);
    if let Some(alive) = w.save.enemy_states.get(ENEMY_WORD).copied() {
        if let Some(word) = w.save.enemy_states.get_mut(kept) {
            *word = alive;
        }
    }
}

// ---- World objects ---------------------------------------------------------------------------------------------------

/// The streets' world objects named, the drawbridge's angle and the reservoir's gate set by flag; enemies stay away until
/// the café is left and in the water works part; the darkness after the Door of Eclipse; the enemy set; how many
/// places by difficulty (2-4, plus one, its place taken: the game's own bit).
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    st(w).bridge_sound = 0;
    let models = objects::name_models(w, OBJECTS);
    let lock_models = LOCKS.map(|(name, ..)| map::set_model_name(w, name));
    let axle_models = [AXLE_NAMES[0], AXLE_NAMES[1], AXLE_NAMES[0], AXLE_NAMES[1]].map(|name| map::set_model_name(w, name));
    let door_model = map::set_model_name(w, DOOR_NAME);
    let chain_models = CHAIN_NAMES.map(|name| map::set_model_name(w, name));
    let broken_chain_models = CHAIN_BROKEN_NAMES.map(|name| map::set_model_name(w, name));
    let rock_drill_model = map::set_model_name(w, ROCK_DRILL.0);
    let chainsaw_model = map::set_model_name(w, CHAINSAW.0);
    let save_point_model = map::set_model_name(w, SAVE_POINT);
    let common_models = COMMON_MODELS.map(|name| map::set_model_name(w, name));
    let state = st(w);
    state.models = models;
    state.lock_models = lock_models;
    state.axle_models = axle_models;
    state.door_model = door_model;
    state.chain_models = chain_models;
    state.broken_chain_models = broken_chain_models;
    state.rock_drill_model = rock_drill_model;
    state.chainsaw_model = chainsaw_model;
    state.save_point_model = save_point_model;
    state.common_models = common_models;
    state.lighting = 0;
    state.axle_turn = 0;
    state.door_turn = 0;
    if !flag(w, FLAG_146) || (flag(w, FLAG_193) && !flag(w, WATER_WORKS_SEEN)) {
        w.play.session_flags |= SESSION_NO_ENEMY_SPAWN;
    }
    if flag(w, THROUGH_ECLIPSE) {
        st(w).eclipse_darkness = q12(100.0);
    }
    if !flag(w, BRIDGE_DOWN) {
        st(w).axle_turn = deg(-49.94);
    }
    if flag(w, RESERVOIR_DOOR_OPEN) {
        st(w).door_turn = deg(8.0);
    }
    use_enemy_set(w);
    if flag(w, FLAG_132) && !flag(w, K_GORDON_DOOR_OPEN) {
        if let Some(word) = w.save.enemy_states.get_mut(ENEMY_WORD) {
            // Bits 8, 26 and 27 cleared.
            *word &= 0xF3FF_FEFF;
        }
    }
    let places = match w.save.difficulty {
        -1 => 2,
        0 => 3,
        _ => 4,
    } + 1;
    w.chars.limit = places;
    chars::reserve_place(w, places - 1);
}

/// The objects at the drawbridge, the reservoir and the other cells' fixed things this frame; the machinery's sound;
/// the lighting; the chainsaw and rock drill; the map's combined marks; the enemy states kept; the collision triggers;
/// the pick-ups on the ground.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    let mut triggers: u16 = 0;
    let cell_now = objects::harry_cell(w);
    let models = st(w).models.clone();
    if cell_now != cell(14, 25) {
        objects::show_by_flag(w, &models, OBJECTS);
    }
    // The fixed things each drawn from its cells, and outdoors from the cells beside them too while the ground under
    // them is drawn (decision FARTHER, objects::drawn_from); the rules below keep Harry's own cell.
    if objects::drawn_from(w, AXLE_PLACES[1], objects::in_cells(&[cell(14, 25)])) {
        let [_, _, axle, axle_back] = st(w).axle_models;
        let turn = [0, 0, st(w).axle_turn];
        map::add_object(w, axle, AXLE_PLACES[1], turn);
        map::add_object(w, axle_back, AXLE_PLACES[1], turn);
    }
    if cell_now == cell(14, 25) {
        objects::show_by_flag(w, &models, OBJECTS);
    }
    if objects::drawn_from(w, SAVE_POINT_AT_ANTIQUE.0, objects::in_cells(&[cell(14, 25)])) {
        let save_point = st(w).save_point_model;
        map::add_object(w, save_point, SAVE_POINT_AT_ANTIQUE.0, SAVE_POINT_AT_ANTIQUE.1);
    }
    if objects::drawn_from(w, AXLE_PLACES[0], objects::in_cells(&[cell(21, 13), cell(21, 14), cell(22, 14), cell(22, 13)])) {
        let [axle, axle_back, ..] = st(w).axle_models;
        let turn = [0, 0, st(w).axle_turn];
        map::add_object(w, axle, AXLE_PLACES[0], turn);
        map::add_object(w, axle_back, AXLE_PLACES[0], turn);
    }
    if objects::drawn_from(w, DOOR_PLACE, objects::in_cells(&[cell(9, 13)])) {
        let door_model = st(w).door_model;
        let turn = [0, st(w).door_turn, 0];
        map::add_object(w, door_model, DOOR_PLACE, turn);
        if !flag(w, RESERVOIR_CHAIN_GONE) {
            if !flag(w, RESERVOIR_CHAIN_HIT) {
                for model in st(w).chain_models {
                    map::add_object(w, model, CHAIN_PLACES[0], [0, 0, 0]);
                }
            } else {
                let [a, b, c, d] = st(w).broken_chain_models;
                let turn = [0, st(w).door_turn, 0];
                map::add_object(w, a, CHAIN_PLACES[1], turn);
                map::add_object(w, b, CHAIN_PLACES[1], turn);
                map::add_object(w, c, CHAIN_PLACES[0], [0, 0, 0]);
                map::add_object(w, d, CHAIN_PLACES[0], [0, 0, 0]);
            }
        }
    }
    if objects::drawn_from(w, SAVE_POINT_AT_ECLIPSE.0, objects::in_cells(&[cell(19, 22), cell(20, 22)])) {
        let models = st(w).lock_models;
        for (i, (_, y, open)) in LOCKS.into_iter().enumerate() {
            if !flag(w, open) {
                map::add_object(w, models[i], [LOCKS_AT[0], y, LOCKS_AT[1]], [0, 0, 0]);
            }
        }
        let save_point = st(w).save_point_model;
        map::add_object(w, save_point, SAVE_POINT_AT_ECLIPSE.0, SAVE_POINT_AT_ECLIPSE.1);
    }
    if objects::drawn_from(w, SAVE_POINT_AT_CHURCH.0, objects::in_cells(&[cell(19, 24), cell(20, 24)])) {
        let save_point = st(w).save_point_model;
        map::add_object(w, save_point, SAVE_POINT_AT_CHURCH.0, SAVE_POINT_AT_CHURCH.1);
    }
    match cell_now {
        _ if [cell(21, 13), cell(21, 14), cell(22, 14), cell(22, 13)].contains(&cell_now) => {
            if cell_now == cell(21, 13) {
                if flag(w, BRIDGE_TRIGGER) {
                    triggers |= 1 << 2;
                    if w.harry.position[0] > q12(198.0) {
                        clear_story_flag(w, BRIDGE_TRIGGER);
                    }
                } else {
                    triggers |= 1 << 1;
                }
            }
            if !flag(w, BRIDGE_DOWN) {
                triggers |= 1 << 3;
            }
            if flag(w, MARK_BRIDGE_CORRECTION) {
                clear_story_flag(w, MARK_61);
            } else {
                set_story_flag(w, MARK_61);
            }
        }
        _ => {}
    }
    // The drawbridge's machinery.
    if cell_now == cell(14, 25) {
        if flag(w, BRIDGE_SWITCHED_ON) {
            let delta_time = w.clock.delta_time;
            let state = st(w);
            if state.bridge_sound == 0 {
                state.bridge_sound = 1;
                state.bridge_loudness = q12(0.75) as i16;
                requests::request(w, s, MACHINERY);
            } else if state.bridge_sound == -1 {
                state.bridge_loudness = state.bridge_loudness.wrapping_add(maths::mul_fixed(delta_time, q12(0.25)) as i16);
                if state.bridge_loudness as i32 > q12(0.75) {
                    state.bridge_loudness = q12(0.75) as i16;
                    state.bridge_sound = 1;
                }
            }
            let loudness = st(w).bridge_loudness as i32 >> 5;
            requests::update_with_falloff(w, s, MACHINERY, MACHINERY_NEAR, loudness, q12(32.0), 0);
        }
    } else if cell_now == cell(22, 25) {
        if flag(w, BRIDGE_SWITCHED_ON) {
            if st(w).bridge_sound == 0 {
                st(w).bridge_sound += 1;
                requests::request(w, s, MACHINERY);
            }
            requests::update_with_falloff(w, s, MACHINERY, MACHINERY_FAR, 128, q12(16.0), 0);
        }
        if !flag(w, ROCK_DRILL_TAKEN) {
            set_story_flag(w, ROCK_DRILL_NEAR);
        } else {
            clear_story_flag(w, ROCK_DRILL_NEAR);
        }
    } else if st(w).bridge_sound != 0 {
        st(w).bridge_sound = 0;
        requests::stop(w, s, MACHINERY);
    }
    if !flag(w, ROCK_DRILL_TAKEN) && objects::drawn_from(w, ROCK_DRILL.1, objects::in_cells(&[cell(22, 25)])) {
        let model = st(w).rock_drill_model;
        map::add_object(w, model, ROCK_DRILL.1, ROCK_DRILL.2);
    }
    // The lighting.
    update_lighting(w, cell_now);
    if !flag(w, CHAINSAW_TAKEN) && objects::drawn_from(w, CHAINSAW.1, objects::in_cells(&[cell(13, 13), cell(14, 13)])) {
        let model = st(w).chainsaw_model;
        map::add_object(w, model, CHAINSAW.1, CHAINSAW.2);
    }
    if flag(w, MARK_BRADBURY_CROSS) && flag(w, MARK_BACHMAN_CROSS) && flag(w, MARK_ELROY_CROSS) {
        set_story_flag(w, MARK_BOTTOM_RIGHT_COMBO);
    }
    if flag(w, MARK_BLOCH_LEFT_CROSS) && flag(w, MARK_LEVIN_TOP_CROSS) && flag(w, MARK_BLOCH_RIGHT_CROSS) && flag(w, MARK_LEVIN_BOTTOM_CROSS) {
        set_story_flag(w, MARK_LEVIN_BLOCH_COMBO);
    }
    keep_enemy_states(w);
    w.map.physics.clear_flag_bits(0xFFFF);
    w.map.physics.set_flag_bits(triggers);
    let common = st(w).common_models;
    objects::show_pickups(w, &common, &GROUND_PICKUPS);
}

/// The light by the place Harry stands in: the drawbridge, the church, or the street (the flashlight off where it gets
/// lighter); the chainsaw shows in its cell.
fn update_lighting(w: &mut World, cell_now: i32) {
    let set = |w: &mut World, kind: u8, off: i32, on: i32| {
        environment::set_presets(w, off, on);
        st(w).lighting = kind;
    };
    if cell_now == cell(22, 25) {
        if st(w).lighting != 2 {
            set(w, 2, 6, 3);
            w.environment.flashlight_off(&mut w.save.item_toggles);
        }
    } else if cell_now == cell(19, 22) || cell_now == cell(20, 22) {
        if !flag(w, FLAG_134) && flag(w, THROUGH_ECLIPSE) {
            if st(w).lighting != 1 {
                set(w, 1, 6, 3);
            }
        } else if st(w).lighting != 3 {
            set(w, 3, 13, 13);
        }
    } else if cell_now == cell(19, 24) || cell_now == cell(20, 24) {
        if st(w).lighting != 3 {
            set(w, 3, 13, 13);
        }
    } else if cell_now == cell(13, 13) || cell_now == cell(14, 13) {
        if !flag(w, CHAINSAW_TAKEN) {
            set_story_flag(w, CHAINSAW_NEAR);
        } else {
            clear_story_flag(w, CHAINSAW_NEAR);
        }
    } else if st(w).lighting != 1 {
        if flag(w, FLAG_134) || !flag(w, THROUGH_ECLIPSE) {
            environment::set_presets(w, 1, 1);
            w.environment.flashlight_off(&mut w.save.item_toggles);
        } else {
            environment::set_presets(w, 6, 3);
        }
        st(w).lighting = 1;
    }
}

// ---- Harry's padlock (the map's hook in Harry's frame) ------------------------------------------------------------------

/// The padlock on the gate (the place's character 5) while Harry is in its corner: set up there the first time (a small
/// still character with 400 health), a padlock to hit while he is near with a weapon and it is locked (flag 167, not yet
/// broken: 168), broken when its health runs out (a gun breaks it at once, the knife at half damage). Out of the corner
/// the place is cleared.
pub fn gate_padlock(w: &mut World) {
    const SLOT: usize = 5;
    const AT: Vector = [-0x106000, -4505, -0x68000];
    let [x, _, z] = w.harry.position;
    while w.chars.list.len() <= SLOT {
        w.chars.list.push(chars::Character::default());
    }
    if !(x < -0xFF000 && z > -0x6E000 && z < -0x64000) {
        let c = &mut w.chars.list[SLOT];
        c.control_state = 0;
        c.state_step = 0;
        c.kind = chars::NONE;
        c.health = 0;
        return;
    }
    let dx = AT[0].wrapping_sub(x);
    let dz = AT[2].wrapping_sub(z);
    let distance = maths::sqrt(dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz)) as u32) as i32;
    let set_up = {
        let c = &w.chars.list[SLOT];
        c.control_state == 0 || c.state_step == 0
    };
    // Set up, the padlock is a character of its own: a new id, as every character made in a place takes (our list is
    // followed by id where the original's is by place; without one, Harry's aim, which finds its target by id, found
    // the first empty place's and turned to the world's origin).
    let id = set_up.then(|| chars::new_id(&mut w.chars));
    let c = &mut w.chars.list[SLOT];
    if let Some(id) = id {
        c.id = id;
        c.health = 400 << 12;
        c.control_state = c.control_state.wrapping_add(1);
        c.shape.top = -819;
        c.shape.bottom = 819;
        c.shape.radius = 204;
        c.shape.outer_radius = 2048;
        c.spawn_point = 0;
        c.shape.eyes = 0;
        c.shape.box_x = 0;
        c.shape.box_z = 0;
        c.shape.cylinder_x = 0;
        c.shape.cylinder_z = 0;
        c.position = AT;
        c.shape.state = crate::physics::STATE_NPC;
        c.state_step = c.state_step.wrapping_add(1);
        c.flags |= 4;
        c.anim.visible = false;
        c.anim.unlocked = false;
    }
    let (locked, broken) = (flag(w, 167), flag(w, 168));
    let c = &mut w.chars.list[SLOT];
    let hit_it = distance < 8192 && locked && !broken && w.items.weapon.attack >= 0;
    if c.health > 0 {
        c.kind = if hit_it { PADLOCK } else { chars::NONE };
    } else {
        let was = c.kind;
        c.kind = chars::NONE;
        if locked && was == PADLOCK {
            c.flags |= 1;
            set_story_flag(w, 168);
        }
    }
    let attack = w.items.weapon.attack as i32;
    let c = &mut w.chars.list[SLOT];
    if c.damage != 0 {
        if attack % 10 == 0 {
            c.damage >>= 1;
        }
        if attack >= 32 {
            c.health = -1;
        } else {
            c.health = c.health.wrapping_sub(c.damage);
        }
        c.damage = 0;
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn town_world() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        w.save.map = 10;
        w.save.enemy_states = vec![u32::MAX; 43];
        crate::maps::start_state(&mut w);
        w
    }

    /// The enemy set: by its flag, none chosen set 0 (its flag set now); set 1 counts as 2 between flags 131 and 181.
    #[test]
    fn the_enemy_set() {
        let mut w = town_world();
        assert_eq!(enemy_set(&mut w), 0);
        assert!(flag(&w, ENEMY_SET_0));
        choose_enemies(&mut w, 1);
        assert_eq!((enemy_set(&mut w), w.chars.spawn_set), (1, Some(1)));
        set_story_flag(&mut w, FLAG_131);
        assert_eq!(enemy_set(&mut w), 2);
        set_story_flag(&mut w, FLAG_181);
        assert_eq!(enemy_set(&mut w), 1);
    }

    /// The sets' words in the save: the set's into the place's on use, the place's back as it is kept into the word the
    /// file's table names for the set (the disc's: the set's own number; here set 1 names word 7 to show it is read).
    #[test]
    fn enemy_words() {
        use crate::records::maps::SpawnSet;
        let sets = [0, 7, 2].map(|save_word| SpawnSet { points: Vec::new(), save_word }).to_vec();
        let mut w = world(Map { name: NAME.into(), spawn_sets: sets, ..map0_s00() });
        w.map.name = NAME.into();
        w.save.map = 10;
        w.save.enemy_states = vec![u32::MAX; 43];
        crate::maps::start_state(&mut w);
        w.save.enemy_states[1] = 0b101;
        choose_enemies(&mut w, 1);
        assert_eq!(w.save.enemy_states[ENEMY_WORD], 0b101);
        w.save.enemy_states[ENEMY_WORD] = 0b111;
        keep_enemy_states(&mut w);
        assert_eq!((w.save.enemy_states[7], w.save.enemy_states[1]), (0b111, 0b101));
    }

    /// Entering the place: enemies stay away before the café is left; the limit and the reserved place by difficulty.
    #[test]
    fn entering() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = town_world();
            w.save.difficulty = 0;
            init_world_objects(&mut w, s);
            assert_ne!(w.play.session_flags & SESSION_NO_ENEMY_SPAWN, 0);
            assert_eq!(w.chars.limit, 4);
            assert!(w.chars.list[3].used);
            assert_eq!(w.chars.spawn_set, Some(0));
        });
    }

    /// The doghouse's note: the steps past the picture coming up give the flag at step 5 and the note at the end.
    #[test]
    fn the_doghouse_note() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = town_world();
            w.states.play_steps[0] = 5;
            doghouse_note(&mut w, s);
            assert!(flag(&w, DOGHOUSE_NOTE_FOUND));
        });
    }

    /// The event table: the place's functions run from the file's order.
    #[test]
    fn the_event_table() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = town_world();
            event(&mut w, s, 26);
            assert_eq!((flag(&w, ENEMY_SET_0), w.states.play_state), (true, PlayState::Gameplay));
            let mut w = town_world();
            event(&mut w, s, 99);
            assert_eq!(w.states.play_state, PlayState::default());
        });
    }

    /// The padlock: out of its corner the place is cleared; in it set up once with 400 health.
    #[test]
    fn the_padlock() {
        let mut w = town_world();
        w.harry.position = [-0x100000, 0, -0x68000];
        gate_padlock(&mut w);
        assert_eq!(w.chars.list[5].health, 400 << 12);
        w.harry.position = [0, 0, 0];
        gate_padlock(&mut w);
        assert_eq!((w.chars.list[5].health, w.chars.list[5].kind), (0, chars::NONE));
    }

    /// The bridge's flags when it is down; the map's mark corrected only if it was crossed out.
    #[test]
    fn the_bridge_down() {
        let mut w = town_world();
        bridge_down(&mut w);
        assert!(flag(&w, BRIDGE_RUNNING) && flag(&w, BRIDGE_DOWN) && !flag(&w, MARK_BRIDGE_CORRECTION));
        set_story_flag(&mut w, MARK_BRIDGE_CROSS);
        bridge_down(&mut w);
        assert!(flag(&w, MARK_BRIDGE_CORRECTION) && flag(&w, MARK_BRIDGE_ARROW));
    }

    /// The chunks' pairs of the pick-ups read as the game reads them.
    #[test]
    fn a_pickup_in_its_chunk() {
        let p = GROUND_PICKUPS[0];
        assert!(objects::in_chunk(-60 * 4096, p.x.0, p.x.1, p.x.2, p.x.3));
        assert!(objects::in_chunk(-1, p.z.0, p.z.1, p.z.2, p.z.3));
    }

}
