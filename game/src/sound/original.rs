// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound: Original's own copy of the driver's state, beside the game's (the owner's Sound row, Original). The game's
//! own copy (`World.songs`, `World.sound.voices`, the effects' voice book in `World.sound.requests`) plays on in both
//! settings and answers everything the game asks, so the game's state never depends on the setting. With Original,
//! each call the game makes into the driver is made again on this copy (`mirror`): the copy swapped in, the call made
//! with no mixer, the copy swapped out and every other part of the World as it was. This copy has the console's 24
//! voices and its own timer (`notes::exact`), and makes the samples.
//!
//! Its timer: a tick every 58,624 parts (76 1/3 samples), counted from the copy's start; a tick falling due while a
//! call of the game's that keeps the driver busy is in its middle is lost, as in Version 1. The main loop's calls of
//! a frame run from the frame's first sample, back to back; a frame's ticks at their own times.

use std::collections::HashMap;
use std::sync::Arc;

use engine::Services;

use super::SongPlayer;
use super::notes::exact::{self, BankWords, Exact, From, TICK, frame_start};
use super::notes::{Owner, Voices};
use super::requests::KeyOn;
use crate::World;

/// What Original needs from the disc beyond the records (the added set, `sound::original_set`), as the driver reads
/// it: where each kind of bank's sound data goes, and each bank's envelope words, sample starts and sound data.
#[derive(Debug, Default, PartialEq)]
pub struct SetData {
    pub places: [u32; 4],
    pub banks: HashMap<String, SetBank>,
    /// The echo's settings for the game's echo type, and its area's start word.
    pub echo: Option<(Vec<u16>, u16)>,
    /// The console's two tables a pitch is turned back into its note by.
    pub notes: Arc<super::original_set::NoteSteps>,
}

#[derive(Debug, Default, PartialEq)]
pub struct SetBank {
    /// By program, then tone.
    pub envelopes: Vec<Vec<[u16; 2]>>,
    /// Each sample's start inside the data, in bytes (sample 1 first).
    pub starts: Vec<u32>,
    pub data: Arc<[u8]>,
}

/// Original's copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Original {
    pub songs: SongPlayer,
    pub voices: Voices,
    pub voice_sounds: Vec<u16>,
    pub voice_pitches: Vec<u16>,
    pub key_on: KeyOn,
    pub set: Option<Arc<SetData>>,
}

/// The copy started fresh: the console's 24 voices, silent, its timer started now.
fn fresh(set: Option<Arc<SetData>>) -> Box<Original> {
    let mut voices = Voices::default();
    // A voice never played belongs to the first song's first channel, as the console's memory starts at zero.
    voices.voices = vec![super::notes::Voice { owner: Owner::Song { song: 0, number: 0 }, ..Default::default() }; exact::VOICES];
    let mut x = Exact::default();
    if let Some(set) = &set {
        x.note_steps = set.notes.clone();
    }
    x.next_tick = Some(TICK);
    x.notes = std::env::var_os("SH_ORIGINAL_NOTES").map(|_| Vec::new());
    x.start_up();
    voices.exact = Some(Box::new(x));
    Box::new(Original { voices, voice_sounds: vec![0; exact::VOICES], voice_pitches: vec![0; exact::VOICES], set, ..Default::default() })
}

/// Original's copy started when it is not yet: from power-on in both settings, so a change of the Sound row in play finds
/// it where Version 1's would be (the lead's decision, Dec 12: its cost in Clear accepted), when Original's data set is
/// there (without it Clear plays); never again after a fault (`guarded`).
fn ensure(w: &mut World) {
    if w.sound.original.is_none() && !w.sound.original_failed && (w.sound.original_set.is_some() || forced()) {
        let set = w.sound.original_set.clone();
        match std::panic::catch_unwind(move || fresh(set)) {
            Ok(copy) => {
                w.sound.original = Some(copy);
                // Version 1's sound start: the driver started (`fresh`), then everything silenced, which sets every
                // voice's bend and pan to the middle (as proof P1's DRIVER_INIT).
                guarded(w, super::notes::silence_all_original);
            }
            Err(fault) => failed(w, &*fault),
        }
    }
}

/// Original is heard: its row on Original and its copy running (with its data set, no fault).
pub fn heard(w: &World) -> bool {
    w.sound_original && w.sound.original.is_some()
}

/// A fault in Original's copy: let go for good, the game goes on with Clear, the log says why.
fn failed(w: &mut World, fault: &(dyn std::any::Any + Send)) {
    let why = fault.downcast_ref::<&str>().map(|s| (*s).to_string()).or_else(|| fault.downcast_ref::<String>().cloned()).unwrap_or_else(|| "no words".into());
    w.sound.original = None;
    w.sound.original_failed = true;
    eprintln!("[sound] Original stopped: a fault in its copy ({why}); the game goes on with Clear");
}

/// Runs `work` with Original's copy swapped in (nothing without it). Whatever happens inside (an assert, a panic, a set
/// that reads wrong), the game's own parts go back: the work runs inside `catch_unwind` and the swap back comes after
/// it whatever it gave; only then is the copy put back, or, on a fault, let go for good (`failed`: the game goes on
/// with Clear, the device gets none of its samples, the drive's pacing ends).
fn guarded(w: &mut World, work: impl FnOnce(&mut World)) {
    ensure(w);
    let Some(mut o) = w.sound.original.take() else { return };
    let added = Added::before(w);
    #[cfg(any(test, debug_assertions))]
    let before = (w.sound.requests.clone(), w.sound.controller.clone());
    swap(w, &mut o);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(w)));
    swap(w, &mut o);
    added.cut_back(w);
    #[cfg(any(test, debug_assertions))]
    assert!(
        (&w.sound.requests, &w.sound.controller) == (&before.0, &before.1),
        "Original's copy wrote a part of the game's requests it does not swap and `Added` does not cut back"
    );
    match result {
        Ok(()) => w.sound.original = Some(o),
        Err(fault) => failed(w, &*fault),
    }
}

/// What the copy's work can write in the game's own requests and controller beyond the parts swapped (`swap`): the
/// sounds it starts are added to the line's recording (`keyed`, `played`, `played_at`) and to the controller's started
/// ones. Each is only ever added to, so each is cut back to its length before the work, and nothing else of them is
/// copied (a whole copy of the requests, the voice-line table among them, cost each of the many calls a frame its own
/// thousands of allocations). The tests and debug builds check nothing else was written (`guarded`).
struct Added {
    keyed: Option<usize>,
    played: usize,
    played_at: usize,
    started: usize,
}

impl Added {
    fn before(w: &World) -> Added {
        let r = &w.sound.requests;
        Added { keyed: r.keyed.as_ref().map(Vec::len), played: r.played.len(), played_at: r.played_at.len(), started: w.sound.controller.started.len() }
    }

    fn cut_back(&self, w: &mut World) {
        let r = &mut w.sound.requests;
        if let (Some(keyed), Some(n)) = (r.keyed.as_mut(), self.keyed) {
            keyed.truncate(n);
        }
        r.played.truncate(self.played);
        r.played_at.truncate(self.played_at);
        w.sound.controller.started.truncate(self.started);
    }
}

/// A check run's planted fault (SH_ORIGINAL_FAULT=<frame>, never the game's): Original's copy panics at that frame's end.
fn planted_fault(frame: u64) -> bool {
    static AT: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| std::env::var("SH_ORIGINAL_FAULT").ok().and_then(|v| v.parse().ok())) == Some(frame)
}

/// A check run's own switch (SH_SOUND_ORIGINAL=1): Original's copy runs beside the game's in a build with no settings
/// file (the rules-only check), to show the game's state is the same with it.
fn forced() -> bool {
    static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("SH_SOUND_ORIGINAL").is_ok_and(|v| v == "1"))
}

/// Original's data set read from its folder (None: absent, or not this set's version).
pub fn load_set(dir: &std::path::Path) -> Option<Arc<SetData>> {
    // A set that reads wrong (a fault while reading it) is no set: Clear plays, the log says why.
    match std::panic::catch_unwind(|| load_set_here(dir)) {
        Ok(set) => set,
        Err(_) => {
            eprintln!("[sound] Original's data set in {} reads wrong: Clear plays", dir.display());
            None
        }
    }
}

fn load_set_here(dir: &std::path::Path) -> Option<Arc<SetData>> {
    let set = super::original_set::load(dir)?;
    let banks = set
        .banks
        .into_iter()
        .map(|(name, b)| {
            let envelopes = b.programs.iter().map(|p| p.tones.iter().map(|t| t.envelope_words).collect()).collect();
            let starts = b.starts.iter().map(|s| s * 8).collect();
            (name, SetBank { envelopes, starts, data: b.data.into() })
        })
        .collect();
    let echo = set.echo.types.get(1).map(|t| (t.settings.to_vec(), t.area_start as u16));
    Some(Arc::new(SetData { places: set.places.by_kind, banks, echo, notes: Arc::new(set.notes) }))
}

/// Original's data set, handed over by the app. None: the set cannot be had (not made from the disc yet), so Original
/// cannot play and Clear plays: the Sound row stands at Clear and does not move (options.rs), and the player's choice
/// in the settings file is left as it is (settings.rs), for the next start that has the set.
pub fn give_set(w: &mut World, set: Option<Arc<SetData>>) {
    if set.is_none() {
        w.sound_original = false;
    }
    w.sound.original_set = set;
}

/// Whether Original can play: its data set is there.
pub fn can_play(w: &World) -> bool {
    w.sound.original_set.is_some()
}

/// Swaps Original's copy in (`in_`) or out.
fn swap(w: &mut World, o: &mut Original) {
    std::mem::swap(&mut w.songs, &mut o.songs);
    std::mem::swap(&mut w.sound.voices, &mut o.voices);
    std::mem::swap(&mut w.sound.requests.voice_sounds, &mut o.voice_sounds);
    std::mem::swap(&mut w.sound.requests.voice_pitches, &mut o.voice_pitches);
    std::mem::swap(&mut w.sound.requests.key_on, &mut o.key_on);
}

fn x(w: &mut World) -> &mut Exact {
    w.sound.voices.exact.as_deref_mut().expect("Original's copy swapped in")
}

/// Runs `f` on Original's copy, as the main loop's call it mirrors (`busy`: the call keeps the driver busy, so a tick
/// falling due in its middle is lost). Nothing without Original.
pub fn mirror(w: &mut World, services: &mut Services<'_>, busy: bool, f: impl FnMut(&mut World, &mut Services<'_>)) {
    mirror_at(w, services, busy, CALLS_FROM, f)
}

/// Where in its frame the game's first call into the driver lands; each later call of the frame after the earlier
/// one's own steps. Version 1's main loop wakes on the vertical blank at sample 26 and then does the frame's own work
/// before its calls: they land 26 to 99 samples in, by the scene (the café's median 41, the street's 55, the park's
/// 58). 38 places the most calls on Version 1's sample (work/sound-exact/driver/study: 15.5% exact, 22.8% within a
/// sample, at worst 35 samples off); no simple rule does better, as that work is the whole game's.
pub const CALLS_FROM: u64 = 38;
/// The same for a sound effect's start.
pub const EFFECT_FROM: u64 = CALLS_FROM;

/// As `mirror`, the call landing no earlier than sample `earliest` of its frame.
pub fn mirror_at(w: &mut World, services: &mut Services<'_>, busy: bool, earliest: u64, mut f: impl FnMut(&mut World, &mut Services<'_>)) {
    let mixer = services.mixer.take();
    guarded(w, |w| main_call(w, services, busy, earliest, &mut f));
    services.mixer = mixer;
}

/// `mirror_at`'s call, the copy swapped in.
fn main_call(w: &mut World, services: &mut Services<'_>, busy: bool, earliest: u64, f: &mut impl FnMut(&mut World, &mut Services<'_>)) {
    x(w).begin_main_at(earliest);
    let at = x(w).now;
    run_due(w, services, at);
    x(w).begin_main_at(earliest);
    let began = x(w).now;
    // A busy call's tick is lost (`busy_spans`); the others' are taken inside them.
    let due = x(w).next_tick.filter(|&d| !busy && d >= began && d < began + CALL_REACH && line_up().is_none() && !x(w).stuck_busy);
    match due {
        Some(due) => {
            // The call runs once; a step setting a voice's volumes stops for the tick where it falls due, the tick
            // runs there and the step goes on (`tick_in_step`). A tick falling due in another step comes after the
            // call (the game's own calls of that kind are few: a playing effect's change).
            let e = x(w);
            e.pause_due = Some(due);
            e.tick_in_call = Some(TickInCall { number: e.ticks, count: None, runs: true, due: Some(due) });
            f(w, services);
            let e = x(w);
            e.pause_due = None;
            e.tick_in_call = None;
            e.tick_taken_at = None;
        }
        None => f(w, services),
    }
    let e = x(w);
    e.end_main();
    if busy && e.now > began {
        e.busy_spans.push((began, e.now));
    }
    // A busy call that ends clears the busy mark a key-on of a tone with no sound left set (its own start may set it
    // again: `stuck_busy` is set after this point only by a call's own early return).
    if busy && !e.stuck_now {
        e.stuck_busy = false;
    }
    e.stuck_now = false;
}

/// How far a call of the game's that is not busy can reach past its start (parts): a tick falling due within it may
/// come in its middle (the longest, a channel's volume sent to all 24 voices, takes some 26 samples).
const CALL_REACH: u64 = 32 * exact::PARTS;

/// One tick at part `began` (taken there), number `number`; where it ended and where it last stopped (the main
/// loop's own time and stop are put back after it).
fn tick_at(w: &mut World, services: &mut Services<'_>, began: u64, number: u64) -> (u64, u64) {
    let e = x(w);
    let saved = (e.now, e.stopped_at(), e.from);
    e.now = began;
    e.stop_here();
    e.from = From::Tick { number, began };
    super::notes::tick_once(w, services);
    let e = x(w);
    let end = (e.now, e.stopped_at());
    e.now = saved.0;
    e.restore_stop(saved.1);
    e.from = saved.2;
    end
}

/// A music tick falling due inside a call of the game's: its number, the slower updates' count to give it (the check's
/// line-up: Version 1's own), and whether it does its work (not when the driver is busy: then it only takes no time).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickInCall {
    pub number: u64,
    pub count: Option<i32>,
    pub runs: bool,
    /// The live game's own timer: the tick falls due at this part, and taking it moves the timer on.
    pub due: Option<u64>,
}

/// A call of the game's (`f`, from the main loop's place as it stands) with a music tick falling due at part `due`
/// in its middle, taken as the console takes it: at the call's first stop at or after `due`. The call is first run
/// ahead on a copy to find that stop. When it falls in a step that can stop for it (a voice's volumes: the songs'
/// volume changes), the call runs once and that step stops there, the tick runs, and the step goes on with the driver's
/// single settings record as the tick left it, the call keeping the choices it made before. Elsewhere the call's words
/// before that stop are said before the tick, the tick runs, and the call is made again after it, its words from that
/// stop on (its time on by the tick's, the record as the tick left it). A call that ends before `due` has the tick
/// after it.
pub fn call_taking_tick(w: &mut World, services: &mut Services<'_>, due: u64, others: Vec<(u64, u64, u64, bool)>, tick: TickInCall, f: &mut dyn FnMut(&mut World, &mut Services<'_>)) {
    let made = std::mem::take(&mut x(w).made);
    let made_before = made.len();
    let saved = (w.songs.clone(), w.sound.voices.clone(), w.sound.requests.clone(), w.sound.controller.clone());
    x(w).made = made;
    let (now, stopped, from) = {
        let e = x(w);
        (e.now, e.stopped_at(), e.from)
    };
    let e = x(w);
    e.capture = Some((due, None, Vec::new()));
    e.capture_pausable = false;
    e.interrupted_by(others.clone());
    f(w, services);
    let e = x(w);
    let pausable = e.capture_pausable;
    let Some((_, Some(at), words)) = e.capture.take() else {
        e.interrupted_by(Vec::new());
        if tick.runs {
            run_tick(w, services, due, tick);
        }
        return;
    };
    // The samples the run ahead made are made again.
    let mut made = std::mem::take(&mut x(w).made);
    made.truncate(made_before);
    w.songs = saved.0;
    w.sound.voices = saved.1;
    w.sound.requests = saved.2;
    w.sound.controller = saved.3;
    x(w).made = made;
    let e = x(w);
    if pausable && tick.runs {
        e.now = now;
        e.restore_stop(stopped);
        e.from = from;
        e.interrupted_by(others);
        e.pause_due = Some(due);
        e.tick_in_call = Some(tick);
        f(w, services);
        let e = x(w);
        e.pause_due = None;
        e.interrupted_by(Vec::new());
        if let Some(t) = e.tick_in_call.take() {
            let at = e.tick_taken_at.take().unwrap_or(due.max(e.now));
            run_tick(w, services, at, t);
        }
        x(w).tick_taken_at = None;
        return;
    }
    e.put_words(words);
    e.record_fillings(true);
    let (ran, (end, end_stop)) = if tick.runs { (true, run_tick(w, services, at, tick)) } else { (false, (at, at)) };
    let e = x(w);
    e.record_fillings(false);
    let (after, last) = (end.max(at), end_stop.max(at));
    let by = if ran { after - at } else { 0 };
    let mut taken = others;
    taken.push((at, by, if ran { last - at } else { 0 }, ran));
    taken.sort_by_key(|t| t.0);
    e.interrupted_by(taken);
    e.mute_before = Some(at);
    e.now = now;
    e.restore_stop(stopped);
    e.from = from;
    f(w, services);
    let e = x(w);
    e.mute_before = None;
    e.tick_taken_at = None;
    e.interrupted_by(Vec::new());
}

/// A step stopped for a tick in its middle: the tick runs now, from where it was taken, and the step's time goes on
/// from the tick's end, what it says next landing where the tick last stopped.
pub fn tick_in_step(w: &mut World, services: &mut Services<'_>) {
    let Some(e) = w.sound.voices.exact.as_deref_mut() else { return };
    let Some(at) = e.tick_taken_at.take() else { return };
    let Some(t) = e.tick_in_call.take() else { return };
    let from = e.from;
    if let Some(due) = t.due {
        e.next_tick = Some(lined_up(t.number + 1).unwrap_or(due + TICK));
        e.ticks += 1;
    }
    if let Some(count) = t.count {
        w.sound.voices.ticks = count;
    }
    let e = x(w);
    e.now = at;
    e.stop_here();
    e.from = From::Tick { number: t.number, began: at };
    super::notes::tick_once(w, services);
    let e = x(w);
    e.from = from;
}

/// One tick at part `at`, as `tick` says.
fn run_tick(w: &mut World, services: &mut Services<'_>, at: u64, tick: TickInCall) -> (u64, u64) {
    if let Some(count) = tick.count {
        w.sound.voices.ticks = count;
    }
    tick_at(w, services, at, tick.number)
}


/// The frame's head: its first 26 samples, where the console's main loop waits for the picture's blank with the
/// music timer's interrupt held back. A tick falling due there is taken at the head's end; the next keeps its own
/// spacing from when it fell due (Version 1: 99.4% of its late ticks are those; the rest follow the frame's own work,
/// not ported; work/sound-exact/study-zero/REPORT.md 1.2).
pub const HEAD: u64 = 26;

/// Where a tick falling due at part `due` is taken.
fn taken_at(due: u64) -> u64 {
    let head_end = frame_start(exact::frame_of(due)) + HEAD * exact::PARTS;
    due.max(head_end)
}

/// Changes Original's copy of the driver's state alone, with no sound step (a value the next tick reads).
pub fn mirror_state(w: &mut World, f: impl FnOnce(&mut World)) {
    guarded(w, f);
}

/// The master volumes (0-127 a side), as the game sets them: direct, `<< 7`.
pub fn master(w: &mut World, services: &mut Services<'_>, left: i16, right: i16) {
    mirror(w, services, false, |w, _| x(w).master((left as u16) << 7, (right as u16) << 7));
}

/// The ticks falling due before `until` (parts), each at its time; one falling in a busy call is lost. First the
/// stream's sectors coming before the frame's end are said, each on its sample (`sound::drive`).
fn run_due(w: &mut World, services: &mut Services<'_>, until: u64) {
    stream_due(w);
    loop {
        let e = x(w);
        let Some(due) = e.next_tick.filter(|&t| t < until) else { break };
        let number = e.ticks;
        e.next_tick = Some(lined_up(number + 1).unwrap_or(due + TICK));
        if let Some(count) = lined_up_count(number) {
            w.sound.voices.ticks = count;
        }
        let e = x(w);
        e.ticks += 1;
        if e.stuck_busy || e.busy_spans.iter().any(|&(a, b)| a <= due && due < b) {
            e.lost_ticks += 1;
            continue;
        }
        let saved = (e.now, e.stopped_at(), e.from);
        let began = if line_up().is_some() { due } else { taken_at(due) };
        e.now = began;
        e.stop_here();
        e.from = From::Tick { number, began };
        super::notes::tick_once(w, services);
        let e = x(w);
        e.now = saved.0;
        e.restore_stop(saved.1);
        e.from = saved.2;
    }
}

/// The frame's end (each frame, after the game's own ticks): with Original, its copy started if it is not yet, the
/// ticks of the frame run, the samples made up to the frame's end.
pub fn frame_end(w: &mut World, services: &mut Services<'_>) {
    let mixer = services.mixer.take();
    guarded(w, |w| frame_end_here(w, services));
    services.mixer = mixer;
}

/// `frame_end`'s work, the copy swapped in.
fn frame_end_here(w: &mut World, services: &mut Services<'_>) {
    if planted_fault(x(w).frame) {
        panic!("a planted fault, SH_ORIGINAL_FAULT");
    }
    let end = frame_start(x(w).frame + 1);
    run_due(w, services, end);
    let e = x(w);
    e.reach(end / exact::PARTS);
    e.busy_spans.clear();
    e.frame += 1;
    // Samples nobody takes are kept for a minute or two at most (a run that keeps them all asks: SH_ORIGINAL_KEEP).
    if e.made.len() > 2 * 44_100 * 60 && std::env::var_os("SH_ORIGINAL_KEEP").is_none() {
        let extra = e.made.len() - 44_100 * 60;
        e.made.drain(..extra);
    }
}

/// Bank `kind` closed in Original's copy.
pub fn bank_closed(w: &mut World, services: &mut Services<'_>, kind: usize) {
    mirror(w, services, false, |w, _| {
        if let Some(bank) = w.sound.voices.banks.get_mut(kind) {
            *bank = None;
        }
        if let Some(b) = x(w).banks.get_mut(kind) {
            *b = None;
        }
    });
}

/// Bank `bank` (record `name`) opened as kind `kind` in Original's copy: its sound data loaded where the game puts
/// that kind's.
pub fn bank_opened(w: &mut World, services: &mut Services<'_>, kind: usize, bank: &super::notes::Bank, name: Option<&str>) {
    let set = w.sound.original.as_ref().and_then(|o| o.set.clone());
    mirror(w, services, false, |w, _| open_bank_here(w, kind, bank, name, set.as_deref()));
}

/// Bank `bank` opened as kind `kind` in the copy swapped in: its words from the set, its sound data loaded.
pub fn open_bank_here(w: &mut World, kind: usize, bank: &super::notes::Bank, name: Option<&str>, set: Option<&SetData>) {
    w.sound.voices.open_bank(kind, bank.clone());
    let words = set.and_then(|s| {
        let b = s.banks.get(name?.trim_start_matches("banks/"))?;
        Some((s.places.get(kind).copied().unwrap_or(0), b))
    });
    let e = x(w);
    if e.banks.len() <= kind {
        e.banks.resize(kind + 1, None);
    }
    e.banks[kind] = words.map(|(place, b)| BankWords {
        place,
        envelopes: b.envelopes.clone(),
        saved: b.envelopes.clone(),
        starts: b.starts.clone(),
    });
    if let Some((place, b)) = words {
        e.load(place, &b.data);
    }
}

/// The samples Original made since the last call, at 44,100 (none without Original).
pub fn take_samples(w: &mut World) -> Vec<[i16; 2]> {
    w.sound.original.as_mut().and_then(|o| o.voices.exact.as_mut()).map(|x| x.take_made()).unwrap_or_default()
}

/// What Original said since the last call, for the comparison (kept only with SH_ORIGINAL_NOTES).
pub fn take_notes(w: &mut World) -> Vec<exact::Noted> {
    w.sound.original.as_mut().and_then(|o| o.voices.exact.as_mut()).and_then(|x| x.notes.as_mut()).map(std::mem::take).unwrap_or_default()
}

/// Ticks run and lost so far.
pub fn ticks(w: &World) -> (u64, u64) {
    w.sound.original.as_ref().and_then(|o| o.voices.exact.as_ref()).map_or((0, 0), |x| (x.ticks, x.lost_ticks))
}

/// One sector of the stream (its 18 groups of 128 bytes of sound, its coding byte, its mix, muted), queued on sample
/// `at`, the sample it falls due by the stream's own clock, in its place among the words said (Original only; nothing
/// without Original).
pub fn stream_sector(w: &mut World, at: u64, coding: u8, data: Arc<[u8]>, mix: [u8; 4], muted: bool) {
    on_copy(w, |x| x.say_in_order(at, engine_sound_exact::Command::StreamSector { coding, data, mix, muted }, || format!("stream sector {coding:02X}")));
}

/// `work` on Original's copy where it stands (not swapped in), a fault in it as in `guarded`.
fn on_copy(w: &mut World, work: impl FnOnce(&mut Exact)) {
    let Some(x) = w.sound.original.as_mut().and_then(|o| o.voices.exact.as_deref_mut()) else { return };
    if let Err(fault) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(x))) {
        failed(w, &*fault);
    }
}

/// The stream's decoder starts again (a new read, seek or pause of the drive), on sample `at`.
pub fn stream_restart(w: &mut World, at: u64) {
    on_copy(w, |x| x.say_in_order(at, engine_sound_exact::Command::StreamRestart, || "stream restart".to_string()));
}

/// The stream's sectors coming before the frame's end said, each on its sample (Original's copy swapped in).
fn stream_due(w: &mut World) {
    let end = frame_start(x(w).frame + 1);
    for (at, coding, data, mix) in w.sound.drive.due(end) {
        x(w).say_in_order(at / exact::PARTS, engine_sound_exact::Command::StreamSector { coding, data, mix, muted: false }, || {
            format!("stream sector {coding:02X} due {at}")
        });
    }
}

/// The part the main loop's work has reached in the current frame, where a call of the game's lands now: no earlier
/// than its calls' place in the frame (`CALLS_FROM`; Original only).
pub fn main_part(w: &World) -> Option<u64> {
    let x = w.sound.original.as_ref().and_then(|o| o.voices.exact.as_ref())?;
    Some(x.main_part().max(frame_start(x.frame) + CALLS_FROM * exact::PARTS))
}

/// The stream's volumes (the game's voice-line volume as the console's words: `<< 8`), as a call of the game's main
/// loop.
pub fn stream_volume(w: &mut World, services: &mut Services<'_>, left: i16, right: i16) {
    mirror(w, services, false, |w, _| x(w).stream_volume(left, right));
}

/// The stream heard or not (the switches' bit 0), as a call of the game's main loop.
pub fn stream_heard(w: &mut World, services: &mut Services<'_>, on: bool) {
    mirror(w, services, false, |w, _| x(w).stream_heard(on));
}

/// The sample the main loop's calls have reached in the current frame (Original only).
pub fn main_sample(w: &World) -> Option<u64> {
    w.sound.original.as_ref().and_then(|o| o.voices.exact.as_ref()).map(|x| x.main_sample())
}

/// The game's echo type set (the game asks for type 1): its work area and its 32 settings, as a call of the game's
/// main loop, and the echo writing its memory.
pub fn echo_type(w: &mut World, services: &mut Services<'_>) {
    let Some(echo) = w.sound.original.as_ref().and_then(|o| o.set.as_ref()).and_then(|s| s.echo.clone()) else { return };
    mirror(w, services, false, |w, _| {
        let e = x(w);
        set_echo_type(e, &echo);
        clear_echo_area(e, echo.1);
    });
}

/// The echo's depth (0-127 a side, the console's word `<< 8`), as a call of the game's main loop.
pub fn echo_depth(w: &mut World, services: &mut Services<'_>, left: i16, right: i16) {
    mirror(w, services, false, |w, _| {
        let e = x(w);
        e.say_now(engine_sound_exact::Command::EchoVolume { side: 0, level: left << 8 });
        e.say_now(engine_sound_exact::Command::EchoVolume { side: 1, level: right << 8 });
    });
}

/// The check's line-up (SH_ORIGINAL_TICKS, a comparison run only, never the game's): from our tick N0 on, each tick at
/// Version 1's own tick time, moved by a whole number of frames, and the slower updates' count set to Version 1's at
/// N0; what is then compared is the driver's own pacing and words, not the timer's phase. "FILE,D,F0,S,N0": Version
/// 1's ticks (ticks.py's file: index, entry part), our tick n = its tick n + D, its fields F0 ahead of our frames,
/// its slower update at its tick S.
struct LineUp {
    entries: HashMap<u64, u64>,
    d: u64,
    shift: u64,
    slow: u64,
    n0: u64,
}

fn line_up() -> Option<&'static LineUp> {
    static LINE_UP: std::sync::OnceLock<Option<LineUp>> = std::sync::OnceLock::new();
    LINE_UP
        .get_or_init(|| {
            let spec = std::env::var("SH_ORIGINAL_TICKS").ok()?;
            let p: Vec<&str> = spec.split(',').collect();
            let num = |i: usize| p.get(i).and_then(|s| s.parse::<u64>().ok());
            let text = std::fs::read_to_string(p.first()?).ok()?;
            let entries = text
                .lines()
                .filter_map(|l| {
                    let mut f = l.split(' ');
                    Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?))
                })
                .collect();
            Some(LineUp { entries, d: num(1)?, shift: frame_start(num(2)?), slow: num(3)?, n0: num(4)? })
        })
        .as_ref()
}

/// Our tick `number`'s time by the line-up, if it is lined up.
fn lined_up(number: u64) -> Option<u64> {
    let l = line_up()?;
    (number >= l.n0).then(|| l.entries.get(&(number + l.d)).map(|e| e - l.shift)).flatten()
}

/// The slower updates' count at our tick `number` when the line-up starts there.
fn lined_up_count(number: u64) -> Option<i32> {
    let l = line_up()?;
    (number == l.n0).then(|| {
        let ahead = (l.slow + 11 * 1000 - (number + l.d)) % 11;
        11 - ahead as i32
    })
}

// ---- Proof P1 (a check run's own entry, never the game's): Version 1's calls into its driver fed to Original's own
// driver and renderer, each at its own time; the ticks at Version 1's own tick times. ----

/// Original's copy swapped in for good (the game's own copy set aside), its own timer off: the check gives the ticks.
pub fn replay_begin(w: &mut World) {
    w.sound_original = true;
    ensure(w);
    let Some(mut o) = w.sound.original.take() else { return };
    swap(w, &mut o);
    x(w).next_tick = None;
}

/// What the driver says next lands from part `at` on, as the main loop's call; its last stop before the call at part
/// `stopped` (where the main loop last waited).
pub fn replay_main_at(w: &mut World, at: u64, stopped: u64) {
    let e = x(w);
    e.now = at;
    e.restore_stop(stopped);
    e.from = From::Main { frame: e.frame, began: at };
}

/// One tick of the music at part `at`.
pub fn replay_tick(w: &mut World, services: &mut Services<'_>, at: u64, number: u64) {
    let e = x(w);
    e.now = at;
    e.stop_here();
    e.from = From::Tick { number, began: at };
    e.ticks += 1;
    super::notes::tick_once(w, services);
}

/// Stream pairs (already decoded, after the drive's mix) queued on sample `at`.
pub fn replay_pairs(w: &mut World, at: u64, pairs: Vec<[i16; 2]>) {
    x(w).say_at(at, engine_sound_exact::Command::StreamPairs { pairs: pairs.into() }, || "stream pairs".to_string());
}

/// A word another part of the console's side said (not the driver's: the drive's own start), on sample `at`.
pub fn replay_other(w: &mut World, at: u64, command: engine_sound_exact::Command) {
    let text = format!("{command:?}");
    x(w).say_at(at, command, || text);
}

/// The samples made up to sample `until`, taken.
pub fn replay_end(w: &mut World, until: u64) -> Vec<[i16; 2]> {
    let e = x(w);
    e.reach(until);
    e.take_made()
}

/// The driver's copy in use (for the check's own calls into it).
pub fn replay_exact(w: &mut World) -> &mut Exact {
    x(w)
}

/// A song record as the game reads it (its events, then its envelope changes).
#[derive(Default)]
struct SongFile {
    song: crate::data::Song,
    changes: super::notes::EnvelopeChanges,
}

impl engine::named::Named for SongFile {
    fn visit(&mut self, v: &mut dyn engine::named::Visitor) {
        self.song.visit(v);
        self.changes.visit(v);
    }
}

impl engine::named::Record for SongFile {
    const KIND: &'static str = "songs";
}

/// Song record `name` (from `records`) opened in the copy swapped in on bank `bank`, with its envelope changes; its
/// number among the songs.
pub fn replay_open_song(w: &mut World, records: &std::path::Path, name: &str, bank: i32) -> Option<usize> {
    let file: SongFile = match engine::named::read_record(records, name.trim_start_matches("songs/")) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("[original] {name}: {e}");
            return None;
        }
    };
    let n = w.songs.songs.open(&file.song, bank) as usize;
    let changes = &mut w.sound.voices.envelope_changes;
    if changes.len() <= n {
        changes.resize(n + 1, Vec::new());
    }
    changes[n] = file.changes.envelope_changes;
    Some(n)
}

/// Bank record `name` (from `records`) opened as kind `kind` in the copy swapped in, with the set's words; its sound
/// data comes with `replay_bank_send`, as the game sends it.
pub fn replay_open_bank(w: &mut World, records: &std::path::Path, name: &str, kind: usize) -> bool {
    let bank = match engine::named::read_record::<super::notes::Bank>(records, name.trim_start_matches("banks/")) {
        Ok(bank) => bank,
        Err(e) => {
            eprintln!("[original] {name}: {e}");
            return false;
        }
    };
    let set = w.sound.original_set.clone();
    let Some(set) = set.as_deref() else { return false };
    w.sound.voices.open_bank(kind, bank);
    let words = set.banks.get(name.trim_start_matches("banks/")).map(|b| BankWords {
        place: set.places.get(kind).copied().unwrap_or(0),
        envelopes: b.envelopes.clone(),
        saved: b.envelopes.clone(),
        starts: b.starts.clone(),
    });
    let e = x(w);
    if e.banks.len() <= kind {
        e.banks.resize(kind + 1, None);
    }
    e.banks[kind] = words;
    true
}

/// `size` bytes of bank `name`'s sound data from `from` on sent to its place (kind `kind`'s).
pub fn replay_bank_send(w: &mut World, name: &str, kind: usize, from: usize, size: usize) {
    let Some(set) = w.sound.original_set.clone() else { return };
    let Some(b) = set.banks.get(name.trim_start_matches("banks/")) else { return };
    let place = set.places.get(kind).copied().unwrap_or(0);
    let end = (from + size).min(b.data.len());
    if from < end {
        x(w).load(place + from as u32, &b.data[from..end]);
    }
}

/// The echo type the game sets (type 1's area and 32 settings, from the set).
pub fn replay_echo_type(w: &mut World) {
    let Some(echo) = w.sound.original_set.as_ref().and_then(|s| s.echo.clone()) else { return };
    set_echo_type(x(w), &echo);
}

/// The echo's type set as the console's library sets it: the echo stops writing its memory, its volumes to nothing,
/// its 32 settings and its area, then it writes its memory again (its depth comes after, by itself).
fn set_echo_type(e: &mut Exact, echo: &(Vec<u16>, u16)) {
    let off = e.switches & !0x80;
    e.say_word(engine_sound_exact::Command::Switches { word: off });
    e.say_word(engine_sound_exact::Command::EchoVolume { side: 0, level: 0 });
    e.say_word(engine_sound_exact::Command::EchoVolume { side: 1, level: 0 });
    for (index, &value) in echo.0.iter().enumerate() {
        e.say_word(engine_sound_exact::Command::EchoSetting { index: index as u8, value });
    }
    e.say_word(engine_sound_exact::Command::EchoArea { at: echo.1 });
    let on = e.switches | 0x80;
    e.say_word(engine_sound_exact::Command::Switches { word: on });
}

/// The echo's area cleared (from its start to the memory's end), as the game asks at its sound's start.
fn clear_echo_area(e: &mut Exact, area: u16) {
    let from = u32::from(area) * 8;
    let bytes = vec![0u8; (0x8_0000u32.saturating_sub(from)) as usize];
    e.load(from, &bytes);
}

/// A switch of the switches word set or cleared (`bit`), as said.
pub fn replay_switch(w: &mut World, bit: u16, on: bool) {
    let e = x(w);
    let word = if on { e.switches | bit } else { e.switches & !bit };
    e.say_word(engine_sound_exact::Command::Switches { word });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::GameData;

    fn with_services<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(std::path::Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(std::path::Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut s = Services { pace: &mut pace, loads: &mut loads, canvas: &mut canvas, textures: &mut textures, scene: &mut scene, mixer: None, settings: &mut settings, saves: &mut saves };
        f(&mut s)
    }

    /// A world with Original's copy heard and bank 1 open in it: its program 0 a tone with a sample, program 1 a tone
    /// with none, each covering notes 0 to 127, program 2 a tone with a sample covering up to 159 (as one on the disc).
    /// Sounds 1281 and 1283 play program 0, 1282 program 1.
    fn copy_world(s: &mut Services<'_>) -> World {
        use crate::data::SoundEffect;
        use crate::sound::notes::{Bank, Program, Tone};
        let mut data = GameData::default();
        let effect = |program| SoundEffect { tone: 0, bank: 1, program, note: 60, volume_offset: 0 };
        data.sound_effects = vec![SoundEffect::default(), effect(0), effect(1), effect(0)];
        let mut w = World::new(Arc::new(data));
        w.sound_original = true;
        w.sound.original_set = Some(Arc::new(SetData::default()));
        let tone = |sample, highest| Tone { sample, lowest: 0, highest, volume: 127, pan: 64, ..Default::default() };
        let program = |sample, highest| Program { volume: 127, pan: 64, tones: vec![tone(sample, highest)] };
        let bank = Bank { volume: 127, pan: 64, programs: vec![program(1, 127), program(0, 127), program(1, 159)], sounds: Vec::new() };
        bank_opened(&mut w, s, 1, &bank, None);
        w
    }

    fn copy(w: &World) -> &Original {
        w.sound.original.as_deref().expect("Original's copy")
    }

    fn copy_x(w: &mut World) -> &mut Exact {
        w.sound.original.as_deref_mut().and_then(|o| o.voices.exact.as_deref_mut()).expect("Original's copy")
    }

    /// Version 1's sound start runs the driver's start and then silences everything, which sets every voice's bend
    /// (as used and as at its key-on) and pan to the middle: the copy starts the same (as proof P1's DRIVER_INIT).
    #[test]
    fn the_copy_starts_as_version_1s_sound_start() {
        let mut w = World::new(Arc::new(GameData::default()));
        w.sound.original_set = Some(Arc::new(SetData::default()));
        mirror_state(&mut w, |_| {});
        let voices = &copy(&w).voices.voices;
        assert_eq!(voices.len(), exact::VOICES);
        assert!(voices.iter().all(|v| (v.bend_used, v.bend_at_key_on, v.pan, v.playing) == (64, 64, 64, 0)), "{:?}", voices[0]);
    }

    /// A pitched effect on a tone with no sample: Version 1's key_on_tone clears the driver's busy mark at its end, so
    /// the music's ticks go on; only the radio's own key-on (a voice of its own) leaves it set, every tick then lost.
    #[test]
    fn a_pitched_effect_on_a_tone_with_no_sample_leaves_the_driver_free() {
        with_services(|s| {
            let mut w = copy_world(s);
            crate::sound::requests::play_with_pitch(&mut w, s, 1282, 0, 0, 10);
            assert!(!copy_x(&mut w).stuck_busy, "not left busy");
            for _ in 0..10 {
                frame_end(&mut w, s);
            }
            let (run, lost) = ticks(&w);
            assert!(run > 50 && lost == 0, "{run} ticks, {lost} lost");
            let t = crate::sound::notes::ToneNote { bank: 1, program: 1, tone: 0, note: 60, fine: 0 };
            mirror(&mut w, s, true, |w, s| {
                crate::sound::notes::key_on_voice(w, s, crate::sound::notes::RADIO_VOICES[0], t, 100, 100);
            });
            assert!(copy_x(&mut w).stuck_busy, "the radio's key-on leaves it busy");
            frame_end(&mut w, s);
            assert!(ticks(&w).1 > 0, "its ticks lost");
        });
    }

    /// The console's 24 voices all taken: a sound whose tone covers its note finds no voice, and Version 1 keeps no
    /// voice for it (its key-on gives -1); the left volume stands for the voice only when no tone covers the note.
    #[test]
    fn no_voice_free_is_no_voice() {
        with_services(|s| {
            let mut w = copy_world(s);
            use crate::sound::notes::KeyedOn;
            // A note past 127 on a tone whose range holds it: Version 1 looks for a voice, and its key-on of the tone
            // gives -1 (none played).
            let past = crate::sound::notes::DirectNote { bank: 1, program: 2, note: 130, left: 5, right: 5 };
            let mut got = None;
            mirror(&mut w, s, true, |w, s| got = Some(crate::sound::notes::direct_key_on(w, s, past)));
            assert_eq!(got, Some(KeyedOn::NoVoice));
            assert!(copy(&w).voices.voices.iter().all(|v| v.playing == 0), "nothing played");
            for _ in 0..exact::VOICES {
                crate::sound::requests::play(&mut w, s, 1281, 0, 0);
            }
            assert!(copy(&w).voices.voices.iter().all(|v| v.playing != 0), "every voice taken");
            crate::sound::requests::play(&mut w, s, 1283, 0, 0);
            let o = copy(&w);
            assert!(!o.voice_sounds.contains(&1283), "no voice kept for it: {:?}", o.voice_sounds);
            assert_eq!(o.key_on.voice, -1);
            let n = crate::sound::notes::DirectNote { bank: 1, program: 0, note: 60, left: 5, right: 5 };
            let mut got = Vec::new();
            mirror(&mut w, s, true, |w, s| got.push(crate::sound::notes::direct_key_on(w, s, n)));
            let beyond = crate::sound::notes::DirectNote { note: 128, ..n };
            mirror(&mut w, s, true, |w, s| got.push(crate::sound::notes::direct_key_on(w, s, beyond)));
            let empty = crate::sound::notes::DirectNote { program: 5, ..n };
            mirror(&mut w, s, true, |w, s| got.push(crate::sound::notes::direct_key_on(w, s, empty)));
            assert_eq!(got, [KeyedOn::NoVoice, KeyedOn::NoTone, KeyedOn::NoTone], "no voice; no tone covers 128; no such program");
            assert_eq!(got.iter().map(|k| k.voice_or(5)).collect::<Vec<_>>(), [-1, 5, 5]);
        });
    }

    /// The warm reset empties the copy's book of the sounds on its voices as the game's (Version 1 zeroes it), so an
    /// update for a sound let go by the warm boot finds no voice in either.
    #[test]
    fn the_warm_reset_empties_the_copys_voice_book() {
        with_services(|s| {
            let mut w = copy_world(s);
            crate::sound::requests::play(&mut w, s, 1281, 0, 0);
            assert!(copy(&w).voice_sounds.contains(&1281));
            w.sound.requests.started = true;
            crate::sound::requests::reset(&mut w, s);
            assert_eq!(copy(&w).voice_sounds, [0; exact::VOICES]);
        });
    }

    /// A call mirrored on the copy copies nothing of the game's requests (they hold the voice-line table and more): the
    /// same lists are there after it, and what the copy's work added to the line's recording and the controller's
    /// started sounds is cut back, the game's own kept.
    #[test]
    fn a_mirrored_call_copies_nothing_of_the_requests() {
        with_services(|s| {
            let mut w = copy_world(s);
            crate::sound::on_controller(&mut w, vec![(1281, [1.0, 1.0])]);
            let r = &mut w.sound.requests;
            r.tasks = vec![1, 2, 3];
            r.recording = true;
            r.keyed = Some(Vec::new());
            let tasks = w.sound.requests.tasks.as_ptr();
            crate::sound::requests::play_with_pitch(&mut w, s, 1281, 0, 0, 10);
            crate::sound::requests::play(&mut w, s, 1281, 0, 0);
            assert_eq!(w.sound.requests.tasks.as_ptr(), tasks, "the game's own list, not a copy");
            let r = &w.sound.requests;
            assert_eq!((r.played.as_slice(), r.keyed.as_ref().map(Vec::len)), ([1281, 1281].as_slice(), Some(1)), "the game's own");
            assert_eq!(w.sound.controller.started, [1281, 1281]);
        });
    }

    /// Days of play: the copy's clocks across frame 606,776 (where 64 bits ran out, 2 h 49 min in) and 30 and 300 days
    /// in, each frame its samples, each tick falling due counted, the calls of the game's landing in their frame.
    #[test]
    fn days_of_play() {
        with_services(|s| {
            // A day's frames: 59.817 a second (the frame is 263 x 3,413 samples over 53,693,175).
            let day: u64 = 24 * 3600 * 53_693_175 / (263 * 3_413);
            for start in [606_700, 30 * day, 300 * day] {
                let mut w = copy_world(s);
                frame_end(&mut w, s);
                copy_x(&mut w).as_if_played_to(start);
                let (ticks_before, made_before) = (ticks(&w).0, copy_x(&mut w).samples());
                let mut taken = 0;
                for n in start..start + 200 {
                    crate::sound::requests::play(&mut w, s, 1281, 0, 0);
                    master(&mut w, s, 100, 100);
                    let x = copy_x(&mut w);
                    assert!(x.main_at >= frame_start(n) && x.main_at < frame_start(n + 1), "frame {n}: the calls in their frame");
                    frame_end(&mut w, s);
                    taken += take_samples(&mut w).len() as u64;
                }
                let (from, to) = (frame_start(start), frame_start(start + 200));
                let made = copy_x(&mut w).samples() - made_before;
                assert_eq!(made, to / exact::PARTS - from / exact::PARTS, "from frame {start}: every frame's samples");
                assert!(taken >= made, "{taken} taken");
                let due = (to - 1) / TICK - (from - 1) / TICK;
                assert_eq!(ticks(&w).0 - ticks_before, due, "from frame {start}: every tick falling due");
            }
        });
    }

    /// A planted fault inside Original's copy (a panic while it is swapped in, its work half done): nothing escapes,
    /// the game's own parts are back as they were, the copy is let go for good (never started again) and Original is no
    /// longer heard; the same for a fault while it is made, and while a stream's sector is said to it.
    #[test]
    fn a_fault_in_the_copy_leaves_the_game_whole() {
        let mut w = World::new(Arc::new(GameData::default()));
        w.sound_original = true;
        w.sound.original_set = Some(Arc::new(SetData::default()));
        mirror_state(&mut w, |_| {});
        assert!(w.sound.original.is_some() && heard(&w), "the copy runs");
        // The game's own parts marked, so the copy's are told apart from them.
        w.songs.songs.open(&crate::data::Song::default(), 3);
        w.sound.requests.voice_sounds = vec![7; 3];
        let before = (w.songs.clone(), w.sound.voices.clone(), w.sound.requests.clone(), w.sound.controller.clone());
        mirror_state(&mut w, |w| {
            // Half the work done on the copy's parts, then the fault.
            w.sound.voices.voices.clear();
            w.sound.requests.voice_sounds.push(9);
            panic!("a planted fault");
        });
        assert_eq!((w.songs.clone(), w.sound.voices.clone(), w.sound.requests.clone(), w.sound.controller.clone()), before, "the game's own parts");
        assert!(w.sound.original.is_none() && w.sound.original_failed && !heard(&w), "let go, Clear heard");
        mirror_state(&mut w, |_| panic!("never run again"));
        assert!(w.sound.original.is_none(), "not started again");
        // A fault while the copy is made, and while a sector is said to it.
        let mut w = World::new(Arc::new(GameData::default()));
        w.sound.original_set = Some(Arc::new(SetData::default()));
        mirror_state(&mut w, |_| {});
        w.sound.original.as_mut().unwrap().voices.exact = None;
        stream_restart(&mut w, 0);
        assert!(w.sound.original.is_some(), "no copy's renderer: nothing said, no fault");
        mirror_state(&mut w, |w| drop(x(w)));
        assert!(w.sound.original_failed, "a copy without its renderer faults, and is let go");
    }
}
