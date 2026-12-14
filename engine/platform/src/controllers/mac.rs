// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The Mac's controllers through Apple's Game Controller framework (any controller it takes: over a cable or
//! Bluetooth), the keyboard through the window, and rumble through each controller's haptics (Core Haptics).
//!
//! At each call, on the main thread just before the due game frames: the framework's connected controllers are
//! followed (a controller that came goes to the end, one that went is dropped, `Slots`), each extended gamepad is
//! captured (`capture`, the framework's own copy of every input at one instant) and read into a `Snapshot`, then a
//! `PadFrame`. The keyboard's keys are added (`combine`). Every reading keeps the framework's time of the controller's
//! last event (`lastEventTimestamp`) and the time it was read (`CACurrentMediaTime`).
//!
//! Rumble: the app hands the game's motors and the controller feel after each step (`hand`); the next call turns the
//! motors into strengths by the owner's tuning and hands them, with the feel, to a thread of their own, which plays
//! them on the player's controller: a DualSense through its own output report (`dualsense`, as Version 1 and Version 2
//! do; Core Haptics cannot rumble one on macOS 26.6.2), with the feel when there is one (`feel`: each vibration as the
//! owner tuned it, its light bar, R2, the grips on the cable's sound channels (`cable`) or Bluetooth's haptics
//! reports), a pass every 8 ms while it plays; any other controller through Core Haptics, the plain motors. The loop never waits for the controller: a hand-over is a message, and only a change is sent. A
//! controller with two handles plays the large motor in the left and the small one in the right (Version 1's
//! choice); one with a single place plays the stronger. Each motor is one long, steady haptic whose strength follows
//! the game's (the event's intensity 1, the player's intensity control the strength), started when the motor starts
//! and stopped when it stops; a haptic lasts at most 30 seconds, so a motor running longer is started again every
//! 25 seconds.
//!
//! The controller is the game's only while the app is in front (`front`, told by the window; the owner, Nov 21: the
//! vibration felt doubled in SH Studio with the game running behind it). macOS gives the game the controller's presses
//! only then; its rumble follows the same rule. When another app comes to the front the controller is let go at once:
//! the motors stilled, the feel's light and R2 given back, the DualSense's report and its sound device closed (a
//! controller through Core Haptics: its haptics stopped and let go); from then on nothing is made or sent, whatever the
//! game still hands over. Back in front, the next call takes the player's controller as a newly connected one.
//!
//! Rumble never ends the game. Every Core Haptics call that can fail is given a place for its error (Core Haptics
//! raises an Objective-C exception instead when it has none, and Rust cannot unwind one: the app would abort), and the
//! rumble thread's calls run inside `guarded`, which catches any exception that still comes. An engine the system
//! stops or resets (its stopped and reset handlers, as Apple documents them) is started again with new players at the
//! next strength. Any call that fails drops the haptics, logs once, and the game goes on without rumble; the rumble
//! thread then asks the main thread for the controller's haptics anew (`Recovery`: after 1 second, then twice as long
//! after each failure, at most 64 seconds) until they play again.
//!
//! The framework's calls are made by message to its classes (no binding crate for it is at hand); each is one line,
//! named as Apple's headers name it. Never called by a test except to list the connected controllers, with rumble off.
//!
//! Fixed numbers here, who decided them:
//! - Each haptic's sharpness, 0.3 for the large motor and 1.0 for the small: ours, after the motors they stand for
//!   (a slow heavy one, a fast light one). Checked by the owner's hand.
//! - A haptic 30 seconds long, started again after 25: Core Haptics' longest steady event, with room to spare.
//! - The rumble thread looks for its end each second, and the app's exit waits for it at most half a second: ours.
//! - The waits before haptics that failed are made again, 1 to 64 seconds: ours (soon enough to come back, rare
//!   enough not to keep breaking a connection the system refuses).

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use block2::RcBlock;

use engine::controller::{PadFrame, TriggerFeel};
use engine::controller_sound::Feed;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_quartz_core::CACurrentMediaTime;

#[cfg(target_os = "macos")]
use super::cable::Cable;
#[cfg(target_os = "macos")]
use super::dualsense::{Reports, motor_bytes};
use super::feel::{Hand, Moment, Pass, Sound, Wireless};
use super::{KeyChange, Keyboard, Motors, Reader, Reading, RumbleTuning, Slots, Snapshot, Strengths, combine};
use crate::runner::Controllers;

#[link(name = "GameController", kind = "framework")]
unsafe extern "C" {
    static GCHapticsLocalityDefault: &'static NSString;
    static GCHapticsLocalityLeftHandle: &'static NSString;
    static GCHapticsLocalityRightHandle: &'static NSString;
}

#[link(name = "CoreHaptics", kind = "framework")]
unsafe extern "C" {
    static CHHapticEventTypeHapticContinuous: &'static NSString;
    static CHHapticEventParameterIDHapticIntensity: &'static NSString;
    static CHHapticEventParameterIDHapticSharpness: &'static NSString;
    static CHHapticDynamicParameterIDHapticIntensityControl: &'static NSString;
}

/// Each haptic's length, and when a motor still running starts a new one.
const HAPTIC_LENGTH: f64 = 30.0;
const RENEW_AFTER: Duration = Duration::from_secs(25);
/// How often the rumble thread looks for its end, and how long the app's exit waits for it.
const RUMBLE_LOOK: Duration = Duration::from_secs(1);
const RUMBLE_END_WAIT: Duration = Duration::from_millis(500);
/// The wait before failed haptics are made again: the first, and the longest.
const REMAKE_FIRST: Duration = Duration::from_secs(1);
const REMAKE_LONGEST: Duration = Duration::from_secs(64);

/// One connected controller: the framework's object and its reader.
struct Pad {
    controller: Retained<AnyObject>,
    reader: Reader,
}

/// The Mac's controllers and keyboard, and rumble to the player's controller.
pub struct GameControllers {
    feel: TriggerFeel,
    slots: Slots<usize, Pad>,
    keyboard: Keyboard,
    hand: Rc<RefCell<Hand>>,
    rumble: Option<Rumble>,
    /// The app is in front (`front`; in front until the window says otherwise): only then is the controller rumbled.
    in_front: bool,
    /// The framework's controllers at this call (kept to spare a new list each call).
    present: Vec<(usize, Retained<AnyObject>)>,
    keys: Vec<usize>,
    controllers: Vec<Reading>,
    readings: Vec<Reading>,
}

impl GameControllers {
    /// The controllers read with `feel`; rumble by `tuning` (none: no rumble, no haptics touched); `sound`: the game's
    /// sound for the controller (its speaker and grips, with the feel).
    pub fn new(feel: TriggerFeel, tuning: Option<RumbleTuning>, sound: Arc<Feed>) -> GameControllers {
        GameControllers {
            feel,
            slots: Slots::default(),
            keyboard: Keyboard::default(),
            hand: Rc::new(RefCell::new(Hand::default())),
            rumble: tuning.map(|tuning| Rumble { tuning, sound, player: None, sent: None, thread: None }),
            in_front: true,
            present: Vec::new(),
            keys: Vec::new(),
            controllers: Vec::new(),
            readings: Vec::new(),
        }
    }

    /// Where the app puts the game's motors and the feel after each step; the next call plays them.
    pub fn hand(&self) -> Rc<RefCell<Hand>> {
        self.hand.clone()
    }

    /// The last call's readings, one per frame handed to the game, in the same order (Part 4's measuring).
    pub fn readings(&self) -> &[Reading] {
        &self.readings
    }

    /// Controllers connected at the last call (the keyboard not counted).
    pub fn connected(&self) -> usize {
        self.slots.len()
    }

    /// The framework's extended gamepads, connected now.
    fn list(&mut self) {
        self.present.clear();
        // SAFETY: the framework's class list and its plain getters; each object checked for an extended gamepad.
        unsafe {
            let all: Option<Retained<AnyObject>> = msg_send![class!(GCController), controllers];
            let Some(all) = all else { return };
            let n: usize = msg_send![&*all, count];
            for i in 0..n {
                let c: Retained<AnyObject> = msg_send![&*all, objectAtIndex: i];
                let pad: Option<Retained<AnyObject>> = msg_send![&*c, extendedGamepad];
                if pad.is_some() {
                    self.present.push((Retained::as_ptr(&c) as usize, c));
                }
            }
        }
    }

    /// The game's motors to the player's controller, when they or the player's controller changed. With another app in
    /// front nothing goes to the controller: what the game hands over is taken and left (its tuning kept for later).
    fn rumble(&mut self) {
        let Some(r) = &mut self.rumble else { return };
        if !self.in_front {
            let mut hand = self.hand.borrow_mut();
            if let Some(tuning) = hand.tuning.take() {
                r.tuning = tuning;
            }
            return;
        }
        let player = self.slots.first().map(|(k, pad)| (k, pad.controller.clone()));
        let key = player.as_ref().map(|(k, _)| *k);
        // The rumble thread asked for the haptics anew (the last ones failed): made again as for a new controller.
        if r.thread.as_ref().is_some_and(|t| t.asks.try_iter().count() > 0) {
            r.player = None;
        }
        if key != r.player {
            r.player = key;
            r.sent = None;
            let sound = r.sound.clone();
            let out = player.and_then(|(_, c)| {
                // SAFETY: a connected controller, on the main thread.
                guarded(|| Ok(unsafe { Out::of(&c, sound) })).unwrap_or_else(|fault| {
                    eprintln!("[rumble] the controller's rumble could not be set up ({fault}): no rumble");
                    None
                })
            });
            r.send(ToRumble::Player(out));
        }
        let mut hand = self.hand.borrow_mut();
        if let Some(tuning) = hand.tuning.take() {
            r.tuning = tuning;
        }
        let want = match r.player {
            Some(_) => Want { motors: hand.motors, strengths: r.tuning.strengths(hand.motors), feel: hand.feel, tuning: r.tuning },
            None => Want::still(r.tuning),
        };
        drop(hand);
        if r.sent != Some(want) {
            r.sent = Some(want);
            r.send(ToRumble::Play(want));
        }
    }
}

impl Controllers for GameControllers {
    fn read(&mut self, pads: &mut Vec<PadFrame>) {
        autoreleasepool(|_| {
            let read_at = CACurrentMediaTime();
            self.list();
            self.keys.clear();
            self.keys.extend(self.present.iter().map(|(k, _)| *k));
            let (present, feel) = (&self.present, self.feel);
            self.slots.follow(&self.keys, |k| {
                let controller = present.iter().find(|(p, _)| *p == k).map(|(_, c)| c.clone()).expect("listed");
                Pad { controller, reader: Reader::new(feel) }
            });
            self.controllers.clear();
            for (_, pad) in self.slots.iter_mut() {
                // SAFETY: a connected controller's inputs, read on the main thread.
                if let Some((snapshot, event_at)) = unsafe { snapshot(&pad.controller) } {
                    self.controllers.push(Reading { frame: pad.reader.frame(&snapshot), event_at, read_at });
                }
            }
            let keyboard = Reading { frame: self.keyboard.frame(), event_at: self.keyboard.changed_at(), read_at };
            self.readings.clear();
            combine(&self.controllers, &keyboard, pads, &mut self.readings);
            self.rumble();
        });
    }

    fn key(&mut self, change: KeyChange) {
        self.keyboard.change(change, CACurrentMediaTime());
    }

    /// Another app in front: the controller let go at once (the loop may not call again while the window is hidden).
    /// Back in front: the next call takes it as a newly connected controller.
    fn front(&mut self, in_front: bool) {
        if in_front == self.in_front {
            return;
        }
        self.in_front = in_front;
        if let Some(r) = &mut self.rumble {
            r.player = None;
            r.sent = None;
            if !in_front {
                r.send(ToRumble::Player(None));
            }
        }
    }
}

impl Drop for GameControllers {
    fn drop(&mut self) {
        if let Some(r) = &mut self.rumble {
            r.end();
        }
    }
}

/// A controller's inputs at this instant, and the framework's time of its last event.
///
/// # Safety
/// `controller` is the framework's controller; main thread.
unsafe fn snapshot(controller: &AnyObject) -> Option<(Snapshot, Option<f64>)> {
    unsafe {
        let live: Option<Retained<AnyObject>> = msg_send![controller, extendedGamepad];
        let live = live?;
        let event_at: f64 = msg_send![&*live, lastEventTimestamp];
        let copy: Option<Retained<AnyObject>> = msg_send![controller, capture];
        let captured: Option<Retained<AnyObject>> = match copy {
            Some(c) => msg_send![&*c, extendedGamepad],
            None => None,
        };
        let pad = captured.unwrap_or(live);
        let p = &*pad;
        let dpad: Retained<AnyObject> = msg_send![p, dpad];
        let s = Snapshot {
            up: pressed(msg_send![&*dpad, up]),
            down: pressed(msg_send![&*dpad, down]),
            left: pressed(msg_send![&*dpad, left]),
            right: pressed(msg_send![&*dpad, right]),
            south: pressed(msg_send![p, buttonA]),
            east: pressed(msg_send![p, buttonB]),
            west: pressed(msg_send![p, buttonX]),
            north: pressed(msg_send![p, buttonY]),
            left_shoulder: pressed(msg_send![p, leftShoulder]),
            right_shoulder: pressed(msg_send![p, rightShoulder]),
            left_trigger: pull(msg_send![p, leftTrigger]),
            right_trigger: pull(msg_send![p, rightTrigger]),
            left_thumb: pressed(msg_send![p, leftThumbstickButton]),
            right_thumb: pressed(msg_send![p, rightThumbstickButton]),
            menu: pressed(msg_send![p, buttonMenu]),
            options: pressed(msg_send![p, buttonOptions]),
            home: pressed(msg_send![p, buttonHome]),
            // The touch pad's press: a DualSense's (and a DualShock 4's) own button, which other gamepads lack.
            touchpad: {
                let has: bool = msg_send![p, respondsToSelector: sel!(touchpadButton)];
                has && pressed(msg_send![p, touchpadButton])
            },
            left_stick: axes(msg_send![p, leftThumbstick]),
            right_stick: axes(msg_send![p, rightThumbstick]),
        };
        Some((s, (event_at > 0.0).then_some(event_at)))
    }
}

/// A button held (a button the controller lacks: not).
fn pressed(button: Option<Retained<AnyObject>>) -> bool {
    // SAFETY: a GCControllerButtonInput's getter.
    button.is_some_and(|b| unsafe { msg_send![&*b, isPressed] })
}

/// A button's pull, 0 to 1.
fn pull(button: Option<Retained<AnyObject>>) -> f32 {
    // SAFETY: a GCControllerButtonInput's getter.
    button.map_or(0.0, |b| unsafe { msg_send![&*b, value] })
}

/// A stick's [x, y], y up positive (the framework's).
fn axes(stick: Option<Retained<AnyObject>>) -> [f32; 2] {
    let Some(s) = stick else { return [0.0; 2] };
    // SAFETY: a GCControllerDirectionPad's axes and their values.
    unsafe {
        let x: Retained<AnyObject> = msg_send![&*s, xAxis];
        let y: Retained<AnyObject> = msg_send![&*s, yAxis];
        [msg_send![&*x, value], msg_send![&*y, value]]
    }
}

// --- Rumble ---

/// A framework object handed to the rumble thread.
struct Object(Retained<AnyObject>);

// SAFETY: a haptic engine is made on the main thread (its handlers set there) and handed over whole; from then on only
// the rumble thread uses it and the players it makes (Core Haptics' engines and players take calls from any thread).
unsafe impl Send for Object {}

/// What the rumble thread is told: what the player's controller rumbles through (none: no controller, or one that
/// cannot rumble), and what to play.
enum ToRumble {
    Player(Option<Out>),
    Play(Want),
}

/// What to play: the game's motors, their strengths by the owner's tuning, the feel (none: the motors as before).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Want {
    motors: Motors,
    strengths: Strengths,
    feel: Option<Moment>,
    tuning: RumbleTuning,
}

impl Want {
    fn still(tuning: RumbleTuning) -> Want {
        Want { motors: Motors::default(), strengths: Strengths::STILL, feel: None, tuning }
    }
}

struct Rumble {
    tuning: RumbleTuning,
    /// The game's sound for the controller.
    sound: Arc<Feed>,
    /// The controller the haptics were made for.
    player: Option<usize>,
    /// What was last sent.
    sent: Option<Want>,
    thread: Option<RumbleThread>,
}

struct RumbleThread {
    to: Sender<ToRumble>,
    ended: Receiver<()>,
    /// The rumble thread's asks for the player's haptics anew.
    asks: Receiver<()>,
}

impl Rumble {
    /// A message to the thread, started the first time there is something to rumble on.
    fn send(&mut self, m: ToRumble) {
        if self.thread.is_none() {
            if !matches!(m, ToRumble::Player(Some(_))) {
                return;
            }
            let (to, from) = mpsc::channel();
            let (end, ended) = mpsc::channel();
            let (ask, asks) = mpsc::channel();
            let started = std::thread::Builder::new().name("rumble".into()).spawn(move || {
                rumble_thread(from, ask);
                let _ = end.send(());
            });
            if started.is_err() {
                return;
            }
            self.thread = Some(RumbleThread { to, ended, asks });
        }
        if let Some(t) = &self.thread {
            let _ = t.to.send(m);
        }
    }

    /// The motors still and the thread ended (waited for at most `RUMBLE_END_WAIT`).
    fn end(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.to.send(ToRumble::Player(None));
            drop(t.to);
            let _ = t.ended.recv_timeout(RUMBLE_END_WAIT);
        }
    }
}

/// The rumble thread: plays the latest strengths on the player's controller until the controllers are dropped. A
/// rumble that fails is let go, and asked for anew (`ask`) when `Recovery` says.
fn rumble_thread(from: Receiver<ToRumble>, ask: Sender<()>) {
    let mut out: Option<Out> = None;
    let mut want = Want::still(RumbleTuning::OWNER);
    let mut recovery = Recovery::default();
    #[cfg(target_os = "macos")]
    let mut cable = CableSlot::default();
    let mut wait = RUMBLE_LOOK;
    loop {
        let first = match from.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Everything waiting is taken; only the latest want matters.
        for m in first.into_iter().chain(from.try_iter()) {
            match m {
                ToRumble::Player(h) => {
                    if let Some(old) = out.take() {
                        let_go(old);
                    }
                    #[cfg(target_os = "macos")]
                    #[cfg(target_os = "macos")]
                cable.close();
                    out = h;
                }
                ToRumble::Play(w) => want = w,
            }
        }
        let now = Instant::now();
        wait = RUMBLE_LOOK;
        let Some(h) = &mut out else {
            if recovery.due(now) {
                let _ = ask.send(());
            }
            continue;
        };
        #[cfg(target_os = "macos")]
        let res = autoreleasepool(|_| guarded(|| h.play(&want, now, &mut cable)));
        #[cfg(not(target_os = "macos"))]
        let res = autoreleasepool(|_| guarded(|| h.play(&want, now)));
        match res {
            Ok(next) => {
                wait = next;
                if want.strengths != Strengths::STILL && recovery.worked() {
                    eprintln!("[rumble] the controller's rumble plays again");
                }
            }
            Err(fault) => {
                if recovery.failed(now) {
                    eprintln!("[rumble] the controller's rumble failed ({fault}): the game goes on without rumble until it is set up again");
                }
                if let Some(old) = out.take() {
                    let_go(old);
                }
                #[cfg(target_os = "macos")]
                cable.close();
            }
        }
    }
    if let Some(h) = out {
        let_go(h);
    }
}

/// The DualSense's sound device on the cable, kept on the rumble thread while the feel plays there (looked for at
/// most every 2 seconds; one gone is let go and looked for again).
#[derive(Default)]
#[cfg(target_os = "macos")]
struct CableSlot {
    cable: Option<Cable>,
    look: Option<Instant>,
    said: bool,
}

#[cfg(target_os = "macos")]
impl CableSlot {
    fn keep(&mut self, sound: &Arc<Sound>, now: Instant) {
        if self.cable.as_ref().is_some_and(Cable::broken) {
            self.cable = None;
        }
        if self.cable.is_none() && self.look.is_none_or(|at| now >= at) {
            self.cable = Cable::open(sound);
            self.look = Some(now + Duration::from_secs(2));
            if self.cable.is_none() && !std::mem::replace(&mut self.said, true) {
                eprintln!("[feel] the DualSense's sound device didn't open: its speaker and the cable's grips are off");
            }
        }
    }

    fn close(&mut self) {
        self.cable = None;
        self.look = None;
    }

    fn open(&self) -> bool {
        self.cable.is_some()
    }

    fn grips(&self) -> bool {
        self.cable.as_ref().is_some_and(Cable::grips)
    }
}

/// A DualSense's rumble: its output report (opened on the rumble thread, at the first pass), the feel's pass, the
/// grips' sound shared with the cable's player, Bluetooth's haptics reports.
#[cfg(target_os = "macos")]
struct DualSense {
    reports: Option<Reports>,
    pass: Pass,
    sound: Arc<Sound>,
    wireless: Wireless,
}

#[cfg(target_os = "macos")]
impl DualSense {
    /// One pass: the feel when there is one (the report with its extras; the grips on the cable's sound device or in
    /// Bluetooth's reports), else the motors as before with what the feel set given back once. The time to the next
    /// pass.
    fn play(&mut self, want: &Want, now: Instant, cable: &mut CableSlot) -> Result<Duration, Fault> {
        if self.reports.is_none() {
            self.reports = Some(Reports::open()?);
        }
        let Some(r) = self.reports.as_mut() else { return Ok(RUMBLE_LOOK) };
        let bluetooth = r.bluetooth();
        let Some(m) = &want.feel else {
            cable.close();
            self.sound.no_player();
            r.send(motor_bytes(want.strengths), self.pass.give_back())?;
            return Ok(RUMBLE_LOOK);
        };
        if bluetooth {
            cable.close();
        } else {
            cable.keep(&self.sound, now);
        }
        let grips = bluetooth || cable.grips();
        if !grips {
            self.sound.no_player();
        }
        let out = self.pass.step(want.motors, m, &want.tuning, &self.sound, cable.open(), grips, now);
        r.send(out.motors, out.extras)?;
        let mut wait = out.wait;
        if bluetooth {
            for report in self.wireless.due(&self.sound, now) {
                r.haptics(&report)?;
            }
            if let Some(w) = self.wireless.wait(now) {
                wait = wait.min(w);
            }
        }
        Ok(wait)
    }

    fn stop(&mut self) {
        if let Some(r) = &mut self.reports {
            r.stop(self.pass.give_back());
        }
    }
}

/// The player's controller's rumble: a DualSense through its own output report (Core Haptics cannot rumble one on
/// macOS 26.6.2, docs/notes/rumble-crash.md), any other controller through its haptics. The report's device is opened
/// on the rumble thread, at the first strength.
enum Out {
    #[cfg(target_os = "macos")]
    DualSense(Box<DualSense>),
    Haptics(Haptics),
}

impl Out {
    /// What `controller` rumbles through (none: nothing).
    ///
    /// # Safety
    /// `controller` is the framework's controller; main thread.
    unsafe fn of(controller: &AnyObject, sound: Arc<Feed>) -> Option<Out> {
        // SAFETY: the controller's gamepad and NSObject's class test.
        let dualsense = unsafe {
            let pad: Option<Retained<AnyObject>> = msg_send![controller, extendedGamepad];
            match (pad, AnyClass::get(c"GCDualSenseGamepad")) {
                (Some(pad), Some(class)) => msg_send![&*pad, isKindOfClass: class],
                _ => false,
            }
        };
        #[cfg(target_os = "macos")]
        if dualsense {
            let sound = Arc::new(Sound::new(sound));
            return Some(Out::DualSense(Box::new(DualSense { reports: None, pass: Pass::default(), sound, wireless: Wireless::default() })));
        }
        // SAFETY: as this function's.
        unsafe { Haptics::of(controller) }.map(Out::Haptics)
    }

    /// One pass; the time to the next.
    #[cfg(target_os = "macos")]
    fn play(&mut self, want: &Want, now: Instant, cable: &mut CableSlot) -> Result<Duration, Fault> {
        match self {
            Out::DualSense(d) => d.play(want, now, cable),
            Out::Haptics(h) => h.play(want.strengths).map(|()| RUMBLE_LOOK),
        }
    }
    #[cfg(not(target_os = "macos"))]
    fn play(&mut self, want: &Want, _now: Instant) -> Result<Duration, Fault> {
        match self {
            Out::Haptics(h) => h.play(want.strengths).map(|()| RUMBLE_LOOK),
        }
    }

    fn stop(&mut self) {
        match self {
            #[cfg(target_os = "macos")]
            Out::DualSense(d) => d.stop(),
            Out::Haptics(h) => h.stop(),
        }
    }
}

/// The rumble stilled and let go, whatever the controller says (it is done with either way).
fn let_go(mut h: Out) {
    autoreleasepool(|_| {
        let _ = guarded(move || {
            h.stop();
            drop(h);
            Ok(())
        });
    });
}

/// What a Core Haptics call that failed said: its error, or the exception it raised.
type Fault = String;

/// Core Haptics calls with any Objective-C exception they raise caught here. An exception that reached Rust's frames
/// would abort the app (Rust cannot unwind one): the Nov 7 crashes, on the rumble thread. Rumble stops instead.
fn guarded<R>(calls: impl FnOnce() -> Result<R, Fault>) -> Result<R, Fault> {
    match objc2::exception::catch(AssertUnwindSafe(calls)) {
        Ok(r) => r,
        Err(Some(e)) => Err(format!("exception {e:?}")),
        Err(None) => Err("an exception without an object".into()),
    }
}

/// An error's own words.
fn said(e: &NSObject) -> Fault {
    // SAFETY: NSObject's description.
    let d: Retained<NSString> = unsafe { msg_send![e, description] };
    d.to_string()
}

/// When the rumble thread asks for the player's haptics anew after they failed: `REMAKE_FIRST` after the first
/// failure, twice as long after each failure since, at most `REMAKE_LONGEST`; once rumble plays, failures start over.
#[derive(Debug, Default)]
struct Recovery {
    failures: u32,
    ask_at: Option<Instant>,
}

impl Recovery {
    /// A failure at `now`; true for the first since rumble last played (the one logged).
    fn failed(&mut self, now: Instant) -> bool {
        self.failures += 1;
        let wait = REMAKE_FIRST.saturating_mul(1 << (self.failures - 1).min(31)).min(REMAKE_LONGEST);
        self.ask_at = Some(now + wait);
        self.failures == 1
    }

    /// Rumble played; true when it came back after failing.
    fn worked(&mut self) -> bool {
        let back = self.failures > 0;
        *self = Recovery::default();
        back
    }

    /// Whether to ask for the haptics anew at `now` (once for each failure).
    fn due(&mut self, now: Instant) -> bool {
        let due = self.ask_at.is_some_and(|at| now >= at);
        if due {
            self.ask_at = None;
        }
        due
    }
}

/// A controller's haptics: a motor in each handle, or one for the whole controller.
enum Haptics {
    Handles { large: Motor, small: Motor },
    Whole(Motor),
}

impl Haptics {
    /// The haptics of `controller` (none without any).
    ///
    /// # Safety
    /// `controller` is the framework's controller; main thread.
    unsafe fn of(controller: &AnyObject) -> Option<Haptics> {
        unsafe {
            let h: Option<Retained<AnyObject>> = msg_send![controller, haptics];
            let h = h?;
            let places: Retained<AnyObject> = msg_send![&*h, supportedLocalities];
            let has = |place: &NSString| -> bool { msg_send![&*places, containsObject: place] };
            let engine = |place: &NSString| -> Option<Object> {
                let e: Option<Retained<AnyObject>> = msg_send![&*h, createEngineWithLocality: place];
                e.map(Object)
            };
            if has(GCHapticsLocalityLeftHandle) && has(GCHapticsLocalityRightHandle) {
                let large = engine(GCHapticsLocalityLeftHandle)?;
                let small = engine(GCHapticsLocalityRightHandle)?;
                Some(Haptics::Handles { large: Motor::new(large, 0.3), small: Motor::new(small, 1.0) })
            } else {
                Some(Haptics::Whole(Motor::new(engine(GCHapticsLocalityDefault)?, 0.3)))
            }
        }
    }

    fn play(&mut self, s: Strengths) -> Result<(), Fault> {
        match self {
            Haptics::Handles { large, small } => {
                large.set(s.large)?;
                small.set(s.small)
            }
            Haptics::Whole(m) => m.set(s.one()),
        }
    }

    fn stop(&mut self) {
        match self {
            Haptics::Handles { large, small } => {
                large.stop();
                small.stop();
            }
            Haptics::Whole(m) => m.stop(),
        }
    }
}

/// One motor: a haptic engine and, while it runs, its player.
struct Motor {
    engine: Object,
    /// Set by the engine's stopped and reset handlers (on Core Haptics' own threads): the engine is stopped and its
    /// players are gone.
    halted: Arc<AtomicBool>,
    sharpness: f32,
    started: bool,
    player: Option<(Object, Instant)>,
    /// The strength playing.
    at: f32,
}

impl Motor {
    /// # Safety
    /// `engine` is a haptic engine; main thread.
    unsafe fn new(engine: Object, sharpness: f32) -> Motor {
        // SAFETY: the engine's own handlers, set before it is handed over.
        let halted = unsafe { watch(&engine.0) };
        Motor { engine, halted, sharpness, started: false, player: None, at: 0.0 }
    }

    /// Plays `strength` (0: still). After the engine stopped or was reset, it is started again and its player made
    /// anew (Apple's rule: a stopped or reset engine's players are gone). A failed call is the haptics' fault.
    fn set(&mut self, strength: f32) -> Result<(), Fault> {
        if self.halted.swap(false, Ordering::AcqRel) {
            self.player = None;
            self.started = false;
            self.at = 0.0;
        }
        let strength = strength.clamp(0.0, 1.0);
        let renew = self.player.as_ref().is_some_and(|(_, since)| since.elapsed() >= RENEW_AFTER);
        if strength == self.at && !renew {
            return Ok(());
        }
        // SAFETY: this motor's engine and player, on the rumble thread only.
        unsafe { self.play(strength, renew) }?;
        self.at = strength;
        Ok(())
    }

    /// # Safety
    /// The rumble thread only.
    unsafe fn play(&mut self, strength: f32, renew: bool) -> Result<(), Fault> {
        unsafe {
            if !self.started {
                let r: Result<(), Retained<NSObject>> = msg_send![&*self.engine.0, startAndReturnError: _];
                r.map_err(|e| said(&e))?;
                self.started = true;
            }
            if strength <= 0.0 || renew {
                self.stop();
                if strength <= 0.0 {
                    return Ok(());
                }
            }
            match &self.player {
                Some((p, _)) => {
                    let control = intensity_control(strength).ok_or("no intensity control")?;
                    let list = one(&control);
                    let r: Result<(), Retained<NSObject>> =
                        msg_send![&*p.0, sendParameters: &*list, atTime: 0.0f64, error: _];
                    r.map_err(|e| said(&e))
                }
                None => {
                    let pattern = steady(strength, self.sharpness)?;
                    let p: Result<Retained<AnyObject>, Retained<NSObject>> =
                        msg_send![&*self.engine.0, createAdvancedPlayerWithPattern: &*pattern, error: _];
                    let p = p.map_err(|e| said(&e))?;
                    let r: Result<(), Retained<NSObject>> = msg_send![&*p, startAtTime: 0.0f64, error: _];
                    r.map_err(|e| said(&e))?;
                    self.player = Some((Object(p), Instant::now()));
                    Ok(())
                }
            }
        }
    }

    /// Still: the player stopped and let go (what Core Haptics says of the stop changes nothing).
    fn stop(&mut self) {
        if let Some((p, _)) = self.player.take() {
            // SAFETY: this motor's player, on the rumble thread only.
            let _: Result<(), Retained<NSObject>> = unsafe { msg_send![&*p.0, stopAtTime: 0.0f64, error: _] };
        }
        self.at = 0.0;
    }
}

/// The engine's stopped and reset handlers, both raising one flag the motor reads at its next strength.
///
/// # Safety
/// `engine` is a haptic engine.
unsafe fn watch(engine: &AnyObject) -> Arc<AtomicBool> {
    let halted = Arc::new(AtomicBool::new(false));
    let (on_stop, on_reset) = (halted.clone(), halted.clone());
    // The reason is the engine's (CHHapticEngineStoppedReason): every one leaves the engine stopped.
    let stopped = RcBlock::new(move |_reason: isize| on_stop.store(true, Ordering::Release));
    let reset = RcBlock::new(move || on_reset.store(true, Ordering::Release));
    // SAFETY: CHHapticEngine's handler setters (each copies its block).
    unsafe {
        let _: () = msg_send![engine, setStoppedHandler: &*stopped];
        let _: () = msg_send![engine, setResetHandler: &*reset];
    }
    halted
}

/// The pattern of one steady haptic `HAPTIC_LENGTH` long at `sharpness`, its strength `strength` from the start
/// (the event at full intensity, the intensity control at `strength`). Plain data: it plays nothing by itself.
fn steady(strength: f32, sharpness: f32) -> Result<Retained<AnyObject>, Fault> {
    // SAFETY: Core Haptics' data classes with their own names.
    unsafe {
        let full = event_parameter(CHHapticEventParameterIDHapticIntensity, 1.0).ok_or("no intensity")?;
        let sharp = event_parameter(CHHapticEventParameterIDHapticSharpness, sharpness).ok_or("no sharpness")?;
        let parameters = two(&full, &sharp);
        let a: Allocated<AnyObject> = msg_send![class!(CHHapticEvent), alloc];
        let event: Option<Retained<AnyObject>> = msg_send![
            a,
            initWithEventType: CHHapticEventTypeHapticContinuous,
            parameters: &*parameters,
            relativeTime: 0.0f64,
            duration: HAPTIC_LENGTH
        ];
        let event = event.ok_or("no haptic event")?;
        let control = intensity_control(strength).ok_or("no intensity control")?;
        let (events, controls) = (one(&event), one(&control));
        let a: Allocated<AnyObject> = msg_send![class!(CHHapticPattern), alloc];
        let pattern: Result<Retained<AnyObject>, Retained<NSObject>> =
            msg_send![a, initWithEvents: &*events, parameters: &*controls, error: _];
        pattern.map_err(|e| said(&e))
    }
}

/// A haptic event's parameter.
///
/// # Safety
/// Core Haptics' parameter names only.
unsafe fn event_parameter(id: &NSString, value: f32) -> Option<Retained<AnyObject>> {
    unsafe {
        let a: Allocated<AnyObject> = msg_send![class!(CHHapticEventParameter), alloc];
        msg_send![a, initWithParameterID: id, value: value]
    }
}

/// The intensity control at `strength`, from now.
fn intensity_control(strength: f32) -> Option<Retained<AnyObject>> {
    // SAFETY: Core Haptics' dynamic parameter with its own name.
    unsafe {
        let a: Allocated<AnyObject> = msg_send![class!(CHHapticDynamicParameter), alloc];
        msg_send![
            a,
            initWithParameterID: CHHapticDynamicParameterIDHapticIntensityControl,
            value: strength,
            relativeTime: 0.0f64
        ]
    }
}

/// A list of one object.
fn one(a: &AnyObject) -> Retained<AnyObject> {
    // SAFETY: NSArray's own constructor.
    unsafe { msg_send![class!(NSArray), arrayWithObject: a] }
}

/// A list of two objects.
fn two(a: &AnyObject, b: &AnyObject) -> Retained<AnyObject> {
    let list = one(a);
    // SAFETY: NSArray's own method.
    unsafe { msg_send![&*list, arrayByAddingObject: b] }
}

/// The framework's classes are there (always on a Mac this runs on; the check keeps a missing framework from stopping
/// the app).
pub fn available() -> bool {
    AnyClass::get(c"GCController").is_some() && AnyClass::get(c"CHHapticEngine").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The framework's part builds and lists the connected controllers (it may be none) with rumble off: no window,
    /// no sound, no haptics touched. The keyboard is always the player's when no controller is connected.
    #[test]
    fn lists_controllers_without_rumble() {
        assert!(available());
        let mut c = GameControllers::new(TriggerFeel::OWNER, None, Arc::default());
        let mut pads = Vec::new();
        c.read(&mut pads);
        assert_eq!(pads.len(), c.connected().max(1));
        assert_eq!(c.readings().len(), pads.len());
        if c.connected() == 0 {
            assert_eq!(pads[0], PadFrame::default());
        }
        assert!(c.rumble.is_none());
        // The motors set with rumble off go nowhere.
        c.hand().borrow_mut().motors = Motors { small: true, large: 255 };
        pads.clear();
        c.read(&mut pads);
        assert!(c.rumble.is_none());
    }

    /// The steady haptic's pattern is made as Core Haptics expects (its data only: no engine, nothing played).
    #[test]
    fn a_steady_pattern() {
        let p = steady(0.25, 0.3).expect("a pattern");
        // SAFETY: CHHapticPattern's getter.
        let length: f64 = unsafe { msg_send![&*p, duration] };
        assert_eq!(length, HAPTIC_LENGTH);
        assert!(intensity_control(0.0).is_some() && intensity_control(1.0).is_some());
    }

    /// An Objective-C exception raised under `guarded` comes back as a fault instead of aborting the app: the Nov 7
    /// crashes' path (an exception from a Core Haptics call on the rumble thread, unwinding into Rust). Raised here by
    /// a plain out-of-range read of an empty list, and from a thread of its own, as on the rumble thread.
    #[test]
    fn an_exception_is_a_fault() {
        let fault = std::thread::spawn(|| {
            autoreleasepool(|_| {
                guarded(|| {
                    // SAFETY: NSArray's own methods; the read past the end raises NSRangeException.
                    let empty: Retained<AnyObject> = unsafe { msg_send![class!(NSArray), array] };
                    let _: *mut AnyObject = unsafe { msg_send![&*empty, objectAtIndex: 5usize] };
                    Ok(())
                })
            })
        })
        .join()
        .expect("the thread went on");
        let fault = fault.expect_err("a fault");
        assert!(fault.contains("NSRangeException"), "{fault}");
        assert_eq!(guarded(|| Ok(7)), Ok(7));
        assert_eq!(guarded::<()>(|| Err("said".into())), Err("said".to_string()));
    }

    /// The engine's handlers are Apple's, taking a block (no engine made: a Mac without a controller has none).
    #[test]
    fn the_engines_handlers() {
        let engine = AnyClass::get(c"CHHapticEngine").expect("Core Haptics");
        for name in [c"setStoppedHandler:", c"setResetHandler:"] {
            let m = engine.instance_method(objc2::runtime::Sel::register(name)).expect("a handler setter");
            assert_eq!(m.argument_type(2).as_ref().and_then(|t| t.to_str().ok()), Some("@?"), "{name:?}");
        }
    }

    /// Failed haptics are asked for anew after 1, 2, 4 ... seconds, at most 64, once for each failure; only the first
    /// failure since rumble played is logged, and rumble playing again starts over.
    #[test]
    fn failed_haptics_are_made_again() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut r = Recovery::default();
        assert!(!r.due(t0));
        assert!(r.failed(t0), "the first failure is logged");
        assert!(!r.due(t0 + Duration::from_millis(999)));
        assert!(r.due(t0 + s(1)));
        assert!(!r.due(t0 + s(2)), "one ask for each failure");
        let mut at = t0 + s(1);
        for wait in [2, 4, 8, 16, 32, 64, 64, 64] {
            assert!(!r.failed(at), "later failures are quiet");
            assert!(!r.due(at + s(wait) - Duration::from_millis(1)));
            assert!(r.due(at + s(wait)));
            at += s(wait);
        }
        assert!(r.worked(), "back after failing");
        assert!(!r.worked());
        assert!(!r.due(at + s(100)));
        assert!(r.failed(at), "a new outage is logged again");
        assert!(r.due(at + s(1)));
    }

    /// Keys reach the player's frame.
    #[test]
    fn keys_reach_the_player() {
        use winit::keyboard::KeyCode;
        let mut c = GameControllers::new(TriggerFeel::OWNER, None, Arc::default());
        c.key(KeyChange::Down(KeyCode::Enter));
        let mut pads = Vec::new();
        c.read(&mut pads);
        assert!(pads[0].buttons.contains(engine::controller::Buttons::START));
        assert!(c.readings()[0].event_at.is_some());
        c.key(KeyChange::AllUp);
        pads.clear();
        c.read(&mut pads);
        if c.connected() == 0 {
            assert!(pads[0].buttons.is_empty());
        }
    }

    /// Another app in front: what the game hands over is taken and left (a new tuning kept), nothing is made or sent, and the presses still come as the framework gives them; back in front the
    /// controller is taken anew at the next call. Run only with no controller connected (it never touches one).
    #[test]
    fn behind_another_app_nothing_goes_to_the_controller() {
        let mut pads = Vec::new();
        let mut look = GameControllers::new(TriggerFeel::OWNER, None, Arc::default());
        look.read(&mut pads);
        if look.connected() > 0 {
            println!("a controller is connected: not run (it would rumble)");
            return;
        }
        let mut c = GameControllers::new(TriggerFeel::OWNER, Some(RumbleTuning::OWNER), Arc::default());
        c.front(false);
        let louder = RumbleTuning { big: 2.0, ..RumbleTuning::OWNER };
        {
            let handed = c.hand();
            let mut hand = handed.borrow_mut();
            hand.motors = Motors { small: true, large: 200 };
            hand.tuning = Some(louder);
        }
        c.key(KeyChange::Down(winit::keyboard::KeyCode::Enter));
        pads.clear();
        c.read(&mut pads);
        assert!(pads[0].buttons.contains(engine::controller::Buttons::START), "the keyboard still reaches the game");
        let r = c.rumble.as_ref().unwrap();
        assert!(r.thread.is_none() && r.sent.is_none(), "nothing made or sent behind another app");
        assert_eq!(r.tuning, louder, "the new tuning kept for later");
        assert!(c.hand().borrow().tuning.is_none());
        c.front(true);
        pads.clear();
        c.read(&mut pads);
        let r = c.rumble.as_ref().unwrap();
        assert!(c.in_front && r.player.is_none() && r.sent.is_some(), "in front again: the hand-over as before");
        assert!(r.thread.is_none(), "no controller: no rumble thread");
    }
}
