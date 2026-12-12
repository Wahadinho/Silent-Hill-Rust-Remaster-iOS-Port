// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The driver's work in Sound: Original (only in Original's own copy of the driver's state, `Voices::exact` set):
//! the same rules as notes.rs, with the console's 24 voices and the sound steps Version 1's driver takes, in its
//! order, so each word lands on Version 1's sample. A voice is chosen by asking the voices' states in turn; a note is
//! let go, cut or silenced and then asked again until it reads let go.

use engine::Services;

use super::exact::{Exact, Words, bit, field, VOICES};
use super::voices::{Owner, Voices};
use super::{pitch, volume};
use crate::World;

/// Original's side of the driver, which is there in Original's copy.
pub(crate) fn exact(v: &mut Voices) -> &mut Exact {
    v.exact.as_deref_mut().expect("Original's copy of the driver")
}

/// Voices `voices` let go, again until the first of them reads let go.
pub(crate) fn let_go_until(x: &mut Exact, voices: u32) {
    loop {
        x.key(false, voices);
        let state = x.state(voices);
        if state == 2 || state == 0 || state < 0 {
            break;
        }
    }
}

/// Voice `vo`'s envelope words set back to those it was started with (before it is let go).
pub(crate) fn set_envelope(x: &mut Exact, vo: usize) {
    let (envelope, _) = x.envelopes[vo];
    x.set(vo, &Words { fields: field::ENVELOPE, envelope, ..Words::default() });
}

/// Voice `vo`'s envelope cleared (its release at once), then let go.
pub(crate) fn cut(x: &mut Exact, vo: usize) {
    x.set(vo, &Words { fields: field::ENVELOPE, envelope: [0, 0], ..Words::default() });
    let_go_until(x, bit(vo));
}

/// Voice `vo`'s volumes.
pub(crate) fn set_volumes(x: &mut Exact, vo: usize, left: i32, right: i32) {
    x.set(vo, &Words { fields: field::VOLUMES, left: left as i16, right: right as i16, ..Words::default() });
}

/// Voice `vo`'s pitch.
pub(crate) fn set_pitch(x: &mut Exact, vo: usize, pitch: u16) {
    x.set(vo, &Words { fields: field::PITCH, pitch, ..Words::default() });
}

/// Voice `vo` into the echo or out of it, asking again until it is as asked.
pub(crate) fn set_echo(x: &mut Exact, vo: usize, on: bool) {
    while (x.echo_get() & bit(vo) != 0) != on {
        x.echo_set(on, bit(vo));
    }
}

/// The first voice for which `found` holds.
fn first(found: impl FnMut(usize) -> bool) -> Option<usize> {
    (0..VOICES).find_map({
        let mut found = found;
        move |vo| found(vo).then_some(vo)
    })
}

/// A voice for a note of `owner`'s: the first let go and silent; else the first let go; unless `only_free`, else
/// the first already playing this note for this channel; else the first not playing; else none (the tone is dropped).
fn free_voice(v: &mut Voices, owner: Owner, note: u16, only_free: bool) -> Option<usize> {
    let x = v.exact.as_deref_mut().expect("Original's copy");
    if let Some(vo) = first(|vo| x.state(bit(vo)) == 0) {
        return Some(vo);
    }
    if let Some(vo) = first(|vo| matches!(x.state(bit(vo)), 0 | 2)) {
        return Some(vo);
    }
    if only_free {
        return None;
    }
    if let Some(vo) = first(|vo| v.voices[vo].owner == owner && v.voices[vo].note == note) {
        return Some(vo);
    }
    first(|vo| v.voices[vo].playing == 0)
}

/// Keys on note `note` at velocity `velocity` on song `song`'s channel `number`, as notes::key_on, with the console's
/// voice choice, words and steps.
pub(crate) fn key_on(w: &mut World, _services: &mut Services<'_>, song: usize, number: u8, note: u8, velocity: u8) {
    let owner = Owner::Song { song, number };
    let song_bank = w.songs.songs.list.get(song).map_or(-1, |s| s.bank);
    let (song_left, song_right) = w.songs.songs.list.get(song).map_or((127, 127), |s| (s.left_volume, s.right_volume));
    let master = w.songs.songs.list.get(song).map_or(127, |s| s.master_volume);
    let v = &mut w.sound.voices;
    let program_no = v.channel(owner).program as usize;
    let channel_bank = v.channel(owner).bank;
    let bank_no = if channel_bank > 16 { song_bank } else { channel_bank as i32 };
    let Some(program) = v.bank(bank_no).and_then(|b| b.program(program_no)) else { return };
    let (program_volume, program_pan, tone_count) = (program.volume, program.pan, program.tones.len());

    for i in 0..tone_count {
        let bank = v.bank(bank_no).expect("open");
        let tone = bank.programs[program_no].tones[i].clone();
        if tone.sample == 0 || note < tone.lowest || tone.highest < note {
            continue;
        }
        let mut gliding = false;
        let mut found = None;
        if v.channel(owner).mono != 0 {
            match first(|vo| v.voices[vo].owner == owner) {
                Some(vo) => {
                    found = Some(vo);
                    if v.voices[vo].playing == 0 {
                        cut(exact(v), vo);
                    } else {
                        gliding = true;
                    }
                }
                None => found = free_voice(v, owner, note as u16, true),
            }
        }
        let from = super::notes::start_portamento(v, owner, note);
        let vo = match found {
            Some(vo) => vo,
            None => match free_voice(v, owner, note as u16, false) {
                Some(vo) => vo,
                None => continue,
            },
        };
        if v.channel(owner).mono == 0 {
            cut(exact(v), vo);
        }
        let (start, envelope) = match exact(v).bank(bank_no) {
            Some(b) => (b.start(tone.sample), b.envelope(program_no, i)),
            None => (0, [0, 0]),
        };
        let attack = if envelope[0] & 0x80 == 0 { 1 } else { 5 };
        exact(v).envelopes[vo] = (envelope, attack);

        let channel = v.channel(owner);
        channel.last_note = note;
        channel.velocity = velocity;
        channel.modulation_depth = 0;
        let channel = *channel;
        let voice = &mut v.voices[vo];
        voice.envelope = Some(tone.envelope.envelope());
        voice.centre = tone.centre;
        voice.fine = tone.fine;
        voice.bend_down = tone.bend_down;
        voice.bend_up = tone.bend_up;
        voice.program = program_no as u8;
        voice.tone = i as u16;
        voice.note = from & 0x7F;
        voice.base_note = from & 0x7F;
        voice.owner = owner;
        voice.playing = 1;
        voice.program_volume = program_volume;
        voice.program_pan = program_pan;
        voice.tone_volume = tone.volume;
        voice.tone_pan = tone.pan;
        voice.velocity = velocity;
        super::notes::take_swings(voice, &channel);

        volume::compute(v, song_bank, master, vo);
        let voice = v.voices[vo];
        let left = voice.left as i32 * song_left as i32 >> 7;
        let mut right = voice.right as i32 * song_right as i32 >> 7;
        if channel.wide != 0 {
            right = (right as i16).wrapping_neg() as i32;
        }
        let voice = &mut v.voices[vo];
        voice.pedal = channel.pedal;
        voice.note = (note & 0x7F) as u16;
        voice.bend_at_key_on = channel.bend as u16;
        voice.bend_used = 0xFFFF;
        let voice = *voice;
        let pitches = &w.data.pitches;
        let pitch = if channel.bend_mode < 64 {
            let p = (voice.vibrato.out as i32)
                .wrapping_add(channel.modulation_depth as i32)
                .wrapping_add(channel.portamento_depth as i32)
                .wrapping_add((voice.base_note as i32) << 7)
                .wrapping_add(pitch::bend(&voice, channel.bend as u32)) as i16;
            pitch::note_pitch(pitches, p >> 7, p & 0x7F, tone.centre as i16, tone.fine as i16)
        } else {
            v.channel(owner).bend = 64;
            pitch::note_pitch(pitches, from as i16, 0, tone.centre as i16, tone.fine as i16)
        };
        let reverb = match v.channel(owner).reverb {
            0 => tone.mode & 4 != 0,
            1 => false,
            _ => true,
        };
        let (left, right) = (left as i16, right as i16);
        let x = exact(v);
        let words = Words { fields: field::VOLUMES | field::PITCH | field::START | field::ENVELOPE, left, right, pitch, start, envelope, ..Words::default() };
        // The driver fills its record for the note whether or not it starts it.
        x.fill_record(vo, &words);
        if !gliding && (left | right) != 0 {
            x.start_with(vo, &words);
            // The original asks once after the start, for voice 0's state when this is voice 0, else for no voice.
            x.state(u32::from(bit(vo) == 1));
            v.voices[vo].sounding = true;
        }
        set_echo(exact(v), vo, reverb);
    }
}

/// Lets go of note `note` on song `song`'s channel `number`, as notes::key_off, then all of them once more.
pub(crate) fn key_off(w: &mut World, song: usize, number: u8, note: u8) {
    let owner = Owner::Song { song, number };
    let v = &mut w.sound.voices;
    let mut voices = 0;
    for vo in 0..VOICES {
        let voice = v.voices[vo];
        if voice.owner == owner && note as u16 == voice.note {
            if !voice.pedal {
                let x = exact(v);
                set_envelope(x, vo);
                voices |= bit(vo);
                let_go_until(x, bit(vo));
                v.voices[vo].playing = 0;
                v.voices[vo].sounding = false;
            } else {
                v.voices[vo].velocity = voice.velocity | 0x80;
            }
        }
    }
    if voices != 0 {
        let_go_until(exact(v), voices);
    }
}

/// Silences song `song`'s voices, as notes::silence_song, then lets them all go once more without asking.
pub(crate) fn silence_song(w: &mut World, song: usize) {
    let v = &mut w.sound.voices;
    let mut voices = 0;
    for vo in 0..VOICES {
        if v.voices[vo].owner.song() != Some(song) {
            continue;
        }
        set_volumes(exact(v), vo, 0, 0);
        super::notes::silence_voice(&mut v.voices[vo]);
        voices |= bit(vo);
        cut(exact(v), vo);
        v.voices[vo].sounding = false;
    }
    for number in 0..16 {
        v.channel(Owner::Song { song, number }).reset();
    }
    exact(v).key(false, voices);
}

/// Silences everything, as notes::silence_all.
pub(crate) fn silence_all(w: &mut World) {
    for song in 0..2 {
        silence_song(w, song);
    }
    let v = &mut w.sound.voices;
    let mut voices = 0;
    for vo in 0..VOICES {
        set_volumes(exact(v), vo, 0, 0);
        let voice = &mut v.voices[vo];
        voice.playing = 0;
        voice.pan = 64;
        voice.bend_used = 64;
        voice.bend_at_key_on = 64;
        voices |= bit(vo);
        cut(exact(v), vo);
        v.voices[vo].sounding = false;
    }
    super::notes::reset_direct(&mut v.direct);
    let_go_until(exact(v), voices);
}

/// The voices whose envelopes ended while keyed on: at the second check, let go and freed (the effects forget them);
/// then all of them let go once more.
pub(crate) fn auto_key_off(w: &mut World) {
    let v = &mut w.sound.voices;
    let mut voices = 0;
    if v.key_off_mode == 0 {
        for vo in 0..VOICES {
            if v.voices[vo].playing == 0 || exact(v).state(bit(vo)) != 3 {
                continue;
            }
            if v.voices[vo].playing >= 2 {
                voices |= bit(vo);
                let_go_until(exact(v), bit(vo));
                v.voices[vo].playing = 0;
                w.sound.requests.forget_voice(vo);
            } else {
                v.voices[vo].playing += 1;
            }
        }
    }
    if voices != 0 {
        exact(&mut w.sound.voices).key(false, voices);
    }
}

// ---- The notes keyed directly (the game's sound effects) ----

/// A voice for a direct note: the first let go and silent, else the first not playing, else none.
fn free_direct(v: &mut Voices) -> Option<usize> {
    let x = v.exact.as_deref_mut().expect("Original's copy");
    if let Some(vo) = first(|vo| x.state(bit(vo)) == 0) {
        return Some(vo);
    }
    first(|vo| v.voices[vo].playing == 0)
}

/// Keys on each tone of program `n.program` that covers the note (Version 1's driver: a tone with a sample whose range
/// holds the note), each on a voice of its own: what the last of them gave, its voice or none (no voice free, or a note
/// past the driver's range: `play_tone`), as Version 1 keeps the last tone's own outcome; `NoTone` when none covers
/// it. The driver's busy mark cleared at its end.
pub(crate) fn direct_key_on(w: &mut World, n: super::DirectNote) -> super::KeyedOn {
    let covering: Vec<usize> = match w.sound.voices.bank(n.bank).and_then(|b| b.program(n.program)) {
        Some(p) => p.tones.iter().enumerate().filter(|(_, t)| t.sample != 0 && t.lowest as i32 <= n.note && n.note <= t.highest as i32).map(|(i, _)| i).collect(),
        None => Vec::new(),
    };
    let mut last = super::KeyedOn::NoTone;
    for tone in covering {
        last = super::KeyedOn::NoVoice;
        let Some(vo) = free_direct(&mut w.sound.voices) else { continue };
        let t = super::ToneNote { bank: n.bank, program: n.program, tone, note: n.note, fine: 0 };
        if play_tone(w, vo, t, n.left as i32, n.right as i32) {
            last = super::KeyedOn::Voice(vo);
        }
    }
    not_busy(w);
    last
}

/// The driver's busy mark cleared, as a call of Version 1's ends that sets it at its start and clears it at its end
/// whatever the tone it keyed on gave (a key-on of the game's sound effects, `direct_key_on` and `key_on_tone`).
fn not_busy(w: &mut World) {
    let x = exact(&mut w.sound.voices);
    x.stuck_busy = false;
    x.stuck_now = false;
}

/// Tone `t` keyed on on a free voice, as direct::key_on_tone: its voice, or None (no voice free, or it could not play).
/// The driver's busy mark is cleared at its end: only a tone keyed on a voice of its caller's own (the radio's,
/// `play_tone` straight) leaves it set.
pub(crate) fn key_on_tone(w: &mut World, t: super::ToneNote, left: i32, right: i32) -> Option<usize> {
    let played = free_direct(&mut w.sound.voices).filter(|&vo| play_tone(w, vo, t, left, right));
    not_busy(w);
    played
}

/// Tone `t` keyed on on voice `vo` (cut first), as direct::play_tone, with the console's words (its loop place its
/// start) and the echo set once.
pub(crate) fn play_tone(w: &mut World, vo: usize, t: super::ToneNote, left: i32, right: i32) -> bool {
    let (note, fine) = (t.note, t.fine);
    // Version 1's order: a tone, program or note past the driver's range first (the busy mark not touched), then the
    // voice, then a tone with no sample (the driver left busy), then the note's range.
    if t.tone >= 16 || t.program >= 128 || note >= 128 || vo >= VOICES {
        return false;
    }
    let v = &mut w.sound.voices;
    let Some(b) = v.bank(t.bank) else { return false };
    let (bank_volume, bank_pan) = (b.volume as i32, b.pan as i32);
    let Some(p) = b.program(t.program) else { return false };
    let (program_volume, program_pan) = (p.volume, p.pan);
    if p.tones.get(t.tone).is_some_and(|tone| tone.sample == 0) {
        // The original returns here with the driver left busy.
        let x = exact(v);
        x.stuck_busy = true;
        x.stuck_now = true;
        return false;
    }
    let Some(tone) = p.tones.get(t.tone).cloned().filter(|tone| super::direct::covers(tone, note)) else { return false };
    cut(exact(v), vo);
    let (start, envelope) = match exact(v).bank(t.bank) {
        Some(b) => (b.start(tone.sample), b.envelope(t.program, t.tone)),
        None => (0, [0, 0]),
    };
    let attack = if envelope[0] & 0x80 == 0 { 1 } else { 5 };
    exact(v).envelopes[vo] = (envelope, attack);
    let mono = v.mono;
    let x = &mut v.voices[vo];
    x.envelope = Some(tone.envelope.envelope());
    x.centre = tone.centre;
    x.fine = tone.fine;
    x.bend_down = tone.bend_down;
    x.bend_up = tone.bend_up;
    x.program = t.program as u8;
    x.tone = t.tone as u16;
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
    let (l, r) = (x.left as i16, x.right as i16);
    let pitch = pitch::note_pitch(&w.data.pitches, note as i16, fine as i16, tone.centre as i16, tone.fine as i16);
    let v = &mut w.sound.voices;
    v.voices[vo].pitch = pitch;
    v.voices[vo].sounding = true;
    let x = exact(v);
    let words = Words {
        fields: field::VOLUMES | field::PITCH | field::START | field::ENVELOPE | field::LOOP,
        left: l,
        right: r,
        pitch,
        start,
        loop_at: start,
        envelope,
        ..Words::default()
    };
    x.start_with_own(vo, &words);
    x.state(u32::from(bit(vo) == 1));
    x.echo_set(tone.mode & 4 != 0, bit(vo));
    true
}

/// A direct note let go: each voice playing it, its envelope set back and let go twice, then all of them once more.
pub(crate) fn direct_key_off(w: &mut World, bank: i32, program: usize, note: i32) {
    let v = &mut w.sound.voices;
    let mut voices = 0;
    for vo in 0..VOICES {
        let voice = v.voices[vo];
        if voice.playing != 0 && voice.owner == Owner::Direct && voice.note as i32 == note && voice.bank as i32 == bank && voice.program as usize == program {
            voices |= bit(vo);
            v.voices[vo].playing = 0;
            v.voices[vo].note = 0;
            v.voices[vo].sounding = false;
            let x = exact(v);
            set_envelope(x, vo);
            x.key(false, bit(vo));
            set_envelope(x, vo);
            x.key(false, bit(vo));
        }
    }
    exact(v).key(false, voices);
}

/// A direct voice let go (only one playing a direct note): its envelope set back, let go, then both again until it
/// reads let go.
pub(crate) fn key_off_voice(w: &mut World, vo: usize) {
    let v = &mut w.sound.voices;
    if v.voices.get(vo).is_none_or(|x| x.playing == 0 || x.owner != Owner::Direct) {
        return;
    }
    v.voices[vo].playing = 0;
    v.voices[vo].note = 0;
    v.voices[vo].sounding = false;
    let x = exact(v);
    set_envelope(x, vo);
    x.key(false, bit(vo));
    loop {
        set_envelope(x, vo);
        x.key(false, bit(vo));
        let state = x.state(bit(vo));
        if state == 2 || state == 0 || state < 0 {
            break;
        }
    }
}

/// A direct voice cut (only one playing a direct note).
pub(crate) fn cut_voice(w: &mut World, vo: usize) {
    let v = &mut w.sound.voices;
    if v.voices.get(vo).is_none_or(|x| x.playing == 0 || x.owner != Owner::Direct) {
        return;
    }
    v.voices[vo].playing = 0;
    v.voices[vo].note = 0;
    v.voices[vo].sounding = false;
    let x = exact(v);
    set_envelope(x, vo);
    x.set(vo, &Words { fields: field::ENVELOPE, envelope: [0, 0], ..Words::default() });
    x.key(false, bit(vo));
    let_go_until(x, bit(vo));
}

/// A playing sound changed: its words read back, then its volumes and pitch set together.
pub(crate) fn change_voice(w: &mut World, vo: usize, left: i32, right: i32, pitch: u16) {
    let v = &mut w.sound.voices;
    if vo >= VOICES {
        return;
    }
    v.voices[vo].pitch = pitch;
    let x = exact(v);
    x.read_back(vo);
    x.set_own(vo, &Words { fields: field::VOLUMES | field::PITCH, left: left as i16, right: right as i16, pitch, ..Words::default() });
}

/// A voice's words read back (the game reads the pitch a sound started at).
pub(crate) fn read_back(w: &mut World, vo: usize) {
    if vo < VOICES {
        exact(&mut w.sound.voices).read_back(vo);
    }
}

