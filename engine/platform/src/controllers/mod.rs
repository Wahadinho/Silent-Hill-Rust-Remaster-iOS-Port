// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The controllers on this computer, read once a screen callback just before the due game frames run, as one
//! `PadFrame` each, the player's first; and the game's motors sent back to the player's controller as rumble.
//!
//! The parts:
//! - **What a controller says** (`Snapshot`): plain data, the way the Mac's Game Controller framework names a gamepad's
//!   inputs (a direction pad, four face buttons by where they sit, two shoulders, two triggers 0 to 1, two sticks -1 to
//!   1 with up positive, the sticks pushed in, menu, options and home, and a DualSense's touch pad pressed). `Reader` turns each into a `PadFrame` in the
//!   game's own button word: the triggers held by `TriggerFeel` (each controller keeps its own), the sticks turned so
//!   down is positive (the game's convention), nothing else changed. The game's own rules (dead zone, repeats, merged
//!   directions) stay in the game.
//! - **Which controller is which** (`Slots`): the connected controllers in the order they came, the player's first. A
//!   controller that goes keeps the others' order; one that comes goes to the end. No count of ports.
//! - **The keyboard** (`Keyboard`, `keyboard::KEY_MAP`): the fallback. With no controller connected it is the player's
//!   controller; with one, its keys add to the player's (`combine`).
//! - **Rumble** (`Motors`, `RumbleTuning`): the game's small motor (on or off) and large one (0-255) after its steps,
//!   turned into two strengths 0 to 1 by the owner's tuning, for the player's controller's haptics.
//! - **The controller feel** (`feel`, `cable`): the owner's tuning of each vibration, R2 and the sounds on the
//!   controller, played on a DualSense (its report, its sound channels on the cable, its haptics report on Bluetooth).
//! - **The Mac** (`mac::GameControllers`): the framework read at each call, connect and disconnect followed, Core
//!   Haptics on its own thread so the loop never waits. Built here, run only by the app's window.
//!
//! Each reading keeps the time of its controller's last event from the framework (`Reading::event_at`) and when it
//! was read (`Reading::read_at`), both on the Mac's media clock in seconds, for the controller-to-screen measuring
//! (Part 4).
//!
//! Fixed numbers here, who decided them:
//! - A trigger held from 75% of its pull, let go at 65%: the feel the owner plays (Version 1), `TriggerFeel::OWNER`.
//! - Sticks from -1 to 1, down and right positive: ours (`engine::controller::Stick`). Values past the ends (a
//!   controller's own overshoot) are held at the ends, so a stick never reads more than full.
//! - The rumble tuning big 4.0, small 10, thump 40: the owner's (Version 1, 2026-10-12), `RumbleTuning::OWNER`. The two
//!   motors' bytes then read as strengths over 255, the most a motor took. Checked by the owner's hand.
//! - The keyboard's keys: Version 1's map, so the owner's hands already know it.
//! - Read once a screen callback: the engine's loop (Version 1 polled every 4 ms on the window thread; removed).

#[cfg(target_os = "macos")]
pub mod cable;
pub mod dualsense;
pub mod feel;
pub mod keyboard;
pub mod rumble;
#[cfg(target_os = "ios")]
pub mod touch;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod mac;

use engine::controller::{Buttons, PadFrame, Stick, TriggerFeel};

pub use keyboard::{KeyChange, Keyboard};
pub use rumble::{Motors, RumbleTuning, Strengths};
/// The keys as the window names them (where they sit on the keyboard), for the app's own keys (F1, Esc).
pub use winit::keyboard::KeyCode;

/// One controller's inputs at a reading, as the framework names them. Sticks: x right positive, y **up** positive (the
/// framework's convention; `Reader` turns y over for the game).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The direction pad.
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// The four face buttons, by where they sit.
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub north: bool,
    /// The bumpers (L1, R1).
    pub left_shoulder: bool,
    pub right_shoulder: bool,
    /// The triggers' pulls, 0 (let go) to 1 (full).
    pub left_trigger: f32,
    pub right_trigger: f32,
    /// The sticks pushed in (L3, R3).
    pub left_thumb: bool,
    pub right_thumb: bool,
    /// The menu button (START), the options button (SELECT), the home button (HOME, ours; the game never reads it).
    pub menu: bool,
    pub options: bool,
    pub home: bool,
    /// The touch pad pressed (TOUCH_PAD, ours; a DualSense's, the framework's `touchpadButton`).
    pub touchpad: bool,
    /// The sticks, each [x, y] with y up positive.
    pub left_stick: [f32; 2],
    pub right_stick: [f32; 2],
}

/// One controller's reading: its frame for the game, the framework's time of its last event and when it was read (the
/// Mac's media clock, seconds; none when the source gives no time).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub frame: PadFrame,
    pub event_at: Option<f64>,
    pub read_at: f64,
}

/// Turns one controller's snapshots into `PadFrame`s: it keeps whether each trigger was held at the reading before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reader {
    pub feel: TriggerFeel,
    /// L2 and R2 held at the last reading.
    held: [bool; 2],
}

impl Reader {
    pub fn new(feel: TriggerFeel) -> Reader {
        Reader { feel, held: [false; 2] }
    }

    /// The game's frame for `s`.
    pub fn frame(&mut self, s: &Snapshot) -> PadFrame {
        self.held = [self.feel.held(s.left_trigger, self.held[0]), self.feel.held(s.right_trigger, self.held[1])];
        let mut buttons = Buttons::NONE;
        for (down, button) in [
            (s.options, Buttons::SELECT),
            (s.left_thumb, Buttons::L3),
            (s.right_thumb, Buttons::R3),
            (s.menu, Buttons::START),
            (s.up, Buttons::UP),
            (s.right, Buttons::RIGHT),
            (s.down, Buttons::DOWN),
            (s.left, Buttons::LEFT),
            (self.held[0], Buttons::L2),
            (self.held[1], Buttons::R2),
            (s.left_shoulder, Buttons::L1),
            (s.right_shoulder, Buttons::R1),
            (s.north, Buttons::NORTH),
            (s.east, Buttons::EAST),
            (s.south, Buttons::SOUTH),
            (s.west, Buttons::WEST),
            (s.home, Buttons::HOME),
            (s.touchpad, Buttons::TOUCH_PAD),
        ] {
            if down {
                buttons |= button;
            }
        }
        PadFrame { buttons, analog: true, left: stick(s.left_stick), right: stick(s.right_stick) }
    }
}

/// A framework stick ([x, y], y up) as the game's (y down), each held within -1 ..= 1.
fn stick([x, y]: [f32; 2]) -> Stick {
    let held = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
    Stick { x: held(x), y: held(-y) }
}

/// The connected controllers in the order they came, the player's first, each with its own `T` (its reader and the
/// framework's handle). `K` tells controllers apart.
#[derive(Debug)]
pub struct Slots<K, T> {
    slots: Vec<(K, T)>,
}

impl<K, T> Default for Slots<K, T> {
    fn default() -> Slots<K, T> {
        Slots { slots: Vec::new() }
    }
}

impl<K: PartialEq + Copy, T> Slots<K, T> {
    /// The controllers connected now are `present` (any order): those gone are dropped with the others' order kept,
    /// new ones are made by `make` and go to the end in `present`'s order.
    pub fn follow(&mut self, present: &[K], mut make: impl FnMut(K) -> T) {
        self.slots.retain(|(k, _)| present.contains(k));
        for &k in present {
            if !self.slots.iter().any(|(s, _)| *s == k) {
                self.slots.push((k, make(k)));
            }
        }
    }

    /// The controllers, the player's first.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut T)> {
        self.slots.iter_mut().map(|(k, t)| (*k, t))
    }

    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.slots.iter().map(|(k, _)| *k)
    }

    /// The player's controller.
    pub fn first(&self) -> Option<(K, &T)> {
        self.slots.first().map(|(k, t)| (*k, t))
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// The frames handed to the game: every controller's, the player's first, with the keyboard's keys added to the
/// player's; with no controller, the keyboard alone as the player's. `pads` and `readings` come cleared.
pub fn combine(controllers: &[Reading], keyboard: &Reading, pads: &mut Vec<PadFrame>, readings: &mut Vec<Reading>) {
    match controllers.split_first() {
        None => readings.push(*keyboard),
        Some((first, rest)) => {
            let mut player = *first;
            if !keyboard.frame.buttons.is_empty() {
                player.frame.buttons |= keyboard.frame.buttons;
                player.event_at = latest(player.event_at, keyboard.event_at);
            }
            readings.push(player);
            readings.extend_from_slice(rest);
        }
    }
    pads.extend(readings.iter().map(|r| r.frame));
}

/// The later of two times (either may be missing).
fn latest(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One input set on a snapshot.
    type Set = fn(&mut Snapshot);

    /// Every input lands on its own button of the game's word, and nothing else.
    #[test]
    fn each_input_its_button() {
        let cases: [(Set, Buttons); 18] = [
            (|s| s.options = true, Buttons::SELECT),
            (|s| s.left_thumb = true, Buttons::L3),
            (|s| s.right_thumb = true, Buttons::R3),
            (|s| s.menu = true, Buttons::START),
            (|s| s.up = true, Buttons::UP),
            (|s| s.right = true, Buttons::RIGHT),
            (|s| s.down = true, Buttons::DOWN),
            (|s| s.left = true, Buttons::LEFT),
            (|s| s.left_trigger = 1.0, Buttons::L2),
            (|s| s.right_trigger = 1.0, Buttons::R2),
            (|s| s.left_shoulder = true, Buttons::L1),
            (|s| s.right_shoulder = true, Buttons::R1),
            (|s| s.north = true, Buttons::NORTH),
            (|s| s.east = true, Buttons::EAST),
            (|s| s.south = true, Buttons::SOUTH),
            (|s| s.west = true, Buttons::WEST),
            (|s| s.home = true, Buttons::HOME),
            (|s| s.touchpad = true, Buttons::TOUCH_PAD),
        ];
        for (set, button) in cases {
            let mut s = Snapshot::default();
            set(&mut s);
            let f = Reader::default().frame(&s);
            assert_eq!(f.buttons, button);
            assert!(f.analog);
        }
        // All at once: the 16 buttons fill the game's low half, HOME and the touch pad above.
        let all = Snapshot {
            up: true,
            down: true,
            left: true,
            right: true,
            south: true,
            east: true,
            west: true,
            north: true,
            left_shoulder: true,
            right_shoulder: true,
            left_trigger: 1.0,
            right_trigger: 1.0,
            left_thumb: true,
            right_thumb: true,
            menu: true,
            options: true,
            home: true,
            touchpad: true,
            ..Snapshot::default()
        };
        assert_eq!(Reader::default().frame(&all).buttons, Buttons(0xFFFF) | Buttons::HOME | Buttons::TOUCH_PAD);
        // Nothing down: nothing held, sticks in the middle, still read as sticks.
        let none = Reader::default().frame(&Snapshot::default());
        assert_eq!(none, PadFrame { buttons: Buttons::NONE, analog: true, ..PadFrame::default() });
    }

    /// The game's controls tables read our frames unchanged: enter is the bottom face button or START.
    #[test]
    fn the_games_enter_and_cancel() {
        let s = Snapshot { south: true, menu: true, ..Snapshot::default() };
        assert_eq!(Reader::default().frame(&s).buttons, Buttons(16392));
        let s = Snapshot { west: true, east: true, north: true, ..Snapshot::default() };
        assert_eq!(Reader::default().frame(&s).buttons, Buttons(45056));
    }

    /// Each trigger by the owner's feel, each with its own memory: held from 75%, let go at 65% and under.
    #[test]
    fn triggers_by_the_feel() {
        let mut r = Reader::new(TriggerFeel::OWNER);
        let mut seen = Vec::new();
        for (l, rt) in [(0.0, 0.0), (0.74, 0.8), (0.75, 0.7), (0.7, 0.66), (0.66, 0.65), (0.65, 0.7), (1.0, 0.76)] {
            let b = r.frame(&Snapshot { left_trigger: l, right_trigger: rt, ..Snapshot::default() }).buttons;
            seen.push((b.contains(Buttons::L2), b.contains(Buttons::R2)));
        }
        assert_eq!(
            seen,
            [(false, false), (false, true), (true, true), (true, true), (true, false), (false, false), (true, true)]
        );
        // Another feel is taken as given.
        let mut r = Reader::new(TriggerFeel { press: 0.5, release: 0.1 });
        assert!(r.frame(&Snapshot { left_trigger: 0.5, ..Snapshot::default() }).buttons.contains(Buttons::L2));
        assert!(r.frame(&Snapshot { left_trigger: 0.2, ..Snapshot::default() }).buttons.contains(Buttons::L2));
        assert!(!r.frame(&Snapshot { left_trigger: 0.1, ..Snapshot::default() }).buttons.contains(Buttons::L2));
    }

    /// The game reads y positive down: the framework's up (positive) arrives negative; x unchanged; ends held.
    #[test]
    fn sticks_as_the_game_reads_them() {
        let s = Snapshot { left_stick: [0.25, 1.0], right_stick: [-0.5, -0.75], ..Snapshot::default() };
        let f = Reader::default().frame(&s);
        assert_eq!(f.left, Stick { x: 0.25, y: -1.0 });
        assert_eq!(f.right, Stick { x: -0.5, y: 0.75 });
        // Pushed up past the game's half-travel edge reads as up for the game (y < -0.5).
        let up = Reader::default().frame(&Snapshot { left_stick: [0.0, 0.51], ..Snapshot::default() });
        assert!(up.left.y < -0.5);
        // The sticks never set buttons themselves: the game works out their directions.
        assert!(up.buttons.is_empty());
        // Overshoot held at the ends; a value that is no number reads as the middle.
        let over = Reader::default().frame(&Snapshot { left_stick: [1.2, -1.1], right_stick: [f32::NAN, 0.0], ..Snapshot::default() });
        assert_eq!(over.left, Stick { x: 1.0, y: 1.0 });
        assert_eq!(over.right.x, 0.0);
        // The edge values the game's rule is checked at pass through unchanged.
        for v in [0.49f32, 0.5, 0.502, 0.51] {
            let f = Reader::default().frame(&Snapshot { left_stick: [v, -v], ..Snapshot::default() });
            assert_eq!(f.left, Stick { x: v, y: v });
        }
    }

    /// Controllers in the order they came; one going keeps the others' order; a new one goes to the end.
    #[test]
    fn slots_keep_the_order() {
        let mut s: Slots<u32, u32> = Slots::default();
        let mut made = 0;
        let mut make = |k: u32| {
            made += 1;
            k * 10
        };
        s.follow(&[7, 3], &mut make);
        assert_eq!(s.keys().collect::<Vec<_>>(), [7, 3]);
        s.follow(&[3, 7, 9], &mut make);
        assert_eq!(s.keys().collect::<Vec<_>>(), [7, 3, 9]);
        // The player's controller goes: the next in line is the player's.
        s.follow(&[9, 3], &mut make);
        assert_eq!(s.keys().collect::<Vec<_>>(), [3, 9]);
        assert_eq!(s.first(), Some((3, &30)));
        // It comes back: at the end.
        s.follow(&[7, 9, 3], &mut make);
        assert_eq!(s.keys().collect::<Vec<_>>(), [3, 9, 7]);
        s.follow(&[], &mut make);
        assert_eq!(made, 4);
        assert!(s.is_empty());
        assert!(s.first().is_none());
    }

    fn reading(buttons: Buttons, event_at: Option<f64>) -> Reading {
        Reading { frame: PadFrame { buttons, analog: true, ..PadFrame::default() }, event_at, read_at: 5.0 }
    }

    /// The slice handed to the game: every controller, the player's first, the keyboard's keys added to the player's.
    #[test]
    fn the_slice_of_pads() {
        let kb_none = Reading { frame: PadFrame::default(), event_at: None, read_at: 5.0 };
        let kb_start = Reading { frame: PadFrame { buttons: Buttons::START, ..PadFrame::default() }, event_at: Some(4.5), read_at: 5.0 };
        let (mut pads, mut readings) = (Vec::new(), Vec::new());

        // No controller: the keyboard is the player's, even with nothing down.
        combine(&[], &kb_none, &mut pads, &mut readings);
        assert_eq!(pads, [PadFrame::default()]);
        assert_eq!(readings, [kb_none]);

        // Three controllers, the keyboard's START added to the first only, its later event time kept.
        let c = [reading(Buttons::SOUTH, Some(4.0)), reading(Buttons::EAST, Some(4.9)), reading(Buttons::NONE, None)];
        pads.clear();
        readings.clear();
        combine(&c, &kb_start, &mut pads, &mut readings);
        assert_eq!(pads.len(), 3);
        assert_eq!(pads[0].buttons, Buttons::SOUTH | Buttons::START);
        assert_eq!(pads[1].buttons, Buttons::EAST);
        assert_eq!(pads[2].buttons, Buttons::NONE);
        assert!(pads.iter().all(|p| p.analog));
        assert_eq!(readings[0].event_at, Some(4.5));
        assert_eq!(readings[1].event_at, Some(4.9));

        // The keyboard with nothing down leaves the controllers' frames and times as they are.
        pads.clear();
        readings.clear();
        combine(&c, &kb_none, &mut pads, &mut readings);
        assert_eq!(readings, c);
    }
}
