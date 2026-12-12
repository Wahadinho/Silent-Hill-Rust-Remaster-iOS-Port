// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Options (U9b, the facts of screens/options.rs): the main options (exit, Brightness, the controller's buttons, the
//! screen's position, vibration, autoload, the music's and the effects' volume; the game's Sound row, stereo or mono,
//! is out: the game always plays stereo, the owner's word of Dec 4), the extra options an
//! ending unlocks (weapon control, blood colour, view control, retreat turn, walk/run control, auto aiming, view mode,
//! more ammunition; a shoulder button switches to them), and the three screens the main options open: Brightness, the
//! screen's position and the controller's buttons.
//!
//! Over the Options picture, each entry has a bullet, the chosen one lit; a line under the chosen entry slides over 8
//! frames (a sine's rise) from the entry chosen before. A setting changed with left and right has flashing arrows
//! either side, the one held framed. Each screen does one frame's work per call and returns.
//!
//! Draws: the game links its draws into numbered lists drawn last-linked first; here each frame's draws are kept in
//! the order the game links them and added to the canvas the other way round, so each layer draws as the game's
//! does. The lists over the 3D picture (the background's bands, the Brightness lines, the screen position's grid) and
//! the button icons are drawn in front of the still picture and behind every overlay layer: at the picture's layer,
//! added after it.

use engine::Services;
use engine::controller::Buttons;
use engine::draw2d::{Blend, Corners, Draw, DrawKind, Point, Rect, Rgb, Shape, Tint};

use crate::fade::{self, PICTURE_LAYER, at, overlay};
use crate::{GameState, World, maths, sound, states, text};

use super::logos::read_picture;

#[path = "brightness_rows.rs"]
mod brightness_rows;
#[path = "controller_config.rs"]
mod controller_config;
#[path = "graphics_page.rs"]
mod graphics_page;
#[path = "pause_menu.rs"]
mod pause_menu;
#[path = "show_game.rs"]
pub(crate) mod show_game;
pub use brightness_rows::Rows as BlackLevelRows;
pub use brightness_rows::StartLook;
pub use graphics_page::{changed_row, every_reachable, one_switch, one_switch_near};
pub use controller_config::Config as ControllerConfig;
pub(crate) use controller_config::PICTURE as CONTROLLER_PICTURE;
pub use pause_menu::PauseMenu;
pub(crate) use pause_menu::Action as PauseAction;

// ---- The steps, entries and values ----

/// The Options' steps.
const ENTER_MAIN: i32 = 0;
const MAIN: i32 = 1;
const SCREEN_POSITION: i32 = 2;
const BRIGHTNESS: i32 = 3;
const CONTROLLER_BUTTONS: i32 = 4;
const LEAVE: i32 = 5;
const LEAVE_MAIN: i32 = 6;
const ENTER_SCREEN_POSITION: i32 = 7;
const ENTER_BRIGHTNESS: i32 = 8;
const ENTER_CONTROLLER: i32 = 9;
const LEAVE_SCREEN_POSITION: i32 = 10;
const LEAVE_BRIGHTNESS: i32 = 11;
const LEAVE_CONTROLLER: i32 = 12;
const ENTER_EXTRA: i32 = 13;
const EXTRA: i32 = 14;
const LEAVE_EXTRA: i32 = 15;
/// The Graphics page (Version 1's, its row under Brightness: graphics_page.rs).
const ENTER_GRAPHICS: i32 = 16;
const GRAPHICS: i32 = 17;
const LEAVE_GRAPHICS: i32 = 18;
/// The Graphics page, left for the pause, waiting for the window's programs (`waits_for_programs`).
const WAIT_GRAPHICS: i32 = 19;
/// The Brightness screen's own step for the same wait (its steps: 0 to 3).
const WAIT_BRIGHTNESS: i32 = 9;
/// The wait's words ("Preparing the game", the title's) come once it has lasted this many frames (half a second: a
/// shorter wait shows nothing), their top this far down the screen.
const WAIT_WORDS_AFTER: u32 = 30;
const WAIT_WORDS_Y: i32 = 92;
/// The words' overlay layer: in front of the screen's fade (overlay layer 5), for the wait on the black after it.
const WAIT_WORDS_LAYER: i32 = 4;

/// The main options' entries. Version 1's Graphics row (the Graphics page) directly under Brightness (the owner, Dec 12:
/// "the graphics should be below the brightness"); the game's own rows after it in the game's order.
const EXIT: i32 = 0;
const BRIGHTNESS_ENTRY: i32 = 1;
const GRAPHICS_ENTRY: i32 = 2;
const CONTROLLER_ENTRY: i32 = 3;
const SCREEN_POSITION_ENTRY: i32 = 4;
/// The game's Vibration row, named Haptic, its values Haptic and Off (the owner, Dec 11: "vibration, which is called
/// haptic, and below it haptic or off, that's it"): the game's own setting (`options.vibration`, 128 or 0) as before.
const VIBRATION_ENTRY: i32 = 5;
/// Set in under Haptic, the Remaster's own row for the controller's speaker, On or Off (the owner, Dec 11: "some people
/// may want to play haptic without sound"; the World's `speaker_off`, kept in the settings file: settings.rs). Grey and
/// still while Haptic is Off, as the Graphics page's rows set in under another (its Side under Performance).
const SPEAKER_ENTRY: i32 = 6;
const AUTO_LOAD_ENTRY: i32 = 7;
/// The game's Sound row (stereo or mono, its own list's seventh) is out (the owner, Dec 4: "the sound should be just
/// normal, like how we play it"). In its place under Auto Load, with the game's own label, the Remaster's Sound row
/// (the owner, Dec 12: "options ... original sound, or ... the clear filter sounds"): Original, the default (the
/// console's way of reading voices and streams between their samples; the World's `sound_original`, kept in the
/// settings file: settings.rs, a file with no `sound` line included), or Clear (ours, Version 1.5's sound) with
/// `sound=clear`. Without Original's data set the row stands at Clear. Which of the game's own entries a row shows:
/// `game_row`.
const SOUND_ENTRY: i32 = 8;
const MUSIC_VOLUME_ENTRY: i32 = 9;
const EFFECTS_VOLUME_ENTRY: i32 = 10;
const MAIN_ENTRIES: i32 = 11;
/// The main list's rows shown at once: the Graphics page's eight (its places and its way of moving: graphics_page.rs
/// `places`, `first_in_view`, `draw_more`; the owner, Dec 12: "The spacing inside the graphic menu, make it the same
/// inside the main option menu ... With how you go in and down").
const MAIN_SHOWN: i32 = if MAIN_ENTRIES < graphics_page::LIST_SHOWN { MAIN_ENTRIES } else { graphics_page::LIST_SHOWN };
/// The game's own Vibration entry (its list's fifth): where its setting arrows stand in the game's table.
const GAME_VIBRATION: i32 = 4;
/// The game's own main list: its first row's top and its rows' step (where its setting arrows' table stands).
const GAME_LIST_TOP: i32 = 56;
const GAME_LIST_STEP: i32 = 16;
const GRAPHICS_LABEL: &[u8] = b"Graphics";
/// The Haptic and Speaker rows' words (ours, in the game's font): the labels and Haptic's value On.
const HAPTIC_LABEL: &[u8] = b"Haptic";
const SPEAKER_LABEL: &[u8] = b"Speaker";
/// The Sound row's values (ours, in the game's font).
const CLEAR_LABEL: &[u8] = b"Clear";
const ORIGINAL_LABEL: &[u8] = b"Original";
/// A row set in under the one above it: its label this much further in (the Graphics page's `SUB_ROW_IN`).
const SUB_ROW_IN: i32 = 12;

/// The extra options' entries; 6 shown, 8 once an ending unlocked any.
const WEAPON_CONTROL_ENTRY: i32 = 0;
const BLOOD_ENTRY: i32 = 1;
const VIEW_CONTROL_ENTRY: i32 = 2;
const RETREAT_TURN_ENTRY: i32 = 3;
const WALK_RUN_ENTRY: i32 = 4;
const AUTO_AIM_ENTRY: i32 = 5;
const VIEW_MODE_ENTRY: i32 = 6;
const AMMO_ENTRY: i32 = 7;
const EXTRA_ENTRIES: i32 = 8;
const EXTRA_ENTRIES_LOCKED: i32 = 6;
/// The endings that can unlock more ammunition, each one more setting.
const ENDINGS: u32 = 5;

/// The blood colours by entry: normal, green, violet, black.
const BLOOD_COLOURS: [u8; 4] = [0, 2, 5, 11];

/// The actions: enter, cancel, skip, action, aim, item, option (of 14).
const ENTER: usize = 0;
const CANCEL: usize = 1;
const SKIP: i32 = 2;
const ACTION: i32 = 3;
const AIM: i32 = 4;
const ITEM: i32 = 11;
const OPTION_ACTION: i32 = 13;

/// Sounds: an error, the cursor, cancel, confirm.
const SOUND_ERROR: i32 = 1304;
const SOUND_MOVE: i32 = 1305;
const SOUND_CANCEL: i32 = 1306;
const SOUND_CONFIRM: i32 = 1307;
/// A menu sound: centred, at a quarter loudness.
const MENU_BALANCE: i32 = 0;
const MENU_LOUDNESS: i32 = 64;

/// The shoulder buttons.
const SHOULDERS: Buttons = Buttons(Buttons::L2.0 | Buttons::R2.0 | Buttons::L1.0 | Buttons::R1.0);

/// Text: white; the entries' overlay layer; the most glyphs of a setting, of a preset's name or the level's text, of
/// any other string.
const WHITE: i32 = 7;
const TEXT_LAYER: i32 = 8;
const SETTING_GLYPHS: usize = 10;
const NAME_GLYPHS: usize = 20;
const STRING_GLYPHS: usize = 99;

/// The loudest volume and a volume step; a volume bar's 16 notches.
const LOUDEST: i32 = 128;
const VOLUME_STEP: i32 = 8;
const NOTCHES: i32 = 16;

/// The highlight's slide in frames; the most Brightness.
const HIGHLIGHT_FRAMES: i32 = 8;
const BRIGHTEST: u8 = 7;
/// The frames waited on entering the main options when not from play.
const ENTRY_WAIT: i32 = 8;
/// The least frames a step while in the Options.
const LEAST_FRAMES: i32 = 1;

/// The screen position's limits; its background's fade step a frame.
const MOST_X: i8 = 11;
const MOST_Y: i8 = 8;
const SHADE_STEP: i32 = 16;
const FULL_SHADE: i32 = 255;

/// Files: the controller's button icons and the Brightness picture.
const ICONS_FILE: i32 = 1920;
const BRIGHTNESS_FILE: i32 = 1922;

/// The button icons in their picture: 12 x 12, at x 116.
const ICON_X: i32 = 116;
const ICON_SIZE: i32 = 12;
/// The 8-pixel font: its glyphs 8 x 8, 32 a row, from `*` on, capitals.
const SMALL_GLYPH: i32 = 8;
const SMALL_PER_ROW: i32 = 32;
const SMALL_FIRST: u8 = b'*';
/// The small text's places count from the screen's centre, 160 right and 112 down.
const SMALL_CENTRE_X: i32 = 160;
const SMALL_CENTRE_Y: i32 = 112;

/// The overlay layers: the bullets and volume bars, the highlight and its shadow, the arrows and the screen
/// position's frame, the small text.
const BULLET_LAYER: i32 = 6;
const HIGHLIGHT_LAYER: i32 = 9;
const ARROW_LAYER: i32 = 10;
const SMALL_TEXT_LAYER: i32 = 6;
/// Behind everything: the screen's background colour.
const CLEAR_LAYER: u16 = u16::MAX;

/// What the Options' draws are.
pub(crate) const HIGHLIGHT: DrawKind = DrawKind(20);
pub(crate) const BULLET: DrawKind = DrawKind(21);
pub(crate) const ARROW: DrawKind = DrawKind(22);
pub(crate) const VOLUME_BAR: DrawKind = DrawKind(23);
const BAND: DrawKind = DrawKind(24);
const GRID: DrawKind = DrawKind(25);
const POSITION_FRAME: DrawKind = DrawKind(26);
pub(crate) const BRIGHTNESS_LINE: DrawKind = DrawKind(27);
const ICON: DrawKind = DrawKind(28);
pub(crate) const SMALL_TEXT: DrawKind = DrawKind(29);
const BACKGROUND: DrawKind = DrawKind(31);

/// The highlight's width under each main and extra entry: the game's own, by its rows (Exit, Brightness, Controller,
/// Screen Position, Vibration, Auto Load, Music, Effects), and its Sound row's (the Remaster's Sound row under the
/// game's label). Haptic, Speaker and Graphics are measured from their labels (`main_widths`).
const MAIN_WIDTHS: [i32; 8] = [59, 169, 174, 156, 104, 112, 129, 112];
const SOUND_WIDTH: i32 = 75;
const EXTRA_WIDTHS: [i32; 8] = [157, 126, 135, 135, 157, 130, 112, 134];

// ---- The frame's draws ----

/// The frame's draws in the order the game links them.
#[derive(Default)]
struct Links(Vec<Draw>);

impl Links {
    fn link(&mut self, layer: u16, blend: Blend, dither: bool, kind: DrawKind, shape: Shape) {
        self.0.push(Draw { layer, blend, dither, kind, shape });
    }

    /// Added to the canvas last-linked first, each moved from the game's places (from the screen's centre) to the
    /// canvas's (from its top left).
    fn flush(self, services: &mut Services<'_>) {
        let d = at(services.canvas, 0, 0);
        for draw in self.0.into_iter().rev() {
            services.canvas.add(Draw { shape: moved(draw.shape, d), ..draw });
        }
    }
}

/// `shape` moved by `d`.
fn moved(shape: Shape, d: Point) -> Shape {
    let p = |q: Point| Point { x: q.x + d.x, y: q.y + d.y };
    let c = |corners: Corners| match corners {
        Corners::Three(c) => Corners::Three(c.map(p)),
        Corners::Four(c) => Corners::Four(c.map(p)),
    };
    match shape {
        Shape::Picture { tex, src, dst, tint } => Shape::Picture { tex, src, dst: dst.map(p), tint },
        Shape::Fill { rect, rgb } => Shape::Fill { rect: Rect { x: rect.x + d.x, y: rect.y + d.y, ..rect }, rgb },
        Shape::Flat { corners, rgb } => Shape::Flat { corners: c(corners), rgb },
        Shape::Shaded { corners, rgb } => Shape::Shaded { corners: c(corners), rgb },
        Shape::Line { from, to, rgb } => Shape::Line { from: p(from), to: p(to), rgb },
        // Only the staff roll draws on a plane.
        plane @ Shape::OnPlane { .. } => plane,
    }
}

fn rgb(r: i32, g: i32, b: i32) -> Rgb {
    Rgb { r: r as u8, g: g as u8, b: b as u8 }
}

fn grey(v: i32) -> Rgb {
    rgb(v, v, v)
}

// ---- Steps, buttons, sounds ----

/// The Options' step to `step`, the steps under it and the step's time from 0.
fn set_step(w: &mut World, step: i32) {
    w.states.steps[0] = step;
    w.states.step_time = 0;
    w.states.steps[1] = 0;
    w.states.steps[2] = 0;
}

/// A screen's own step to `step`, the step under it from 0.
fn set_screen_step(w: &mut World, step: i32) {
    w.states.steps[1] = step;
    w.states.steps[2] = 0;
}

fn next_screen_step(w: &mut World) {
    w.states.steps[1] = w.states.steps[1].wrapping_add(1);
    w.states.steps[2] = 0;
}

fn set_black_background(w: &mut World) {
    w.options_screen.clear = [0; 3];
}

/// The player's controller: held, pressed, repeated, repeated as the menus read it.
fn pad(w: &World) -> (Buttons, Buttons, Buttons, Buttons) {
    w.input.pads.first().map_or((Buttons::NONE, Buttons::NONE, Buttons::NONE, Buttons::NONE), |p| {
        (p.held, p.pressed, p.repeated, p.menu_repeated)
    })
}

fn enter(w: &World) -> Buttons {
    w.options.controls[ENTER]
}

fn cancel(w: &World) -> Buttons {
    w.options.controls[CANCEL]
}

fn option_button(w: &World) -> Buttons {
    w.options.controls[OPTION_ACTION as usize]
}

/// A menu sound, centred, at a quarter loudness: the app's own, so the game's mute in the pause never takes it.
pub(super) fn menu_sound(w: &mut World, services: &mut Services<'_>, number: i32) {
    sound::requests::play_own(w, services, number, MENU_BALANCE, MENU_LOUDNESS);
}

/// Opened from play, the option button (not with enter) closes the Options.
fn option_pressed_in_play(w: &World) -> bool {
    let (_, pressed, _, _) = pad(w);
    w.states.previous == GameState::InGame && !pressed.any(enter(w)) && pressed.any(option_button(w))
}

/// One more frame of the highlight's slide, up to 8.
fn slide_highlight(w: &mut World) {
    let t = &mut w.options_screen.highlight_time;
    *t = if *t > HIGHLIGHT_FRAMES - 1 { HIGHLIGHT_FRAMES } else { *t + 1 };
}

/// The volumes given to the sound: the voice lines' full, the music's, the effects'.
fn set_volumes(w: &mut World, services: &mut Services<'_>, music: i32, effects: u8) {
    sound::requests::set_volumes_to(w, services, LOUDEST as u8, music as i16, effects);
}

// ---- Text ----

/// Whether the font draws `c` as a glyph.
fn is_glyph(c: u8) -> bool {
    (c != b'_' && (b'\''..=b'z').contains(&c)) || c == b'!' || c == b'&'
}

/// `text` up to its end or its `glyphs`th glyph.
fn cut(text: &[u8], glyphs: usize) -> &[u8] {
    let mut n = 0;
    for (i, &c) in text.iter().enumerate() {
        if c == 0 {
            return &text[..i];
        }
        if is_glyph(c) {
            if n == glyphs {
                return &text[..i];
            }
            n += 1;
        }
    }
    text
}

fn draw_string(w: &mut World, services: &mut Services<'_>, s: &[u8], glyphs: usize) {
    text::draw_text(w, services.canvas, cut(s, glyphs));
}

/// One of a list of the game's strings (none past it).
fn nth(list: &[Vec<u8>], i: i32) -> Vec<u8> {
    usize::try_from(i).ok().and_then(|i| list.get(i)).cloned().unwrap_or_default()
}

// ---- The Options ----

/// Each frame of the Options: the music under the menu (from play), then the step: setting up (black background,
/// fade-in, entries from the top, the extra options' choices), the Brightness, screen position and controller
/// screens and their way in and out, the way back to the game state before, and the switch to and from the extra
/// options; then the main or the extra options' frame.
pub(super) fn update(w: &mut World, services: &mut Services<'_>) {
    text::keep_font(w, services);
    keep_small_font(w, services);
    // The page's own draws from here (Show the game takes them off: `finish`).
    let page_draws = services.canvas.draws().len();
    if show_game::available(w) {
        brightness_rows::keep_icon(w, services);
    }
    let mut links = Links::default();
    if w.states.previous == GameState::InGame {
        sound::requests::update_under_menu(w, services);
    }
    // Not from the title, the play time is counted here (play's, part 2).
    match w.states.steps[0] {
        ENTER_MAIN => {
            // Not from play, the game waits 8 frames inside this frame before setting up: the main pass holds them
            // (no time step, the fade not moved) and runs this frame on once they are over.
            if w.states.previous != GameState::InGame && w.options_screen.entry_wait == 0 {
                w.options_screen.entry_wait = ENTRY_WAIT;
                w.clock.wait_frames = ENTRY_WAIT;
                return;
            }
            w.options_screen.entry_wait = 0;
            enter_main(w, services);
            if let Some(row) = w.options_screen.pause.trip.filter(|_| w.states.previous == GameState::InGame) {
                start_trip(w, services, row);
            }
        }
        LEAVE_SCREEN_POSITION | LEAVE_BRIGHTNESS | LEAVE_CONTROLLER => set_step(w, MAIN),
        ENTER_SCREEN_POSITION => {
            if fade::faded_out(w) {
                set_step(w, SCREEN_POSITION);
            }
        }
        SCREEN_POSITION => screen_position_screen(w, services, &mut links),
        ENTER_BRIGHTNESS => {
            // Once faded out, the wait for the loads runs inside this tick (its frames held; the step after counts
            // them), then the Brightness screen in the same tick.
            if fade::faded_out(w) || w.clock.load_wait != crate::LoadWait::None {
                if !crate::frame::wait_for_loads(w, services) {
                    return;
                }
                set_step(w, BRIGHTNESS);
            }
        }
        BRIGHTNESS => brightness_screen(w, services, &mut links),
        ENTER_CONTROLLER => {
            if fade::faded_out(w) {
                controller_config::open(w, services);
                set_step(w, CONTROLLER_BUTTONS);
            }
        }
        CONTROLLER_BUTTONS => controller_config::frame(w, services, &mut links),
        LEAVE => {
            if !waits_for_programs(w) {
                fade::start_fade_out(w);
                set_step(w, LEAVE_MAIN);
            }
        }
        LEAVE_MAIN => {
            if fade::faded_out(w) && !waits_for_programs(w) {
                let previous = w.states.previous;
                states::set_game_state(w, previous);
                w.states.steps[0] = ENTER_MAIN;
            }
        }
        ENTER_EXTRA => {
            if fade::faded_out(w) {
                set_step(w, EXTRA);
                fade::continue_fade(w, true, false);
                w.options_screen.highlight_time = 0;
            }
        }
        LEAVE_EXTRA => {
            if fade::faded_out(w) {
                set_step(w, ENTER_MAIN);
                fade::continue_fade(w, true, false);
            }
        }
        ENTER_GRAPHICS => {
            if fade::faded_out(w) {
                set_step(w, GRAPHICS);
                fade::continue_fade(w, true, false);
                w.options_screen.highlight_time = 0;
            }
        }
        WAIT_GRAPHICS => {
            if !waits_for_programs(w) {
                fade::start_fade_out(w);
                set_step(w, LEAVE_GRAPHICS);
            }
        }
        LEAVE_GRAPHICS => {
            // Back to the list on its Graphics row (from the pause, out of the Options to the pause: not while the
            // window makes programs, `waits_for_programs`).
            if fade::faded_out(w) && w.options_screen.pause.trip.is_some() {
                if !waits_for_programs(w) {
                    end_trip(w);
                    return;
                }
            } else if fade::faded_out(w) {
                set_step(w, MAIN);
                fade::continue_fade(w, true, false);
                w.options_screen.highlight_time = 0;
            }
        }
        _ => {}
    }
    match w.states.steps[0] {
        MAIN | LEAVE | LEAVE_MAIN | ENTER_SCREEN_POSITION | ENTER_BRIGHTNESS | ENTER_CONTROLLER | ENTER_EXTRA | ENTER_GRAPHICS => {
            main_options(w, services, &mut links)
        }
        EXTRA | LEAVE_EXTRA => extra_options(w, services, &mut links),
        GRAPHICS | WAIT_GRAPHICS | LEAVE_GRAPHICS => graphics_options(w, services, &mut links),
        _ => {}
    }
    finish(w, services, links, page_draws);
    // Waiting to leave for play (`waits_for_programs`), on the screen before its fade or on the black after it: past
    // half a second the screen says so in the title's words, alone (over the game where it is shown), with the share
    // made where the window gives one.
    let trip = w.options_screen.pause.trip.is_some();
    let on_black = fade::faded_out(w) && waits_for_programs(w);
    let waiting = match w.states.steps[0] {
        LEAVE => waits_for_programs(w),
        LEAVE_MAIN => on_black,
        WAIT_GRAPHICS => true,
        LEAVE_GRAPHICS => trip && on_black,
        BRIGHTNESS => w.states.steps[1] == WAIT_BRIGHTNESS || (w.states.steps[1] == 3 && trip && on_black),
        _ => false,
    };
    // Once the words have come the page stays off to the end of the way out: when the programs are made the words leave
    // and the screen fades out over what was under them (the black, or the game where it is shown), the page not back
    // for the fade (it came back whole, then faded: seen for a moment after the words).
    let way_out = match w.states.steps[0] {
        LEAVE_MAIN => true,
        LEAVE_GRAPHICS => trip,
        BRIGHTNESS => w.states.steps[1] == 3 && trip,
        _ => false,
    };
    let words_came = w.leave_wait > WAIT_WORDS_AFTER;
    w.leave_wait = if waiting { w.leave_wait.saturating_add(1) } else if words_came && way_out { w.leave_wait } else { 0 };
    if w.leave_wait > WAIT_WORDS_AFTER {
        // (The page's draws off, and its views of other scenes: the Brightness screen's small pictures are laid over
        // the finished picture, the words under them.)
        let _ = services.canvas.take_from(page_draws);
        services.canvas.views.clear();
    }
    if waiting && w.leave_wait > WAIT_WORDS_AFTER {
        let share = w.preparing.filter(|&(made, asked)| asked != 0 && made < asked);
        let words = services.canvas.draws().len();
        super::title::draw_preparing(w, services, share, WAIT_WORDS_Y, false);
        // (In front of the screen's fade: after the fade the wait stands on its black.)
        for d in services.canvas.take_from(words) {
            services.canvas.add(Draw { layer: overlay(WAIT_WORDS_LAYER), ..d });
        }
    }
}

/// The Options is left for play while the window makes programs (`World::making`: a setting changed here asks its
/// own, and those of the settings one switch on are made behind this screen): play's first picture would wait for
/// them on the black the Options faded to, nothing answering. So the screen waits here instead, before it fades,
/// and says so (`update`); the window asks no more behind it meanwhile (`at_rest`), and it leaves once they are
/// made. Looked at again where the fade ends, before the Options hands over to play (the list's way out, the
/// Graphics page's and the Brightness screen's from the pause): a row changed in the very frame of the press that
/// leaves asks its programs only in that frame's picture, after the press was read, and a setting whose making
/// starts a moment later the same; the Options then waits on the black it faded to, with the same words, and leaves
/// the frame they are made. Back to the title nothing waits: the title is no play (any other screen it came from
/// leads back to play).
fn waits_for_programs(w: &World) -> bool {
    w.making && w.states.previous != GameState::MainMenu
}

/// The Options is not on its way out to play (the window makes programs behind it only then, `screens::menus_at_rest`):
/// from the title always; from play, until it is left for it (the list's way out, or the Graphics page's and the
/// Brightness screen's on a trip from the pause).
pub(crate) fn at_rest(w: &World) -> bool {
    if w.states.previous == GameState::MainMenu {
        return true;
    }
    let trip = w.options_screen.pause.trip.is_some();
    match w.states.steps[0] {
        LEAVE | LEAVE_MAIN => false,
        WAIT_GRAPHICS | LEAVE_GRAPHICS => !trip,
        BRIGHTNESS => !(trip && w.states.steps[1] >= 3),
        _ => true,
    }
}

// ---- The pause menu (play/pause.rs asks) ----

/// The pause opens: the menu's cursor on Resume, or on the row that opened the Options it comes back from.
pub(crate) fn pause_open(w: &mut World) {
    pause_menu::open(w);
}

/// A frame of the pause menu's rows: drawn, and what its buttons choose.
pub(crate) fn pause_rows(w: &mut World, services: &mut Services<'_>) -> PauseAction {
    let action = pause_menu::control(w, services);
    let mut links = Links::default();
    pause_menu::draw(w, services, &mut links);
    links.flush(services);
    action
}

/// The pause opens the Options on the Brightness screen or the Graphics page (`row`): once the Options has set
/// up (its first frame from play) it goes to that screen at once, and leaving it ends the Options for the game, which
/// comes back to the pause.
pub(crate) fn pause_trip(w: &mut World, row: i32) {
    w.options_screen.pause.trip = Some(row);
}

/// The Options' first frame, on a trip from the pause: on to the screen asked for, from the black the game faded to.
fn start_trip(w: &mut World, services: &mut Services<'_>, row: i32) {
    fade::continue_fade_out(w);
    if row == pause_menu::BRIGHTNESS {
        w.options_screen.brightness_picture = Some(read_picture(w, services, BRIGHTNESS_FILE));
        set_step(w, ENTER_BRIGHTNESS);
    } else {
        w.options_screen.graphics_chosen = 0;
        w.options_screen.graphics_before = 0;
        w.options_screen.graphics_first = 0;
        set_step(w, ENTER_GRAPHICS);
    }
}

/// The screen a trip went to is left (faded out): the Options ends for the game, which comes back to the pause on the
/// row that opened it.
fn end_trip(w: &mut World) {
    let row = w.options_screen.pause.trip.take().unwrap_or(pause_menu::RESUME);
    let previous = w.states.previous;
    states::set_game_state(w, previous);
    w.states.steps[0] = ENTER_MAIN;
    states::set_play_state(w, crate::PlayState::Paused);
    w.options_screen.pause.returning = Some(row);
    w.leave_wait = 0;
}

/// The frame's draws added, and the screen's background colour behind them; with the game shown, the page's draws
/// from `page_draws` on taken off and Show the game's band drawn instead.
fn finish(w: &mut World, services: &mut Services<'_>, links: Links, page_draws: usize) {
    links.flush(services);
    if show_game::shown(w) {
        let page = services.canvas.take_from(page_draws);
        show_game::band(w, services, &page);
        return;
    }
    show_game::list_hint(w, services, page_draws);
    let [r, g, b] = w.options_screen.clear;
    if [r, g, b] != [0; 3] {
        let s = services.canvas.screen();
        let rect = Rect { x: 0, y: 0, width: s.width as i32, height: s.height as i32 };
        services.canvas.add(Draw {
            layer: CLEAR_LAYER,
            blend: Blend::Opaque,
            dither: false,
            kind: BACKGROUND,
            shape: Shape::Fill { rect, rgb: Rgb { r, g, b } },
        });
    }
}

/// Setting up: black background, fading in, the least frames a step, the radio stopped (from play), the entries
/// from the top, the ammunition settings (one more for each ending unlocked), the blood colour's entry, the extra
/// entries shown.
fn enter_main(w: &mut World, services: &mut Services<'_>) {
    set_black_background(w);
    fade::continue_fade(w, true, false);
    w.clock.min_frames = LEAST_FRAMES;
    if w.states.previous == GameState::InGame {
        sound::requests::stop_radio(w, services);
    }
    let unlocked = w.options.extras_unlocked as u32;
    let colour = w.options.blood_colour;
    let o = &mut w.options_screen;
    o.main_chosen = EXIT;
    o.main_before = 0;
    o.main_first = 0;
    o.extra_chosen = 0;
    o.extra_before = 0;
    o.highlight_time = 0;
    o.ammo_settings = 1;
    for i in 0..ENDINGS {
        if unlocked & 1 << i != 0 {
            o.ammo_settings += 1;
        }
    }
    if let Some(entry) = BLOOD_COLOURS.iter().position(|&c| c == colour) {
        o.blood_chosen = entry as i32;
    }
    o.extra_entries = if unlocked != 0 { EXTRA_ENTRIES } else { EXTRA_ENTRIES_LOCKED };
    set_step(w, MAIN);
}

/// A frame of the extra options: drawn, then (in their step, the highlight at rest) the option button from play, the
/// cursor, the chosen setting changed with left and right; cancel or a shoulder button goes back to the main options.
fn extra_options(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    draw_extra_entries(w, services);
    draw_extra_settings(w, services, links);
    draw_highlight_and_bullets(w, links, List::Extra);
    draw_background(links);
    draw_options_picture(w, services);
    if w.states.steps[0] != EXTRA {
        return;
    }
    show_game::control(w, services, show_game::Page::Extra);
    slide_highlight(w);
    let (_, pressed, repeated, _) = pad(w);
    if w.options_screen.highlight_time == HIGHLIGHT_FRAMES {
        w.options_screen.extra_before = w.options_screen.extra_chosen;
        if option_pressed_in_play(w) {
            menu_sound(w, services, SOUND_CANCEL);
            set_step(w, LEAVE);
            return;
        }
        // 6 or 8, set as the Options open (enter_main); never 0.
        let entries = w.options_screen.extra_entries;
        if repeated.any(Buttons::MOVE_UP) {
            menu_sound(w, services, SOUND_MOVE);
            let o = &mut w.options_screen;
            o.extra_chosen = (o.extra_chosen - 1 + entries) % entries;
            o.highlight_time = 0;
        }
        if repeated.any(Buttons::MOVE_DOWN) {
            menu_sound(w, services, SOUND_MOVE);
            let o = &mut w.options_screen;
            o.extra_chosen = (o.extra_chosen + 1) % entries;
            o.highlight_time = 0;
        }
        let either_way = pressed.any(Buttons::MOVE_RIGHT | Buttons::MOVE_LEFT);
        let right = pressed.any(Buttons::MOVE_RIGHT);
        let left = pressed.any(Buttons::MOVE_LEFT);
        match w.options_screen.extra_chosen {
            WEAPON_CONTROL_ENTRY => {
                if either_way {
                    menu_sound(w, services, SOUND_MOVE);
                    w.options.weapon_control = (w.options.weapon_control == 0) as u8;
                }
            }
            BLOOD_ENTRY => {
                if right {
                    menu_sound(w, services, SOUND_MOVE);
                    w.options_screen.blood_chosen += 1;
                }
                if left {
                    menu_sound(w, services, SOUND_MOVE);
                    w.options_screen.blood_chosen += 3;
                }
                w.options_screen.blood_chosen %= 4;
                if let Some(&colour) = usize::try_from(w.options_screen.blood_chosen).ok().and_then(|i| BLOOD_COLOURS.get(i)) {
                    w.options.blood_colour = colour;
                }
            }
            VIEW_CONTROL_ENTRY => toggle(w, services, either_way, |o| &mut o.view_reversed),
            RETREAT_TURN_ENTRY => toggle(w, services, either_way, |o| &mut o.retreat_turn),
            WALK_RUN_ENTRY => toggle(w, services, either_way, |o| &mut o.walk_run),
            AUTO_AIM_ENTRY => toggle(w, services, either_way, |o| &mut o.auto_aim),
            VIEW_MODE_ENTRY => toggle(w, services, either_way, |o| &mut o.self_view),
            AMMO_ENTRY => {
                // 1 and one more for each ending seen, set as the Options open (enter_main); never 0.
                let settings = w.options_screen.ammo_settings;
                if right {
                    menu_sound(w, services, SOUND_MOVE);
                    w.options.more_ammo = w.options.more_ammo.wrapping_add(1);
                }
                if left {
                    menu_sound(w, services, SOUND_MOVE);
                    w.options.more_ammo = (w.options.more_ammo as i32 + (settings - 1)) as i8;
                }
                w.options.more_ammo = (w.options.more_ammo as i32 % settings) as i8;
            }
            _ => {}
        }
    }
    if pressed.any(cancel(w) | SHOULDERS) && w.states.steps[0] != LEAVE_EXTRA {
        let sound = if pressed.any(cancel(w)) { SOUND_CANCEL } else { SOUND_CONFIRM };
        menu_sound(w, services, sound);
        fade::start_fade_out(w);
        set_step(w, LEAVE_EXTRA);
    }
}

/// A frame of the Graphics page: drawn, then (in its step) the option button from play, and the page's rows; cancel or
/// a shoulder button goes back to the list.
fn graphics_options(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    graphics_page::draw(w, services, links);
    draw_highlight_and_bullets(w, links, List::Graphics);
    draw_background(links);
    draw_options_picture(w, services);
    if w.states.steps[0] != GRAPHICS {
        return;
    }
    show_game::control(w, services, show_game::Page::Graphics);
    slide_highlight(w);
    if w.options_screen.highlight_time == HIGHLIGHT_FRAMES && option_pressed_in_play(w) {
        menu_sound(w, services, SOUND_CANCEL);
        // On a trip from the pause the page is left to the pause, whichever button leaves it: the trip ends there
        // (`end_trip`). (Left to play by the list's way out, the trip stayed set, and the next Options from play opened
        // on this page and ended in the pause.)
        if w.options_screen.pause.trip.is_some() {
            leave_graphics(w);
        } else {
            set_step(w, LEAVE);
        }
        return;
    }
    if graphics_page::control(w, services) {
        leave_graphics(w);
    }
}

/// The Graphics page is left: faded out, then back to the list, or on a trip from the pause out to the pause; on a
/// trip, while the window makes programs, it waits here first (`waits_for_programs`).
fn leave_graphics(w: &mut World) {
    if w.options_screen.pause.trip.is_some() && waits_for_programs(w) {
        set_step(w, WAIT_GRAPHICS);
    } else {
        fade::start_fade_out(w);
        set_step(w, LEAVE_GRAPHICS);
    }
}

/// A two-way setting turned with left or right.
fn toggle(w: &mut World, services: &mut Services<'_>, either_way: bool, setting: fn(&mut crate::Options) -> &mut bool) {
    if either_way {
        menu_sound(w, services, SOUND_MOVE);
        let s = setting(&mut w.options);
        *s = !*s;
    }
}

/// Moves a volume by the stick: a step up or down within 0..=128 with its sounds (the cursor's, or an error at either
/// end).
fn change_volume(w: &mut World, services: &mut Services<'_>, volume: i32) -> i32 {
    let (_, pressed, repeated, _) = pad(w);
    let (right, left) = (Buttons::MOVE_RIGHT, Buttons::MOVE_LEFT);
    if (volume < LOUDEST && repeated.any(right)) || (volume > 0 && repeated.any(left)) {
        sound::request(w, services, SOUND_MOVE);
    }
    if (volume == LOUDEST && pressed.any(right)) || (volume == 0 && pressed.any(left)) {
        sound::request(w, services, SOUND_ERROR);
    }
    let mut volume = volume;
    if repeated.any(right) {
        volume += VOLUME_STEP;
    }
    if repeated.any(left) {
        volume -= VOLUME_STEP;
    }
    volume.clamp(0, LOUDEST)
}

/// A frame of the main options: drawn, then (in their step, the highlight at rest) the option button from play, the
/// cursor, the chosen entry (leave, open a screen, change a setting); a shoulder button opens the extra options,
/// cancel takes the cursor to exit.
fn main_options(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    draw_main_entries(w, services, links);
    draw_main_settings(w, services, links);
    draw_highlight_and_bullets(w, links, List::Main);
    draw_background(links);
    draw_options_picture(w, services);
    for (row, volume) in [(MUSIC_VOLUME_ENTRY, w.options.music_volume), (EFFECTS_VOLUME_ENTRY, w.options.effects_volume)] {
        if let Some(y) = main_row_y(w, row) {
            draw_volume_bar(links, y, volume);
        }
    }
    if w.states.steps[0] != MAIN {
        return;
    }
    show_game::control(w, services, show_game::Page::List);
    slide_highlight(w);
    if w.options_screen.highlight_time != HIGHLIGHT_FRAMES {
        return;
    }
    w.options_screen.main_before = w.options_screen.main_chosen;
    if option_pressed_in_play(w) {
        menu_sound(w, services, SOUND_CANCEL);
        set_step(w, LEAVE);
        return;
    }
    let (_, pressed, repeated, _) = pad(w);
    if repeated.any(Buttons::MOVE_UP) {
        menu_sound(w, services, SOUND_MOVE);
        let o = &mut w.options_screen;
        o.highlight_time = 0;
        o.main_chosen = (o.main_chosen + (MAIN_ENTRIES - 1)) % MAIN_ENTRIES;
        w.options_screen.main_first = main_first_shown(w);
    }
    if repeated.any(Buttons::MOVE_DOWN) {
        menu_sound(w, services, SOUND_MOVE);
        let o = &mut w.options_screen;
        o.highlight_time = 0;
        o.main_chosen = (o.main_chosen + 1) % MAIN_ENTRIES;
        w.options_screen.main_first = main_first_shown(w);
    }
    let either_way = pressed.any(Buttons::MOVE_RIGHT | Buttons::MOVE_LEFT);
    let (enter, cancel) = (enter(w), cancel(w));
    match w.options_screen.main_chosen {
        EXIT => {
            if pressed.any(enter | cancel) {
                menu_sound(w, services, SOUND_CANCEL);
                set_step(w, LEAVE);
            }
        }
        CONTROLLER_ENTRY => {
            if pressed.any(enter) {
                menu_sound(w, services, SOUND_CONFIRM);
                fade::start_fade_out(w);
                set_step(w, ENTER_CONTROLLER);
            }
        }
        SCREEN_POSITION_ENTRY => {
            if pressed.any(enter) {
                menu_sound(w, services, SOUND_CONFIRM);
                fade::start_fade_out(w);
                set_step(w, ENTER_SCREEN_POSITION);
            }
        }
        BRIGHTNESS_ENTRY => {
            if pressed.any(enter) {
                menu_sound(w, services, SOUND_CONFIRM);
                // The title's and play's Brightness pictures are the same file, put in two places.
                w.options_screen.brightness_picture = Some(read_picture(w, services, BRIGHTNESS_FILE));
                fade::start_fade_out(w);
                set_step(w, ENTER_BRIGHTNESS);
            }
        }
        VIBRATION_ENTRY => {
            if either_way {
                menu_sound(w, services, SOUND_MOVE);
                // Vibration on is 128.
                w.options.vibration = ((w.options.vibration == 0) as u8) << 7;
            }
        }
        SPEAKER_ENTRY => {
            // (The Move sound with Haptic Off too, the row still: the Graphics page's rows that do not act now.)
            if either_way {
                menu_sound(w, services, SOUND_MOVE);
                if haptic_on(w) {
                    w.speaker_off = !w.speaker_off;
                }
            }
        }
        AUTO_LOAD_ENTRY => {
            if either_way {
                menu_sound(w, services, SOUND_MOVE);
                w.options.auto_load = !w.options.auto_load;
            }
        }
        SOUND_ENTRY => {
            // (Without Original's data set, Clear plays and the row stands: sound::original::give_set.)
            if either_way && crate::sound::original::can_play(w) {
                menu_sound(w, services, SOUND_MOVE);
                w.sound_original = !w.sound_original;
            }
        }
        MUSIC_VOLUME_ENTRY => {
            let volume = change_volume(w, services, w.options.music_volume as i32);
            let effects = w.options.effects_volume;
            set_volumes(w, services, volume, effects);
            w.options.music_volume = volume as u8;
        }
        GRAPHICS_ENTRY => {
            if pressed.any(enter) && w.states.steps[0] != ENTER_GRAPHICS {
                menu_sound(w, services, SOUND_CONFIRM);
                w.options_screen.graphics_chosen = 0;
                w.options_screen.graphics_before = 0;
                w.options_screen.graphics_first = 0;
                fade::start_fade_out(w);
                set_step(w, ENTER_GRAPHICS);
            }
        }
        EFFECTS_VOLUME_ENTRY => {
            let volume = change_volume(w, services, w.options.effects_volume as i32);
            // The effects take their new volume, the music keeps its own (a bug of the original fixed: it gave the
            // music the effects' volume each frame on this row, and kept it there on leaving from the row).
            let music = w.options.music_volume as i32;
            set_volumes(w, services, music, volume as u8);
            w.options.effects_volume = volume as u8;
        }
        _ => {}
    }
    if pressed.any(SHOULDERS) {
        if w.states.steps[0] == ENTER_EXTRA {
            return;
        }
        menu_sound(w, services, SOUND_CONFIRM);
        fade::start_fade_out(w);
        set_step(w, ENTER_EXTRA);
    }
    if w.states.steps[0] != ENTER_EXTRA
        && w.states.steps[0] != ENTER_GRAPHICS
        && w.options_screen.main_chosen != EXIT
        && !pressed.any(enter)
        && pressed.any(cancel)
    {
        menu_sound(w, services, SOUND_CANCEL);
        w.options_screen.highlight_time = 0;
        w.options_screen.main_chosen = EXIT;
        w.options_screen.main_first = main_first_shown(w);
    }
}

// ---- The main and extra options' draws ----

/// The Options picture over the whole screen.
fn draw_options_picture(w: &mut World, services: &mut Services<'_>) {
    let tex = w.options_screen.background.and_then(|n| w.files.picture(n));
    fade::draw_screen_picture(w, services.canvas, tex);
}

/// A volume bar of 16 notches, one per 8 of the volume: lit below it, dark above, a grey by its last 8 at it; each a
/// lighter frame and its face a pixel in. On the line whose top is `y` on the screen (its row's).
fn draw_volume_bar(links: &mut Links, y: i32, volume: u8) {
    // (From the screen's centre.)
    let row = y - 112;
    let level = volume as i32 / VOLUME_STEP;
    let level_grey = (volume as i32 & 7) * 12 + 64;
    for i in 0..NOTCHES {
        for j in [1, 0] {
            let v = if i < level {
                0xA0 + 0x40 * j
            } else if i > level {
                0x40 + 0x40 * j
            } else {
                level_grey + 0x40 * j
            };
            let (left, right) = (j + 24 + i * 6, 24 + i * 6 - j + 5);
            let (top, bottom) = (row + j, row + 13 - j);
            let corners = [Point { x: left, y: top }, Point { x: left, y: bottom }, Point { x: right, y: top }, Point { x: right, y: bottom }];
            links.link(overlay(BULLET_LAYER), Blend::Opaque, false, VOLUME_BAR, flat_quad(corners, grey(v)));
        }
    }
}

/// A flat quad at the game's corners (from the screen's centre); its canvas corners are made when it is added.
fn flat_quad(corners: [Point; 4], colour: Rgb) -> Shape {
    Shape::Flat { corners: Corners::Four(corners), rgb: colour }
}

/// A list's heading and entries, white, in the entries' layer: row `i` shows entry `label(i)` of `entries`.
fn draw_entries(
    w: &mut World,
    services: &mut Services<'_>,
    heading: (&[u8], i32),
    entries: &[Vec<u8>],
    (count, label): (i32, fn(i32) -> i32),
    top: i32,
) {
    text::set_string_colour(w, WHITE);
    text::set_string_position(w, heading.1, 20);
    text::set_string_layer(w, TEXT_LAYER);
    draw_string(w, services, heading.0, STRING_GLYPHS);
    for i in 0..count {
        text::set_string_position(w, 64, top + i * 16);
        text::set_string_layer(w, TEXT_LAYER);
        draw_string(w, services, &nth(entries, label(i)), STRING_GLYPHS);
    }
}

/// The game's own main list's entry shown on main row `row` (none: ours, the Graphics and Speaker rows): Exit and
/// Brightness as the game's, Controller to Haptic a row under, Auto Load to the effects' volume two (the Sound row on
/// the game's Sound entry, its label).
fn game_row(row: i32) -> Option<i32> {
    match row {
        GRAPHICS_ENTRY | SPEAKER_ENTRY => None,
        _ if row < GRAPHICS_ENTRY => Some(row),
        _ if row < SPEAKER_ENTRY => Some(row - 1),
        _ => Some(row - 2),
    }
}

/// The main list's first row shown: the Graphics page's rule (`graphics_page::first_in_view`), from where it stood
/// (`main_first`, kept as the chosen row moves: `main_options`).
pub(super) fn main_first_shown(w: &World) -> i32 {
    let o = &w.options_screen;
    graphics_page::first_in_view(o.main_first, o.main_chosen, MAIN_ENTRIES)
}

/// Main row `row`'s top on the screen while it is shown: at the Graphics page's places (`graphics_page::places`: from
/// play all 16 higher over the hint line), a row a step from the first shown.
pub(super) fn main_row_y(w: &World, row: i32) -> Option<i32> {
    let ((_, first_y, step), _) = graphics_page::places(w);
    let top = main_first_shown(w);
    (top..top + MAIN_SHOWN).contains(&row).then_some(first_y + (row - top) * step)
}

/// The label of main row `row`: the game's own entry (Vibration named Haptic), or ours (Graphics, Speaker).
fn main_label(w: &World, row: i32) -> Vec<u8> {
    match row {
        GRAPHICS_ENTRY => GRAPHICS_LABEL.to_vec(),
        SPEAKER_ENTRY => SPEAKER_LABEL.to_vec(),
        _ => match game_row(row) {
            Some(GAME_VIBRATION) => HAPTIC_LABEL.to_vec(),
            entry => nth(&w.data.options.main_entries, entry.unwrap_or(row)),
        },
    }
}

/// Haptic is on (the game's own vibration setting).
fn haptic_on(w: &World) -> bool {
    w.options.vibration != 0
}

/// A row's text colour: white, or (the Speaker row while Haptic is Off) the Graphics page's grey of a row that does
/// not act now.
fn row_colour(w: &World, row: i32) -> i32 {
    if row == SPEAKER_ENTRY && !haptic_on(w) { text::HALF_WHITE } else { WHITE }
}

/// The underline's length under each main row: the game's own, Haptic, Speaker and Graphics to their labels' end as
/// Version 1's Graphics row (Extra Options' 157 for "Weapon Control").
fn main_widths(w: &World) -> [i32; MAIN_ENTRIES as usize] {
    let past = 157 - brightness_rows::width(w, b"Weapon_Control");
    let own = |label: &[u8], inset: i32| inset + brightness_rows::width(w, label) + past;
    let m = MAIN_WIDTHS;
    [m[0], m[1], own(GRAPHICS_LABEL, 0), m[2], m[3], own(HAPTIC_LABEL, 0), own(SPEAKER_LABEL, SUB_ROW_IN), m[5], SOUND_WIDTH, m[6], m[7]]
}

fn draw_extra_entries(w: &mut World, services: &mut Services<'_>) {
    let data = w.data.clone();
    let count = w.options_screen.extra_entries;
    draw_entries(w, services, (&data.options.extra_heading, 86), &data.options.extra_entries, (count, |i| i), 64);
}

/// The main list: the game's heading and the rows shown, Vibration named Haptic, the Speaker row set in under it (grey
/// while Haptic is Off), Version 1's Graphics row under Brightness, in the game's font, at the Graphics page's places;
/// the arrows that say the list goes on above or below, as that page's.
fn draw_main_entries(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let data = w.data.clone();
    let ((heading, first_y, step), _) = graphics_page::places(w);
    text::set_string_colour(w, WHITE);
    text::set_string_position(w, 121, heading);
    text::set_string_layer(w, TEXT_LAYER);
    draw_string(w, services, &data.options.main_heading, STRING_GLYPHS);
    for row in 0..MAIN_ENTRIES {
        let Some(y) = main_row_y(w, row) else { continue };
        let label = main_label(w, row);
        let x = if row == SPEAKER_ENTRY { 64 + SUB_ROW_IN } else { 64 };
        text::set_string_colour(w, row_colour(w, row));
        text::set_string_position(w, x, y);
        text::set_string_layer(w, TEXT_LAYER);
        draw_string(w, services, &label, STRING_GLYPHS);
    }
    text::set_string_colour(w, WHITE);
    graphics_page::draw_more(w, links, (first_y, step), main_first_shown(w), MAIN_ENTRIES);
}

/// Which list's underline and bullets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Main,
    Extra,
    Graphics,
}

/// The highlight under the chosen entry, slid from the entry before, and a bullet beside each entry (the chosen one
/// lit): two triangles each for a frame and a face.
fn draw_highlight_and_bullets(w: &mut World, links: &mut Links, list: List) {
    let graphics_widths;
    let main_widths;
    // The entries' step: 16 (the game's; the Graphics page's the same). The main list and the Graphics page stand at
    // that page's places and show some of their rows, from `first` on (the list moves with the chosen row): a row's
    // bullet and line by its place among those shown.
    let ((_, first_y, step), _) = graphics_page::places(w);
    let moving = list != List::Extra;
    let step = if moving { step } else { 16 };
    let (top, count, widths, first): (i32, i32, &[i32], i32) = match list {
        List::Main => {
            main_widths = self::main_widths(w);
            (first_y - 114, MAIN_SHOWN, &main_widths, main_first_shown(w))
        }
        List::Extra => (-50, w.options_screen.extra_entries, &EXTRA_WIDTHS, 0),
        List::Graphics => {
            graphics_widths = graphics_page::line_widths(w);
            (first_y - 114, graphics_page::SHOWN, &graphics_widths, graphics_page::first_shown(w))
        }
    };
    let o = &mut w.options_screen;
    let (chosen, before) = match list {
        List::Main => (o.main_chosen, o.main_before),
        List::Extra => (o.extra_chosen, o.extra_before),
        List::Graphics => (o.graphics_chosen, o.graphics_before),
    };
    if o.highlight_time == 0 {
        // (The row before one the page no longer shows, a round from its first row to its last: from the nearest shown.)
        let place = |entry: i32| if moving { (entry - first).clamp(0, count - 1) } else { entry };
        let end = |entry: i32| Point {
            x: usize::try_from(entry).ok().and_then(|e| widths.get(e)).map_or(0, |&wd| wd) - 121,
            y: (place(entry) as u16 as i32) * step + top,
        };
        let (from, to) = (end(before), end(chosen));
        match list {
            List::Main => (o.main_from, o.main_to) = (from, to),
            List::Extra => (o.extra_from, o.extra_to) = (from, to),
            List::Graphics => (o.graphics_from, o.graphics_to) = (from, to),
        }
    }
    let (from, to) = match list {
        List::Main => (o.main_from, o.main_to),
        List::Extra => (o.extra_from, o.extra_to),
        List::Graphics => (o.graphics_from, o.graphics_to),
    };
    let alpha = maths::sin(&w.data, w.options_screen.highlight_time << 7) as i16 as i32;
    let slide = |a: i32, b: i32| a as i16 as i32 + (((b as i16 as i32) - (a as i16 as i32)) * alpha >> 12);
    let y = (slide(from.y, to.y) + 16) as i16 as i32;
    let line = [Point { x: -121, y }, Point { x: slide(from.x, to.x) as i16 as i32, y }];
    draw_highlight(links, line);
    let front = [(-120, 3), (-120, 15), (-108, 3), (-108, 15)];
    let back = [(-121, 2), (-121, 16), (-107, 2), (-107, 16)];
    for i in 0..count {
        let quad = |c: [(i32, i32); 4]| c.map(|(x, y)| Point { x, y: (top + y) as i16 as i32 + i * step });
        let inactive = i != chosen - first;
        draw_bullet(links, quad(front), false, inactive);
        draw_bullet(links, quad(back), true, inactive);
    }
}

/// The background's two grey bands, fading down at the top and up at the bottom, taken from the picture under them.
fn draw_background(links: &mut Links) {
    for i in 0..2 {
        let corners = [
            Point { x: -160, y: -112 + 224 * i },
            Point { x: -160, y: -96 + 168 * i },
            Point { x: 160, y: -112 + 224 * i },
            Point { x: 160, y: -96 + 168 * i },
        ];
        let colours = [grey(0x60), grey(0), grey(0x60), grey(0)];
        links.link(PICTURE_LAYER, Blend::Subtract, true, BAND, Shape::Shaded { corners: Corners::Four(corners), rgb: colours });
    }
}

/// The chosen entry's two flashing arrows, and the frame of the one the stick holds; `dy` lower on the screen, each
/// `out` further out (a value wider than the game's own: Haptic's).
fn draw_setting_arrows(w: &World, links: &mut Links, (arrows, frames): (&[[i16; 6]], &[[i16; 6]]), chosen: i32, (dy, out): (i32, i32)) {
    let (held, _, _, _) = pad(w);
    let (left, right) = (Point { x: -out, y: dy }, Point { x: out, y: dy });
    for (i, d) in [(0, left), (1, right)] {
        draw_arrow_moved(w, links, arrows, chosen * 2 + i, true, d);
    }
    if held.any(Buttons::MOVE_LEFT) {
        draw_arrow_moved(w, links, frames, chosen << 1, false, left);
    }
    if held.any(Buttons::MOVE_RIGHT) {
        draw_arrow_moved(w, links, frames, (chosen << 1) + 1, false, right);
    }
}

/// A two-way setting's text: its place and its text by the setting.
fn draw_two_way(w: &mut World, services: &mut Services<'_>, texts: &[Vec<u8>], y: i32, on: bool, x: (i32, i32), text: (i32, i32)) {
    text::set_string_position(w, if on { x.1 } else { x.0 }, y);
    draw_string(w, services, &nth(texts, if on { text.1 } else { text.0 }), SETTING_GLYPHS);
}

/// The extra options' settings, and the arrows of the chosen one.
fn draw_extra_settings(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let data = w.data.clone();
    let texts = &data.options.extra_settings;
    text::set_string_colour(w, WHITE);
    let chosen = w.options_screen.extra_chosen;
    if (chosen as u32) < EXTRA_ENTRIES as u32 {
        draw_setting_arrows(w, links, (&data.arrows.extra, &data.arrows.extra_frames), chosen, (0, 0));
    }
    for j in 0..w.options_screen.extra_entries {
        let y = 64 + 16 * j;
        let o = w.options.clone();
        match j {
            WEAPON_CONTROL_ENTRY => draw_two_way(w, services, texts, y, o.weapon_control != 0, (212, 217), (1, 0)),
            BLOOD_ENTRY => {
                let blood = w.options_screen.blood_chosen;
                match blood {
                    0 => text::set_string_position(w, 210, y),
                    1 | 2 => text::set_string_position(w, 214, y),
                    3 => text::set_string_position(w, 217, y),
                    _ => {}
                }
                draw_string(w, services, &nth(texts, blood + 2), SETTING_GLYPHS);
            }
            VIEW_CONTROL_ENTRY => draw_two_way(w, services, texts, y, o.view_reversed, (210, 206), (7, 8)),
            RETREAT_TURN_ENTRY => draw_two_way(w, services, texts, y, o.retreat_turn, (210, 206), (7, 8)),
            WALK_RUN_ENTRY => draw_two_way(w, services, texts, y, o.walk_run, (210, 206), (7, 8)),
            AUTO_AIM_ENTRY => draw_two_way(w, services, texts, y, o.auto_aim, (228, 226), (9, 10)),
            VIEW_MODE_ENTRY => draw_two_way(w, services, texts, y, o.self_view, (210, 200), (11, 12)),
            AMMO_ENTRY => {
                text::set_string_position(w, 230, y);
                draw_string(w, services, &nth(texts, o.more_ammo as i32 + 13), SETTING_GLYPHS);
            }
            _ => {}
        }
    }
}

/// The main options' settings (Haptic, Speaker, autoload, Sound) on their rows where shown, and the arrows of the chosen
/// one from Haptic on (the game's own, moved from the game's row to the chosen one's place; the Speaker row's
/// Haptic's).
fn draw_main_settings(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let data = w.data.clone();
    let texts = &data.options.main_settings;
    text::set_string_colour(w, WHITE);
    let chosen = w.options_screen.main_chosen;
    let y_of = |row: i32| main_row_y(w, row).unwrap_or(GAME_LIST_TOP + row * GAME_LIST_STEP);
    // On and Off where the game puts them; Haptic's On centred where they are, its arrows as far out as it is wider
    // than Off.
    let on_off = |row: i32, on: bool| (if on { 216 } else { 214 }, y_of(row), nth(texts, (!on) as i32));
    let off_width = brightness_rows::width(w, &nth(texts, 1));
    let haptic_width = brightness_rows::width(w, HAPTIC_LABEL);
    let wider = if haptic_on(w) { (haptic_width - off_width + 1) / 2 } else { 0 };
    if let Some(y) = main_row_y(w, chosen).filter(|_| (VIBRATION_ENTRY..MAIN_ENTRIES).contains(&chosen)) {
        let entry = game_row(chosen).unwrap_or(GAME_VIBRATION);
        let out = if chosen == VIBRATION_ENTRY { wider.max(0) } else { 0 };
        let dy = y - (GAME_LIST_TOP + entry * GAME_LIST_STEP);
        draw_setting_arrows(w, links, (&data.arrows.main, &data.arrows.main_frames), entry - GAME_VIBRATION, (dy, out));
    }
    let haptic = if haptic_on(w) {
        (214 + off_width / 2 - haptic_width / 2, y_of(VIBRATION_ENTRY), HAPTIC_LABEL.to_vec())
    } else {
        on_off(VIBRATION_ENTRY, false)
    };
    // Clear or Original centred where the game centred its Stereo (at 206).
    let sound_label = if w.sound_original { ORIGINAL_LABEL } else { CLEAR_LABEL };
    let centre = 206 + brightness_rows::width(w, &nth(texts, 2)) / 2;
    let sound = (centre - brightness_rows::width(w, sound_label) / 2, y_of(SOUND_ENTRY), sound_label.to_vec());
    let rows = [
        (VIBRATION_ENTRY, haptic),
        (SPEAKER_ENTRY, on_off(SPEAKER_ENTRY, !w.speaker_off)),
        (AUTO_LOAD_ENTRY, on_off(AUTO_LOAD_ENTRY, w.options.auto_load)),
        (SOUND_ENTRY, sound),
    ];
    for (row, (x, y, s)) in rows {
        if main_row_y(w, row).is_none() {
            continue;
        }
        text::set_string_colour(w, row_colour(w, row));
        text::set_string_position(w, x, y);
        draw_string(w, services, &s, SETTING_GLYPHS);
    }
    text::set_string_colour(w, WHITE);
}

// ---- The screen position ----

/// A frame of the screen position: the picture moved when the setting changed; fading in, then the stick moves the
/// picture by a pixel (within 11 across, 8 up and down), enter swaps the background (white or black, faded over 16
/// frames), cancel fades out and goes back. Drawn: the background, a red cross and a grid, the arrows and the
/// position.
fn screen_position_screen(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let (x, y) = (w.options.screen_x, w.options.screen_y);
    if x as i32 != w.options_screen.shown_x as i32 || y as i32 != w.options_screen.shown_y as i32 {
        fade::set_screen_position(w, x as i32, y as i32);
    }
    w.options_screen.shown_x = w.options.screen_x as i16;
    w.options_screen.shown_y = w.options.screen_y as i16;
    let step = w.states.steps[1];
    match step {
        0 | 1 => {
            if step == 0 {
                fade::start_fade_in(w);
                w.options_screen.background_shade = FULL_SHADE;
                set_screen_step(w, 1);
            }
            next_screen_step(w);
        }
        2 => {
            let (_, pressed, repeated, _) = pad(w);
            let o = &mut w.options;
            if repeated.any(Buttons::MOVE_UP) {
                o.screen_y = o.screen_y.wrapping_sub(1);
            }
            if repeated.any(Buttons::MOVE_DOWN) {
                o.screen_y = o.screen_y.wrapping_add(1);
            }
            if repeated.any(Buttons::MOVE_LEFT) {
                o.screen_x = o.screen_x.wrapping_sub(1);
            }
            if repeated.any(Buttons::MOVE_RIGHT) {
                o.screen_x = o.screen_x.wrapping_add(1);
            }
            o.screen_x = o.screen_x.clamp(-MOST_X, MOST_X);
            o.screen_y = o.screen_y.clamp(-MOST_Y, MOST_Y);
            let s = &w.options_screen;
            if o.screen_x as i32 != s.shown_x as i32 || o.screen_y as i32 != s.shown_y as i32 {
                menu_sound(w, services, SOUND_MOVE);
            }
            if pressed.any(enter(w)) && w.options_screen.background_shade == FULL_SHADE {
                w.options_screen.background_shade = 0;
                w.options_screen.inverted = w.options_screen.inverted.wrapping_add(1) & 1;
            }
            if pressed.any(cancel(w)) {
                menu_sound(w, services, SOUND_CANCEL);
                fade::start_fade_out(w);
                next_screen_step(w);
            }
        }
        3 => {
            if fade::faded_out(w) {
                fade::start_fade_in(w);
                set_step(w, LEAVE_SCREEN_POSITION);
                set_black_background(w);
                return;
            }
        }
        _ => {}
    }
    let o = &mut w.options_screen;
    o.background_shade = o.background_shade.wrapping_add(SHADE_STEP).clamp(0, FULL_SHADE);
    let shade = o.background_shade as u8;
    let background = match o.inverted {
        0 => Some(!shade),
        1 => Some(shade),
        _ => None,
    };
    if let Some(g) = background {
        o.clear = [g; 3];
    }
    // A tile at the game's place (from the screen's centre) and size.
    let mut tile = |colour: Rgb, x: i32, y: i32, width: i32, height: i32| {
        links.link(PICTURE_LAYER, Blend::Opaque, false, GRID, Shape::Fill { rect: Rect { x, y, width, height }, rgb: colour });
    };
    // The red cross: three lines across, three down.
    let red = rgb(255, 0, 0);
    for i in 0..6 {
        if i < 3 {
            tile(red, -160, -97 + 96 * i, 320, 2);
        } else {
            tile(red, -577 + 144 * i, -120, 2, 240);
        }
    }
    // The grid, every 16 pixels: 11 lines across, 17 down.
    let grid = grey(!background.unwrap_or(0) as i32);
    for i in 0..28 {
        if i < 11 {
            tile(grid, -160, -81 + 16 * i, 320, 2);
        } else {
            tile(grid, -305 + 16 * i, -120, 2, 240);
        }
    }
    draw_screen_position_arrows(w, links);
    draw_screen_position(w, services, links);
}

/// The screen position's four flashing arrows, and the frames of those the stick pushes.
fn draw_screen_position_arrows(w: &World, links: &mut Links) {
    let data = w.data.clone();
    let (held, pressed, _, _) = pad(w);
    for i in 0..4 {
        draw_arrow(w, links, &data.arrows.position, i, true);
    }
    let directions = [Buttons::MOVE_UP, Buttons::MOVE_DOWN, Buttons::MOVE_LEFT, Buttons::MOVE_RIGHT];
    for (i, d) in directions.into_iter().enumerate() {
        if pressed.any(d) || held.any(d) {
            draw_arrow(w, links, &data.arrows.position_frames, i as i32, false);
        }
    }
}

/// The frame of the picture's centre (a black rectangle with a light top and left and a grey bottom and right, moved
/// against the setting) and the position's numbers under it.
fn draw_screen_position(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let (sx, sy) = (w.options.screen_x as i32, w.options.screen_y as i32);
    let corners = [(-60, 40), (-60, 70), (60, 70), (60, 40)];
    let p = |(x, y): (i32, i32)| Point { x: x - sx, y: y - sy };
    // The four lines are dithered (the original's pixels: 240 and 128 under a fade of one level show as 231/239
    // and 115/123 along each line).
    for i in 0..4 {
        let v = if i < 2 { 240 } else { 128 };
        let line = Shape::Line { from: p(corners[i]), to: p(corners[(i + 1) & 3]), rgb: grey(v) };
        links.link(overlay(ARROW_LAYER), Blend::Opaque, true, POSITION_FRAME, line);
    }
    let quad = [0, 1, 3, 2].map(|i| p(corners[i]));
    links.link(overlay(ARROW_LAYER), Blend::Opaque, false, POSITION_FRAME, flat_quad(quad, grey(0)));
    let data = w.data.clone();
    text::set_string_position(w, 108 - sx, 162 - sy);
    draw_string(w, services, &data.options.position_x, SETTING_GLYPHS);
    text::draw_number(w, services.canvas, sx);
    text::set_string_position(w, 168 - sx, 162 - sy);
    draw_string(w, services, &data.options.position_y, SETTING_GLYPHS);
    text::draw_number(w, services.canvas, sy);
}

// ---- Brightness ----

/// A frame of Brightness: fading in, then the stick moves the Brightness (0-7), enter or cancel fades out and goes
/// back. Drawn: the picture, the lines, the arrows and the level. With Version 1's Black Level rows
/// (`brightness_rows`): they act first and keep what they take from the game; with Black Level On they draw the level
/// and the arrows, and the lines are a bar.
fn brightness_screen(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    if w.states.steps[1] == 0 {
        brightness_rows::begin(w);
    }
    brightness_rows::keep_icon(w, services);
    let (kept, given) = brightness_rows::control(w, services, w.states.steps[1] == 2);
    // Show the game (Version 1's): on the normal screen (the strips-only screen hidden: brightness_rows), or while
    // shown; not while Default runs.
    let rows = &w.options_screen.black_level_rows;
    if w.states.steps[1] == 2 && rows.default.is_none() && (!brightness_rows::strips_only(w) || show_game::shown(w)) {
        show_game::control(w, services, show_game::Page::Brightness);
    }
    match w.states.steps[1] {
        0 => set_screen_step(w, 1),
        1 => {
            fade::start_fade_in(w);
            set_screen_step(w, 2);
        }
        2 => {
            let (_, pressed, repeated, _) = pad(w);
            let (pressed, repeated) = (pressed.without(kept), repeated.without(kept) | given);
            if repeated.any(Buttons::MOVE_LEFT) && w.options.brightness != 0 {
                w.options.brightness -= 1;
                menu_sound(w, services, SOUND_MOVE);
            }
            if repeated.any(Buttons::MOVE_RIGHT) && w.options.brightness < BRIGHTEST {
                w.options.brightness += 1;
                menu_sound(w, services, SOUND_MOVE);
            }
            if pressed.any(enter(w) | cancel(w)) {
                let sound = if pressed.any(enter(w)) { SOUND_CONFIRM } else { SOUND_CANCEL };
                menu_sound(w, services, sound);
                if w.options_screen.pause.trip.is_some() && waits_for_programs(w) {
                    set_screen_step(w, WAIT_BRIGHTNESS);
                } else {
                    fade::start_fade_out(w);
                    next_screen_step(w);
                }
            }
        }
        WAIT_BRIGHTNESS => {
            if !waits_for_programs(w) {
                fade::start_fade_out(w);
                set_screen_step(w, 3);
            }
        }
        3 => {
            if fade::faded_out(w) && w.options_screen.pause.trip.is_some() {
                // From the pause: out of the Options to the pause (not while the window makes programs,
                // `waits_for_programs`: on the black until they are made).
                if !waits_for_programs(w) {
                    end_trip(w);
                    return;
                }
            } else if fade::faded_out(w) {
                fade::start_fade_in(w);
                set_step(w, LEAVE_BRIGHTNESS);
                set_black_background(w);
            }
        }
        _ => {}
    }
    // (With HDR's rows the picture, its instruction, sits one row higher: the seventh row's room. With HDR on, the
    // real picture of the game in the place of the instruction, the lines and the small pictures: brightness_rows.)
    let real = brightness_rows::real_picture(w);
    let tex = w.options_screen.brightness_picture.and_then(|n| w.files.picture(n)).filter(|_| !real);
    let up = brightness_rows::picture_up(w);
    fade::draw_screen_picture_up(w, services.canvas, tex, up);
    if !real {
        draw_brightness_lines(w, services, links);
    }
    if brightness_rows::game_arrows(w) {
        draw_brightness_arrows(w, links, kept);
    }
    if brightness_rows::game_level_text(w) {
        draw_brightness_level(w, services);
    }
    brightness_rows::draw(w, services, links);
}

/// The Brightness level, 0-7.
fn draw_brightness_level(w: &mut World, services: &mut Services<'_>) {
    let data = w.data.clone();
    text::set_string_colour(w, WHITE);
    text::set_string_position(w, 320 / 4, 190);
    draw_string(w, services, &data.options.brightness_level, NAME_GLYPHS);
    text::draw_number(w, services.canvas, w.options.brightness as i32);
}

/// The two flashing arrows, and the frame of the one the stick holds (but what the Black Level rows keep from the
/// game); none at rest (a bug of the original fixed: at rest it drew the frame before the first, the right arrow again
/// in steady cyan).
fn draw_brightness_arrows(w: &World, links: &mut Links, kept: Buttons) {
    let data = w.data.clone();
    let (held, _, _, _) = pad(w);
    let held = held.without(kept);
    let direction = if held.any(Buttons::MOVE_LEFT) {
        1
    } else if held.any(Buttons::MOVE_RIGHT) {
        2
    } else {
        0
    };
    for i in 0..2 {
        draw_arrow(w, links, &data.arrows.brightness, i, true);
    }
    if direction != 0 {
        draw_arrow(w, links, &data.arrows.brightness_frames, direction - 1, false);
    }
}

/// The 21 lines from the top of the lower picture down, in a grey that follows the Brightness; with Black Level On,
/// Version 1's short bar under the instruction (`brightness_rows::bar_y`).
fn draw_brightness_lines(w: &World, services: &Services<'_>, links: &mut Links) {
    let s = services.canvas.screen();
    let v = (w.options.brightness as i32 * 8 + 4) as u8 as i32;
    let (top, bottom) = if brightness_rows::as_bar(w) {
        let (top, bottom) = brightness_rows::bar_y(w);
        (top - s.height as i32 / 2, bottom - s.height as i32 / 2)
    } else {
        (-16, (s.height as i32 / 2 - 45) as i16 as i32)
    };
    for i in -10..=10 {
        let x = ((s.width as i32 - 64) / 20 * i) as i16 as i32;
        let (from, to) = (Point { x, y: top }, Point { x, y: bottom });
        links.link(PICTURE_LAYER, Blend::Opaque, false, BRIGHTNESS_LINE, Shape::Line { from, to, rgb: grey(v) });
    }
}

// ---- The highlight, the arrows, the bullets ----

/// The highlight line (white fading to gold) and a dark shadow fading up 16 pixels above it, taken from what is under
/// it. The line is level: its pixels from one end to the other, both included.
fn draw_highlight(links: &mut Links, line: [Point; 2]) {
    let (from, to) = (line[0], line[1]);
    let (left, right) = if from.x <= to.x { (from, to) } else { (to, from) };
    let (c_left, c_right) = if from.x <= to.x { (grey(176), rgb(160, 128, 64)) } else { (rgb(160, 128, 64), grey(176)) };
    let corners = [
        Point { x: left.x, y: left.y },
        Point { x: right.x + 1, y: left.y },
        Point { x: left.x, y: left.y + 1 },
        Point { x: right.x + 1, y: left.y + 1 },
    ];
    let shape = Shape::Shaded { corners: Corners::Four(corners), rgb: [c_left, c_right, c_left, c_right] };
    links.link(overlay(HIGHLIGHT_LAYER), Blend::Opaque, true, HIGHLIGHT, shape);
    let shadow = [Point { x: from.x, y: from.y - 16 }, from, Point { x: to.x, y: to.y - 16 }, to];
    let colours = [grey(0), grey(96), grey(0), grey(96)];
    links.link(overlay(HIGHLIGHT_LAYER), Blend::Subtract, true, HIGHLIGHT, Shape::Shaded { corners: Corners::Four(shadow), rgb: colours });
}

/// Arrow `i` of `table`: flashing (blue, the tip and the base turning cyan in turn over 128 frames of the game
/// state's time) or steady cyan.
fn draw_arrow(w: &World, links: &mut Links, table: &[[i16; 6]], i: i32, flashing: bool) {
    draw_arrow_moved(w, links, table, i, flashing, Point::default());
}

/// `draw_arrow`, moved by `d` on the screen.
fn draw_arrow_moved(w: &World, links: &mut Links, table: &[[i16; 6]], i: i32, flashing: bool, d: Point) {
    let Some(t) = usize::try_from(i).ok().and_then(|i| table.get(i)) else { return };
    let corners = [0, 1, 2].map(|k| Point { x: t[2 * k] as i32 + d.x, y: t[2 * k + 1] as i32 + d.y });
    draw_arrow_at(w, links, corners, flashing);
}

/// An arrow with its tip and base's two corners at `corners`, flashing or steady cyan (`draw_arrow`).
fn draw_arrow_at(w: &World, links: &mut Links, corners: [Point; 3], flashing: bool) {
    let time = (w.states.state_time as u32 % 128) as i32;
    let base = if time >= 32 {
        if time < 64 {
            32
        } else if time < 96 {
            96 - time
        } else {
            0
        }
    } else {
        time
    };
    let tip = if time >= 32 {
        if time < 64 {
            time - 32
        } else if time >= 96 {
            128 - time
        } else {
            32
        }
    } else {
        0
    };
    let colours = if flashing {
        // Blue, with green added 7 a step.
        [rgb(0, tip * 7, 255), rgb(0, base * 7, 255), rgb(0, base * 7, 255)]
    } else {
        [rgb(0, 240, 240); 3]
    };
    let shape = Shape::Shaded { corners: Corners::Three(corners), rgb: [colours[0], colours[1], colours[2], Rgb::default()] };
    links.link(overlay(ARROW_LAYER), Blend::Opaque, true, ARROW, shape);
}

/// A bullet as two shaded triangles: its frame (`border`) or its face, lit or (`inactive`) dim.
fn draw_bullet(links: &mut Links, quad: [Point; 4], border: bool, inactive: bool) {
    let colours = match (border, inactive) {
        (true, false) => [grey(255), rgb(160, 128, 64), grey(64)],
        (true, true) => [grey(128), rgb(40, 32, 16), grey(16)],
        (false, false) => [rgb(160, 128, 64), grey(255), grey(255)],
        (false, true) => [rgb(80, 64, 32), grey(160), grey(160)],
    };
    for i in 0..2 {
        let corners = match (border, i) {
            (true, 0) => [0, 1, 2].map(|k| quad[[0, 2, 3][k]]),
            (true, _) => [0, 1, 2].map(|k| quad[[0, 1, 3][k]]),
            (false, 0) => [0, 1, 2].map(|k| quad[[0, 1, 2][k]]),
            (false, _) => [0, 1, 2].map(|k| quad[[3, 1, 2][k]]),
        };
        let shape = Shape::Shaded { corners: Corners::Three(corners), rgb: [colours[0], colours[1], colours[2], Rgb::default()] };
        links.link(overlay(BULLET_LAYER), Blend::Opaque, true, BULLET, shape);
    }
}

/// Enter, cancel, action, aim and item must keep a button.
fn needs_a_button(action: i32) -> bool {
    action < SKIP || action == ACTION || action == AIM || action == ITEM
}

/// The 8-pixel font's record as the converter writes it: its atlas made final, glyphs 8 x 8, 32 a row, from `*`.
const SMALL_FONT_RECORD: &str = "font/small";

#[derive(Default)]
struct SmallFontRecord {
    atlas: SmallAtlas,
    per_row: u32,
    glyph_width: u32,
    glyph_height: u32,
    first: u8,
    widths: Vec<u8>,
}

#[derive(Default)]
struct SmallAtlas {
    width: u32,
    height: u32,
    texels: Vec<u8>,
}

impl engine::named::Named for SmallAtlas {
    fn visit(&mut self, v: &mut dyn engine::named::Visitor) {
        use engine::named::Field;
        self.width.visit_field("width", v);
        self.height.visit_field("height", v);
        self.texels.visit_field("texels", v);
    }
}

impl engine::named::Named for SmallFontRecord {
    fn visit(&mut self, v: &mut dyn engine::named::Visitor) {
        use engine::named::Field;
        self.atlas.visit_field("atlas", v);
        self.per_row.visit_field("per_row", v);
        self.glyph_width.visit_field("glyph_width", v);
        self.glyph_height.visit_field("glyph_height", v);
        self.first.visit_field("first", v);
        self.widths.visit_field("widths", v);
    }
}

impl engine::named::Record for SmallFontRecord {
    const KIND: &'static str = "font";
}

/// The 8-pixel font's record asked for once (from the Options' first frame, well before the controller screen, and
/// from the save screens', for the Hyper Blaster's power-up); once in, its atlas put on the GPU once. A record of
/// another shape than the names' draws expect is not used.
pub(crate) fn keep_small_font(w: &mut World, services: &mut Services<'_>) {
    if w.options_screen.small_font.is_some() {
        return;
    }
    let Some(id) = w.options_screen.small_font_load else {
        w.options_screen.small_font_load = Some(services.loads.request::<SmallFontRecord>(SMALL_FONT_RECORD));
        return;
    };
    if !services.loads.is_done(id) {
        return;
    }
    let Some(r) = services.loads.take::<SmallFontRecord>(id) else { return };
    let a = r.atlas;
    let shape = (r.per_row, r.glyph_width, r.glyph_height, r.first);
    if a.texels.len() != a.width as usize * a.height as usize * 4 || shape != (SMALL_PER_ROW as u32, SMALL_GLYPH as u32, SMALL_GLYPH as u32, SMALL_FIRST) {
        eprintln!("[options] an 8-pixel font of {} x {} ({shape:?}): not used", a.width, a.height);
        return;
    }
    let texels = a.texels.chunks_exact(4).map(|t| [t[0], t[1], t[2], t[3]]).collect();
    w.options_screen.small_font = Some(services.textures.add(engine::draw2d::Picture { width: a.width, height: a.height, texels }));
}

/// `s` in the 8-pixel font (capitals) from (`x`, `y`) of the screen's top left, each glyph's draw given to `put` at its
/// place from the screen's centre moved by `origin`: a glyph 8 pixels on, a space 8, `~` 8 back, a new line 8 down.
/// None before the font is on the GPU.
pub(crate) fn small_text(w: &World, origin: Point, x: i32, y: i32, s: &[u8], mut put: impl FnMut(Draw)) {
    let start = x - SMALL_CENTRE_X;
    let (mut x, mut y) = (start, y - SMALL_CENTRE_Y);
    for &c in s {
        match c {
            0 => break,
            b'_' | b' ' | b'\t' | 0x0B => x += SMALL_GLYPH,
            b'~' => x -= SMALL_GLYPH,
            b'\n' => {
                x = start;
                y += SMALL_GLYPH;
            }
            c => {
                if let Some(tex) = w.options_screen.small_font {
                    let glyph = c.to_ascii_uppercase() as i32 - SMALL_FIRST as i32;
                    let src = Rect { x: (glyph & (SMALL_PER_ROW - 1)) * SMALL_GLYPH, y: (glyph >> 5) * SMALL_GLYPH, width: SMALL_GLYPH, height: SMALL_GLYPH };
                    let dst = [(0, 0), (8, 0), (0, 8), (8, 8)].map(|(dx, dy)| Point { x: origin.x + x + dx, y: origin.y + y + dy });
                    let shape = Shape::Picture { tex, src, dst, tint: Tint::NONE };
                    put(Draw { layer: overlay(SMALL_TEXT_LAYER), blend: Blend::Opaque, dither: false, kind: SMALL_TEXT, shape });
                }
                x += SMALL_GLYPH;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;
    use engine::controller::PadFrame;
    use std::sync::Arc;

    /// The sound request for stereo (settings.rs `apply`'s).
    const STEREO: i32 = 2;

    fn services_and<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(std::path::Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(std::path::Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut services = Services {
            pace: &mut pace,
            loads: &mut loads,
            canvas: &mut canvas,
            textures: &mut textures,
            scene: &mut scene,
            mixer: None,
            settings: &mut settings,
            saves: &mut saves,
        };
        f(&mut services)
    }

    /// Three button layouts told apart: layout n has enter on SOUTH (n 0), NORTH (1), WEST (2), cancel on EAST.
    fn layouts() -> Vec<[Buttons; 14]> {
        [Buttons::SOUTH, Buttons::NORTH, Buttons::WEST]
            .into_iter()
            .map(|enter| {
                let mut l = [Buttons::NONE; 14];
                l[ENTER] = enter | Buttons::START;
                l[CANCEL] = Buttons::EAST;
                l[ACTION as usize] = Buttons::R1;
                l[AIM as usize] = Buttons::R2;
                l[ITEM as usize] = Buttons::L3;
                l[OPTION_ACTION as usize] = Buttons::SELECT;
                l
            })
            .collect()
    }

    /// A world in the Options from the title, the defaults set; each sound effect's note its number less the first's
    /// (so the sound keyed on is read back from its note).
    fn world(services: &mut Services<'_>) -> World {
        let mut data = crate::GameData::default();
        data.sine = (0..4096).map(|a| ((a as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0) as i16).collect();
        data.sound_effects =
            (0..64).map(|n| crate::data::SoundEffect { note: n as u8, ..Default::default() }).collect();
        data.default_controls = layouts();
        let mut w = World::new(Arc::new(data));
        settings::restore_defaults(&mut w, services);
        w.states.game_state = GameState::Options;
        w.states.previous = GameState::MainMenu;
        w.sound.requests.recording = true;
        w
    }

    /// One main pass as the app runs it (frame.rs's order), with `buttons` held, a frame after the last: a frame of a
    /// wait held; else the tick's top (once its step's frames are counted), the controller read, the Options' frame (a wait it asks for
    /// holds the rest of the frame until the wait is over), the fade, the file queue, the tick's end. The sound effect
    /// keyed on this frame (or none).
    fn frame(w: &mut World, services: &mut Services<'_>, buttons: Buttons) -> Option<i32> {
        services.loads.settle();
        w.sound.requests.key_on.note = -1;
        crate::clock::frame_passed(w, 1);
        if w.clock.wait_frames > 0 {
            w.clock.wait_frames -= 1;
            return None;
        }
        services.canvas.begin();
        if !std::mem::take(&mut w.clock.finish_held) {
            if crate::clock::counting(w) && !crate::clock::count_on(w) {
                return None;
            }
            crate::clock::top(w);
            w.states.state_time += 1;
            w.states.step_time += 1;
            w.files.new_frame();
            crate::input::read(w, &[PadFrame { buttons, ..PadFrame::default() }]);
            services.scene.clear();
        }
        update(w, services);
        if w.clock.wait_frames > 0 {
            w.clock.wait_frames -= 1;
            w.clock.finish_held = true;
            return None;
        }
        fade::update_fade(w, services);
        w.files.update(services.loads, services.textures);
        show_game::after_pass(w, services);
        crate::clock::end_tick(w);
        let note = w.sound.requests.key_on.note;
        (note >= 0).then_some(note as i32 + 1280)
    }

    /// Frames with nothing held until `done` (at most 5 seconds).
    fn until(w: &mut World, services: &mut Services<'_>, done: impl Fn(&World) -> bool) {
        let start = std::time::Instant::now();
        while !done(w) {
            assert!(start.elapsed().as_secs() < 5, "never reached: step {:?}", w.states.steps);
            frame(w, services, Buttons::NONE);
        }
    }

    /// A press on a list at rest (the highlight's slide over): its frame's sound, then the button let go.
    fn press(w: &mut World, services: &mut Services<'_>, buttons: Buttons) -> Option<i32> {
        until(w, services, |w| w.options_screen.highlight_time >= HIGHLIGHT_FRAMES - 1);
        let sound = frame(w, services, buttons);
        frame(w, services, Buttons::NONE);
        sound
    }

    fn at_main(w: &World) -> bool {
        w.states.steps[0] == MAIN
    }

    /// The 8-frame wait inside the entering frame (here with a fade-in running, as from the extra options): the
    /// fade not moved and no time step while it lasts; then that frame goes on with its own one-frame step, the main
    /// options set up at Exit, and the step after counts every frame passed (at most 4).
    #[test]
    fn the_wait_on_entering() {
        services_and(|services| {
            let mut w = world(services);
            fade::continue_fade(&mut w, true, false);
            w.fade.progress = 4096;
            // The step the tick before counted at its end: one frame.
            (w.clock.frames, w.clock.uncapped_frames) = (1, 1);
            for _ in 0..ENTRY_WAIT {
                frame(&mut w, services, Buttons::NONE);
                assert_eq!((w.states.steps[0], w.fade.progress), (ENTER_MAIN, 4096), "held: no setup, fade not moved");
            }
            frame(&mut w, services, Buttons::NONE);
            let one_frame = 4096 - w.fade.progress;
            assert!(one_frame > 0 && w.clock.frames == 1, "the entering frame's own one-frame step");
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.clock.frames, 4, "the step after the wait counts its frames, at most 4");
            assert!(4096 - w.fade.progress > 4 * one_frame, "the fade moves four frames' worth after the wait");
            assert_eq!((w.states.steps[0], w.options_screen.main_chosen, w.clock.min_frames), (MAIN, EXIT, 1));
            assert_eq!(w.options_screen.extra_entries, EXTRA_ENTRIES_LOCKED);
            assert_eq!(w.options_screen.ammo_settings, 1);
        });
    }

    /// Each main row's change and its sound: the cursor (1305) with wrap, Haptic (the game's vibration), the Speaker
    /// (only while Haptic is on: with Haptic Off the Move sound and the row still), autoload, the volumes in steps of
    /// 8 (and an error at the end, 1304), the effects' row leaving the music at its own volume (the original's bug
    /// fixed), cancel (1306) taking the cursor to Exit.
    #[test]
    fn the_main_rows() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            assert_eq!(press(&mut w, services, Buttons::UP), Some(SOUND_MOVE));
            assert_eq!(w.options_screen.main_chosen, EFFECTS_VOLUME_ENTRY, "up from Exit wraps to the last row (SE Volume)");
            assert_eq!(press(&mut w, services, Buttons::DOWN), Some(SOUND_MOVE));
            assert_eq!(w.options_screen.main_chosen, EXIT, "down from the last row wraps to Exit");
            for _ in 0..VIBRATION_ENTRY {
                press(&mut w, services, Buttons::DOWN);
            }
            assert_eq!(w.options_screen.main_chosen, VIBRATION_ENTRY);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.options.vibration, 0);

            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, SPEAKER_ENTRY);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert!(!w.speaker_off, "Haptic Off: the Speaker row still");
            press(&mut w, services, Buttons::UP);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.options.vibration, 128, "Haptic on is the game's vibration on");
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert!(w.speaker_off, "Haptic on: the Speaker Off");
            assert_eq!(w.options.vibration, 128, "the game's own setting untouched");
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert!(!w.speaker_off);

            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, AUTO_LOAD_ENTRY);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert!(w.options.auto_load);

            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, SOUND_ENTRY);
            let original = w.sound_original;
            assert_eq!(press(&mut w, services, Buttons::RIGHT), None, "without Original's data set the row stands (Clear plays)");
            assert_eq!(w.sound_original, original);
            w.sound.original_set = Some(Default::default());
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.sound_original, !original, "the Sound row: Clear or Original");
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.sound_original, original);
            assert!(!w.options.mono, "the game's own mono untouched");

            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, MUSIC_VOLUME_ENTRY);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.options.music_volume, 120);
            assert_eq!(w.sound.requests.option_music, 120);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.options.music_volume, 128);
            crate::sound::requests::take_made(&mut w);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_ERROR), "an error at the loudest");
            assert_eq!(crate::sound::requests::take_made(&mut w), [SOUND_ERROR]);
            assert_eq!(w.options.music_volume, 128);

            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.options.effects_volume, 120);
            // The effects take their new volume at once; the music keeps its own (the original gave it the effects').
            assert_eq!((w.options.music_volume, w.sound.requests.option_music, w.sound.requests.option_effects), (128, 128, 120));
            press(&mut w, services, Buttons::NONE);
            assert_eq!((w.sound.requests.option_music, w.sound.requests.option_effects), (128, 120), "still on the row");

            assert_eq!(press(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
            assert_eq!(w.options_screen.main_chosen, EXIT);
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CANCEL));
            until(&mut w, services, |w| w.states.game_state != GameState::Options);
            assert_eq!(w.states.game_state, GameState::MainMenu, "Exit leads back to the title");
            assert_eq!((w.sound.requests.option_music, w.sound.requests.option_effects), (128, 120), "left from the row");
        });
    }

    /// The game's Sound row out (the owner, Dec 4: the game always plays stereo), the Speaker row in under Haptic (Dec
    /// 11), the Remaster's Sound row in the game's Sound row's place and Graphics under Brightness (Dec 12): eleven rows;
    /// the row after Auto Load is Sound (Clear or Original, never the game's mono), then BGM Volume and SE Volume, the
    /// last; the cursor goes round eleven rows.
    #[test]
    fn the_sound_row_is_ours() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            for _ in 0..8 {
                press(&mut w, services, Buttons::DOWN);
            }
            assert_eq!(w.options_screen.main_chosen, 8);
            w.sound.original_set = Some(Default::default());
            let original = w.sound_original;
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!((w.sound_original, w.options.mono, w.options.music_volume), (!original, false, 128), "the row after Auto Load: Sound");
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!((w.options.music_volume, w.options.mono), (120, false), "then BGM Volume");
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.options.effects_volume, 120, "then SE Volume");
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, EXIT, "eleven rows: round to Exit");
            assert_eq!(press(&mut w, services, Buttons::UP), Some(SOUND_MOVE));
            assert_eq!(w.options_screen.main_chosen, 10, "up from Exit: SE Volume, the eleventh");
            assert!(!w.options.mono);
        });
    }

    /// Left for play while the window makes programs, the Options waits on its own screen (the words after half a
    /// second), the window told to ask no more behind it, and leaves the frame they are made; with none being made, and
    /// back to the title, it leaves at once as ever.
    #[test]
    fn the_way_out_to_play_waits_for_the_windows_programs() {
        services_and(|services| {
            let leave = |w: &mut World, services: &mut Services<'_>| {
                until(w, services, at_main);
                until(w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                assert_eq!(w.options_screen.main_chosen, EXIT);
                assert_eq!(frame(w, services, Buttons::SOUTH), Some(SOUND_CANCEL));
                assert_eq!(w.states.steps[0], LEAVE);
            };
            // From play, programs being made: the list stays.
            let mut w = world(services);
            w.states.previous = GameState::InGame;
            w.making = true;
            assert!(at_rest(&w));
            leave(&mut w, services);
            for _ in 0..=WAIT_WORDS_AFTER {
                frame(&mut w, services, Buttons::NONE);
                assert_eq!((w.states.steps[0], at_rest(&w)), (LEAVE, false));
            }
            assert!(w.leave_wait > WAIT_WORDS_AFTER, "the words are due: {} frames waited", w.leave_wait);
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.states.steps[0], at_rest(&w)), (LEAVE_MAIN, false));
            // The words gone, the list not back for the fade: the black fades out to play.
            while w.states.game_state == GameState::Options {
                assert!(services.canvas.draws().iter().all(|d| d.kind == fade::kinds::FADE), "the fade alone, {} frames waited", w.leave_wait);
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!((w.states.game_state, w.leave_wait), (GameState::InGame, 0));
            // A shorter wait (no words): the list stays and fades out as ever.
            let mut w = world(services);
            w.states.previous = GameState::InGame;
            w.making = true;
            leave(&mut w, services);
            frame(&mut w, services, Buttons::NONE);
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.states.steps[0], LEAVE_MAIN);
            frame(&mut w, services, Buttons::NONE);
            assert!(!draws_of(services, BULLET).is_empty(), "the list in its fade");
            // From play, nothing being made: out the frame after, as ever.
            let mut w = world(services);
            w.states.previous = GameState::InGame;
            leave(&mut w, services);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.states.steps[0], LEAVE_MAIN);
            // Back to the title: never waits, and the window goes on behind it.
            let mut w = world(services);
            w.making = true;
            leave(&mut w, services);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.states.steps[0], at_rest(&w)), (LEAVE_MAIN, true));
        });
    }

    /// Up or Down held on the Graphics page moves along the rows as on the game's own list: the press, then the game's
    /// repeat (the owner, Nov 30: "when I just hold it, it will go down or up... behaving like a normal menu").
    #[test]
    fn a_held_down_repeats_on_the_graphics_page() {
        services_and(|services| {
            let mut w = world(services);
            w.screen_lines = 720;
            until(&mut w, services, at_main);
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            let hold = |w: &mut World, services: &mut Services<'_>| {
                let moves = (0..90).filter(|_| frame(w, services, Buttons::DOWN) == Some(SOUND_MOVE)).count();
                frame(w, services, Buttons::NONE);
                until(w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                moves
            };
            let on_the_list = hold(&mut w, services);
            assert!(on_the_list >= 4, "the game's own list repeats: {on_the_list} moves in 90 frames");
            for _ in 0..12 {
                if w.options_screen.main_chosen == GRAPHICS_ENTRY {
                    break;
                }
                press(&mut w, services, Buttons::UP);
            }
            assert_eq!(w.options_screen.main_chosen, GRAPHICS_ENTRY);
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == GRAPHICS && w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            let look = w.picture;
            assert_eq!(w.options_screen.graphics_chosen, 0);
            let on_the_page = hold(&mut w, services);
            assert_eq!(on_the_page, on_the_list, "the page's rows move as the list's under the same hold");
            assert_eq!(w.options_screen.graphics_chosen, on_the_page as i32 % super::graphics_page::ROWS.len() as i32);
            // Left or Right held: the row's value one step, a new press only.
            let moves = (0..90).filter(|_| frame(&mut w, services, Buttons::RIGHT) == Some(SOUND_MOVE)).count();
            assert_eq!(moves, 1, "a held Right steps the value once");
            let _ = look;
        });
    }

    /// The Graphics page (Version 1's, the 3rd row, under Brightness): enter (1307) opens it through the fade; Original sets Resolution
    /// Look steps to Original (its rows) and Native (his); Resolution steps from Native through the levels below the screen;
    /// Screen Scale acts once below native; cancel (1306) goes back to the list on its Graphics row, the settings kept.
    #[test]
    fn the_graphics_page() {
        services_and(|services| {
            let mut w = world(services);
            w.screen_lines = 720;
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, GRAPHICS_ENTRY, "two Downs from Exit: Brightness, then Graphics");
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == GRAPHICS && w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            // Look (the first row): a game started with no settings is Native; Right to Original, Left back to Native.
            use engine::picture::Look;
            assert_eq!(w.picture.look(), Some(Look::Native));
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.look(), Some(Look::Original));
            assert_eq!(w.picture.resolution, engine::picture::Resolution::Times(1));
            press(&mut w, services, Buttons::LEFT);
            assert_eq!(w.picture.look(), Some(Look::Native));
            assert_eq!((w.picture.resolution, w.picture.color_look()), (engine::picture::Resolution::Native, engine::picture::ColorLook::Jitter));
            let up = |w: &mut World, services: &mut Services<'_>| {
                press(w, services, Buttons::UP);
                until(w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            };
            let down = |w: &mut World, services: &mut Services<'_>| {
                press(w, services, Buttons::DOWN);
                until(w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            };
            down(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 1, "down from Look to Frame Rate");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.window.frame_rate, engine::window::FrameRate::AtMost(240), "Frame Rate: Native, then at most 240");
            press(&mut w, services, Buttons::LEFT);
            assert_eq!(w.window.frame_rate, engine::window::FrameRate::Native, "and Native again");
            down(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 2, "down from Frame Rate to Screen Scale");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.scale, engine::picture::Scale::Original, "Screen Scale acts only below native");
            up(&mut w, services);
            up(&mut w, services);
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 1, "up from the first row wraps to Side");
            press(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.window.readout_side, engine::window::Side::Right, "Side is still while Performance is Off");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 2, "up from Side to Performance");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.window.readout, engine::window::Readout::FrameRate, "Performance: Off, then Frame Rate");
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.window.readout, engine::window::Readout::Off, "and Off again");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 3, "up from Performance to Grounding");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!((w.picture.grounding, w.picture.ground_way), (true, engine::looks::GroundWay::Contact), "Grounding: Native's Original, then Contact");
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!((w.picture.grounding, w.picture.ground_way), (true, engine::looks::GroundWay::Original), "and Original again");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 4, "up from Grounding to Lighting");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert!(!w.picture.lighting, "Lighting: Original");
            press(&mut w, services, Buttons::LEFT);
            assert!(w.picture.lighting, "and Native's Per-pixel (the Real lamp) again");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 5, "up from Lighting to Clear Maps");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert!(!w.picture.clear_maps, "Clear Maps off");
            press(&mut w, services, Buttons::LEFT);
            assert!(w.picture.clear_maps, "and on again");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, graphics_page::ROWS.len() as i32 - 6, "up from Clear Maps to Display");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.window.take(), (false, Some(true)), "Display asks the window for full screen");
            assert!(w.window.in_fullscreen);
            press(&mut w, services, Buttons::LEFT);
            assert_eq!(w.window.take(), (false, Some(false)), "and back out");
            // Steady 3D's rows (Version 1's): Textures still while Steady 3D is Off; Steady 3D steps Off, On and back.
            up(&mut w, services);
            press(&mut w, services, Buttons::RIGHT);
            assert!(w.picture.steady_textures, "Textures still while Steady 3D is Off");
            up(&mut w, services);
            up(&mut w, services);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.steady, engine::picture::Steady::On);
            press(&mut w, services, Buttons::LEFT);
            assert_eq!(w.picture.steady, engine::picture::Steady::Off);
            // Effects: its three values, round. Color Look: its three values, round.
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 8, "up from Steady 3D to Effects");
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.picture.effects, engine::picture::Effects::Dither, "Native's Original Fine (the owner's default, Nov 26), then Original Dither");
            assert_eq!(w.picture.look(), None, "Custom");
            // The third value (the owner, Nov 22): the original's dots with no second drawing; then round to Full Color.
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.effects, engine::picture::Effects::Fine);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.effects, engine::picture::Effects::Full);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.effects, engine::picture::Effects::Dither);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.effects, engine::picture::Effects::Fine);
            // Smooth (set in under Color Look): Native's On; Off reads Custom; On again.
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 7, "up from Effects to Smooth");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!((w.picture.smooth, w.picture.look()), (false, None), "Smooth Off: Custom");
            press(&mut w, services, Buttons::LEFT);
            assert_eq!((w.picture.smooth, w.picture.look()), (true, Some(Look::Native)));
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 6, "up from Smooth to Color Look");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.color_look(), engine::picture::ColorLook::OriginalDither, "Color Look: Original Dither");
            press(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.picture.color_look(), engine::picture::ColorLook::Full, "Full Color");
            press(&mut w, services, Buttons::RIGHT);
            assert!(w.picture.jitter.on, "and Jitter again");
            // Widescreen (the owner, Dec 11: directly under Resolution): its three values, round.
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 5, "up from Color Look to Widescreen");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.widescreen, engine::picture::Widescreen::On, "Widescreen: Off, then On");
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.picture.widescreen, engine::picture::Widescreen::ZoomMovies, "then Zoom Movies");
            press(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.picture.widescreen, engine::picture::Widescreen::Off, "and round to Off");
            up(&mut w, services);
            assert_eq!(w.options_screen.graphics_chosen, 4, "up from Widescreen to Resolution");
            press(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.picture.resolution, engine::picture::Resolution::Times(1));
            for _ in 0..graphics_page::ROWS.len() - 2 {
                down(&mut w, services);
            }
            assert_eq!(w.options_screen.graphics_chosen, 2, "down from Resolution through Grounding, Look and Frame Rate to Screen Scale");
            press(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.picture.scale, engine::picture::Scale::Sharpest);
            assert_eq!(press(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
            until(&mut w, services, |w| w.states.steps[0] == MAIN);
            assert_eq!(w.options_screen.main_chosen, GRAPHICS_ENTRY, "back on the Graphics row");
            assert_eq!((w.picture.resolution, w.picture.scale), (engine::picture::Resolution::Times(1), engine::picture::Scale::Sharpest));
        });
    }

    /// The Graphics page opened again after its list moved: the first Down takes the cursor to the second row and the
    /// list stays on its first eight, as on a page opened for the first time (the list moves the least that keeps the
    /// chosen row among the eight).
    #[test]
    fn the_graphics_page_opened_again_keeps_its_first_eight() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            let open = |w: &mut World, services: &mut Services<'_>| {
                press(w, services, Buttons::SOUTH);
                until(w, services, |w| w.states.steps[0] == GRAPHICS && w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            };
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(w.options_screen.main_chosen, GRAPHICS_ENTRY);
            open(&mut w, services);
            // Up from the first row: the last row chosen, the list on its last eight.
            press(&mut w, services, Buttons::UP);
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            let rows = graphics_page::ROWS.len() as i32;
            assert_eq!(graphics_page::first_shown(&w), rows - graphics_page::SHOWN);
            press(&mut w, services, Buttons::EAST);
            until(&mut w, services, |w| w.states.steps[0] == MAIN);
            open(&mut w, services);
            assert_eq!(graphics_page::first_shown(&w), 0, "opened again on its first eight");
            press(&mut w, services, Buttons::DOWN);
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            assert_eq!(w.options_screen.graphics_chosen, 1);
            assert_eq!(graphics_page::first_shown(&w), 0, "the first Down leaves the list on its first eight");
        });
    }

    /// The extra options: a shoulder button (1307) opens them; weapon control, the blood colour's four (right +1,
    /// left +3), a two-way row, the cursor's wrap over the 6 shown; cancel (1306) goes back through the wait.
    #[test]
    fn the_extra_rows() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            assert_eq!(press(&mut w, services, Buttons::L1), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == EXTRA);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.options.weapon_control, 0);
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!((w.options_screen.blood_chosen, w.options.blood_colour), (1, 2));
            press(&mut w, services, Buttons::LEFT);
            press(&mut w, services, Buttons::LEFT);
            assert_eq!((w.options_screen.blood_chosen, w.options.blood_colour), (3, 11));
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert!(w.options.view_reversed);
            press(&mut w, services, Buttons::UP);
            press(&mut w, services, Buttons::UP);
            press(&mut w, services, Buttons::UP);
            assert_eq!(w.options_screen.extra_chosen, 5, "up from the first wraps to the sixth");
            assert_eq!(press(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
            until(&mut w, services, |w| w.states.steps[0] == ENTER_MAIN);
            until(&mut w, services, at_main);
            assert_eq!(w.options_screen.main_chosen, EXIT);
        });
    }

    /// The Brightness arrows: both flashing; at rest nothing more (the original drew the right arrow again in steady
    /// cyan); held, the frame of the arrow held, steady.
    #[test]
    fn the_brightness_arrows() {
        let mut data = crate::GameData::default();
        data.arrows.brightness = vec![[1, 1, 1, 1, 1, 1], [2, 2, 2, 2, 2, 2]];
        data.arrows.brightness_frames = vec![[3, 3, 3, 3, 3, 3], [4, 4, 4, 4, 4, 4]];
        let mut w = World::new(Arc::new(data));
        w.input.pads = vec![crate::input::Pad::default()];
        let firsts = |w: &World| {
            let mut links = Links::default();
            draw_brightness_arrows(w, &mut links, Buttons::NONE);
            links.0.iter().map(|d| match d.shape {
                Shape::Shaded { corners: Corners::Three(c), .. } => c[0].x,
                _ => -1,
            }).collect::<Vec<_>>()
        };
        assert_eq!(firsts(&w), [1, 2], "at rest: the two flashing arrows alone");
        w.input.pads[0].held = Buttons::MOVE_LEFT;
        assert_eq!(firsts(&w), [1, 2, 3]);
        w.input.pads[0].held = Buttons::MOVE_RIGHT;
        assert_eq!(firsts(&w), [1, 2, 4]);
    }

    /// Version 1's Black Level rows: down to BLACK LEVEL (1305), right turns it Off (the level kept), Off has two rows
    /// (down wraps to LEVEL); On again, down to COLOR: right and left step the level's COLOR (held: the game's repeat),
    /// LEVEL's own value kept; up wraps; LEVEL takes right as the game; leaving keeps the rows' settings; each time the
    /// screen comes up LEVEL is chosen. The game's arrows and LEVEL text never (the strips-only screen hidden, Dec 4).
    #[test]
    fn the_black_level_rows() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            let chosen = |w: &World| w.options_screen.black_level_rows.chosen;
            assert!(w.black_level.on && !brightness_rows::game_arrows(&w) && !brightness_rows::game_level_text(&w));
            assert_eq!(frame(&mut w, services, Buttons::DOWN), Some(SOUND_MOVE));
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(chosen(&w), 1);
            assert_eq!(frame(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            for _ in 0..40 {
                frame(&mut w, services, Buttons::RIGHT);
            }
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.black_level.on, w.options.brightness), (false, 3), "one press, one change; the level kept");
            assert!(!brightness_rows::game_level_text(&w) && !brightness_rows::game_arrows(&w), "the strips-only screen hidden");
            frame(&mut w, services, Buttons::DOWN);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(chosen(&w), 0, "Off: LEVEL and BLACK LEVEL only");
            assert!(!brightness_rows::game_arrows(&w), "the rows' own LEVEL, as with Black Level On");
            frame(&mut w, services, Buttons::UP);
            frame(&mut w, services, Buttons::NONE);
            frame(&mut w, services, Buttons::LEFT);
            frame(&mut w, services, Buttons::NONE);
            assert!(w.black_level.on);
            for _ in 0..2 {
                frame(&mut w, services, Buttons::DOWN);
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!(chosen(&w), 3);
            assert_eq!(frame(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.black_level.colours[3], Some(51));
            for _ in 0..30 + 3 * 4 {
                frame(&mut w, services, Buttons::LEFT);
            }
            frame(&mut w, services, Buttons::NONE);
            // 42 frames held: the press, then repeats from the 30th frame on, every 3 (4).
            assert_eq!((w.black_level.colours[3], w.options.brightness), (Some(51 - 5), 3), "held: 30 frames, then every 3");
            w.black_level.colours[3] = Some(engine::black_level::COLOUR_RANGE.0);
            assert_eq!(frame(&mut w, services, Buttons::LEFT), None, "no sound past -50");
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.black_level.colours[3], Some(-50));
            frame(&mut w, services, Buttons::DOWN);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(chosen(&w), 0, "down from COLOR wraps to LEVEL");
            frame(&mut w, services, Buttons::RIGHT);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.options.brightness, w.black_level.colours), (4, [None, None, None, Some(-50), None, None, None, None]));
            frame(&mut w, services, Buttons::DOWN);
            frame(&mut w, services, Buttons::NONE);
            frame(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            assert_eq!((chosen(&w), w.black_level.colours[3]), (0, Some(-50)), "LEVEL chosen again; the settings kept");
            // Default (L1): the settings back, LEVEL 4 to 3 by the game's own step and sound; at 3 a lone Move.
            w.black_level.lit_places = false;
            assert_eq!(frame(&mut w, services, Buttons::L1), None);
            let sounds: Vec<_> = (0..12).filter_map(|_| frame(&mut w, services, Buttons::NONE)).collect();
            assert_eq!((w.options.brightness, sounds), (3, vec![SOUND_MOVE]));
            assert_eq!(w.black_level, engine::black_level::BlackLevel::default());
            w.black_level.on = false;
            assert_eq!(frame(&mut w, services, Buttons::L1), Some(SOUND_MOVE), "Default works with Black Level Off too");
            assert!(w.black_level.on && w.states.steps[0] == BRIGHTNESS, "and leaves nothing to the game");
        });
    }

    /// HDR's rows (on a screen that can show light above white, Black Level On): seven rows; HDR steps round OFF, DARK
    /// ROOM, LIT ROOM; HDR PEAK steps by 5 % (80 as stored) within 15-250 % and is skipped while HDR is Off, as AUTO ADJUST under it, whose press puts HDR PEAK back on 100 %; Default sets Version 1's
    /// OFF, 1600. Without such a screen the four rows as before.
    #[test]
    fn the_hdr_rows() {
        use engine::hdr::{Hdr, Profile};
        services_and(|services| {
            let mut w = world(services);
            w.hdr_screen = true;
            w.hdr.profile = Profile::DarkRoom;
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            let chosen = |w: &World| w.options_screen.black_level_rows.chosen;
            let step = |w: &mut World, services: &mut Services<'_>, b: Buttons| {
                let sound = frame(w, services, b);
                frame(w, services, Buttons::NONE);
                sound
            };
            step(&mut w, services, Buttons::UP);
            assert_eq!(chosen(&w), 6, "up from LEVEL: AUTO ADJUST");
            // AUTO ADJUST: a press (Right, Left, or the game's enter, which then does not leave the screen) puts HDR
            // PEAK on the screen's own level (1600: 100 %) and nothing else, and the row answers for a moment.
            let before = (w.hdr.profile, w.black_level);
            for press in [Buttons::RIGHT, Buttons::LEFT, Buttons::SOUTH] {
                w.hdr.peak = 560;
                assert_eq!(step(&mut w, services, press), Some(SOUND_MOVE));
                assert_eq!((w.hdr.peak, (w.hdr.profile, w.black_level)), (1600, before));
                assert!(w.options_screen.black_level_rows.adjusted > 0);
                assert!(w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2 && chosen(&w) == 6);
            }
            for _ in 0..70 {
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!(w.options_screen.black_level_rows.adjusted, 0, "the answer gone after its moment");
            step(&mut w, services, Buttons::UP);
            assert_eq!(chosen(&w), 5, "HDR PEAK");
            assert_eq!(step(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.hdr.peak, 1680, "a step of 5 %: 105 %");
            // Down to the lowest step, 15 % (240), and no lower.
            w.hdr.peak = 320;
            assert_eq!(step(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.hdr.peak, 240);
            assert_eq!(step(&mut w, services, Buttons::LEFT), None);
            assert_eq!(w.hdr.peak, 240);
            // A number off the steps (500, saved before) moves onto them at the first press.
            w.hdr.peak = 500;
            assert_eq!(step(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            assert_eq!(w.hdr.peak, 560);
            assert_eq!(step(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(step(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.hdr.peak, 400);
            w.hdr.peak = 1700;
            step(&mut w, services, Buttons::UP);
            assert_eq!(step(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(w.hdr.profile, Profile::Off);
            step(&mut w, services, Buttons::DOWN);
            assert_eq!(chosen(&w), 0, "HDR Off: HDR PEAK skipped");
            step(&mut w, services, Buttons::UP);
            step(&mut w, services, Buttons::RIGHT);
            step(&mut w, services, Buttons::RIGHT);
            assert_eq!(w.hdr.profile, Profile::LitRoom);
            frame(&mut w, services, Buttons::L1);
            for _ in 0..4 {
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!(w.hdr, Hdr { profile: Profile::Off, peak: 1600 });
            assert_eq!(w.hdr, Hdr::default());
            w.hdr_screen = false;
            frame(&mut w, services, Buttons::NONE);
            assert!(chosen(&w) <= 3, "no such screen: the four rows");
        });
    }

    /// The Brightness screen in two states (the owner, Dec 4): the normal screen with Black Level On and Off (the bar,
    /// the five small pictures, the rows, the hint line; the strips-only screen hidden: no full lines, no game LEVEL
    /// text); with HDR on the two real pictures (side by side across the screen's top, the same size, 4 apart) in the
    /// place of the instruction, the bar and the small pictures, for every row (LIT PLACES too); HDR Off: the normal
    /// screen again.
    #[test]
    fn the_brightness_screen_in_two_states() {
        use engine::hdr::Profile;
        services_and(|services| {
            let mut w = world(services);
            w.hdr_screen = true;
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            let step = |w: &mut World, services: &mut Services<'_>, b: Buttons| {
                frame(w, services, b);
                frame(w, services, Buttons::NONE);
            };
            // The normal screen: the five small pictures, the lines as the short bar.
            let normal = |w: &World, services: &Services<'_>, what: &str| {
                assert_eq!(services.canvas.views.len(), crate::previews::PIECES.len(), "{what}: the five small pictures");
                assert!(services.canvas.views.iter().all(|v| crate::previews::REAL.iter().all(|&(place, _)| v.scene as usize != place)), "{what}");
                let lines = draws_of(services, BRIGHTNESS_LINE);
                let (top, bottom) = brightness_rows::bar_y(w);
                assert!(!lines.is_empty(), "{what}: the bar");
                for d in &lines {
                    let Shape::Line { from, to, .. } = d.shape else { panic!("a line") };
                    assert_eq!((from.y, to.y), (top, bottom), "{what}: the short bar, never the full lines");
                }
                assert!(!brightness_rows::game_level_text(w) && !brightness_rows::game_arrows(w), "{what}");
            };
            frame(&mut w, services, Buttons::NONE);
            normal(&w, services, "Black Level On, HDR Off");
            step(&mut w, services, Buttons::DOWN);
            step(&mut w, services, Buttons::RIGHT);
            assert!(!w.black_level.on);
            normal(&w, services, "Black Level Off");
            step(&mut w, services, Buttons::LEFT);
            // HDR on: the two real pictures side by side across the top, for every row.
            w.hdr.profile = Profile::LitRoom;
            for row in 0..brightness_rows::count(&w) {
                w.options_screen.black_level_rows.chosen = row;
                frame(&mut w, services, Buttons::NONE);
                let views = &services.canvas.views;
                assert_eq!(views.len(), 2, "HDR on, row {row}: the two real pictures alone");
                for (view, (place, src)) in views.iter().zip(crate::previews::real()) {
                    assert_eq!((view.scene as usize, view.src), (place, src));
                    assert!(view.dst.y == 0 && view.dst.y + view.dst.height <= 92, "at the top, above the rows");
                }
                assert_eq!((views[0].dst.x, views[1].dst.x + views[1].dst.width), (0, 320), "across the top");
                assert_eq!((views[0].dst.width, views[1].dst.x - views[0].dst.x - views[0].dst.width), (views[1].dst.width, 4), "the same size, 4 apart");
                assert!(draws_of(services, BRIGHTNESS_LINE).is_empty(), "no lines under them");
            }
            w.options_screen.black_level_rows.chosen = 4;
            step(&mut w, services, Buttons::LEFT);
            step(&mut w, services, Buttons::LEFT);
            assert_eq!(w.hdr.profile, Profile::Off);
            normal(&w, services, "HDR Off again");
        });
    }

    /// Default (L1) brings back the picture the game starts with (the owner, Dec 4, decision 3c; review O66, F46, F96):
    /// with the packaged app's start (HDR LIT ROOM, each level's COLOR written: 50 at LEVEL 3), after the rows were
    /// changed, HDR is LIT ROOM again and COLOR 50 (before: HDR Off, and COLOR 37 once HDR was on again); with the
    /// game's own start (none carried: the Efficient game) Version 1's defaults as before. Black Level's amount in lit
    /// places, not a row here, is kept.
    #[test]
    fn default_brings_back_the_picture_the_game_starts_with() {
        use engine::hdr::{Hdr, Profile};
        let mut carried = engine::settings::Settings::default();
        carried.set("hdr", "lit");
        carried.set("hdr_peak", "1600");
        carried.set("black_level", "on");
        for (level, colour) in engine::black_level::COLOUR_BY_LEVEL.iter().enumerate() {
            carried.set(&format!("black_level.colour.{level}"), &colour.to_string());
        }
        for (start, hdr) in [(StartLook::from_settings(&carried), Profile::LitRoom), (StartLook::default(), Profile::Off)] {
            services_and(|services| {
                let mut w = world(services);
                w.start_look = start;
                (w.black_level, w.hdr, w.hdr_screen) = (start.black_level, start.hdr, true);
                w.black_level.lit_amount = 9;
                until(&mut w, services, at_main);
                press(&mut w, services, Buttons::DOWN);
                press(&mut w, services, Buttons::SOUTH);
                until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
                // The rows changed: COLOR at LEVEL 3, HDR, HDR PEAK, LIT PLACES.
                w.black_level.set_colour(3, 70, true);
                w.black_level.lit_places = false;
                w.hdr = Hdr { profile: Profile::DarkRoom, peak: 800 };
                frame(&mut w, services, Buttons::L1);
                for _ in 0..4 {
                    frame(&mut w, services, Buttons::NONE);
                }
                assert_eq!(w.hdr, Hdr { profile: hdr, peak: 1600 }, "HDR as the game starts");
                assert_eq!(w.black_level, engine::black_level::BlackLevel { lit_amount: 9, ..start.black_level });
                if hdr == Profile::Off {
                    assert_eq!(w.black_level.colour(3, true), engine::black_level::HDR_COLOUR, "Version 1's: the base");
                } else {
                    assert_eq!(w.black_level.colour(3, true), 50, "COLOR as it starts, with HDR in use");
                }
            });
        }
    }

    /// AUTO ADJUST's answer ("ADJUSTED 100 %") states the level its press put: HDR PEAK moved on the row above within
    /// the answer's moment takes the answer away (Dec 4 review, finding 3: it read "ADJUSTED 105 %"), as Default does.
    #[test]
    fn auto_adjusts_answer_goes_with_a_change_of_hdr_peak() {
        use engine::hdr::Profile;
        services_and(|services| {
            let mut w = world(services);
            w.hdr_screen = true;
            w.hdr.profile = Profile::LitRoom;
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            let step = |w: &mut World, services: &mut Services<'_>, b: Buttons| {
                frame(w, services, b);
                frame(w, services, Buttons::NONE);
            };
            let adjusted = |w: &World| w.options_screen.black_level_rows.adjusted;
            step(&mut w, services, Buttons::UP);
            step(&mut w, services, Buttons::SOUTH);
            assert!(w.hdr.peak == engine::hdr::PEAK_DEFAULT && adjusted(&w) > 0, "the answer");
            step(&mut w, services, Buttons::UP);
            step(&mut w, services, Buttons::RIGHT);
            assert_eq!((w.hdr.peak, adjusted(&w)), (1680, 0), "HDR PEAK moved: no answer of a level it no longer holds");
            step(&mut w, services, Buttons::DOWN);
            step(&mut w, services, Buttons::SOUTH);
            assert!(adjusted(&w) > 0);
            step(&mut w, services, Buttons::L1);
            assert_eq!(adjusted(&w), 0, "Default takes it away too");
        });
    }

    /// Brightness (enter 1307): right and left by one (1305) within 0-7, enter back; the screen position (1305 a
    /// move, within 11); the controller screen: a preset restored by enter (1307), a button bound to enter.
    #[test]
    fn the_screens() {
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            assert_eq!(frame(&mut w, services, Buttons::RIGHT), Some(SOUND_MOVE));
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.options.brightness, 4);
            w.options.brightness = 7;
            assert_eq!(frame(&mut w, services, Buttons::RIGHT), None, "no sound past 7");
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.options.brightness, 7);
            assert_eq!(frame(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, at_main);
            assert_eq!(w.options_screen.main_chosen, BRIGHTNESS_ENTRY);

            for _ in BRIGHTNESS_ENTRY..SCREEN_POSITION_ENTRY {
                press(&mut w, services, Buttons::DOWN);
            }
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == SCREEN_POSITION && w.states.steps[1] == 2);
            for _ in 0..12 {
                frame(&mut w, services, Buttons::RIGHT);
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!((w.options.screen_x, w.picture_offset.x), (11, 11), "held within 11");
            assert_eq!(frame(&mut w, services, Buttons::LEFT), Some(SOUND_MOVE));
            assert_eq!(frame(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
            until(&mut w, services, at_main);
            assert_eq!(w.options_screen.clear, [0; 3], "the background black again");

            press(&mut w, services, Buttons::UP);
            let textures = services.textures.len();
            assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.states.steps[0] == CONTROLLER_BUTTONS);
            assert_eq!(services.canvas.screen(), engine::draw2d::Screen { width: 320, height: 240 }, "the page's 320 x 240 while open");
            assert_eq!(services.textures.len(), textures + 1, "the controller's picture on the GPU");
            crate::sound::requests::take_made(&mut w);
            // Over to the Types, Type 2 restored; Circle to Exit, Circle again leaves.
            for b in [Buttons::LEFT, Buttons::DOWN, Buttons::SOUTH, Buttons::EAST, Buttons::EAST] {
                frame(&mut w, services, b);
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!(crate::sound::requests::take_made(&mut w), [SOUND_MOVE, SOUND_MOVE, SOUND_CONFIRM, SOUND_CANCEL, SOUND_CANCEL]);
            assert_eq!(w.options.controls[ENTER], Buttons::NORTH | Buttons::START, "layout 2 restored");
            until(&mut w, services, at_main);
            assert_eq!((services.canvas.screen(), services.textures.len()), (crate::FIRST_SCREEN, textures), "the canvas and the GPU as before");
        });
    }

    /// The Controller Config (the owner's "Controller and list"): the cursor on Enter at first; up to Option (the list
    /// scrolled), the touch pad taken from it (chosen by left and right from Option's first button); Map given the touch
    /// pad (chosen by its press); Run refused Action's last button (an error, nothing changed), the change dropped with
    /// Circle; Circle to Exit; a Type shown while the cursor is on it, kept by Cross; Exit leaves.
    #[test]
    fn the_controller_config() {
        fn tap(w: &mut World, services: &mut Services<'_>, buttons: Buttons) -> Vec<i32> {
            frame(w, services, buttons);
            frame(w, services, Buttons::NONE);
            crate::sound::requests::take_made(w)
        }
        services_and(|services| {
            let mut w = world(services);
            until(&mut w, services, at_main);
            for _ in 0..CONTROLLER_ENTRY {
                press(&mut w, services, Buttons::DOWN);
            }
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == CONTROLLER_BUTTONS);
            crate::sound::requests::take_made(&mut w);
            let (option, map, run) = (OPTION_ACTION as usize, 12, 6);
            assert_eq!(w.options.controls[option], Buttons::SELECT | Buttons::TOUCH_PAD, "the Types give the touch pad Select's action");
            assert_eq!(tap(&mut w, services, Buttons::UP), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(tap(&mut w, services, Buttons::RIGHT), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(w.options.controls[option], Buttons::SELECT, "the touch pad taken from Option");
            assert_eq!(tap(&mut w, services, Buttons::UP), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(tap(&mut w, services, Buttons::TOUCH_PAD), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(w.options.controls[map], Buttons::TOUCH_PAD, "the touch pad on Map");
            for _ in run..map {
                assert_eq!(tap(&mut w, services, Buttons::UP), [SOUND_MOVE]);
            }
            let controls = w.options.controls;
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(tap(&mut w, services, Buttons::R1), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_ERROR], "Action's only button");
            assert_eq!(w.options.controls, controls, "nothing changed");
            assert_eq!(tap(&mut w, services, Buttons::EAST), [SOUND_CANCEL]);
            assert!(tap(&mut w, services, Buttons::L3).is_empty(), "the left stick is never chosen");
            assert_eq!(tap(&mut w, services, Buttons::EAST), [SOUND_CANCEL]);
            assert_eq!(w.states.steps[0], CONTROLLER_BUTTONS, "on Exit, the screen still open");
            assert_eq!(tap(&mut w, services, Buttons::DOWN), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::DOWN), [SOUND_MOVE]);
            assert_eq!(w.options.controls, controls, "Type 2 shown, not kept");
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CONFIRM]);
            assert_eq!(w.options.controls[ENTER], Buttons::NORTH | Buttons::START, "Type 2 kept");
            assert_eq!(tap(&mut w, services, Buttons::UP), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::UP), [SOUND_MOVE]);
            assert_eq!(tap(&mut w, services, Buttons::SOUTH), [SOUND_CANCEL]);
            until(&mut w, services, at_main);
        });
    }

    /// The defaults restored: weapon control 1, Brightness 3, the first layout, vibration and volumes full, the normal
    /// blood colour; applied, the picture's place and the volumes.
    #[test]
    fn defaults_restored() {
        services_and(|services| {
            let mut w = world(services);
            let o = &mut w.options;
            (o.weapon_control, o.brightness, o.vibration, o.music_volume, o.effects_volume, o.blood_colour) = (0, 6, 0, 8, 16, 5);
            o.controls = [Buttons::NONE; 14];
            o.screen_x = 4;
            o.screen_y = -2;
            settings::restore_defaults(&mut w, services);
            let o = &w.options;
            assert_eq!((o.weapon_control, o.brightness, o.vibration, o.music_volume, o.effects_volume, o.blood_colour), (1, 3, 128, 128, 128, 0));
            let pad = |l: [Buttons; 14]| l.map(|b| if b.any(Buttons::SELECT) { b | Buttons::TOUCH_PAD } else { b });
            assert_eq!(o.controls, pad(layouts()[0]), "the touch pad with Select");
            assert_eq!((w.picture_offset.x, w.picture_offset.y), (4, -2), "applied: the picture's place");
            assert_eq!(crate::sound::requests::take_made(&mut w), [STEREO], "applied: stereo asked for");
            let data = w.data.clone();
            settings::restore_controls(&mut w.options, &data, 1);
            assert_eq!(w.options.controls, pad(layouts()[1]));
            w.options.music_volume = 40;
            settings::restore_defaults(&mut w, services);
            assert_eq!((w.options.music_volume, w.sound.requests.option_music, w.picture_offset.x, w.picture_offset.y), (128, 128, 4, -2));
            assert_eq!(crate::sound::requests::take_made(&mut w), [STEREO], "stereo asked for");
        });
    }
    /// The save screens' 8-pixel font: the name `Step L` as capitals, glyph `c - '*'` from its row of 32 (S 41, T 42,
    /// E 27, P 38, L 34), each 8 x 8 and 8 pixels on, the space 8; from (96, 22) of the screen's top left, the game's
    /// places counting from its centre; none before the font is on the GPU.
    #[test]
    fn small_text_glyphs() {
        services_and(|services| {
            let mut w = world(services);
            let mut draws = Vec::new();
            small_text(&w, Point { x: 0, y: 0 }, 96, 22, b"Step L", |d| draws.push(d));
            assert!(draws.is_empty(), "none before the font is in");
            w.options_screen.small_font = Some(engine::draw2d::TexId(7));
            small_text(&w, Point { x: 0, y: 0 }, 96, 22, b"Step L", |d| draws.push(d));
            let glyphs: Vec<(Rect, [Point; 4])> = draws
                .iter()
                .map(|d| match d.shape {
                    Shape::Picture { tex, src, dst, .. } => {
                        assert_eq!((tex, d.kind), (engine::draw2d::TexId(7), SMALL_TEXT));
                        (src, dst)
                    }
                    _ => panic!("a glyph is a picture"),
                })
                .collect();
            assert_eq!(glyphs.len(), 5);
            let src = |g: i32| Rect { x: (g % 32) * 8, y: (g / 32) * 8, width: 8, height: 8 };
            let (x0, y0) = (96 - 160, 22 - 112);
            for (i, (g, dx)) in [(41, 0), (42, 8), (27, 16), (38, 24), (34, 40)].into_iter().enumerate() {
                assert_eq!(glyphs[i].0, src(g), "letter {i}'s glyph");
                let (x, y) = (x0 + dx, y0);
                assert_eq!(glyphs[i].1, [(0, 0), (8, 0), (0, 8), (8, 8)].map(|(a, b)| Point { x: x + a, y: y + b }), "letter {i}'s place");
            }
        });
    }

    /// The Screen Position frame's four lines are dithered (light top and left 240, grey bottom and right 128); its
    /// black rectangle is not.
    #[test]
    fn screen_position_frame_lines_dithered() {
        services_and(|services| {
            let mut w = world(services);
            let mut links = Links::default();
            draw_screen_position(&mut w, services, &mut links);
            let frame: Vec<&Draw> = links.0.iter().filter(|d| d.kind == POSITION_FRAME).collect();
            let lines: Vec<(bool, Rgb)> = frame
                .iter()
                .filter_map(|d| match d.shape {
                    Shape::Line { rgb, .. } => Some((d.dither, rgb)),
                    _ => None,
                })
                .collect();
            assert_eq!(lines, [240, 240, 128, 128].map(|v| (true, grey(v))).to_vec());
            assert!(frame.iter().any(|d| !matches!(d.shape, Shape::Line { .. }) && !d.dither), "the black rectangle");
        });
    }

    // ---- Show the game (show_game.rs) ----

    /// A world in play's last step, kept as play keeps it (its scene with a blur and a question to its picture, its 2D
    /// draws with the grey at Level 3, the place's grey whole), then in the Options from play; Select free (the test
    /// layouts give it to the options button: here none), the game's font's widths.
    fn world_from_play(services: &mut Services<'_>) -> World {
        let mut w = world(services);
        w.options.controls[OPTION_ACTION as usize] = Buttons::NONE;
        w.text.widths = crate::text::tests::WIDTHS.to_vec();
        w.text.font = Some(engine::draw2d::TexId(99));
        w.states.game_state = GameState::InGame;
        w.states.play_state = crate::PlayState::Gameplay;
        w.environment.current.brightness = 4096;
        let scene = &mut *services.scene;
        scene.camera.screen = [320.0, 224.0];
        scene.screen_effects = true;
        scene.place = "map1_s00".into();
        scene.blur = Some(engine::scene::Blur { level: 127 });
        scene.sight = Some(engine::scene::Probe { place: [1.0, 2.0, 3.0] });
        scene.environment.brightness = 28.0 / 255.0;
        services.canvas.begin();
        crate::map::lay_grey(28, services.canvas);
        services.canvas.add(Draw { layer: 3, blend: Blend::Add, dither: false, kind: DrawKind(151), shape: Shape::Fill { rect: Rect { x: 1, y: 2, width: 3, height: 4 }, rgb: grey(9) } });
        show_game::after_pass(&mut w, services);
        services.scene.clear();
        w.states.game_state = GameState::Options;
        w.states.previous = GameState::InGame;
        w
    }

    /// The pause's Graphics page left with the option button (a player who gave the Option action a button): the
    /// trip from the pause ends as cancel ends it, back in the pause on the row that opened it. (It went on to play with
    /// the trip still set: the next Options from play opened on this page and ended in the pause.) The Options opened
    /// from play after it come up on their list.
    #[test]
    fn the_option_button_ends_the_pauses_trip() {
        services_and(|services| {
            let mut w = world_from_play(services);
            w.options.controls[OPTION_ACTION as usize] = Buttons::SELECT;
            pause_trip(&mut w, pause_menu::GRAPHICS);
            until(&mut w, services, |w| w.states.steps[0] == GRAPHICS);
            assert_eq!(press(&mut w, services, Buttons::SELECT), Some(SOUND_CANCEL));
            until(&mut w, services, |w| w.states.game_state != GameState::Options);
            assert_eq!((w.states.game_state, w.states.play_state), (GameState::InGame, crate::PlayState::Paused), "back in the pause");
            assert_eq!((w.options_screen.pause.trip, w.options_screen.pause.returning), (None, Some(pause_menu::GRAPHICS)), "the trip over");
            // The Options from play, by the option button: the list.
            w.states.game_state = GameState::Options;
            w.states.previous = GameState::InGame;
            until(&mut w, services, |w| w.states.steps[0] != ENTER_MAIN);
            assert_eq!(w.states.steps[0], MAIN, "the list, not the Graphics page");
        });
    }

    /// Show the game on the pause's Graphics page, left while the window makes programs (third review, Dec 2):
    /// the page's wait is the page still (`show_game` `page_of`), so the game stays shown through the wait, its band
    /// until the words come, the words then alone over it, and through the fade out to the pause, as when nothing is
    /// being made. (The wait's step was no page of Show the game's: the game dropped out on the press, the whole page
    /// in its place.)
    #[test]
    fn the_game_stays_shown_while_the_graphics_page_waits() {
        services_and(|services| {
            let mut w = world_from_play(services);
            pause_trip(&mut w, pause_menu::GRAPHICS);
            until(&mut w, services, |w| w.states.steps[0] == GRAPHICS);
            assert_eq!(press(&mut w, services, Buttons::SELECT), Some(SOUND_CONFIRM));
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            assert!(show_game::shown(&w) && services.scene.has_view());
            w.making = true;
            assert_eq!(frame(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
            for waited in 0..=WAIT_WORDS_AFTER + 2 {
                assert_eq!(w.states.steps[0], WAIT_GRAPHICS);
                assert!(show_game::shown(&w) && services.scene.has_view(), "the game still shown, {waited} frames into the wait");
                assert!(draws_of(services, BULLET).is_empty() && draws_of(services, BACKGROUND).is_empty(), "the page's own draws off");
                // The band until the words are due, then the words alone (the band off, play's own 2D under them).
                assert_eq!(draws_of(services, DrawKind(33)).len(), if w.leave_wait > WAIT_WORDS_AFTER { 0 } else { 2 });
                assert_eq!(draws_of(services, DrawKind(151)).len(), 1, "play's 2D");
                frame(&mut w, services, Buttons::NONE);
            }
            // Made: the fade out to the pause, from the game (the words gone, the band not back after them).
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.states.steps[0], LEAVE_GRAPHICS);
            while w.states.game_state == GameState::Options {
                assert!(show_game::shown(&w) && services.scene.has_view(), "the game shown through the fade");
                assert!(draws_of(services, DrawKind(33)).is_empty() && draws_of(services, fade::kinds::TEXT).is_empty(), "the game alone in the fade");
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!((w.states.play_state, w.options_screen.pause.returning), (crate::PlayState::Paused, Some(pause_menu::GRAPHICS)));
            assert!(!show_game::shown(&w), "hidden once the Options is left");
        });
    }

    /// The pause's Brightness screen left while the window makes programs (third review, Dec 2): the wait's words stand
    /// alone, the screen's five small pictures taken off with its draws (they are views laid over the finished picture:
    /// left on, they covered the words); once the programs are made the words leave and the black fades out to the
    /// pause, the screen not back for the fade (it came back whole and faded: seen a moment after the words).
    #[test]
    fn the_brightness_screens_wait_has_its_words_alone() {
        services_and(|services| {
            let mut w = world_from_play(services);
            pause_trip(&mut w, pause_menu::BRIGHTNESS);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            frame(&mut w, services, Buttons::NONE);
            assert!(w.black_level.on && services.canvas.views.len() == 5, "Black Level On: the five small pictures");
            w.making = true;
            assert_eq!(frame(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            for _ in 0..WAIT_WORDS_AFTER {
                assert_eq!((w.states.steps[1], services.canvas.views.len()), (WAIT_BRIGHTNESS, 5), "the screen as it is, {} frames waited", w.leave_wait);
                frame(&mut w, services, Buttons::NONE);
            }
            assert!(w.leave_wait > WAIT_WORDS_AFTER);
            assert!(services.canvas.views.is_empty(), "no small picture over the words");
            let glyphs = draws_of(services, fade::kinds::TEXT);
            assert!(!glyphs.is_empty(), "the words");
            for g in &glyphs {
                let Shape::Picture { dst, .. } = g.shape else { panic!("a glyph") };
                assert!(dst.iter().all(|p| (WAIT_WORDS_Y..=WAIT_WORDS_Y + 16).contains(&p.y)), "the words' line alone: {dst:?}");
            }
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.states.steps[1], 3, "made: the fade out");
            while w.states.game_state == GameState::Options {
                assert!(services.canvas.views.is_empty() && services.canvas.draws().iter().all(|d| d.kind == fade::kinds::FADE), "the screen not back for the fade");
                frame(&mut w, services, Buttons::NONE);
            }
            assert_eq!((w.states.play_state, w.leave_wait), (crate::PlayState::Paused, 0), "the pause");
        });
    }

    /// The wait for the window's programs looked at again where the fade ends (third review, Dec 2): a row changed in
    /// the very frame of the press that leaves (the window asks its programs in that frame's picture, after the press
    /// was read), on each way out to play: the pause's Graphics page, its Brightness screen, the list. The screen fades
    /// as ever, then the Options stays on the black while they are made (before: it handed over to play, whose scene
    /// was held there without a word), the words in front of the fade after half a second, and leaves the frame they
    /// are made.
    #[test]
    fn a_change_in_the_frame_of_leaving_waits_on_the_black() {
        services_and(|services| {
            // The Options still up on its black, the fade whole, the words in front of it once they are due.
            let waits = |w: &mut World, services: &mut Services<'_>, step: (i32, i32)| {
                until(w, services, fade::faded_out);
                for waited in 0..WAIT_WORDS_AFTER + 5 {
                    frame(w, services, Buttons::NONE);
                    assert_eq!((w.states.game_state, w.states.steps[0], w.states.steps[1]), (GameState::Options, step.0, step.1), "{waited} frames on the black");
                    assert!(fade::faded_out(w) && !at_rest(w));
                }
                assert!(w.leave_wait > WAIT_WORDS_AFTER);
                let fade_layer = draws_of(services, fade::kinds::FADE)[0].layer;
                let glyphs = draws_of(services, fade::kinds::TEXT);
                assert!(!glyphs.is_empty() && glyphs.iter().all(|g| g.layer < fade_layer), "the words alone, in front of the fade");
                assert!(services.canvas.views.is_empty());
            };
            // The pause's Graphics page: Right and cancel in one frame.
            let mut w = world_from_play(services);
            pause_trip(&mut w, pause_menu::GRAPHICS);
            until(&mut w, services, |w| w.states.steps[0] == GRAPHICS && w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            frame(&mut w, services, Buttons::RIGHT | Buttons::EAST);
            assert_eq!(w.states.steps[0], LEAVE_GRAPHICS, "nothing being made at the press: the fade at once");
            w.making = true;
            waits(&mut w, services, (LEAVE_GRAPHICS, 0));
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.states.game_state, w.states.play_state, w.leave_wait), (GameState::InGame, crate::PlayState::Paused, 0), "made: the pause");
            assert_eq!((w.options_screen.pause.trip, w.options_screen.pause.returning), (None, Some(pause_menu::GRAPHICS)));
            // The pause's Brightness screen.
            let mut w = world_from_play(services);
            pause_trip(&mut w, pause_menu::BRIGHTNESS);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            assert_eq!(frame(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
            assert_eq!(w.states.steps[1], 3);
            w.making = true;
            waits(&mut w, services, (BRIGHTNESS, 3));
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.states.game_state, w.states.play_state, w.options_screen.pause.returning), (GameState::InGame, crate::PlayState::Paused, Some(pause_menu::BRIGHTNESS)));
            // The list's way out.
            let mut w = world_from_play(services);
            until(&mut w, services, at_main);
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            frame(&mut w, services, Buttons::SOUTH);
            frame(&mut w, services, Buttons::NONE);
            assert_eq!(w.states.steps[0], LEAVE_MAIN);
            w.making = true;
            waits(&mut w, services, (LEAVE_MAIN, 0));
            w.making = false;
            frame(&mut w, services, Buttons::NONE);
            assert_eq!((w.states.game_state, w.leave_wait), (GameState::InGame, 0));
        });
    }

    /// The step's draws of `kind`.
    fn draws_of(services: &Services<'_>, kind: DrawKind) -> Vec<Draw> {
        services.canvas.draws().iter().filter(|d| d.kind == kind).copied().collect()
    }

    /// Show the game on the list, from play: Select shows play's last step again (its scene without what lays an older
    /// picture or asks of the picture, its 2D, its grey at the Level now) with the list's draws taken off and the band
    /// drawn, the chosen row on the band's line; Up and Down still step the list; LEVEL changed, the grey follows; Select
    /// again: the list back. A page change hides it; from the title, or with Select the player's enter, nothing.
    #[test]
    fn show_the_game_on_the_list() {
        services_and(|services| {
            let mut w = world_from_play(services);
            until(&mut w, services, at_main);
            assert!(!show_game::shown(&w) && !services.scene.has_view());
            assert_eq!(press(&mut w, services, Buttons::SELECT), Some(SOUND_CONFIRM));
            assert!(show_game::shown(&w));
            let scene = services.scene.clone();
            assert!(scene.has_view() && scene.screen_effects && scene.place == "map1_s00");
            assert_eq!((scene.blur, scene.sight), (None, None), "nothing of an older picture, no question");
            assert_eq!(scene.environment.brightness, 28.0 / 255.0);
            assert_eq!(draws_of(services, DrawKind(151)).len(), 1, "play's 2D");
            let greys = draws_of(services, crate::map::GREY);
            assert!(matches!(greys[..], [Draw { shape: Shape::Shaded { rgb, .. }, .. }] if rgb[0] == grey(28)), "the grey once, at Level 3");
            for kind in [BACKGROUND, BULLET, HIGHLIGHT, BAND, fade::kinds::PICTURE] {
                assert!(draws_of(services, kind).is_empty(), "the list's own draws off: {kind:?}");
            }
            assert_eq!(draws_of(services, DrawKind(33)).len(), 2, "the band's two blacks");
            // Every glyph (the row's, the hint's, "n/N") inside the band.
            let glyphs = draws_of(services, fade::kinds::TEXT);
            assert!(!glyphs.is_empty());
            for g in &glyphs {
                let Shape::Picture { dst, .. } = g.shape else { panic!("a glyph") };
                assert!(dst.iter().all(|p| (24..=296).contains(&p.x) && (184..=224).contains(&p.y)), "{dst:?}");
            }
            // Down to BGM Volume: its bar and arrows on the band's line, inside the band.
            for _ in 0..MUSIC_VOLUME_ENTRY {
                press(&mut w, services, Buttons::DOWN);
            }
            until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
            assert_eq!(w.options_screen.main_chosen, MUSIC_VOLUME_ENTRY);
            let bar = draws_of(services, VOLUME_BAR);
            assert_eq!(bar.len(), 2 * NOTCHES as usize, "one bar, the row's");
            for d in bar.iter().chain(&draws_of(services, ARROW)) {
                let (Shape::Flat { corners, .. } | Shape::Shaded { corners, .. }) = d.shape else { panic!("{d:?}") };
                let ps: Vec<Point> = match corners {
                    Corners::Three(c) => c.to_vec(),
                    Corners::Four(c) => c.to_vec(),
                };
                assert!(ps.iter().all(|p| (24..=296).contains(&p.x) && (184..=224).contains(&p.y)), "{d:?}");
            }
            // LEVEL now 5: the grey at 5.
            w.options.brightness = 5;
            frame(&mut w, services, Buttons::NONE);
            let grey5 = crate::environment::screen_brightness(4096, 5);
            assert_eq!(services.scene.environment.brightness, grey5 as f32 / 255.0);
            assert!(matches!(draws_of(services, crate::map::GREY)[..], [Draw { shape: Shape::Shaded { rgb, .. }, .. }] if rgb[0] == grey(grey5)));
            // Select: the list back.
            assert_eq!(press(&mut w, services, Buttons::SELECT), Some(SOUND_CANCEL));
            assert!(!show_game::shown(&w) && !services.scene.has_view() && !draws_of(services, BULLET).is_empty());
            // Shown, then R1 to the extra options: shown as the list fades out, hidden once they are up.
            press(&mut w, services, Buttons::SELECT);
            press(&mut w, services, Buttons::R1);
            assert!(show_game::shown(&w), "the list fades out with the game shown");
            until(&mut w, services, |w| w.states.steps[0] == EXTRA);
            assert!(!show_game::shown(&w) && !services.scene.has_view(), "the extra options come up with it hidden");
            assert_eq!(press(&mut w, services, Buttons::SELECT), Some(SOUND_CONFIRM));
            assert!(show_game::shown(&w) && services.scene.has_view());
            // Select given to enter: theirs.
            press(&mut w, services, Buttons::SELECT);
            w.options.controls[ENTER] |= Buttons::SELECT;
            press(&mut w, services, Buttons::SELECT);
            assert!(!show_game::shown(&w), "Select is the player's enter");
            w.options.controls[ENTER] = Buttons::SOUTH;
            // From the title: nothing to show.
            w.states.previous = GameState::MainMenu;
            assert_eq!(press(&mut w, services, Buttons::SELECT), None);
            assert!(!show_game::shown(&w));
        });
    }

    /// Show the game on the Brightness screen (Version 1's): from play, Select shows the game; the band holds the chosen
    /// row and "n/N" on its line, Default on the hint line; Black Level Off keeps it shown; with Black Level Off and the
    /// game hidden Select shows it too (the normal screen, its hint line: the strips-only screen hidden, Dec 4).
    #[test]
    fn show_the_game_on_the_brightness_screen() {
        services_and(|services| {
            let mut w = world_from_play(services);
            until(&mut w, services, at_main);
            press(&mut w, services, Buttons::DOWN);
            press(&mut w, services, Buttons::SOUTH);
            until(&mut w, services, |w| w.states.steps[0] == BRIGHTNESS && w.states.steps[1] == 2);
            assert_eq!(frame(&mut w, services, Buttons::SELECT), Some(SOUND_CONFIRM));
            frame(&mut w, services, Buttons::NONE);
            assert!(show_game::shown(&w) && services.scene.has_view());
            assert!(draws_of(services, BRIGHTNESS_LINE).is_empty(), "the screen's own draws off");
            // BLACK LEVEL Off: still shown, the band's two rows.
            frame(&mut w, services, Buttons::DOWN);
            frame(&mut w, services, Buttons::NONE);
            frame(&mut w, services, Buttons::RIGHT);
            frame(&mut w, services, Buttons::NONE);
            assert!(!w.black_level.on && show_game::shown(&w));
            assert_eq!(frame(&mut w, services, Buttons::SELECT), Some(SOUND_CANCEL));
            frame(&mut w, services, Buttons::NONE);
            assert!(!show_game::shown(&w));
            assert_eq!(frame(&mut w, services, Buttons::SELECT), Some(SOUND_CONFIRM), "Black Level Off: the normal screen");
            frame(&mut w, services, Buttons::NONE);
            assert!(show_game::shown(&w));
        });
    }

    /// The Graphics page's band (Version 1's test): for every row and each value it takes, held arrows or not, the row's
    /// text and arrows inside the band (x 24 to 295, y 184 on), the label clear of the left arrow; "n/N" and the hint on
    /// the hint line inside it.
    #[test]
    fn the_band_holds_every_graphics_row() {
        services_and(|services| {
            let mut w = world_from_play(services);
            w.screen_lines = 1964;
            w.states.steps[0] = GRAPHICS;
            for row in 0..graphics_page::ROWS.len() as i32 {
                w.options_screen.graphics_chosen = row;
                for _ in 0..12 {
                    for held in [Buttons::NONE, Buttons::MOVE_LEFT | Buttons::MOVE_RIGHT] {
                        w.input.pads = vec![crate::input::Pad { held, ..Default::default() }];
                        services.canvas.begin();
                        let mut links = Links::default();
                        graphics_page::draw_band_row(&mut w, services, &mut links, show_game::LINE_Y);
                        links.flush(services);
                        let label = brightness_rows::width(&w, graphics_page::ROWS[row as usize]);
                        let label_end = if graphics_page::set_in(row) { 44 } else { 32 } + label;
                        let mut arrow_left = i32::MAX;
                        for d in services.canvas.draws() {
                            let ps: Vec<Point> = match d.shape {
                                Shape::Picture { dst, .. } => dst.to_vec(),
                                Shape::Shaded { corners: Corners::Three(c), .. } => c.to_vec(),
                                ref s => panic!("{s:?}"),
                            };
                            let (x0, x1) = (ps.iter().map(|p| p.x).min().unwrap(), ps.iter().map(|p| p.x).max().unwrap());
                            assert!(x0 >= show_game::BAND_X.0 && x1 < show_game::BAND_X.1, "row {row}: {x0}..{x1}");
                            assert!(ps.iter().all(|p| p.y >= 184), "row {row}");
                            if d.kind == ARROW {
                                arrow_left = arrow_left.min(x0);
                            }
                        }
                        assert!(arrow_left < i32::MAX && services.canvas.draws().len() > 4, "row {row}: drawn");
                        assert!(label_end + 4 <= arrow_left, "row {row}: the label to {label_end}, the arrow from {arrow_left}");
                    }
                    graphics_page::step(&mut w, row, 1);
                }
            }
        });
    }

    /// The Graphics page's list (the owner, Dec 2: "just make a space like the normal menus of the game. And we can just
    /// move down, and there is an arrow that shows us that you can move down"), from the title and from play (all 16
    /// higher over the hint line): eight rows shown, 16 apart as the game's own lists, a bullet each, the underline under
    /// the chosen one; Down and Up through the whole list and round, the list moves with the chosen row; an arrow under
    /// the list while it has rows below and one over it while it has rows above, each clear of the rows, the heading and
    /// the help line.
    #[test]
    fn the_graphics_list_moves_with_the_chosen_row() {
        services_and(|services| {
            for from_play in [false, true] {
                let mut w = if from_play { world_from_play(services) } else { world(services) };
                w.text.widths = crate::text::tests::WIDTHS.to_vec();
                w.text.font = Some(engine::draw2d::TexId(99));
                w.screen_lines = 720;
                if from_play {
                    pause_trip(&mut w, pause_menu::GRAPHICS);
                } else {
                    until(&mut w, services, at_main);
                    for _ in 0..12 {
                        if w.options_screen.main_chosen == GRAPHICS_ENTRY {
                            break;
                        }
                        press(&mut w, services, Buttons::UP);
                    }
                    assert_eq!(press(&mut w, services, Buttons::SOUTH), Some(SOUND_CONFIRM));
                }
                until(&mut w, services, |w| w.states.steps[0] == GRAPHICS && w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                let ((heading, first_y, step), help_y) = graphics_page::places(&w);
                assert_eq!((heading, first_y, step, help_y), if from_play { (4, 48, 16, 191) } else { (20, 64, 16, 207) });
                let (n, shown) = (graphics_page::ROWS.len() as i32, graphics_page::SHOWN);
                let mut top = 0;
                let (mut above, mut below) = (0, 0);
                for moves in 0..2 * n + 4 {
                    let chosen = w.options_screen.graphics_chosen;
                    top = top.min(chosen).max(chosen + 1 - shown);
                    assert_eq!(graphics_page::first_shown(&w), top, "row {chosen} chosen");
                    frame(&mut w, services, Buttons::NONE);
                    let ys = |d: &Draw| match d.shape {
                        Shape::Picture { dst, .. } => (dst.iter().map(|p| p.y).min().unwrap(), dst.iter().map(|p| p.y).max().unwrap()),
                        Shape::Shaded { corners: Corners::Three(c), .. } => (c.iter().map(|p| p.y).min().unwrap(), c.iter().map(|p| p.y).max().unwrap()),
                        Shape::Shaded { corners: Corners::Four(c), .. } | Shape::Flat { corners: Corners::Four(c), .. } => (c.iter().map(|p| p.y).min().unwrap(), c.iter().map(|p| p.y).max().unwrap()),
                        ref s => panic!("{s:?}"),
                    };
                    // The rows' text: eight lines of it between the heading and the help line, 16 apart, none taller.
                    let last_y = first_y + (shown - 1) * step;
                    let mut tops: Vec<i32> = draws_of(services, crate::fade::kinds::TEXT).iter().map(ys).filter(|&(y0, _)| y0 >= first_y && y0 < last_y + step).map(|(y0, _)| y0).collect();
                    tops.sort();
                    tops.dedup();
                    assert_eq!(tops.len() as i32, shown, "row {chosen}: {tops:?}");
                    assert!(tops.windows(2).all(|t| t[1] - t[0] == step), "row {chosen}: {tops:?}");
                    assert!(draws_of(services, crate::fade::kinds::TEXT).iter().map(ys).all(|(y0, y1)| y1 - y0 <= step));
                    assert_eq!(draws_of(services, BULLET).len() as i32, 4 * shown, "a bullet (two triangles each for its frame and its face) a row shown");
                    // The underline: under the chosen row where it is shown (14 under its top).
                    let line = draws_of(services, HIGHLIGHT).iter().map(ys).find(|&(y0, y1)| y1 - y0 == 1).expect("the underline");
                    assert_eq!(line.0, first_y + (chosen - top) * step + 14, "row {chosen}, the list from {top}");
                    // The arrows of the list: at the screen's middle, 16 across.
                    let more: Vec<(i32, i32)> = draws_of(services, ARROW)
                        .iter()
                        .filter(|d| match d.shape {
                            Shape::Shaded { corners: Corners::Three(c), .. } => c.iter().map(|p| p.x).min() == Some(152) && c.iter().map(|p| p.x).max() == Some(168),
                            _ => false,
                        })
                        .map(ys)
                        .collect();
                    let over: Vec<_> = more.iter().filter(|&&(y0, y1)| y0 >= heading + 16 && y1 < first_y).collect();
                    let under: Vec<_> = more.iter().filter(|&&(y0, y1)| y0 > last_y + 14 && y1 < help_y).collect();
                    assert_eq!((over.len(), under.len()), ((top > 0) as usize, (top + shown < n) as usize), "row {chosen}, the list from {top}: {more:?}");
                    assert_eq!(more.len(), over.len() + under.len(), "{more:?}");
                    above += over.len();
                    below += under.len();
                    let way = if moves < n + 2 { Buttons::DOWN } else { Buttons::UP };
                    assert_eq!(press(&mut w, services, way), Some(SOUND_MOVE));
                    until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                }
                assert!(above > 0 && below > 0);
            }
        });
    }

    /// The main list's order (the owner, Dec 12: "the graphics should be below the brightness"): Exit, Brightness, then
    /// Graphics, then the game's own rows in the game's order with ours set among them (Haptic for its Vibration, the
    /// Speaker under it, the Sound row in its Sound's place), SE Volume last.
    #[test]
    fn graphics_under_brightness() {
        services_and(|services| {
            let mut w = world(services);
            // The game's nine entries, each its own word.
            std::sync::Arc::make_mut(&mut w.data).options.main_entries = (0..9u8).map(|i| vec![b'R', b'A' + i]).collect();
            let game = &w.data.options.main_entries;
            let want: Vec<Vec<u8>> = vec![
                nth(game, 0),
                nth(game, 1),
                GRAPHICS_LABEL.to_vec(),
                nth(game, 2),
                nth(game, 3),
                HAPTIC_LABEL.to_vec(),
                SPEAKER_LABEL.to_vec(),
                nth(game, 5),
                nth(game, 6),
                nth(game, 7),
                nth(game, 8),
            ];
            let have: Vec<Vec<u8>> = (0..MAIN_ENTRIES).map(|row| main_label(&w, row)).collect();
            assert_eq!(have, want);
            assert_eq!((BRIGHTNESS_ENTRY + 1, MAIN_ENTRIES - 1), (GRAPHICS_ENTRY, EFFECTS_VOLUME_ENTRY));
        });
    }

    /// The main list as the Graphics page's own list (the owner, Dec 12: "The spacing inside the graphic menu, make it the
    /// same inside the main option menu ... With how you go in and down"), from the title and from play (all 16 higher
    /// over the hint line): that page's places, eight rows shown 16 apart, a bullet each, the underline under the chosen
    /// one, its setting and volume bar on its line; Down and Up through the whole list and round, the list moving the
    /// least that keeps the chosen row shown; that page's arrows over the list while rows are above, under it while rows
    /// are below; nothing of the list past the screen's bottom or, from play, on the hint line.
    #[test]
    fn the_main_list_moves_as_the_graphics_page() {
        services_and(|services| {
            for from_play in [false, true] {
                let mut w = if from_play { world_from_play(services) } else { world(services) };
                w.text.widths = crate::text::tests::WIDTHS.to_vec();
                w.text.font = Some(engine::draw2d::TexId(99));
                std::sync::Arc::make_mut(&mut w.data).options.main_entries = (0..9u8).map(|i| vec![b'R', b'A' + i]).collect();
                until(&mut w, services, at_main);
                until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                let ((heading, first_y, step), _) = graphics_page::places(&w);
                assert_eq!((heading, first_y, step), if from_play { (4, 48, 16) } else { (20, 64, 16) }, "the Graphics page's places");
                let (n, shown) = (MAIN_ENTRIES, MAIN_SHOWN);
                assert_eq!(shown, graphics_page::SHOWN, "as many shown as on the Graphics page");
                let bottom = if from_play { show_game::HINT_Y } else { 224 };
                let last_y = first_y + (shown - 1) * step;
                let mut top = 0;
                let (mut above, mut below) = (0, 0);
                for moves in 0..2 * n + 4 {
                    let chosen = w.options_screen.main_chosen;
                    top = top.min(chosen).max(chosen + 1 - shown);
                    assert_eq!(main_first_shown(&w), top, "row {chosen} chosen");
                    assert_eq!(main_row_y(&w, chosen), Some(first_y + (chosen - top) * step), "the chosen row in view");
                    frame(&mut w, services, Buttons::NONE);
                    let ys = |d: &Draw| match d.shape {
                        Shape::Picture { dst, .. } => (dst.iter().map(|p| p.y).min().unwrap(), dst.iter().map(|p| p.y).max().unwrap()),
                        Shape::Shaded { corners: Corners::Three(c), .. } => (c.iter().map(|p| p.y).min().unwrap(), c.iter().map(|p| p.y).max().unwrap()),
                        Shape::Shaded { corners: Corners::Four(c), .. } | Shape::Flat { corners: Corners::Four(c), .. } => (c.iter().map(|p| p.y).min().unwrap(), c.iter().map(|p| p.y).max().unwrap()),
                        ref s => panic!("{s:?}"),
                    };
                    // The rows' text: eight lines of it from the first row's place, 16 apart; the heading over them, the
                    // hint line (from play) under them, nothing else.
                    let text = draws_of(services, crate::fade::kinds::TEXT);
                    let mut tops: Vec<i32> = text.iter().map(ys).filter(|&(y0, _)| y0 >= first_y && y0 < last_y + step).map(|(y0, _)| y0).collect();
                    tops.sort();
                    tops.dedup();
                    assert_eq!(tops, (0..shown).map(|i| first_y + i * step).collect::<Vec<_>>(), "row {chosen}, the list from {top}");
                    assert!(text.iter().map(ys).all(|(y0, y1)| y1 < first_y || (y0 >= first_y && y1 <= last_y + step) || (from_play && y0 >= bottom)));
                    assert_eq!(draws_of(services, BULLET).len() as i32, 4 * shown, "a bullet a row shown");
                    let line = draws_of(services, HIGHLIGHT).iter().map(ys).find(|&(y0, y1)| y1 - y0 == 1).expect("the underline");
                    assert_eq!(line.0, first_y + (chosen - top) * step + 14, "row {chosen}, the list from {top}");
                    for kind in [BULLET, HIGHLIGHT, VOLUME_BAR, ARROW] {
                        assert!(draws_of(services, kind).iter().map(ys).all(|(_, y1)| y1 < bottom), "{kind:?} clear of the bottom");
                    }
                    // The volume bars: one on each volume row shown, on its line.
                    let bars: Vec<i32> = draws_of(services, VOLUME_BAR).iter().map(|d| ys(d).0).collect();
                    for row in [MUSIC_VOLUME_ENTRY, EFFECTS_VOLUME_ENTRY] {
                        let at = main_row_y(&w, row);
                        assert_eq!(bars.iter().filter(|&&y| Some(y) == at).count(), if at.is_some() { NOTCHES as usize } else { 0 }, "row {row}'s bar");
                    }
                    // The setting's arrows of a chosen row from Haptic on: on its line.
                    let setting: Vec<(i32, i32)> = draws_of(services, ARROW)
                        .iter()
                        .filter(|d| matches!(d.shape, Shape::Shaded { corners: Corners::Three(c), .. } if c.iter().map(|p| p.x).min() > Some(170)))
                        .map(ys)
                        .collect();
                    if chosen >= VIBRATION_ENTRY {
                        // (The game's arrows' table, where the world has it.)
                        let y = first_y + (chosen - top) * step;
                        assert_eq!(setting.is_empty(), w.data.arrows.main.is_empty(), "row {chosen}");
                        assert!(setting.iter().all(|&(y0, y1)| y0 >= y && y1 <= y + step), "row {chosen}: {setting:?}");
                    } else {
                        assert!(setting.is_empty(), "row {chosen}: {setting:?}");
                    }
                    // The arrows of the list: at the screen's middle, 16 across, as the Graphics page's.
                    let more: Vec<(i32, i32)> = draws_of(services, ARROW)
                        .iter()
                        .filter(|d| match d.shape {
                            Shape::Shaded { corners: Corners::Three(c), .. } => c.iter().map(|p| p.x).min() == Some(152) && c.iter().map(|p| p.x).max() == Some(168),
                            _ => false,
                        })
                        .map(ys)
                        .collect();
                    let over: Vec<_> = more.iter().filter(|&&(y0, y1)| y0 >= heading + 16 && y1 < first_y).collect();
                    let under: Vec<_> = more.iter().filter(|&&(y0, y1)| y0 > last_y + 14 && y1 < bottom).collect();
                    assert_eq!((over.len(), under.len()), ((top > 0) as usize, (top + shown < n) as usize), "row {chosen}, the list from {top}: {more:?}");
                    assert_eq!(more.len(), over.len() + under.len(), "{more:?}");
                    let mut sorted = more.clone();
                    sorted.sort();
                    assert_eq!(sorted, {
                        let mut want = Vec::new();
                        if top > 0 {
                            want.push((first_y - graphics_page::MORE_ABOVE, first_y - graphics_page::MORE_ABOVE + 8));
                        }
                        if top + shown < n {
                            let y = last_y + graphics_page::MORE_BELOW;
                            want.push((y, y + 8));
                        }
                        want
                    }, "the Graphics page's arrows, in its places");
                    above += over.len();
                    below += under.len();
                    let way = if moves < n + 2 { Buttons::DOWN } else { Buttons::UP };
                    assert_eq!(press(&mut w, services, way), Some(SOUND_MOVE));
                    until(&mut w, services, |w| w.options_screen.highlight_time == HIGHLIGHT_FRAMES);
                }
                assert!(above > 0 && below > 0);
                // Cancel from a row below: the cursor back on Exit, the list back on its first eight, and Down from there
                // leaves it there.
                for _ in 0..n - 1 {
                    press(&mut w, services, Buttons::DOWN);
                }
                assert_eq!(press(&mut w, services, Buttons::EAST), Some(SOUND_CANCEL));
                assert_eq!((w.options_screen.main_chosen, main_first_shown(&w)), (EXIT, 0));
                press(&mut w, services, Buttons::DOWN);
                assert_eq!((w.options_screen.main_chosen, main_first_shown(&w)), (BRIGHTNESS_ENTRY, 0), "the first Down: the list stays");
            }
        });
    }
}
