// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map0_s01's own code: the café where Harry wakes after the alley, and the streets round it.
//!
//! The story here: Harry wakes at a table in the café and talks with Cybil along the café's cutscene track (skippable);
//! she gives him the handgun and leaves. He finds the knife, the flashlight and the town map on the counters (and,
//! later, the radio); taking the map, the Air Screamer flies past the window along the second track while Harry
//! stands still. Leaving with the knife and the map, the radio hisses and the monster crashes through the glass (the
//! second track again), then the fight; its death ("This is not a dream!"). The café's look follows the story (whole,
//! the outside before the crash, broken), and the radio's static sounds from the radio's place while it hisses. Two
//! health drinks lie outside.
//!
//! Each event function is a play state's function run once a frame through its steps (`w.states.play_steps`), as in
//! map0_s00. The map's own values from frame to frame are `State`'s (decision MAPOWN), held in `w.maps`; the code's
//! own constants (the voice commands, the counter items' places, the radio's and the drinks' places, the glass's
//! flight) are named here, read from the map's file.
//!
//! Facts: Version 2's maps/map0_s01.rs and Version 1's (their maths, branches, order and values; the paper-map pacing
//! at Version 1's map0_s01.rs:746), the map's file on the player's disc (the event table's functions, the voice
//! commands and the places the code reads, at the addresses Version 2 names), the main program's names of the common
//! pick-ups' models.
//!
//! Left out, with who decided it (GUARD.md question 3, the console's): the drive's seek before the paper map's picture,
//! the screen memory the picture covered kept aside and put back, the interlaced screen and the buffer swap around it
//! (the paper map is a 2D picture over the held scene, drawn by its number); the debug text's place. Cybil's warning is
//! sought ahead of time as the game does it (its sound asked for ahead). The track and the models are read at once, the event's
//! tick waiting for the file queue as the game's own wait does (frame::wait_for_loads).

use engine::Services;

use crate::anim::cutscene;
use crate::effects::glass;
use crate::effects::snow_maps::SnowMap;
use crate::events::{
    self, AnimCommand, BORDERS_SHOWN, CommonPickup, FADE_AUTO, FADE_BLACK, FADE_CUTSCENE_BORDERS, FADE_SCREEN_BORDERS,
    FADE_START, FADE_WAIT, ItemCommand, Walker, set_story_flag, story_flag,
};
use crate::files::Asked;
use crate::items;
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::{MapState, clear_story_flag};
use crate::maths::{self, Vector};
use crate::play::{MUSIC_FLAG_6, SESSION_CUTSCENE, SESSION_FLAG_5};
use crate::records::anims::Cutscene;
use crate::sound::requests;
use crate::chars::air_screamer;
use crate::{PlayState, World, chars, environment, harry, map};

/// `x` in 4096ths, as the game writes it (`x * 4096` in single precision, cut toward zero).
const fn q12(x: f32) -> i32 {
    (x * 4096.0) as i32
}

/// `degrees` as an angle (4096 to a turn), the same way.
const fn deg(degrees: f32) -> i16 {
    (degrees / 360.0 * 4096.0) as i32 as i16
}

// ---- Story flags ----------------------------------------------------------------------------------------------------

/// The items taken in the café; the knife and the map both (43).
const KNIFE_TAKEN: i32 = 35;
const FLASHLIGHT_TAKEN: i32 = 36;
const RADIO_TAKEN: i32 = 37;
const MAP_TAKEN: i32 = 38;
const KNIFE_AND_MAP_TAKEN: i32 = 43;
/// The movie before the café started (39), the café's cutscene started (40).
const MOVIE_STARTED: i32 = 39;
const CAFE_STARTED: i32 = 40;
/// The Air Screamer's flight past the window seen (41) and over (42); its crash started (45), seen past the radio part
/// (46) and over (47); it died (48), its death seen (51).
const FLIGHT_SEEN: i32 = 41;
const FLIGHT_OVER: i32 = 42;
const CRASH_STARTED: i32 = 45;
const CRASH_PAST_RADIO: i32 = 46;
const CRASH_OVER: i32 = 47;
const AIR_SCREAMER_DIED: i32 = 48;
const AIR_SCREAMER_DEATH_SEEN: i32 = 51;
/// Cybil's talk over (49); the radio is on (50) and hissing (52).
const CYBIL_TALK_OVER: i32 = 49;
const RADIO_ON: i32 = 50;
const RADIO_HISSING: i32 = 52;
/// The two health drinks outside taken.
const DRINK_1_TAKEN: i32 = 596;
const DRINK_2_TAKEN: i32 = 597;
/// Other maps' flags read here: the fog's change (159 set and 134 not), the music's (146).
const FLAG_134: i32 = 134;
const FLAG_146: i32 = 146;
const FLAG_159: i32 = 159;

// ---- The code's own values (decision MAPOWN (b)), read from the map's file --------------------------------------------

/// The voice commands of the café's spoken messages, of the crash's and of the death's.
const VOICE_COMMANDS: [u16; 43] = [
    4127, 4130, 4097, 4136, 4099, 4112, 4105, 4125, 4123, 4144, 4121, 4104, 4143, 4147, 4117, 4129, 4120, 4103, 4135, 4134,
    4142, 4148, 4140, 4141, 4111, 4106, 4118, 4146, 4114, 4139, 4122, 4102, 4116, 4137, 4128, 4107, 4133, 4110, 4115, 4113,
    4145, 4124, 4098,
];
const CRASH_VOICE_COMMANDS: [u16; 2] = [4138, 4100];
const DEATH_VOICE_COMMANDS: [u16; 1] = [4101];

/// Where the radio sounds from; where Cybil's car door sounds as she leaves.
const RADIO_PLACE: Vector = [9420, -2457, 1121894];
const CYBIL_LEAVES: Vector = [3276, -4915, 1103872];

/// The glass's two breaks in the crash: where the pane is, which way its shards fly, where its sound plays.
const GLASS_1: [Vector; 3] = [[3276, -5734, 1096499], [1228, -5734, 1096499], [3276, -7372, 1096499]];
const GLASS_2: [Vector; 3] = [[3276, -5734, 1121894], [1228, -5734, 1121894], [3276, -7372, 1081753]];

/// The two health drinks' places and turns.
const DRINK_1: (Vector, [i16; 3]) = ([20889, -4096, 1121075], [0, 591, 0]);
const DRINK_2: (Vector, [i16; 3]) = ([20275, -4096, 1095680], [0, 785, 0]);

/// Where the café's models stand (unturned).
const CAFE_PLACE: Vector = [0, 0, q12(280.0)];

/// The café's models, by look: whole (the building, its inside), broken (the building, two panes), the outside before
/// the crash (two).
const CAFE_WHOLE: &str = "IN_BLD1_";
const CAFE_INSIDE: &str = "IN1_HIDE";
const CAFE_BROKEN: [&str; 3] = ["BRK_BLD1", "BRK_GLS1", "BRK_GLS2"];
const CAFE_OUTSIDE: [&str; 2] = ["OUT1_HID", "OUT_BLD_"];

/// The counter items: their model, place and turn (x and y; the game stores them in one word). The knife's, the
/// flashlight's, the map's, the radio's.
const KNIFE: (&str, Vector, [i16; 3]) = ("KNIFE_HI", [20848, -4136, 0x0011_21EB], [0, 0x016C, 0]);
pub(crate) const FLASHLIGHT: (&str, Vector, [i16; 3]) = ("FLASH_HI", [21217, -4096, 0x0010_B47A], [-34, 0x04EE, 0]);
const TOWN_MAP: (&str, Vector, [i16; 3]) = ("MAP_HIDE", [21463, -4096, 0x0010_B35C], [0, 0x0288, 0]);
const RADIO: (&str, Vector, [i16; 3]) = ("RADIO_HI", [9461, -2457, 0x0011_1F33], [0, 0x0688, 0]);

/// The common pick-ups' models the map names (the game's common names 2 to 7, the main program's): a first aid kit, a
/// health drink, an ampoule, bullets, shells, shotgun shells.
const COMMON_MODELS: [&str; 6] = ["AIDKIT_N", "DRINK_NE", "AMPULE_N", "BULLET_N", "SHELL_NE", "SHOT_NEA"];
const DRINK_MODEL: usize = 1;

/// The tracks' names: Harry's, Cybil's, the Air Screamer's; the two cutscenes.
const HERO: &[u8] = b"HERO";
const SIBYL: &[u8] = b"SIBYL";
const BIRD: &[u8] = b"BIRD";
const CAFE_TRACK: &str = "cutscenes/CAFE";
const CAFE2_TRACK: &str = "cutscenes/CAFE2";

/// Characters: the Air Screamer, Cybil.
const AIR_SCREAMER: i32 = 2;
const CYBIL: i32 = chars::npc::CYBIL;
/// The story character's (and the monster's) place: the first character's.
const FIRST: usize = 0;

/// The items given and taken here.
const HANDGUN: u8 = items::HANDGUN;
const KITCHEN_KNIFE: u8 = items::KITCHEN_KNIFE;
const FLASHLIGHT_ITEM: u8 = items::FLASHLIGHT;
const POCKET_RADIO: u8 = items::POCKET_RADIO;
/// The town map: its paper map (shown at the paper map pick-up's brightness, maps/pickups.rs).
const TOWN_PAPER_MAP: i32 = 1;

/// Sounds: the radio's static, two loops; Cybil leaving; the crash's glass; Cybil's warning (a voice line); the sound
/// tasks after Cybil leaves and at the talk's end.
const RADIO_STATIC: i32 = 1321;
const RADIO_STATIC_2: i32 = 1322;
const CYBIL_DOOR: i32 = 1357;
const GLASS_SOUND_1: i32 = 1373;
const GLASS_SOUND_2: i32 = 1374;
const GLASS_SOUND_3: i32 = 1375;
const CYBIL_WARNING: i32 = 4108;
const TASK_19: i32 = 19;
const TASK_23: i32 = 23;

/// Music: the songs; the layers (the first, the second; keep playing; fade them all out).
const TRACK_6: i32 = 6;
const TRACK_9: i32 = 9;
const TRACK_30: i32 = 30;
const LAYER_1: u32 = requests::FIRST_LAYER;
const LAYER_2: u32 = 2;
const KEEP_ALIVE: u32 = requests::KEEP_ALIVE;
const MUTE_ALL: u32 = requests::MUTE_ALL;

/// The session's switches 5 and 9, on while the Air Screamer is about.
const SESSION_FLAG_9: u32 = 512;
const MONSTER_ABOUT: u32 = SESSION_FLAG_5 | SESSION_FLAG_9;
/// The radio is on (the save's item toggles).
const RADIO_SWITCHED_ON: u32 = 1;

/// The skip button's place in the controls; the step the café cutscene skips to.
const SKIP: usize = 2;
const SKIP_STEP: i32 = 52;

/// Harry's state as he falls backward after the crash, and his speed back (4.12 metres a second).
const FALL_BACKWARD: i32 = 4;
const FALL_SPEED: i16 = 9420;
/// The handgun's attack (Harry's first gun), and none.
const FIRST_GUN: i8 = 32;
const NO_WEAPON: i8 = -1;

/// Where Harry stands looking at the window after taking the map, and how far he may move before the flight ends.
const WINDOW_X: i32 = q12(4.586);
const WINDOW_Z: i32 = q12(267.2852);
const WINDOW_REACH: i32 = q12(0.7);

// ---- The map's state (decision MAPOWN (a)) ----------------------------------------------------------------------------

/// The map's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// The time on the running track (4096ths of a keyframe), or -1: none.
    pub cutscene_time: i32,
    /// The track read while it is asked, and the track once taken (the café's, then the second).
    pub track_read: Option<Asked>,
    pub track: Option<Cutscene>,
    /// The voice line of the running spoken message.
    pub voice_line: u8,
    /// The camera's place and look target along the track.
    pub camera_target: Vector,
    pub look_target: Vector,
    /// Cybil is in the shot; her turn at the end of the talk's first part (0-2).
    pub cybil_shown: bool,
    pub cybil_turn: u8,
    /// The radio's loudness.
    pub radio_volume: u8,
    /// How long Harry has stood looking at the window after taking the map (4096ths of a second, as 16 bits).
    pub standing_time: i16,
    /// The café's models (their numbers among the world objects' models): whole, inside, broken, outside; the counter
    /// items' (knife, flashlight, map, radio); the common pick-ups'.
    pub whole_model: usize,
    pub inside_model: usize,
    pub broken_models: [usize; 3],
    pub outside_models: [usize; 2],
    pub item_models: [usize; 4],
    pub common_models: [usize; 6],
    /// The event waiting for the file queue inside its tick, and what it does once it is over.
    pub loads_wait: Option<AfterLoads>,
    /// The Air Screamer set up on the map's entry after the map was taken: its track's read, done on the first frame
    /// its files are in.
    pub flight_set_up: bool,
}

/// What an event's step does once its wait for the file queue is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterLoads {
    /// The café's track in: Cybil's model asked (every other freed), then the wait for it.
    CafeTrack,
    /// Cybil's model in: Cybil spawned at the table, the timeline at 0.
    CybilModel,
    /// The town map taken, the monster's model and the second track in: the monster on its track past the window.
    Flight,
    /// The town map's picture in: the map shown with its question.
    TownMap,
}

impl State {
    /// The values the map has as its file is read: no track; every other 0.
    pub fn start() -> State {
        State { cutscene_time: -1, ..State::default() }
    }
}

// ---- The place's row ------------------------------------------------------------------------------------------------

/// The place's name.
pub const NAME: &str = "map0_s01";

/// The place's row in the place table: its state, its hooks, its snow, its characters.
pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    snow_and_rain: Some(SnowMap::Map0S01),
    room_music: Some(room_music),
    event: Some(event),
    waits_for_loads: Some(waits_for_loads),
    resume: Some(resume_after_loads),
    characters: CHARACTERS,
    ..NONE
};

/// Each character kind's update on this place (the map's header): kind 2 the Air Screamer's, 26 Cybil's.
const CHARACTERS: &[(i32, chars::Update)] = &[(AIR_SCREAMER, chars::Update::AirScreamer), (CYBIL, chars::Update::Cybil)];

/// The map's state as its file is read.
fn start_map_state() -> MapState {
    MapState::Map0S01(Box::new(State::start()))
}

/// The map's state (made at its start values if the map's file read has not made it).
fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map0S01(_)) {
        w.maps = MapState::Map0S01(Box::new(State::start()));
    }
    match &mut w.maps {
        MapState::Map0S01(state) => state,
        _ => unreachable!(),
    }
}

// ---- Helpers ----------------------------------------------------------------------------------------------------------

fn flag(w: &World, f: i32) -> bool {
    story_flag(w, f)
}

/// The event's step.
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

/// A fade of the picture or the borders: command, out or in, kind, on the step.
fn fade(w: &mut World, command: u32, fade_out: bool, kind: i32) {
    events::screen_fade(w, command, fade_out, kind, 0, false);
}

/// The event's animation command for Harry or the story character (the first character's place).
fn animate(w: &mut World, who: Walker, state: i32) {
    events::animate(w, AnimCommand::SetState, who, state, false);
}

/// A spoken message of the café, its voice commands `voices`.
fn say(w: &mut World, s: &mut Services<'_>, message: i32, voices: &[u16]) {
    let line = st(w).voice_line;
    let after = events::show_spoken_message(w, s, message, voices, line);
    st(w).voice_line = after;
}

/// The track's time moved on by the event command: at `speed` keyframes a second from `start` to `end` (whole
/// keyframes), held at the end if `clamp`, the step on at the end if `then_next`.
fn advance(w: &mut World, speed: i32, start: i32, end: i32, clamp: bool, then_next: bool) {
    let time = st(w).cutscene_time;
    let time = events::advance_cutscene_timer(w, time, speed, q12(start as f32), q12(end as f32), clamp, then_next);
    st(w).cutscene_time = time;
}

/// The track's time moved on at `speed` keyframes a second up to `end`; at the end, the next step when `then_next`.
fn advance_timer(w: &mut World, speed: i32, end: i32, then_next: bool) {
    let delta_time = w.clock.delta_time;
    let state = st(w);
    let time = state.cutscene_time.wrapping_add(maths::mul_fixed(delta_time, speed));
    state.cutscene_time = time.min(end);
    if then_next && state.cutscene_time >= end {
        next_step(w);
    }
}

/// Where the track's character `name` is at `time` (zeros where the track has none, as the game takes them).
fn on_track(w: &mut World, name: &[u8], time: i32) -> (Vector, [i16; 3]) {
    st(w).track.as_ref().and_then(|t| cutscene::character(t, name, time)).unwrap_or_default()
}

/// Harry placed along the track at `time`.
fn place_harry(w: &mut World, time: i32) {
    let (position, rotation) = on_track(w, HERO, time);
    w.harry.position = position;
    w.harry.rotation = rotation;
}

/// The first character placed along the track's character `name` at `time`.
fn place_first(w: &mut World, name: &[u8], time: i32) {
    let (position, rotation) = on_track(w, name, time);
    let c = crate::maps::first_character(w);
    c.position = position;
    c.rotation = rotation;
}

/// The camera along the track at `time`, warped there: its projection, its place and what it looks at.
fn camera_along_track(w: &mut World, time: i32) {
    let Some((at, along)) = st(w).track.as_ref().map(|t| (cutscene::camera_at(t, time), crate::camera::Along::track(t, time))) else {
        return;
    };
    let state = st(w);
    state.camera_target = at.position;
    state.look_target = at.look_at;
    w.camera.set_projection(at.projection as i16);
    w.camera.move_along(at.position, None, along);
    w.camera.look_along(at.look_at, None, along);
}

/// Track `name` asked for; the event's tick waits for it (`then` once in).
fn read_track(w: &mut World, s: &mut Services<'_>, name: &str) {
    let asked = w.files.request_record::<Cutscene>(s.loads, name);
    st(w).track_read = Some(asked);
}

/// The track asked for taken once in.
fn take_track(w: &mut World, s: &mut Services<'_>) {
    if let Some(asked) = st(w).track_read.take() {
        let track = s.loads.take::<Cutscene>(asked.load);
        st(w).track = track;
    }
}

/// Kind `kind`'s model asked for with every other character's model freed first (the game's load into the first
/// character slot, freeing all).
fn load_alone(w: &mut World, s: &mut Services<'_>, kind: i32) {
    chars::free_models(w, s);
    chars::load_model(w, s, kind);
}

/// An event's step's wait for the file queue inside its tick (the game's own wait over its frames,
/// frame::wait_for_loads; the characters' models set up after it, their pictures waited for too: the game's set-up of a
/// model ends with it ready to draw); once it is over, what the step does after it. False while it waits: the tick
/// resumes here (`resume_after_loads`).
fn after_loads(w: &mut World, s: &mut Services<'_>) -> bool {
    loop {
        if !crate::frame::wait_for_loads(w, s) {
            return false;
        }
        chars::finish_loads(w, s);
        if w.files.length() != 0 {
            continue;
        }
        match st(w).loads_wait.take() {
            Some(AfterLoads::CafeTrack) => {
                take_track(w, s);
                load_alone(w, s, CYBIL);
                st(w).loads_wait = Some(AfterLoads::CybilModel);
            }
            Some(AfterLoads::CybilModel) => {
                chars::spawn(w, CYBIL, 0, q12(4.4), q12(269.9), deg(0.0), 2);
                st(w).cutscene_time = 0;
                next_step(w);
                return true;
            }
            Some(AfterLoads::Flight) => {
                take_track(w, s);
                monster_past_window(w);
                return true;
            }
            Some(AfterLoads::TownMap) => {
                next_step(w);
                return true;
            }
            None => return true,
        }
    }
}

/// An event waiting for the file queue inside its tick.
pub fn waits_for_loads(w: &World) -> bool {
    matches!(&w.maps, MapState::Map0S01(state) if state.loads_wait.is_some())
}

/// The tick resumed in an event's wait for the file queue: the wait, then the rest of the event's step and of its
/// function. True once the event's function has ended.
pub fn resume_after_loads(w: &mut World, s: &mut Services<'_>) -> bool {
    let wait = st(w).loads_wait;
    if !after_loads(w, s) {
        return false;
    }
    match wait {
        Some(AfterLoads::CafeTrack | AfterLoads::CybilModel) => cafe_rest(w, s),
        Some(AfterLoads::Flight) => fade(w, FADE_WAIT, false, FADE_BLACK),
        Some(AfterLoads::TownMap) => ask_about_town_map(w, s),
        None => {}
    }
    true
}

// ---- Harry's steps of this map's own --------------------------------------------------------------------------------

/// Harry holds the handgun as a hidden prop as Cybil hands it over: the handgun's attack set, the last attack's weapon
/// put in his hand, the attack none again; the item in his hand hidden.
fn hold_handgun_prop(w: &mut World) {
    w.items.weapon.attack = FIRST_GUN;
    items::held::hold_last_weapon(&mut w.items);
    w.items.weapon.attack = NO_WEAPON;
    items::held::show(w, false);
}

/// Harry falls backward (moving back at 2.3 metres a second).
fn fall_backward(w: &mut World) {
    let h = &mut w.harry;
    h.speed = FALL_SPEED;
    h.move_heading = 2048;
    h.heading_offset = 2048;
    harry::set_state(h, FALL_BACKWARD);
}

// ---- Music and world objects ------------------------------------------------------------------------------------------

/// The room's music: on entering (`room_song` 1) the song, else its layers.
fn room_music(w: &mut World, s: &mut Services<'_>, room_song: u32) {
    if room_song != 0 { music_on_entry(w) } else { music_layers(w, s) }
}

/// The song on entering: 9 before the talk with Cybil is over, 30 after it, 6 once the Air Screamer is dead.
pub fn music_on_entry(w: &mut World) {
    let song = if flag(w, AIR_SCREAMER_DIED) {
        TRACK_6
    } else if !flag(w, CYBIL_TALK_OVER) {
        TRACK_9
    } else {
        TRACK_30
    };
    requests::change_song(w, song);
}

/// The music's layers: with flag 146 the first; before the talk (and before the monster died) the second after the
/// movie on song 9, else the first muted, changing at once; after the crash, kept going until the monster is dead,
/// then the first fading out slowly; otherwise the first, a third a second.
pub fn music_layers(w: &mut World, s: &mut Services<'_>) {
    let mut fade_speed = q12(0.333);
    let layers;
    if flag(w, FLAG_146) {
        layers = LAYER_1;
    } else if !(flag(w, AIR_SCREAMER_DIED) || flag(w, CYBIL_TALK_OVER)) {
        fade_speed = q12(240.0);
        layers = if flag(w, MOVIE_STARTED) && w.sound.requests.song as i32 == TRACK_9 { LAYER_2 } else { LAYER_1 | MUTE_ALL };
    } else if flag(w, CRASH_OVER) {
        if !flag(w, AIR_SCREAMER_DIED) {
            fade_speed = q12(240.0);
            layers = KEEP_ALIVE;
        } else {
            fade_speed = q12(0.125);
            layers = LAYER_1 | MUTE_ALL;
        }
    } else {
        layers = LAYER_1;
    }
    requests::update_layers(w, s, layers, fade_speed, None);
}

/// The café's models and items as the map is entered: the café's looks, the four counter items, the radio's
/// loudness; with the café's cutscene seen and the crash not over, the monster about and its model asked (after the
/// map, it is set up on its track once its files are in); the fog of another map's flag; the track's time and the
/// standing time at 0; the common pick-ups' models.
pub fn init_world_objects(w: &mut World, s: &mut Services<'_>) {
    st(w).radio_volume = 224;
    let whole = map::set_model_name(w, CAFE_WHOLE);
    let inside = map::set_model_name(w, CAFE_INSIDE);
    let broken = CAFE_BROKEN.map(|name| map::set_model_name(w, name));
    let outside = CAFE_OUTSIDE.map(|name| map::set_model_name(w, name));
    let item_models = [KNIFE.0, FLASHLIGHT.0, TOWN_MAP.0, RADIO.0].map(|name| map::set_model_name(w, name));
    let state = st(w);
    (state.whole_model, state.inside_model, state.broken_models, state.outside_models) = (whole, inside, broken, outside);
    state.item_models = item_models;
    if flag(w, CAFE_STARTED) && !flag(w, CRASH_OVER) {
        w.play.session_flags |= MONSTER_ABOUT;
        load_alone(w, s, AIR_SCREAMER);
        if flag(w, MAP_TAKEN) {
            read_track(w, s, CAFE2_TRACK);
            st(w).flight_set_up = true;
        }
    }
    if flag(w, FLAG_159) && !flag(w, FLAG_134) {
        environment::set_presets(w, 6, 3);
    }
    let state = st(w);
    state.cutscene_time = 0;
    state.standing_time = 0;
    let common = COMMON_MODELS.map(|name| map::set_model_name(w, name));
    st(w).common_models = common;
}

/// The monster set up on the map's entry after the map was taken, on the first frame its files are in: spawned off the
/// map (x -10 m: the game's 1048566 m wraps to it), gliding at once, the second track taken.
fn set_up_flight(w: &mut World, s: &mut Services<'_>) {
    if !st(w).flight_set_up || w.files.length() != 0 {
        return;
    }
    st(w).flight_set_up = false;
    chars::finish_loads(w, s);
    chars::spawn(w, AIR_SCREAMER, 0, -40960, q12(280.0), deg(0.0), 12);
    air_screamer::glide_now(w, s, FIRST);
    take_track(w, s);
}

/// Each frame: the counter items not taken; the knife-and-map flag; the café's look (whole, the outside before the
/// crash, broken); after the map, the Air Screamer's flight past the window once Harry moves or after 7.5 s (it
/// leaves when its track ends or Harry walks off), never before the monster is set up (the game sets it up as the map
/// is entered, before any frame); its death noted; the radio's static from the radio's place; the two health drinks
/// outside when Harry is in their chunk.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    set_up_flight(w, s);
    for (model, place, angles) in counter_items_shown(w) {
        map::add_object(w, model, place, angles);
    }
    if flag(w, KNIFE_TAKEN) && flag(w, MAP_TAKEN) {
        set_story_flag(w, KNIFE_AND_MAP_TAKEN);
    } else {
        clear_story_flag(w, KNIFE_AND_MAP_TAKEN);
    }
    draw_cafe(w, cafe_look(w));
    if flag(w, MAP_TAKEN) && !flag(w, FLIGHT_OVER) && !st(w).flight_set_up {
        flight(w);
    }
    let monster = w.chars.list.first().map(|c| (c.kind, c.health));
    if flag(w, CRASH_OVER) && matches!(monster, Some((AIR_SCREAMER, -1))) {
        set_story_flag(w, AIR_SCREAMER_DIED);
        clear_story_flag(w, CYBIL_TALK_OVER);
        clear_story_flag(w, RADIO_ON);
    }
    if flag(w, RADIO_HISSING) {
        if w.sound.requests.music_flags & MUSIC_FLAG_6 != 0 {
            requests::request(w, s, RADIO_STATIC);
            requests::request(w, s, RADIO_STATIC_2);
        }
        let loudness = st(w).radio_volume as i32;
        requests::update_with_falloff(w, s, RADIO_STATIC, RADIO_PLACE, loudness, q12(16.0), 0);
        requests::update_with_falloff(w, s, RADIO_STATIC_2, RADIO_PLACE, loudness, q12(16.0), 0);
        set_story_flag(w, RADIO_HISSING);
    }
    let drink = st(w).common_models[DRINK_MODEL];
    for (i, ((place, angles), taken)) in [(DRINK_1, DRINK_1_TAKEN), (DRINK_2, DRINK_2_TAKEN)].into_iter().enumerate() {
        // (Drawn from the chunks beside too while the ground under it is drawn: decision FARTHER.)
        let gate = |x, z| harry_in_chunk_from(x, 0, 0, -1, 1) && harry_in_chunk_from(z, 1, 7, -1, 7);
        if crate::maps::objects::drawn_from(w, place, gate) && !flag(w, taken) {
            map::add_one_of(w, drink, i, place, angles);
        }
    }
}

/// Whether Harry's coordinate `harry` is in a chunk: its 40 m count plus the offset of its side equals that side's
/// chunk (the positive side from `positive_offset`, the negative, 0 included, from `negative_offset`).
fn harry_in_chunk_from(harry: i32, positive_offset: i32, positive_chunk: i32, negative_offset: i32, negative_chunk: i32) -> bool {
    let n = harry / (40 * 4096);
    (harry > 0 && n + positive_offset == positive_chunk) || (harry <= 0 && n + negative_offset == negative_chunk)
}

/// The Air Screamer's flight past the window after the map: once seen, along the second track at the monster's
/// animation speed up to keyframe 25 (the game works the step out twice, reading the speed twice); at its end or once
/// Harry walks 0.7 m off, over: the camera back to automatic, the monster put away up and out. Before it is seen, it
/// starts once Harry moves or turns from where the map left him, or after 7.5 s standing there.
fn flight(w: &mut World) {
    let delta_time = w.clock.delta_time;
    if flag(w, FLIGHT_SEEN) {
        let step = |w: &mut World| maths::mul_fixed(delta_time, air_screamer::anim_duration(w, FIRST));
        let time = st(w).cutscene_time;
        let ahead = time.wrapping_add(step(w));
        let time = if ahead < q12(25.0) { time.wrapping_add(step(w)) } else { q12(25.0) };
        st(w).cutscene_time = time;
        place_first(w, BIRD, time);
        let [x, _, z] = w.harry.position;
        if time >= q12(25.0)
            || x.wrapping_sub(WINDOW_X).wrapping_abs() > WINDOW_REACH
            || z.wrapping_sub(WINDOW_Z).wrapping_abs() > WINDOW_REACH
        {
            set_story_flag(w, FLIGHT_OVER);
            back_to_auto(w, true);
            let c = crate::maps::first_character(w);
            c.position[1] = q12(-10.0);
            c.position[2] = q12(280.0);
        }
    } else if w.harry.position[0] != WINDOW_X
        || w.harry.position[2] != WINDOW_Z
        || w.harry.rotation[1] != deg(90.0)
        || st(w).standing_time as i32 > q12(7.5)
    {
        set_story_flag(w, FLIGHT_SEEN);
        air_screamer::next_cutscene_step(w, FIRST);
    } else {
        let state = st(w);
        state.standing_time = state.standing_time.wrapping_add(delta_time as i16);
    }
}

/// The counter items not taken, in the game's order (the map, the flashlight, the radio, the knife): each its model,
/// place and turn.
fn counter_items_shown(w: &mut World) -> Vec<(usize, Vector, [i16; 3])> {
    let [knife, flashlight, town_map, radio] = st(w).item_models;
    [(town_map, TOWN_MAP, MAP_TAKEN), (flashlight, FLASHLIGHT, FLASHLIGHT_TAKEN), (radio, RADIO, RADIO_TAKEN), (knife, KNIFE, KNIFE_TAKEN)]
        .into_iter()
        .filter(|&(_, _, taken)| !flag(w, taken))
        .map(|(model, (_, place, angles), _)| (model, place, angles))
        .collect()
}

/// The café's look by the story: 2 once the crash is over, 1 while it runs before its radio part, else 0.
fn cafe_look(w: &World) -> i32 {
    if flag(w, CRASH_OVER) {
        2
    } else if flag(w, CRASH_STARTED) && !flag(w, CRASH_PAST_RADIO) {
        1
    } else {
        0
    }
}

/// The models of the café's look `look`: 0 inside and whole, 1 the outside before the crash, 2 inside and broken.
fn look_models(state: &State, look: i32) -> Vec<usize> {
    match look {
        0 => vec![state.inside_model, state.whole_model],
        1 => state.outside_models.to_vec(),
        _ => std::iter::once(state.inside_model).chain(state.broken_models).collect(),
    }
}

/// The café drawn in look `look`, its models at the café's place unturned.
pub fn draw_cafe(w: &mut World, look: i32) {
    for model in look_models(st(w), look) {
        map::add_object(w, model, CAFE_PLACE, [0; 3]);
    }
}

// ---- The event functions --------------------------------------------------------------------------------------------

/// The map's event function `index` (its place in the map's table of functions as the map's file lists them: the
/// first two name none; 4, the trial version's end, and 10, an empty one, no event of the table calls).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        2 => take_pickup(w, s),
        3 => cafe(w, s),
        5 => air_screamer_crash(w, s),
        6 => take_knife(w, s),
        7 => take_flashlight(w, s),
        8 => take_town_map(w, s),
        9 => take_radio(w, s),
        11 => air_screamer_dead(w, s),
        _ => {}
    }
}

/// The café: Harry wakes at the table (the café's track and Cybil's model read while the borders show), the camera
/// along the track, their talk (her lines and his, her animations, the timeline in stretches between them), she gives
/// him the handgun and leaves; then the Air Screamer's model is asked and the picture fades. The skip button jumps to
/// the end from step 6 to 46. While the timeline runs it places the camera and Harry, and Cybil while she is in the
/// shot.
pub fn cafe(w: &mut World, s: &mut Services<'_>) {
    let skip_button = w.options.controls[SKIP];
    let pressed = w.input.pads.first().map(|p| p.pressed).unwrap_or_default();
    if crate::xnote::skippable(step(w) > 5 && step(w) < 47) && pressed.any(skip_button) {
        crate::set_play_step(w, SKIP_STEP);
    }
    let cybil = Walker::Character(FIRST);
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                w.events.borders.step = BORDERS_SHOWN;
                crate::fade::fade_in_default_speed(w);
                w.play.session_flags |= SESSION_CUTSCENE;
                w.save.item_toggles &= !RADIO_SWITCHED_ON;
                w.play.session_flags |= MONSTER_ABOUT;
                let state = st(w);
                state.voice_line = 0;
                state.cybil_shown = false;
                state.cybil_turn = 0;
                read_track(w, s, CAFE_TRACK);
                st(w).loads_wait = Some(AfterLoads::CafeTrack);
                if !after_loads(w, s) {
                    return;
                }
            }
            requests::crossfade_to(w, s, TRACK_9);
        }
        2 => {
            animate(w, Walker::Harry, 77);
            fade(w, FADE_START, false, FADE_BLACK);
            hold_handgun_prop(w);
            next_step(w);
        }
        3 | 4 => {
            if s0 == 3 {
                events::animate(w, AnimCommand::Lock, Walker::Harry, 0, false);
                next_step(w);
            }
            fade(w, FADE_WAIT, false, FADE_BLACK);
        }
        5 | 6 => {
            if s0 == 5 {
                events::animate(w, AnimCommand::Unlock, Walker::Harry, 0, false);
                next_step(w);
            }
            let time = st(w).cutscene_time;
            st(w).cutscene_time = events::advance_cutscene_timer(w, time, q12(7.8), 0, q12(5.0), false, true);
        }
        7 => {
            let time = st(w).cutscene_time;
            st(w).cutscene_time = events::advance_cutscene_timer(w, time, q12(7.8), 0, q12(26.0), true, false);
            say(w, s, 15, &VOICE_COMMANDS);
        }
        8 => {
            let time = st(w).cutscene_time;
            st(w).cutscene_time = events::advance_cutscene_timer(w, time, q12(7.8), 0, q12(26.0), true, true);
        }
        9..=13 => {
            if s0 == 9 {
                animate(w, Walker::Harry, 78);
                st(w).cybil_shown = true;
                next_step(w);
            }
            match step(w) {
                10 => say(w, s, 16, &VOICE_COMMANDS),
                11 => say(w, s, 17, &VOICE_COMMANDS),
                12 => {
                    let state = st(w);
                    if state.cutscene_time == q12(48.0) && state.cybil_turn == 2 {
                        crate::set_play_step(w, 13);
                    }
                }
                13 => say(w, s, 18, &VOICE_COMMANDS),
                _ => {}
            }
            advance(w, q12(4.0), 27, 48, true, false);
            if st(w).cybil_turn == 0 && st(w).cutscene_time > q12(38.0) {
                animate(w, cybil, 10);
                animate(w, Walker::Harry, 110);
                st(w).cybil_turn += 1;
            }
            let turn = st(w).cybil_turn;
            if turn == 1 && chars::npc::anim_state(w, FIRST) == turn as i32 {
                animate(w, cybil, 11);
                st(w).cybil_turn += 1;
            }
        }
        14 => {
            advance(w, q12(3.0), 49, 139, true, false);
            say(w, s, 25, &VOICE_COMMANDS);
        }
        15 | 16 => {
            if s0 == 15 {
                st(w).cutscene_time = q12(140.0);
                next_step(w);
            }
            say(w, s, 35, &VOICE_COMMANDS);
        }
        17 => events::wait(w, q12(1.2), false),
        18 | 19 => {
            if s0 == 18 {
                animate(w, Walker::Harry, 93);
                next_step(w);
            }
            advance(w, q12(10.0), 141, 152, false, true);
        }
        20 | 21 => {
            if s0 == 20 {
                animate(w, Walker::Harry, 53);
                next_step(w);
            }
            advance(w, q12(10.0), 141, 159, true, true);
            // Cybil's warning sought ahead of time (its sound asked for while the talk goes on).
            requests::seek_voice_line(w, CYBIL_WARNING);
        }
        22 | 23 => {
            if s0 == 22 {
                animate(w, cybil, 7);
                crate::sound::request(w, s, CYBIL_WARNING);
                next_step(w);
            }
            advance(w, q12(10.0), 160, 173, true, false);
            events::show_message(w, s, false, 43, 0, 0, 0, false);
        }
        24 | 25 => {
            if s0 == 24 {
                animate(w, Walker::Harry, 71);
                next_step(w);
            }
            advance(w, q12(10.0), 174, 184, true, false);
            say(w, s, 44, &VOICE_COMMANDS);
        }
        26 | 27 => {
            if s0 == 26 {
                animate(w, Walker::Harry, 51);
                animate(w, cybil, 8);
                next_step(w);
            }
            advance(w, q12(10.0), 185, 194, true, false);
            say(w, s, 45, &VOICE_COMMANDS);
        }
        28 | 29 => {
            if s0 == 28 {
                st(w).cutscene_time = q12(195.0);
                animate(w, cybil, 5);
                next_step(w);
            }
            say(w, s, 46, &VOICE_COMMANDS);
        }
        30 => events::wait(w, q12(1.5), false),
        31 => say(w, s, 49, &VOICE_COMMANDS),
        32 | 33 => {
            if s0 == 32 {
                animate(w, cybil, 1);
                next_step(w);
            }
            advance(w, q12(20.0), 207, 222, true, true);
        }
        34 | 35 => {
            if s0 == 34 {
                animate(w, cybil, 6);
                next_step(w);
            }
            advance(w, q12(5.0), 223, 251, true, false);
            say(w, s, 51, &VOICE_COMMANDS);
        }
        36 => {
            advance(w, q12(5.0), 223, 251, true, false);
            events::wait(w, q12(0.6), false);
        }
        37 => {
            advance(w, q12(5.0), 223, 251, true, false);
            say(w, s, 55, &VOICE_COMMANDS);
        }
        38 | 39 => {
            if s0 == 38 {
                animate(w, cybil, 9);
                animate(w, Walker::Harry, 76);
                next_step(w);
            }
            advance(w, q12(10.0), 252, 280, true, false);
            say(w, s, 57, &VOICE_COMMANDS);
        }
        40 => advance(w, q12(10.0), 252, 280, true, true),
        41 | 42 => {
            if s0 == 41 {
                animate(w, cybil, 5);
                next_step(w);
            }
            advance(w, q12(10.0), 281, 296, true, true);
        }
        43 | 44 => {
            if s0 == 43 {
                animate(w, Walker::Harry, 51);
                st(w).cutscene_time = q12(297.0);
                next_step(w);
            }
            say(w, s, 58, &VOICE_COMMANDS);
        }
        45 | 46 => {
            if s0 == 45 {
                animate(w, Walker::Harry, 90);
                animate(w, cybil, 1);
                next_step(w);
            }
            advance(w, q12(10.0), 298, 308, true, true);
        }
        47..=49 => {
            if s0 == 47 {
                st(w).cybil_shown = false;
                requests::play_at(w, s, CYBIL_DOOR, CYBIL_LEAVES, 128, 0);
                next_step(w);
            }
            if s0 <= 48 {
                // Cybil gone, the Air Screamer's model asked, and the handgun with 15 rounds.
                chars::despawn(w, FIRST);
                requests::request(w, s, TASK_19);
                load_alone(w, s, AIR_SCREAMER);
                events::item_command(w, s, ItemCommand::Add, HANDGUN, 15, false);
                next_step(w);
            }
            fade(w, FADE_AUTO, true, FADE_BLACK);
        }
        50 => {
            st(w).cutscene_time = q12(308.0);
            events::wait(w, q12(0.5), false);
        }
        51 => crate::end_play_steps(w),
        SKIP_STEP => fade(w, FADE_AUTO, true, FADE_BLACK),
        53 => crate::set_play_step(w, 48),
        _ => {
            back_to_play(w, s, 0);
            back_to_auto(w, true);
            fade(w, FADE_START, false, FADE_SCREEN_BORDERS);
            fade(w, FADE_START, false, FADE_BLACK);
            requests::request(w, s, TASK_23);
            set_story_flag(w, CYBIL_TALK_OVER);
            st(w).cutscene_time = -1;
        }
    }
    place_by_track(w);
}

/// The rest of the café's tick after its first step's waits: the crossfade to song 9, then the track's placing.
fn cafe_rest(w: &mut World, s: &mut Services<'_>) {
    requests::crossfade_to(w, s, TRACK_9);
    place_by_track(w);
}

/// While the café's timeline runs: the camera along the track, Harry on it, and Cybil shown on it while she is in the
/// shot, else hidden.
fn place_by_track(w: &mut World) {
    let time = st(w).cutscene_time;
    if time < 0 {
        return;
    }
    camera_along_track(w, time);
    place_harry(w, time);
    let shown = st(w).cybil_shown;
    crate::maps::first_character(w).anim.visible = shown;
    if shown {
        place_first(w, SIBYL, time);
    }
}

/// The Air Screamer crashes through the window: the game saved for a continue, the radio's static starts, Harry placed
/// by the door and the picture fades to the cutscene's look; he walks (the timeline at 15 keyframes a second), "What's
/// that?", "Huh? Radio?", the static louder, the monster flies at the window, the glass breaks twice (shards and
/// sounds), it lands and the fight starts; Harry falls back and is free. While the timeline runs it places Harry, from
/// step 20 the monster (0.2 m ahead of its track), and the camera.
pub fn air_screamer_crash(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                crate::saves::autosave(w);
                set_story_flag(w, RADIO_ON);
                requests::request(w, s, RADIO_STATIC);
                requests::request(w, s, RADIO_STATIC_2);
                set_story_flag(w, RADIO_HISSING);
                w.harry.position[0] = q12(1.3);
                w.harry.position[2] = q12(269.7);
                w.harry.rotation[1] = deg(5.0);
                st(w).cutscene_time = q12(26.0);
                fade(w, FADE_START, true, FADE_CUTSCENE_BORDERS);
                st(w).voice_line = 0;
                next_step(w);
            }
            requests::crossfade_to(w, s, TRACK_30);
        }
        2 => events::wait_until_harry_stops(w),
        3 | 4 => {
            if s0 == 3 {
                animate(w, Walker::Harry, 91);
                next_step(w);
            }
            advance_timer(w, q12(15.0), q12(37.0), true);
        }
        5 => say(w, s, 62, &CRASH_VOICE_COMMANDS),
        6 => events::wait(w, q12(0.5), false),
        7 => say(w, s, 63, &CRASH_VOICE_COMMANDS),
        8 | 9 => {
            if s0 == 8 {
                animate(w, Walker::Harry, 92);
                next_step(w);
            }
            advance_timer(w, q12(15.0), q12(52.0), true);
        }
        10 => {
            let state = st(w);
            state.cutscene_time = state.cutscene_time.max(q12(53.0));
            state.radio_volume = 0x80;
            set_story_flag(w, CRASH_STARTED);
            events::wait(w, q12(1.5), false);
        }
        11 | 12 => {
            if s0 == 11 {
                animate(w, Walker::Harry, 53);
                next_step(w);
            }
            advance_timer(w, q12(15.0), q12(75.0), true);
        }
        13 | 14 => {
            if s0 == 13 {
                animate(w, Walker::Harry, 89);
                st(w).radio_volume = 0xE0;
                set_story_flag(w, CRASH_PAST_RADIO);
                st(w).cutscene_time = q12(76.0);
                next_step(w);
            }
            advance_timer(w, q12(18.0), q12(115.0), true);
        }
        15 | 16 => {
            if s0 == 15 {
                let [from, toward, at] = GLASS_1;
                glass::shatter(w, from, toward, q12(2.5) as i16, q12(0.05), q12(0.6) as i16, q12(0.4) as i16, q12(0.1), 0);
                requests::play_at(w, s, GLASS_SOUND_1, at, 128, 0);
                next_step(w);
            }
            advance_timer(w, q12(18.0), q12(146.0), true);
        }
        17 | 18 => {
            if s0 == 17 {
                let [from, toward, at] = GLASS_2;
                glass::shatter(w, from, toward, q12(3.0) as i16, q12(0.08), q12(0.4) as i16, q12(0.4) as i16, q12(0.058), 0);
                requests::play_at(w, s, GLASS_SOUND_2, at, 128, 0);
                requests::play_at(w, s, GLASS_SOUND_3, at, 128, 0);
                next_step(w);
            }
            advance_timer(w, q12(18.0), q12(147.0), true);
        }
        19 | 20 => {
            if s0 == 19 {
                air_screamer::next_cutscene_step(w, FIRST);
                next_step(w);
            }
            advance_timer(w, q12(18.0), q12(154.0), true);
        }
        _ => {
            if s0 == 21 {
                set_story_flag(w, CRASH_OVER);
                air_screamer::hover_now(w, FIRST);
                fade(w, FADE_START, false, FADE_SCREEN_BORDERS);
                st(w).cutscene_time = -1;
                back_to_auto(w, true);
            }
            back_to_play(w, s, 0);
            fall_backward(w);
            w.play.session_flags &= !SESSION_FLAG_5;
            w.play.session_flags &= !SESSION_FLAG_9;
        }
    }
    let time = st(w).cutscene_time;
    if time < 0 {
        return;
    }
    place_harry(w, time);
    if step(w) >= 20 {
        place_first(w, BIRD, time);
        let heading = crate::maps::first_character(w).rotation[1] as i32;
        let ahead_x = maths::sin(&w.data, heading).wrapping_mul(q12(0.2)) >> 12;
        let ahead_z = maths::cos(&w.data, heading).wrapping_mul(q12(0.2)) >> 12;
        let c = crate::maps::first_character(w);
        c.position[0] = c.position[0].wrapping_add(ahead_x);
        c.position[2] = c.position[2].wrapping_add(ahead_z);
    }
    camera_along_track(w, time);
}

/// The Air Screamer dead: the radio quiet, "This is not a dream! What's happening to this place!?"; then Harry is
/// free.
pub fn air_screamer_dead(w: &mut World, s: &mut Services<'_>) {
    match step(w) {
        s0 @ (0 | 1) => {
            if s0 == 0 {
                harry::freeze(w, s);
                requests::stop(w, s, RADIO_STATIC);
                requests::stop(w, s, RADIO_STATIC_2);
                clear_story_flag(w, RADIO_HISSING);
                st(w).voice_line = 0;
                next_step(w);
            }
            say(w, s, 68, &DEATH_VOICE_COMMANDS);
        }
        _ => {
            back_to_play(w, s, 0);
            set_story_flag(w, AIR_SCREAMER_DEATH_SEEN);
        }
    }
}

// ---- Items ----------------------------------------------------------------------------------------------------------

/// The pocket radio taken (message 64), and switched on.
pub fn take_radio(w: &mut World, s: &mut Services<'_>) {
    events::take_item(w, s, POCKET_RADIO, 1, RADIO_TAKEN, 64);
    w.save.item_toggles |= RADIO_SWITCHED_ON;
}

/// The flashlight taken (message 61), and off.
pub fn take_flashlight(w: &mut World, s: &mut Services<'_>) {
    events::take_item(w, s, FLASHLIGHT_ITEM, 1, FLASHLIGHT_TAKEN, 61);
    w.environment.flashlight_off(&mut w.save.item_toggles);
}

/// The kitchen knife taken (message 60).
pub fn take_knife(w: &mut World, s: &mut Services<'_>) {
    events::take_item(w, s, KITCHEN_KNIFE, 1, KNIFE_TAKEN, 60);
}

/// The place's common pick-ups: the two health drinks outside (map points 13 and 14).
const PICKUPS: [Pickup; 2] = [
    Pickup { point: 13, kind: CommonPickup::HealthDrink, flag: DRINK_1_TAKEN },
    Pickup { point: 14, kind: CommonPickup::HealthDrink, flag: DRINK_2_TAKEN },
];

/// A pick-up outside: the two health drinks, else a first aid kit with no flag.
pub fn take_pickup(w: &mut World, s: &mut Services<'_>) {
    pickups::take_pickup(w, s, &PICKUPS);
}

/// The town map shown while it is asked about (taking it and after), as every paper map picked up is.
fn show_town_map(w: &mut World, s: &mut Services<'_>) {
    pickups::show_paper_map(w, s, TOWN_PAPER_MAP);
}

/// The town map shown with "There is a Residential area map. Take it?" (yes: step 6, no: step 4).
fn ask_about_town_map(w: &mut World, s: &mut Services<'_>) {
    show_town_map(w, s);
    events::show_message(w, s, true, 59, 6, 4, 0, false);
}

/// The town map put away (play's screen again): the picture fades back in.
fn put_town_map_away(w: &mut World, s: &mut Services<'_>) {
    pickups::put_paper_map_away(w, s);
    fade(w, FADE_START, false, FADE_BLACK);
}

/// The town map: the picture fades out and the map is shown (the game now at 60 ticks a second: the paper-map pacing,
/// kept) with "There is a Residential area map. Take it?"; no: back to play; yes: the paper map is Harry's and the
/// second track asked, the picture fades, the Air Screamer is placed on its track past the window with the camera on
/// it and Harry by the counter facing it; then he is free (the flight starts in the world objects' update).
pub fn take_town_map(w: &mut World, s: &mut Services<'_>) {
    let s0 = step(w);
    match s0 {
        0 | 1 => {
            if s0 == 0 {
                harry::freeze(w, s);
                next_step(w);
            }
            fade(w, FADE_AUTO, true, FADE_BLACK);
        }
        2 | 3 => {
            if s0 == 2 {
                pickups::bring_up_paper_map(w, s, TOWN_PAPER_MAP);
                // The paper-map pacing (the owner's limit, kept exactly as the original): 60 ticks a second from here.
                w.clock.min_frames = 1;
                fade(w, FADE_START, false, FADE_BLACK);
                // The game's wait inside the step for the map's picture (the queue empty), as Version 1's
                // map0_s01.rs:749: the map and its question come up together.
                st(w).loads_wait = Some(AfterLoads::TownMap);
                if !after_loads(w, s) {
                    return;
                }
            }
            ask_about_town_map(w, s);
        }
        5 => {
            put_town_map_away(w, s);
            crate::end_play_steps(w);
        }
        4 | 6 | 7 => {
            if s0 == 6 {
                w.save.paper_maps |= 1 << TOWN_PAPER_MAP;
                read_track(w, s, CAFE2_TRACK);
                next_step(w);
            }
            show_town_map(w, s);
            fade(w, FADE_AUTO, true, FADE_BLACK);
        }
        8..=11 => {
            if s0 == 8 {
                put_town_map_away(w, s);
                next_step(w);
            }
            if s0 <= 9 {
                st(w).loads_wait = Some(AfterLoads::Flight);
                if !after_loads(w, s) {
                    return;
                }
            }
            fade(w, FADE_WAIT, false, FADE_BLACK);
        }
        _ => back_to_play(w, s, 0),
    }
}

/// The map taken and the files in: the monster spawned and on its track's start past the window, the camera on the
/// track's start, Harry by the counter facing the window; the map's flag.
fn monster_past_window(w: &mut World) {
    next_step(w);
    chars::spawn(w, AIR_SCREAMER, 0, 0, 0, deg(0.0), 12);
    place_first(w, BIRD, 0);
    camera_along_track(w, 0);
    w.harry.position[0] = q12(4.585938);
    w.harry.position[2] = q12(267.285156);
    w.harry.rotation[1] = deg(90.0);
    // The first character's place taken and its spawn point out: the spawn has marked both.
    set_story_flag(w, MAP_TAKEN);
    next_step(w);
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use engine::controller::Buttons;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::world;
    use crate::input::Pad;
    use crate::items::PaperMapShown;
    use crate::maps::{self, start_state};
    use crate::records::anims::{CameraKey, CameraTrack, CharacterKey, CharacterTrack, Segment};
    use crate::records::maps::Map;

    fn records(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("sh-map0-s01-{name}-{}", std::process::id()))
    }

    fn no_records() -> PathBuf {
        records("none")
    }

    /// The café's world at 30 frames a second, its state made as its file is read.
    fn cafe_world() -> World {
        let mut w = world(Map { name: NAME.into(), ..Map::default() });
        w.map.name = NAME.into();
        start_state(&mut w);
        w.harry.health = 4096;
        w.options.controls[SKIP] = Buttons::NORTH;
        w
    }

    fn state(w: &World) -> &State {
        match &w.maps {
            MapState::Map0S01(s) => s,
            _ => panic!("no map0_s01 state"),
        }
    }

    /// One frame: the file queue's new frame, `f`, then the queue's entries that are in finished.
    fn frame(w: &mut World, s: &mut Services<'_>, f: impl FnOnce(&mut World, &mut Services<'_>)) {
        s.loads.settle();
        w.files.new_frame();
        f(w, s);
        w.files.finish_in(s.loads, s.textures);
    }

    /// The café's track: Harry's, Cybil's and the camera's, one keyframe each, one segment of 400 frames.
    fn write_cafe(dir: &Path) {
        let key = |position: [i16; 3], yaw: i16| CharacterKey { position, rotation: [0, yaw, 0] };
        let mut cafe = Cutscene {
            origin: [0; 3],
            segments: vec![Segment { start: 0, frames: 400 }],
            characters: vec![
                CharacterTrack { name: HERO.to_vec(), holds: vec![], keyframes: vec![key([10, 0, 20], 512)] },
                CharacterTrack { name: SIBYL.to_vec(), holds: vec![], keyframes: vec![key([30, 0, 40], 1024)] },
            ],
            camera: CameraTrack {
                holds: vec![],
                keyframes: vec![CameraKey { position: [1, -2, 3], look_at: [4, 5, 6], unused_angle: 0, projection: 250 }],
            },
        };
        engine::named::write_record(dir, "CAFE", &mut cafe).unwrap();
    }

    /// The table of functions as the map's file lists it: 2 the pick-ups, 3 the café, 5 the crash, 6 the knife, 7 the
    /// flashlight, 8 the town map, 9 the radio, 11 the death; 0, 1, 4 and 10 none.
    #[test]
    fn the_event_table() {
        with_services(&no_records(), |s| {
            for index in [0, 1, 4, 10, 12] {
                let mut w = cafe_world();
                maps::event(&mut w, s, index);
                assert_eq!((step(&w), w.harry.control_disabled), (0, false), "function {index} does nothing");
            }
            let mut w = cafe_world();
            w.states.play_steps[0] = 2;
            maps::event(&mut w, s, 11);
            assert_eq!(w.states.play_state, PlayState::Gameplay);
            assert!(flag(&w, AIR_SCREAMER_DEATH_SEEN), "the death's last step");
        });
    }

    /// The song on entering: 9 before the talk, 30 after it, 6 once the monster died.
    #[test]
    fn the_song_on_entering() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            room_music(&mut w, s, 1);
            assert_eq!(w.sound.requests.map_song, TRACK_9);
            set_story_flag(&mut w, CYBIL_TALK_OVER);
            room_music(&mut w, s, 1);
            assert_eq!(w.sound.requests.map_song, TRACK_30);
            set_story_flag(&mut w, AIR_SCREAMER_DIED);
            room_music(&mut w, s, 1);
            assert_eq!(w.sound.requests.map_song, TRACK_6);
        });
    }

    /// The music's layers each frame (their fade asked once a frame: `layers_updated`).
    #[test]
    fn the_layers() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            assert!(maps::room_music(&mut w, s, 0), "the café has a music hook");
            assert_ne!(w.sound.requests.layers_updated, 0);
        });
    }

    /// The café's first steps: Harry frozen, the borders shown at once, the cutscene and the monster's switches on,
    /// the radio off; the tick waits for the track and then for Cybil's model; then Cybil at the table, the timeline at
    /// 0 placing Harry, Cybil (hidden until she is in the shot) and the camera.
    #[test]
    fn the_cafe_starts() {
        let dir = records("cafe");
        write_cafe(&dir);
        with_services(&dir, |s| {
            let mut w = cafe_world();
            w.save.item_toggles = RADIO_SWITCHED_ON | 2;
            frame(&mut w, s, |w, s| cafe(w, s));
            assert!(w.harry.control_disabled && w.harry.frozen);
            assert_eq!(w.events.borders.step, BORDERS_SHOWN);
            assert_eq!(w.play.session_flags & (SESSION_CUTSCENE | MONSTER_ABOUT), SESSION_CUTSCENE | MONSTER_ABOUT);
            assert_eq!(w.save.item_toggles, 2, "the radio off");
            assert!(waits_for_loads(&w), "the tick waits for the track");
            let mut frames = 0;
            while waits_for_loads(&w) {
                frame(&mut w, s, |w, s| {
                    resume_after_loads(w, s);
                });
                frames += 1;
                assert!(frames < 50, "still waiting");
            }
            assert_eq!(step(&w), 1);
            assert_eq!(state(&w).cutscene_time, 0);
            assert!(state(&w).track.is_some(), "the track taken");
            assert_eq!(w.chars.list[FIRST].kind, CYBIL);
            assert!(!w.chars.list[FIRST].anim.visible, "Cybil hidden until she is in the shot");
            assert_eq!((w.harry.position, w.harry.rotation), ([160, 0, 320], [0, 512, 0]));
            assert_eq!((w.camera.target, w.camera.look_target, w.camera.projection), ([16, -32, 48], [64, 80, 96], 250));
        });
    }

    /// The skip button from step 6 to 46 jumps to step 52 (the fade out, then 53 back to 48: Cybil gone, the
    /// monster's model asked, the handgun given); at the end the talk is over and the timeline stops.
    #[test]
    fn the_cafe_skipped_and_ended() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            w.states.play_steps[0] = 6;
            st(&mut w).cutscene_time = 0;
            w.input.pads = vec![Pad { pressed: Buttons::NORTH, held: Buttons::NORTH, ..Pad::default() }];
            frame(&mut w, s, |w, s| cafe(w, s));
            assert_eq!(step(&w), SKIP_STEP);
            w.input.pads.clear();
            w.states.play_steps[0] = 53;
            frame(&mut w, s, |w, s| cafe(w, s));
            assert_eq!(step(&w), 48);
            w.chars.list = vec![chars::Character { kind: CYBIL, used: true, ..Default::default() }];
            frame(&mut w, s, |w, s| cafe(w, s));
            assert_eq!(step(&w), 49);
            assert_eq!(w.chars.list[FIRST].kind, chars::NONE, "Cybil gone");
            assert!(w.chars.models.kinds.iter().any(|m| m.kind == AIR_SCREAMER), "the monster's model asked");
            w.states.play_steps[0] = 54;
            frame(&mut w, s, |w, s| cafe(w, s));
            assert!(flag(&w, CYBIL_TALK_OVER));
            assert_eq!(state(&w).cutscene_time, -1);
            assert_eq!(w.states.play_state, PlayState::Gameplay);
        });
    }

    /// Cybil's turn at the end of the talk's first part: past keyframe 38 she and Harry turn (her 10, his 110).
    #[test]
    fn cybil_turns() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            w.chars.list = vec![chars::Character { kind: CYBIL, used: true, ..Default::default() }];
            w.states.play_steps[0] = 12;
            st(&mut w).cutscene_time = q12(38.5);
            frame(&mut w, s, |w, s| cafe(w, s));
            assert_eq!(state(&w).cybil_turn, 1);
            assert_eq!(w.chars.list[FIRST].npc.control_state, 10);
            assert_eq!(w.harry.state, 110);
        });
    }

    /// The town map: the paper-map pacing set on the step that shows the map (the least frames a step 1, as Version
    /// 1's map0_s01.rs:746), the screen the paper map's 448 lines, the game's wait for the map's picture inside the
    /// step (the queue empty here: a frame before its look, a frame after), then the map shown with its question;
    /// taking it gives paper map 1; put away, play's 224 lines again.
    #[test]
    fn the_town_map_keeps_the_paper_map_pacing() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            w.clock.min_frames = 2;
            w.states.play_steps[0] = 2;
            frame(&mut w, s, |w, s| take_town_map(w, s));
            assert_eq!((w.clock.min_frames, w.view.screen.height, w.items.paper_map), (1, 448, None));
            let mut waited = 0;
            while waits_for_loads(&w) {
                assert!(waited < 2, "waited {waited}");
                frame(&mut w, s, |w, s| {
                    resume_after_loads(w, s);
                });
                waited += 1;
            }
            assert_eq!((waited, step(&w)), (2, 3));
            assert_eq!(w.items.paper_map, Some(PaperMapShown { map: 1, level: 88 }));
            assert_eq!(w.view.screen.height, 448);
            let paused = w.sound.requests.music_flags & crate::play::MUSIC_PAUSE != 0;
            assert!(paused, "the world stands still under the map");
            w.states.play_steps[0] = 6;
            frame(&mut w, s, |w, s| take_town_map(w, s));
            assert_eq!(w.save.paper_maps, 2);
            assert_eq!(step(&w), 7);
            w.states.play_steps[0] = 5;
            frame(&mut w, s, |w, s| take_town_map(w, s));
            assert_eq!((w.items.paper_map, w.view.screen.height), (None, 224), "left: put away");
        });
    }

    /// The café's look by the story: whole before the crash (inside, building), the outside while the crash runs
    /// before the radio part, broken after; the counter items until taken; the knife-and-map flag.
    #[test]
    fn the_cafes_look() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            init_world_objects(&mut w, s);
            let names = |w: &World, models: Vec<usize>| models.into_iter().map(|m| w.map.objects.models[m].name.clone()).collect::<Vec<_>>();
            let shown = |w: &mut World| {
                let models = counter_items_shown(w).into_iter().map(|i| i.0).collect();
                names(w, models)
            };
            let look = |w: &World| names(w, look_models(state(w), cafe_look(w)));
            assert_eq!(shown(&mut w), ["MAP_HIDE", "FLASH_HI", "RADIO_HI", "KNIFE_HI"]);
            assert_eq!(look(&w), ["IN1_HIDE", "IN_BLD1_"]);
            update_world_objects(&mut w, s);
            assert!(!flag(&w, KNIFE_AND_MAP_TAKEN));
            for f in [KNIFE_TAKEN, FLASHLIGHT_TAKEN, RADIO_TAKEN, CRASH_STARTED, MAP_TAKEN, FLIGHT_OVER] {
                set_story_flag(&mut w, f);
            }
            assert!(shown(&mut w).is_empty());
            assert_eq!(look(&w), ["OUT1_HID", "OUT_BLD_"]);
            update_world_objects(&mut w, s);
            assert!(flag(&w, KNIFE_AND_MAP_TAKEN));
            set_story_flag(&mut w, CRASH_OVER);
            assert_eq!(look(&w), ["IN1_HIDE", "BRK_BLD1", "BRK_GLS1", "BRK_GLS2"]);
        });
    }

    /// The flight past the window starts once Harry turns from where the map left him (the monster's cutscene step
    /// 3 to 4), or after 7.5 s standing.
    #[test]
    fn the_flight_starts() {
        let mut w = cafe_world();
        set_story_flag(&mut w, MAP_TAKEN);
        w.harry.position = [WINDOW_X, 0, WINDOW_Z];
        w.harry.rotation[1] = deg(90.0);
        w.chars.list = vec![chars::Character { kind: AIR_SCREAMER, used: true, state_step: 3, ..Default::default() }];
        flight(&mut w);
        assert!(!flag(&w, FLIGHT_SEEN));
        assert_eq!(state(&w).standing_time, 136);
        w.harry.rotation[1] = 0;
        flight(&mut w);
        assert!(flag(&w, FLIGHT_SEEN));
        assert_eq!(w.chars.list[FIRST].state_step, 4);
    }

    /// The café entered with the map taken and the flight not over (a save made while the monster flew past the
    /// window): while the monster's files are still being read it is not there yet, and its flight waits; once they
    /// are in it is set up and the flight goes on from that frame (Version 1 sets it up as the map is entered, before
    /// any frame of play; F24).
    #[test]
    fn the_flight_waits_for_the_monster() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            w.chars.limit = 6;
            for f in [CAFE_STARTED, MAP_TAKEN, FLIGHT_SEEN] {
                set_story_flag(&mut w, f);
            }
            w.harry.position = [WINDOW_X, 0, WINDOW_Z];
            init_world_objects(&mut w, s);
            assert_ne!(w.files.length(), 0, "the monster's files asked");
            update_world_objects(&mut w, s);
            assert!(w.chars.list.is_empty() && st(&mut w).flight_set_up, "not set up while its files are read");
            assert_eq!(state(&w).cutscene_time, 0, "the flight waits");
            for _ in 0..8 {
                if !st(&mut w).flight_set_up {
                    break;
                }
                frame(&mut w, s, update_world_objects);
            }
            assert_eq!(w.chars.list.first().map(|c| c.kind), Some(AIR_SCREAMER), "set up once its files are in");
            assert!(!flag(&w, FLIGHT_OVER));
        });
    }

    /// The monster dead after the crash (its health -1): the death's flag, the talk's and the radio's flags cleared.
    #[test]
    fn the_monster_dead() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            init_world_objects(&mut w, s);
            for f in [CRASH_OVER, CYBIL_TALK_OVER, RADIO_ON] {
                set_story_flag(&mut w, f);
            }
            w.chars.list = vec![chars::Character { kind: AIR_SCREAMER, used: true, health: -1, ..Default::default() }];
            update_world_objects(&mut w, s);
            assert!(flag(&w, AIR_SCREAMER_DIED) && !flag(&w, CYBIL_TALK_OVER) && !flag(&w, RADIO_ON));
        });
    }

    /// The crash's end: the crash over, the monster hovering at once, the camera automatic, Harry falling backward and
    /// free, the monster's switches off.
    #[test]
    fn the_crash_ends() {
        with_services(&no_records(), |s| {
            let mut w = cafe_world();
            w.play.session_flags = MONSTER_ABOUT | SESSION_CUTSCENE;
            w.chars.list = vec![chars::Character { kind: AIR_SCREAMER, used: true, ..Default::default() }];
            w.states.play_steps[0] = 21;
            frame(&mut w, s, |w, s| air_screamer_crash(w, s));
            assert!(flag(&w, CRASH_OVER));
            assert_eq!(state(&w).cutscene_time, -1);
            assert_eq!((w.harry.state, w.harry.speed, w.harry.move_heading), (FALL_BACKWARD, FALL_SPEED, 2048));
            assert_eq!(w.play.session_flags, SESSION_CUTSCENE);
            assert_eq!(w.states.play_state, PlayState::Gameplay);
            assert_eq!(w.chars.list[FIRST].state_step, 7, "the monster hovers at once");
        });
    }

    /// The drinks outside are drawn while Harry is in their chunk: x above 0 and under 40 m (no negative x counts),
    /// z from 240 m to under 280 m.
    #[test]
    fn the_drinks_chunk() {
        assert!(harry_in_chunk_from(q12(5.0), 0, 0, -1, 1) && harry_in_chunk_from(q12(270.0), 1, 7, -1, 7));
        assert!(!harry_in_chunk_from(q12(45.0), 0, 0, -1, 1) && !harry_in_chunk_from(q12(280.0), 1, 7, -1, 7));
        assert!(!harry_in_chunk_from(0, 0, 0, -1, 1) && !harry_in_chunk_from(-q12(5.0), 0, 0, -1, 1));
    }
}
