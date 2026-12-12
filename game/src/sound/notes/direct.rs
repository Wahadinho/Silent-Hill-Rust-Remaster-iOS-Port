// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Notes keyed on and off directly, not by a song (U8b): the sound effects. A note keyed on takes a voice whose
//! sound has ended (else a new one) and plays one tone of a bank's program, its voice playing for the direct
//! channel. A program's tones are its own, found by its number in its bank; a tone plays the notes it covers.

use engine::Services;

use super::notes::{cut, free_voice, release};
use super::pitch;
use super::voices::{self, Command, Owner};
use crate::World;

/// A note keyed on directly: bank `bank`'s program `program` at note `note`, at volumes `left`, `right` (0-127).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectNote {
    pub bank: i32,
    pub program: usize,
    pub note: i32,
    pub left: u16,
    pub right: u16,
}

/// One tone of a bank's program at a note and fine tune (1/128 notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneNote {
    pub bank: i32,
    pub program: usize,
    pub tone: usize,
    pub note: i32,
    pub fine: i32,
}

/// What keying on a note directly gave (`key_on`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyedOn {
    /// The voice the last tone covering the note plays on.
    Voice(usize),
    /// The last tone covering the note found no voice (Original's: its 24 voices all taken).
    NoVoice,
    /// No tone covers the note.
    NoTone,
}

impl KeyedOn {
    /// The voice as the game takes it: -1 for none, and `left` (the left volume it was asked at) when no tone covers
    /// the note (Version 1's own: its driver then gives back what its caller held there).
    pub fn voice_or(self, left: i32) -> i32 {
        match self {
            KeyedOn::Voice(vo) => vo as i32,
            KeyedOn::NoVoice => -1,
            KeyedOn::NoTone => left,
        }
    }
}

/// Keys on `n`: each of its program's tones that covers the note on a voice of its own. What the last of them gave
/// (`NoTone` when none covers the note).
pub fn key_on(w: &mut World, services: &mut Services<'_>, n: DirectNote) -> KeyedOn {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::direct_key_on(w, n);
    }
    let covering: Vec<usize> = match w.sound.voices.bank(n.bank).and_then(|b| b.program(n.program)) {
        Some(p) => p.tones.iter().enumerate().filter(|(_, t)| covers(t, n.note)).map(|(i, _)| i).collect(),
        None => Vec::new(),
    };
    let mut last = None;
    for tone in covering {
        let free = free_voice(&mut w.sound.voices, services);
        let t = ToneNote { bank: n.bank, program: n.program, tone, note: n.note, fine: 0 };
        if play_tone(w, services, free, t, n.left as i32, n.right as i32) {
            last = Some(free);
        }
    }
    last.map_or(KeyedOn::NoTone, KeyedOn::Voice)
}

/// The last note that plays directly: the songs' notes run 0 to 127, and a note past them plays nothing even on a
/// tone that says it covers it (a bank on the disc has one covering up to 159).
const LAST_NOTE: i32 = 127;

/// Tone `t` has a sample and covers note `note`, a note that plays directly.
pub(super) fn covers(t: &voices::Tone, note: i32) -> bool {
    t.sample != 0 && t.lowest as i32 <= note && t.highest as i32 >= note && note <= LAST_NOTE
}

/// Keys off note `note` of bank `bank`'s program `program` on every voice that plays it directly, with its tone's
/// release.
pub fn key_off(w: &mut World, services: &mut Services<'_>, bank: i32, program: usize, note: i32) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::direct_key_off(w, bank, program, note);
    }
    let v = &mut w.sound.voices;
    for vo in 0..v.voices.len() {
        let voice = v.voices[vo];
        if voice.playing != 0
            && voice.owner == Owner::Direct
            && voice.note as i32 == note
            && voice.bank as i32 == bank
            && voice.program as usize == program
        {
            v.voices[vo].playing = 0;
            v.voices[vo].note = 0;
            release(v, services, vo);
        }
    }
}

/// Plays tone `t` on voice `vo` at volumes `left`, `right` (0-127), with the bank's, program's and tone's volumes
/// and pans, the tone's sample, envelope and reverb. False, and nothing played, when the bank, program or tone is
/// not there, the tone has no sample or does not cover the note.
pub(super) fn play_tone(w: &mut World, services: &mut Services<'_>, vo: usize, t: ToneNote, left: i32, right: i32) -> bool {
    let (note, fine) = (t.note, t.fine);
    let v = &mut w.sound.voices;
    let Some(b) = v.bank(t.bank) else { return false };
    let (bank_volume, bank_pan) = (b.volume as i32, b.pan as i32);
    let Some(p) = b.program(t.program) else { return false };
    let (program_volume, program_pan) = (p.volume, p.pan);
    let Some(tone) = p.tones.get(t.tone).cloned().filter(|tone| covers(tone, note)) else { return false };
    let sample = b.sounds.get(tone.sample as usize - 1).copied();
    while v.voices.len() <= vo {
        v.voices.push(Default::default());
    }
    cut(v, services, vo);
    // The voice is this note's now: the sound effect last played there is not on it any more (the one that plays this
    // note is kept after the key on, `requests`).
    w.sound.requests.forget_voice(vo);
    let mono = v.mono;
    let x = &mut v.voices[vo];
    x.envelope = Some(tone.envelope.envelope());
    x.centre = tone.centre;
    x.fine = tone.fine;
    x.bend_down = tone.bend_down;
    x.bend_up = tone.bend_up;
    x.program = t.program as u8;
    x.tone = t.tone as u16;
    // The note the voice plays, a whole note past it for each 256 of fine tune.
    x.note = (note + (fine >> 8)) as u16;
    x.owner = Owner::Direct;
    x.playing = 1;
    x.program_volume = program_volume;
    x.program_pan = program_pan;
    x.tone_volume = tone.volume;
    x.tone_pan = tone.pan;
    x.bank = t.bank as u8;
    let pan = (bank_pan + program_pan as i32 + tone.pan as i32 - 0x80).clamp(0, 0x7F);
    x.pan = pan as u16;
    let full = (bank_volume * program_volume as i32 * tone.volume as i32) >> 7;
    // The far side of the pan is quieter, the near side full.
    let (mut l, mut r) = if pan >= 0x40 { (((0x40 - (pan & 0x3F)) * (full * 2)) >> 7, full) } else { (full, (pan * (full * 2)) >> 7) };
    l = (l * bank_volume) >> 7;
    x.left = ((l * left) >> 7) as u16;
    r = (r * bank_volume) >> 7;
    x.right = ((r * right) >> 7) as u16;
    if mono {
        let both = (x.left as i32 + x.right as i32) >> 1;
        x.right = both as u16;
        x.left = both as u16;
    }
    let (l, r, envelope) = (x.left as i16 as i32, x.right as i16 as i32, x.envelope);
    let pitch = pitch::note_pitch(&w.data.pitches, note as i16, fine as i16, tone.centre as i16, tone.fine as i16);
    let command = Command::Play { voice: vo, pitch, left: l, right: r, reverb: tone.mode & 4 != 0 };
    voices::send(v, services, command, envelope, sample);
    v.voices[vo].sounding = true;
    true
}

/// Keys on tone `t` at volumes `left`, `right` (0-127) on a voice whose sound has ended (else a new one): the voice,
/// or None when it could not play.
pub fn key_on_tone(w: &mut World, services: &mut Services<'_>, t: ToneNote, left: i32, right: i32) -> Option<usize> {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::key_on_tone(w, t, left, right);
    }
    let vo = free_voice(&mut w.sound.voices, services);
    play_tone(w, services, vo, t, left, right).then_some(vo)
}

/// Keys on tone `t` at volumes `left`, `right` (0-127) on voice `vo`, a voice of the sound's own (the radio's
/// loops', `RADIO_VOICES`): what it still plays there is cut first. Whether it could play.
pub fn key_on_voice(w: &mut World, services: &mut Services<'_>, vo: usize, t: ToneNote, left: i32, right: i32) -> bool {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::play_tone(w, vo, t, left, right);
    }
    play_tone(w, services, vo, t, left, right)
}

/// Keys off voice `vo` if it plays a note keyed on directly, with its tone's release.
pub fn key_off_voice(w: &mut World, services: &mut Services<'_>, vo: usize) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::key_off_voice(w, vo);
    }
    let v = &mut w.sound.voices;
    if v.voices.get(vo).is_some_and(|x| x.playing != 0 && x.owner == Owner::Direct) {
        v.voices[vo].playing = 0;
        v.voices[vo].note = 0;
        release(v, services, vo);
    }
}

/// Cuts voice `vo` if it plays a note keyed on directly.
pub fn cut_voice(w: &mut World, services: &mut Services<'_>, vo: usize) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::cut_voice(w, vo);
    }
    let v = &mut w.sound.voices;
    if v.voices.get(vo).is_some_and(|x| x.playing != 0 && x.owner == Owner::Direct) {
        v.voices[vo].playing = 0;
        v.voices[vo].note = 0;
        cut(v, services, vo);
    }
}

/// The pitch last sent for voice `vo`'s note (0 for a voice never keyed on).
pub fn voice_pitch(w: &World, vo: usize) -> u16 {
    w.sound.voices.voices.get(vo).map_or(0, |v| v.pitch)
}

/// Changes voice `vo`'s sound as it plays: its volumes `left`, `right` (the voice's own range) and its pitch `pitch`,
/// at the frame's place; the voice's own volumes and note are left as they are.
pub fn change_voice(w: &mut World, services: &mut Services<'_>, vo: usize, left: i32, right: i32, pitch: u16) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::change_voice(w, vo, left, right, pitch);
    }
    let v = &mut w.sound.voices;
    if vo >= v.voices.len() {
        return;
    }
    voices::send(v, services, Command::Volume { voice: vo, left, right }, None, None);
    voices::send(v, services, Command::Pitch { voice: vo, pitch }, None, None);
}

/// The game reads a voice's words back after keying a sound on (its pitch): in Original, the step it costs.
pub fn read_back(w: &mut World, vo: usize) {
    if w.sound.voices.exact.is_some() {
        super::exact_notes::read_back(w, vo);
    }
}
