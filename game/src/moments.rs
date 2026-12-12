// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The named-state line from the native build (U6): `World`'s values by the translation's names, the names L4 compares
//! with the original's by the same names, and the moments a run writes to moments.jsonl
//! (`engine::named::Moments` with this table's watched names). Our own fields keep our names; this table alone turns
//! them into the translation's (`states.game_state` is `game_state`, a game state by the translation's name, the title's
//! and Options' numbers by their entries' names, an action's buttons as `CROSS+CIRCLE`). The values a unit still has to
//! keep in `World` are given by that unit here when it does: `song` and `song.layer_volumes` (U8a, U8c),
//! `sound.requests` (U8c). Part 2's names (names.md's part-2 section; decisions NAMES2, NAMESVAL, PLAYLOOP,
//! LINEMEMORY, FLAGMOMENTS): the map and room, the story flags, Harry's and the camera's places, the play state and the
//! running event, the map message and the movie's frame, each where its existence rule says, the line's memory across
//! frames kept in `World::named_line`.

use engine::controller::Buttons;
use engine::named::{Moments, Value};

use crate::{GameState, Options, PlayState, World};

/// The game states the translation names, by our state (its number is our order); any other is `state_<n>`.
const GAME_STATES: &[(GameState, &str)] = &[
    (GameState::Init, "init"),
    (GameState::KonamiLogo, "konami_logo"),
    (GameState::KcetLogo, "kcet_logo"),
    (GameState::AutoLoadSavegame, "autoload"),
    (GameState::MovieIntroAlternate, "movie_intro_alternate"),
    (GameState::MovieIntro, "movie_intro"),
    (GameState::MainMenu, "main_menu"),
    (GameState::LoadSavegameScreen, "load_save_screen"),
    (GameState::MovieOpening, "movie_opening"),
    (GameState::LoadScreen, "main_load_screen"),
    (GameState::InGame, "in_game"),
    (GameState::InventoryScreen, "inventory"),
    (GameState::SaveScreen, "save_screen"),
    (GameState::Options, "options"),
];
const TITLE_STATES: &[&str] = &["starting", "main", "loading", "difficulty_selector", "new_game"];
const TITLE_ENTRIES: &[&str] = &["load", "continue", "start", "option", "extra"];
const OPTIONS_STEPS: &[&str] = &[
    "enter_main",
    "main_options",
    "screen_pos",
    "brightness",
    "controller",
    "leave",
    "leave_main",
    "enter_screen_pos",
    "enter_brightness",
    "enter_controller",
    "leave_screen_pos",
    "leave_brightness",
    "leave_controller",
    "enter_extra",
    "extra_options",
    "leave_extra",
];
const MAIN_ENTRIES: &[&str] =
    &["exit", "brightness", "graphics", "controller", "screen_position", "vibration", "speaker", "auto_load", "sound", "bgm_volume", "sfx_volume"];
const EXTRA_ENTRIES: &[&str] =
    &["weapon_control", "blood_colour", "view_control", "retreat_turn", "walk_run", "auto_aim", "view_mode", "ammo"];
/// The buttons by the translation's names, in its order.
const BUTTONS: &[(&str, Buttons)] = &[
    ("SELECT", Buttons::SELECT),
    ("L3", Buttons::L3),
    ("R3", Buttons::R3),
    ("START", Buttons::START),
    ("UP", Buttons::UP),
    ("RIGHT", Buttons::RIGHT),
    ("DOWN", Buttons::DOWN),
    ("LEFT", Buttons::LEFT),
    ("L2", Buttons::L2),
    ("R2", Buttons::R2),
    ("L1", Buttons::L1),
    ("R1", Buttons::R1),
    ("TRIANGLE", Buttons::NORTH),
    ("CIRCLE", Buttons::EAST),
    ("CROSS", Buttons::SOUTH),
    ("SQUARE", Buttons::WEST),
];
/// The settings by the translation's names, in its order: (name, the value as the game keeps it).
const SETTINGS: &[(&str, fn(&Options) -> i64)] = &[
    ("options.screen_x", |o| o.screen_x as i64),
    ("options.screen_y", |o| o.screen_y as i64),
    ("options.mono", |o| o.mono as i64),
    ("options.music_volume", |o| o.music_volume as i64),
    ("options.effects_volume", |o| o.effects_volume as i64),
    ("options.vibration", |o| o.vibration as i64),
    ("options.brightness", |o| o.brightness as i64),
    ("options.weapon_control", |o| o.weapon_control as i64),
    ("options.blood_colour", |o| o.blood_colour as i64),
    ("options.auto_load", |o| o.auto_load as i64),
    ("options.extras_unlocked", |o| o.extras_unlocked as i64),
    ("options.view_reversed", |o| o.view_reversed as i64),
    ("options.self_view", |o| o.self_view as i64),
    ("options.retreat_turn", |o| o.retreat_turn as i64),
    ("options.walk_run", |o| o.walk_run as i64),
    ("options.auto_aim", |o| o.auto_aim as i64),
    ("options.more_ammo", |o| o.more_ammo as i64),
    ("options.tips_seen", |o| o.tips_seen as i64),
];

/// The play states by the game's number (decision NAMESVAL's table): one name each.
const PLAY_STATES: &[&str] = &[
    "gameplay",
    "options",
    "inventory",
    "map_screen",
    "movie",
    "map_change",
    "room_change",
    "message",
    "save_menu_0",
    "save_menu_1",
    "event_function",
    "event_set_flag",
    "event_sound",
    "game_over",
    "paused",
];
/// The part-2 names whose moments come after the flags' in a frame (names.md's part-2 order); `map` and `room` come
/// before them.
const AFTER_FLAGS: &[&str] = &["event.play_state", "event.step", "event.running", "event.point", "message", "movie.frame"];

/// The named-state line's memory across frames (decisions LINEMEMORY, FLAGMOMENTS): whether the run's first
/// main_load_screen frame has come; each story flag set on some frame from then on; each named flag's value on the
/// frame before (None: not named). Noted by `frame`, read by `values`; emptied by `start`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub loaded: bool,
    pub flags_named: Vec<bool>,
    pub flags_before: Vec<Option<bool>>,
}

fn game_state(state: GameState) -> Value {
    match GAME_STATES.iter().find(|s| s.0 == state) {
        Some(s) => Value::Text(s.1.to_string()),
        None => Value::Text(format!("state_{}", state as i32)),
    }
}

/// An entry's name, or its number past the table.
fn named(table: &[&str], n: i32) -> Value {
    match usize::try_from(n).ok().and_then(|i| table.get(i)) {
        Some(s) => Value::Text(s.to_string()),
        None => Value::Int(n as i64),
    }
}

/// A system's names on the line: each of its values by its name, in its order, handed to `put`. The function says
/// when its names exist.
type Names = fn(&World, &mut dyn FnMut(&str, Value));

/// Each system's names on the line, listed once, in the line's order. A system adds its names with one line here: its
/// own module's `named` function (as the characters' and the save's), or a function below for the names parts 1 and 2
/// gave before the systems had their own.
const SYSTEMS: &[Names] = &[
    states_names,
    title_names,
    options_screen_names,
    settings_names,
    fade_names,
    files_names,
    sound_names,
    clock_names,
    place_names,
    event_names,
    movie_names,
    chars_names,
    save_names,
    crate::screens::saves::named,
    aim_names,
    items_names,
    combat_names,
    paper_map_names,
    inventory_names,
    crate::effects::map_fx::named,
];

/// Every value of `world` the line holds, by the translation's names, in its order: each system's in `SYSTEMS`.
pub fn values(world: &World) -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = Vec::new();
    let mut put = |name: &str, value: Value| v.push((name.to_string(), value));
    for names in SYSTEMS {
        names(world, &mut put);
    }
    v
}

/// The game state, the state before it, its steps and the play state's number.
fn states_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let s = &world.states;
    put("game_state", game_state(s.game_state));
    put("states.previous", game_state(s.previous));
    put("states.steps", Value::List(s.steps.iter().map(|&n| Value::Int(n as i64)).collect()));
    put("states.play_state", Value::Int(s.play_state as i64));
}

/// The title's state, entry, entries shown and difficulty.
fn title_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let t = &world.title;
    put("title.state", named(TITLE_STATES, t.state));
    put("title.selected", named(TITLE_ENTRIES, t.selected));
    put("title.shown", Value::Int(t.shown as i64));
    put("title.difficulty_chosen", Value::Int(t.difficulty_chosen as i64));
}

/// The Options screen's own values, while it runs.
fn options_screen_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let s = &world.states;
    if s.game_state == GameState::Options {
        let step = s.steps[0];
        put("options.step", named(OPTIONS_STEPS, step));
        if step != 0 {
            put("options.main_chosen", named(MAIN_ENTRIES, world.options_screen.main_chosen));
        }
        if (13..=15).contains(&step) {
            put("options.extra_chosen", named(EXTRA_ENTRIES, world.options_screen.extra_chosen));
        }
    }
}

/// Each setting, then the controls by their buttons' names.
fn settings_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    for (name, value) in SETTINGS {
        put(name, Value::Int(value(&world.options)));
    }
    let controls = world
        .options
        .controls
        .iter()
        .map(|&action| {
            let names: Vec<&str> = BUTTONS.iter().filter(|b| action.contains(b.1)).map(|b| b.0).collect();
            Value::Text(if names.is_empty() { "none".into() } else { names.join("+") })
        })
        .collect();
    put("options.controls", Value::List(controls));
}

fn fade_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    put("fade.status", Value::Int(world.fade.status as i64));
    put("fade.progress", Value::Int(world.fade.progress as i64));
}

fn files_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    put("files.queue_length", Value::Int(world.files.length() as i64));
}

/// The song asked for and its layers' volumes, the sound requests made since the line last took them (U8c).
fn sound_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let r = &world.sound.requests;
    put("song", Value::Int(r.song as i64));
    put("song.layer_volumes", Value::List(r.layer_volumes.iter().map(|&v| Value::Int(v as i64)).collect()));
    put("sound.requests", Value::List(r.made.iter().map(|&n| Value::Int(n as i64)).collect()));
}

fn clock_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let c = &world.clock;
    put("clock.ticks", Value::Int(c.ticks as i64));
    put("clock.frames", Value::Int(c.frames as i64));
    put("clock.uncapped_frames", Value::Int(c.uncapped_frames as i64));
    put("clock.delta_time", Value::Int(c.delta_time as i64));
    put("clock.gravity", Value::Int(c.gravity as i64));
}

/// Whether the map's names exist this frame: from the run's first main_load_screen frame on (this frame counted, so
/// `values` reads the same before and after `frame` notes it).
fn loaded(world: &World) -> bool {
    world.named_line.loaded || world.states.game_state == GameState::LoadScreen
}

/// Each story flag's named value this frame, by its number: Some(set) once set from the run's first main_load_screen
/// frame on, None before.
fn flag_values(world: &World) -> Vec<Option<bool>> {
    if !loaded(world) {
        return Vec::new();
    }
    let (set, named) = (&world.save.story_flags, &world.named_line.flags_named);
    (0..set.len().max(named.len()))
        .map(|n| {
            let now = set.get(n).copied().unwrap_or(false);
            (now || named.get(n).copied().unwrap_or(false)).then_some(now)
        })
        .collect()
}

/// The part-2 names (names.md's part-2 section), each where its existence rule says: the map and room, the story
/// flags, Harry's and the camera's places, from the run's first main_load_screen frame.
fn place_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        put("map", Value::Int(world.save.map as i64));
        put("room", Value::Int(world.save.room as i64));
        for (n, value) in flag_values(world).into_iter().enumerate() {
            if let Some(set) = value {
                put(&format!("flag.{n}"), Value::Int(set as i64));
            }
        }
        let h = &world.harry;
        for (name, x) in ["harry.x", "harry.y", "harry.z"].into_iter().zip(h.position) {
            put(name, Value::Int(x as i64));
        }
        // The heading 0-4095: the rotation's turn, 4096 to a turn.
        put("harry.heading", Value::Int((h.rotation[1] as i64) & 0xFFF));
        let c = &world.camera;
        for (name, x) in ["camera.x", "camera.y", "camera.z"].into_iter().zip(c.position) {
            put(name, Value::Int(x as i64));
        }
        put("camera.heading", Value::Int(c.heading as i64));
    }
}

/// The play state, its step, the running event and the map message, on in_game frames.
fn event_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let s = &world.states;
    if s.game_state == GameState::InGame {
        put("event.play_state", named(PLAY_STATES, s.play_state as i32));
        put("event.step", Value::Int(s.play_steps[0] as i64));
        let none = || Value::Text("none".into());
        match &world.play.event {
            Some(e) => {
                put("event.running", Value::Int(e.index as i64));
                put("event.point", Value::Int(e.map_point as i64));
            }
            None => {
                put("event.running", none());
                put("event.point", none());
            }
        }
        let shown = world.play.message_set != 0;
        put("message", if shown { Value::Int(world.events.message.current as i64) } else { none() });
    }
}

/// The opening movie, or the movie play state's movie: the frame last taken of the movie begun (0 until its first
/// frame is taken; a movie's frame kept from before it began is not its own).
fn movie_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    let s = &world.states;
    let in_game = s.game_state == GameState::InGame;
    if s.game_state == GameState::MovieOpening || in_game && s.play_state == PlayState::Movie {
        let m = &world.movie;
        put("movie.frame", Value::Int(if m.waiting || m.playing { m.frame as i64 } else { 0 }));
    }
}

/// The characters' names (`chars::named`), from the run's first main_load_screen frame as the map's.
fn chars_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        for (name, value) in crate::chars::named(world) {
            put(&name, value);
        }
        for (name, value) in crate::effects::bolts::named(world) {
            put(&name, value);
        }
    }
}

/// The save's names (`saves::record::named`), from the run's first main_load_screen frame as the map's.
fn save_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        crate::saves::record::named(&world.save, put);
    }
}

/// Harry's weapon values (`harry::aim::named`), from the run's first main_load_screen frame as the map's.
fn aim_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        crate::harry::aim::named(world, put);
    }
}

/// The items' values (`items::named`), from the run's first main_load_screen frame as the map's.
fn items_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        crate::items::named(world, put);
    }
}

/// Combat's values (`combat::named`), from the run's first main_load_screen frame as the map's.
fn combat_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if loaded(world) {
        for (name, value) in crate::combat::named(world) {
            put(&name, value);
        }
    }
}

/// The paper map screen's values (`screens::paper_map::named`), while it runs.
fn paper_map_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    crate::screens::paper_map::named(world, put);
    crate::play::named(world, put);
    crate::effects::glass::named(world, put);
    crate::effects::acid::named(world, put);
}

/// The named-state line started on `world` before its first frame: its moments (`moments`), and the sound requests
/// kept from now on for `sound.requests` (never kept while no line records).
pub fn start(world: &mut World) -> Moments {
    world.sound.requests.recording = true;
    world.named_line = Line::default();
    moments()
}

/// One frame of the named-state line: this frame's moments, each as its name and its line (`Moments::frame` on
/// `values`, the flag moments made here). The frame is noted in the line's memory first (decision LINEMEMORY). A flag
/// moment `flag.<n>=1` or `=0` is a named flag whose value differs from the frame before's (appearing included), from
/// the frame after the run's start; the flags' moments go by `n` rising between the frame's `map` and `room` moments and
/// its `event.*`, `message` and `movie.frame` moments (decision FLAGMOMENTS). Once a moment is written the sound
/// requests it held are taken, so the next moment holds those made since (another in the same frame: none); the first
/// holds those made since the line started.
pub fn frame(moments: &mut Moments, time: f64, world: &mut World) -> Vec<(String, String)> {
    note(world);
    let started = moments.started();
    let values = values(world);
    let engine_lines = moments.frame(time, &values);
    let flags = flag_values(world);
    let mut flag_lines = Vec::new();
    if started {
        for (n, now) in flags.iter().enumerate() {
            let before = world.named_line.flags_before.get(n).copied().flatten();
            if let Some(set) = *now
                && Some(set) != before
            {
                let moment = format!("flag.{n}={}", set as i32);
                let line = engine::named::moment_line(&moment, time, &values);
                flag_lines.push((moment, line));
            }
        }
    }
    if moments.started() {
        world.named_line.flags_before = flags;
    }
    let (after, before): (Vec<_>, Vec<_>) = engine_lines.into_iter().partition(|(moment, _)| {
        let name = moment.split('=').next().unwrap_or_default();
        AFTER_FLAGS.contains(&name)
    });
    let mut lines: Vec<(String, String)> = before.into_iter().chain(flag_lines).chain(after).collect();
    if !lines.is_empty() {
        crate::sound::requests::take_made(world);
        // The frame's other moments come after the first took the requests: none of their own.
        let after = self::values(world);
        for (moment, line) in lines.iter_mut().skip(1) {
            *line = engine::named::moment_line(moment, time, &after);
        }
    }
    lines
}

/// Notes the frame in the line's memory: the run's first main_load_screen frame come, and from then on the story
/// flags set (as many as the save holds; no fixed count).
fn note(world: &mut World) {
    let line = &mut world.named_line;
    line.loaded |= world.states.game_state == GameState::LoadScreen;
    if !line.loaded {
        return;
    }
    let set = &world.save.story_flags;
    if line.flags_named.len() < set.len() {
        line.flags_named.resize(set.len(), false);
    }
    for (named, &set) in line.flags_named.iter_mut().zip(set) {
        *named |= set;
    }
}

/// A run's moments: from the first frame at the Konami logo, a change of the game state, the title's state, entry and
/// difficulty, the Options step and entries, each setting, the controls or the song; then part 2's map, room, play
/// state, play step, running event, its map point, message and movie frame (the flags' moments are `frame`'s own).
pub fn moments() -> Moments {
    let mut watched = vec![
        "game_state",
        "title.state",
        "title.selected",
        "title.difficulty_chosen",
        "options.step",
        "options.main_chosen",
        "options.extra_chosen",
    ];
    watched.extend(SETTINGS.iter().map(|s| s.0));
    watched.push("options.controls");
    watched.push("song");
    watched.extend(["map", "room"]);
    watched.extend(AFTER_FLAGS);
    Moments::new(&watched, ("game_state", Value::Text("konami_logo".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sound.requests`: nothing kept without the line; with it, the requests made since the moment before.
    #[test]
    fn the_sound_requests_since_the_moment_before() {
        let mut w = World::default();
        let mut m = start(&mut w);
        w.sound.requests.made.extend([19, 20]);
        let get = |w: &World| values(w).into_iter().find(|(k, _)| k == "sound.requests").map(|(_, x)| x);
        assert!(frame(&mut m, 0.0, &mut w).is_empty(), "before the Konami logo: no moment, the requests kept");
        w.states.game_state = GameState::KonamiLogo;
        w.sound.requests.made.push(162);
        let lines = frame(&mut m, 0.1, &mut w);
        assert!(lines[0].1.contains(r#""sound.requests": [19, 20, 162]"#), "{}", lines[0].1);
        assert_eq!(get(&w), Some(Value::List(Vec::new())), "taken once the moment is written");
        w.sound.requests.made.push(35);
        assert!(frame(&mut m, 0.2, &mut w).is_empty());
        assert_eq!(get(&w), Some(Value::List(vec![Value::Int(35)])), "kept until the next moment");
        // Two moments in one frame: the requests on the first only.
        w.states.game_state = GameState::KcetLogo;
        w.title.state = 1;
        let lines = frame(&mut m, 0.3, &mut w);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].1.contains(r#""sound.requests": [35]"#), "{}", lines[0].1);
        assert!(lines[1].1.contains(r#""sound.requests": []"#), "{}", lines[1].1);
    }

    #[test]
    fn by_the_translations_names() {
        let mut w = World::default();
        w.states.game_state = GameState::KonamiLogo;
        w.options.controls[0] = Buttons(Buttons::SOUTH.0 | Buttons::EAST.0);
        let v = values(&w);
        let get = |n: &str| v.iter().find(|(k, _)| k == n).map(|(_, x)| x.clone());
        assert_eq!(get("game_state"), Some(Value::Text("konami_logo".into())));
        assert_eq!(get("states.previous"), Some(Value::Text("init".into())));
        assert_eq!(get("title.state"), Some(Value::Text("starting".into())));
        assert_eq!(get("options.step"), None);
        assert_eq!(get("files.queue_length"), Some(Value::Int(0)));
        let controls = get("options.controls").unwrap();
        assert_eq!(controls.moment_text().split('_').next(), Some("CIRCLE+CROSS"));
        let mut m = moments();
        let first = m.frame(0.0, &v);
        assert_eq!(first[0].0, "game_state=konami_logo");
        // Options at its main screen, the music's entry chosen; a state the translation does not name.
        w.states.game_state = GameState::Options;
        w.states.steps[0] = 1;
        w.options_screen.main_chosen = 9;
        let next: Vec<String> = m.frame(1.0, &values(&w)).into_iter().map(|f| f.0).collect();
        assert_eq!(next, ["game_state=options", "options.step=main_options", "options.main_chosen=bgm_volume"]);
        assert_eq!(game_state(GameState::DebugMoviePlayer), Value::Text("state_17".into()));
    }

    // ---- Part 2's names (names.md's part-2 section) ----------------------------------------------------------------

    /// The value of `name` in `world`'s values.
    fn get(world: &World, name: &str) -> Option<Value> {
        values(world).into_iter().find(|(k, _)| k == name).map(|(_, x)| x)
    }

    /// The moments' names of one frame.
    fn names(m: &mut Moments, time: f64, w: &mut World) -> Vec<String> {
        frame(m, time, w).into_iter().map(|f| f.0).collect()
    }

    /// A line started at the Konami logo (its start frame written), then on the main loading screen.
    fn loaded_line() -> (World, Moments) {
        let mut w = World::default();
        let mut m = start(&mut w);
        w.states.game_state = GameState::KonamiLogo;
        assert_eq!(names(&mut m, 0.0, &mut w), ["game_state=konami_logo"]);
        w.states.game_state = GameState::LoadScreen;
        assert_eq!(names(&mut m, 1.0, &mut w), ["game_state=main_load_screen", "map=0", "room=0"]);
        (w, m)
    }

    fn set_flag(w: &mut World, n: usize, set: bool) {
        if w.save.story_flags.len() <= n {
            w.save.story_flags.resize(n + 1, false);
        }
        w.save.story_flags[n] = set;
    }

    /// Each name on a World with known values, by the translation's names and numbers.
    #[test]
    fn each_part2_name_by_its_value() {
        let mut w = World::default();
        w.states.game_state = GameState::InGame;
        w.named_line.loaded = true;
        (w.save.map, w.save.room) = (0, 3);
        w.harry.position = [-200_000, -4096, 81_920];
        w.harry.rotation = [0, -1024, 0];
        w.camera.position = [-190_000, -10_000, 70_000];
        w.camera.heading = -512;
        w.states.play_state = PlayState::ReadMessage;
        w.states.play_steps[0] = 2;
        w.play.event = Some(crate::play::RunningEvent { index: 6, map_point: 57, ..Default::default() });
        w.play.message_set = 1;
        w.events.message.current = 15;
        let int = |n: i64| Some(Value::Int(n));
        assert_eq!((get(&w, "map"), get(&w, "room")), (int(0), int(3)));
        assert_eq!((get(&w, "harry.x"), get(&w, "harry.y"), get(&w, "harry.z")), (int(-200_000), int(-4096), int(81_920)));
        assert_eq!(get(&w, "harry.heading"), int(3072), "-1024 is 3072 of the turn's 4096");
        assert_eq!((get(&w, "camera.x"), get(&w, "camera.y"), get(&w, "camera.z")), (int(-190_000), int(-10_000), int(70_000)));
        assert_eq!(get(&w, "camera.heading"), int(-512));
        assert_eq!(get(&w, "event.play_state"), Some(Value::Text("message".into())));
        assert_eq!((get(&w, "event.step"), get(&w, "event.running"), get(&w, "event.point")), (int(2), int(6), int(57)));
        assert_eq!(get(&w, "message"), int(15));
        assert_eq!(get(&w, "movie.frame"), None, "not the movie play state");
        // No event, no message: none.
        w.play.event = None;
        w.play.message_set = 0;
        let none = Some(Value::Text("none".into()));
        assert_eq!((get(&w, "event.running"), get(&w, "event.point"), get(&w, "message")), (none.clone(), none.clone(), none));
    }

    /// The fifteen play states by the game's numbers.
    #[test]
    fn the_play_states_by_name() {
        let all = [
            (PlayState::Gameplay, "gameplay"),
            (PlayState::OptionsMenu, "options"),
            (PlayState::StatusMenu, "inventory"),
            (PlayState::MapScreen, "map_screen"),
            (PlayState::Movie, "movie"),
            (PlayState::LoadArea, "map_change"),
            (PlayState::LoadAreaNext, "room_change"),
            (PlayState::ReadMessage, "message"),
            (PlayState::SaveMenuOpen, "save_menu_0"),
            (PlayState::SaveMenu, "save_menu_1"),
            (PlayState::EventCall, "event_function"),
            (PlayState::EventSetFlag, "event_set_flag"),
            (PlayState::EventPlaySound, "event_sound"),
            (PlayState::GameOver, "game_over"),
            (PlayState::Paused, "paused"),
        ];
        let mut w = World::default();
        w.states.game_state = GameState::InGame;
        for (number, (state, name)) in all.into_iter().enumerate() {
            assert_eq!(state as usize, number);
            w.states.play_state = state;
            assert_eq!(get(&w, "event.play_state"), Some(Value::Text(name.into())));
        }
        assert_eq!(named(PLAY_STATES, 15), Value::Int(15), "any other number written as the number");
    }

    /// When each name exists: none before the first main_load_screen frame; the map's on it and on every frame after
    /// (an inventory frame included); `event.*` and `message` on in_game frames only.
    #[test]
    fn when_each_name_exists() {
        let mut w = World::default();
        let mut m = start(&mut w);
        let part2 = |w: &World| {
            let part2 = |k: &str| {
                ["map", "room", "message"].contains(&k) || ["harry.", "camera.", "event."].iter().any(|p| k.starts_with(p))
            };
            values(w).into_iter().filter(|(k, _)| part2(k)).count()
        };
        w.states.game_state = GameState::KonamiLogo;
        frame(&mut m, 0.0, &mut w);
        w.states.game_state = GameState::MainMenu;
        frame(&mut m, 1.0, &mut w);
        assert_eq!(part2(&w), 0, "before the first main_load_screen frame");
        w.states.game_state = GameState::LoadScreen;
        assert_eq!(part2(&w), 15, "map, room, harry.* (his weapon's 5 with them), camera.* on it, read before the frame is noted");
        frame(&mut m, 2.0, &mut w);
        assert_eq!(get(&w, "event.play_state"), None, "the loading screen's steps are no play state");
        w.states.game_state = GameState::InGame;
        assert_eq!(part2(&w), 20);
        frame(&mut m, 3.0, &mut w);
        w.states.game_state = GameState::InventoryScreen;
        assert_eq!(part2(&w), 15, "the map's names stay; event.* and message go");
        assert_eq!(get(&w, "map"), Some(Value::Int(0)));
    }

    /// movie.frame: on the opening's frames and on in_game frames of the movie play state, each movie from its own
    /// start (0 until its first frame is taken); none on another in_game frame.
    #[test]
    fn the_movie_frame() {
        let mut w = World::default();
        w.states.game_state = GameState::MovieOpening;
        assert_eq!(get(&w, "movie.frame"), Some(Value::Int(0)));
        (w.movie.playing, w.movie.frame) = (true, 60);
        assert_eq!(get(&w, "movie.frame"), Some(Value::Int(60)));
        // The opening stopped, its last frame kept; in the game, gameplay: no movie.frame.
        (w.movie.playing, w.movie.frame) = (false, 1188);
        w.states.game_state = GameState::InGame;
        assert_eq!(get(&w, "movie.frame"), None);
        // The movie play state: 0 before its movie begins (the opening's frame is not its own), then its frames.
        w.states.play_state = PlayState::Movie;
        assert_eq!(get(&w, "movie.frame"), Some(Value::Int(0)));
        (w.movie.waiting, w.movie.frame) = (true, 0);
        assert_eq!(get(&w, "movie.frame"), Some(Value::Int(0)));
        (w.movie.waiting, w.movie.playing, w.movie.frame) = (false, true, 7);
        assert_eq!(get(&w, "movie.frame"), Some(Value::Int(7)));
        w.states.game_state = GameState::MovieIntro;
        assert_eq!(get(&w, "movie.frame"), None, "part 1's movie carries none");
    }

    /// A flag never set is never named; one set then cleared is named 1 then 0, with the moments flag.<n>=1 and
    /// flag.<n>=0; set again, flag.<n>=1, each on its own frame and no moment on the frames between.
    #[test]
    fn a_flag_set_cleared_and_set_again() {
        let (mut w, mut m) = loaded_line();
        w.save.story_flags = vec![false; 8];
        assert!(names(&mut m, 2.0, &mut w).is_empty(), "flags still clear: no moment");
        assert_eq!(get(&w, "flag.4"), None, "a flag never set is never named");
        set_flag(&mut w, 4, true);
        assert_eq!(names(&mut m, 3.0, &mut w), ["flag.4=1"]);
        assert!(names(&mut m, 4.0, &mut w).is_empty());
        set_flag(&mut w, 4, false);
        assert_eq!(names(&mut m, 5.0, &mut w), ["flag.4=0"]);
        assert_eq!(get(&w, "flag.4"), Some(Value::Int(0)), "named 0 while cleared");
        assert!(names(&mut m, 6.0, &mut w).is_empty());
        set_flag(&mut w, 4, true);
        assert_eq!(names(&mut m, 7.0, &mut w), ["flag.4=1"]);
        assert_eq!(get(&w, "flag.3"), None);
    }

    /// Two flags changing in one frame: by n rising; in one frame the moments in the order map, room, flag.<n>,
    /// event.play_state.
    #[test]
    fn the_order_of_a_frames_moments() {
        let (mut w, mut m) = loaded_line();
        set_flag(&mut w, 13, true);
        set_flag(&mut w, 2, true);
        assert_eq!(names(&mut m, 2.0, &mut w), ["flag.2=1", "flag.13=1"]);
        w.states.game_state = GameState::InGame;
        (w.save.map, w.save.room) = (1, 2);
        set_flag(&mut w, 2, false);
        assert_eq!(
            names(&mut m, 3.0, &mut w),
            [
                "game_state=in_game",
                "map=1",
                "room=2",
                "flag.2=0",
                "event.play_state=gameplay",
                "event.step=0",
                "event.running=none",
                "event.point=none",
                "message=none"
            ]
        );
        // An event step entered.
        w.states.play_steps[0] = 1;
        assert_eq!(names(&mut m, 4.0, &mut w), ["event.step=1"]);
    }

    /// No flag moment on the run's start frame or before it.
    #[test]
    fn no_flag_moment_before_the_run() {
        let mut w = World::default();
        let mut m = start(&mut w);
        w.named_line.loaded = true;
        set_flag(&mut w, 1, true);
        assert!(names(&mut m, 0.0, &mut w).is_empty(), "before the run's start");
        w.states.game_state = GameState::KonamiLogo;
        assert_eq!(names(&mut m, 1.0, &mut w), ["game_state=konami_logo"], "its start frame: its one moment");
        assert!(names(&mut m, 2.0, &mut w).is_empty(), "the flag unchanged since the start frame");
        set_flag(&mut w, 1, false);
        assert_eq!(names(&mut m, 3.0, &mut w), ["flag.1=0"]);
    }

    /// values() is the same before and after `frame` in one frame (the frame's own main_load_screen and flags
    /// counted).
    #[test]
    fn values_the_same_before_and_after_the_frame() {
        let mut w = World::default();
        let mut m = start(&mut w);
        w.states.game_state = GameState::KonamiLogo;
        frame(&mut m, 0.0, &mut w);
        w.states.game_state = GameState::LoadScreen;
        set_flag(&mut w, 0, true);
        let before = values(&w);
        frame(&mut m, 1.0, &mut w);
        assert_eq!(before, values(&w));
        assert_eq!(get(&w, "flag.0"), Some(Value::Int(1)));
    }

    /// A flag moment first in its frame holds the sound requests; the frame's next moment none.
    #[test]
    fn a_first_flag_moment_holds_the_sound_requests() {
        let (mut w, mut m) = loaded_line();
        w.sound.requests.made.extend([19, 20]);
        set_flag(&mut w, 4, true);
        set_flag(&mut w, 5, true);
        let lines = frame(&mut m, 2.0, &mut w);
        assert_eq!(lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["flag.4=1", "flag.5=1"]);
        assert!(lines[0].1.contains(r#""sound.requests": [19, 20]"#), "{}", lines[0].1);
        assert!(lines[1].1.contains(r#""sound.requests": []"#), "{}", lines[1].1);
    }

    /// The characters' and the save's names, from their own modules: from the run's first main_load_screen frame
    /// (as the map's), after the part-2 names, the characters' before the save's.
    #[test]
    fn the_characters_and_the_saves_names() {
        let mut w = World::default();
        let has = |w: &World, prefix: &str| values(w).iter().any(|(k, _)| k.starts_with(prefix));
        assert!(!has(&w, "chars.") && !has(&w, "save."), "before the first main_load_screen frame");
        w.states.game_state = GameState::LoadScreen;
        w.save.health = 100 << 12;
        let names: Vec<String> = values(&w).into_iter().map(|(k, _)| k).collect();
        let at = |name: &str| names.iter().position(|k| k == name).unwrap_or_else(|| panic!("{name} not named"));
        assert!(at("camera.heading") < at("chars.limit"));
        assert!(at("chars.count") < at("save.location"));
        assert_eq!(get(&w, "save.health"), Some(Value::Int(100 << 12)));
    }

    /// moments::start empties the line's memory, flags_before included.
    #[test]
    fn start_empties_the_lines_memory() {
        let (mut w, mut m) = loaded_line();
        set_flag(&mut w, 4, true);
        frame(&mut m, 2.0, &mut w);
        assert!(w.named_line.loaded && w.named_line.flags_named[4]);
        assert_eq!(w.named_line.flags_before.get(4), Some(&Some(true)));
        start(&mut w);
        assert_eq!(w.named_line, Line::default());
        w.states.game_state = GameState::InGame;
        assert_eq!(get(&w, "map"), None, "no map names until the next main_load_screen frame");
    }
}

/// The inventory screen's values (`screens::inventory::named`), while it runs.
fn inventory_names(world: &World, put: &mut dyn FnMut(&str, Value)) {
    if world.states.game_state == GameState::InventoryScreen {
        crate::screens::inventory::named(world, put);
        crate::screens::results::named(world, put);
    }
}
