// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Show the game (Version 1's, its addons brightness_screen.rs and settings_page.rs; the owner's word, Nov 21: "I want
//! also to have a button to switch to the game while I'm removing or editing things... for all of the settings so we
//! can just compare them"; docs/notes/show-the-game.md): on every settings page reached from play, Select shows the
//! last picture of play behind a small band holding the row being changed, drawn with the settings as they are now;
//! Select again brings the page back. One rule for every page:
//!
//! - Kept (`after_pass`): at each step of play proper (in game, in gameplay, the world drawn), the scene the step handed
//!   over, its 2D draws but the Brightness Level's grey, and the place's share of that grey (its lighting's
//!   brightness). Not kept: the frame operations that lay an earlier picture again (blur, relit, trail, the kept
//!   picture) and the step's question to its picture (sight): nothing of the game's rules sees the picture shown.
//! - Shown, on the page Select turned it on: the kept scene handed over again each step, its grey laid at the game's
//!   Brightness Level by the game's own formula (`screen_brightness`), so every setting of the picture acts on it as in
//!   play. The page goes on as it is (its controls, its sounds, its state); its own draws are taken off (`band`) and
//!   the band drawn instead: x 24 to 295, y 184 to the bottom, the picture under it at a quarter (two black averages);
//!   the page's chosen row on its line (y 188), the hint line (y 206: the Select icon at x 39 and "Hide the game"), and
//!   "n/N" (which of the rows Up and Down step through) in light grey ending at x 292, on the hint line, or on the row's
//!   line where the hint line holds the page's own button (the Brightness screen's Default). The screen's fade lies
//!   over all of it, and HDR lifts it as play (frame.rs `shows`).
//! - The page up from play has the hint line (y 206, the Select icon and "Show the game"): the Brightness screen's and
//!   the Graphics page's (brightness_rows.rs, graphics_page.rs: everything above it 16 higher, Version 1's lift), and the
//!   game's lists' (`list_hint`: the Options list at the Graphics page's places, 16 higher as that page; Extra Options
//!   as they are).
//! - Each page comes up with the game hidden, and leaving the Options hides it.
//! - Available on the Options reached from play (in game, or from the item screen) once a picture is kept; never from
//!   the title. Select is the game's for nothing on these pages; where the player gave it to enter, cancel or the
//!   options button it stays theirs, and with Start held it is the game's reset.
//!
//! Left as the game has it: blood already spilt keeps its colour (the game chooses it as the blood falls), and View Mode
//! turns the camera only once play goes on.

use engine::Services;
use engine::controller::Buttons;
use engine::draw2d::{Blend, Draw, DrawKind, Point, Rect, Rgb, Screen, Shape};
use engine::scene::Frame;

use super::brightness_rows::{self, Icon};
use super::{Links, SOUND_CANCEL, SOUND_CONFIRM, WHITE, menu_sound, pad};
use crate::fade::overlay;
use crate::{GameState, PlayState, World, text};

/// The settings pages Show the game is on: the Options' list, the extra options, the Brightness screen, the Graphics &
/// Music page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    List,
    Extra,
    Brightness,
    Graphics,
}

/// The last picture of play (`keep`), and the page it is shown on (none: hidden).
#[derive(Clone, Debug, Default)]
pub struct ShowGame {
    kept: Option<Kept>,
    on: Option<Page>,
}

/// A step of play as it was handed over: its scene, its 2D draws but the grey and the screen they are on, and the
/// place's share of the Brightness Level's grey (its lighting's brightness, 4096ths).
#[derive(Clone, Debug)]
struct Kept {
    scene: Frame,
    draws: Vec<Draw>,
    screen: Screen,
    share: i16,
}

/// The band (Version 1's): its left and right ends, its top (to the screen's bottom); the row's line and the hint line;
/// the Select icon's x and its text 16 to the right; where "n/N" ends.
pub(super) const BAND_X: (i32, i32) = (24, 296);
const BAND_Y: i32 = 184;
pub(super) const LINE_Y: i32 = 188;
pub(super) const HINT_Y: i32 = 206;
const SELECT_X: i32 = 39;
const ICON_TEXT: i32 = 16;
const COUNT_END: i32 = 292;
/// The game's light grey (its string colour 6): "n/N".
const LIGHT_GREY: i32 = 6;
/// The band's black, in front of the pictures and behind every other overlay; what it is among the draws.
const BAND_LAYER: i32 = 15;
/// The hint line's icons over the band.
pub(super) const ICON_LAYER: i32 = BAND_LAYER - 1;
const BAND: DrawKind = DrawKind(33);
/// The extra options' list: the first entry's top, the entries' step (the main list's rows stand at the Graphics page's
/// places: options.rs `main_row_y`); what of a list's row the band takes (its text, its setting's arrows, a volume bar)
/// within this far above and below its line.
const EXTRA_TOP: i32 = 64;
const LIST_STEP: i32 = 16;
const ROW_STRIP: (i32, i32) = (4, 18);
/// The lowest a list's underline may be with the hint line under it (Version 1's last row at 174 lifted from 190).
const LAST_UNDERLINE: i32 = 190;

/// The page the Options show now (its way in and out included), none on any other screen.
fn page_of(w: &World) -> Option<Page> {
    if w.states.game_state != GameState::Options {
        return None;
    }
    match w.states.steps[0] {
        super::MAIN
        | super::LEAVE
        | super::LEAVE_MAIN
        | super::ENTER_SCREEN_POSITION
        | super::ENTER_BRIGHTNESS
        | super::ENTER_CONTROLLER
        | super::ENTER_EXTRA
        | super::ENTER_GRAPHICS => Some(Page::List),
        super::EXTRA | super::LEAVE_EXTRA => Some(Page::Extra),
        super::BRIGHTNESS => Some(Page::Brightness),
        super::GRAPHICS | super::WAIT_GRAPHICS | super::LEAVE_GRAPHICS => Some(Page::Graphics),
        _ => None,
    }
}

/// A game to show: the Options reached from play (in game, or from the item screen), a picture of play kept.
pub(super) fn available(w: &World) -> bool {
    w.shown_game.kept.is_some() && matches!(w.states.previous, GameState::InGame | GameState::InventoryScreen)
}

/// The game is shown on the page up now.
pub(crate) fn shown(w: &World) -> bool {
    w.shown_game.on.is_some() && w.shown_game.on == page_of(w) && available(w)
}

/// Select on page `page` (in its own step, taking the controller): the game shown, or the page back.
pub(super) fn control(w: &mut World, services: &mut Services<'_>, page: Page) {
    let (held, pressed, _, _) = pad(w);
    let theirs = super::enter(w) | super::cancel(w) | super::option_button(w);
    if !pressed.any(Buttons::SELECT) || held.any(Buttons::START) || theirs.any(Buttons::SELECT) || !available(w) {
        return;
    }
    let showing = shown(w);
    w.shown_game.on = if showing { None } else { Some(page) };
    menu_sound(w, services, if showing { SOUND_CANCEL } else { SOUND_CONFIRM });
}

/// After a pass's hand-over (frame.rs): in play proper, the step kept; on a page showing the game, the kept step handed
/// over as this one's; the game hidden once its page is gone. The title lets the kept picture go.
pub(crate) fn after_pass(w: &mut World, services: &mut Services<'_>) {
    let s = &w.states;
    if s.game_state == GameState::InGame && s.play_state == PlayState::Gameplay && services.scene.screen_effects {
        keep(w, services);
    } else if shown(w) {
        hand_over(w, services);
    }
    if w.shown_game.on.is_some() && w.shown_game.on != page_of(w) {
        w.shown_game.on = None;
    }
    // The screen's fade over the views of other scenes (the Brightness screen's small pictures), as it lies over the 2D.
    let fade = services.canvas.draws().iter().find(|d| d.kind == crate::fade::kinds::FADE).and_then(|d| match d.shape {
        Shape::Fill { rgb, .. } => Some((rgb.r, d.blend == Blend::Add)),
        _ => None,
    });
    for v in &mut services.canvas.views {
        v.fade = fade.unwrap_or((0, false));
    }
    if w.states.game_state == GameState::MainMenu {
        w.shown_game.kept = None;
    }
}

/// The step kept: its scene but what lays an earlier picture again and its question to the picture, its 2D draws but
/// the grey, and the place's share of the grey.
fn keep(w: &mut World, services: &Services<'_>) {
    let share = w.environment.current.brightness;
    let k = w.shown_game.kept.get_or_insert_with(|| Kept { scene: Frame::default(), draws: Vec::new(), screen: Screen::default(), share: 0 });
    k.scene.clone_from(services.scene);
    let scene = &mut k.scene;
    (scene.blur, scene.relit, scene.feedback, scene.kept, scene.sight) = (None, false, None, None, None);
    k.draws.clear();
    k.draws.extend(services.canvas.draws().iter().filter(|d| d.kind != crate::map::GREY).copied());
    k.screen = services.canvas.screen();
    k.share = share;
}

/// The kept step handed over as this one's, its grey at the game's Brightness Level now; its 2D draws again (on the
/// screen they were drawn on).
fn hand_over(w: &World, services: &mut Services<'_>) {
    let Some(k) = &w.shown_game.kept else { return };
    let grey = crate::environment::screen_brightness(k.share, w.options.brightness);
    services.scene.clone_from(&k.scene);
    services.scene.clock = engine::scene::Clock { step: u64::from(w.clock.ticks) };
    services.scene.environment.brightness = grey as f32 / 255.0;
    if k.screen == services.canvas.screen() {
        for d in &k.draws {
            services.canvas.add(*d);
        }
    }
    if k.scene.screen_effects {
        crate::map::lay_grey(grey, services.canvas);
    }
}

/// The hint line's Select part, "Show the game" (the page up) or "Hide the game" (the game shown).
pub(super) fn draw_hint(w: &mut World, services: &mut Services<'_>, links: &mut Links, showing: bool) {
    let s: &[u8] = if showing { b"Hide_the_game" } else { b"Show_the_game" };
    write(w, services, SELECT_X + ICON_TEXT, HINT_Y, s, WHITE);
    brightness_rows::draw_icon(w, links, Icon::Select, SELECT_X, showing);
}

/// The game's lists from play (a game to show): the hint line under them. The main list stands at the Graphics page's
/// places, already 16 higher over it (graphics_page.rs `places`); where the extra options' last row would reach it
/// (its underline below y 190), their own draws this step (from `page_draws` on: text, arrows, volume bars, underline
/// and bullets; not the picture and bands) 16 higher, as Version 1's page lifts everything above its hint line.
pub(super) fn list_hint(w: &mut World, services: &mut Services<'_>, page_draws: usize) {
    let lift = match page_of(w) {
        Some(Page::List) => false,
        Some(Page::Extra) => EXTRA_TOP + (w.options_screen.extra_entries - 1) * LIST_STEP + 14 > LAST_UNDERLINE,
        _ => return,
    };
    if !available(w) {
        return;
    }
    if lift {
        let lifted = [crate::fade::kinds::TEXT, super::ARROW, super::VOLUME_BAR, super::HIGHLIGHT, super::BULLET];
        let up = Point { x: 0, y: -super::graphics_page::HINT_LIFT };
        for d in services.canvas.take_from(page_draws) {
            let shape = if lifted.contains(&d.kind) { super::moved(d.shape, up) } else { d.shape };
            services.canvas.add(Draw { shape, ..d });
        }
    }
    let mut links = Links::default();
    draw_hint(w, services, &mut links, false);
    links.flush(services);
}

/// `s` in string colour `colour` with its top left at (`x`, `y`) on the screen, in the page's text layer.
fn write(w: &mut World, services: &mut Services<'_>, x: i32, y: i32, s: &[u8], colour: i32) {
    text::set_string_colour(w, colour);
    text::set_string_position(w, x, y);
    text::set_string_layer(w, super::TEXT_LAYER);
    text::draw_text(w, services.canvas, s);
}

/// The game shown: the page's own draws this step (`page`, on the canvas's places) are left out and the band drawn:
/// its black, the chosen row (the page's, on the band's line), the hint line and "n/N".
pub(super) fn band(w: &mut World, services: &mut Services<'_>, page: &[Draw]) {
    let Some(on) = w.shown_game.on else { return };
    services.canvas.views.clear();
    let mut links = Links::default();
    let rect = Rect { x: BAND_X.0 - 160, y: BAND_Y - 112, width: BAND_X.1 - BAND_X.0, height: 224 - BAND_Y };
    for _ in 0..2 {
        links.link(overlay(BAND_LAYER), Blend::Average, false, BAND, Shape::Fill { rect, rgb: Rgb::default() });
    }
    let ((chosen, count), count_y) = match on {
        Page::Brightness => (brightness_rows::draw_band_row(w, services, &mut links, LINE_Y), LINE_Y),
        Page::Graphics => (super::graphics_page::draw_band_row(w, services, &mut links, LINE_Y), HINT_Y),
        Page::List | Page::Extra => {
            let o = &w.options_screen;
            let (chosen, count, top) = match on {
                Page::List => (o.main_chosen, super::MAIN_ENTRIES, super::main_row_y(w, o.main_chosen).unwrap_or(0)),
                _ => (o.extra_chosen, o.extra_entries, EXTRA_TOP + o.extra_chosen * LIST_STEP),
            };
            moved_row(services, page, top);
            ((chosen.max(0) as usize, count.max(1) as usize), HINT_Y)
        }
    };
    draw_hint(w, services, &mut links, true);
    let n = format!("{}/{count}", chosen + 1).into_bytes();
    let x = COUNT_END - brightness_rows::width(w, &n);
    write(w, services, x, count_y, &n, LIGHT_GREY);
    links.flush(services);
}

/// The row of a game's list whose text's top is `top`, as the list drew it this step (its text, its setting's arrows,
/// its volume bar: what lies within `ROW_STRIP` of it), moved down to the band's line.
fn moved_row(services: &mut Services<'_>, page: &[Draw], top: i32) {
    let kinds = [crate::fade::kinds::TEXT, super::ARROW, super::VOLUME_BAR];
    let dy = LINE_Y - top;
    for d in page.iter().filter(|d| kinds.contains(&d.kind)) {
        let Some((y0, y1)) = rows_of(&d.shape) else { continue };
        if y0 >= top - ROW_STRIP.0 && y1 <= top + ROW_STRIP.1 {
            services.canvas.add(Draw { shape: super::moved(d.shape, Point { x: 0, y: dy }), ..*d });
        }
    }
}

/// The top and bottom of a 2D shape (a plane's none).
fn rows_of(shape: &Shape) -> Option<(i32, i32)> {
    let span = |ys: &mut dyn Iterator<Item = i32>| ys.fold(None, |s: Option<(i32, i32)>, y| Some(s.map_or((y, y), |(a, b)| (a.min(y), b.max(y)))));
    match *shape {
        Shape::Fill { rect, .. } => Some((rect.y, rect.y + rect.height)),
        Shape::Picture { dst, .. } => span(&mut dst.iter().map(|p| p.y)),
        Shape::Flat { corners, .. } | Shape::Shaded { corners, .. } => match corners {
            engine::draw2d::Corners::Three(c) => span(&mut c.iter().map(|p| p.y)),
            engine::draw2d::Corners::Four(c) => span(&mut c.iter().map(|p| p.y)),
        },
        Shape::Line { from, to, .. } => Some((from.y.min(to.y), from.y.max(to.y))),
        Shape::OnPlane { .. } => None,
    }
}
