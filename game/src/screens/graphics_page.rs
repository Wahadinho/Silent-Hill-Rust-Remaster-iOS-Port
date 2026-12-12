// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The GRAPHICS & MUSIC page (the owner's word, Nov 15, 10:45 pm and the menus' that night): Version 1's page (its addons
//! settings_page.rs), opened from its row under Brightness in the game's Options and from the pause menu, with first LOOK (Original
//! or Native, Custom once a row it sets is changed: the owner's look, Nov 21, in the place and by the rule of Version
//! 1's Picture row), the rows of the picture's size: SCREEN SCALE, SIZE and RESOLUTION, the picture's look: COLOR LOOK (Full Color, Jitter:
//! the owner's jitter, tuned in SH Studio, or Original Dither: the original's own colours and dither, Version 1's
//! Original look; the owner, Nov 20) and EFFECTS (Full Color or Original Dither: the game's light layers in the
//! console's own dither; the owner's word, Nov 16, ~10:20 am), and DISPLAY (Window or Full Screen), in Version 1's
//! order (its one Color Look row under Resolution, here as two), CLEAR MAPS (Version 1's: the paper maps drawn from SH
//! Studio's finer pictures; the owner, Nov 16), and last the Remaster's own LIGHTING, Original or Per-pixel (the owner,
//! Nov 20: "I think we have to add per pixel lighting"; Per-pixel is Native's, Original the original's light; "Per-pixel
//! Lighting" with On and Off runs into the values' column), and under it GROUNDING, Off, Original or Contact (the owner, Nov 22: "the
//! grounding effects in the game... a switch on and off inside the game"; Off until he says otherwise, the look
//! Original's Off). They set the World's `picture` (engine::picture) and the
//! window's full screen, which take at once and the settings file keeps as they change (settings::keep_options).
//! Under the look, Version 1's STEADY 3D (Off, On, Moving Only) and, set in under it and grey while it is Off, its
//! CORNERS and TEXTURES (the owner, Nov 16 and 20; docs/notes/steady-3d.md): at Resolution Original they leave the
//! console's jumpy 3D or steady it. Set in under COLOR LOOK, SMOOTH (On or Off; the owner, Nov 21: "Yes, add it";
//! docs/notes/smooth-base.md): the base under Full Color and the Jitter carried smooth, grey while the Color Look is
//! Original Dither, which is the original's own picture. Under Look, in the place of Version 1's Frame Rate row, the
//! Remaster's own FRAME RATE (the owner, Nov 26: "frame rate cap at 30, 60, 120, 240 ... or native ... that matches
//! the screen"): Native, the screen's own rate whatever screen the window is on, or at most 240, 120, 60 or 30
//! pictures a second (`engine::window::FrameRate`; the game's steps keep their pace). Last, the Remaster's own
//! PERFORMANCE (the owner, Dec 2: "an option inside the graphic menu ... about enabling those frame gauges"): Off, Frame
//! Rate (the pictures a second alone) or Full (with them the Mac's numbers as macmon shows them), which the window
//! shows beside the picture (`engine::window::Readout`; the game reads none of it), and set in under it, grey while it
//! is Off, SIDE: Right or Left of the picture (the owner, Dec 2: "an option in the game. Do you want it left or
//! right?"; the Mac's own Metal overlay stands top right). The page has no
//! Music row, as Version 1's (one sound way).
//!
//! Look (Version 1's Picture row: Default or Custom; the owner, Nov 21: "the option itself should be like a look. Is it
//! original or native?"): Left or Right steps between Original and Native, each setting the rows it names at once
//! (`engine::picture::ORIGINAL_LOOK`, `NATIVE_LOOK`), the rest as they are. Every row stays free to change afterwards;
//! the row reads the look whose rows all match and Custom when none does (`Picture::look`).
//!
//! Laid out as the game's Extra Options, as Version 1's page: the heading, the rows with their bullets and sliding
//! underline, the values centred on x 239 with the chosen one's flashing arrows, and under them a help line on what the
//! chosen setting does now (y 207). The rows sit at Extra Options' place, spaced as the game spaces its own (the
//! heading at y 20, the rows from y 64, 16 apart: options.rs `draw_entries`), eight at a time as Extra Options' eight;
//! the page has more, so the list moves with the chosen row (`first_shown`: the least that keeps it among the eight),
//! and a flashing arrow in the game's own (the rows' arrow, turned) over the list says there are rows above, one under
//! it rows below (the owner, Dec 2: "just make a space like the normal menus of the game. And we can just move down,
//! and there is an arrow that shows us that you can move down"; before, the fifteen rows sat 12 apart, 11 from play,
//! their letters touching, by Version 1's rule of closing its rows up). Up and Down choose a row (round), Left and
//! Right step its value (round), cancel or a shoulder button goes back to the Options' list.
//!
//! Show the game (show_game.rs): from play, the hint line under the page (everything above it 16 higher: `places`), and
//! Select shows the game behind Version 1's band, the chosen row on it with its label at x 32 and its value centred where
//! the widest value the page shows has its held right arrow end at x 294.
//!
//! Screen Scale and Size act only when the picture is drawn below the screen's own pixels: at Resolution Native they
//! are greyed, and the help line says why. Resolution offers Native and the game's lines times n below the screen's
//! (`Picture::levels_below`); Size, Auto and the game's lines times k that fit.

use engine::Services;
use engine::controller::Buttons;
use engine::looks::{GroundWay, LightWay};
use engine::picture::{ColorLook, Effects, GAME_LINES, Look, Picture, Resolution, Steady, Widescreen};
use engine::window::{FrameRate, Readout, Side};

use engine::draw2d::Point;

use super::brightness_rows::{arrows, width};
use super::{HIGHLIGHT_FRAMES, Links, SOUND_CANCEL, SOUND_CONFIRM, SOUND_MOVE, WHITE, draw_arrow_at, menu_sound, pad};
use crate::{World, text};

/// The Lighting row's value: the original's light, or Per-pixel's way (Soft edges; Real lamp, the default; the old
/// hard line only where SH Studio's save set it).
fn lighting_value(p: &Picture) -> &'static str {
    match (p.lighting, p.light_way) {
        (false, _) => "Original",
        (true, LightWay::Soft) => "Soft_edges",
        (true, LightWay::Lamp) => "Real_lamp",
        (true, LightWay::Today) => "Hard_edges",
    }
}

/// The Grounding row's value: none, or what its strengths take (Original, all of it; Contact, the shade where things
/// meet alone, rooms kept brighter).
fn grounding_value(p: &Picture) -> &'static str {
    match (p.grounding, p.ground_way) {
        (false, _) => "Off",
        (true, GroundWay::Original) => "Original",
        (true, GroundWay::Contact) => "Contact",
    }
}

/// The rows, in Version 1's order (Look in its Picture row's place; its Color Look under Resolution, here the look's
/// two parts, each its own row), then the Remaster's own: Lighting (the owner, Nov 20: Original, the original's light;
/// Per-pixel, the game's own light worked at every pixel, engine::looks; the picture's `lighting`; since Nov 21 its two
/// ways, Soft edges and Real lamp, the picture's `light_way`: "It's off, soft edges, and real lamp"); Grounding (the
/// owner, Nov 22: "then we can install it as a switch on and off inside the game"; the picture's `grounding`).
pub(super) const ROWS: [&[u8]; 18] = [
    b"Look",
    b"Frame_Rate",
    b"Screen_Scale",
    b"Size",
    b"Resolution",
    b"Widescreen",
    b"Color_Look",
    b"Smooth",
    b"Effects",
    b"Steady_3D",
    b"Corners",
    b"Textures",
    b"Display",
    b"Clear_Maps",
    b"Lighting",
    b"Grounding",
    b"Performance",
    b"Side",
];
/// The look (Original, Native or Custom); `LOOK_ROW` is the Color Look's.
const LOOKS_ROW: i32 = 0;
const FRAME_RATE_ROW: i32 = 1;
const SCALE_ROW: i32 = 2;
const SIZE_ROW: i32 = 3;
const RESOLUTION_ROW: i32 = 4;
/// Widescreen (the owner, Dec 10 and 11; engine::picture `Widescreen`): Off, On (the movies whole) or Zoom Movies.
/// Its place is his (Dec 11: "after resolution ... before frame rate, something like this"; said back and kept: directly
/// under Resolution, above Color Look).
const WIDESCREEN_ROW: i32 = 5;
const LOOK_ROW: i32 = 6;
const SMOOTH_ROW: i32 = 7;
const EFFECTS_ROW: i32 = 8;
const STEADY_ROW: i32 = 9;
const CORNERS_ROW: i32 = 10;
const TEXTURES_ROW: i32 = 11;
const DISPLAY_ROW: i32 = 12;
const CLEAR_MAPS_ROW: i32 = 13;
const LIGHTING_ROW: i32 = 14;
const GROUNDING_ROW: i32 = 15;
/// The window's performance readout (the owner, Dec 2: "an option inside the graphic menu ... about enabling those
/// frame gauges ... simple, just a frame rate. Other thing is just CPU, RAM or something"; `engine::window::Readout`).
const READOUT_ROW: i32 = 16;
/// The side of the picture the readout stands on (the owner, Dec 2: "an option in the game. Do you want it left or
/// right?"), set in under Performance, grey and still while that is Off (`engine::window::Side`).
const SIDE_ROW: i32 = 17;
pub(super) const HEADING: &[u8] = b"GRAPHICS";

/// The page's places, the game's Extra Options' (options.rs `draw_entries`, `draw_extra_entries`): the heading's line,
/// the first row's and the rows' step; and the rows shown at once, Extra Options' eight (its last row at y 176, its
/// underline clear of the help line).
const HEADING_Y: i32 = 20;
const FIRST_Y: i32 = 64;
const STEP: i32 = 16;
/// The rows a moving list shows at once: this page's and the Options' main list's (options.rs `MAIN_SHOWN`).
pub(super) const LIST_SHOWN: i32 = 8;
pub(super) const SHOWN: i32 = if (ROWS.len() as i32) < LIST_SHOWN { ROWS.len() as i32 } else { LIST_SHOWN };
/// The help line's top; with Show the game's hint line under the page (from play) everything above the hint line this
/// much higher (Version 1's `HINT_LIFT`).
const HELP_Y: i32 = 207;
pub(super) const HINT_LIFT: i32 = 16;
/// The arrows that say the list goes on: at the screen's middle, the upper one's tip this far over the first row's top,
/// the lower one's base this far under the last shown row's top (4 under its underline); each the rows' arrow turned
/// (16 across its base, 8 to its tip).
const MORE_X: i32 = 160;
/// The screen's centre: the game's arrows are placed from it.
const CENTRE: (i32, i32) = (160, 112);
pub(super) const MORE_ABOVE: i32 = 18;
pub(super) const MORE_BELOW: i32 = 20;

/// The page's places now: the heading's line, the first row's and the rows' step, and the help line's top; with the
/// hint line from play (a game to show) all 16 higher, as from the title without it.
pub(super) fn places(w: &World) -> ((i32, i32, i32), i32) {
    let lift = if super::show_game::available(w) { HINT_LIFT } else { 0 };
    ((HEADING_Y - lift, FIRST_Y - lift, STEP), HELP_Y - lift)
}

/// The first row shown: the list moved the least that keeps the chosen row in view (`first_in_view`), from where it
/// stood (`graphics_first`, kept as the chosen row moves: `control`).
pub(super) fn first_shown(w: &World) -> i32 {
    let o = &w.options_screen;
    first_in_view(o.graphics_first, o.graphics_chosen, ROWS.len() as i32)
}

/// A moving list's first row shown (this page's and the Options' main list's): of `count` rows, `LIST_SHOWN` at once
/// (or all), moved from where it stood (`first`) the least that keeps the chosen row among them (the Controller Config
/// list's rule).
pub(super) fn first_in_view(first: i32, chosen: i32, count: i32) -> i32 {
    let shown = count.min(LIST_SHOWN);
    first.min(chosen).max(chosen + 1 - shown).clamp(0, count - shown)
}

/// The arrows that say a moving list of `count` rows goes on, shown from row `top` with its first row's top at
/// `first_y`, `step` apart: the rows' arrow turned, flashing as theirs, at the screen's middle, over the list while it
/// has rows above and under it while it has rows below.
pub(super) fn draw_more(w: &World, links: &mut Links, (first_y, step): (i32, i32), top: i32, count: i32) {
    let shown = count.min(LIST_SHOWN);
    let p = |x: i32, y: i32| Point { x: MORE_X - CENTRE.0 + x, y: y - CENTRE.1 };
    if top > 0 {
        let y = first_y - MORE_ABOVE;
        draw_arrow_at(w, links, [p(0, y), p(-8, y + 8), p(8, y + 8)], true);
    }
    if top + shown < count {
        let y = first_y + (shown - 1) * step + MORE_BELOW;
        draw_arrow_at(w, links, [p(0, y + 8), p(-8, y), p(8, y)], true);
    }
}
/// The labels' x and the values' centre (Extra Options' places; Version 1's `VALUE_CENTRE`).
const LABEL_X: i32 = 64;
/// Steady 3D's Corners and Textures rows: their labels this much further in (Version 1's `label_x`).
const SUB_ROW_IN: i32 = 12;
const VALUE_X: i32 = 239;
/// The arrows' inner edges at least this far out (Extra Options' widest pair), and the space a value keeps from them.
const ARROW_IN: (i32, i32) = (192, 283);
const ARROW_GAP: i32 = 5;
/// The string colour of a row that does not act now (Version 1's: white at half).
const GREYED: i32 = text::HALF_WHITE;

/// Whether Screen Scale and Size act: the picture drawn below the screen's pixels.
fn below_native(w: &World) -> bool {
    w.picture.level_on(w.screen_lines).is_some()
}

/// Whether Steady 3D acts: the picture drawn at the game's own pixels (Resolution Original).
fn at_original(w: &World) -> bool {
    w.picture.level_on(w.screen_lines) == Some(1)
}

/// Steady 3D's Corners and Textures rows: grey and still while Steady 3D is Off (Version 1's `steady_jobs_apply`).
fn sub_row(row: i32) -> bool {
    row == CORNERS_ROW || row == TEXTURES_ROW
}

/// A row set in under the one above it: Steady 3D's two, Smooth under Color Look, and Side under Performance.
pub(super) fn set_in(row: i32) -> bool {
    sub_row(row) || row == SMOOTH_ROW || row == SIDE_ROW
}

/// Whether Smooth acts: the Color Look is Full Color or the Jitter (Original Dither is the original's own picture).
fn smooth_acts(p: &Picture) -> bool {
    p.color_look() != ColorLook::OriginalDither
}

/// The name of resolution level `n` (Version 1's `resolution_label`: by the picture's height), or Native.
fn resolution_label(r: Resolution) -> String {
    match r {
        Resolution::Native => "Native".into(),
        Resolution::Times(1) => "Original".into(),
        Resolution::Times(5) => "5x_1080p".into(),
        Resolution::Times(7) => "7x_1440p".into(),
        Resolution::Times(9) => "9x_4K".into(),
        Resolution::Times(12) => "12x_5K".into(),
        Resolution::Times(n) => format!("{n}x_{}", n as u32 * GAME_LINES),
    }
}

/// The Frame Rate row's value: Native, or the most pictures a second.
fn frame_rate_value(rate: FrameRate) -> String {
    rate.most().map_or("Native".into(), |n| n.to_string())
}

/// The Widescreen row's value.
fn widescreen_value(w: Widescreen) -> &'static str {
    match w {
        Widescreen::Off => "Off",
        Widescreen::On => "On",
        Widescreen::ZoomMovies => "Zoom_Movies",
    }
}

/// The Performance row's value: Off, the frame rate alone, or the Mac's numbers too.
fn readout_value(readout: Readout) -> &'static str {
    match readout {
        Readout::Off => "Off",
        Readout::FrameRate => "Frame_Rate",
        Readout::Full => "Full",
    }
}

/// The rows' values as the page shows them.
fn values(w: &World) -> [Vec<u8>; ROWS.len()] {
    let p = &w.picture;
    let size = if p.size == 0 { "Auto".to_string() } else { format!("{}x", p.size) };
    let display = if w.window.in_fullscreen { "Full_Screen" } else { "Window" };
    let look = match p.color_look() {
        ColorLook::Full => "Full_Color",
        ColorLook::Jitter => "Jitter",
        ColorLook::OriginalDither => "Original_Dither",
    };
    let effects = match p.effects {
        Effects::Full => "Full_Color",
        Effects::Dither => "Original_Dither",
        // (Large, which only a settings file names, shows at Fine's place.)
        Effects::Fine | Effects::Large => "Original_Fine",
    };
    let on = |on: bool| if on { b"On".to_vec() } else { b"Off".to_vec() };
    [
        match p.look() {
            Some(Look::Original) => b"Original".to_vec(),
            Some(Look::Native) => b"Native".to_vec(),
            None => b"Custom".to_vec(),
        },
        frame_rate_value(w.window.frame_rate).into_bytes(),
        p.scale.label().replace(' ', "_").into_bytes(),
        size.into_bytes(),
        resolution_label(p.resolution).into_bytes(),
        widescreen_value(p.widescreen).as_bytes().to_vec(),
        look.as_bytes().to_vec(),
        on(p.smooth),
        effects.as_bytes().to_vec(),
        p.steady.label().replace(' ', "_").into_bytes(),
        on(p.steady_corners),
        on(p.steady_textures),
        display.as_bytes().to_vec(),
        on(p.clear_maps),
        lighting_value(p).as_bytes().to_vec(),
        grounding_value(p).as_bytes().to_vec(),
        readout_value(w.window.readout).as_bytes().to_vec(),
        match w.window.readout_side {
            Side::Right => b"Right".to_vec(),
            Side::Left => b"Left".to_vec(),
        },
    ]
}

/// One short line on what the chosen setting does now (Version 1's `setting_help`), at most 288 pixels wide.
fn help(w: &World, row: i32) -> String {
    let p = &w.picture;
    let below = below_native(w);
    let line = match row {
        SCALE_ROW | SIZE_ROW if !below => "At a Resolution below Native".to_string(),
        SCALE_ROW => {
            let what = match p.scale {
                engine::picture::Scale::Original => "TV look",
                engine::picture::Scale::Sharpest => "Square pixels",
                engine::picture::Scale::Fill => "Fills the screen",
                engine::picture::Scale::FillHard => "Fills screen",
            };
            format!("({}) {what}", p.scale.method())
        }
        SIZE_ROW if p.size == 0 => "As large as fits".into(),
        SIZE_ROW => format!("Each pixel {} times larger", p.size),
        // (The screen's rate as the window told it; 0: not told, a run without a window.)
        FRAME_RATE_ROW => match (w.window.frame_rate, w.window.screen_rate) {
            (FrameRate::Native, 0) => "The screen's own rate".into(),
            (FrameRate::Native, screen) => format!("The screen's own rate: {screen}"),
            (FrameRate::AtMost(n), screen) if screen != 0 && n > screen => format!("This screen shows up to {screen}"),
            (FrameRate::AtMost(n), _) => format!("At most {n} pictures a second"),
        },
        LOOKS_ROW => match p.look() {
            Some(Look::Original) => "The original's look".into(),
            Some(Look::Native) => "Native resolution, your look".into(),
            None => "Left/Right: Original or Native".into(),
        },
        LOOK_ROW => match p.color_look() {
            ColorLook::Full => "Full color, no dither".into(),
            ColorLook::Jitter => "Full color with your jitter".into(),
            ColorLook::OriginalDither => "The original's colors and dither".into(),
        },
        SMOOTH_ROW if !smooth_acts(p) => "With Full Color or Jitter above".into(),
        SMOOTH_ROW if p.smooth => "Full color without its steps".into(),
        SMOOTH_ROW => "Full color in the game's steps".into(),
        EFFECTS_ROW => match p.effects {
            Effects::Full => "Lights in full color, no dither".into(),
            Effects::Dither => "Lights in the original's dots".into(),
            Effects::Fine | Effects::Large => "The original's dots and red edge".into(),
        },
        // (Version 1's lines; "At Resolution Original only" for Off too, as ours is steady at every other resolution.)
        STEADY_ROW if !at_original(w) => "At Resolution Original only".into(),
        STEADY_ROW => match p.steady {
            Steady::Off => "The console's jumpy 3D".into(),
            Steady::On => "Steady 3D everywhere".into(),
            Steady::Moving => "Steady characters only".into(),
        },
        CORNERS_ROW | TEXTURES_ROW if p.steady == Steady::Off => "With On or Moving Only above".into(),
        CORNERS_ROW if p.steady_corners => "Exact corners, no jumps".into(),
        CORNERS_ROW => "Corners snap to whole pixels".into(),
        TEXTURES_ROW if p.steady_textures => "Textures placed by depth".into(),
        TEXTURES_ROW => "Textures flat, as the console".into(),
        WIDESCREEN_ROW => match p.widescreen {
            Widescreen::Off => "The 4:3 picture, black beside it".into(),
            Widescreen::On => "More of the world at the sides".into(),
            Widescreen::ZoomMovies => "Wide, the movies zoomed to fill".into(),
        },
        CLEAR_MAPS_ROW if p.clear_maps => "Maps from clearer pictures".into(),
        CLEAR_MAPS_ROW => "The game's own maps".into(),
        LIGHTING_ROW if !p.lighting => "The original's light".into(),
        LIGHTING_ROW => match p.light_way {
            LightWay::Soft => "Per pixel, the sides fading".into(),
            LightWay::Lamp => "Per pixel, as a hand lamp".into(),
            LightWay::Today => "Per pixel, a hard line".into(),
        },
        GROUNDING_ROW if !p.grounding => "No shade where things meet".into(),
        GROUNDING_ROW => match p.ground_way {
            GroundWay::Original => "Shade where things meet".into(),
            GroundWay::Contact => "The same, rooms kept brighter".into(),
        },
        SIDE_ROW if w.window.readout == Readout::Off => "With Frame Rate or Full above".into(),
        // (Never over the picture: where the window has no bar for it, nothing is drawn, and the rows say so.)
        SIDE_ROW | READOUT_ROW if w.window.readout != Readout::Off && w.window.readout_no_room => "No room beside the picture here".into(),
        SIDE_ROW => match w.window.readout_side {
            Side::Right => "In the bar right of the picture".into(),
            Side::Left => "In the bar left of the picture".into(),
        },
        READOUT_ROW => match w.window.readout {
            Readout::Off => "No numbers on the screen".into(),
            Readout::FrameRate => "Pictures a second, at the top".into(),
            Readout::Full => "The Mac's load, as macmon's".into(),
        },
        DISPLAY_ROW if w.window.in_fullscreen => "Cmd F or Alt Enter: window".into(),
        DISPLAY_ROW => "Cmd F or Alt Enter: full screen".into(),
        _ => match (p.resolution, below) {
            (Resolution::Native, _) => "The screen's own pixels".into(),
            (_, false) => "As the screen's pixels: Native".into(),
            (Resolution::Times(1), true) => "The original's own detail".into(),
            (_, true) => "Finer 3D, scaled to the screen".into(),
        },
    };
    line.replace(' ', "_")
}

/// Left or Right on row `row`: its value one step on (round). Screen Scale and Size only below native.
pub(super) fn step(w: &mut World, row: i32, step: i32) {
    if row == DISPLAY_ROW {
        let on = !w.window.in_fullscreen;
        w.window.ask_fullscreen(on);
        return;
    }
    if row == FRAME_RATE_ROW {
        w.window.frame_rate = w.window.frame_rate.stepped(step);
        return;
    }
    if row == READOUT_ROW {
        w.window.readout = w.window.readout.stepped(step);
        return;
    }
    if row == SIDE_ROW {
        if w.window.readout != Readout::Off {
            w.window.readout_side = w.window.readout_side.other();
        }
        return;
    }
    step_picture(&mut w.picture, row, step, w.screen_lines);
}

/// Every picture one switch of the page gives from `p` on a screen whose 4:3 is `lines` tall: each row of the picture
/// (all but Display, Frame Rate and Performance, which ask for no program) stepped round through every value it takes as Left or
/// Right steps it (`step_picture`), the other rows as they are; `p` first. A row that does not act on `p` (`acts`:
/// Screen Scale and Size above a Resolution below Native, Steady 3D at Resolution Original, its Corners and Textures under
/// Steady 3D On or Moving Only, Smooth but under Original Dither) the way a player meets it as well: its values with
/// the row that brings it into play switched (and Steady 3D's two with Resolution Original and Steady 3D switched), the
/// rest as in `p`. Each with the rows and how many steps on (for the log). Up front, the window makes their programs
/// with its own (the owner, Dec 2: "why don't you prepare all of the settings at once? ... So the switch afterward will
/// be just instant"; "I prepare, for example, grounding off, on, and contact. And then I prepare, for example, the
/// jitter").
pub fn one_switch(p: &Picture, lines: u32) -> Vec<(String, Picture)> {
    one_switch_near(p, lines, None)
}

/// `one_switch`, those of the rows nearest row `near` first (the likeliest next switch: the highlight moves a row at a
/// time), `p` still first; none: in the rows' order.
pub fn one_switch_near(p: &Picture, lines: u32, near: Option<i32>) -> Vec<(String, Picture)> {
    // (Each picture with the row it came by and the picture it was stepped from.)
    let mut all: Vec<(i32, String, Picture, Picture)> = vec![(-1, "in force".to_string(), *p, *p)];
    let rows: Vec<i32> = (0..ROWS.len() as i32).filter(|&r| r != DISPLAY_ROW && r != FRAME_RATE_ROW && r != READOUT_ROW && r != SIDE_ROW && r != WIDESCREEN_ROW).collect();
    for &row in &rows {
        round_row(&mut all, row, "", p, row, lines);
    }
    // The rows still on `p`: rounded from each picture that brought them into play (a chain: Resolution Original, then
    // Steady 3D On, then Corners).
    let still: Vec<i32> = rows.iter().copied().filter(|&r| !acts(p, r, lines)).collect();
    let mut at = 1;
    while at < all.len() {
        let (first, label, q, from) = all[at].clone();
        for &row in &still {
            if acts(&q, row, lines) && !acts(&from, row, lines) {
                round_row(&mut all, first, &label, &q, row, lines);
            }
        }
        at += 1;
    }
    if let Some(near) = near {
        all[1..].sort_by_key(|(row, ..)| (row - near).abs());
    }
    all.into_iter().map(|(_, label, q, _)| (label, q)).collect()
}

/// Row `row` stepped round from `q` until a value comes again (a row may leave a value no step comes back to, Custom or
/// the hard line): each picture not in `all` yet added, labelled after `from` (the row and steps; after `label` when
/// it came by another), as come by row `first` (for the order) and stepped from `q`.
fn round_row(all: &mut Vec<(i32, String, Picture, Picture)>, first: i32, label: &str, q: &Picture, row: i32, lines: u32) {
    let (mut r, mut seen) = (*q, vec![*q]);
    loop {
        step_picture(&mut r, row, 1, lines);
        if seen.contains(&r) {
            break;
        }
        seen.push(r);
        if !all.iter().any(|(_, _, a, _)| *a == r) {
            let this = format!("{} +{}", String::from_utf8_lossy(ROWS[row as usize]), seen.len() - 1);
            let label = if label.is_empty() { this } else { format!("{label}, {this}") };
            all.push((first, label, r, *q));
        }
    }
}

/// Whether row `row` acts on `p` on a screen whose 4:3 is `lines` tall (grey on the page otherwise): Screen Scale and
/// Size at a Resolution below Native, Steady 3D at Resolution Original (`at_original`), its Corners and Textures there
/// with Steady 3D On or Moving Only (`sub_row`), Smooth but under Original Dither (`smooth_acts`); the others always.
fn acts(p: &Picture, row: i32, lines: u32) -> bool {
    let level = p.level_on(lines);
    match row {
        SCALE_ROW | SIZE_ROW => level.is_some(),
        SMOOTH_ROW => smooth_acts(p),
        STEADY_ROW => level == Some(1),
        CORNERS_ROW | TEXTURES_ROW => level == Some(1) && p.steady != Steady::Off,
        _ => true,
    }
}

/// The row of the page a switch from `a` to `b` was made on (on a screen whose 4:3 is `lines` tall): the first whose
/// steps from `a` reach `b`; none when no one row does (two rows changed, or the Brightness screen's).
pub fn changed_row(a: &Picture, b: &Picture, lines: u32) -> Option<i32> {
    (0..ROWS.len() as i32).find(|&row| {
        let (mut r, mut seen) = (*a, vec![*a]);
        loop {
            step_picture(&mut r, row, 1, lines);
            if r == *b {
                return true;
            }
            if seen.contains(&r) {
                return false;
            }
            seen.push(r);
        }
    })
}

/// Every picture the page's rows reach from `p` by any number of steps either way (Display and Frame Rate aside, which
/// ask for no program), `p` first: well over a million. For a check of the app's own walk of every mix of settings
/// (its headless run's `EVERY_MIX=check`), never for the game.
pub fn every_reachable(p: &Picture, lines: u32) -> Vec<Picture> {
    use std::hash::{Hash, Hasher};
    let number = |q: &Picture| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{q:?}").hash(&mut h);
        h.finish()
    };
    let mut seen = std::collections::HashSet::from([number(p)]);
    let mut all = vec![*p];
    let mut at = 0;
    while at < all.len() {
        let from = all[at];
        at += 1;
        for row in (0..ROWS.len() as i32).filter(|&r| r != DISPLAY_ROW && r != FRAME_RATE_ROW && r != WIDESCREEN_ROW) {
            for step in [1, -1] {
                let mut q = from;
                step_picture(&mut q, row, step, lines);
                if seen.insert(number(&q)) {
                    all.push(q);
                }
            }
        }
    }
    all
}

/// Row `row` of the picture's rows on `p`: its value one step on (round), on a screen whose 4:3 is `lines` tall. Screen
/// Scale and Size only below native.
fn step_picture(p: &mut Picture, row: i32, step: i32, lines: u32) {
    let below = p.level_on(lines).is_some();
    match row {
        LOOKS_ROW => {
            // The two looks round; from Custom, Right to the first and Left to the last.
            let next = match p.look() {
                Some(now) => {
                    let at = Look::ALL.iter().position(|&l| l == now).unwrap_or(0) as i32;
                    Look::ALL[(at + step).rem_euclid(Look::ALL.len() as i32) as usize]
                }
                None if step > 0 => Look::ALL[0],
                None => Look::ALL[Look::ALL.len() - 1],
            };
            p.set_look(next);
        }
        SCALE_ROW if below => p.scale = p.scale.stepped(step),
        LOOK_ROW => p.set_color_look(p.color_look().stepped(step)),
        SMOOTH_ROW if smooth_acts(p) => p.smooth = !p.smooth,
        EFFECTS_ROW => p.effects = p.effects.stepped(step),
        STEADY_ROW => p.steady = p.steady.stepped(step),
        CORNERS_ROW if p.steady != Steady::Off => p.steady_corners = !p.steady_corners,
        TEXTURES_ROW if p.steady != Steady::Off => p.steady_textures = !p.steady_textures,
        CLEAR_MAPS_ROW => p.clear_maps = !p.clear_maps,
        WIDESCREEN_ROW => p.widescreen = p.widescreen.stepped(step),
        GROUNDING_ROW => {
            // Off, Original, Contact, round (the owner, Nov 23: "when I open it, it's off, original, and this").
            let at = match (p.grounding, p.ground_way) {
                (false, _) => 0,
                (true, GroundWay::Original) => 1,
                (true, GroundWay::Contact) => 2,
            };
            let next = (at + step).rem_euclid(3);
            p.grounding = next != 0;
            if next != 0 {
                p.ground_way = if next == 2 { GroundWay::Contact } else { GroundWay::Original };
            }
        }
        LIGHTING_ROW => {
            // Original, Soft edges, Real lamp, round (the owner, Nov 21: "It's off, soft edges, and real lamp"). The old
            // hard line, which only SH Studio's save sets, stands at Soft edges' place and is left by any step.
            let at = match (p.lighting, p.light_way) {
                (false, _) => 0,
                (true, LightWay::Lamp) => 2,
                (true, _) => 1,
            };
            let hard = p.lighting && p.light_way == LightWay::Today;
            let next = if hard && step > 0 { 1 } else { (at + step).rem_euclid(3) };
            p.lighting = next != 0;
            if next != 0 {
                p.light_way = if next == 2 { LightWay::Lamp } else { LightWay::Soft };
            }
        }
        SIZE_ROW if below => {
            let count = Picture::sizes_on(lines).max(p.size) as i32 + 1;
            p.size = (p.size as i32 + step).rem_euclid(count) as u8;
        }
        RESOLUTION_ROW => {
            let now = match p.resolution {
                Resolution::Native => 0,
                Resolution::Times(n) => n as i32,
            };
            let count = Picture::levels_below(lines).max(now as u8) as i32 + 1;
            let next = (now + step).rem_euclid(count);
            p.resolution = if next == 0 { Resolution::Native } else { Resolution::Times(next as u8) };
        }
        _ => {}
    }
}

/// A frame of the page in its step (the highlight at rest): Up and Down, Left and Right; cancel or a shoulder button
/// leaves (true).
pub(super) fn control(w: &mut World, services: &mut Services<'_>) -> bool {
    // Up and Down repeat while held, as the game's own lists (the owner, Nov 30: "when I just hold it, it will go down
    // or up... behaving like a normal menu"; Version 1's page took a new press only). A row's value: a new press only.
    let (_, pressed, repeated, _) = pad(w);
    let o = &mut w.options_screen;
    if o.highlight_time == HIGHLIGHT_FRAMES {
        o.graphics_before = o.graphics_chosen;
        let n = ROWS.len() as i32;
        for (dir, by) in [(Buttons::MOVE_UP, n - 1), (Buttons::MOVE_DOWN, 1)] {
            if repeated.any(dir) {
                menu_sound(w, services, SOUND_MOVE);
                let o = &mut w.options_screen;
                o.graphics_chosen = (o.graphics_chosen + by) % n;
                o.highlight_time = 0;
                w.options_screen.graphics_first = first_shown(w);
            }
        }
        if pressed.any(Buttons::MOVE_RIGHT | Buttons::MOVE_LEFT) {
            menu_sound(w, services, SOUND_MOVE);
            let by = if pressed.any(Buttons::MOVE_RIGHT) { 1 } else { -1 };
            step(w, w.options_screen.graphics_chosen, by);
        }
    }
    let cancel = super::cancel(w);
    if pressed.any(cancel | super::SHOULDERS) {
        menu_sound(w, services, if pressed.any(cancel) { SOUND_CANCEL } else { SOUND_CONFIRM });
        return true;
    }
    false
}

/// `s` with its top left at (`x`, `y`) on the screen, in string colour `colour`.
fn write(w: &mut World, services: &mut Services<'_>, x: i32, y: i32, s: &[u8], colour: i32) {
    text::set_string_colour(w, colour);
    text::set_string_position(w, x, y);
    text::set_string_layer(w, super::TEXT_LAYER);
    text::draw_text(w, services.canvas, s);
}

/// The page's heading, the rows shown with their values, the chosen one's arrows, the arrows that say the list goes on
/// and the help line (the underline and bullets: options.rs `draw_highlight_and_bullets`).
pub(super) fn draw(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let ((heading, first, step), help_y) = places(w);
    let x = 160 - width(w, HEADING) / 2;
    write(w, services, x, heading, HEADING, WHITE);
    let chosen = w.options_screen.graphics_chosen;
    let top = first_shown(w);
    for row in top..top + SHOWN {
        draw_row(w, services, links, row, (0, VALUE_X), first + (row - top) * step, row == chosen);
    }
    draw_more(w, links, (first, step), top, ROWS.len() as i32);
    let line = help(w, chosen);
    let x = 160 - width(w, line.as_bytes()) / 2;
    write(w, services, x, help_y, line.as_bytes(), WHITE);
    if super::show_game::available(w) {
        super::show_game::draw_hint(w, services, links, false);
    }
}

/// Row `row`'s label and value (grey while it does not act now) with its top at `y`, its label `places.0` left of its
/// place on the page and its value centred on `places.1`; the arrows (Extra Options' pair, moved with the value) when
/// it is the chosen one (`arrows_on`).
fn draw_row(w: &mut World, services: &mut Services<'_>, links: &mut Links, row: i32, places: (i32, i32), y: i32, arrows_on: bool) {
    let (held, _, _, _) = pad(w);
    let below = below_native(w);
    let still = (sub_row(row) && w.picture.steady == Steady::Off) || (row == SMOOTH_ROW && !smooth_acts(&w.picture)) || (row == SIDE_ROW && w.window.readout == Readout::Off);
    let colour = if ((row == SCALE_ROW || row == SIZE_ROW) && !below) || still { GREYED } else { WHITE };
    let value = values(w)[row as usize].clone();
    let vx = places.1 - width(w, &value) / 2;
    let x = (if set_in(row) { LABEL_X + SUB_ROW_IN } else { LABEL_X }) - places.0;
    write(w, services, x, y, ROWS[row as usize], colour);
    write(w, services, vx, y, &value, colour);
    if arrows_on {
        let moved = places.1 - VALUE_X;
        let inner = ((ARROW_IN.0 + moved).min(vx - ARROW_GAP), (ARROW_IN.1 + moved).max(vx + width(w, &value) + ARROW_GAP));
        arrows(w, links, held, inner, y);
    }
}

/// Show the game's band (show_game.rs, Version 1's): the chosen row at the band's line `y`, its label 32 further left
/// than on the page (at x 32) and its value centred where the widest value the page shows has its held right arrow end
/// at x 294 (`band_value_x`). Returns which row it is and of how many.
pub(super) fn draw_band_row(w: &mut World, services: &mut Services<'_>, links: &mut Links, y: i32) -> (usize, usize) {
    let chosen = w.options_screen.graphics_chosen.clamp(0, ROWS.len() as i32 - 1);
    let value_x = band_value_x(w);
    draw_row(w, services, links, chosen, (BAND_LABEL_IN, value_x), y, true);
    (chosen as usize, ROWS.len())
}

/// The band's labels: this far left of the page's (Version 1's x 32 for the page's 64).
const BAND_LABEL_IN: i32 = 32;
/// The band's held right arrow: its tip this far past the arrow's inner edge, and the furthest it reaches (Version 1's
/// "Moving Only" put the values' centre at x 226).
const HELD_TIP: i32 = 9;
const BAND_RIGHT: i32 = 294;

/// The band's value centre: where the widest value any row shows has its held right arrow end at x 294.
fn band_value_x(w: &World) -> i32 {
    let widest = every_value(w).iter().map(|v| width(w, v)).max().unwrap_or(0);
    BAND_RIGHT - HELD_TIP - ARROW_GAP - widest + widest / 2
}

/// Every value the page's rows show (on this screen: its Resolutions and Sizes).
fn every_value(w: &World) -> Vec<Vec<u8>> {
    let label = |s: &str| s.replace(' ', "_").into_bytes();
    let p = &w.picture;
    let mut all: Vec<Vec<u8>> = ["Original", "Native", "Custom", "Auto", "On", "Off", "Full_Color", "Jitter", "Original_Dither", "Original_Fine", "Window", "Full_Screen", "Zoom_Movies", "Soft_edges", "Real_lamp", "Hard_edges", "240", "120", "60", "30"]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    all.extend(engine::picture::Scale::ALL.iter().map(|s| label(s.label())));
    all.extend(Steady::ALL.iter().map(|s| label(s.label())));
    let levels = Picture::levels_below(w.screen_lines).max(match p.resolution {
        Resolution::Native => 0,
        Resolution::Times(n) => n,
    });
    all.extend((1..=levels).map(|n| resolution_label(Resolution::Times(n)).into_bytes()));
    all.extend((1..=Picture::sizes_on(w.screen_lines).max(p.size)).map(|n| format!("{n}x").into_bytes()));
    all
}

/// The underline's length for each row, as Extra Options' `EXTRA_WIDTHS` (its right end 121 less, from the screen's
/// centre): the label's end, as Version 1's `line_end` (Extra Options' 157 for "Weapon Control").
pub(super) fn line_widths(w: &World) -> Vec<i32> {
    let past = 157 - width(w, b"Weapon_Control");
    ROWS.iter().map(|label| width(w, label) + past).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::picture::Scale;

    /// Resolution steps through Native and the levels below the screen; Screen Scale and Size act only below native.
    #[test]
    fn the_rows_step_by_the_screen() {
        let mut w = World::default();
        w.screen_lines = 720;
        step(&mut w, SCALE_ROW, 1);
        assert_eq!(w.picture.scale, Scale::Original, "at native Screen Scale does not act");
        for want in [Resolution::Times(1), Resolution::Times(2), Resolution::Times(3), Resolution::Native] {
            step(&mut w, RESOLUTION_ROW, 1);
            assert_eq!(w.picture.resolution, want);
        }
        step(&mut w, RESOLUTION_ROW, -1);
        assert_eq!(w.picture.resolution, Resolution::Times(3));
        step(&mut w, SCALE_ROW, 1);
        assert_eq!(w.picture.scale, Scale::Sharpest);
        for want in [1, 2, 3, 0] {
            step(&mut w, SIZE_ROW, 1);
            assert_eq!(w.picture.size, want);
        }
        assert_eq!(help(&w, SCALE_ROW), "(Pixel_Perfect)_Square_pixels");
        w.screen_lines = 600;
        assert_eq!(help(&w, SCALE_ROW), "At_a_Resolution_below_Native", "3x is 672 lines: drawn native on 600");
        // Clear Maps (Version 1's last row): On and Off, each step.
        assert!(w.picture.clear_maps);
        let maps = CLEAR_MAPS_ROW as usize;
        assert_eq!((values(&w)[maps].as_slice(), help(&w, CLEAR_MAPS_ROW).as_str()), (&b"On"[..], "Maps_from_clearer_pictures"));
        step(&mut w, CLEAR_MAPS_ROW, 1);
        assert_eq!((values(&w)[maps].as_slice(), help(&w, CLEAR_MAPS_ROW).as_str()), (&b"Off"[..], "The_game's_own_maps"));
        step(&mut w, CLEAR_MAPS_ROW, -1);
        assert!(w.picture.clear_maps);
        // Lighting (the Remaster's own last row): Native's Per-pixel with the Real lamp by default; Original, Soft
        // edges and Real lamp round, each step (the owner, Nov 21). The old hard line, from SH Studio's save alone,
        // reads Hard edges and any step leaves it.
        let lighting = |w: &World| (String::from_utf8(values(w)[LIGHTING_ROW as usize].clone()).unwrap(), help(w, LIGHTING_ROW));
        assert_eq!(lighting(&w), ("Real_lamp".to_string(), "Per_pixel,_as_a_hand_lamp".to_string()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!(lighting(&w), ("Original".to_string(), "The_original's_light".to_string()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!(lighting(&w), ("Soft_edges".to_string(), "Per_pixel,_the_sides_fading".to_string()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way), (true, LightWay::Lamp));
        step(&mut w, LIGHTING_ROW, -1);
        assert_eq!((w.picture.lighting, w.picture.light_way), (true, LightWay::Soft));
        w.picture.light_way = LightWay::Today;
        assert_eq!(lighting(&w), ("Hard_edges".to_string(), "Per_pixel,_a_hard_line".to_string()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way), (true, LightWay::Soft));
        w.picture.light_way = LightWay::Today;
        step(&mut w, LIGHTING_ROW, -1);
        assert!(!w.picture.lighting);
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way), (true, LightWay::Soft));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way), (true, LightWay::Lamp));
        // Grounding (under Lighting): Original when the settings have no line for it (the owner's default, Nov 26);
        // Off, Original, Contact, round.
        let grounding = |w: &World| (String::from_utf8(values(w)[GROUNDING_ROW as usize].clone()).unwrap(), help(w, GROUNDING_ROW));
        assert_eq!(grounding(&w), ("Original".to_string(), "Shade_where_things_meet".to_string()));
        assert!(w.picture.grounding && w.picture.lighting, "the Lighting row as it was");
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!(grounding(&w), ("Contact".to_string(), "The_same,_rooms_kept_brighter".to_string()));
        assert_eq!((w.picture.grounding, w.picture.ground_way), (true, GroundWay::Contact));
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!(grounding(&w), ("Off".to_string(), "No_shade_where_things_meet".to_string()));
        assert!(!w.picture.grounding, "round to Off");
        step(&mut w, GROUNDING_ROW, -1);
        assert_eq!((w.picture.grounding, w.picture.ground_way), (true, GroundWay::Contact), "Left from Off: Contact");
        step(&mut w, GROUNDING_ROW, -1);
        assert_eq!((w.picture.grounding, w.picture.ground_way), (true, GroundWay::Original));
        step(&mut w, GROUNDING_ROW, -1);
        assert!(!w.picture.grounding);
    }

    /// Frame Rate (under Look): Native, then at most 240, 120, 60 and 30, round; none of a look's rows. Its help line
    /// names the screen's rate once the window told it, and says so where the screen shows fewer than asked.
    #[test]
    fn the_frame_rate_row() {
        let mut w = World::default();
        w.screen_lines = 720;
        let row = |w: &World| (String::from_utf8(values(w)[FRAME_RATE_ROW as usize].clone()).unwrap(), help(w, FRAME_RATE_ROW));
        assert_eq!(row(&w), ("Native".to_string(), "The_screen's_own_rate".to_string()));
        w.window.screen_rate = 120;
        assert_eq!(row(&w).1, "The_screen's_own_rate:_120");
        let look = w.picture.look();
        step(&mut w, FRAME_RATE_ROW, 1);
        assert_eq!(row(&w), ("240".to_string(), "This_screen_shows_up_to_120".to_string()));
        step(&mut w, FRAME_RATE_ROW, 1);
        assert_eq!(row(&w), ("120".to_string(), "At_most_120_pictures_a_second".to_string()));
        step(&mut w, FRAME_RATE_ROW, 1);
        assert_eq!((w.window.frame_rate, row(&w).0), (FrameRate::AtMost(60), "60".to_string()));
        step(&mut w, FRAME_RATE_ROW, 1);
        assert_eq!(row(&w), ("30".to_string(), "At_most_30_pictures_a_second".to_string()));
        assert_eq!(w.picture.look(), look, "the look as it was");
        step(&mut w, FRAME_RATE_ROW, 1);
        assert_eq!(w.window.frame_rate, FrameRate::Native, "round");
        step(&mut w, FRAME_RATE_ROW, -1);
        assert_eq!(w.window.frame_rate, FrameRate::AtMost(30));
    }

    /// Performance (the last row): Off, Frame Rate, Full, round; none of the picture's rows, so no program is asked for
    /// it and the look stays; Off from the start.
    #[test]
    fn the_performance_row() {
        let mut w = World::default();
        w.screen_lines = 720;
        assert_eq!((READOUT_ROW as usize, SIDE_ROW as usize), (ROWS.len() - 2, ROWS.len() - 1));
        // Side, set in under it: grey and still while Performance is Off.
        assert!(set_in(SIDE_ROW));
        step(&mut w, SIDE_ROW, 1);
        assert_eq!((w.window.readout_side, help(&w, SIDE_ROW).as_str()), (Side::Right, "With_Frame_Rate_or_Full_above"));
        let row = |w: &World| (String::from_utf8(values(w)[READOUT_ROW as usize].clone()).unwrap(), help(w, READOUT_ROW));
        assert_eq!(row(&w), ("Off".to_string(), "No_numbers_on_the_screen".to_string()));
        let before = w.picture;
        step(&mut w, READOUT_ROW, 1);
        assert_eq!((w.window.readout, row(&w)), (Readout::FrameRate, ("Frame_Rate".to_string(), "Pictures_a_second,_at_the_top".to_string())));
        assert_eq!(help(&w, SIDE_ROW), "In_the_bar_right_of_the_picture");
        step(&mut w, SIDE_ROW, 1);
        assert_eq!((w.window.readout_side, help(&w, SIDE_ROW).as_str()), (Side::Left, "In_the_bar_left_of_the_picture"));
        step(&mut w, SIDE_ROW, -1);
        assert_eq!(w.window.readout_side, Side::Right, "Left or Right: the other side");
        step(&mut w, READOUT_ROW, 1);
        assert_eq!((w.window.readout, row(&w)), (Readout::Full, ("Full".to_string(), "The_Mac's_load,_as_macmon's".to_string())));
        // No room beside the picture (the window tells): both rows say so while it is on; Off says nothing of it.
        w.window.readout_no_room = true;
        assert_eq!((help(&w, READOUT_ROW).as_str(), help(&w, SIDE_ROW).as_str()), ("No_room_beside_the_picture_here", "No_room_beside_the_picture_here"));
        w.window.readout = Readout::Off;
        assert_eq!((help(&w, READOUT_ROW).as_str(), help(&w, SIDE_ROW).as_str()), ("No_numbers_on_the_screen", "With_Frame_Rate_or_Full_above"));
        (w.window.readout, w.window.readout_no_room) = (Readout::Full, false);
        step(&mut w, READOUT_ROW, 1);
        assert_eq!(w.window.readout, Readout::Off, "round");
        step(&mut w, READOUT_ROW, -1);
        assert_eq!(w.window.readout, Readout::Full);
        assert_eq!(w.picture, before, "the picture as it was");
        assert!(one_switch(&before, 720).iter().all(|(label, _)| !label.starts_with("Performance") && !label.starts_with("Side")), "no programs asked for them");
    }

    /// Color Look steps through its three values (round). Look: Original sets its rows, Native its own, every other row
    /// as it is; Left and Right step between the two; a row of the look changed afterwards reads Custom, and from Custom
    /// Right goes to Original, Left to Native.
    #[test]
    fn the_look_row() {
        let mut w = World::default();
        w.screen_lines = 720;
        let look = |w: &World| values(w)[LOOK_ROW as usize].clone();
        assert_eq!(look(&w), b"Jitter");
        step(&mut w, LOOK_ROW, 1);
        assert_eq!((look(&w), help(&w, LOOK_ROW)), (b"Original_Dither".to_vec(), "The_original's_colors_and_dither".to_string()));
        step(&mut w, LOOK_ROW, 1);
        assert_eq!(look(&w), b"Full_Color");
        step(&mut w, LOOK_ROW, -1);
        step(&mut w, LOOK_ROW, -1);
        assert_eq!((look(&w), w.picture.original_dither), (b"Jitter".to_vec(), false), "never the dither with the jitter");
        let row = |w: &World| (values(w)[LOOKS_ROW as usize].clone(), help(w, LOOKS_ROW));
        // A game started with no settings: Native. Effects Original Dither (Native's is Original Fine): Custom. Right:
        // Original, its rows; Size and Clear Maps kept.
        assert_eq!(row(&w), (b"Native".to_vec(), "Native_resolution,_your_look".to_string()));
        step(&mut w, EFFECTS_ROW, -1);
        step(&mut w, SIZE_ROW, 1);
        step(&mut w, CLEAR_MAPS_ROW, 1);
        let (size, maps) = (w.picture.size, w.picture.clear_maps);
        assert_eq!(row(&w), (b"Custom".to_vec(), "Left/Right:_Original_or_Native".to_string()));
        step(&mut w, LOOKS_ROW, 1);
        assert_eq!(row(&w), (b"Original".to_vec(), "The_original's_look".to_string()));
        let v = values(&w);
        assert_eq!(
            [&v[RESOLUTION_ROW as usize], &v[SCALE_ROW as usize], &v[LOOK_ROW as usize], &v[EFFECTS_ROW as usize], &v[STEADY_ROW as usize], &v[LIGHTING_ROW as usize]].map(|v| v.as_slice()),
            [&b"Original"[..], b"Original", b"Original_Dither", b"Original_Dither", b"Off", b"Original"]
        );
        assert_eq!((w.picture.size, w.picture.clear_maps), (size, maps));
        // Steady 3D changed afterwards: Custom; Left: Native, its rows, Steady 3D as it was left.
        step(&mut w, STEADY_ROW, 1);
        assert_eq!(row(&w).0, b"Custom");
        step(&mut w, LOOKS_ROW, -1);
        assert_eq!(row(&w), (b"Native".to_vec(), "Native_resolution,_your_look".to_string()));
        assert_eq!((w.picture.resolution, look(&w), w.picture.effects, w.picture.steady), (Resolution::Native, b"Jitter".to_vec(), Effects::Fine, Steady::On));
        // Smooth (under Color Look): Native's On; Off reads Custom, On Native again; grey and still with Original
        // Dither, which Original sets with Smooth Off.
        assert_eq!((values(&w)[SMOOTH_ROW as usize].as_slice(), help(&w, SMOOTH_ROW).as_str()), (&b"On"[..], "Full_color_without_its_steps"));
        step(&mut w, SMOOTH_ROW, 1);
        assert_eq!((w.picture.smooth, row(&w).0, help(&w, SMOOTH_ROW)), (false, b"Custom".to_vec(), "Full_color_in_the_game's_steps".to_string()));
        step(&mut w, SMOOTH_ROW, -1);
        assert_eq!((w.picture.smooth, row(&w).0), (true, b"Native".to_vec()));
        // Lighting is one of Native's rows (Per-pixel, either way): Original reads Custom, Per-pixel Native again.
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, row(&w).0), (false, b"Custom".to_vec()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way, row(&w).0), (true, LightWay::Soft, b"Native".to_vec()));
        step(&mut w, LIGHTING_ROW, 1);
        assert_eq!((w.picture.lighting, w.picture.light_way, row(&w).0), (true, LightWay::Lamp, b"Native".to_vec()));
        // Grounding is one of Native's rows (the owner, Nov 26: on, in either way, as the lighting): Off reads Custom;
        // Original sets it Off.
        assert!(w.picture.grounding, "Native set it on");
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!((w.picture.grounding, w.picture.ground_way, row(&w).0), (true, GroundWay::Contact, b"Native".to_vec()));
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!((w.picture.grounding, row(&w).0), (false, b"Custom".to_vec()));
        step(&mut w, LOOKS_ROW, 1);
        assert_eq!((row(&w).0, w.picture.lighting, w.picture.smooth, w.picture.grounding), (b"Original".to_vec(), false, false, false));
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!(row(&w).0, b"Custom", "Original with the grounding on");
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!(row(&w).0, b"Custom", "and with the grounding's other way");
        step(&mut w, GROUNDING_ROW, 1);
        assert_eq!(row(&w).0, b"Original");
        assert_eq!(help(&w, SMOOTH_ROW), "With_Full_Color_or_Jitter_above");
        step(&mut w, SMOOTH_ROW, 1);
        assert!(!w.picture.smooth, "still with Original Dither");
        step(&mut w, LOOKS_ROW, 1);
        assert_eq!((row(&w).0, w.picture.smooth, w.picture.grounding, w.picture.effects), (b"Native".to_vec(), true, true, Effects::Fine));
    }

    /// Steady 3D (Version 1's rows): Off, On, Moving Only round; Corners and Textures still while it is Off; the help
    /// lines Version 1's, "At Resolution Original only" while the picture is not drawn at the game's own pixels.
    #[test]
    fn steady_3d_rows() {
        let mut w = World::default();
        w.screen_lines = 720;
        assert_eq!(help(&w, STEADY_ROW), "At_Resolution_Original_only", "at Native the 3D is steady");
        step(&mut w, RESOLUTION_ROW, 1);
        assert_eq!(help(&w, STEADY_ROW), "The_console's_jumpy_3D");
        assert_eq!(help(&w, CORNERS_ROW), "With_On_or_Moving_Only_above");
        step(&mut w, CORNERS_ROW, 1);
        assert!(w.picture.steady_corners, "still while Steady 3D is Off");
        step(&mut w, STEADY_ROW, -1);
        assert_eq!((values(&w)[STEADY_ROW as usize].as_slice(), help(&w, STEADY_ROW).as_str()), (&b"Moving_Only"[..], "Steady_characters_only"));
        step(&mut w, CORNERS_ROW, 1);
        assert_eq!((w.picture.steady_corners, help(&w, CORNERS_ROW).as_str()), (false, "Corners_snap_to_whole_pixels"));
        step(&mut w, STEADY_ROW, 1);
        step(&mut w, STEADY_ROW, 1);
        assert_eq!((w.picture.steady, help(&w, STEADY_ROW).as_str()), (Steady::On, "Steady_3D_everywhere"));
        assert_eq!(help(&w, TEXTURES_ROW), "Textures_placed_by_depth");
        step(&mut w, TEXTURES_ROW, 1);
        assert_eq!(help(&w, TEXTURES_ROW), "Textures_flat,_as_the_console");
    }

    /// The rows' places: the game's Extra Options' (the heading at y 20, the rows from y 64, 16 apart), its eight shown,
    /// the last one's underline (14 under its top) and the arrow under the list above the help line, the arrow over the
    /// list under the heading; the page's fifteen do not fit, so the list moves.
    #[test]
    fn the_rows_sit_as_the_games_own() {
        let ((heading, first, step), help_y) = places(&World::default());
        assert_eq!(((heading, first, step), help_y, SHOWN), ((20, 64, 16), 207, 8));
        let last = first + (SHOWN - 1) * step;
        assert!(last + 14 < last + MORE_BELOW && last + MORE_BELOW + 8 < help_y, "the lower arrow between the last underline and the help line");
        assert!(heading + 16 < first - MORE_ABOVE && first - MORE_ABOVE + 8 < first, "the upper arrow between the heading and the first row");
        assert!(ROWS.len() as i32 > SHOWN);
    }

    /// The list moves with the chosen row, the least that keeps it among the eight shown: Down from the first row it
    /// stays until the chosen row is past the eighth, then moves a row at a time to the last; Up from there it stays
    /// until the chosen row is the first shown, then moves a row at a time to the first; round, Up from the first row
    /// shows the last eight and Down from the last the first eight. The page opened again (its first row chosen) shows
    /// from its first row, wherever the list stood.
    #[test]
    fn the_list_moves_with_the_chosen_row() {
        let mut w = World::default();
        let n = ROWS.len() as i32;
        let go = |w: &mut World, by: i32| {
            w.options_screen.graphics_chosen = (w.options_screen.graphics_chosen + by).rem_euclid(n);
            w.options_screen.graphics_first = first_shown(w);
            first_shown(w)
        };
        for row in 1..n {
            assert_eq!(go(&mut w, 1), (row + 1 - SHOWN).max(0), "down to row {row}");
        }
        for row in (0..n - 1).rev() {
            assert_eq!(go(&mut w, -1), row.min(n - SHOWN), "up to row {row}");
        }
        assert_eq!(go(&mut w, -1), n - SHOWN, "up from the first row: the last eight");
        assert_eq!(go(&mut w, 1), 0, "down from the last row: the first eight");
        w.options_screen.graphics_first = n - SHOWN;
        assert_eq!(first_shown(&w), 0, "opened again on its first row");
    }
}
