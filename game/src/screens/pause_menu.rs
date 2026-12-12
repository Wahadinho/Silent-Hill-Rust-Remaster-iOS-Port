// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The pause menu's rows (the owner's menus, Nov 15; Version 1's pause menu, its addons game_menus.rs and the owner's
//! design of Oct 16): under the game's own blinking PAUSED, in the style of the game's Options rows, Resume, Brightness,
//! Graphics and Return to Title, the cursor on Resume each time the pause opens.
//!
//! - Up and Down choose a row (round, the Move sound, the underline sliding over 8 frames as the Options'). The enter
//!   buttons, but the pause button, choose; a cancel button resumes, as the pause button does (no sound).
//! - Resume: back to the game. Brightness and Graphics: the Confirm sound, and the game's own Options screen
//!   opens on that screen (`trip`), the game faded out as it is for the Options from play; leaving it comes back to the
//!   pause with the cursor on the row that opened it (`returning`). Return to Title asks to confirm (No chosen first,
//!   "unsaved progress will be lost"): Yes goes to the title by the game's warm reset (`States::title_asked`).
//!
//! Left out of Version 1's menu: Capture Sound (a feature to wait for), and its Graphics & Music page over the paused game at a
//! quarter of its brightness (the page is the Options' own, as from the Options list; its Show the game is every
//! settings page's: show_game.rs).
//!
//! The rows are drawn as the Options' lists: bullets, the sliding underline, white text in the game's font.

use engine::Services;
use engine::controller::Buttons;
use engine::draw2d::Point;

use super::brightness_rows::width;
use super::{HIGHLIGHT_FRAMES, Links, SOUND_CANCEL, SOUND_CONFIRM, SOUND_MOVE, WHITE, draw_bullet, draw_highlight, menu_sound, pad};
use crate::{World, maths, text};

/// The rows.
const ROWS: [&[u8]; 4] = [b"Resume", b"Brightness", b"Graphics", b"Return_to_Title"];
pub(crate) const RESUME: i32 = 0;
pub(crate) const BRIGHTNESS: i32 = 1;
pub(crate) const GRAPHICS: i32 = 2;
const TITLE: i32 = 3;
/// Where the rows are: the labels' x, the first row's y (30 under PAUSED's), the rows 16 apart; the underline runs from
/// 25 left of the labels to 4 past their end, 14 under their top.
const PAUSED_Y: i32 = 104;
const ROWS_X: i32 = 102;
const FIRST_Y: i32 = PAUSED_Y + 30;
const STEP: i32 = 16;
const BULLET_GAP: i32 = 25;
const END_PAST: i32 = 4;
/// The confirmation: its two lines from the rows' top, 18 apart, centred; Yes and No 48 below, their labels' x.
const ASK: [&[u8]; 2] = [b"Return_to_the_title?", b"Unsaved_progress_will_be_lost."];
const ASK_STEP: i32 = 18;
const ANSWER_Y: i32 = FIRST_Y + 48;
const YES_X: i32 = 160 - 48;
const NO_X: i32 = 160 + 40;
/// The string layer the Options' text is drawn in.
const TEXT_LAYER: i32 = 8;

/// What the menu does with this frame's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    None,
    Resume,
    /// Open the Options on screen `row` (`BRIGHTNESS` or `GRAPHICS`).
    Open(i32),
    ToTitle,
}

/// The menu's state: the chosen row, the one before and the underline's slide (8: at rest) with where it slides from
/// and to; the confirmation (None: not asked; Some(true): Yes chosen); the row that opened the Options and the one the
/// pause comes back on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PauseMenu {
    pub row: i32,
    before: i32,
    time: i32,
    from: i32,
    to: i32,
    confirm: Option<bool>,
    pub(crate) trip: Option<i32>,
    pub(crate) returning: Option<i32>,
}

/// The pause opens: the cursor on Resume, or on the row that went to the Options when it comes back.
pub(crate) fn open(w: &mut World) {
    let row = w.options_screen.pause.returning.take().unwrap_or(RESUME);
    let at = end(w, row);
    w.options_screen.pause = PauseMenu { row, before: row, time: HIGHLIGHT_FRAMES, from: at, to: at, confirm: None, trip: None, returning: None };
}

/// The underline's end of row `row`, from the screen's centre.
fn end(w: &World, row: i32) -> i32 {
    ROWS_X + width(w, ROWS[row as usize]) + END_PAST - 160
}

/// The frame's buttons: Up and Down (round, at rest), the choice, cancel; `pause` is the pause button's, which the pause
/// state itself takes as Resume.
pub(crate) fn control(w: &mut World, services: &mut Services<'_>) -> Action {
    // Up and Down repeat while held, as the game's own lists (the owner, Nov 30: "behaving like a normal menu";
    // Version 1's rows took a new press only). The choice, cancel and the question: a new press only.
    let (_, pressed, repeated, _) = pad(w);
    let (pause, enter, cancel) = (w.options.controls[10], super::enter(w), super::cancel(w));
    let (choose, cancel) = (enter.without(pause), cancel.without(pause));
    if w.options_screen.pause.time < HIGHLIGHT_FRAMES {
        w.options_screen.pause.time += 1;
        return Action::None;
    }
    let m = w.options_screen.pause;
    match m.confirm {
        None => {
            let by = if repeated.any(Buttons::MOVE_UP) {
                ROWS.len() as i32 - 1
            } else if repeated.any(Buttons::MOVE_DOWN) {
                1
            } else {
                0
            };
            if by != 0 {
                menu_sound(w, services, SOUND_MOVE);
                let to = (m.row + by) % ROWS.len() as i32;
                let m = &mut w.options_screen.pause;
                (m.before, m.row, m.time) = (m.row, to, 0);
                return Action::None;
            }
            if pressed.any(choose) {
                match m.row {
                    BRIGHTNESS | GRAPHICS => {
                        menu_sound(w, services, SOUND_CONFIRM);
                        return Action::Open(m.row);
                    }
                    TITLE => {
                        menu_sound(w, services, SOUND_CONFIRM);
                        w.options_screen.pause.confirm = Some(false);
                    }
                    _ => return Action::Resume,
                }
            } else if pressed.any(cancel) {
                return Action::Resume;
            }
        }
        Some(yes) => {
            if pressed.any(Buttons::MOVE_LEFT | Buttons::MOVE_RIGHT) {
                menu_sound(w, services, SOUND_MOVE);
                w.options_screen.pause.confirm = Some(!yes);
            } else if pressed.any(choose) {
                menu_sound(w, services, if yes { SOUND_CONFIRM } else { SOUND_CANCEL });
                w.options_screen.pause.confirm = None;
                if yes {
                    return Action::ToTitle;
                }
            } else if pressed.any(cancel) {
                menu_sound(w, services, SOUND_CANCEL);
                w.options_screen.pause.confirm = None;
            }
        }
    }
    Action::None
}

/// `s` in white with its top left at (`x`, `y`) on the screen.
fn write(w: &mut World, services: &mut Services<'_>, x: i32, y: i32, s: &[u8]) {
    text::set_string_colour(w, WHITE);
    text::set_string_position(w, x, y);
    text::set_string_layer(w, TEXT_LAYER);
    text::draw_text(w, services.canvas, s);
}

/// A bullet with its border's left at `bx` and its top at `y` (from the screen's centre), the face a shade lit or not.
fn bullet(links: &mut Links, bx: i32, y: i32, inactive: bool) {
    let quad = |c: [(i32, i32); 4]| c.map(|(dx, dy)| Point { x: bx + dx, y: y + dy });
    draw_bullet(links, quad([(1, 1), (1, 13), (13, 1), (13, 13)]), false, inactive);
    draw_bullet(links, quad([(0, 0), (0, 14), (14, 0), (14, 14)]), true, inactive);
}

/// The rows (or the confirmation) with their bullets and the sliding underline.
pub(crate) fn draw(w: &mut World, services: &mut Services<'_>, links: &mut Links) {
    let m = w.options_screen.pause;
    match m.confirm {
        None => {
            if m.time == 0 {
                let (before, row) = (m.before, m.row);
                let (from, to) = (end(w, before), end(w, row));
                let o = &mut w.options_screen.pause;
                (o.from, o.to) = (from, to);
            }
            let m = w.options_screen.pause;
            let alpha = maths::sin(&w.data, m.time << 7) as i16 as i32;
            let y_of = |row: i32| FIRST_Y + row * STEP + 14 - 112;
            let (y0, y1) = (y_of(m.before), y_of(m.row));
            let slide = |a: i32, b: i32| a + ((b - a) * alpha >> 12);
            let x = ROWS_X - BULLET_GAP - 160;
            draw_highlight(links, [Point { x, y: slide(y0, y1) }, Point { x: slide(m.from, m.to), y: slide(y0, y1) }]);
            for (i, label) in ROWS.iter().enumerate() {
                let y = FIRST_Y + i as i32 * STEP;
                bullet(links, x, y - 112, i as i32 != m.row);
                write(w, services, ROWS_X, y, label);
            }
        }
        Some(yes) => {
            for (i, line) in ASK.iter().enumerate() {
                write(w, services, 160 - width(w, line) / 2, FIRST_Y + i as i32 * ASK_STEP, line);
            }
            for (label, x, chosen) in [(&b"Yes"[..], YES_X, yes), (&b"No"[..], NO_X, !yes)] {
                let bx = x - BULLET_GAP - 160;
                bullet(links, bx, ANSWER_Y - 112, !chosen);
                if chosen {
                    let end = x + width(w, label) + END_PAST - 160;
                    draw_highlight(links, [Point { x: bx, y: ANSWER_Y + 14 - 112 }, Point { x: end, y: ANSWER_Y + 14 - 112 }]);
                }
                write(w, services, x, ANSWER_Y, label);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows are four, the Options screens the pause opens are two, and the cursor starts on Resume.
    #[test]
    fn the_rows_and_where_the_cursor_starts() {
        assert_eq!(ROWS.len(), 4);
        let mut w = World::default();
        w.options_screen.pause.returning = Some(GRAPHICS);
        open(&mut w);
        assert_eq!((w.options_screen.pause.row, w.options_screen.pause.returning), (GRAPHICS, None));
        open(&mut w);
        assert_eq!(w.options_screen.pause.row, RESUME, "a new pause starts on Resume");
    }
}
