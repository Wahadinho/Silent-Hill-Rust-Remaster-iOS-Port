// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The paper map screen (P8; facts: the translation's screens/paper_map.rs and core/play_states.rs:55-70, Version 2's
//! screens/paper_map.rs): the paper map of the part of the town Harry is in, opened with the map button or from the
//! inventory, with his place as an arrow and the markings he made (one story flag each). The enter button zooms in to
//! twice the size around Harry and the left stick then moves the view; zoomed out, up and down turn to the paper map of
//! the floor above or below, if Harry has it. The places' scripts draw a paper map too (map1_s06, map2_s00): the
//! drawing functions here are theirs as well (`draw_map`, `draw_markings`, `draw_harry`, `draw_closing_frames`).
//!
//! **Kept, the game's own:** every step and its order, the zoom (Q12: 1 the whole map, 0 zoomed in; the scale half of
//! it plus 0.5; 196 a step), the view's centre (Q12 map pixels, 0-160 and 0-120) moved by the stick's push past its
//! dead zone x 16384 / 75 a step, Harry's place on each paper map by the game's own integer shifts and tables (the
//! chunk tables are the disc's, `records::paper_maps`), the markings by story flag, the floors, the sounds, the play
//! time counted, the music paused under the map, and the game's least frames a step set to 1 as the map opens (the
//! paper-map pacing: from here the game runs at 60 steps a second until something sets it back; the owner's limit,
//! left exactly as it is).
//!
//! **Removed, the console's:** the screen memory the map covered kept aside and put back; the map read as tiles of
//! 128 x 128 texels at a place in screen memory (each paper map is one picture, drawn as one: `draw_map`); the
//! drive's seeks ahead of a read; the interlaced screen's buffer swaps; the darkening's 63 subtractions of a grey tile
//! from the picture on screen (a read-back): the frames are kept (the tick held, as the original's loop held it) and
//! the darkening is the level `held_darkening` gives over the held picture (the engine's held scene, E4).
//!
//! **Fixed, the original's bug:** the map was drawn one texel short across and down (its last column and row never
//! drawn: a black line at the screen's right edge); it is drawn whole.
//!
//! **Widescreen (the owner, Dec 12: "When it's in full screen, it is in 4:3, but when I zoom, it smoothly fills the full
//! screen"; "smoothly widens with the same speed when we zoom in and zoom out"):** on a picture wider than the 4:3 the
//! map on its screen is drawn at its zoom across the whole picture and ends where its own picture ends
//! (`draw_map_across`), and it is drawn at the view's scroll held the least it must for the map and the picture to lie
//! one within the other (`held_scroll`): narrower than the picture, the map lies whole in it; wider, it fills it, never
//! a strip past the map's edge. So the whole map is the 4:3 as ever, and it widens with the zoom itself, step for step,
//! in and out alike. Its marks and Harry's arrow are drawn at the same scroll. Drawing only: the view, the zoom and their
//! limits are the game's; Widescreen Off draws as ever.
//!
//! Draws: the game links its draws into the screen's numbered lists (the map at 4, the markings at 3, Harry's arrow and
//! the floor arrows at 2, the closing frames at 0), each drawn last-linked first, from the far list to list 0. `Links`
//! keeps them in that order and adds them to the canvas at the picture's layer (in front of the 3D picture, behind
//! every overlay layer: the fade is drawn over the map).

use std::cmp::Reverse;

use engine::Services;
use engine::controller::Buttons;
use engine::draw2d::{Blend, Canvas, Corners, Draw, DrawKind, Point, Rect, Rgb, Screen, Shape, TexId, Tint};
use engine::named::Value;

use crate::fade::{self, PICTURE_LAYER, at};
use crate::records::paper_maps::{
    FIRST_MARKINGS_FILE, HOSPITAL_COLUMNS, HOSPITAL_PLACES, OTHER_HOSPITAL_COLUMNS, OTHER_HOSPITAL_PLACES,
    SCHOOL_COLUMNS, SCHOOL_PLACES,
};
use crate::{GameState, LoadWait, PlayState, World, maths, sound, states};

// ---- The screen's state ----

/// The paper map screen's values, and the pictures in the paper map's place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaperMap {
    /// The paper map shown, and the one turned to.
    pub map: u8,
    pub next_map: u8,
    /// The markings read last, past the first markings' file (-1: none).
    pub markings_loaded: i8,
    /// The view's centre zoomed in, Q12 map pixels (0-160, 0-120; x -1: not chosen yet).
    pub view_x: i32,
    pub view_y: i32,
    /// How far out the map is zoomed, Q12: 4096 the whole map, 0 zoomed in; the scale is half of it plus 0.5.
    pub zoom: i16,
    /// Zoomed in, or zooming in.
    pub zoomed_in: bool,
    /// The paper map's picture and the markings' picture in the paper map's place: their requests in the file queue
    /// (the last read of each; the screen and the places' scripts read them).
    pub picture: Option<u32>,
    pub markings_picture: Option<u32>,
    /// The paper map the map's picture is of (Clear Maps takes each map's own finer pictures).
    pub picture_of: Option<i32>,
    /// Clear Maps' finer pictures on the card (the app's: `FinerMaps`).
    pub finer: FinerMaps,
    /// Where the tick is held inside a step (the screen's clear, the darkening as it closes from the inventory).
    pub held: Held,
}

/// Clear Maps (Version 1's feature): the finer pictures of paper maps on the card, each with the paper map it is of
/// (the game's number, fog and other world apart): its paper, standing in for the map's picture, and its marks,
/// standing in for the markings' picture. The app puts them here (SH Studio's finished pictures, read as they are
/// saved); with Clear Maps on, the map's draws take them in place of the game's own, the same draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinerMaps {
    pub paper: Vec<(i32, TexId)>,
    pub marks: Vec<(i32, TexId)>,
}

impl FinerMaps {
    fn of(list: &[(i32, TexId)], map: Option<i32>) -> Option<TexId> {
        let map = map?;
        list.iter().find(|(m, _)| *m == map).map(|(_, t)| *t)
    }
}

/// The picture the map is drawn from: Clear Maps' finer paper of the map read, when on and there is one; else the
/// game's own.
fn map_texture(w: &World) -> Option<TexId> {
    let own = w.paper_map.picture.and_then(|n| w.files.picture(n))?;
    let finer = w.picture.clear_maps.then(|| FinerMaps::of(&w.paper_map.finer.paper, w.paper_map.picture_of)).flatten();
    Some(finer.unwrap_or(own))
}

/// The picture paper map `map`'s marks are drawn from: Clear Maps' finer marks of that map, when on and there are
/// some (maps sharing one markings' picture each have their own); else the game's own.
fn markings_texture(w: &World, map: i32) -> Option<TexId> {
    let own = w.paper_map.markings_picture.and_then(|n| w.files.picture(n))?;
    let finer = w.picture.clear_maps.then(|| FinerMaps::of(&w.paper_map.finer.marks, Some(map))).flatten();
    Some(finer.unwrap_or(own))
}

/// What holds the screen's tick inside its step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Held {
    #[default]
    None,
    /// The screen's clear as the map opens: a frame passes (the original's clear waits for one).
    ScreenClear,
    /// Closing back to the inventory: the frame shown again, then the picture darkened over 63 frames, then the wait
    /// for the loads.
    Darkening,
}

// ---- The game's values ----

/// The screen's steps: open, read another floor's map, show, fade out to turn to another floor, fade out to close.
pub const OPEN: i32 = 0;
pub const READ: i32 = 1;
pub const SHOW: i32 = 2;
pub const TURN: i32 = 3;
pub const CLOSE: i32 = 4;

/// The paper map screen's screen: 320 across, 448 lines (the map's rows are two lines each). A paper map picked up is
/// shown on it too (maps/pickups.rs), as the game shows it.
pub(crate) const MAP_SCREEN: Screen = Screen { width: 320, height: 448 };
/// Play's screen, set again on going back to play.
pub(crate) const PLAY_SCREEN: Screen = Screen { width: 320, height: 224 };

/// The sound of the map opening, closing and turning.
const MAP_SOUND: i32 = 1308;

/// The actions in the options' controls: enter, cancel, the map.
const ENTER: usize = 0;
const CANCEL: usize = 1;
const MAP: usize = 12;

/// Q12 one; the zoom's step a frame.
const ONE: i32 = 4096;
const ZOOM_STEP: i32 = 196;

/// The view's move a step: the stick's push x 16384 / 75; its reach, 160 and 120 map pixels (Q12).
const VIEW_MOVE: i32 = 16384;
const VIEW_MOVE_DIVISOR: i32 = 75;
const VIEW_X_MOST: i32 = 160 * ONE;
const VIEW_Y_MOST: i32 = 120 * ONE;

/// The frames the darkening holds as the map closes to the inventory: the frame shown again, then 63 darkening ones,
/// each taking 8 more off every colour.
const DARKENING_FRAMES: i32 = 64;
const DARKENING_STEP: i32 = 8;

/// What `draw_markings` draws: the marks whose story flags are set, or one mark (a flag's) at `shade`.
pub const SET_MARKS: i32 = 1;
pub const ONE_MARK: i32 = 2;

/// The game's tags on the screen's draws: the paper map's picture (the app finds the map by it), the marks, Harry's
/// arrow, the floor arrows, the closing frames.
pub const PAPER_MAP: DrawKind = DrawKind(80);
pub const MARKS: DrawKind = DrawKind(81);
pub const HARRY_ARROW: DrawKind = DrawKind(82);
pub const FLOOR_ARROWS: DrawKind = DrawKind(83);
pub const CLOSING_FRAMES: DrawKind = DrawKind(84);

/// The screen's lists the draws are linked into.
const MAP_LIST: u8 = 4;
const MARKS_LIST: u8 = 3;
const ARROWS_LIST: u8 = 2;
const FRAMES_LIST: u8 = 0;

/// `(a * b) >> 12` on the 64-bit product.
fn mul_q12(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 12) as i32
}

/// Whether Harry has paper map `map` (the save holds a bit for each of the 32 a word can hold; the game has 24).
fn has_paper_map(w: &World, map: i32) -> bool {
    (0..32).contains(&map) && w.save.paper_maps >> map & 1 != 0
}

/// Entry `i` of the floors' table (paper map `i / 2`'s floor above, then below; 0 none, past the table too).
fn floor(w: &World, i: i32) -> i32 {
    let floors = &w.data.paper_maps.floors;
    usize::try_from(i).ok().and_then(|i| floors.get(i / 2).map(|f| f[i % 2] as i32)).unwrap_or(0)
}

/// The game state's step to `step`, the steps below it and the step's time from 0.
fn set_step(w: &mut World, step: i32) {
    let s = &mut w.states;
    s.steps = [step, 0, 0];
    s.step_time = 0;
}

/// Back to the game state before this one (which becomes the one before), at its first step, the play state to
/// gameplay.
fn back_to_previous_state(w: &mut World) {
    let s = &mut w.states;
    let current = s.game_state;
    s.game_state = s.previous;
    s.previous = current;
    s.state_time = 0;
    set_step(w, 0);
    states::set_play_state(w, PlayState::Gameplay);
}

/// A view coordinate (Q12) as the scroll at the zoom: the view's centre at the zoom's share from the map's corner.
fn scroll(w: &World, view: i32) -> u16 {
    (view.wrapping_sub(mul_q12(w.paper_map.zoom as i32, view)) as u32 >> 12) as u16
}

fn scale(w: &World) -> u16 {
    ((w.paper_map.zoom as i32 >> 1) + ONE / 2) as u16
}

/// The first controller's buttons pressed and held.
fn buttons(w: &World) -> (Buttons, Buttons) {
    w.input.pads.first().map_or((Buttons::NONE, Buttons::NONE), |p| (p.pressed, p.held))
}

/// The left stick's push past its dead zone (the game's 128ths of its travel a side less the 64 of the dead zone;
/// down and right positive), the D-pad standing in at 45 where the stick is in the middle (x, y).
fn stick_push(w: &World) -> (i32, i32) {
    crate::input::left_stick_push(w)
}

// ---- The pictures in the paper map's place ----

/// Reads paper map `map`'s picture into the paper map's place (the screen's, and the places' scripts' and the
/// pick-up's: the translation's read of `FIRST_PAPER_MAP` + the map's file).
pub fn read_map_picture(w: &mut World, s: &mut Services<'_>, map: i32) {
    if let Some(file) = w.data.paper_maps.picture_file(map) {
        // The picture read before is done with (nothing draws it while this one is read; each read is a new picture).
        if let Some(old) = w.paper_map.picture.and_then(|n| w.files.picture(n)) {
            s.textures.remove(old);
        }
        let name = w.data.record_name(file);
        w.paper_map.picture = Some(w.files.request_picture(s.loads, &name));
        w.paper_map.picture_of = Some(map);
    }
}

/// Reads paper map `map`'s markings into the markings' place, if it has any (the map button's door reads them as the
/// screen fades out; the screen reads another floor's when they differ).
pub fn read_markings(w: &mut World, s: &mut Services<'_>, map: i32) {
    let markings = w.data.paper_maps.markings(map);
    if markings != -1 {
        let name = w.data.record_name(FIRST_MARKINGS_FILE + markings as i32);
        w.paper_map.markings_picture = Some(w.files.request_picture(s.loads, &name));
    }
}

// ---- The screen ----

/// The paper map screen's game state. Step 0 opens it (a frame for the screen's clear, the map of Harry's part of the
/// town read and waited for), 2 shows it, 3 fades out to turn to another floor's map, 1 reads that one, 4 fades out to
/// close (back to the inventory at once, the picture darkened; to play, play's screen set again).
pub fn update(w: &mut World, s: &mut Services<'_>) {
    // A tick held inside its step goes on where it was: what the step's top did is done.
    let resumed = w.paper_map.held != Held::None || w.clock.load_wait != LoadWait::None;
    if !resumed {
        sound::requests::update_under_menu(w, s);
        w.save.count_play_time(w.clock.delta_time_raw);
    }
    let mut links = Links::default();
    match w.states.steps[0] {
        OPEN => open(w, s),
        SHOW => {
            if w.paper_map.held == Held::Darkening {
                close_to_inventory(w, s);
            } else {
                show(w, s, &mut links);
            }
        }
        TURN => {
            if fade::faded_out(w) {
                w.paper_map.map = w.paper_map.next_map;
                sound::request(w, s, MAP_SOUND);
                set_step(w, READ);
                return;
            }
            let map = w.paper_map.map as i32;
            draw_harry(w, &mut links, map, 0, 0, ONE as u16);
            draw_markings(w, &mut links, SET_MARKS, map, 0, 0, 0, 0, ONE as u16);
            draw_map(w, &mut links, 0, 0, ONE as u16);
        }
        READ => read_floor(w, s),
        CLOSE => {
            let (scale, half) = (scale(w), drawn_half(w));
            let (scroll_x, scroll_y) = (held_scroll(scroll(w, w.paper_map.view_x), scale, half), scroll(w, w.paper_map.view_y));
            let map = w.paper_map.map as i32;
            draw_harry(w, &mut links, map, scroll_x, scroll_y, scale);
            draw_markings(w, &mut links, SET_MARKS, map, 0, 0, scroll_x, scroll_y, scale);
            draw_map_across(w, &mut links, scroll_x, scroll_y, scale, half);
            if fade::faded_out(w) {
                let previous = w.states.previous;
                if previous == GameState::InGame || previous == GameState::LoadMapScreen {
                    fade::init_screen(w, s.canvas, PLAY_SCREEN);
                    w.states.previous = GameState::InGame;
                }
                back_to_previous_state(w);
            }
        }
        _ => {}
    }
    links.flush(s.canvas);
}

/// Step 0: a frame passes for the screen's clear; the screen set up; the map Harry's part of the town has shown, the
/// markings read for it noted, the view not chosen, zoomed out; the radio stopped and the map's sound; the map's
/// picture read and waited for; then the game's least frames a step 1 (the paper-map pacing), the fade in, the map
/// shown.
fn open(w: &mut World, s: &mut Services<'_>) {
    if w.clock.load_wait == LoadWait::None {
        if w.paper_map.held != Held::ScreenClear {
            w.paper_map.held = Held::ScreenClear;
            w.clock.wait_frames = 1;
            return;
        }
        w.paper_map.held = Held::None;
        fade::refresh_screen(w, s.canvas, MAP_SCREEN);
        let map = w.save.paper_map;
        w.paper_map.markings_loaded = w.data.paper_maps.markings(map as i32);
        w.paper_map.map = map;
        w.paper_map.view_x = -1;
        w.paper_map.zoom = ONE as i16;
        w.paper_map.zoomed_in = false;
        sound::requests::stop_radio(w, s);
        sound::request(w, s, MAP_SOUND);
        read_map_picture(w, s, map as i32);
    }
    if !crate::frame::wait_for_loads(w, s) {
        return;
    }
    // The paper-map pacing (the owner's limit, kept exactly): 60 steps a second from here.
    w.clock.min_frames = 1;
    fade::start_fade_in(w);
    set_step(w, SHOW);
}

/// Step 1: the map turned to read, and its markings when they are other than the ones read last; waited for; the fade
/// in, the map shown.
fn read_floor(w: &mut World, s: &mut Services<'_>) {
    if w.clock.load_wait == LoadWait::None {
        let map = w.paper_map.map as i32;
        read_map_picture(w, s, map);
        let markings = w.data.paper_maps.markings(map);
        if markings != w.paper_map.markings_loaded && markings != -1 {
            w.paper_map.markings_loaded = markings;
            read_markings(w, s, map);
        }
    }
    if !crate::frame::wait_for_loads(w, s) {
        return;
    }
    fade::start_fade_in(w);
    set_step(w, SHOW);
}

/// The map shown (step 2): drawn at the zoom, the floor arrows when still and zoomed out; closed with the cancel
/// button (or the map button from play); the enter button zooms in (around Harry the first time) or out; zoomed out,
/// up and down turn to another floor's map; zoomed in, the left stick moves the view.
fn show(w: &mut World, s: &mut Services<'_>, links: &mut Links) {
    let p = &w.paper_map;
    let (scroll_x, scroll_y) = if p.view_x < 0 { (0, 0) } else { (scroll(w, p.view_x), scroll(w, p.view_y)) };
    let (scale, half) = (scale(w), drawn_half(w));
    let scroll_x = held_scroll(scroll_x, scale, half);
    let map = w.paper_map.map as i32;
    let harry = draw_harry(w, links, map, scroll_x, scroll_y, scale);
    draw_markings(w, links, SET_MARKS, map, 0, 0, scroll_x, scroll_y, scale);
    if fade::fade_idle(w) && !w.paper_map.zoomed_in && w.paper_map.zoom as i32 == ONE {
        draw_floor_arrows(w, links, map);
    }
    draw_map_across(w, links, scroll_x, scroll_y, scale, half);

    let (pressed, _) = buttons(w);
    let controls = w.options.controls;
    let from_inventory = w.states.previous == GameState::InventoryScreen;
    let closing = if from_inventory { controls[CANCEL] } else { controls[CANCEL] | controls[MAP] };
    if pressed.any(closing) {
        sound::request(w, s, MAP_SOUND);
        if from_inventory {
            close_to_inventory(w, s);
        } else {
            fade::start_fade_out(w);
            set_step(w, CLOSE);
        }
        return;
    }

    if pressed.any(controls[ENTER]) {
        if w.paper_map.zoomed_in {
            w.paper_map.zoomed_in = false;
        } else {
            w.paper_map.zoomed_in = true;
            if w.paper_map.view_x < 0 {
                w.paper_map.view_x = ((harry as i16 as i32) + 80).clamp(0, 160) * ONE;
                w.paper_map.view_y = ((harry >> 16) + 60).clamp(0, 120) * ONE;
            }
        }
    }

    if !w.paper_map.zoomed_in {
        if w.paper_map.zoom as i32 == ONE {
            for (stick, side) in [(Buttons::MOVE_UP, 0), (Buttons::MOVE_DOWN, 1)] {
                if !pressed.any(stick) {
                    continue;
                }
                let other = floor(w, map * 2 + side);
                if has_paper_map(w, other) {
                    w.paper_map.next_map = other as u8;
                    fade::start_fade_out(w);
                    w.paper_map.view_x = -1;
                    set_step(w, TURN);
                    return;
                }
            }
            return;
        }
        w.paper_map.zoom = (w.paper_map.zoom as i32 + ZOOM_STEP).min(ONE) as i16;
        return;
    }

    w.paper_map.zoom = (w.paper_map.zoom as i32 - ZOOM_STEP).max(0) as i16;
    let (push_x, push_y) = stick_push(w);
    let p = &mut w.paper_map;
    p.view_x = p.view_x.wrapping_add(push_x * VIEW_MOVE / VIEW_MOVE_DIVISOR).clamp(0, VIEW_X_MOST);
    p.view_y = p.view_y.wrapping_add(push_y * VIEW_MOVE / VIEW_MOVE_DIVISOR).clamp(0, VIEW_Y_MOST);
}

/// Closing back to the inventory, inside the step that saw the cancel button: the frame shown again and the picture
/// darkened over 63 frames (the tick held 64 frames), then the wait for the loads (the inventory's item models of the
/// map, asked as the darkening begins); then the screen black at once and the closing step.
fn close_to_inventory(w: &mut World, s: &mut Services<'_>) {
    if w.paper_map.held != Held::Darkening {
        let map = w.save.map;
        crate::items::files::read_map_item_models(w, s, map);
        w.paper_map.held = Held::Darkening;
        w.clock.wait_frames = DARKENING_FRAMES;
        return;
    }
    if !crate::frame::wait_for_loads(w, s) {
        return;
    }
    w.paper_map.held = Held::None;
    fade::fade_in_default_speed(w);
    set_step(w, CLOSE);
}

/// While the map closes to the inventory, the darkening over the held picture: how much is taken off every colour
/// (0 to 255; none when no darkening holds the screen). The engine's held scene (E4) draws it as a subtractive fill.
pub fn held_darkening(w: &World) -> Option<u8> {
    if w.states.game_state != GameState::PaperMapScreen || w.paper_map.held != Held::Darkening {
        return None;
    }
    let darkened = (DARKENING_FRAMES - 1 - w.clock.wait_frames).max(0);
    Some((darkened * DARKENING_STEP).min(255) as u8)
}

// ---- Harry's arrow ----

/// A chunk of the town is 40 m (Q12).
const CHUNK: i32 = 0x28000;

/// Which chunk `v` is in, rounded down (`(v - 40 m) / 40 m` at 0 and below).
fn cell(v: i32) -> i32 {
    if v <= 0 { v.wrapping_sub(CHUNK) / CHUNK } else { v / CHUNK }
}

/// The chunk index two chunk numbers make for the tables of rooms: x and z each moved by 20 (below 0) or 21, x in
/// hundreds.
fn cell_index(x: i32, z: i32) -> i32 {
    let moved = |c: i32| c.wrapping_add(if c < 0 { 20 } else { 21 });
    moved(x).wrapping_mul(100).wrapping_add(moved(z))
}

fn in_cells(index: i32, cells: &[(i32, i32)]) -> bool {
    cells.iter().any(|&(x, z)| index == cell_index(x, z))
}

/// Whether coordinate `v` is in chunk `n`: the chunk counted from 1 above 0 and from -1 at 0 and below.
fn in_chunk(v: i32, n: i32) -> bool {
    let i = v / CHUNK;
    (v > 0 && i + 1 == n) || (v <= 0 && i - 1 == n)
}

/// A coordinate scaled down to the map: rounded towards 0 by `shift` bits, moved by `offset`.
fn on_map(v: i32, shift: u32, offset: i32) -> i32 {
    let bias = (1 << shift) - 1;
    (if v < 0 { v.wrapping_add(bias) } else { v } >> shift).wrapping_add(offset)
}

/// The place in the chunk at (`x`, `z`) of a table of places by chunk (`columns` z chunks per x, from `start`), as
/// the game reaches it in the tables one after the other; none past them all (the original read on into other data).
fn chunk_place(w: &World, start: i32, columns: i32, x: i32, z: i32) -> Option<(i32, i32)> {
    let i = start.wrapping_add(x.wrapping_mul(columns)).wrapping_add(z);
    let [px, pz] = *usize::try_from(i).ok().and_then(|i| w.data.paper_maps.chunk_places.get(i))?;
    Some((px as i32, pz as i32))
}

/// Paper maps.
const OLD_TOWN: i32 = 1;
const FOG_CENTRAL_TOWN: i32 = 2;
const OTHER_CENTRAL_TOWN: i32 = 3;
const RESORT_TOWN: i32 = 4;
const SCHOOL: std::ops::RangeInclusive<i32> = 5..=12;
const FOG_SEWER_1F: i32 = 13;
const FOG_SEWER_2F: i32 = 14;
const OTHER_SEWER: i32 = 15;
const FOG_HOSPITAL: std::ops::RangeInclusive<i32> = 16..=19;
const OTHER_HOSPITAL: std::ops::RangeInclusive<i32> = 20..=23;

/// Quarter turns (Q12 angles).
const QUARTER: i16 = 1024;
const HALF: i16 = 2048;

/// No place on the map.
const NOWHERE: i32 = 0x7FFF;

/// The old town's place of the house whose rooms are map2_s00's cells (2, 5) and (3, 5), and whose back room, the
/// katana's, is map0_s02's cell (-4, 1).
const KATANA_HOUSE: (i32, i32) = (-58, -28);

/// Where Harry is on paper map `map`, in the map's pixels from its middle, and which way he faces; none where the map
/// doesn't place him (his map and chunk not on it).
pub fn harry_on_map(w: &World, map: i32) -> Option<(i16, i16, i16)> {
    let [hx, _, hz] = w.harry.position;
    let (cx, cz) = (cell(hx), cell(hz));
    let index = cell_index(cx, cz);
    let mut place: (i32, i32) = (NOWHERE, NOWHERE);
    let mut angle = w.harry.rotation[1];
    let turn = |angle: &mut i16, by: i16| *angle = angle.wrapping_add(by);
    // Within the chunk, from its middle.
    let in_x = hx.wrapping_sub(cx.wrapping_mul(CHUNK)).wrapping_sub(CHUNK / 2);
    let in_z = hz.wrapping_sub(cz.wrapping_mul(CHUNK)).wrapping_sub(CHUNK / 2);
    let by_chunk = |start: i32, columns: i32, x: i32, z: i32| chunk_place(w, start, columns, x, z);
    match map {
        OLD_TOWN => match w.save.map {
            // map2_s00: the town; from z chunk 4 (and 6 off the middle two x chunks) the houses.
            10 => {
                if cz < 4 || (cz < 6 && (-1..1).contains(&cx)) {
                    place = (on_map(hx, 13, 19), on_map(hz.wrapping_neg(), 13, 1));
                } else if in_cells(index, &[(-5, 9)]) {
                    place = (43, -34);
                } else if in_cells(index, &[(-5, 7), (-3, 5), (-3, 6)]) {
                    place = (-11, -19);
                } else if in_cells(index, &[(1, 9)]) {
                    place = (-63, 73);
                } else if in_cells(index, &[(3, 9)]) {
                    place = (-63, -28);
                } else if in_cells(index, &[(2, 7), (3, 7)]) {
                    place = (-58, 73);
                } else if in_cells(index, &[(2, 5), (3, 5)]) {
                    place = KATANA_HOUSE;
                } else if in_cells(index, &[(5, 5)]) {
                    place = (-112, 51);
                } else if in_cells(index, &[(-2, 8), (5, 8)]) {
                    place = (116, 47);
                }
            }
            // map0_s02: the café and the alley.
            2 => {
                if in_cells(index, &[(-3, 0)]) {
                    place = (-103, 103);
                } else if in_cells(index, &[(-4, 0)]) {
                    place = (36, -76);
                    turn(&mut angle, QUARTER);
                } else if in_cells(index, &[(-5, 0)]) {
                    place = (62, 50);
                    turn(&mut angle, HALF);
                } else if in_cells(index, &[(-4, 1)]) {
                    // The katana's room: the original's table misses it (no arrow); the room is entered from the
                    // house's room at map2_s00 (122.5, 218.0) m and faces as it does, so Harry is shown at that house.
                    place = KATANA_HOUSE;
                }
            }
            // map2_s01, map0_s01 (the café), map1_s06.
            11 => {
                place = (38, 50);
                turn(&mut angle, HALF);
            }
            1 => place = (33, -28),
            9 => {
                place = (-123, 81);
                turn(&mut angle, -QUARTER);
            }
            _ => {}
        },
        m if SCHOOL.contains(&m) => {
            if cx == -2 && cz == 0 {
                turn(&mut angle, HALF);
                if let Some((x, z)) = by_chunk(SCHOOL_PLACES, SCHOOL_COLUMNS, 2, 2) {
                    place = (x.wrapping_add(in_x / -819), z.wrapping_add(in_z / 819));
                }
            } else if let Some((x, z)) = by_chunk(SCHOOL_PLACES, SCHOOL_COLUMNS, cx.wrapping_add(4), cz.wrapping_add(2)) {
                place = (x.wrapping_add(in_x / 819), z.wrapping_add(in_z / -819));
            }
        }
        m if FOG_HOSPITAL.contains(&m) => {
            if let Some((x, z)) = by_chunk(HOSPITAL_PLACES, HOSPITAL_COLUMNS, cx.wrapping_add(1), cz.wrapping_add(2)) {
                place = (x.wrapping_add(in_x / 0x222), z.wrapping_add(in_z.wrapping_mul(6) / -3276));
            }
        }
        m if OTHER_HOSPITAL.contains(&m) => {
            let (x, z) = (cx.wrapping_add(4), cz.wrapping_add(4));
            if let Some((x, z)) = by_chunk(OTHER_HOSPITAL_PLACES, OTHER_HOSPITAL_COLUMNS, x, z) {
                place = (x.wrapping_add(in_x / 0x222), z.wrapping_add(in_z.wrapping_mul(6) / -3276));
            }
        }
        RESORT_TOWN => match w.save.map {
            // map5_s01: the resort; the motel's chunk moves Harry onto its plan.
            30 => {
                place = (on_map(hx, 13, 60), on_map(hz.wrapping_neg(), 13, -85));
                let chunk_x = hx / CHUNK;
                let in_x_minus_4 = (hx > 0 && chunk_x + 1 == -4) || (hx <= 0 && chunk_x - 1 == -4);
                if (in_x_minus_4 && in_chunk(hz, -1)) || (in_chunk(hx, -5) && in_chunk(hz, -1)) {
                    place = (place.0 + 87, place.1 + 61);
                }
            }
            31 => {
                if in_chunk(hx, 4) && in_chunk(hz, 2) {
                    place = (87, -56);
                    turn(&mut angle, QUARTER);
                } else if in_chunk(hx, 4) && in_chunk(hz, 1) {
                    place = (54, -53);
                    turn(&mut angle, QUARTER);
                }
            }
            32 => {
                if in_cells(index, &[(2, 1)]) {
                    place = (69, -19);
                } else if in_cells(index, &[(2, 0)]) {
                    place = (74, -12);
                    turn(&mut angle, -QUARTER);
                } else if in_cells(index, &[(1, 0)]) {
                    place = (74, -14);
                } else if in_cells(index, &[(1, 1)]) {
                    place = (73, -14);
                }
            }
            33 => place = (on_map(hx, 13, 0), on_map(hz.wrapping_neg(), 13, 55)),
            34 => place = (-77, if in_chunk(hx, -2) && in_chunk(hz, 2) { 43 } else { 46 }),
            35 => {
                place = (-55, 84);
                if !in_chunk(hx, 2) || !in_chunk(hz, -1) {
                    turn(&mut angle, QUARTER);
                }
            }
            _ => {}
        },
        FOG_CENTRAL_TOWN | OTHER_CENTRAL_TOWN => match w.save.map {
            // map2_s02, map4_s02, map4_s05: the streets; two chunks are the plan of a building.
            12 | 24 | 27 => {
                if in_cells(index, &[(-6, 2)]) {
                    place = (94, -103);
                } else if in_cells(index, &[(-3, 2), (-4, 2)]) {
                    place = (-12, 63);
                    turn(&mut angle, HALF);
                } else if in_cells(index, &[(3, -1)]) {
                    place = (-16, 91);
                } else if in_cells(index, &[(-3, 4), (-3, 5)]) {
                    place = (on_map(hx, 12, 80), on_map((280 * ONE).wrapping_sub(hz), 12, 0));
                } else {
                    place = (on_map(hx, 12, 80), on_map(hz.wrapping_neg(), 12, 0));
                }
            }
            23 => place = (95, -103),
            25 => {
                if in_cells(index, &[(3, 1), (4, 1)]) {
                    place = (100, -61);
                } else if in_cells(index, &[(2, -3), (3, -3)]) {
                    place = (115, -61);
                } else if in_cells(index, &[(5, -1)]) {
                    place = (115, -63);
                    turn(&mut angle, QUARTER);
                } else if in_cells(index, &[(2, 3), (3, 3)]) {
                    place = (125, -60);
                }
            }
            14 => {
                if in_cells(index, &[(-3, 1), (-1, 0)]) {
                    place = (-19, -14);
                } else if in_cells(index, &[(-2, 0)]) {
                    place = (-21, -14);
                }
            }
            _ => {}
        },
        FOG_SEWER_1F => {
            place = (on_map(hz.wrapping_neg(), 11, 0), on_map(hx.wrapping_neg(), 11, 40));
            turn(&mut angle, -QUARTER);
        }
        FOG_SEWER_2F => {
            place = (on_map(hz.wrapping_neg(), 11, -80), on_map(hx.wrapping_neg(), 11, -140));
            turn(&mut angle, -QUARTER);
        }
        OTHER_SEWER => {
            place = (on_map(hx.wrapping_neg(), 11, 55), on_map(hz, 11, -80));
            turn(&mut angle, HALF);
        }
        _ => return None,
    }
    let (x, z) = (place.0 as i16, place.1 as i16);
    if x as i32 == NOWHERE {
        return None;
    }
    Some((x, z, angle))
}

/// Draws Harry's arrow on paper map `map` (if it is his part of the town's) at the scroll and scale: a triangle
/// shaded from blue at its tip to green, outlined in dark grey. Returns his place on the map, x in the low half and y
/// in the high half (0 where it doesn't place him); nothing drawn with L1 or R1 held.
pub fn draw_harry(w: &World, links: &mut Links, map: i32, scroll_x: u16, scroll_y: u16, scale: u16) -> i32 {
    if w.save.paper_map as i32 != map {
        return 0;
    }
    let Some((x, z, angle)) = harry_on_map(w, map) else {
        return 0;
    };
    let place = (z as i32).wrapping_shl(16).wrapping_add(x as i32);
    let (_, held) = buttons(w);
    if held.any(Buttons::L1 | Buttons::R1) {
        return place;
    }
    let scale = scale as i32;
    let on_screen = |v: i16, scroll: u16, size: i32| {
        let from = (v as i32).wrapping_sub((scroll as i32).wrapping_sub(size / 2));
        (from.wrapping_mul(size) / mul_q12(scale, size) - size / 2) as i16 as i32
    };
    let sx = on_screen(x, scroll_x, 320);
    let sy = on_screen(z, scroll_y, 240);
    let a = maths::wrap_signed(angle as i32);
    let (sin, cos) = (maths::sin(&w.data, a), maths::cos(&w.data, a));
    // The three corners, y doubled for the screen's two lines a map row.
    let tip = Point { x: sx.wrapping_add(sin.wrapping_mul(6) >> 12), y: sy.wrapping_add(cos.wrapping_mul(-6) >> 12).wrapping_mul(2) };
    let right = Point {
        x: sx.wrapping_add(cos.wrapping_mul(4).wrapping_sub(sin.wrapping_mul(6)) >> 12),
        y: sy.wrapping_add(sin.wrapping_mul(4).wrapping_add(cos.wrapping_mul(6)) >> 12).wrapping_mul(2),
    };
    let left = Point {
        x: sx.wrapping_add(cos.wrapping_mul(-4).wrapping_sub(sin.wrapping_mul(6)) >> 12),
        y: sy.wrapping_add(sin.wrapping_mul(-4).wrapping_add(cos.wrapping_mul(6)) >> 12).wrapping_mul(2),
    };
    let corners = [tip, right, left];
    // The outline, a closed line through the three corners; then the triangle, linked after it (drawn under it).
    let grey = Rgb { r: 0x10, g: 0x10, b: 0x10 };
    for (from, to) in [(tip, right), (right, left), (left, tip)] {
        links.link(ARROWS_LIST, Blend::Opaque, HARRY_ARROW, Shape::Line { from, to, rgb: grey });
    }
    let blue = Rgb { r: 0, g: 0, b: 0xFF };
    let green = Rgb { r: 0, g: 0xFF, b: 0 };
    links.link(ARROWS_LIST, Blend::Opaque, HARRY_ARROW, Shape::Shaded {
        corners: Corners::Three(corners),
        rgb: [blue, green, green, green],
    });
    place
}

/// Draws an arrow at the top (the floor above) and the bottom (below) of paper map `map` for each of those floors'
/// maps Harry has. True.
pub fn draw_floor_arrows(w: &World, links: &mut Links, map: i32) -> bool {
    let tip_colour = Rgb { r: 0x10, g: 0x10, b: 0xC4 };
    let base_colour = Rgb { r: 0x80, g: 0x80, b: 0xC4 };
    for i in 0..2 {
        if !has_paper_map(w, floor(w, map.wrapping_mul(2).wrapping_add(i))) {
            continue;
        }
        let (tip, base) = if i != 0 { (216, 200) } else { (-216, -200) };
        let corners = [Point { x: 0, y: tip }, Point { x: -8, y: base }, Point { x: 8, y: base }];
        links.link(ARROWS_LIST, Blend::Opaque, FLOOR_ARROWS, Shape::Shaded {
            corners: Corners::Three(corners),
            rgb: [tip_colour, base_colour, base_colour, base_colour],
        });
    }
    true
}

// ---- The markings ----

/// Draws paper map `map`'s markings at the scroll and scale, taken off the map (the marks' blend): every mark whose
/// story flag is set (`SET_MARKS`), or the mark of flag `flag` at brightness `shade` (`ONE_MARK`, the places' scripts
/// drawing one as it is made). False for a map without markings.
#[allow(clippy::too_many_arguments)]
pub fn draw_markings(
    w: &World,
    links: &mut Links,
    mode: i32,
    map: i32,
    flag: i32,
    shade: i32,
    scroll_x: u16,
    scroll_y: u16,
    scale: u16,
) -> bool {
    if w.data.paper_maps.markings(map) == -1 {
        return false;
    }
    let Some(set) = usize::try_from(map).ok().and_then(|m| w.data.paper_maps.marking_sets.get(m)) else {
        return false;
    };
    if set.pictures.is_empty() || set.marks.is_empty() {
        return false;
    }
    let tex = markings_texture(w, map);
    let first = set.first_flag as i32;
    let (mut i, end, shade) = if mode == ONE_MARK {
        let i = flag.wrapping_sub(first) >> 1;
        (i, i.wrapping_add(1), shade)
    } else {
        (0, (set.last_flag as i32).wrapping_sub(first) >> 1, 128)
    };
    let scale = scale as i32;
    let tint = shade as f32 / 128.0;
    while i < end {
        for j in 0..2 {
            if mode == SET_MARKS && !w.save.story_flag(first.wrapping_add(i * 2).wrapping_add(j).wrapping_add(1)) {
                continue;
            }
            if mode == ONE_MARK && flag & 1 != j {
                continue;
            }
            // A mark or a picture past the set's (the original read on into other data): none.
            let Some(mark) = usize::try_from(i).ok().and_then(|i| set.marks.get(i)) else { continue };
            let picture = mark.pictures[j as usize];
            if picture == 0 {
                continue;
            }
            let Some(p) = set.pictures.get(picture as usize) else { continue };
            let (u, v, width, height) = (p.u as i32, p.v as i32, p.width as i32, p.height as i32);
            let (mark_x, mark_y) = (mark.x as i32, mark.y as i32);
            let x0 = ((mark_x << 1).wrapping_sub(scroll_x as i32 - 160).wrapping_mul(ONE)) / scale - 160;
            let y0 = ((((mark_y << 1) - (scroll_y as i32 * 2 - 240)).wrapping_mul(ONE)) / scale - 240) as i16 as i32;
            let x1 = x0.wrapping_add(width * ONE / scale);
            let y1 = y0 + (height * ONE / scale) as i16 as i32;
            if let Some(tex) = tex {
                links.link(MARKS_LIST, Blend::Subtract, MARKS, Shape::Picture {
                    tex,
                    src: Rect { x: u, y: v, width, height },
                    dst: corners(x0, y0, x1, y1),
                    tint: Tint { r: tint, g: tint, b: tint },
                });
            }
        }
        i += 1;
    }
    true
}

// ---- The map ----

/// Draws the map at the scroll and scale: the part of the paper map's picture that shows, from the screen's left and
/// top edges; the music is paused meanwhile (the rule half, whether or not the picture is in).
pub fn draw_map(w: &mut World, links: &mut Links, scroll_x: u16, scroll_y: u16, scale: u16) {
    draw_map_across(w, links, scroll_x, scroll_y, scale, SCREEN_HALF);
}

/// `draw_map` on a picture `half` of the screen's units each side of its middle (`drawn_half`): past the game's
/// 160, the map's picture drawn on past the screen's edges at the same zoom, up to the picture's edges or its own
/// (`map_span`).
fn draw_map_across(w: &mut World, links: &mut Links, scroll_x: u16, scroll_y: u16, scale: u16, half: i32) {
    w.sound.requests.music_flags |= crate::play::MUSIC_PAUSE;
    let Some(tex) = map_texture(w) else { return };
    let (src, [left, top, right, bottom]) = map_span(scroll_x, scroll_y, scale, half);
    links.link(MAP_LIST, Blend::Opaque, PAPER_MAP, Shape::Picture {
        tex,
        src,
        dst: corners(left, top, right, bottom),
        tint: Tint::NONE,
    });
}

/// The map's texels drawn at the scroll and scale and where they go (left, top, right, bottom, the screen's units from
/// its middle), on a picture `half` of those units each side of the middle. The game's own: the screen's width of the
/// map from the scroll. Wider (Widescreen): texel u of the map lies at -160 + (u - scroll) x ONE / scale as on the
/// screen, and each side ends at the picture's edge (the texel there, nearest) or at the map's own edge, whichever
/// comes first.
fn map_span(scroll_x: u16, scroll_y: u16, scale: u16, half: i32) -> (Rect, [i32; 4]) {
    let scale = scale as i32;
    // The map's pixels shown across, and its rows down (two picture rows and two screen lines each).
    let across = mul_q12(scale, 320);
    let down = mul_q12(scale, 240);
    let src = Rect { x: scroll_x as i32, y: scroll_y as i32 * 2, width: across, height: down * 2 };
    let right = -160 + across * ONE / scale;
    let bottom = -240 + down * 2 * ONE / scale;
    if half <= SCREEN_HALF {
        return (src, [-160, -240, right, bottom]);
    }
    let (scroll, units) = (f64::from(scroll_x), f64::from(ONE) / f64::from(scale));
    let at = |u: f64| -160.0 + (u - scroll) * units;
    let texel = |x: f64| scroll + (x + 160.0) / units;
    let edge = f64::from(half);
    let (u0, left) = if at(0.0) < -edge { (texel(-edge).round() as i32, -half) } else { (0, at(0.0).round() as i32) };
    let (u1, right) = if at(f64::from(MAP_COLUMNS)) > edge {
        (texel(edge).round() as i32, half)
    } else {
        (MAP_COLUMNS, at(f64::from(MAP_COLUMNS)).round() as i32)
    };
    (Rect { x: u0, width: u1 - u0, ..src }, [left, -240, right, bottom])
}

/// The map's picture's texels across (each paper map's picture is 320 x 480: `draw_still`), and half the screen's
/// units across.
const MAP_COLUMNS: i32 = 320;
const SCREEN_HALF: i32 = 160;

/// Half the picture's width in the map screen's units (its columns), each side of its middle, for the drawing alone: the
/// game's 160, or with Widescreen on half the columns the picture shows across on the map's screen
/// (engine::picture `shown_columns`), whole and taken out to the picture's edge (never short of it).
fn drawn_half(w: &World) -> i32 {
    let [width, height] = w.screen_size;
    let columns = engine::picture::shown_columns(&w.picture, width, height, [MAP_SCREEN.width, MAP_SCREEN.height]);
    ((columns / 2.0).ceil() as i32).max(SCREEN_HALF)
}

/// The scroll across the map is drawn at (texels): the view's `scroll_x` held the least it must for the map at
/// `scale` and a picture `half` of the screen's units each side of the middle to lie one within the other. While the
/// map is narrower than the picture it lies whole in it; once wider it fills it, never a strip past its edge. A
/// picture no wider than the screen (`half` 160), and the whole map: the view's own. For the drawing alone: the view,
/// the zoom and their limits are the game's.
fn held_scroll(scroll_x: u16, scale: u16, half: i32) -> u16 {
    if half <= SCREEN_HALF {
        return scroll_x;
    }
    let (scale, one) = (i64::from(scale), i64::from(ONE));
    // In texels times ONE: the scroll that puts the map's left end at the picture's left edge, and the one that puts
    // its right end at the picture's right edge. Between them (in whole texels) the two lie one within the other.
    let left = i64::from(half - SCREEN_HALF) * scale;
    let right = i64::from(MAP_COLUMNS) * one - i64::from(half + SCREEN_HALF) * scale;
    let low = -(-left.min(right)).div_euclid(one);
    let high = left.max(right).div_euclid(one);
    // (Where the map is as wide as the picture to within a texel, no whole texel does: the nearer of the two.)
    i64::from(scroll_x).clamp(low.min(high), low.max(high)) as u16
}

/// Draws the paper map's picture whole as a still picture over the screen at brightness `level` (128 its own): its
/// 480 rows centred on a 448-line screen, or squeezed to 240 on a 224-line one (the paper map picked up). The music is
/// paused meanwhile, whether or not the picture is in: the world stands still under it (display.rs:336).
pub fn draw_still(w: &mut World, canvas: &mut Canvas, level: u8) {
    w.sound.requests.music_flags |= crate::play::MUSIC_PAUSE;
    let Some(tex) = map_texture(w) else { return };
    let s = canvas.screen();
    let rows = 240 << (s.height >> 8);
    let top = s.height as i32 / 2 - rows / 2;
    let tint = level as f32 / 128.0;
    canvas.add(Draw {
        layer: PICTURE_LAYER,
        blend: Blend::Opaque,
        dither: false,
        kind: PAPER_MAP,
        shape: Shape::Picture {
            tex,
            src: Rect { x: 0, y: 0, width: 320, height: 480 },
            dst: corners(0, top, s.width as i32, top + rows),
            tint: Tint { r: tint, g: tint, b: tint },
        },
    });
}

/// Draws five frames closing in from a rectangle (`start_*`) on another (`end_*`) as `progress` goes from 0 to 1
/// (Q12; each frame a tenth behind the one before, their blue fading), or opening back out from it at `-progress`:
/// each frame two lines thick (corners x0, y0 to x1, y1).
#[allow(clippy::too_many_arguments)]
pub fn draw_closing_frames(
    links: &mut Links,
    progress: i16,
    start_x: i16,
    start_y: i16,
    start_width: i16,
    start_height: i16,
    end_x: i16,
    end_y: i16,
    end_width: i16,
    end_height: i16,
) {
    let progress = progress as i32;
    for i in 0..5 {
        let step = if progress > 0 {
            (((progress - i * (ONE / 2) / 5) << 12) / (ONE / 2)).clamp(0, ONE)
        } else {
            progress.wrapping_neg() as i16 as i32
        };
        let back = ONE - step;
        let x0 = (mul_q12(start_x as i32, back) + mul_q12(end_x as i32, step)) as i16 as i32;
        let y0 = (mul_q12(start_y as i32, back) + mul_q12(end_y as i32, step)) as i16 as i32;
        let x1 = (mul_q12(end_width as i32, step) + (x0 + mul_q12(start_width as i32, back)) as i16 as i32) as i16 as i32;
        let y1 = (mul_q12(end_height as i32, step) + (y0 + mul_q12(start_height as i32, back)) as i16 as i32) as i16 as i32;
        let rgb = Rgb { r: 0, g: 0, b: (128 - (i << 6) / 5) as u8 };
        let p = |x: i32, y: i32| Point { x, y };
        for points in [
            [p(x0, y0), p(x1, y0), p(x1, y1)],
            [p(x0, y0 - 1), p(x1, y0 - 1), p(x1, y1 + 1)],
            [p(x1, y1), p(x0, y1), p(x0, y0)],
            [p(x1, y1 + 1), p(x0, y1 + 1), p(x0, y0 - 1)],
        ] {
            // A line through three points: its two segments.
            links.link(FRAMES_LIST, Blend::Opaque, CLOSING_FRAMES, Shape::Line { from: points[0], to: points[1], rgb });
            links.link(FRAMES_LIST, Blend::Opaque, CLOSING_FRAMES, Shape::Line { from: points[1], to: points[2], rgb });
        }
    }
}

/// A rectangle's corners from (`x0`, `y0`) to (`x1`, `y1`): top left, top right, bottom left, bottom right.
fn corners(x0: i32, y0: i32, x1: i32, y1: i32) -> [Point; 4] {
    [Point { x: x0, y: y0 }, Point { x: x1, y: y0 }, Point { x: x0, y: y1 }, Point { x: x1, y: y1 }]
}

// ---- The draws in the game's order ----

/// A frame's draws on the screen's lists, in the order the game links them, in the game's places (from the screen's
/// middle).
#[derive(Default)]
pub struct Links(Vec<(u8, Draw)>);

impl Links {
    /// A draw linked on `list`, dithered as the game's draw mode has it (every mode word the game writes keeps the
    /// dither on): its shaded shapes (Harry's arrow, the floor arrows) and lines (the outline, the closing frames) take
    /// it; its pictures are linked undithered, as a picture drawn raw (not checked against Version 1: the map, its
    /// marks).
    fn link(&mut self, list: u8, blend: Blend, kind: DrawKind, shape: Shape) {
        let dither = matches!(shape, Shape::Shaded { .. } | Shape::Line { .. });
        self.0.push((list, Draw { layer: PICTURE_LAYER, blend, dither, kind, shape }));
    }

    /// Added to the canvas as the game draws them: the far list first, each list last-linked first, each moved from
    /// the game's places to the canvas's.
    pub fn flush(self, canvas: &mut Canvas) {
        let d = at(canvas, 0, 0);
        let mut draws = self.0;
        draws.reverse();
        draws.sort_by_key(|&(list, _)| Reverse(list));
        for (_, draw) in draws {
            canvas.add(Draw { shape: moved(draw.shape, d), ..draw });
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

// ---- The named line ----

/// The screen's values while it runs: the paper map shown (`paper_map.floor`) and the one turned to, the markings read
/// last, the zoom, zoomed in, the view's centre (`paper_map.scroll`, Q12; x -1 not chosen yet), and Harry's arrow
/// (`paper_map.arrow`: x, y and the way he faces; `none` where the map doesn't place him).
pub fn named(w: &World, put: &mut dyn FnMut(&str, Value)) {
    if w.states.game_state != GameState::PaperMapScreen {
        return;
    }
    let p = &w.paper_map;
    put("paper_map.floor", Value::Int(p.map as i64));
    put("paper_map.next_floor", Value::Int(p.next_map as i64));
    put("paper_map.markings", Value::Int(p.markings_loaded as i64));
    put("paper_map.zoom", Value::Int(p.zoom as i64));
    put("paper_map.zoomed_in", Value::Int(p.zoomed_in as i64));
    put("paper_map.scroll", Value::List(vec![Value::Int(p.view_x as i64), Value::Int(p.view_y as i64)]));
    let arrow = if w.save.paper_map == p.map { harry_on_map(w, p.map as i32) } else { None };
    put(
        "paper_map.arrow",
        match arrow {
            Some((x, y, angle)) => Value::List([x, y, angle].iter().map(|&v| Value::Int(v as i64)).collect()),
            None => Value::Text("none".into()),
        },
    );
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use engine::controller::Stick;
    use engine::draw2d::TexId;

    use super::*;
    use engine::draw2d::Textures;
    use engine::loads::Loads;

    use crate::chars::testing::sine;
    use crate::input::Pad;
    use crate::records::paper_maps::{Mark, MarkPicture, MarkingSet, PaperMaps};

    /// The tables as the disc holds them where the tests read them (each paper map's files and markings, the school's
    /// floors, two of the school's places), with a markings' set of two marks for the old town.
    fn tables() -> PaperMaps {
        let mut chunk_places = vec![[0i8, 0]; 150];
        chunk_places[2] = [-43, 90];
        chunk_places[9] = [-36, -74];
        let mut marking_sets = vec![MarkingSet::default(); 24];
        marking_sets[1] = MarkingSet {
            pictures: vec![MarkPicture::default(), MarkPicture { u: 4, v: 8, width: 16, height: 32 }],
            marks: vec![Mark { x: 10, y: -20, pictures: [1, 0] }, Mark { x: -5, y: 7, pictures: [0, 1] }],
            first_flag: 867,
            last_flag: 871,
        };
        PaperMaps {
            files: vec![0, 0, 1, 1, 9, 12, 10, 11, 13, 12, 10, 11, 13, 2, 3, 4, 8, 5, 6, 7, 8, 5, 6, 7],
            marking_files: vec![-1, 0, 1, 1, 1, 4, 4, 4, 4, 4, 4, 4, 4, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3],
            floors: [[0, 0]; 5].into_iter().chain([[6, 0], [7, 5], [8, 6]]).chain([[0, 0]; 16]).collect(),
            chunk_places,
            marking_sets,
        }
    }

    /// A world in the paper map screen from play, Harry in the café (map0_s01) with the old town's map, the controls
    /// as a new game's (enter CROSS, cancel TRIANGLE, the map SELECT).
    fn world() -> World {
        let mut data = crate::GameData::default();
        data.sine = sine();
        data.paper_maps = tables();
        let mut w = World::new(Arc::new(data));
        w.states.game_state = GameState::PaperMapScreen;
        w.states.previous = GameState::InGame;
        w.options.controls[ENTER] = Buttons::SOUTH;
        w.options.controls[CANCEL] = Buttons::NORTH;
        w.options.controls[MAP] = Buttons::SELECT;
        w.save.map = 1;
        w.save.paper_map = 1;
        w.save.paper_maps = 1 << 1;
        w.input.pads = vec![Pad::default()];
        w.sound.requests.recording = true;
        w
    }

    /// The screen shown as its open leaves it: the old town's map with its picture and markings in, zoomed out, the
    /// view not chosen, no fade running.
    fn shown() -> World {
        let mut w = world();
        w.states.steps[0] = SHOW;
        w.paper_map.map = 1;
        w.paper_map.zoom = ONE as i16;
        w.paper_map.view_x = -1;
        w.paper_map.picture = Some(0);
        w.paper_map.markings_picture = Some(1);
        w.files.pictures = vec![(0, TexId(1)), (1, TexId(2))];
        w.fade.status = 1;
        w
    }

    /// The engine's services kept from frame to frame (loads that come in by the next frame, the canvas's screen).
    struct Rig {
        pace: engine::pace::Pace,
        loads: Loads,
        canvas: Canvas,
        textures: Textures,
        settings: engine::settings::Settings,
        saves: engine::save_files::Saves,
        scene: engine::scene::Frame,
    }

    impl Rig {
        fn new(screen: Screen) -> Rig {
            Rig {
                pace: engine::pace::Pace::new(),
                loads: Loads::new(Path::new("/nonexistent")),
                canvas: Canvas::new(screen),
                textures: Textures::new(),
                settings: engine::settings::Settings::open(Path::new("/nonexistent/settings.txt")),
                saves: engine::save_files::Saves::none(),
                scene: engine::scene::Frame::default(),
            }
        }

        /// One frame of the screen; its canvas.
        fn run(&mut self, w: &mut World) -> Canvas {
            self.loads.settle();
            self.canvas.begin();
            crate::files::new_frame(w);
            let mut s = Services {
                pace: &mut self.pace,
                loads: &mut self.loads,
                canvas: &mut self.canvas,
                textures: &mut self.textures,
                scene: &mut self.scene,
                mixer: None,
                settings: &mut self.settings,
                saves: &mut self.saves,
            };
            update(w, &mut s);
            self.canvas.clone()
        }

        /// The tick held inside the step goes on (the main pass's wait over) until `done`, at most `frames` frames.
        fn run_on(&mut self, w: &mut World, frames: usize, done: impl Fn(&World) -> bool) {
            for _ in 0..frames {
                if done(w) {
                    return;
                }
                w.clock.wait_frames = 0;
                self.run(w);
            }
            assert!(done(w), "not done in {frames} frames");
        }
    }

    fn press(w: &mut World, buttons: Buttons) {
        w.input.pads[0].pressed = buttons;
        w.input.pads[0].held = buttons;
    }

    fn kinds(canvas: &Canvas) -> Vec<DrawKind> {
        canvas.draws().iter().map(|d| d.kind).collect()
    }

    /// Harry in the middle of chunk (`cx`, `cz`), facing `angle`.
    fn place_harry(w: &mut World, cx: i32, cz: i32, angle: i16) {
        let middle = |c: i32| c * CHUNK + CHUNK / 2;
        w.harry.position = [middle(cx), 0, middle(cz)];
        w.harry.rotation = [0, angle, 0];
    }

    /// Opening: a frame held for the screen's clear (the step's top not run again as it goes on); then the screen set
    /// to 320 x 448, the map Harry's part of the town has, zoomed out, the view not chosen, the radio stopped and the
    /// map's sound, the picture read and waited for (the tick held); then the least frames a step 1 (the paper-map
    /// pacing), the fade in, the map shown.
    #[test]
    fn opening() {
        let mut w = world();
        let mut rig = Rig::new(crate::FIRST_SCREEN);
        w.clock.delta_time_raw = 100;
        w.clock.min_frames = 2;
        rig.run(&mut w);
        assert_eq!((w.paper_map.held, w.clock.wait_frames), (Held::ScreenClear, 1));
        assert_eq!(w.save.play_time, 100);
        w.clock.wait_frames = 0;
        let canvas = rig.run(&mut w);
        assert_eq!(canvas.screen(), MAP_SCREEN);
        assert_eq!((w.paper_map.map, w.paper_map.markings_loaded, w.paper_map.view_x), (1, 0, -1));
        assert_eq!((w.paper_map.zoom, w.paper_map.zoomed_in), (4096, false));
        assert_eq!(w.sound.requests.made.last(), Some(&MAP_SOUND));
        assert_eq!(w.paper_map.picture, Some(0), "the map's picture asked");
        assert_eq!(w.clock.load_wait, LoadWait::Begun);
        rig.run_on(&mut w, 4, |w| w.states.steps[0] == SHOW);
        assert_eq!(w.save.play_time, 100, "the play time counted once in the held tick");
        assert_eq!(w.clock.min_frames, 1, "the paper-map pacing");
        assert_eq!(w.fade.status, 6, "the fade in started");
        assert_eq!(w.paper_map.held, Held::None);
    }

    /// Shown on the school's second floor with both its other floors: the map behind, the floor arrows (the floor
    /// below's linked last, drawn first), then Harry's triangle and its outline, as the game draws them; the music
    /// paused under the map; Harry's arrow from the school's place for his chunk, its tip toward the way he faces.
    #[test]
    fn shown_in_the_games_order() {
        let mut w = shown();
        let mut rig = Rig::new(MAP_SCREEN);
        w.save.paper_maps |= 1 << 5 | 1 << 6 | 1 << 7;
        w.paper_map.map = 6;
        w.save.paper_map = 6;
        w.save.map = 5;
        place_harry(&mut w, -4, 0, 0);
        let canvas = rig.run(&mut w);
        assert_eq!(kinds(&canvas), [PAPER_MAP, FLOOR_ARROWS, FLOOR_ARROWS, HARRY_ARROW, HARRY_ARROW, HARRY_ARROW, HARRY_ARROW]);
        assert_eq!(w.sound.requests.music_flags & crate::play::MUSIC_PAUSE, crate::play::MUSIC_PAUSE);
        // The floor below's arrow first: its tip 216 lines below the middle.
        let Shape::Shaded { corners: Corners::Three(c), .. } = canvas.draws()[1].shape else { panic!() };
        assert_eq!(c[0], Point { x: 160, y: 224 + 216 });
        // Harry at the school's place (-43, 90), facing up the map: his tip 6 above, the screen's lines doubled.
        let Shape::Shaded { corners: Corners::Three(c), rgb } = canvas.draws()[3].shape else { panic!() };
        assert_eq!(c[0], Point { x: 160 - 43, y: 224 + (90 - 6) * 2 });
        assert_eq!((rgb[0], rgb[1]), (Rgb { r: 0, g: 0, b: 255 }, Rgb { r: 0, g: 255, b: 0 }));
        // L1 held: no arrow.
        w.input.pads[0].held = Buttons::L1;
        assert!(!kinds(&rig.run(&mut w)).contains(&HARRY_ARROW));
    }

    /// The map drawn whole: the shown part of its 320 x 480 picture from the screen's left and its 240 lines above
    /// the middle; zoomed in at the far corner, its last 160 x 120 map pixels over the same area.
    #[test]
    fn the_map_drawn_whole() {
        let mut w = shown();
        let mut links = Links::default();
        draw_map(&mut w, &mut links, 0, 0, ONE as u16);
        draw_map(&mut w, &mut links, 160, 120, 2048);
        let mut canvas = Canvas::new(MAP_SCREEN);
        links.flush(&mut canvas);
        for draw in canvas.draws() {
            let Shape::Picture { dst, .. } = draw.shape else { panic!() };
            assert_eq!((dst[0], dst[3]), (Point { x: 0, y: -16 }, Point { x: 320, y: 464 }));
        }
        let srcs: Vec<_> = canvas
            .draws()
            .iter()
            .map(|d| match d.shape {
                Shape::Picture { src, .. } => src,
                _ => panic!(),
            })
            .collect();
        // Linked last, drawn first.
        assert_eq!(srcs, [Rect { x: 160, y: 240, width: 160, height: 240 }, Rect { x: 0, y: 0, width: 320, height: 480 }]);
    }

    /// The markings by story flag: a mark's picture for each of its two flags (the flag after the set's first, then
    /// the next), placed from the map's middle at the scroll and scale, taken off the map; one mark at a shade.
    #[test]
    fn markings_by_story_flag() {
        let mut w = shown();
        let marks = |w: &World, mode: i32, flag: i32, shade: i32| {
            let mut links = Links::default();
            draw_markings(w, &mut links, mode, 1, flag, shade, 0, 0, ONE as u16);
            let mut canvas = Canvas::new(MAP_SCREEN);
            links.flush(&mut canvas);
            canvas.draws().to_vec()
        };
        assert!(marks(&w, SET_MARKS, 0, 0).is_empty(), "no flag set");
        w.save.set_story_flag(868);
        let drawn = marks(&w, SET_MARKS, 0, 0);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].blend, Blend::Subtract);
        let Shape::Picture { tex, src, dst, tint } = drawn[0].shape else { panic!() };
        assert_eq!((tex, src, tint), (TexId(2), Rect { x: 4, y: 8, width: 16, height: 32 }, Tint::NONE));
        assert_eq!((dst[0], dst[3]), (Point { x: 180, y: 184 }, Point { x: 196, y: 216 }));
        // One mark by its flag at shade 64 (the game's own count: flag 869 is the second mark's second picture).
        let drawn = marks(&w, ONE_MARK, 869, 64);
        let Shape::Picture { dst, tint, .. } = drawn[0].shape else { panic!() };
        assert_eq!((dst[0], tint.r), (Point { x: 150, y: 224 + 14 }, 0.5));
        // The old town's markings without its set: none; a map without markings: none.
        assert!(!draw_markings(&w, &mut Links::default(), SET_MARKS, 0, 0, 0, 0, 0, ONE as u16));
    }

    /// Zooming: the enter button zooms in around Harry the first time (the view's centre from his place), 196 a step
    /// down to 0; the stick then moves the view by its push past the dead zone x 16384 / 75 (the D-pad at 45), within
    /// the map; enter again zooms back out, 196 a step up to the whole map.
    #[test]
    fn zooming_and_moving_the_view() {
        let mut w = shown();
        let mut rig = Rig::new(MAP_SCREEN);
        press(&mut w, Buttons::SOUTH);
        rig.run(&mut w);
        assert!(w.paper_map.zoomed_in);
        assert_eq!((w.paper_map.view_x, w.paper_map.view_y), ((33 + 80) * ONE, (-28 + 60) * ONE));
        assert_eq!(w.paper_map.zoom, 4096 - 196);
        press(&mut w, Buttons::NONE);
        w.input.pads[0].left = Stick { x: 1.0, y: 0.0 };
        w.input.pads[0].held = Buttons::DOWN;
        rig.run(&mut w);
        assert_eq!(w.paper_map.view_x, 113 * ONE + 64 * 16384 / 75);
        assert_eq!(w.paper_map.view_y, 32 * ONE + 45 * 16384 / 75);
        for _ in 0..30 {
            rig.run(&mut w);
        }
        assert_eq!((w.paper_map.zoom, w.paper_map.view_x), (0, 160 * ONE), "zoomed in, the view at the map's edge");
        press(&mut w, Buttons::SOUTH);
        rig.run(&mut w);
        assert!(!w.paper_map.zoomed_in);
        assert_eq!(w.paper_map.zoom, 196);
        press(&mut w, Buttons::NONE);
        for _ in 0..30 {
            rig.run(&mut w);
        }
        assert_eq!(w.paper_map.zoom, 4096);
    }

    /// The stick's push as the game reads it: nothing inside the dead zone, past it counted from its edge (the most
    /// 64 down or right, -64 up or left), the D-pad standing in at 45 where the stick is in the middle.
    #[test]
    fn the_sticks_push() {
        let mut w = world();
        let push = |w: &mut World, x: f32, y: f32, held: Buttons| {
            w.input.pads[0] = Pad { left: Stick { x, y }, held, ..Pad::default() };
            stick_push(w)
        };
        assert_eq!(push(&mut w, 0.4, -0.4, Buttons::NONE), (0, 0));
        assert_eq!(push(&mut w, 1.0, -1.0, Buttons::NONE), (64, -64));
        assert_eq!(push(&mut w, 0.5, -0.5001, Buttons::NONE), (1, -1));
        assert_eq!(push(&mut w, 0.0, 0.0, Buttons::RIGHT | Buttons::UP), (45, -45));
        assert_eq!(push(&mut w, -1.0, 0.0, Buttons::RIGHT | Buttons::UP | Buttons::DOWN), (-64, 0));
    }

    /// Turning to another floor (zoomed out, the whole map): up to the floor above when Harry has its map; the fade
    /// out, then the map turned to with its sound, read (its markings too when they differ), the fade in.
    #[test]
    fn turning_to_another_floor() {
        let mut w = shown();
        let mut rig = Rig::new(MAP_SCREEN);
        w.paper_map.map = 6;
        w.paper_map.markings_loaded = 4;
        w.save.paper_maps = 1 << 6;
        press(&mut w, Buttons::MOVE_UP);
        rig.run(&mut w);
        assert_eq!(w.states.steps[0], SHOW, "no map of the floor above");
        w.save.paper_maps |= 1 << 7;
        rig.run(&mut w);
        assert_eq!((w.states.steps[0], w.paper_map.next_map, w.fade.status), (TURN, 7, 2));
        press(&mut w, Buttons::NONE);
        w.fade.status = 5;
        rig.run(&mut w);
        assert_eq!((w.states.steps[0], w.paper_map.map), (READ, 7));
        assert_eq!(w.sound.requests.made.last(), Some(&MAP_SOUND));
        let markings = w.paper_map.markings_picture;
        rig.run(&mut w);
        assert_eq!(w.paper_map.markings_picture, markings, "the school's markings already read");
        rig.run_on(&mut w, 4, |w| w.states.steps[0] == SHOW);
        assert_eq!(w.fade.status, 6);
    }

    /// Closing to play with the map button: its sound and the fade out; once faded out, play's screen set again and
    /// back to play, the paper map screen the state before.
    #[test]
    fn closing_to_play() {
        let mut w = shown();
        let mut rig = Rig::new(MAP_SCREEN);
        press(&mut w, Buttons::SELECT);
        rig.run(&mut w);
        assert_eq!((w.states.steps[0], w.fade.status), (CLOSE, 2));
        assert_eq!(w.sound.requests.made.last(), Some(&MAP_SOUND));
        w.fade.status = 5;
        let canvas = rig.run(&mut w);
        assert_eq!((w.states.game_state, w.states.previous), (GameState::InGame, GameState::PaperMapScreen));
        assert_eq!((w.states.steps, w.states.play_state), ([0, 0, 0], PlayState::Gameplay));
        assert_eq!(canvas.screen(), PLAY_SCREEN);
    }

    /// Closing to the inventory (only the cancel button closes): the tick held 64 frames, the picture darkened 8 more
    /// each frame after the first; then the wait for the loads, the screen black at once and the closing step; back to
    /// the inventory once that is seen.
    #[test]
    fn closing_to_the_inventory() {
        let mut w = shown();
        let mut rig = Rig::new(MAP_SCREEN);
        w.states.previous = GameState::InventoryScreen;
        press(&mut w, Buttons::SELECT);
        rig.run(&mut w);
        assert_eq!(w.states.steps[0], SHOW, "the map button does not close it");
        press(&mut w, Buttons::NORTH);
        rig.run(&mut w);
        assert_eq!((w.paper_map.held, w.clock.wait_frames), (Held::Darkening, 64));
        // As the main pass counts the held frames down.
        let levels: Vec<_> = [63, 62, 61, 32, 31, 0].iter().map(|&f| {
            w.clock.wait_frames = f;
            held_darkening(&w).unwrap()
        }).collect();
        assert_eq!(levels, [0, 8, 16, 248, 255, 255]);
        press(&mut w, Buttons::NONE);
        rig.run_on(&mut w, 4, |w| w.states.steps[0] == CLOSE);
        assert_eq!((w.paper_map.held, w.fade.status), (Held::None, 4));
        assert_eq!(held_darkening(&w), None);
        w.fade.status = 5;
        rig.run(&mut w);
        assert_eq!((w.states.game_state, w.states.previous), (GameState::InventoryScreen, GameState::PaperMapScreen));
    }

    /// Harry's place on the maps: the café's on the old town's map (and the map's own turn for map2_s01's), the school's
    /// by its table of places for his chunk, the sewer's by the game's shifts (rounded towards 0); none on a map that
    /// does not place him, nor past the tables of places.
    #[test]
    fn harrys_place_on_the_maps() {
        let mut w = world();
        place_harry(&mut w, 0, 0, 100);
        assert_eq!(harry_on_map(&w, OLD_TOWN), Some((33, -28, 100)));
        w.save.map = 11;
        assert_eq!(harry_on_map(&w, OLD_TOWN), Some((38, 50, 2148)));
        w.save.map = 3;
        assert_eq!(harry_on_map(&w, OLD_TOWN), None);
        // The school: chunk (-3, 0) is the table's (1, 2), 30 Q12 units right of its middle: 30 / 819 = 0.
        place_harry(&mut w, -3, 0, 0);
        w.harry.position[0] += 30;
        assert_eq!(harry_on_map(&w, 6), Some((-36, -74, 0)));
        // Past the tables (the original read on into other data): none.
        place_harry(&mut w, 30, 0, 0);
        assert_eq!(harry_on_map(&w, 6), None);
        // The sewer's first floor: across from -z, down from -x, by 2048ths, a quarter turn back.
        w.harry.position = [40_961, 0, 0];
        w.harry.rotation = [0, 0, 0];
        assert_eq!(harry_on_map(&w, FOG_SEWER_1F), Some((0, 40 - 20, -1024)));
        assert_eq!(harry_on_map(&w, 0), None);
    }

    /// The katana's room (map0_s02's cell (-4, 1)) shows Harry at the house he enters it from (map2_s00's (3, 5)),
    /// facing as there; the convenience store beside it (-4, 0) keeps its own place and turn.
    #[test]
    fn the_katana_room_on_the_old_towns_map() {
        let mut w = world();
        w.harry.position = [q12_m(-140.27), 0, q12_m(58.1)];
        w.harry.rotation = [0, 100, 0];
        w.save.map = 2;
        assert_eq!(harry_on_map(&w, OLD_TOWN), Some((-58, -28, 100)));
        w.save.map = 10;
        w.harry.position = [q12_m(122.5), 0, q12_m(218.0)];
        assert_eq!(harry_on_map(&w, OLD_TOWN), Some((-58, -28, 100)), "the house's room");
        w.save.map = 2;
        w.harry.position = [q12_m(-144.0), 0, q12_m(16.0)];
        assert_eq!(harry_on_map(&w, OLD_TOWN), Some((36, -76, 100 + QUARTER)), "the convenience store");
    }

    fn q12_m(metres: f32) -> i32 {
        (metres * 4096.0) as i32
    }

    /// The closing frames: five, each four lines through three points (eight segments), on the end rectangle once the
    /// progress is whole, their blue fading frame by frame.
    #[test]
    fn closing_frames() {
        let mut links = Links::default();
        draw_closing_frames(&mut links, 4096, -100, -50, 40, 20, 10, 20, 30, 40);
        let mut canvas = Canvas::new(MAP_SCREEN);
        links.flush(&mut canvas);
        let lines: Vec<_> = canvas
            .draws()
            .iter()
            .map(|d| match d.shape {
                Shape::Line { from, to, rgb } => (from, to, rgb.b),
                _ => panic!(),
            })
            .collect();
        assert_eq!(lines.len(), 40);
        // Linked last, drawn first: the fifth frame's last segment, (x0, y0 - 1) on (10 + 160, 20 + 224 - 1).
        assert_eq!(lines[0], (Point { x: 170, y: 285 }, Point { x: 170, y: 243 }, 128 - 51));
        assert_eq!(lines[39].2, 128);
    }

    /// The named values while the screen runs, none outside it.
    #[test]
    fn named_values() {
        let mut w = shown();
        place_harry(&mut w, 0, 0, 0);
        let names = |w: &World| {
            let mut v = Vec::new();
            named(w, &mut |n, value| v.push((n.to_string(), value)));
            v
        };
        let v = names(&w);
        let get = |name: &str| v.iter().find(|(n, _)| n == name).map(|(_, value)| value.clone());
        assert_eq!(get("paper_map.zoom"), Some(Value::Int(4096)));
        assert_eq!(get("paper_map.scroll"), Some(Value::List(vec![Value::Int(-1), Value::Int(0)])));
        assert_eq!(get("paper_map.arrow"), Some(Value::List(vec![Value::Int(33), Value::Int(-28), Value::Int(0)])));
        w.states.game_state = GameState::InGame;
        assert!(names(&w).is_empty());
    }
}


#[cfg(test)]
mod widescreen {
    use super::*;

    /// The zoom's values as the screen steps it, in (from the whole map) and out (from zoomed in).
    fn zooms() -> Vec<i32> {
        let inward = (0..).map(|n| (ONE - n * ZOOM_STEP).max(0)).take_while(|&z| z > 0).chain([0]);
        let outward = (0..).map(|n| (n * ZOOM_STEP).min(ONE)).take_while(|&z| z < ONE).chain([ONE]);
        inward.chain(outward).collect()
    }

    /// `scroll` and `scale` at zoom `zoom`.
    fn at(zoom: i32, view: i32) -> (u16, u16) {
        ((view.wrapping_sub(mul_q12(zoom, view)) as u32 >> 12) as u16, ((zoom >> 1) + ONE / 2) as u16)
    }

    /// Widescreen Off (or a picture no wider than the 4:3): the view's own scroll at every zoom and view; and on any
    /// wider picture the whole map is drawn exactly as on the 4:3.
    #[test]
    fn the_four_three_and_the_whole_map_as_ever() {
        for zoom in zooms() {
            for view in (0..=VIEW_X_MOST).step_by(ONE as usize / 4) {
                let (scroll, scale) = at(zoom, view);
                assert_eq!(held_scroll(scroll, scale, SCREEN_HALF), scroll);
            }
        }
        let whole = map_span(0, 0, ONE as u16, SCREEN_HALF);
        assert_eq!(whole, (Rect { x: 0, y: 0, width: 320, height: 480 }, [-160, -240, 160, 240]));
        for half in SCREEN_HALF..=320 {
            assert_eq!(held_scroll(0, ONE as u16, half), 0, "half {half}");
            assert_eq!(map_span(0, 0, ONE as u16, half), whole, "half {half}");
        }
    }

    /// On a wider picture, at every zoom and view: each side of the map ends at the picture's edge or at the map's own
    /// edge inside it; the map wider than the picture by a texel fills it (zoomed in: always, the view at the map's
    /// edges too), narrower by a texel it lies whole in it.
    #[test]
    fn the_map_and_the_picture_one_within_the_other() {
        for half in [161, 175, 192, 193, 214, 240, 300] {
            for zoom in zooms() {
                for view in (0..=VIEW_X_MOST).step_by(ONE as usize / 4) {
                    let (scroll, scale) = at(zoom, view);
                    let held = held_scroll(scroll, scale, half);
                    let (src, [left, _, right, _]) = map_span(held, 0, scale, half);
                    let case = format!("half {half} zoom {zoom} view {view}: scroll {scroll} held {held} src {src:?} {left}..{right}");
                    assert!(src.x >= 0 && src.x + src.width <= MAP_COLUMNS && src.width > 0, "{case}");
                    assert!(left == -half || (src.x == 0 && left > -half), "{case}");
                    assert!(right == half || (src.x + src.width == MAP_COLUMNS && right < half), "{case}");
                    let wider = f64::from(MAP_COLUMNS) - f64::from(2 * half) * f64::from(scale) / f64::from(ONE);
                    if wider >= 1.0 || zoom == 0 {
                        assert_eq!((left, right), (-half, half), "fills: {case}");
                    } else if wider <= -1.0 {
                        assert_eq!((src.x, src.width), (0, MAP_COLUMNS), "whole: {case}");
                    }
                }
            }
        }
    }
}
