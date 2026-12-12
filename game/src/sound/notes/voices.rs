// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The notes' state (U8b): the channels the songs' events set, the voices their notes play on (as many as there are
//! notes; no table of places and no count), the banks they play, and what goes to the mixer.
//!
//! The song player's maths stay in their own units: a pitch in the pitch table's 4096 units (4096 the sample's own
//! rate), a voice's volume in its own range (0x4000 full; a negative right side plays it phase-inverted, the "wide"
//! effect), a channel's settings 0-127. At the voice the result becomes the mixer's plain rate and amounts: `send`,
//! the one conversion.

use engine::Services;
use engine::mixer::{Curve, Envelope, ReverbSettings, SampleId, Segment, VoiceId, VoiceSpec, When};
use engine::named::{Field, Named, Record, Visitor};

/// A voice's volume that is full, in the game's own range.
const FULL_VOLUME: f32 = 16_384.0;
/// The pitch table's units: 4096 the sample's own rate.
const PITCH_UNIT: f32 = 4096.0;
/// The reverb depth's units: 0x8000 full.
const FULL_DEPTH: f32 = 32_768.0;

/// Who a voice plays for: one of a song's 16 channels, or the notes keyed on directly (the sound effects).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Owner {
    #[default]
    Direct,
    Song { song: usize, number: u8 },
}

impl Owner {
    /// The song it plays for.
    pub fn song(self) -> Option<usize> {
        match self {
            Owner::Song { song, .. } => Some(song),
            Owner::Direct => None,
        }
    }
}

/// A vibrato's or a tremolo's swing: after a wait of `wait` ticks, a triangle wave whose phase moves `speed` a tick
/// and whose depth rises by `rise_step` a tick for `rise` ticks, then stays at `depth`; `out` is the offset now
/// (1/128 notes for the vibrato, a volume for the tremolo).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swing {
    pub flag: u8,
    pub flag2: u8,
    pub wait_count: u8,
    pub phase: i8,
    pub depth_now: u16,
    pub depth: u16,
    pub rise_count: u8,
    pub wait: u8,
    pub rise: u8,
    pub speed: u8,
    pub rise_step: u16,
    pub out: i16,
}

/// A channel's settings, as its events set them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    pub program: u8,
    pub pan: u8,
    pub modulation: u8,
    pub volume: u8,
    pub velocity: u8,
    pub expression: u8,
    pub pedal: bool,
    /// 0-127, 64 none.
    pub bend: u8,
    pub left_volume: u32,
    pub right_volume: u32,
    /// 64 or more: notes keyed on take no pitch bend, modulation or portamento.
    pub bend_mode: u8,
    /// 64 or more: the volumes squared.
    pub volume_mode: u8,
    /// Not 0: one voice for the channel; a note played while one sounds glides on in it.
    pub mono: u8,
    /// The last note keyed on, where a portamento starts.
    pub last_note: u8,
    pub modulation_rising: bool,
    pub modulation_speed: u16,
    pub modulation_step: i16,
    pub modulation_depth: i16,
    pub modulation_limit: i16,
    /// Below 64, control 1 sets the depth and 2 the speed; else the other way round.
    pub modulation_mode: u8,
    pub wide: u8,
    /// How much the pan follows the note, 0 none.
    pub key_pan: u16,
    /// 0 as each tone says, 1 off, else on.
    pub reverb: u8,
    pub nrpn_lsb: u8,
    pub nrpn_msb: u8,
    pub data_entry: u8,
    /// The portamento: its time (0 off), its offset now (1/128 notes), its step a tick, how far it goes, rising.
    pub portamento: i16,
    pub portamento_depth: i16,
    pub portamento_step: i16,
    pub portamento_limit: u16,
    pub portamento_rising: bool,
    /// The vibrato and tremolo each note keyed on takes.
    pub vibrato: Swing,
    pub tremolo: Swing,
    /// The random pitch each note keyed on takes.
    pub random_offset: u16,
    pub random_index: u8,
    pub random_speed: u8,
    pub random_count: u8,
    pub random_depth: u8,
    /// The bank it plays (control 0); more than 16: the song's.
    pub bank: u8,
}

impl Default for Channel {
    /// A channel as the game's sound start leaves it (its song silenced).
    fn default() -> Channel {
        let mut c = Channel {
            program: 0,
            pan: 0,
            modulation: 0,
            volume: 0,
            velocity: 0,
            expression: 0,
            pedal: false,
            bend: 0,
            left_volume: 0,
            right_volume: 0,
            bend_mode: 0,
            volume_mode: 0,
            mono: 0,
            last_note: 0,
            modulation_rising: false,
            modulation_speed: 0,
            modulation_step: 0,
            modulation_depth: 0,
            modulation_limit: 0,
            modulation_mode: 0,
            wide: 0,
            key_pan: 0,
            reverb: 0,
            nrpn_lsb: 0,
            nrpn_msb: 0,
            data_entry: 0,
            portamento: 0,
            portamento_depth: 0,
            portamento_step: 0,
            portamento_limit: 0,
            portamento_rising: false,
            vibrato: Swing::default(),
            tremolo: Swing::default(),
            random_offset: 0,
            random_index: 0,
            random_speed: 0,
            random_count: 0,
            random_depth: 0,
            bank: 0,
        };
        c.reset();
        c
    }
}

impl Channel {
    /// The channel reset as a song's silencing leaves it: volume and expression 127, pan and bend 64, no effects,
    /// the song's bank.
    pub fn reset(&mut self) {
        self.volume = 127;
        self.last_note = 60;
        self.pan = 64;
        self.pedal = false;
        self.bend = 64;
        self.expression = 127;
        self.left_volume = 127;
        self.right_volume = 127;
        self.modulation = 0;
        self.modulation_depth = 0;
        self.modulation_speed = 0;
        self.modulation_limit = 0;
        self.modulation_mode = 0;
        self.reverb = 0;
        self.wide = 0;
        for s in [&mut self.vibrato, &mut self.tremolo] {
            s.phase = 0;
            s.wait_count = 0;
            s.rise_count = 0;
            s.depth_now = 0;
            s.depth = 0;
        }
        self.random_offset = 0;
        self.random_index = 0;
        self.random_speed = 0;
        self.random_count = 0;
        self.random_depth = 0;
        self.bend_mode = 0;
        self.volume_mode = 0;
        self.portamento = 0;
        self.mono = 0;
        self.key_pan = 0;
        self.bank = 127;
    }
}

/// What the driver keeps for a voice: who it plays for, its program, tone and note, its volumes and pan, its pitch
/// bend range, vibrato, tremolo and random pitch, and the mixer's voice it sounds on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Voice {
    pub owner: Owner,
    pub program: u8,
    pub tone: u16,
    /// The note keyed on, and the one its pitch is worked out from (where a portamento starts).
    pub note: u16,
    pub base_note: u16,
    /// Its left and right volumes, before the song's.
    pub left: u16,
    pub right: u16,
    pub program_volume: u8,
    pub tone_volume: u8,
    pub program_pan: u8,
    pub tone_pan: u8,
    pub pan: u16,
    /// Keyed on, not yet let go; past 1, the checks that found its envelope ended.
    pub playing: u16,
    /// The velocity; bit 7: its note let go while the pedal holds it.
    pub velocity: u8,
    pub pedal: bool,
    pub bend_up: u8,
    pub bend_down: u8,
    pub centre: u8,
    pub fine: u8,
    pub vibrato: Swing,
    pub tremolo: Swing,
    pub random_offset: u16,
    pub random_index: u8,
    pub random_speed: u8,
    pub random_count: u8,
    pub random_depth: u8,
    /// The envelope its note was keyed on with.
    pub envelope: Option<Envelope>,
    /// The tremolo offset last sent.
    pub tremolo_sent: i16,
    /// The channel's pitch bend its pitch was last worked out with (0xFFFF: none yet).
    pub bend_used: u16,
    pub bend_at_key_on: u16,
    /// The bank of a note keyed on directly.
    pub bank: u8,
    /// The mixer's voice its note sounds on, while it has one.
    pub sound: Option<VoiceId>,
    /// Keyed on and not yet keyed off or cut (its sound may still be releasing).
    pub sounding: bool,
    /// The pitch last sent for its note (the pitch table's units).
    pub pitch: u16,
}

/// A command for the mixer in the game's own units, at its tick's place inside the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Play { voice: usize, pitch: u16, left: i32, right: i32, reverb: bool },
    Pitch { voice: usize, pitch: u16 },
    Volume { voice: usize, left: i32, right: i32 },
    /// Whether the voice's sound feeds the reverb (a key-on with no new Play: a glide, or silent).
    Reverb { voice: usize, on: bool },
    KeyOff { voice: usize },
    Cut { voice: usize },
}

/// One envelope change a song's events can make, converted at conversion into our segments (the converter's
/// `envelope_changes`): the tone setting and the event's value it is for, and the segments it makes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvelopeChange {
    pub setting: u8,
    pub value: u8,
    pub segments: Vec<SegmentRecord>,
}

/// A song record's envelope changes, read by name from the song's record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvelopeChanges {
    pub envelope_changes: Vec<EnvelopeChange>,
}

impl Named for EnvelopeChange {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.setting.visit_field("setting", v);
        self.value.visit_field("value", v);
        self.segments.visit_field("segments", v);
    }
}

impl Named for EnvelopeChanges {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.envelope_changes.visit_field("envelope_changes", v);
    }
}

impl Record for EnvelopeChanges {
    const KIND: &'static str = "songs";
}

/// A bank record as the notes read it (`banks/<name>`, by name).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub volume: u8,
    pub pan: u8,
    /// By program number.
    pub programs: Vec<Program>,
    /// The mixer's samples, by the tones' sample number - 1 (the bank's loading adds them).
    pub sounds: Vec<BankSound>,
}

/// A bank's sample in the mixer, and where it loops back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankSound {
    pub id: SampleId,
    pub loop_start: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub volume: u8,
    pub pan: u8,
    pub tones: Vec<Tone>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tone {
    /// Bit 2: reverb.
    pub mode: u8,
    pub volume: u8,
    pub pan: u8,
    pub centre: u8,
    pub fine: u8,
    pub lowest: u8,
    pub highest: u8,
    pub bend_down: u8,
    pub bend_up: u8,
    /// 1 the first sample, 0 none.
    pub sample: u16,
    /// Our envelope for it (its sustain the one of `sustain` going its way).
    pub envelope: EnvelopeRecord,
    /// Its sustain both ways and the way it goes, for a song's data entry that turns it.
    pub sustain: SustainWays,
    /// The envelope and sustain saved (the bank's own until a song changes them).
    pub saved_envelope: EnvelopeRecord,
    pub saved_sustain: SustainWays,
}

/// A tone's sustain going up and going down at its sustain speed, both made at conversion, and whether it goes
/// down: a song's data entry can turn it either way, or set a new speed (both ways again).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SustainWays {
    pub rising: SegmentRecord,
    pub falling: SegmentRecord,
    pub goes_down: bool,
}

impl SustainWays {
    /// The sustain going its way.
    pub fn segment(&self) -> SegmentRecord {
        if self.goes_down { self.falling } else { self.rising }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnvelopeRecord {
    pub attack: SegmentRecord,
    pub decay: SegmentRecord,
    pub sustain: SegmentRecord,
    pub release: SegmentRecord,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SegmentRecord {
    pub exponential: bool,
    pub rising: bool,
    pub time: f32,
    pub to_level: f32,
    /// A falling exponential's floor below silence (engine::mixer's envelope).
    pub floor: f32,
}

impl SegmentRecord {
    fn segment(self) -> Segment {
        let curve = if self.exponential { Curve::Exponential } else { Curve::Linear };
        Segment { curve, rising: self.rising, time: self.time, to_level: self.to_level, floor: self.floor }
    }
}

impl EnvelopeRecord {
    pub fn envelope(&self) -> Envelope {
        Envelope {
            attack: self.attack.segment(),
            decay: self.decay.segment(),
            sustain: self.sustain.segment(),
            release: self.release.segment(),
        }
    }
}

impl Named for Bank {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.volume.visit_field("volume", v);
        self.pan.visit_field("pan", v);
        self.programs.visit_field("programs", v);
    }
}

impl Record for Bank {
    const KIND: &'static str = "banks";
}

impl Named for Program {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.volume.visit_field("volume", v);
        self.pan.visit_field("pan", v);
        self.tones.visit_field("tones", v);
    }
}

impl Named for Tone {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.mode.visit_field("mode", v);
        self.volume.visit_field("volume", v);
        self.pan.visit_field("pan", v);
        self.centre.visit_field("centre", v);
        self.fine.visit_field("fine", v);
        self.lowest.visit_field("lowest", v);
        self.highest.visit_field("highest", v);
        self.bend_down.visit_field("bend_down", v);
        self.bend_up.visit_field("bend_up", v);
        self.sample.visit_field("sample", v);
        self.envelope.visit_field("envelope", v);
        self.sustain.visit_field("sustain", v);
        self.saved_envelope = self.envelope;
        self.saved_sustain = self.sustain;
    }
}

impl Named for SustainWays {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.rising.visit_field("rising", v);
        self.falling.visit_field("falling", v);
        self.goes_down.visit_field("goes_down", v);
    }
}

impl Named for EnvelopeRecord {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.attack.visit_field("attack", v);
        self.decay.visit_field("decay", v);
        self.sustain.visit_field("sustain", v);
        self.release.visit_field("release", v);
    }
}

impl Named for SegmentRecord {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.exponential.visit_field("exponential", v);
        self.rising.visit_field("rising", v);
        self.time.visit_field("time", v);
        self.to_level.visit_field("to_level", v);
        self.floor.visit_field("floor", v);
    }
}

impl Bank {
    /// Program `program` (by its number), its tones its own.
    pub fn program(&self, program: usize) -> Option<&Program> {
        self.programs.get(program)
    }

    pub fn program_mut(&mut self, program: usize) -> Option<&mut Program> {
        self.programs.get_mut(program)
    }
}

/// The notes' state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voices {
    /// The songs' channels, 16 a song (`song * 16 + number`), there once a song's event reaches them.
    pub channels: Vec<Channel>,
    /// The channel of the notes keyed on directly.
    pub direct: Channel,
    /// The voices, as many as notes need: one whose sound has ended is taken again before a new one is made.
    pub voices: Vec<Voice>,
    /// The banks open, by number.
    pub banks: Vec<Option<Bank>>,
    /// Each song's envelope changes (by song number), from its record.
    pub envelope_changes: Vec<Vec<EnvelopeChange>>,
    /// Mono, not stereo: every pan in the middle.
    pub mono: bool,
    /// Not 0: voices whose envelopes ended are not keyed off.
    pub key_off_mode: i16,
    /// The reverb type the game chose and its depths (0-0x7FFF a side).
    pub reverb_type: i32,
    pub reverb_left: i32,
    pub reverb_right: i32,
    /// Where the next tick falls in the coming frame, in billionths of a 96th of an output sample.
    pub next_tick: u64,
    /// The ticks since the last slower update.
    pub ticks: i32,
    /// The tick's place inside the frame, in output samples, for the commands it sends.
    pub(super) at: u32,
    /// What was sent, kept only when asked (the unit test's).
    pub(super) log: Option<Vec<Command>>,
    /// While a sound the controller plays too keys on: its shares on the controller (speaker, grips).
    pub(crate) controller: Option<[f32; 2]>,
    /// While a menu's sound keys on: it is the app's own, the whole game's volume (the pause's mute) leaves it alone.
    pub(crate) own: bool,
    /// Sound: Original's side, only in Original's own copy of this state (`sound::original`): the console's 24 voices
    /// and its samples. None in the game's own copy.
    pub exact: Option<Box<super::exact::Exact>>,
}

impl Voices {
    /// Channel `song`, `number` (made as a reset channel when first reached).
    pub fn channel(&mut self, owner: Owner) -> &mut Channel {
        match owner {
            Owner::Direct => &mut self.direct,
            Owner::Song { song, number } => {
                let i = song * 16 + number as usize;
                if self.channels.len() <= i {
                    self.channels.resize(i + 1, Channel::default());
                }
                &mut self.channels[i]
            }
        }
    }

    /// Channel `owner` as it is (a channel never reached: a reset one).
    pub fn channel_now(&self, owner: Owner) -> Channel {
        match owner {
            Owner::Direct => self.direct,
            Owner::Song { song, number } => self.channels.get(song * 16 + number as usize).copied().unwrap_or_default(),
        }
    }

    /// Bank `n` if it is open.
    pub fn bank(&self, n: i32) -> Option<&Bank> {
        usize::try_from(n).ok().and_then(|n| self.banks.get(n)).and_then(Option::as_ref)
    }

    pub fn bank_mut(&mut self, n: i32) -> Option<&mut Bank> {
        usize::try_from(n).ok().and_then(|n| self.banks.get_mut(n)).and_then(Option::as_mut)
    }

    /// Opens bank `n` with `bank` (its samples already in the mixer), its tones' envelopes saved.
    pub fn open_bank(&mut self, n: usize, bank: Bank) {
        if self.banks.len() <= n {
            self.banks.resize(n + 1, None);
        }
        self.banks[n] = Some(bank);
    }

    /// Keeps what is sent, for a test.
    #[cfg(test)]
    pub(crate) fn keep_log(&mut self) {
        self.log = Some(Vec::new());
    }

    #[cfg(test)]
    pub(crate) fn take_log(&mut self) -> Vec<Command> {
        self.log.as_mut().map(std::mem::take).unwrap_or_default()
    }
}

/// The mixer's rate for a pitch in the pitch table's units: the one conversion.
pub(super) fn rate_of(pitch: u16) -> f32 {
    pitch as f32 / PITCH_UNIT
}

/// The mixer's amount for a volume in the game's range: the one conversion.
pub(super) fn amount_of(volume: i32) -> f32 {
    volume as f32 / FULL_VOLUME
}

/// Sends `command` to the mixer (none in a headless run) at the tick's place inside the frame.
pub(super) fn send(v: &mut Voices, services: &mut Services<'_>, command: Command, envelope: Option<Envelope>, sample: Option<BankSound>) {
    if let Some(x) = v.exact.as_deref_mut() {
        use super::exact_notes as e;
        match command {
            Command::Volume { voice, left, right } => e::set_volumes(x, voice, left, right),
            Command::Pitch { voice, pitch } => e::set_pitch(x, voice, pitch),
            Command::Reverb { voice, on } => e::set_echo(x, voice, on),
            Command::KeyOff { voice } => {
                e::set_envelope(x, voice);
                e::let_go_until(x, super::exact::bit(voice));
            }
            Command::Cut { voice } => e::cut(x, voice),
            Command::Play { .. } => {}
        }
        if let Command::Play { voice, pitch, .. } | Command::Pitch { voice, pitch } = command {
            v.voices[voice].pitch = pitch;
        }
        return;
    }
    if let Some(log) = &mut v.log {
        log.push(command);
    }
    if let Command::Play { voice, pitch, .. } | Command::Pitch { voice, pitch } = command {
        v.voices[voice].pitch = pitch;
    }
    let at = When(v.at);
    let mixer = services.mixer;
    match command {
        Command::Play { voice, pitch, left, right, reverb } => {
            let (Some(mixer), Some(envelope), Some(sample)) = (mixer, envelope, sample) else { return };
            let spec = VoiceSpec {
                sample: sample.id,
                loop_start: sample.loop_start,
                rate: rate_of(pitch),
                left: amount_of(left),
                right: amount_of(right),
                envelope,
                reverb,
            };
            let id = mixer.play(spec, at);
            if let Some([speaker, grips]) = v.controller {
                mixer.on_controller(id, speaker, grips, at);
            }
            if v.own {
                mixer.own(id, at);
            }
            // The comparison build only: a song's voice also goes to the music's recording (compared with Version 1's).
            #[cfg(feature = "compare")]
            if v.voices[voice].owner.song().is_some() {
                mixer.mark_music(id, at);
            }
            v.voices[voice].sound = Some(id);
        }
        Command::Pitch { voice, pitch } => {
            if let (Some(mixer), Some(id)) = (mixer, v.voices[voice].sound) {
                mixer.set_rate(id, rate_of(pitch), at);
            }
        }
        Command::Volume { voice, left, right } => {
            if let (Some(mixer), Some(id)) = (mixer, v.voices[voice].sound) {
                mixer.set_volume(id, amount_of(left), amount_of(right), at);
            }
        }
        Command::Reverb { voice, on } => {
            if let (Some(mixer), Some(id)) = (mixer, v.voices[voice].sound) {
                mixer.set_reverb(id, on, at);
            }
        }
        Command::KeyOff { voice } => {
            if let (Some(mixer), Some(id)) = (mixer, v.voices[voice].sound) {
                mixer.key_off(id, at);
            }
        }
        Command::Cut { voice } => {
            if let (Some(mixer), Some(id)) = (mixer, v.voices[voice].sound.take()) {
                mixer.stop(id, at);
            }
        }
    }
}

/// The game's reverb choice sent: our settings for its type, and its depths.
pub(super) fn send_reverb(v: &Voices, services: &mut Services<'_>, settings: ReverbSettings) {
    if let Some(mixer) = services.mixer {
        mixer.reverb(&settings, v.reverb_left as f32 / FULL_DEPTH, v.reverb_right as f32 / FULL_DEPTH);
    }
}

/// Whether voice `vo`'s sound has ended (keyed off and released, or never made a sound): it can be taken again.
/// In a headless run, once its note is let go.
pub(super) fn ended(v: &mut Voices, services: &Services<'_>, vo: usize) -> bool {
    if let Some(x) = v.exact.as_deref_mut() {
        return x.state(super::exact::bit(vo)) == 0;
    }
    let voice = &v.voices[vo];
    match (services.mixer, voice.sound) {
        (Some(mixer), Some(id)) => !mixer.playing(id),
        (Some(_), None) => true,
        (None, _) => !voice.sounding,
    }
}

/// Whether voice `vo` is keyed on and silent: its envelope ended while held, or its sample played out (the mixer's
/// level of a sound no longer playing is 0). Version 1 reads both alike, a voice keyed on at level 0.
pub(super) fn envelope_ended(v: &Voices, services: &Services<'_>, vo: usize) -> bool {
    match (services.mixer, v.voices[vo].sound) {
        (Some(mixer), Some(id)) => v.voices[vo].sounding && mixer.envelope_level(id) <= 0.0,
        _ => false,
    }
}
