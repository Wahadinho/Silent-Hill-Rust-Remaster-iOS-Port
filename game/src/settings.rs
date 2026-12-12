// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The settings rules (U9b, the facts of core/settings.rs): the options' defaults, a default button layout, and the
//! options applied (the picture's place, stereo or mono, the volumes).
//!
//! The Options kept (a bug of the original, fixed): the game's rule is that settings are written only as part of a
//! save, so a change made on the Options screen was lost at the next start. Leaving the Options screen or the save
//! screen, the options go into the settings file's `game.` keys, which the KCET logo reads back. The player's saves are
//! not touched. The app's window turns this on (`keep_options_from_now`); a check run leaves it off.

use engine::Services;
use engine::black_level::BlackLevel;
use engine::controller::Buttons;
use engine::picture::Picture;
use engine::settings::Settings;

use crate::{GameData, GameState, Options, World, fade, sound};

/// Full volume and vibration on.
const FULL: u8 = 128;
/// The sound requests that set the sound to mono and to stereo.
const MONO: i32 = 1;
const STEREO: i32 = 2;
/// The defaults: weapon control "press", Brightness 3, the first button layout, the normal blood colour.
const DEFAULT_WEAPON_CONTROL: u8 = 1;
const DEFAULT_BRIGHTNESS: u8 = 3;
const DEFAULT_LAYOUT: usize = 0;
const NORMAL_BLOOD: u8 = 0;

/// Applies the screen position, the sound mode and the volumes (the voice lines' full, the music's and the effects'
/// as set).
pub(crate) fn apply(w: &mut World, services: &mut Services<'_>) {
    let (x, y) = (w.options.screen_x as i32, w.options.screen_y as i32);
    fade::set_screen_position(w, x, y);
    let mode = if w.options.mono { MONO } else { STEREO };
    sound::request(w, services, mode);
    let (music, effects) = (w.options.music_volume as i16, w.options.effects_volume);
    sound::requests::set_volumes_to(w, services, FULL, music, effects);
}

/// The options' defaults as the game sets them, in its order: set, applied between the volumes and the blood colour
/// (the picture's place, stereo or mono, the volumes), then the blood colour.
pub(crate) fn restore_defaults(w: &mut World, services: &mut Services<'_>) {
    let data = w.data.clone();
    let o = &mut w.options;
    o.weapon_control = DEFAULT_WEAPON_CONTROL;
    o.brightness = DEFAULT_BRIGHTNESS;
    restore_controls(o, &data, DEFAULT_LAYOUT);
    o.vibration = FULL;
    o.music_volume = FULL;
    o.effects_volume = FULL;
    apply(w, services);
    w.options.blood_colour = NORMAL_BLOOD;
}

/// The buttons set to default layout `layout` (0-2) for each of the 14 actions, the touch pad's press with the game's
/// Select (the owner's Controller Config, Nov 26: the ready-made Types give the touch pad Select's action, Item in the
/// first two, Map in the third).
pub(crate) fn restore_controls(options: &mut Options, data: &GameData, layout: usize) {
    if let Some(controls) = layout_controls(data, layout) {
        options.controls = controls;
    }
}

/// Default layout `layout`'s buttons for the 14 actions, the touch pad's press with the game's Select (none past the
/// layouts).
pub(crate) fn layout_controls(data: &GameData, layout: usize) -> Option<[Buttons; 14]> {
    let defaults = data.default_controls.get(layout)?;
    Some(defaults.map(|b| if b.any(Buttons::SELECT) { b | Buttons::TOUCH_PAD } else { b }))
}

/// The touch pad's line in the settings file (the owner's Controller Config, Nov 26): the actions its press is in, by
/// their names here joined by `+`, or `none` (the Controller Config gives it to actions as any other button). The
/// `game.controls.N` lines keep the 16 buttons as before, so a settings file of today's app reads unchanged (its
/// values item, map, pause and none are of these), and with no line the touch pad is Item (the page's).
const TOUCH_PAD_KEY: &str = "game.touch_pad";
const NO_ACTION: &str = "none";
const ACTION_KEYS: [&str; 14] =
    ["enter", "cancel", "skip", "action", "aim", "light", "run", "view", "step_l", "step_r", "pause", "item", "map", "option"];
const ITEM: usize = 11;

/// The actions the touch pad's press is in, a bit each.
fn touch_pad_actions(o: &Options) -> u16 {
    o.controls.iter().enumerate().filter(|(_, b)| b.any(Buttons::TOUCH_PAD)).fold(0, |m, (a, _)| m | 1 << a)
}

/// The touch pad's press given to the actions `actions` has a bit of, and no other.
pub(crate) fn set_touch_pad(o: &mut Options, actions: u16) {
    for (a, b) in o.controls.iter_mut().enumerate() {
        *b = if actions & 1 << a != 0 { *b | Buttons::TOUCH_PAD } else { b.without(Buttons::TOUCH_PAD) };
    }
}

/// The touch pad's line as the settings file keeps it.
pub(crate) fn touch_pad_key(o: &Options) -> (String, String) {
    let actions = touch_pad_actions(o);
    let names: Vec<&str> = ACTION_KEYS.iter().enumerate().filter(|(a, _)| actions & 1 << a != 0).map(|(_, name)| *name).collect();
    let value = if names.is_empty() { NO_ACTION.to_string() } else { names.join("+") };
    (TOUCH_PAD_KEY.to_string(), value)
}

/// The touch pad as the settings file's line gives it; Item when the file has none, or a value not of these names.
pub(crate) fn read_touch_pad(o: &mut Options, settings: &Settings) {
    let named = |value: &str| match value {
        NO_ACTION => Some(0),
        _ => value.split('+').try_fold(0, |m, name| Some(m | 1 << ACTION_KEYS.iter().position(|k| *k == name.trim())?)),
    };
    let actions = settings.get(TOUCH_PAD_KEY).and_then(|v| named(v.trim())).unwrap_or(1 << ITEM);
    set_touch_pad(o, actions);
}

/// The Options' Speaker row (the owner, Dec 11): `controller.speaker=off` silences the controller's own speaker; on
/// when the file has none or says anything else.
const SPEAKER_KEY: &str = "controller.speaker";

/// The controller's speaker as the settings file keeps it: silenced (the World's `speaker_off`).
pub fn speaker_off(settings: &Settings) -> bool {
    settings.get(SPEAKER_KEY).is_some_and(|v| v.trim() == "off")
}

/// The Speaker row's line: `on` or `off`.
fn speaker_key(w: &World) -> &'static str {
    if w.speaker_off { "off" } else { "on" }
}

/// The Options' Sound row (the owner, Dec 12: "version 1 is way superior"): the original's sound (the console's way of
/// reading voices and streams between their samples) with `sound=original`; Clear (ours, the sound of every version
/// before) when the file has none or says anything else. Clear is where a new player starts (the owner, Dec 13: "put
/// it on clear as the default", after a door's sound played on wrongly with Original: docs/notes/differences-from-the-original.md).
const SOUND_KEY: &str = "sound";

/// The original's sound as the settings file keeps it (the World's `sound_original`).
pub fn sound_original(settings: &Settings) -> bool {
    settings.get(SOUND_KEY).is_some_and(|v| v.trim() == "original")
}

/// The Sound row's line: `clear` or `original`.
fn sound_key(w: &World) -> &'static str {
    if w.sound_original { "original" } else { "clear" }
}

/// Where keeping the options stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptOptions {
    /// The window's rule is on (off in a check run).
    on: bool,
    /// The options as last kept (none: not looked at yet); the last frame was a moment to keep them.
    kept: Option<Options>,
    in_moment: bool,
    /// The game's rule changed the extras unlocked or the tips seen this step (`keep_at_once`).
    at_once: bool,
    /// On the Options screen: the frames the settings have stood changed and unwritten.
    quiet: i32,
    /// Off the Options screen: the frames the window's full screen has stood other than the file says.
    display_quiet: i32,
}

/// The frames a change stands on the Options screen before it is written (a third of a second at 60): a volume
/// held down is written when it settles, not at every step.
const SETTLE_FRAMES: i32 = 20;

/// The window's rule on: the Options kept in the settings file.
pub fn keep_options_from_now(w: &mut World) {
    w.kept_options.on = true;
}

/// An ending's extras unlocked or a game over's tips seen changed by the game's rule (they live in the options, not in
/// a save): kept in the settings file at this step's end, at once as on leaving the Options (the owner, Dec 4: an
/// unlock written the moment it happens; the original wrote the options only with a save).
pub(crate) fn keep_at_once(w: &mut World) {
    w.kept_options.at_once = true;
}

/// After the game's step, with the window's rule on: the options kept in the settings file as they change (the owner's
/// menus, Nov 15: Version 1 kept its settings as they changed). On the Options screen a change is written once it has
/// stood still for `SETTLE_FRAMES`; leaving the Options screen or the save screen writes at once what is left (the
/// original lost all of them at the next start, a bug fixed). With them go Black Level's settings, HDR's and the
/// Graphics page's (the picture's and the window's full screen), each in its own keys (the keys SH Studio
/// writes). An ending's unlock or a tip seen is written at once (`keep_at_once`). A demo's never. A change the file did not take (a failed write: logged) waits in the settings and is
/// written with the next change, or tried again at the next moment.
pub fn keep_options(w: &mut World, settings: &mut Settings) {
    if !w.kept_options.on {
        return;
    }
    // A demo playing: the session's switch, on exactly while the demo's options are in place (input/demo.rs `start`
    // and `stop`). The title's mark of a demo due (`process_flags`) is no demo: the player's options are in place.
    let demo = crate::input::demo::playing(w);
    keep_display(w, settings);
    let at_once = std::mem::take(&mut w.kept_options.at_once);
    let screens = [GameState::Options, GameState::SaveScreen];
    let left = screens.contains(&w.states.previous) && !screens.contains(&w.states.game_state);
    let leaving = (left || at_once) && !demo;
    let on_options = w.states.game_state == GameState::Options && !demo;
    let moment = leaving || on_options;
    let first = moment && !w.kept_options.in_moment;
    w.kept_options.in_moment = moment;
    if !moment {
        w.kept_options.quiet = 0;
        return;
    }
    if first
        && settings.unwritten()
        && let Err(e) = settings.write_again()
    {
        eprintln!("[settings] the game's Options still not written into the settings file: {e}");
    }
    // Black Level's rows (the Brightness screen), HDR's rows and the Graphics page's: the keys whose settings
    // differ from what the file gives.
    let file_black_level = BlackLevel::from_settings(settings);
    let gone = w.black_level.gone_keys(&file_black_level);
    let mut ours: Vec<(String, String)> = w.black_level.changed_keys(&file_black_level);
    ours.extend(w.hdr.changed_keys(&engine::hdr::Hdr::from_settings(settings)));
    ours.extend(w.picture.changed_keys(&Picture::from_settings(settings)));
    if settings.get("fullscreen").map_or("off", str::trim) != display_key(w) {
        ours.push(("fullscreen".into(), display_key(w).into()));
    }
    // The page's Frame Rate: `frame_rate=native` (as when the file has none), or the most pictures a second.
    let rate = w.window.frame_rate.key();
    if settings.get("frame_rate").map_or("native", str::trim) != rate {
        ours.push(("frame_rate".into(), rate));
    }
    // The page's Readout: `readout=off` (as when the file has none), `simple` or `full`.
    let readout = w.window.readout.key();
    if settings.get("readout").map_or("off", str::trim) != readout {
        ours.push(("readout".into(), readout.into()));
    }
    // The Options' Speaker row: `controller.speaker=on` (as when the file has none) or `off`.
    if settings.get(SPEAKER_KEY).map_or("on", str::trim) != speaker_key(w) {
        ours.push((SPEAKER_KEY.into(), speaker_key(w).into()));
    }
    // The Options' Sound row: `sound=clear` (as when the file has none) or `original`; without Original's data set
    // (Clear plays, the row stands) the player's choice is left as the file has it.
    if sound::original::can_play(w) && settings.get(SOUND_KEY).map_or("clear", str::trim) != sound_key(w) {
        ours.push((SOUND_KEY.into(), sound_key(w).into()));
    }
    // Its Side: `readout.side=right` (as when the file has none) or `left`.
    let side = w.window.readout_side.key();
    if settings.get("readout.side").map_or("right", str::trim) != side {
        ours.push(("readout.side".into(), side.into()));
    }
    if w.kept_options.kept.as_ref() == Some(&w.options) && ours.is_empty() && gone.is_empty() {
        w.kept_options.quiet = 0;
        return;
    }
    // Still on the Options screen: written once the change has stood still.
    if on_options && !leaving {
        w.kept_options.quiet += 1;
        if w.kept_options.quiet < SETTLE_FRAMES {
            return;
        }
    }
    w.kept_options.quiet = 0;
    let mut keys = crate::screens::options_keys(w);
    keys.extend(ours);
    // A level's COLOR made unchanged again: its key taken out (Version 1's).
    let mut changed: Vec<(&str, Option<&str>)> = keys
        .iter()
        .filter(|(k, v)| settings.get(k).map(str::trim) != Some(v.as_str()))
        .map(|(k, v)| (k.as_str(), Some(v.as_str())))
        .collect();
    changed.extend(gone.iter().map(|k| (k.as_str(), None)));
    if !changed.is_empty() {
        match settings.keep_or_drop(&changed) {
            Ok(()) => eprintln!("[settings] the game's Options kept: {} keys", changed.len()),
            Err(e) => eprintln!("[settings] the game's Options not written into the settings file (tried again): {e}"),
        }
    }
    w.kept_options.kept = Some(w.options.clone());
}

/// The window's full screen as the file keeps it: `fullscreen=on` or `off` (off when none).
fn display_key(w: &World) -> &'static str {
    if w.window.in_fullscreen { "on" } else { "off" }
}

/// Full screen switched off the Options screen (the keys, the green button) is kept once it has stood `SETTLE_FRAMES`
/// (on the Options screen the page's keys carry it with the rest).
fn keep_display(w: &mut World, settings: &mut Settings) {
    let differs = settings.get("fullscreen").map_or("off", str::trim) != display_key(w);
    if !differs || w.states.game_state == GameState::Options {
        w.kept_options.display_quiet = 0;
        return;
    }
    w.kept_options.display_quiet += 1;
    if w.kept_options.display_quiet < SETTLE_FRAMES {
        return;
    }
    w.kept_options.display_quiet = 0;
    match settings.keep_all(&[("fullscreen", display_key(w))]) {
        Ok(()) => eprintln!("[settings] full screen kept: {}", display_key(w)),
        Err(e) => eprintln!("[settings] full screen not written into the settings file: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use engine::controller::Buttons;

    use super::*;
    use crate::play::{DEMO, SESSION_DEMO};

    /// The options written once on leaving the screen, and the same file read back gives them; never from a demo, while
    /// still on the screen, or with the rule off.
    #[test]
    fn the_options_are_kept_on_leaving_their_screen() {
        let dir = std::env::temp_dir().join(format!("sh-options-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.txt");
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        w.options.brightness = 6;
        w.options.controls[13] = Buttons::SOUTH;
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), None, "the rule off (a check run)");
        keep_options_from_now(&mut w);
        w.states.game_state = GameState::Options;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), None, "still on the screen");
        w.states.game_state = GameState::MainMenu;
        w.play.session_flags = SESSION_DEMO;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), None, "a demo's");
        w.play.session_flags = 0;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), Some("6"));
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("game.brightness=6\n") && written.contains("game.controls.13=16384\n"), "{written}");
        let mut back = World::new(Arc::new(GameData::default()));
        crate::screens::read_options(&mut back, &Settings::open(&path));
        assert_eq!(back.options, w.options);
        assert!(!written.contains("black_level"), "Black Level as the file gives it: none of its keys written");
        // The Brightness screen's Black Level rows: only the keys changed, in SH Studio's keys, read back the same.
        w.black_level.on = false;
        w.black_level.colours[3] = Some(70);
        w.states.game_state = GameState::Options;
        keep_options(&mut w, &mut settings);
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("black_level=off\n") && written.contains("black_level.colour.3=70\n"), "{written}");
        assert_eq!(written.lines().filter(|l| l.starts_with("black_level")).count(), 2, "{written}");
        assert_eq!(BlackLevel::from_settings(&Settings::open(&path)), w.black_level);
        // Default (every level unchanged): its key taken out of the file (Version 1's).
        w.black_level = BlackLevel::default();
        w.states.game_state = GameState::Options;
        keep_options(&mut w, &mut settings);
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("black_level.colour.") && written.contains("black_level=on\n"), "{written}");
        assert_eq!(BlackLevel::from_settings(&Settings::open(&path)), w.black_level);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ending's unlock reaches the settings file the moment it happens, with no visit to the Options or a save
    /// screen (S107, F26, F112; the owner, Dec 4: "Yes" to writing it the moment it is unlocked); never a demo's.
    #[test]
    fn an_unlock_is_kept_the_moment_it_happens() {
        let dir = std::env::temp_dir().join(format!("sh-unlock-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.txt");
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        keep_options_from_now(&mut w);
        w.states.previous = GameState::InGame;
        w.states.game_state = GameState::InGame;
        keep_options(&mut w, &mut settings);
        crate::maps::places::map7_s03::endings::record_cleared(&mut w, 4);
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.extras_unlocked"), Some("4"), "kept at once");
        assert!(std::fs::read_to_string(&path).unwrap_or_default().contains("game.extras_unlocked=4\n"));
        w.play.session_flags = SESSION_DEMO;
        crate::maps::places::map7_s03::endings::record_cleared(&mut w, 8);
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.extras_unlocked"), Some("4"), "a demo's never");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The title's mark of a demo due (title.rs, on two of every three title visits, the first after a start among them)
    /// is no demo playing: the Options opened from the title are kept, on their screen once settled and on leaving
    /// (S28, F43, F111). A demo playing (the session's switch, its options in place) keeps nothing.
    #[test]
    fn the_options_from_the_title_are_kept_while_a_demo_is_due() {
        let dir = std::env::temp_dir().join(format!("sh-options-title-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.txt");
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        keep_options_from_now(&mut w);
        w.play.process_flags = DEMO;
        w.states.previous = GameState::MainMenu;
        w.states.game_state = GameState::Options;
        w.options.music_volume = 40;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("game.music_volume"), Some("40"), "kept on the Options screen");
        w.options.brightness = 6;
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), Some("6"), "kept on leaving");
        assert!(std::fs::read_to_string(&path).unwrap().contains("game.brightness=6\n"));
        // A demo playing: its options never written, on the Options screen or leaving it.
        w.play.session_flags = SESSION_DEMO;
        w.options.brightness = 1;
        w.states.previous = GameState::MainMenu;
        w.states.game_state = GameState::Options;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::InGame;
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("game.brightness"), Some("6"), "a demo's never");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A write that fails (the settings file's folder a plain file: no folder can be made there) is tried again: once
    /// the cause is gone, the next moment on the Options writes the change that was lost (O22, S29, F44).
    #[test]
    fn a_failed_write_is_tried_again() {
        let dir = std::env::temp_dir().join(format!("sh-options-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let blocked = dir.join("app");
        std::fs::write(&blocked, "a plain file where the folder goes").unwrap();
        let path = blocked.join("settings.txt");
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        keep_options_from_now(&mut w);
        w.states.previous = GameState::MainMenu;
        w.states.game_state = GameState::Options;
        w.picture.size = 2;
        w.options.brightness = 6;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        assert!(!path.exists(), "the write failed");
        std::fs::remove_file(&blocked).unwrap();
        // Back on the title a moment, then the Options again.
        w.states.previous = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        w.states.game_state = GameState::Options;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        let written = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(written.contains("picture.size=2\n") && written.contains("game.brightness=6\n"), "tried again: {written:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Kept as they change (the owner's menus): on the Options screen a change is written once it has stood still, never
    /// while it keeps changing; full screen off the Options screen the same; nothing in a check run.
    #[test]
    fn the_settings_are_kept_as_they_change() {
        let dir = std::env::temp_dir().join(format!("sh-options-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.txt");
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        keep_options_from_now(&mut w);
        w.states.previous = GameState::MainMenu;
        w.states.game_state = GameState::Options;
        keep_options(&mut w, &mut settings);
        w.picture.size = 2;
        for _ in 0..SETTLE_FRAMES - 2 {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("picture.size"), None, "not yet: the change has not stood still");
        w.window.ask_fullscreen(true);
        keep_options(&mut w, &mut settings);
        for _ in 0..SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("picture.size"), Some("2"), "written while still on the Options screen");
        assert_eq!(settings.get("fullscreen"), Some("on"), "with Display");
        assert_eq!(settings.get("frame_rate"), None, "Native, as a file with no line: none written");
        w.window.frame_rate = engine::window::FrameRate::AtMost(60);
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("frame_rate"), Some("60"), "the Frame Rate row kept");
        assert_eq!(engine::window::FrameRate::from_settings(&settings), w.window.frame_rate, "and read back");
        assert_eq!(settings.get("readout"), None, "Off, as a file with no line: none written");
        w.window.readout = engine::window::Readout::Full;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("readout"), Some("full"), "the Readout row kept");
        assert_eq!(engine::window::Readout::from_settings(&settings), w.window.readout, "and read back");
        assert_eq!(settings.get("controller.speaker"), None, "the Speaker On, as a file with no line: none written");
        assert!(!speaker_off(&settings));
        w.speaker_off = true;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("controller.speaker"), Some("off"), "the Speaker row kept");
        assert!(speaker_off(&settings), "and read back");
        assert_eq!(w.options.vibration, Options::default().vibration, "the game's own options untouched");
        assert_eq!(settings.get("sound"), None, "without Original's data set (Clear plays) the player's choice is left as the file has it");
        w.sound.original_set = Some(Default::default());
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("sound"), None, "the Sound row's Clear, as a file with no line: none written");
        assert!(!sound_original(&settings), "and read back");
        w.sound_original = true;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("sound"), Some("original"), "the Sound row's Original kept");
        assert!(sound_original(&settings), "and read back");
        assert_eq!(settings.get("readout.side"), None, "Right, as a file with no line: none written");
        w.window.readout_side = engine::window::Side::Left;
        for _ in 0..=SETTLE_FRAMES {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("readout.side"), Some("left"), "the Side row kept");
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("picture.size=2\n") && written.contains("fullscreen=on\n"), "{written}");
        // Off the Options screen: full screen switched by a key.
        w.states.game_state = GameState::InGame;
        w.states.previous = GameState::InGame;
        w.window.in_fullscreen = false;
        for _ in 0..SETTLE_FRAMES - 1 {
            keep_options(&mut w, &mut settings);
        }
        assert_eq!(settings.get("fullscreen"), Some("on"));
        keep_options(&mut w, &mut settings);
        assert_eq!(settings.get("fullscreen"), Some("off"), "kept once it stood still");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The touch pad (the owner's Controller Config): the ready-made Types give it Select's action; a settings file of
    /// today's app (no touch pad line) reads as Item with its controls lines unchanged; today's four values and any set
    /// of actions read back, a value not of the names as Item; the controls lines never carry it.
    #[test]
    fn the_touch_pad() {
        let mut data = GameData::default();
        let mut layout = [Buttons::NONE; 14];
        (layout[11], layout[12]) = (Buttons::SELECT, Buttons::NORTH);
        data.default_controls = vec![layout];
        let mut o = Options::default();
        restore_controls(&mut o, &data, 0);
        assert_eq!((o.controls[11], o.controls[12]), (Buttons::SELECT | Buttons::TOUCH_PAD, Buttons::NORTH));
        let dir = std::env::temp_dir().join(format!("sh-touch-pad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.txt");
        std::fs::write(&path, "game.controls.11=1\ngame.controls.12=4096\n").unwrap();
        let mut w = World::new(Arc::new(GameData::default()));
        crate::screens::read_options(&mut w, &Settings::open(&path));
        assert_eq!((w.options.controls[11], w.options.controls[12]), (Buttons::SELECT | Buttons::TOUCH_PAD, Buttons::NORTH), "no line: Item");
        let keys = crate::screens::options_keys(&mut w);
        assert!(keys.contains(&("game.controls.11".into(), "1".into())), "{keys:?}");
        assert!(keys.contains(&("game.touch_pad".into(), "item".into())), "{keys:?}");
        for (name, actions) in [("item", 1 << 11), ("map", 1 << 12), ("pause", 1 << 10), ("none", 0), ("enter+run", 1 << 0 | 1 << 6)] {
            std::fs::write(&path, format!("game.controls.11=1\ngame.touch_pad={name}\n")).unwrap();
            crate::screens::read_options(&mut w, &Settings::open(&path));
            assert_eq!(touch_pad_actions(&w.options), actions, "{name}");
            let keys = crate::screens::options_keys(&mut w);
            assert!(keys.contains(&("game.touch_pad".into(), name.into())) && keys.contains(&("game.controls.11".into(), "1".into())), "{keys:?}");
        }
        std::fs::write(&path, "game.touch_pad=item+jump\n").unwrap();
        crate::screens::read_options(&mut w, &Settings::open(&path));
        assert_eq!(touch_pad_actions(&w.options), 1 << 11, "not of the names: Item");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Graphics page's Color Look and Effects kept as the other rows, in their own lines, every other line of the
    /// file as it was (SH Studio's jitter, the looks); a new start reads them back.
    #[test]
    fn the_color_look_and_effects_are_kept() {
        let dir = std::env::temp_dir().join(format!("sh-look-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.txt");
        let before = "# his notes\njitter.strength=50\nlooks.grounding=on\nhdr=dark\n";
        std::fs::write(&path, before).unwrap();
        let mut settings = Settings::open(&path);
        let mut w = World::new(Arc::new(GameData::default()));
        w.picture = Picture::from_settings(&settings);
        w.hdr = engine::hdr::Hdr::from_settings(&settings);
        keep_options_from_now(&mut w);
        w.states.previous = GameState::Options;
        w.states.game_state = GameState::Options;
        w.picture.jitter.on = false;
        w.picture.effects = engine::picture::Effects::Full;
        w.states.game_state = GameState::MainMenu;
        keep_options(&mut w, &mut settings);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.starts_with(before), "every other line kept: {written}");
        assert!(written.contains("jitter=off\n") && written.contains("effects=full\n"), "{written}");
        let again = Picture::from_settings(&Settings::open(&path));
        assert_eq!((again.jitter.on, again.jitter.strength, again.effects), (false, 50, engine::picture::Effects::Full));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
