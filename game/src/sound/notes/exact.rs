// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound: Original's side of the driver: the console's 24 voices as the game's driver uses them, each word it sets on
//! the sample Version 1 sets it, and the samples made from them (`engine_sound_exact::Renderer`, owned here, so what
//! the driver reads back is read at its own sample, as Version 1 reads it).
//!
//! The driver's pacing, ported as a rule in our own words (the owner's word of Nov 7: pacing the player hears stays,
//! as a simple timing rule). Time runs in parts, 768 a sample. The driver's own reckoning costs
//! no time; each of the sound steps it asks for takes so many parts, written beside each step below, and stops to look
//! at the time at fixed points of its work (once for each voice it goes through, and twice before it ends). What a
//! step says lands on the sample of the last such stop before it; a read is answered as of that sample too. So a
//! note's words land a few samples after its tick begins, later the more voices are looked at before a free one is
//! found: the small spread between the copies of a layered note that gives it its width.
//!
//! The steps (each one's costs in parts, in its order):
//! - setting a voice's words (`set`): 28; for each of the 24 voices 12, the chosen voice's fields, 8 and a stop (none
//!   after the last); then 18, a stop, 32, a stop, 50. Each field costs its test (pitch 4 + 6, the centre note 4 + 4,
//!   the note 4 + 4, the volumes 4 + 4 each, the start place 4 + 4, the loop place 4 + 6, the two envelope words
//!   4 + 8 each, the five envelope parts 4 + 4 each) and, when chosen, its own work (`field`).
//! - starting or letting go of voices (`key`): 10; to let go 12 + 18, the two halves said, 4, 4; to start 6 + 12 + 16,
//!   the two halves said, 4, 4.
//! - asking a voice's state (`state`): 8; for each voice before it 6 + 8 and a stop; at it 6 + 4 and a stop; 6; 22,
//!   its level read; 4; 2 more when started and silent; 4.
//! - starting a voice with its words (`start_with`): 10, its words set, 6, started, 8.
//! - the echo's voices (`echo_set`, `echo_get`): set: 10 + 18 + 4 + 22, then to add 12 + 28 (both halves said) and
//!   8 + 4, to take out 6 + 4 + 12 + 34 (both halves said) and 10 + 4, then 4 + 8; asked: 10 + 24 + 8.
//! - the master volumes (`master`): 12, then 6 + 4 + 10 + 12 + 4 + 4 + 8 for the left (said), 4 + 4 + 4 + 10 + 12 + 4
//!   + 4 + 8 for the right (said), and 8 for each of the eight settings not asked; 4.
//! - the stream's volumes (`stream_volume`): 12, 6, 4, 4, then for each side 8 + 10 (said), 8 for each of the six
//!   settings not asked, 4.
//! - reading a voice's words back (`read_back`): its walks, the pitch's note looked up in the console's two tables
//!   (`note_of`), written there.

use engine_sound_exact::{Command as Say, Renderer, Set, Stamped};

/// Parts of a sample: the console's clock runs 768 times a sample.
pub const PARTS: u64 = 768;
/// The song timer's period in parts: 7,328 counts of an eighth of the clock (76 1/3 samples, 577.73 ticks a second).
pub const TICK: u64 = 7_328 * 8;
/// The game's frame in parts: 263 lines of 3,413 picture-clock beats, at 53,693,175 a second (59.817 frames a
/// second), each second 44,100 samples of 768 parts.
const FRAME_NUMERATOR: u64 = 263 * 3_413 * 44_100 * PARTS;
const FRAME_DENOMINATOR: u64 = 53_693_175;
/// The voices.
pub const VOICES: usize = 24;
/// Where the sound's start puts the silent looping block every voice rests on (bytes).
const SILENT_BLOCK: u32 = 0x1000;

/// Where frame `n` begins, in parts: the first whole part at or after it.
/// (In twice the number size: `n` times the numerator passes a 64-bit number at frame 606,776, 2 h 49 min of play.)
pub fn frame_start(n: u64) -> u64 {
    (u128::from(n) * u128::from(FRAME_NUMERATOR)).div_ceil(u128::from(FRAME_DENOMINATOR)) as u64
}

/// The frame part `at` lies in (the last frame beginning at or before it).
pub fn frame_of(at: u64) -> u64 {
    let mut n = (u128::from(at) * u128::from(FRAME_DENOMINATOR) / u128::from(FRAME_NUMERATOR)) as u64;
    while frame_start(n + 1) <= at {
        n += 1;
    }
    while n > 0 && frame_start(n) > at {
        n -= 1;
    }
    n
}

#[cfg(test)]
mod long_play {
    use super::*;

    /// The frames' starts go on rising past where 64 bits ran out (frame 606,776), every frame as long as before it
    /// (to one part), and each part's frame is found at once, days of play in.
    #[test]
    fn frames_past_64_bits() {
        let frame = FRAME_NUMERATOR.div_ceil(FRAME_DENOMINATOR);
        for n in [0, 1, 606_774, 606_775, 606_776, 606_777, 5_000_000, 500_000_000] {
            let (a, b) = (frame_start(n), frame_start(n + 1));
            assert!(b > a && (b - a == frame || b - a == frame - 1), "frame {n}: {a} to {b}");
            assert_eq!(frame_of(a), n);
            assert_eq!(frame_of(b - 1), n);
            assert_eq!(frame_of(a + TICK), if a + TICK >= b { n + 1 } else { n });
        }
        assert_eq!(frame_start(606_775), 343_558_295_694, "as before the change");
    }
}

/// The fields a voice's words can set, as the driver chooses them.
pub mod field {
    pub const LEFT: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const LEFT_MODE: u32 = 0x4;
    pub const RIGHT_MODE: u32 = 0x8;
    pub const PITCH: u32 = 0x10;
    pub const START: u32 = 0x80;
    pub const ATTACK_MODE: u32 = 0x100;
    pub const LOOP: u32 = 0x1_0000;
    pub const ENVELOPE_FIRST: u32 = 0x2_0000;
    pub const ENVELOPE_SECOND: u32 = 0x4_0000;
    /// The volumes, their modes and the pitch (a volume or pitch change).
    pub const VOLUMES: u32 = LEFT | RIGHT | LEFT_MODE | RIGHT_MODE;
    /// The envelope's two words and its attack's curve.
    pub const ENVELOPE: u32 = ENVELOPE_FIRST | ENVELOPE_SECOND | ATTACK_MODE;
}

/// A voice's words to set (only the chosen fields are said).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub fields: u32,
    pub left: i16,
    pub right: i16,
    pub left_mode: u16,
    pub right_mode: u16,
    pub pitch: u16,
    /// Places in the sound memory, in bytes.
    pub start: u32,
    pub loop_at: u32,
    pub envelope: [u16; 2],
}

/// Where a word said came from, for the comparison: a tick (its number and the part it began at) or the main loop
/// (its frame and the part it began at).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Tick { number: u64, began: u64 },
    Main { frame: u64, began: u64 },
}

/// One word said, kept for the comparison (only when asked).
#[derive(Clone, Debug, PartialEq)]
pub struct Noted {
    pub from: From,
    /// The part the step stopped at last before it (what it lands on: that part's sample).
    pub at: u64,
    pub what: String,
}

/// A bank's words as the console holds them: where its sound data lies in the sound memory, each tone's two envelope
/// words (by program, then tone; a song's data entries change them, `saved` keeps the bank's own), and where each
/// sample starts inside its data (bytes, sample 1 first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BankWords {
    pub place: u32,
    pub envelopes: Vec<Vec<[u16; 2]>>,
    pub saved: Vec<Vec<[u16; 2]>>,
    pub starts: Vec<u32>,
}

impl BankWords {
    /// Tone `tone` of program `program`'s envelope words.
    pub fn envelope(&self, program: usize, tone: usize) -> [u16; 2] {
        self.envelopes.get(program).and_then(|p| p.get(tone)).copied().unwrap_or([0, 0])
    }

    /// Where sample `sample` (1 the first) starts in the sound memory, in bytes.
    pub fn start(&self, sample: u16) -> u32 {
        self.place + (sample as usize).checked_sub(1).and_then(|s| self.starts.get(s)).copied().unwrap_or(0)
    }
}

/// The console's side of the driver.
pub struct Exact {
    /// The banks open, by number.
    pub banks: Vec<Option<BankWords>>,
    /// Each voice's envelope words and attack curve as it was started with (let go with them).
    pub envelopes: [([u16; 2], u16); VOICES],
    renderer: Renderer,
    /// Said and not yet given to the renderer.
    pending: Vec<Stamped>,
    /// Scheduled for their own samples (the check's stream pairs).
    scheduled: std::collections::VecDeque<Stamped>,
    /// Ticks that interrupt the call being made (the check's line-up): due part, parts taken.
    taken: Vec<(u64, u64, u64, bool)>,
    /// The one settings record the driver fills before it asks for a voice's words (the console's driver keeps a single
    /// one for all its work): the voices it is for and each field's value as last filled. A step reads which voices
    /// from it at each voice it goes through, and each value as it says it; so a tick taken in the middle of a call of
    /// the game's refills it, and the call's remaining words go where the tick left it (the original's own way).
    shared: Words,
    shared_voices: u32,
    /// A call run once ahead to find where a tick falling due in it is taken (`capture`: the tick's due part, the stop
    /// it is taken at once found, the words said before it); and the words to leave out when the call is run again
    /// (those before that stop, already said).
    pub capture: Option<(u64, Option<u64>, Vec<(Stamped, String)>)>,
    /// Where the tick interrupting the call being made was taken (its first stop at or after the tick's due part).
    pub tick_taken_at: Option<u64>,
    /// The tick that falls due inside the call being made, still to run (`sound::original::call_taking_tick`).
    pub tick_in_call: Option<crate::sound::original::TickInCall>,
    /// A step that can stop for a tick in its middle (its caller runs the tick and resumes it): the tick's due part,
    /// whether the step under way can, where the run ahead found the tick taken in such a step, and the step's place to
    /// resume from (its chosen fields and where it stopped).
    pub pause_due: Option<u64>,
    pub in_pausable: bool,
    pub capture_pausable: bool,
    paused: Option<(u32, usize)>,
    pub mute_before: Option<u64>,
    /// The tick's fillings while it is recorded (the check's), and those to apply where the tick is taken.
    filling: Option<Vec<(u32, Words)>>,
    pub refill: Vec<(u32, Words)>,
    /// The samples made and not yet taken.
    pub made: Vec<[i16; 2]>,
    /// Now, in parts since power-on.
    pub now: u64,
    /// The last stop's part.
    stopped: u64,
    /// The last sample said on.
    last_said: u64,
    /// Said on an earlier sample than one already said (kept monotonic): counted.
    pub held_back: u64,
    /// The voices started and not let go since (the driver's own record).
    keys: u32,
    /// The voices taking the echo, as said.
    echo: u32,
    /// The switches word as said.
    pub switches: u16,
    /// Each voice's words as last said: pitch, the volumes, the envelope's words (what a read-back reads).
    said_pitch: [u16; VOICES],
    said_volumes: [[u16; 2]; VOICES],
    said_envelope: [[u16; 2]; VOICES],
    /// The console's two tables a pitch is turned back into its note by (the set's).
    pub note_steps: std::sync::Arc<crate::sound::original_set::NoteSteps>,
    /// Where the words come from now.
    pub from: From,
    /// What was said, kept when asked.
    pub notes: Option<Vec<Noted>>,
    /// The song timer: the part the next tick falls due, once started; the ticks so far; the ticks lost.
    pub next_tick: Option<u64>,
    pub ticks: u64,
    pub lost_ticks: u64,
    /// The frames begun, and the main loop's place in this one.
    pub frame: u64,
    pub main_at: u64,
    /// The driver is busy (a call of the game's is in its middle): a tick falling due then is lost.
    pub busy_since: Option<u64>,
    pub busy_spans: Vec<(u64, u64)>,
    /// The driver left busy by a call that returned early (a key-on of a tone with no sound): every tick is lost until
    /// the next busy call of the game's ends (Version 1's own; checklist 1, A10). `stuck_now`: set by this call.
    pub stuck_busy: bool,
    pub stuck_now: bool,
}

impl Clone for Exact {
    fn clone(&self) -> Exact {
        Exact {
            banks: self.banks.clone(),
            envelopes: self.envelopes,
            renderer: self.renderer.clone(),
            pending: self.pending.clone(),
            scheduled: self.scheduled.clone(),
            taken: self.taken.clone(),
            shared: self.shared,
            shared_voices: self.shared_voices,
            filling: self.filling.clone(),
            capture: self.capture.clone(),
            tick_taken_at: self.tick_taken_at,
            tick_in_call: self.tick_in_call,
            pause_due: self.pause_due,
            in_pausable: self.in_pausable,
            capture_pausable: self.capture_pausable,
            paused: self.paused,
            mute_before: self.mute_before,
            refill: self.refill.clone(),
            made: self.made.clone(),
            now: self.now,
            stopped: self.stopped,
            last_said: self.last_said,
            held_back: self.held_back,
            keys: self.keys,
            echo: self.echo,
            switches: self.switches,
            said_pitch: self.said_pitch,
            said_volumes: self.said_volumes,
            said_envelope: self.said_envelope,
            note_steps: self.note_steps.clone(),
            from: self.from,
            notes: self.notes.clone(),
            next_tick: self.next_tick,
            ticks: self.ticks,
            lost_ticks: self.lost_ticks,
            frame: self.frame,
            main_at: self.main_at,
            busy_since: self.busy_since,
            busy_spans: self.busy_spans.clone(),
            stuck_busy: self.stuck_busy,
            stuck_now: self.stuck_now,
        }
    }
}

impl std::fmt::Debug for Exact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Exact {{ now: {}, made: {}, keys: {:06X}, ticks: {} }}", self.now, self.renderer.made(), self.keys, self.ticks)
    }
}

impl PartialEq for Exact {
    /// Two are alike when their reckoning is (the renderer's state follows from what was said).
    fn eq(&self, o: &Exact) -> bool {
        self.now == o.now && self.keys == o.keys && self.echo == o.echo && self.renderer.made() == o.renderer.made() && self.ticks == o.ticks
    }
}

impl Default for Exact {
    fn default() -> Exact {
        Exact {
            banks: Vec::new(),
            envelopes: [([0, 0], 0); VOICES],
            renderer: Renderer::new(),
            pending: Vec::new(),
            scheduled: Default::default(),
            taken: Vec::new(),
            shared: Words::default(),
            shared_voices: 0,
            filling: None,
            capture: None,
            tick_taken_at: None,
            tick_in_call: None,
            pause_due: None,
            in_pausable: false,
            capture_pausable: false,
            paused: None,
            mute_before: None,
            refill: Vec::new(),
            made: Vec::new(),
            now: 0,
            stopped: 0,
            last_said: 0,
            held_back: 0,
            keys: 0,
            echo: 0,
            switches: 0,
            said_pitch: [0; VOICES],
            said_volumes: [[0; 2]; VOICES],
            said_envelope: [[0; 2]; VOICES],
            note_steps: Default::default(),
            from: From::Main { frame: 0, began: 0 },
            notes: None,
            next_tick: None,
            ticks: 0,
            lost_ticks: 0,
            frame: 0,
            main_at: 0,
            busy_since: None,
            busy_spans: Vec::new(),
            stuck_busy: false,
            stuck_now: false,
        }
    }
}

/// A voice's bit.
pub fn bit(voice: usize) -> u32 {
    1 << voice
}

impl Exact {
    /// Time passes.
    fn spend(&mut self, parts: u64) {
        self.now += parts;
    }

    /// The step stops to look at the time: what it says next lands here. A music tick falling due by then is taken
    /// here (the check's line-up: its time, from Version 1's own tick, added to this call's).
    fn stop(&mut self) {
        self.stopped = self.now;
        if let Some((due, at @ None, _)) = &mut self.capture {
            if self.now >= *due {
                *at = Some(self.now);
                self.capture_pausable = self.in_pausable;
            }
        }
        while let Some(&(at, by, last, tick)) = self.taken.first() {
            if self.now < at {
                break;
            }
            self.taken.remove(0);
            let taken_at = self.now;
            if tick {
                self.tick_taken_at = Some(taken_at);
            }
            self.now += by;
            // What the call says next lands where the interrupt last stopped (`last` parts after it was taken), until
            // the call's own next stop.
            self.stopped = taken_at + last;
            if tick {
                for (voices, w) in std::mem::take(&mut self.refill) {
                    self.fill(voices, &w);
                }
            }
        }
    }

    /// The settings record filled for `voices` with `w`'s chosen fields.
    fn fill(&mut self, voices: u32, w: &Words) {
        self.shared_voices = voices;
        let s = &mut self.shared;
        s.fields = w.fields;
        if w.fields & field::LEFT != 0 {
            s.left = w.left;
        }
        if w.fields & field::RIGHT != 0 {
            s.right = w.right;
        }
        if w.fields & field::LEFT_MODE != 0 {
            s.left_mode = w.left_mode;
        }
        if w.fields & field::RIGHT_MODE != 0 {
            s.right_mode = w.right_mode;
        }
        if w.fields & field::PITCH != 0 {
            s.pitch = w.pitch;
        }
        if w.fields & field::START != 0 {
            s.start = w.start;
        }
        if w.fields & field::LOOP != 0 {
            s.loop_at = w.loop_at;
        }
        if w.fields & field::ENVELOPE_FIRST != 0 {
            s.envelope[0] = w.envelope[0];
        }
        if w.fields & field::ENVELOPE_SECOND != 0 {
            s.envelope[1] = w.envelope[1];
        }
    }

    /// The check's: the fillings of the tick about to run are kept, to be applied where it is taken inside the call
    /// that follows (`interrupted_by`).
    pub fn record_fillings(&mut self, on: bool) {
        if on {
            self.filling = Some(Vec::new());
        } else if let Some(f) = self.filling.take() {
            self.refill.extend(f);
        }
    }

    /// The ticks that interrupt the call about to be made, each at its due part and taking so long (the check's
    /// line-up only; the game's own calls never are: its ticks run between them).
    pub fn interrupted_by(&mut self, ticks: Vec<(u64, u64, u64, bool)>) {
        self.taken = ticks;
        if self.taken.is_empty() {
            self.refill.clear();
        }
    }

    /// Says `command` on the last stop's sample.
    fn say(&mut self, command: Say, what: impl FnOnce() -> String) {
        match command {
            Say::Pitch { voice, step } => self.said_pitch[voice as usize % VOICES] = step,
            Say::Volume { voice, side, word } => self.said_volumes[voice as usize % VOICES][side as usize & 1] = word,
            Say::Envelope { voice, second, word } => {
                self.said_envelope[voice as usize % VOICES][second as usize] = word;
            }
            _ => {}
        }
        if self.mute_before.is_some_and(|p| self.stopped < p) {
            // Said already, before the tick taken in this call (the call's first run).
            return;
        }
        let mut at = self.stopped / PARTS;
        if at < self.renderer.made() {
            self.held_back += 1;
            at = self.renderer.made();
        }
        self.last_said = self.last_said.max(at);
        let text = (self.notes.is_some() || self.capture.is_some()).then(what);
        if let (Some(notes), Some(text)) = (&mut self.notes, &text) {
            notes.push(Noted { from: self.from, at: self.stopped, what: text.clone() });
        }
        if let Some((_, None, words)) = &mut self.capture {
            words.push((Stamped { at, command: command.clone() }, text.unwrap_or_default()));
        }
        self.insert(Stamped { at, command });
    }

    /// Words said ahead (a call's words before the tick taken inside it), put in by their samples.
    pub fn put_words(&mut self, words: Vec<(Stamped, String)>) {
        for (s, text) in words {
            let at = s.at.max(self.renderer.made());
            if let Some(notes) = &mut self.notes {
                notes.push(Noted { from: self.from, at: at * PARTS, what: text });
            }
            self.insert(Stamped { at, command: s.command });
        }
    }

    /// A word into the words not yet made, by its sample (after those already on the same sample: a tick taken in the
    /// middle of a call of the game's is said after it here, its words still on their own samples).
    fn insert(&mut self, s: Stamped) {
        let i = self.pending.partition_point(|p| p.at <= s.at);
        self.pending.insert(i, s);
    }

    /// The renderer brought to `sample` (every word said before it taken, the samples made kept). The stream's
    /// scheduled pairs go in on their own samples, before the words said on the same sample.
    pub fn reach(&mut self, sample: u64) {
        let sample = sample.max(self.renderer.made());
        // The stream's sectors are said ahead of the words around them (`say_in_order`): in order of their samples,
        // one sample's in the order said.
        self.pending.sort_by_key(|s| s.at);
        let upto = self.pending.iter().take_while(|s| s.at <= sample).count();
        let mut now: Vec<Stamped> = self.pending.drain(..upto).collect();
        if self.scheduled.front().is_some_and(|s| s.at <= sample) {
            let mut merged = Vec::with_capacity(now.len() + 4);
            let mut said = now.into_iter().peekable();
            while let Some(s) = self.scheduled.front().filter(|s| s.at <= sample) {
                while said.peek().is_some_and(|x| x.at < s.at) {
                    merged.push(said.next().expect("peeked"));
                }
                let mut s = self.scheduled.pop_front().expect("front");
                s.at = s.at.max(self.renderer.made());
                merged.push(s);
            }
            merged.extend(said);
            now = merged;
        }
        self.renderer.run(&now, sample, &mut self.made);
    }

    /// Stream pairs scheduled for their own sample (the check's: Version 1's pairs as its drive queued them).
    pub fn schedule(&mut self, at: u64, pairs: Vec<[i16; 2]>) {
        self.scheduled.push_back(Stamped { at, command: Say::StreamPairs { pairs: pairs.into() } });
    }

    /// Voice `voice`'s envelope level, read at the last stop's sample.
    fn level(&mut self, voice: usize) -> u16 {
        let at = self.stopped / PARTS;
        self.reach(at.max(self.last_said));
        let level = self.renderer.level(voice);
        if let Some(notes) = &mut self.notes {
            notes.push(Noted { from: self.from, at: self.stopped, what: format!("read v{voice}.level {level:04X}") });
        }
        level
    }

    /// The samples made so far, taken.
    pub fn take_made(&mut self) -> Vec<[i16; 2]> {
        std::mem::take(&mut self.made)
    }

    /// The renderer's samples made.
    pub fn samples(&self) -> u64 {
        self.renderer.made()
    }

    /// Sound data into the sound memory at `at` (bytes), as the game loads it: first the voices still fading out of
    /// that area fall silent (the console's load took long enough for their releases to end; here a load is
    /// instant).
    pub fn load(&mut self, at: u32, bytes: &[u8]) {
        let from = at / 2;
        let words = bytes.len() as u32 / 2;
        let sample = (self.stopped / PARTS).max(self.last_said);
        self.reach(sample);
        let ended = self.renderer.releasing_in(from, words);
        for voice in (0..VOICES).filter(|&v| ended & bit(v) != 0) {
            self.say(Say::Level { voice: voice as u8, level: 0 }, || format!("v{voice}.level 0000 (load)"));
        }
        let data: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
        self.say(Say::Load { at: from, data: data.into() }, || format!("load {at:05X} {}", bytes.len()));
    }

    /// Says `command` on sample `sample` (the stream's sectors, each on the sample it falls due; never before a word
    /// already said).
    pub fn say_at(&mut self, sample: u64, command: Say, what: impl FnOnce() -> String) {
        let at = if sample < self.renderer.made() {
            self.held_back += 1;
            self.renderer.made()
        } else {
            sample
        };
        self.last_said = self.last_said.max(at);
        if let Some(notes) = &mut self.notes {
            notes.push(Noted { from: self.from, at: at * PARTS, what: what() });
        }
        self.insert(Stamped { at, command });
    }

    /// Says `command` on sample `sample` in its place among what is said, ahead of the words around it (the stream's
    /// sectors, each on the sample it falls due, and its restarts): never before a sample made.
    pub fn say_in_order(&mut self, sample: u64, command: Say, what: impl FnOnce() -> String) {
        let made = self.renderer.made();
        let at = if sample < made {
            self.held_back += 1;
            made
        } else {
            sample
        };
        if let Some(notes) = &mut self.notes {
            notes.push(Noted { from: self.from, at: at * PARTS, what: what() });
        }
        self.pending.push(Stamped { at, command });
    }

    /// The part the main loop's work has reached in the frame (where a call of the game's lands now).
    pub fn main_part(&self) -> u64 {
        self.main_at.max(frame_start(self.frame))
    }

    /// The sample the main loop's work has reached (where a call of the game's lands now).
    pub fn main_sample(&self) -> u64 {
        self.main_at / PARTS
    }

    /// Says `command` where the step last stopped (a step with no stop of its own before it).
    pub fn say_word(&mut self, command: Say) {
        if let Say::Switches { word } = command {
            self.switches = word;
        }
        let text = format!("{command:?}");
        self.say(command, || text);
    }

    /// Says a fixed word the driver's start sets (the switches, the volumes at their start).
    pub fn say_now(&mut self, command: Say) {
        if let Say::Switches { word } = command {
            self.switches = word;
        }
        self.stop();
        let text = format!("{command:?}");
        self.say(command, || text);
    }

    // ---- The steps ----

    /// Sets voice `voice`'s chosen words.
    pub fn set(&mut self, voice: usize, w: &Words) {
        self.fill_record(voice, w);
        self.set_from_record(w.fields, None);
    }

    /// Sets voice `voice`'s words from a settings record of the caller's own (not the driver's single one: the
    /// effects' start and the game's own change of a playing sound).
    pub fn set_own(&mut self, voice: usize, w: &Words) {
        self.set_from_record(w.fields, Some((bit(voice), *w)));
    }

    /// The driver fills its single settings record for `voice` (whether or not it then asks for the words).
    pub fn fill_record(&mut self, voice: usize, w: &Words) {
        if let Some(f) = &mut self.filling {
            f.push((bit(voice), *w));
        }
        self.fill(bit(voice), w);
    }

    /// The step itself, reading its record (the driver's single one, or `own`) at each voice it goes through.
    fn set_from_record(&mut self, chosen: u32, own: Option<(u32, Words)>) {
        self.spend(28);
        self.set_from(chosen, own, 0);
    }

    /// The step from place `from` on (0-23 a voice to go through next, 24 and 25 its two closing stops done), stopping
    /// for a tick at `pause_due` when it may (then its place is kept for `resume`; true).
    fn set_from(&mut self, chosen: u32, own: Option<(u32, Words)>, from: usize) -> bool {
        if from < VOICES {
            for v in from..VOICES {
                self.spend(12);
                let (voices, record) = own.unwrap_or((self.shared_voices, self.shared));
                if voices & bit(v) != 0 {
                    let now = Words { fields: chosen, ..record };
                    self.fields(v, &now);
                }
                self.spend(8);
                if v + 1 < VOICES {
                    self.stop();
                    if self.pause_here() {
                        self.paused = Some((chosen, v + 1));
                        return true;
                    }
                }
            }
            self.spend(18);
            self.stop();
            if self.pause_here() {
                self.paused = Some((chosen, VOICES));
                return true;
            }
        }
        if from <= VOICES {
            self.spend(32);
            self.stop();
            if self.pause_here() {
                self.paused = Some((chosen, VOICES + 1));
                return true;
            }
        }
        self.spend(50);
        false
    }

    /// A tick falls due at this stop, in a step that may stop for it.
    fn pause_here(&mut self) -> bool {
        if !self.in_pausable {
            return false;
        }
        match self.pause_due {
            Some(due) if self.now >= due => {
                self.pause_due = None;
                self.tick_taken_at = Some(self.now);
                true
            }
            _ => false,
        }
    }

    /// Voice `voice`'s volumes from the driver's single record, the step stopping for a tick in its middle if one is
    /// due (true: the caller runs the tick, then `resume`).
    pub fn set_volumes_pausable(&mut self, voice: usize, left: i16, right: i16) -> bool {
        let w = Words { fields: field::VOLUMES, left, right, ..Words::default() };
        self.fill_record(voice, &w);
        self.in_pausable = true;
        self.spend(28);
        let paused = self.set_from(w.fields, None, 0);
        self.in_pausable = false;
        paused
    }

    /// The step stopped for a tick goes on from where it stopped (the driver's record as the tick left it).
    pub fn resume(&mut self) {
        if let Some((chosen, from)) = self.paused.take() {
            self.set_from(chosen, None, from);
        }
    }

    /// One voice's fields, in the console's order.
    fn fields(&mut self, v: usize, w: &Words) {
        let chosen = |s: &mut Exact, bit: u32, first: u64, then: u64| {
            s.spend(first + then);
            w.fields & bit != 0
        };
        if chosen(self, field::PITCH, 4, 6) {
            self.spend(12);
            let p = w.pitch;
            self.say(Say::Pitch { voice: v as u8, step: p }, || format!("v{v}.pitch {p:04X}"));
        }
        // The centre note and the note: never chosen by the driver.
        chosen(self, 0x40, 4, 4);
        chosen(self, 0x20, 4, 4);
        if chosen(self, field::LEFT, 4, 4) {
            self.volume(v, 0, w.left, w.left_mode, w.fields & field::LEFT_MODE != 0);
        }
        if chosen(self, field::RIGHT, 4, 4) {
            self.volume(v, 1, w.right, w.right_mode, w.fields & field::RIGHT_MODE != 0);
        }
        if chosen(self, field::START, 4, 4) {
            self.spend(6);
            let at = self.place(w.start);
            self.say(Say::Start { voice: v as u8, at }, || format!("v{v}.start {at:04X}"));
        }
        if chosen(self, field::LOOP, 4, 6) {
            self.spend(6);
            let at = self.place(w.loop_at);
            self.say(Say::LoopAt { voice: v as u8, at }, || format!("v{v}.loop {at:04X}"));
        }
        if chosen(self, field::ENVELOPE_FIRST, 4, 8) {
            self.spend(10);
            let e = w.envelope[0];
            self.say(Say::Envelope { voice: v as u8, second: false, word: e }, || format!("v{v}.envelope1 {e:04X}"));
        }
        if chosen(self, field::ENVELOPE_SECOND, 4, 8) {
            self.spend(10);
            let e = w.envelope[1];
            self.say(Say::Envelope { voice: v as u8, second: true, word: e }, || format!("v{v}.envelope2 {e:04X}"));
        }
        // The five envelope parts one by one: never chosen by the driver.
        for part in [0x800, 0x1000, 0x2000, 0x4000, 0x8000] {
            chosen(self, part, 4, 4);
        }
    }

    /// A voice's volume on one side: its 15 bits, or with a slide its mode's bits and the value held to 0-127.
    fn volume(&mut self, v: usize, side: u8, value: i16, mode: u16, moded: bool) {
        self.spend(8);
        let mut word = value as u16 as u32 & 0x7FFF;
        let mut bits = 0;
        self.spend(6);
        if moded {
            self.spend(16);
            let m = mode.wrapping_sub(1) as i16 as i32 as u32;
            if m < 7 {
                self.spend(12 + if m == 6 { 2 } else { 4 });
                bits = 0x8000 + 0x1000 * m;
            }
        }
        self.spend(4);
        if bits != 0 {
            self.spend(14);
            let x = value as i32;
            word = if x >= 128 {
                0x7F
            } else if x < 0 {
                self.spend(2);
                0
            } else {
                word
            };
        }
        self.spend(12);
        let word = (word | bits) as u16;
        let name = if side == 0 { "left" } else { "right" };
        self.say(Say::Volume { voice: v as u8, side, word }, || format!("v{v}.{name} {word:04X}"));
    }

    /// A place in bytes as the console's word (in 8-byte steps), rounded up to 8.
    fn place(&mut self, at: u32) -> u16 {
        self.spend(10 + 12 + 6);
        let mut a = at;
        if a % 8 != 0 {
            self.spend(10);
            a = (a + 8) & !7;
        }
        self.spend(14 + 16);
        let word = (a >> 3) as u16;
        self.spend(4);
        word
    }

    /// Starts (`start`) or lets go of the voices `voices`.
    pub fn key(&mut self, start: bool, voices: u32) {
        self.spend(10);
        let (lo, hi) = (voices & 0xFFFF, (voices >> 16) & 0xFF);
        if start {
            self.spend(6 + 12 + 16);
            self.keys |= voices & 0xFF_FFFF;
            self.say(Say::Voices { set: Set::Start, bits: lo, mask: 0xFFFF }, || format!("start low {lo:04X}"));
            self.say(Say::Voices { set: Set::Start, bits: hi << 16, mask: 0xFF_0000 }, || format!("start high {hi:04X}"));
        } else {
            self.spend(12 + 18);
            self.keys &= !(voices & 0xFF_FFFF);
            self.say(Say::Voices { set: Set::LetGo, bits: lo, mask: 0xFFFF }, || format!("let go low {lo:04X}"));
            self.say(Say::Voices { set: Set::LetGo, bits: hi << 16, mask: 0xFF_0000 }, || format!("let go high {hi:04X}"));
        }
        self.spend(4 + 4);
    }

    /// The state of the first voice in `voices`: 0 let go and silent, 1 started and sounding, 2 let go and still
    /// sounding, 3 started and silent; -1 none.
    pub fn state(&mut self, voices: u32) -> i32 {
        self.spend(8);
        let mut found = None;
        for v in 0..VOICES {
            self.spend(6);
            if voices & bit(v) != 0 {
                self.spend(4);
                self.stop();
                found = Some(v);
                break;
            }
            self.spend(8);
            if v + 1 < VOICES {
                self.stop();
            }
        }
        self.spend(6);
        let Some(v) = found else {
            self.spend(8);
            return -1;
        };
        self.spend(22);
        let on = self.keys & bit(v) != 0;
        let level = self.level(v);
        self.spend(4);
        let state = match (on, level != 0) {
            (true, true) => 1,
            (true, false) => {
                self.spend(2);
                3
            }
            (false, true) => 2,
            (false, false) => 0,
        };
        self.spend(4);
        state
    }

    /// Starts voice `voice` with its words (from the driver's single record).
    pub fn start_with(&mut self, voice: usize, w: &Words) {
        self.spend(10);
        self.set(voice, w);
        self.spend(6);
        self.key(true, bit(voice));
        self.spend(8);
    }

    /// Starts voice `voice` with its words from a record of the caller's own (the effects').
    pub fn start_with_own(&mut self, voice: usize, w: &Words) {
        self.spend(10);
        self.set_own(voice, w);
        self.spend(6);
        self.key(true, bit(voice));
        self.spend(8);
    }

    /// The voices taking the echo, as said (asked: both halves read).
    pub fn echo_get(&mut self) -> u32 {
        self.spend(10 + 24);
        self.spend(8);
        self.echo
    }

    /// Voices `voices` put into the echo (`on`) or taken out.
    pub fn echo_set(&mut self, on: bool, voices: u32) -> u32 {
        self.spend(10 + 18 + 4 + 22);
        let (lo, hi) = (voices & 0xFFFF, (voices >> 16) & 0xFF);
        if on {
            self.spend(12 + 28);
            self.echo |= voices & 0xFF_FFFF;
            self.spend(8 + 4);
        } else {
            self.spend(6 + 4 + 12 + 34);
            self.echo &= !(voices & 0xFF_FFFF);
            self.spend(10 + 4);
        }
        let (l, h) = (self.echo & 0xFFFF, self.echo >> 16);
        let _ = (lo, hi);
        self.say(Say::Voices { set: Set::Echo, bits: l, mask: 0xFFFF }, || format!("echo low {l:04X}"));
        self.say(Say::Voices { set: Set::Echo, bits: h << 16, mask: 0xFF_0000 }, || format!("echo high {h:04X}"));
        self.spend(4 + 8);
        self.echo
    }

    /// The master volumes (both direct, no slide).
    pub fn master(&mut self, left: u16, right: u16) {
        self.spend(12);
        self.spend(6 + 4);
        self.spend(10 + 12 + 4 + 4 + 8);
        let l = left & 0x7FFF;
        self.say(Say::Master { side: 0, word: l }, || format!("master left {l:04X}"));
        self.spend(4 + 4 + 4);
        self.spend(10 + 12 + 4 + 4 + 8);
        let r = right & 0x7FFF;
        self.say(Say::Master { side: 1, word: r }, || format!("master right {r:04X}"));
        self.spend(8 * 8);
        self.spend(4);
    }

    /// The stream's volumes.
    pub fn stream_volume(&mut self, left: i16, right: i16) {
        self.spend(12 + 6 + 4 + 4);
        self.spend(8 + 10);
        self.say(Say::StreamVolume { side: 0, level: left }, || format!("stream left {:04X}", left as u16));
        self.spend(8 + 10);
        self.say(Say::StreamVolume { side: 1, level: right }, || format!("stream right {:04X}", right as u16));
        self.spend(8 * 6);
        self.spend(4);
    }

    /// The stream heard (the switches' bit 0) or not: the stream mix bit read and written back (the other switches as
    /// they stand).
    pub fn stream_heard(&mut self, on: bool) {
        self.spend(12 + 6 + 4 + 4 + 8 * 4 + 8);
        self.spend(8);
        self.spend(8 + 12);
        self.switches = if on { self.switches | 1 } else { self.switches & !1 };
        self.spend(2);
        let word = self.switches;
        self.say(Say::Switches { word }, || format!("switches {word:04X}"));
        self.spend(8 + 8 + 4);
    }

    /// A voice's words read back: 22; for each voice before it 6 + 8 and a stop, at it 6 + 4 and a stop; 6, 20; the
    /// volumes, each with its slide's mode found when it has one (`slide_read`), 6 between them, then 8 and 2 each (6
    /// for a value of 4000h and up); 50; the pitch's note worked out (`note_of`); 4, 4 (a note is never negative), 54,
    /// the level read; the envelope's modes: the attack's 2 when not its curved kind, 10, the sustain's 4 when it falls
    /// curved, 10 when it falls straight, else 8; 8, the release's 2 when straight, 32, 12.
    pub fn read_back(&mut self, voice: usize) {
        self.spend(22);
        for v in 0..VOICES {
            self.spend(6);
            if v == voice {
                self.spend(4);
                self.stop();
                break;
            }
            self.spend(8);
            if v + 1 < VOICES {
                self.stop();
            }
        }
        self.spend(6 + 20);
        let [left, right] = self.said_volumes[voice];
        let left = self.slide_read(left);
        self.spend(6);
        let right = self.slide_read(right);
        for value in [left, right] {
            self.spend(8 + if value < 0x4000 { 2 } else { 6 });
        }
        self.spend(50);
        let pitch = self.said_pitch[voice];
        self.note_of(pitch);
        self.spend(4 + 4 + 54);
        self.level(voice);
        let [first, second] = self.said_envelope[voice];
        self.spend(if first & 0x8000 != 0 { 0 } else { 2 } + 10);
        self.spend(match second & 0xE000 {
            0xC000 => 4,
            0x4000 => 10,
            _ => 8,
        });
        self.spend(8 + if second & 0x20 != 0 { 0 } else { 2 } + 32 + 12);
    }

    /// A volume word read back: with its slide bit, its mode found by the console's comparisons of the top four bits
    /// (8; B000h at once: 4; above it 4 + 4, then D000h: 4, above that 4 + 4 and E000h: 2, F000h: 4 + 2, between them
    /// C000h: 4 + 6 + 4; below B000h 4 + 6, then 9000h: 4, above it A000h: 4 + 4 + 4, below it 8000h: 4 + 6 + 4; then
    /// 2), its value the low 12 bits; without, the word as it is.
    fn slide_read(&mut self, word: u16) -> u16 {
        if word & 0x8000 == 0 {
            return word;
        }
        self.spend(8);
        self.spend(match word & 0xF000 {
            0xB000 => 4,
            0xD000 => 4 + 4 + 4,
            0xE000 => 4 + 4 + 4 + 4 + 2,
            0xF000 => 4 + 4 + 4 + 4 + 4 + 2,
            0xC000 => 4 + 4 + 4 + 6 + 4,
            0x9000 => 4 + 6 + 4,
            0xA000 => 4 + 6 + 4 + 4 + 4,
            _ => 4 + 6 + 4 + 6 + 4,
        });
        self.spend(2);
        word & 0xFFF
    }

    /// A pitch's note worked out: 8 (2 more when the pitch is 4000h or above, taken as 3FFFh), 6; its top bit found
    /// in 14 passes over the bits (6, 2 more for a bit set, 8; a stop after each but the last); 16; the semitone, the
    /// pitch's top 16 bits walked down the semitones' table from its top (`walk`); 20, 10; the fine step, the
    /// pitch's part above the semitone's step walked down the fine steps' table; 32. A pitch of 0 finds no semitone
    /// (the console then divides by an entry the caller's leftovers choose, and the quotient is 0 all the same).
    fn note_of(&mut self, pitch: u16) {
        self.spend(8);
        let p = if pitch >= 0x4000 {
            self.spend(2);
            0x3FFF
        } else {
            pitch
        };
        self.spend(6);
        let mut top = 0;
        for b in 0..14 {
            self.spend(6);
            if (p >> b) & 1 != 0 {
                self.spend(2);
                top = b;
            }
            self.spend(8);
            if b + 1 < 14 {
                self.stop();
            }
        }
        self.spend(16);
        let steps = self.note_steps.clone();
        let n = (u32::from(p) << (15 - top)) & 0xFFFF;
        let semitone = self.walk(&steps.semitones, n);
        self.spend(20 + 10);
        let q = match semitone.map(|k| u32::from(steps.semitones[k])) {
            Some(d) if d != 0 => (n << 15) / d & 0xFFFF,
            _ => 0,
        };
        self.walk(&steps.fine_steps, q);
        self.spend(32);
    }

    /// A table walked down from its top for the first step not above `value`: each step 10, then 4 when found, else 6
    /// and a stop (none after the last). The step found, if any.
    fn walk(&mut self, table: &[u16], value: u32) -> Option<usize> {
        for k in (0..table.len()).rev() {
            self.spend(10);
            if value >= u32::from(table[k]) {
                self.spend(4);
                return Some(k);
            }
            self.spend(6);
            if k > 0 {
                self.stop();
            }
        }
        None
    }

    /// The sound's start, as the game's sound start asks for it: everything silent and let go, the echo, noise and
    /// pitch-moving sets empty, the stream and the outside input silent, a silent looping block at the start of the
    /// sound data's area for every voice to rest on, every voice started there at no volume and let go again, then the
    /// sound on and heard, the echo's area at the memory's end. (Its own timing inside is not paced: all of it is
    /// silent.)
    pub fn start_up(&mut self) {
        self.stop();
        let mut said = |x: &mut Exact, c: Say| {
            let text = format!("start-up {c:?}");
            x.say(c, || text);
        };
        said(self, Say::Master { side: 0, word: 0 });
        said(self, Say::Master { side: 1, word: 0 });
        said(self, Say::Switches { word: 0 });
        said(self, Say::TransferControl { word: 4 });
        said(self, Say::EchoVolume { side: 0, level: 0 });
        said(self, Say::EchoVolume { side: 1, level: 0 });
        said(self, Say::Voices { set: Set::LetGo, bits: 0xFF_FFFF, mask: 0xFF_FFFF });
        for set in [Set::Echo, Set::Moved, Set::Noise] {
            said(self, Say::Voices { set, bits: 0, mask: 0xFF_FFFF });
        }
        said(self, Say::StreamVolume { side: 0, level: 0 });
        said(self, Say::StreamVolume { side: 1, level: 0 });
        said(self, Say::Load { at: SILENT_BLOCK / 2, data: vec![0x0707u16; 8].into() });
        for v in 0..VOICES as u8 {
            said(self, Say::Volume { voice: v, side: 0, word: 0 });
            said(self, Say::Volume { voice: v, side: 1, word: 0 });
            said(self, Say::Pitch { voice: v, step: 0x3FFF });
            said(self, Say::Start { voice: v, at: (SILENT_BLOCK / 8) as u16 });
            said(self, Say::Envelope { voice: v, second: false, word: 0 });
            said(self, Say::Envelope { voice: v, second: true, word: 0 });
        }
        said(self, Say::Voices { set: Set::Start, bits: 0xFF_FFFF, mask: 0xFF_FFFF });
        said(self, Say::Voices { set: Set::LetGo, bits: 0xFF_FFFF, mask: 0xFF_FFFF });
        self.switches = 0xC000;
        said(self, Say::Switches { word: 0xC000 });
        said(self, Say::EchoArea { at: 0xFFFE });
        self.keys = 0;
        self.echo = 0;
    }

    /// The pitch last said for `voice`.
    pub fn pitch_of(&self, voice: usize) -> u16 {
        self.said_pitch[voice % VOICES]
    }

    /// Bank `n`'s words, if open.
    pub fn bank(&self, n: i32) -> Option<&BankWords> {
        usize::try_from(n).ok().and_then(|n| self.banks.get(n)).and_then(Option::as_ref)
    }

    /// A song's data entry changes a tone's envelope words (tone `tone` of program `program`, or all its tones), in
    /// the bank's own words, until the bank's are put back: 4-5 the attack's speed (5 its curve), 6 the decay's speed,
    /// 7 the sustain level, 8-9 the sustain's speed (9 its curve), 10-11 the release's speed (11 its curve), 12 the
    /// sustain's way, 13 the bank's own put back.
    pub fn tone_setting(&mut self, bank: i32, program: usize, tone: Option<usize>, setting: u8, value: u8) {
        let Some(Some(b)) = usize::try_from(bank).ok().and_then(|n| self.banks.get_mut(n)) else { return };
        let Some(p) = b.envelopes.get_mut(program) else { return };
        let saved = b.saved.get(program).cloned().unwrap_or_default();
        let v = value as u16;
        for (i, words) in p.iter_mut().enumerate() {
            if tone.is_some_and(|t| t != i) {
                continue;
            }
            let [first, second] = words;
            match setting {
                4 => *first = (*first & 0xFF) | ((0x7F - v) << 8),
                5 => *first = (*first & 0xFF) | ((0x7F - v) << 8) | 0x8000,
                6 => *first = (*first & 0xFF0F) | ((v * 2) & 0xF0),
                7 => *first = (*first & 0xFFF0) | (v >> 3),
                8 => *second = (*second & 0x603F) | ((0x7F - v) << 6),
                9 => *second = (*second & 0x603F) | ((0x7F - v) << 6) | 0x8000,
                10 => *second = (*second & 0xFFC0) | ((0x7F - v) >> 3),
                11 => *second = (*second & 0xFFC0) | ((0x7F - v) >> 3) | 0x20,
                12 => *second = if v <= 0x40 { *second | 0x4000 } else { *second & 0xBFFF },
                13 => *words = saved.get(i).copied().unwrap_or(*words),
                _ => {}
            }
        }
    }

    /// Bank `bank`'s own envelope words put back.
    pub fn restore_envelopes(&mut self, bank: i32) {
        if let Some(Some(b)) = usize::try_from(bank).ok().and_then(|n| self.banks.get_mut(n)) {
            b.envelopes = b.saved.clone();
        }
    }

    /// The driver's own record of the voices started.
    pub fn keys(&self) -> u32 {
        self.keys
    }

    /// The last stop's part.
    pub fn stopped_at(&self) -> u64 {
        self.stopped
    }

    /// A stop now (a tick's work begins where the main loop was stopped to take it).
    pub fn stop_here(&mut self) {
        self.stopped = self.now;
    }

    /// The last stop put back (after a tick taken in the middle of the main loop's work).
    pub fn restore_stop(&mut self, at: u64) {
        self.stopped = at;
    }

    /// The main loop's work this frame starts at its place, no earlier than sample `earliest` of the frame, and what
    /// it says lands there.
    pub fn begin_main_at(&mut self, earliest: u64) {
        let start = frame_start(self.frame) + earliest * PARTS;
        if self.main_at < start {
            self.main_at = start;
        }
        self.now = self.main_at;
        self.stopped = self.now;
        self.from = From::Main { frame: self.frame, began: self.main_at };
    }

    /// The main loop's work ends here.
    pub fn end_main(&mut self) {
        self.main_at = self.now;
    }

    /// The clocks set as if the copy had run from power-on to the start of frame `frame` (a long-play test's, so as
    /// not to make days of samples): the frame, the main loop's place, the timer's next tick and its count, the
    /// renderer's samples. Nothing may be waiting to be said.
    #[cfg(test)]
    pub(crate) fn as_if_played_to(&mut self, frame: u64) {
        assert!(self.pending.is_empty(), "words still to say");
        let at = frame_start(frame);
        self.frame = frame;
        (self.now, self.stopped, self.main_at) = (at, at, at);
        self.last_said = at / PARTS;
        let next = at.div_ceil(TICK).max(1) * TICK;
        self.next_tick = Some(next);
        self.ticks = next / TICK - 1;
        self.renderer.count_made_as(at / PARTS);
    }
}
