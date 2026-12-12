// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The owner's controller feel (SH Studio's Controls page, his tuning of Oct 26; the owner, Nov 15: "our rumble feel, I
//! want it back"): each of the game's vibrations, the sounds the controller plays too, and each gun's R2, read from
//! SH Studio's copy of the feel as it plays (feel-playing.txt: each moment from the profile he picked there, the
//! owner, Nov 22) and the settings file, his built-in values when there is neither. Handed to the controllers after each step with the game's
//! motors (platform::controllers::feel plays it on a DualSense; other controllers keep the plain motors).
//!
//! The settings' keys, each line as SH Studio's feel file writes it (a field left out keeps his value):
//! - `feel=off`: the plain rumble, no feel (on unless set off).
//! - `feel.<vibration>` (handgun, shotgun, rifle, hyper-blaster, knife, steel-pipe, hammer, axe, katana, kick,
//!   chainsaw, rock-drill, grabbed, hit, heartbeat-60, heartbeat-30, heartbeat-near-death, stumble, machines, lockers,
//!   ground, flauros, cybil, endings, other): `style classic|haptic, strength %, left %, right %, sharp 0-100, ring ms,
//!   light none|red|yellow|white|blue, pulse %`.
//! - `feel.sound.<sound>` (game::input::feel::SOUNDS' keys): `speaker %, feel %, shape off|tap|double-tap|rising|
//!   falling|buzz, strength %, tone 0-100, length ms, left %, right %`.
//!
//! A footstep beyond the first six grounds (game::input::feel::LIKE) with no line of its own, in SH Studio's copy or
//! the settings, plays the line of the ground it sounds most like, as that ground is tuned (the owner, Nov 27: "a new
//! sound with no line of its own follows its nearest ground's line"); a file from before them (his today) so feels
//! every footstep the game plays.
//! - `feel.trigger.<gun>` (handgun, shotgun, rifle, hyper-blaster): `pull off|resist|gun, start 0-9, give 1-9,
//!   force 1-8, kick 0-8, buzz Hz, length ms`.
//!
//! As Version 1 played it: the feel only while the game's own VIBRATION is ON. SH Studio's copy says every line as it
//! plays, so nothing is guessed from a default (the radio's interference is on the controller's speaker when its
//! line says so; the owner, Nov 22: "the radio should go out from the controller speaker").
//!
//! The menus' feel (the owner, Nov 26: "you can feel the menu as you move between it"): the menus' own sounds each with
//! a touch of their own (`MENUS`, our starting values, under his tuning and SH Studio's lines, which SH Studio does
//! not write yet): a light tick as a cursor moves, a firmer tap on confirm, a soft falling touch on cancel, a longer
//! rising swell as a game starts (New Game's difficulty chosen, Continue, Load). Nothing on the speaker, nothing of the
//! sound itself in the grips: the touch alone, given as the sound starts, like his reload's.
//!
//! Every sound's touch comes with the sound itself (the owner, Nov 27, 4:00 pm: "make sure that what I feel in the
//! studio is actually translated into the game"): the step that starts the sound hands its touch to the mixer where the
//! sound lands (`Play::step`, `Mixer::touch`), and the controller's player starts it as it reaches that frame of the
//! controller's sound, so a step's tap and the step's own sound meet the same way every time, as SH Studio starts them
//! together.

use engine::mixer::{Mixer, When};
use engine::settings::Settings;
use game::input::feel::{self as names, GUNS, SOUNDS, VIBRATIONS};
use platform::controllers::Motors;
use platform::controllers::feel::{Effect, Form, Hand, Moment, Part, Pull, Style, Tone, Trigger, Vib};

use crate::play::Play;

/// The owner's tuning (SH Studio's feel.txt, Oct 26, 9:37 pm), each line as it played in Version 1's game.
const OWNER: &str = "\
handgun: style haptic, strength 120, left 100, right 100, sharp 4, ring 138, light yellow, pulse 100
shotgun: style haptic, strength 153, left 24, right 100, sharp 5, ring 150, light yellow, pulse 77
rifle: style haptic, strength 140, left 76, right 100, sharp 4, ring 480, light yellow, pulse 100
hyper-blaster: style haptic, strength 114, left 100, right 100, sharp 0, ring 138, light yellow, pulse 100
knife: style haptic, strength 109, left 100, right 100, sharp 44, ring 88, light none, pulse 60
sound radio-static: speaker 97, feel 0
sound handgun: speaker 100, feel 151
sound shotgun: speaker 136, feel 100
sound rifle: speaker 200, feel 140
sound handgun-reload: speaker 90, feel 91, shape tap, strength 130, tone 61, length 50, left 47, right 100
sound handgun-empty: speaker 81, feel 105, shape double-tap, strength 32, tone 64, length 30, left 0, right 100
sound shotgun-empty: speaker 113, feel 98, shape tap, strength 100, tone 29, length 105, left 100, right 100
sound knife-swing: speaker 60, feel 0, shape falling, strength 50, tone 45, length 108, left 100, right 100
sound blade-hit: speaker 80, feel 120
trigger handgun: pull resist, start 2, give 3, force 1, kick 2, buzz 55, length 120
trigger shotgun: pull resist, start 2, give 5, force 2, kick 4, buzz 40, length 75
trigger rifle: pull resist, start 2, give 5, force 4, kick 3, buzz 40, length 75
";

/// The menus' touches, our starting values (not his tuning): every menu plays these sounds, so each feels the same in
/// all of them. A `feel.sound.<key>` line over them tunes them.
const MENUS: &str = "\
sound menu-move: speaker 0, feel 0, shape tap, strength 40, tone 65, length 30, left 100, right 100
sound menu-confirm: speaker 0, feel 0, shape tap, strength 90, tone 55, length 60, left 100, right 100
sound menu-cancel: speaker 0, feel 0, shape falling, strength 60, tone 40, length 120, left 100, right 100
sound game-start: speaker 0, feel 0, shape rising, strength 100, tone 50, length 700, left 100, right 100
";

/// A sound's share on the controller (percent): its speaker, felt in the grips; its own touch when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundFeel {
    pub speaker: u16,
    pub feel: u16,
    pub effect: Effect,
}

impl SoundFeel {
    pub const MAX: u16 = 200;
    pub const OFF: SoundFeel = SoundFeel { speaker: 0, feel: 0, effect: Effect::OFF };
}

/// The feel of every vibration, sound and gun's R2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feel {
    pub vib: [Vib; VIBRATIONS.len()],
    pub sound: [SoundFeel; SOUNDS.len()],
    pub trigger: [Trigger; GUNS],
}

/// A line's fields: `name value, name value, ...`.
fn fields(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(',').filter_map(|f| {
        let mut w = f.split_whitespace();
        Some((w.next()?, w.next()?))
    })
}

fn number<T: std::str::FromStr + Ord>(to: &mut T, v: &str, lo: T, hi: T) {
    if let Ok(n) = v.parse::<T>() {
        *to = n.clamp(lo, hi);
    }
}

/// A light's colour by its name (none: none).
fn light(name: &str) -> Option<Option<[u8; 3]>> {
    Some(match name {
        "none" => None,
        "red" => Some([255, 0, 0]),
        "yellow" => Some([255, 170, 0]),
        "white" => Some([255, 255, 255]),
        "blue" => Some([0, 64, 255]),
        _ => return None,
    })
}

/// Sound `key` has a line of its own (`kind` "sound"; a vibration's or an R2's line marks none).
fn own_line(own: &mut [bool; SOUNDS.len()], kind: &str, key: &str) {
    if kind == "sound"
        && let Some(k) = SOUNDS.iter().position(|s| s.key == key)
    {
        own[k] = true;
    }
}

fn form(name: &str) -> Option<Form> {
    Some(match name {
        "off" => Form::Off,
        "tap" => Form::Tap,
        "double-tap" => Form::DoubleTap,
        "rising" => Form::Rising,
        "falling" => Form::Falling,
        "buzz" => Form::Buzz,
        _ => return None,
    })
}

impl Feel {
    /// Every part plain: the motors as before, nothing on the controller's speaker or grips, R2 left.
    fn plain() -> Feel {
        Feel { vib: [Vib::PLAIN; VIBRATIONS.len()], sound: [SoundFeel::OFF; SOUNDS.len()], trigger: [Trigger::NONE; GUNS] }
    }

    /// Every part plain but the menus' touches (`MENUS`).
    fn base() -> Feel {
        let mut f = Feel::plain();
        for line in MENUS.lines() {
            if let Some((name, rest)) = line.split_once(':')
                && let Some(key) = name.strip_prefix("sound ")
            {
                f.set("sound", key.trim(), rest);
            }
        }
        f
    }

    /// The owner's tuning (the menus' touches ours).
    pub fn owner() -> Feel {
        let mut f = Feel::base();
        for line in OWNER.lines() {
            if let Some((name, rest)) = line.split_once(':') {
                let name = name.trim();
                let (kind, key) = match name.split_once(' ') {
                    Some((kind, key)) => (kind, key),
                    None => ("", name),
                };
                f.set(kind, key, rest);
            }
        }
        f
    }

    /// The feel in `settings`: the owner's, each `feel.*` key's fields over it; none when `feel=off`.
    #[cfg(test)]
    pub fn from_settings(settings: &Settings) -> Option<Feel> {
        Feel::from_studio(None, settings)
    }

    /// SH Studio's copy of the feel as it plays (its profiles.rs `write_playing`: every vibration, sound and R2 as its
    /// profile gives it): each line of `text` over the plain feel, a part with no line plain (the menus' touches ours),
    /// a later footstep with no line its ground's (`follow`).
    pub fn of_playing_file(text: &str) -> Feel {
        let mut own = [false; SOUNDS.len()];
        let mut f = Feel::lines_of(text, &mut own);
        f.follow(&own);
        f
    }

    /// Each line of SH Studio's copy `text` over the plain feel (the menus' touches ours); each sound with a line of
    /// its own marked in `own`.
    fn lines_of(text: &str, own: &mut [bool; SOUNDS.len()]) -> Feel {
        let mut f = Feel::base();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            let Some((name, rest)) = line.split_once(':') else { continue };
            let name = name.trim();
            let (kind, key) = match name.split_once(' ') {
                Some((kind @ ("sound" | "trigger"), key)) => (kind, key.trim()),
                _ => ("", name),
            };
            if f.set(kind, key, rest) {
                own_line(own, kind, key);
            }
        }
        f
    }

    /// Each later footstep with no line of its own plays its ground's line (game::input::feel::LIKE).
    fn follow(&mut self, own: &[bool; SOUNDS.len()]) {
        for (step, ground) in names::like() {
            if !own[step] {
                self.sound[step] = self.sound[ground];
            }
        }
    }

    /// The feel: SH Studio's copy of the feel as it plays, `studio` (its text; none: no file, the owner's built in), each
    /// `feel.*` key of `settings` over it; none when `feel=off`.
    pub fn from_studio(studio: Option<&str>, settings: &Settings) -> Option<Feel> {
        if settings.get("feel").is_some_and(|v| v.eq_ignore_ascii_case("off")) {
            return None;
        }
        let mut own = [false; SOUNDS.len()];
        let mut f = studio.map_or_else(Feel::owner, |text| Feel::lines_of(text, &mut own));
        for (key, value) in settings.under("feel.") {
            let name = &key["feel.".len()..];
            let (kind, key) = match name.split_once('.') {
                Some((kind @ ("sound" | "trigger"), key)) => (kind, key),
                _ => ("", name),
            };
            if f.set(kind, key, value) {
                own_line(&mut own, kind, key);
            } else {
                eprintln!("[feel] {key}: no such part of the feel; skipped");
            }
        }
        f.follow(&own);
        Some(f)
    }

    /// One line's fields onto part `key` of `kind` ("" a vibration, "sound", "trigger"); false when there is none.
    fn set(&mut self, kind: &str, key: &str, text: &str) -> bool {
        match kind {
            "sound" => {
                let Some(k) = SOUNDS.iter().position(|s| s.key == key) else { return false };
                let f = &mut self.sound[k];
                for (field, v) in fields(text) {
                    let e = &mut f.effect;
                    match field {
                        "speaker" => number(&mut f.speaker, v, 0, SoundFeel::MAX),
                        "feel" => number(&mut f.feel, v, 0, SoundFeel::MAX),
                        "shape" => e.form = form(v).unwrap_or(e.form),
                        "strength" => number(&mut e.strength, v, 0, Vib::STRENGTH),
                        "tone" => number(&mut e.tone, v, 0, 100),
                        "length" => number(&mut e.length, v, Effect::LENGTH.0, Effect::LENGTH.1),
                        "left" => number(&mut e.left, v, 0, 100),
                        "right" => number(&mut e.right, v, 0, 100),
                        _ => {}
                    }
                }
            }
            "trigger" => {
                let Some(k) = (0..GUNS).find(|&k| VIBRATIONS[k].key == key) else { return false };
                let t = &mut self.trigger[k];
                for (field, v) in fields(text) {
                    match field {
                        "pull" => {
                            t.pull = match v {
                                "off" => Pull::Off,
                                "resist" => Pull::Resist,
                                "gun" => Pull::Gun,
                                _ => t.pull,
                            }
                        }
                        "start" => number(&mut t.start, v, 0, 9),
                        "give" => number(&mut t.give, v, 1, 9),
                        "force" => number(&mut t.force, v, 1, 8),
                        "kick" => number(&mut t.kick, v, 0, 8),
                        "buzz" => number(&mut t.buzz, v, 1, 255),
                        "length" => number(&mut t.length, v, Trigger::LENGTH.0, Trigger::LENGTH.1),
                        _ => {}
                    }
                }
            }
            _ => {
                let Some(k) = VIBRATIONS.iter().position(|v| v.key == key) else { return false };
                let f = &mut self.vib[k];
                for (field, v) in fields(text) {
                    match field {
                        "style" => {
                            f.style = match v {
                                "classic" => Style::Classic,
                                "haptic" => Style::Haptic,
                                _ => f.style,
                            }
                        }
                        "strength" => number(&mut f.strength, v, 0, Vib::STRENGTH),
                        "left" => number(&mut f.left, v, 0, 100),
                        "right" => number(&mut f.right, v, 0, 100),
                        "sharp" => number(&mut f.sharp, v, 0, 100),
                        "ring" => number(&mut f.ring, v, Vib::RING.0, Vib::RING.1),
                        "light" => f.light = light(v).unwrap_or(f.light),
                        "pulse" => number(&mut f.pulse, v, 0, 100),
                        _ => {}
                    }
                }
            }
        }
        true
    }

    /// The sounds the controller plays too: each one's number and its shares (speaker, grips; 1 as the game plays it).
    /// With `speaker` false (the Options' Speaker row Off) none on the speaker: each sound's speaker share 0, a sound
    /// only the speaker played left out, the grips' as tuned.
    pub fn table(&self, speaker: bool) -> Vec<(u16, [f32; 2])> {
        SOUNDS
            .iter()
            .zip(&self.sound)
            .map(|(s, f)| (s, f, if speaker { f.speaker } else { 0 }))
            .filter(|(_, f, on_speaker)| *on_speaker > 0 || f.feel > 0 || f.effect.form != Form::Off)
            .map(|(s, f, on_speaker)| (s.id, [f32::from(on_speaker) / 100.0, f32::from(f.feel) / 100.0]))
            .collect()
    }

    /// Sound `id`'s own touch when it starts (none: none).
    pub fn effect(&self, id: u16) -> Option<Effect> {
        let k = SOUNDS.iter().position(|s| s.id == id)?;
        Some(self.sound[k].effect).filter(|e| e.form != Form::Off)
    }

    /// Every sound with a touch, each with its touch: it comes with the sound itself (`Play::touches_with_sound`).
    pub fn touches_with_sound(&self) -> Vec<(u16, Effect)> {
        SOUNDS.iter().filter_map(|s| Some((s.id, self.effect(s.id)?))).collect()
    }
}

/// The feel followed step by step: a shot of a gun counted (its R2's kick) when the game begins its vibration.
#[derive(Debug)]
pub struct Follow {
    pub feel: Feel,
    begun: Option<u32>,
    kicks: u32,
    kick: Option<Trigger>,
}

impl Follow {
    pub fn new(feel: Feel) -> Follow {
        Follow { feel, begun: None, kicks: 0, kick: None }
    }

    /// The controller's feel after a step that left the game at `m` (none while the game's own VIBRATION is OFF).
    pub fn step(&mut self, m: names::Moment) -> Option<Moment> {
        if self.begun.is_some_and(|b| b != m.begun) && m.last_begun < GUNS {
            self.kicks = self.kicks.wrapping_add(1);
            self.kick = Some(self.feel.trigger[m.last_begun]);
        }
        self.begun = Some(m.begun);
        if !m.on {
            return None;
        }
        let parts = m.parts.map(|p| p.map(|id| Part { id, vib: self.feel.vib[id] }));
        Some(Moment { parts, r2: m.gun.map(|g| self.feel.trigger[g]), kicks: self.kicks, kick: self.kick })
    }
}

/// What a step hands the mixer with its sound while the feel plays (`Play::step`, before the step's sound goes; where
/// the sound lands: the frame's start, where the game keys its sound effects): the touches of the sounds it started,
/// and the sines its motors' Haptic parts leave in the grips, when they change. The controller's player acts on each as
/// it reaches that frame of the controller's sound, so a shot's vibration starts with its sound and a heartbeat's beat
/// lasts its steps.
#[derive(Debug, Default)]
pub struct WithSound {
    /// Each sound's touch, and each vibration's feel (none: the feel is off).
    touches: Vec<(u16, Effect)>,
    vib: Option<[Vib; VIBRATIONS.len()]>,
    sent: [Option<Tone>; 2],
}

impl WithSound {
    /// The feel from the next step (none: off, the sine let go).
    pub fn feel(&mut self, feel: Option<&Feel>) {
        self.touches = feel.map_or_else(Vec::new, Feel::touches_with_sound);
        self.vib = feel.map(|f| f.vib);
    }

    /// The step's touches and sine to `mixer`, from the world it left; the sounds it started taken.
    pub fn step(&mut self, world: &mut game::World, mixer: &Mixer) {
        let started = game::sound::controller_started(world);
        let m = names::moment(world);
        if m.on {
            for id in &started {
                if let Some((_, touch)) = self.touches.iter().find(|(s, _)| s == id) {
                    mixer.touch(*touch, When(0));
                }
            }
        }
        let tones = match &self.vib {
            Some(vib) if m.on => {
                let motors = Motors { small: world.vibration.small, large: world.vibration.large };
                platform::controllers::feel::tones(motors, m.parts.map(|p| p.map(|id| Part { id, vib: vib[id] })))
            }
            _ => [None; 2],
        };
        if tones != self.sent {
            mixer.tones(tones, When(0));
            self.sent = tones;
        }
    }
}

/// After each step: the controllers' hand (the game's motors, the feel), and the game told which sounds the controller
/// plays too while the feel plays (the game's VIBRATION ON), and what comes with the step's sound (`WithSound`).
#[derive(Debug)]
pub struct Steps {
    follow: Option<Follow>,
    on: bool,
    /// The controller's speaker plays the sounds its table gives it (the Options' Speaker row On), as last told.
    speaker: bool,
    /// A new feel came: the game told the sounds' shares again at the next step.
    retell: bool,
}

impl Steps {
    /// `feel` none: the motors alone.
    pub fn new(feel: Option<Feel>) -> Steps {
        Steps { follow: feel.map(Follow::new), on: false, speaker: true, retell: false }
    }

    /// A new feel saved while the game runs, played from the next step (the shots counted so far kept); the sounds the
    /// controller plays too told to the game again at that step.
    pub fn new_feel(&mut self, feel: Option<Feel>) {
        match (&mut self.follow, feel) {
            (Some(f), Some(feel)) if f.feel == feel => return,
            (Some(f), Some(feel)) => f.feel = feel,
            (f, feel) => *f = feel.map(Follow::new),
        }
        eprintln!("[feel] {}", if self.follow.is_some() { "a new feel saved: played from now" } else { "off: the motors alone from now" });
        self.retell = true;
    }

    pub fn after_step(&mut self, play: &mut Play, hand: &mut Hand) {
        hand.motors = play.motors();
        let retell = std::mem::take(&mut self.retell);
        let Some(follow) = &mut self.follow else {
            hand.feel = None;
            if std::mem::take(&mut self.on) {
                play.sounds_on_controller(Vec::new());
                play.feel_with_sound(None);
            }
            return;
        };
        hand.feel = follow.step(play.feel_moment());
        let on = hand.feel.is_some();
        let speaker = !play.speaker_off();
        if on != self.on || speaker != self.speaker || retell {
            (self.on, self.speaker) = (on, speaker);
            play.sounds_on_controller(if on { follow.feel.table(speaker) } else { Vec::new() });
            play.feel_with_sound(on.then_some(&follow.feel));
        }
    }
}

/// A check run's record of what the controller is handed each step (`--feel-log`), played afterwards on a DualSense of
/// our own making on the cable: the report it would be sent each step (`feel.txt`) and the four channels its sound
/// device would play (`controller.wav`: 1-2 the speaker, 3-4 the grips), from the run's own sound.
pub mod record {
    use std::fmt::Write as _;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Instant;

    use engine::controller_sound::{Feed, Tone};
    use engine::mixer::{Command, StepCommands};
    use engine::pace::GAME_FRAME;
    use engine_sound::{Prepare, Renderer, Timeline, Wav};
    use game::input::feel::VIBRATIONS;
    use platform::controllers::RumbleTuning;
    use platform::controllers::dualsense::{Link, common};
    use platform::controllers::feel::{CABLE_RATE, CablePlay, Hand, Pass, Sound};

    /// Writes `feel.txt` and `controller.wav` into `dir` from the run's hands and sound steps (one each a game step).
    pub fn write(dir: &Path, hands: &[Hand], steps: &[StepCommands], play: &crate::play::Play, tuning: RumbleTuning) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mixer = play.mixer();
        let feed = Arc::new(Feed::default());
        let sound = Arc::new(Sound::new(feed.clone()));
        let mut cable = CablePlay::new(sound.clone(), 4);
        let mut pass = Pass::default();
        let mut prepare = Prepare::new(Timeline::new(CABLE_RATE, GAME_FRAME));
        let mut renderer = Renderer::new(CABLE_RATE);
        let link = Link::new(false, 0x0224);
        let t0 = Instant::now();
        let (mut text, mut wav) = (String::new(), Vec::new());
        let _ = writeln!(text, "# frame | each motor's vibration (small, large) | the report's motors (right, left) | light | R2 | rumble bits | speaker | the grips' sines the steps asked for so far (each: level, Hz) | touches | peaks of the 4 channels");
        let mut block = vec![0.0f32; 2 * 4096];
        let name = |p: Option<platform::controllers::feel::Part>| p.map_or("-", |p| VIBRATIONS.get(p.id).map_or("plain", |v| v.key));
        let mut sines: [Option<Tone>; 2] = [None; 2];
        for (n, (hand, step)) in hands.iter().zip(steps).enumerate() {
            if let Some(t) = step.commands.iter().rev().find_map(|c| if let Command::Tones { tones } = c.command { Some(tones) } else { None }) {
                sines = t;
            }
            let step = prepare.step(step.clone(), mixer.samples(), mixer.streams());
            let end = step.end;
            renderer.push(step);
            let mut touches = 0;
            while renderer.now() < end {
                let k = ((end - renderer.now()) as usize).min(4096);
                renderer.render(&mut block[..2 * k], None);
                if let Some(c) = renderer.controller() {
                    feed.push_with(CABLE_RATE, c, renderer.marks());
                    touches += renderer.marks().iter().filter(|(_, m)| matches!(m, engine::controller_sound::Mark::Touch(_))).count();
                }
            }
            let now = t0 + GAME_FRAME * n as u32;
            let mut out = vec![0.0f32; 4 * (CABLE_RATE as f64 * GAME_FRAME.as_secs_f64()).round() as usize];
            let line = match &hand.feel {
                Some(m) => {
                    let o = pass.step(hand.motors, m, &tuning, &sound, true, true, now);
                    let c = common(link, o.motors, &o.extras);
                    cable.fill(&mut out);
                    let peak = |ch: usize| out.chunks(4).map(|f| f[ch].abs()).fold(0.0f32, f32::max);
                    let peaks = [peak(0), peak(1), peak(2), peak(3)];
                    let active = hand.motors != Default::default()
                        || o.extras.light_bar.is_some()
                        || o.extras.r2.is_some()
                        || touches > 0
                        || peaks.iter().any(|p| *p > 0.0);
                    active.then(|| {
                        format!(
                            "{n} | {} {} | {} {} | {} | {} | {} | {} | {} | {} | {:.2} {:.2} {:.2} {:.2}",
                            name(m.parts[0]),
                            name(m.parts[1]),
                            o.motors.0,
                            o.motors.1,
                            o.extras.light_bar.map_or("-".into(), |c| format!("{c:?}")),
                            o.extras.r2.map_or("-".into(), |e| format!("{e:02X?}")),
                            if c[0] & 0x03 != 0 { "on" } else { "off" },
                            if o.extras.speaker { "on" } else { "-" },
                            the_sines(&sines),
                            touches,
                            peaks[0],
                            peaks[1],
                            peaks[2],
                            peaks[3]
                        )
                    })
                }
                None => {
                    let x = pass.give_back();
                    let b = platform::controllers::dualsense::motor_bytes(tuning.strengths(hand.motors));
                    (b != (0, 0) || x != Default::default()).then(|| format!("{n} | no feel | {} {} | {:?} | {:?}", b.0, b.1, x.light_bar, x.r2))
                }
            };
            if let Some(line) = line {
                text.push_str(&line);
                text.push('\n');
            }
            wav.extend_from_slice(&out);
        }
        std::fs::write(dir.join("feel.txt"), text).map_err(|e| format!("feel.txt: {e}"))?;
        Wav { rate: CABLE_RATE, channels: 4, samples: wav }.write(&dir.join("controller.wav"))?;
        Ok(())
    }

    /// The sines asked for, each's levels and pitch ("-": none).
    fn the_sines(sines: &[Option<Tone>; 2]) -> String {
        let each: Vec<String> = sines.iter().flatten().map(|t| format!("{:.2} {:.2} {:.0}", t.level[0], t.level[1], t.hz)).collect();
        if each.is_empty() { "-".into() } else { each.join(" + ") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str) -> usize {
        VIBRATIONS.iter().position(|v| v.key == k).unwrap()
    }

    fn sound(k: &str) -> usize {
        SOUNDS.iter().position(|s| s.key == k).unwrap()
    }

    /// The owner's own copy of the feel as SH Studio plays it (read only): `FEEL_PLAYING` names the file. Every line
    /// names a part the game knows, and its strength, speaker and feel are the game's as written.
    #[test]
    #[ignore = "reads the owner's feel as SH Studio plays it: FEEL_PLAYING=<file>"]
    fn the_owners_playing_file() {
        let text = std::fs::read_to_string(std::env::var_os("FEEL_PLAYING").expect("FEEL_PLAYING names the file")).unwrap();
        let f = Feel::of_playing_file(&text);
        let (mut vibs, mut sounds, mut triggers) = (0, 0, 0);
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            let Some((name, rest)) = line.split_once(':') else { continue };
            let value = |field: &str| fields(rest).find(|(n, _)| *n == field).map(|(_, v)| v.to_string());
            let name = name.trim();
            if let Some(k) = name.strip_prefix("sound ") {
                let s = &f.sound[SOUNDS.iter().position(|s| s.key == k.trim()).unwrap_or_else(|| panic!("a sound the game does not know: {k}"))];
                assert_eq!((Some(s.speaker.to_string()), Some(s.feel.to_string())), (value("speaker"), value("feel")), "{k}");
                sounds += 1;
            } else if name.starts_with("trigger ") {
                triggers += 1;
            } else {
                let v = &f.vib[VIBRATIONS.iter().position(|v| v.key == name).unwrap_or_else(|| panic!("a vibration the game does not know: {name}"))];
                assert_eq!(Some(v.strength.to_string()), value("strength"), "{name}");
                vibs += 1;
            }
        }
        eprintln!("{vibs} vibrations, {sounds} sounds, {triggers} triggers: each read as written");
    }

    /// SH Studio's copy of the feel as it plays: every line as written (a sound's line on the controller's speaker
    /// is on it, the radio's interference too), a part with no line plain; the settings' keys over it.
    #[test]
    fn the_playing_file() {
        let mut text = String::from("# The controller feel as the game plays it\n");
        for line in OWNER.lines() {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str("steel-pipe: style classic, strength 100, left 100, right 100, sharp 50, ring 80, light none, pulse 60\n");
        text.push_str("sound step-grass: speaker 0, feel 0, shape off, strength 100, tone 40, length 200, left 100, right 100\n");
        text.push_str("trigger hyper-blaster: pull off, start 2, give 5, force 5, kick 0, buzz 40, length 120\n");
        assert_eq!(Feel::of_playing_file(&text), Feel::owner());
        let mut f = Feel::of_playing_file(&format!("{text}sound radio-interference: speaker 100, feel 0, shape off # the radio\nsound step-metal: speaker 100, feel 40\nhammer: style haptic, strength 136, sharp 60, ring 287\nhandgun: strength 90\n"));
        assert_eq!((f.sound[sound("radio-interference")].speaker, f.sound[sound("step-metal")].speaker, f.sound[sound("step-metal")].feel), (100, 100, 40));
        assert_eq!((f.vib[key("hammer")].style, f.vib[key("hammer")].strength, f.vib[key("handgun")].strength), (Style::Haptic, 136, 90));
        assert!(f.table(true).iter().any(|(id, shares)| *id == SOUNDS[sound("radio-interference")].id && shares[0] == 1.0), "the radio's interference on the speaker");
        // The Options' Speaker row Off: nothing on the speaker, the grips' shares as tuned, a sound only the speaker
        // played left out (the radio's interference), a felt one kept (metal's footstep, felt at 40).
        let (on, off) = (f.table(true), f.table(false));
        assert!(off.iter().all(|(_, [speaker, _])| *speaker == 0.0));
        assert!(!off.iter().any(|(id, _)| *id == SOUNDS[sound("radio-interference")].id), "the radio's interference only on the speaker");
        assert!(off.contains(&(SOUNDS[sound("step-metal")].id, [0.0, 0.4])));
        let felt = |t: &[(u16, [f32; 2])]| t.iter().filter(|(_, s)| s[1] > 0.0).map(|(id, s)| (*id, s[1])).collect::<Vec<_>>();
        assert_eq!(felt(&on), felt(&off), "the grips' shares the same");
        // The footsteps that sound like metal and have no line of their own play metal's line.
        for (step, ground) in names::like().filter(|&(_, g)| g == sound("step-metal")) {
            assert_eq!(f.sound[step], f.sound[ground], "{}", SOUNDS[step].key);
            f.sound[step] = SoundFeel::OFF;
        }
        f.sound[sound("radio-interference")] = SoundFeel::OFF;
        f.sound[sound("step-metal")] = SoundFeel::OFF;
        f.vib[key("hammer")] = Feel::plain().vib[key("hammer")];
        f.vib[key("handgun")].strength = 120;
        assert_eq!(f, Feel::owner());
        let mut st = Settings::default();
        assert_eq!(Feel::from_studio(None, &st), Some(Feel::owner()), "no file: his built in");
        st.set("feel.handgun", "strength 70");
        assert_eq!(Feel::from_studio(Some(&text), &st).unwrap().vib[key("handgun")].strength, 70, "the settings' keys over the file");
        st.set("feel", "off");
        assert_eq!(Feel::from_studio(Some(&text), &st), None);
    }

    /// The later footsteps: in his file of today (no line for them) each plays its ground's line as he tuned it, so the
    /// first town street's (1388, by the bus) is felt; a line of its own wins; a settings' key on a ground carries to
    /// the steps that follow it, one on a step is its own.
    #[test]
    fn later_footsteps() {
        let id = |k: &str| SOUNDS[sound(k)].id;
        let his = "sound step-concrete: speaker 148, feel 117, shape tap, strength 10, tone 40, length 160, left 100, right 100
                   sound step-metal: speaker 122, feel 200, shape double-tap, strength 24, tone 40, length 200, left 100, right 100
                   sound step-floor-b: speaker 0, feel 40, shape off, strength 100, tone 40, length 200, left 100, right 100
";
        let f = Feel::of_playing_file(his);
        for (step, ground) in names::like() {
            assert_eq!(f.sound[step], f.sound[ground], "{}", SOUNDS[step].key);
        }
        assert_eq!((f.sound[sound("step-1388")].speaker, f.sound[sound("step-1388")].feel), (0, 40));
        assert_eq!(f.sound[sound("step-1346")].effect.form, Form::DoubleTap);
        assert!(f.table(true).contains(&(id("step-1388"), [0.0, 0.4])), "by the bus: felt as other floor B");
        assert!(f.table(true).contains(&(id("step-1543"), [1.22, 2.0])));
        let own = Feel::of_playing_file(&format!("{his}sound step-1388: speaker 50, feel 90, shape off
"));
        assert_eq!((own.sound[sound("step-1388")].speaker, own.sound[sound("step-1388")].feel), (50, 90));
        assert_eq!(own.sound[sound("step-1608")], own.sound[sound("step-floor-b")], "the others still follow");
        let mut st = Settings::default();
        st.set("feel.sound.step-floor-b", "feel 70");
        st.set("feel.sound.step-1600", "feel 10");
        let f = Feel::from_studio(Some(his), &st).unwrap();
        assert_eq!((f.sound[sound("step-1388")].feel, f.sound[sound("step-1600")].feel), (70, 10));
        assert_eq!(Feel::from_studio(None, &st).unwrap().sound[sound("step-1565")].feel, 70, "no file: the key carries");
    }

    /// His tuning: the guns and the knife Haptic with their lights, the rest the motors as before; his sounds on the
    /// controller, the radio's interference not; his three guns' R2 resisting, the Hyper Blaster's left.
    #[test]
    fn his_tuning() {
        let f = Feel::owner();
        let shotgun = f.vib[key("shotgun")];
        assert_eq!((shotgun.style, shotgun.strength, shotgun.left, shotgun.right, shotgun.sharp, shotgun.ring), (Style::Haptic, 153, 24, 100, 5, 150));
        assert_eq!((shotgun.light, shotgun.pulse), (Some([255, 170, 0]), 77));
        assert_eq!(f.vib[key("knife")].light, None);
        for k in ["steel-pipe", "grabbed", "hit", "heartbeat-60", "other"] {
            assert_eq!(f.vib[key(k)], Vib::PLAIN, "{k}");
        }
        assert_eq!((f.sound[sound("rifle")].speaker, f.sound[sound("rifle")].feel), (200, 140));
        let reload = f.sound[sound("handgun-reload")].effect;
        assert_eq!(reload, Effect { form: Form::Tap, strength: 130, tone: 61, length: 50, left: 47, right: 100 });
        assert_eq!(f.sound[sound("radio-interference")], SoundFeel::OFF);
        assert_eq!(f.sound[sound("radio-static")].speaker, 97);
        assert_eq!(f.trigger[1], Trigger { pull: Pull::Resist, start: 2, give: 5, force: 2, kick: 4, buzz: 40, length: 75 });
        assert_eq!(f.trigger[3], Trigger::NONE);
        let table = f.table(true);
        assert_eq!(table.len(), 9 + 4, "his nine and the menus' four");
        assert!(table.contains(&(1290, [2.0, 1.4])));
        assert!(table.contains(&(1293, [0.6, 0.0])));
        assert_eq!(f.effect(1285).map(|e| e.form), Some(Form::DoubleTap));
        assert_eq!(f.effect(1283), None);
    }

    /// The menus' touches: ours, under his tuning and under SH Studio's copy with no line for them (his file today);
    /// the touch alone (nothing on the speaker or in the grips); a line or a settings' key over them tunes them.
    #[test]
    fn the_menus() {
        let id = |k: &str| SOUNDS[sound(k)].id;
        let his_file = "sound handgun-reload: speaker 90, feel 91, shape tap, strength 130, tone 61, length 50, left 47, right 100\n";
        for f in [Feel::owner(), Feel::of_playing_file(his_file)] {
            let e = |k: &str| f.effect(id(k)).map(|e| (e.form, e.strength, e.tone, e.length));
            assert_eq!(e("menu-move"), Some((Form::Tap, 40, 65, 30)));
            assert_eq!(e("menu-confirm"), Some((Form::Tap, 90, 55, 60)));
            assert_eq!(e("menu-cancel"), Some((Form::Falling, 60, 40, 120)));
            assert_eq!(e("game-start"), Some((Form::Rising, 100, 50, 700)));
            for k in ["menu-move", "menu-confirm", "menu-cancel", "game-start"] {
                assert!(f.table(true).contains(&(id(k), [0.0, 0.0])), "{k}: its touch alone");
            }
        }
        assert_eq!((id("menu-move"), id("menu-confirm"), id("menu-cancel"), id("game-start")), (1305, 1307, 1306, 1281));
        let f = Feel::of_playing_file(&format!("{his_file}sound menu-move: strength 70\nsound game-start: shape off\n"));
        assert_eq!(f.effect(id("menu-move")).map(|e| (e.strength, e.tone)), Some((70, 65)));
        assert_eq!(f.effect(id("game-start")), None);
        assert!(!f.table(true).iter().any(|(s, _)| *s == id("game-start")), "off: not on the controller");
        let mut st = Settings::default();
        st.set("feel.sound.menu-cancel", "length 200");
        assert_eq!(Feel::from_studio(Some(his_file), &st).unwrap().effect(id("menu-cancel")).map(|e| e.length), Some(200));
        // Every sound's touch comes with its sound: his reload's, the empty clicks', the knife's swing and the menus'.
        let f = Feel::owner();
        let with: Vec<u16> = f.touches_with_sound().iter().map(|(s, _)| *s).collect();
        assert_eq!(with, {
            let mut v = ["handgun-reload", "handgun-empty", "shotgun-empty", "knife-swing", "menu-move", "menu-confirm", "menu-cancel", "game-start"].map(id).to_vec();
            v.sort_by_key(|s| SOUNDS.iter().position(|x| x.id == *s));
            v
        });
        assert!(f.touches_with_sound().iter().all(|(s, e)| f.effect(*s) == Some(*e)));
        let off = Feel::of_playing_file("sound game-start: shape off\n");
        assert!(!off.touches_with_sound().iter().any(|(s, _)| *s == id("game-start")), "off: no touch");
    }

    /// The settings' keys over his values: a field changed, the others kept; a bad value or an unknown key skipped;
    /// `feel=off` no feel.
    #[test]
    fn from_the_settings() {
        let dir = std::env::temp_dir().join(format!("feel-settings-{}", std::process::id()));
        let mut st = Settings::open(&dir.join("settings.txt"));
        assert_eq!(Feel::from_settings(&st), Some(Feel::owner()));
        st.set("feel.shotgun", "strength 90, light red, sharp lots");
        st.set("feel.sound.hurt", "feel 60, shape buzz");
        st.set("feel.trigger.hyper-blaster", "pull gun, kick 9");
        st.set("feel.nothing", "strength 1");
        let f = Feel::from_settings(&st).unwrap();
        let shotgun = f.vib[key("shotgun")];
        assert_eq!((shotgun.strength, shotgun.light, shotgun.sharp, shotgun.left), (90, Some([255, 0, 0]), 5, 24));
        assert_eq!((f.sound[sound("hurt")].feel, f.sound[sound("hurt")].effect.form), (60, Form::Buzz));
        assert_eq!((f.trigger[3].pull, f.trigger[3].kick), (Pull::Gun, 8));
        st.set("feel", "Off");
        assert_eq!(Feel::from_settings(&st), None);
    }

    /// Step by step: each motor's vibration with its feel; R2 the gun held's; a kick each time the game begins a gun's
    /// vibration (the first moment seen is none); nothing while the game's VIBRATION is OFF.
    #[test]
    fn follows_the_game() {
        let mut f = Follow::new(Feel::owner());
        let shotgun = key("shotgun");
        let m = names::Moment { on: true, parts: [None, None], begun: 4, last_begun: shotgun, gun: Some(1) };
        let first = f.step(m).unwrap();
        assert_eq!((first.kicks, first.r2, first.parts), (0, Some(f.feel.trigger[1]), [None, None]));
        let shot = f.step(names::Moment { parts: [Some(key("heartbeat-30")), Some(shotgun)], begun: 5, ..m }).unwrap();
        assert_eq!((shot.kicks, shot.kick), (1, Some(f.feel.trigger[1])));
        assert_eq!(shot.parts[1], Some(Part { id: shotgun, vib: f.feel.vib[shotgun] }));
        assert_eq!(shot.parts[0], Some(Part { id: key("heartbeat-30"), vib: Vib::PLAIN }));
        let beat = f.step(names::Moment { begun: 6, last_begun: key("heartbeat-30"), ..m }).unwrap();
        assert_eq!(beat.kicks, 1, "a heartbeat begun is no shot");
        assert_eq!(f.step(names::Moment { on: false, ..m }), None);
    }
}
