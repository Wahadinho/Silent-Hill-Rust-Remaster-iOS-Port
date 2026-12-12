// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The pause (the facts of Version 1's core/play_states.rs:467-504): "PAUSED" blinking a second on, a second off, the
//! play time still counting, the music and sounds held on the first frame; the pause button resumes. Under it Version 1's
//! rows (the owner's menus, Nov 15; screens/pause_menu.rs): Resume, Brightness, Graphics and Return to Title.
//!
//! The world is stopped by the in-game frame around it (the time step 0, as for any play state but gameplay), and the
//! rest of the frame goes on drawing it: the picture stays, the text over it.
//!
//! Fixed numbers here, who decided them: the sound requests holding and letting go the sound (3, 4), the blink's half
//! period (bit 11 of the raw time), the text's place (125, 104): the game's. The testers' buttons (L3, left, L1, L2,
//! both sticks left) opening the save screen from the pause: the game's own code, kept.

use engine::Services;
use engine::controller::Buttons;

use crate::{PlayState, World, screens, sound, states, text};
use super::SESSION_MENU;

/// The sound requests holding the sound for the pause, and letting it go.
const HOLD_SOUND: i32 = 3;
const RELEASE_SOUND: i32 = 4;
/// The blink's bit of the raw time (a second on, a second off).
const BLINK_BIT: i32 = 11;
/// "PAUSED" as the game's bytes, and where it is drawn.
const PAUSED: &[u8] = b"\x07PAUSED";
const PAUSED_X: i32 = 125;
const PAUSED_Y: i32 = 104;
/// The controls' pause action.
const PAUSE: usize = 10;

/// The testers' buttons held together; L3 newly pressed among them opens the save screen.
const DEBUG_SAVE: Buttons = Buttons(
    Buttons::L3.0
        | Buttons::LEFT.0
        | Buttons::L2.0
        | Buttons::L1.0
        | Buttons::LEFT_STICK_LEFT.0
        | Buttons::RIGHT_STICK_LEFT.0
        | Buttons::MOVE_LEFT.0,
);

/// A frame of the pause: the blink, the text, the play time, the sound held on the first frame; the pause button
/// lets the sound go and goes back to gameplay.
pub(super) fn run(w: &mut World, s: &mut Services<'_>) {
    let raw = w.clock.delta_time_raw;
    w.play.pause_blink = w.play.pause_blink.wrapping_add(raw);
    if w.play.pause_blink >> BLINK_BIT & 1 == 0 {
        text::keep_font(w, s);
        text::set_string_position(w, PAUSED_X, PAUSED_Y);
        text::draw_text(w, s.canvas, PAUSED);
    }
    w.save.count_play_time(raw);
    if w.states.play_steps[0] == 0 {
        sound::request(w, s, HOLD_SOUND);
        states::next_play_step(w);
        screens::pause_open(w);
    }
    let (held, pressed) = w.input.pads.first().map_or((Buttons::NONE, Buttons::NONE), |p| (p.held, p.pressed));
    if held == DEBUG_SAVE && pressed.any(Buttons::L3) {
        w.play.pause_blink = 0;
        sound::request(w, s, RELEASE_SOUND);
        w.play.event_parameter = 0;
        states::set_play_state(w, PlayState::SaveMenu);
        return;
    }
    if pressed.any(w.options.controls[PAUSE]) {
        resume(w, s);
        return;
    }
    match screens::pause_rows(w, s) {
        screens::PauseAction::None => {}
        screens::PauseAction::Resume => resume(w, s),
        // The game's own Options, on that screen: the pause's sound let go as for any menu from play, the menu's switch
        // set as the options button from play sets it.
        screens::PauseAction::Open(row) => {
            w.play.pause_blink = 0;
            sound::request(w, s, RELEASE_SOUND);
            screens::pause_trip(w, row);
            w.play.session_flags |= SESSION_MENU;
            states::set_play_state(w, PlayState::OptionsMenu);
        }
        // Back to the title as the game's own reset does it.
        screens::PauseAction::ToTitle => w.states.title_asked = true,
    }
}

/// The pause ends: the sound let go, back to gameplay.
fn resume(w: &mut World, s: &mut Services<'_>) {
    w.play.pause_blink = 0;
    sound::request(w, s, RELEASE_SOUND);
    states::set_play_state(w, PlayState::Gameplay);
}

#[cfg(test)]
mod tests {
    use engine::controller::PadFrame;

    use super::super::play_states::testing::{run_state, world};
    use super::*;

    fn press(w: &mut World, buttons: Buttons) {
        w.options.controls[PAUSE] = Buttons::START;
        crate::input::read(w, &[PadFrame::default()]);
        crate::input::read(w, &[PadFrame { buttons, ..PadFrame::default() }]);
    }

    /// The testers' buttons as a controller gives them: the button part, and both sticks pushed left.
    fn press_testers(w: &mut World) {
        let left = engine::controller::Stick { x: -1.0, y: 0.0 };
        let buttons = Buttons(Buttons::L3.0 | Buttons::LEFT.0 | Buttons::L2.0 | Buttons::L1.0);
        crate::input::read(w, &[PadFrame::default()]);
        crate::input::read(w, &[PadFrame { buttons, analog: true, left, right: left }]);
    }

    /// The first frame moves on to step 1 and counts the play time and the blink by the raw time; held, nothing else
    /// happens.
    #[test]
    fn the_pause_counts_and_blinks() {
        let mut w = world();
        w.clock.delta_time_raw = 136;
        w.states.play_state = PlayState::Paused;
        run_state(&mut w, PlayState::Paused);
        assert_eq!((w.states.play_steps[0], w.play.pause_blink, w.save.play_time), (1, 136, 136));
        run_state(&mut w, PlayState::Paused);
        assert_eq!((w.states.play_steps[0], w.play.pause_blink, w.save.play_time), (1, 272, 272));
        assert_eq!(w.states.play_state, PlayState::Paused);
    }

    /// The pause button goes back to gameplay, the blink from 0.
    #[test]
    fn the_button_resumes() {
        let mut w = world();
        w.clock.delta_time_raw = 136;
        w.states.play_state = PlayState::Paused;
        w.play.pause_blink = 3000;
        press(&mut w, Buttons::START);
        run_state(&mut w, PlayState::Paused);
        assert_eq!((w.states.play_state, w.play.pause_blink), (PlayState::Gameplay, 0));
    }

    /// The testers' buttons with L3 newly pressed: the save screen with no place asked (no prompt).
    #[test]
    fn the_testers_save() {
        let mut w = world();
        w.play.event_parameter = 5;
        w.states.play_state = PlayState::Paused;
        press_testers(&mut w);
        run_state(&mut w, PlayState::Paused);
        assert_eq!((w.states.play_state, w.play.event_parameter), (PlayState::SaveMenu, 0));
    }

    /// A pause's frame with `buttons` pressed (after one with none), the menu's rows waited out between presses.
    fn frame(w: &mut World, buttons: Buttons) {
        w.options.controls[0] = Buttons::SOUTH;
        w.options.controls[1] = Buttons::EAST;
        w.options.controls[PAUSE] = Buttons::START;
        crate::input::read(w, &[PadFrame::default()]);
        crate::input::read(w, &[PadFrame { buttons, ..PadFrame::default() }]);
        run_state(w, PlayState::Paused);
        crate::input::read(w, &[PadFrame::default()]);
        for _ in 0..10 {
            if w.states.play_state == PlayState::Paused {
                run_state(w, PlayState::Paused);
            }
        }
    }

    /// The rows (the owner's menus): the cursor starts on Resume and goes round; Resume and a cancel button go back to
    /// gameplay; Brightness and Graphics open the game's Options on that screen, coming back on that row; Return
    /// to Title asks first (No chosen), and Yes asks for the game's warm reset.
    #[test]
    fn the_rows_choose() {
        let mut w = world();
        w.states.play_state = PlayState::Paused;
        run_state(&mut w, PlayState::Paused);
        assert_eq!(w.options_screen.pause.row, 0, "the cursor starts on Resume");
        frame(&mut w, Buttons::UP);
        assert_eq!(w.options_screen.pause.row, 3, "up from Resume wraps to Return to Title");
        frame(&mut w, Buttons::DOWN);
        frame(&mut w, Buttons::DOWN);
        assert_eq!(w.options_screen.pause.row, 1);
        frame(&mut w, Buttons::SOUTH);
        assert_eq!((w.states.play_state, w.options_screen.pause.trip), (PlayState::OptionsMenu, Some(1)), "Brightness");
        assert_ne!(w.play.session_flags & SESSION_MENU, 0);
        // Back from the Options: the pause opens on the row that went.
        w.options_screen.pause.trip = None;
        w.options_screen.pause.returning = Some(2);
        states::set_play_state(&mut w, PlayState::Paused);
        run_state(&mut w, PlayState::Paused);
        assert_eq!(w.options_screen.pause.row, 2, "back on Graphics");
        frame(&mut w, Buttons::DOWN);
        frame(&mut w, Buttons::SOUTH);
        assert_eq!(w.states.play_state, PlayState::Paused, "Return to Title asks");
        frame(&mut w, Buttons::EAST);
        frame(&mut w, Buttons::SOUTH);
        frame(&mut w, Buttons::SOUTH);
        assert!(!w.states.title_asked, "No is chosen first");
        frame(&mut w, Buttons::SOUTH);
        frame(&mut w, Buttons::RIGHT);
        frame(&mut w, Buttons::SOUTH);
        assert!(w.states.title_asked, "Yes");
        w.states.title_asked = false;
        w.options_screen.pause.row = 3;
        frame(&mut w, Buttons::EAST);
        assert_eq!(w.states.play_state, PlayState::Gameplay, "cancel resumes");
    }
}
