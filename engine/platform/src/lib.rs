// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The engine's loop and the computer it runs on.
//!
//! The engine owns the loop. Each time the screen asks for a picture, in this order:
//! 1. **Wait for the screen.** The screen's own clock calls back (on the Mac a `CAMetalDisplayLink`; without one, a
//!    steady beat from the Mac's clock, `Beat`) with the time it came and the time its picture will be shown.
//! 2. **Read the controllers**, once, just before the game's frames run (`Controllers`; on the Mac
//!    `controllers::mac::GameControllers`: every controller and the keyboard, and the game's motors back as rumble).
//! 3. **Run every game frame that is due** by the time the picture is shown, one at a time, the game's step once for
//!    each (`Game`). The game frames come from the engine's `FrameClock` (59.8173 a second), never from the screen:
//!    the screen's times only say how far along the clock is. The game's own rules decide what each step does with its
//!    frame (30 ticks a second in play, 60 in menus). A step that drew hands over what exists (`scene::Frames`).
//! 4. **Draw** the last two steps blended at the time the picture will be shown, with cuts snapped (`Draw`).
//! 5. **Show**: the drawing presents on the screen's next refresh; one frame of delay where possible.
//!
//! `Runner` is that loop as plain logic, fed the screen's times, so it tests headless and gives the same answer every
//! run. `Counters` is what the measuring (Part 4) reads. The Mac's screen clock and window are in `mac` (built, run
//! only by the app, which asks before opening a window).
//!
//! Fixed numbers here, who decided them:
//! - The game frame and the most frames caught up: `engine::pace` (Version 1's pace and its rule after a stall). The
//!   loop takes any `FrameClock`, so the measuring (Part 4) can try a different catch-up.
//! - The blend's length: the time between the last two steps that drew, on the game's own clock (the game decides it:
//!   two game frames in play, one in menus, three in a fade). Never a screen-rate value.
//! - The screen's rate: never a constant; the screen's clock says it each callback. The fallback beat takes the
//!   screen's rate from the system, 60 a second only when the system tells none.
//! - One frame of delay (the display link's latency 1): ours, the least the Mac offers; 2 only if measured frames are
//!   missed.

mod asks;
pub mod controllers;
mod counters;
mod runner;
mod timer;

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "ios")]
pub mod ios;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg(target_os = "macos")]
pub mod panel;

pub use asks::WindowAsks;
pub use counters::{Counters, Spread};
pub use runner::{Callback, Controllers, Draw, Game, GameFrame, NoControllers, Picture, Runner, Shown, Stepped};
pub use timer::Beat;
