// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Notes keyed on and off (U8b): a voice found for a note, each of the program's tones that covers the note keyed on
//! with its sample, envelope, volume and pitch; notes let go (held while the pedal is down); a song's or every voice
//! silenced and the channels reset.
//!
//! The voice choice keeps its rules among the sounds playing, with no table of places and no count: the first voice
//! whose sound has ended, else a new one, so every note gets a voice of its own (the original's stealing of a
//! releasing or sounding voice, when its 24 were taken, is never reached). The radio's two loops alone have voices
//! of their own (`RADIO_VOICES`), given to no other note.

use engine::Services;

use super::pitch;
use super::voices::{self, Command, Owner, Voices};
use super::volume;
use crate::World;

/// The radio's two loops' own voices, the game's choice (Version 1's audio/sfx.rs:22-24): its interference on 22, its
/// static on 23, keyed on, changed and stopped there by number. No other note is given them, so the static starting,
/// changing or stopping never touches another sound.
pub const RADIO_VOICES: [usize; 2] = [22, 23];

/// A voice for a note: the first whose sound has ended, else a new one; never one of the radio's own.
pub(super) fn free_voice(v: &mut Voices, services: &Services<'_>) -> usize {
    if let Some(vo) = (0..v.voices.len()).find(|&vo| !RADIO_VOICES.contains(&vo) && voices::ended(v, services, vo)) {
        return vo;
    }
    while RADIO_VOICES.contains(&v.voices.len()) {
        v.voices.push(Default::default());
    }
    v.voices.push(Default::default());
    v.voices.len() - 1
}

/// Voice `vo` cut at once (its release cleared, keyed off).
pub(super) fn cut(v: &mut Voices, services: &mut Services<'_>, vo: usize) {
    if v.voices[vo].sound.is_some() || v.voices[vo].sounding {
        voices::send(v, services, Command::Cut { voice: vo }, None, None);
    }
    v.voices[vo].sounding = false;
}

/// Voice `vo` let go with its tone's release.
pub(super) fn release(v: &mut Voices, services: &mut Services<'_>, vo: usize) {
    voices::send(v, services, Command::KeyOff { voice: vo }, None, None);
    v.voices[vo].sounding = false;
}

/// Sets up channel `owner`'s portamento for a new note `note` (from its last note); the note the pitch starts from.
pub(super) fn start_portamento(v: &mut Voices, owner: Owner, note: u8) -> u16 {
    let channel = v.channel(owner);
    if channel.portamento == 0 {
        channel.portamento_depth = 0;
        return note as u16;
    }
    let mut from = (channel.last_note & 0x7F) as u16;
    channel.portamento_depth = 0;
    let last = channel.last_note;
    let steps = |c: &mut super::voices::Channel, distance: i32| {
        c.portamento_limit = (distance << 7) as u16;
        c.portamento_step = (c.portamento_limit as i32 * 4 / c.portamento as i32) as i16;
    };
    if last < note {
        channel.portamento_rising = true;
        steps(channel, note as i32 - last as i32);
    } else if last == note {
        channel.portamento_step = 0;
        from = note as u16;
    } else {
        channel.portamento_rising = false;
        steps(channel, last as i32 - note as i32);
    }
    from
}

/// Keys on note `note` at velocity `velocity` on song `song`'s channel `number`: each tone of the channel's program
/// (in its bank, else the song's) that covers the note, on a voice of its own (in mono, the channel's voice: a note
/// still sounding there glides on without a new key on), with the tone's sample, envelope, volumes and pitch, the
/// channel's vibrato, tremolo and random pitch, and its reverb (the tone's, or the channel's).
pub(super) fn key_on(w: &mut World, services: &mut Services<'_>, song: usize, number: u8, note: u8, velocity: u8) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::key_on(w, services, song, number, note, velocity);
    }
    let owner = Owner::Song { song, number };
    let song_bank = w.songs.songs.list.get(song).map_or(-1, |s| s.bank);
    let (song_left, song_right) = w.songs.songs.list.get(song).map_or((127, 127), |s| (s.left_volume, s.right_volume));
    let v = &mut w.sound.voices;
    let program_no = v.channel(owner).program as usize;
    let channel_bank = v.channel(owner).bank;
    let bank_no = if channel_bank > 16 { song_bank } else { channel_bank as i32 };
    let Some(program) = v.bank(bank_no).and_then(|b| b.program(program_no)) else { return };
    let (program_volume, program_pan, tone_count) = (program.volume, program.pan, program.tones.len());

    for i in 0..tone_count {
        let bank = v.bank(bank_no).expect("open");
        let tone = bank.programs[program_no].tones[i].clone();
        let sample = (tone.sample as usize).checked_sub(1).and_then(|s| bank.sounds.get(s).copied());
        if tone.sample == 0 || note < tone.lowest || tone.highest < note {
            continue;
        }
        let mut gliding = false;
        let mut found = None;
        if v.channel(owner).mono != 0 {
            match v.voices.iter().position(|x| x.owner == owner) {
                Some(vo) => {
                    found = Some(vo);
                    if v.voices[vo].playing == 0 {
                        cut(v, services, vo);
                    } else {
                        gliding = true;
                    }
                }
                None => found = Some(free_voice(v, services)),
            }
        }
        let from = start_portamento(v, owner, note);
        let vo = match found {
            Some(vo) => vo,
            None => free_voice(v, services),
        };
        if v.channel(owner).mono == 0 {
            cut(v, services, vo);
        }
        // The voice is this note's now: the sound effect last played there is not on it any more.
        w.sound.requests.forget_voice(vo);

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

        take_swings(voice, &channel);

        volume::compute(v, song_bank, w.songs.songs.list.get(song).map_or(127, |s| s.master_volume), vo);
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
        if !gliding && (right as i16 | left as i16) != 0 {
            let command = Command::Play { voice: vo, pitch, left: left as i16 as i32, right: right as i16 as i32, reverb };
            voices::send(v, services, command, voice.envelope, sample);
            v.voices[vo].sounding = true;
        } else {
            // Every key-on sets the voice's reverb, gliding or not; a Play carries it, else the sound still going.
            voices::send(v, services, Command::Reverb { voice: vo, on: reverb }, None, None);
        }
    }
}

/// Lets go of note `note` on song `song`'s channel `number`: each voice playing it is keyed off with its tone's
/// release (with the pedal down, marked to be keyed off when the pedal comes up).
pub(super) fn key_off(w: &mut World, services: &mut Services<'_>, song: usize, number: u8, note: u8) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::key_off(w, song, number, note);
    }
    let owner = Owner::Song { song, number };
    let v = &mut w.sound.voices;
    for vo in 0..v.voices.len() {
        let voice = v.voices[vo];
        if voice.owner == owner && note as u16 == voice.note {
            if !voice.pedal {
                release(v, services, vo);
                v.voices[vo].playing = 0;
            } else {
                v.voices[vo].velocity = voice.velocity | 0x80;
            }
        }
    }
}

/// Silences song `song`'s voices and resets its 16 channels (volume, expression 127, pan and bend 64, no effects,
/// the song's bank): its voices' volumes 0, their effects cleared, each cut. (The song's tracks are the reader's.)
pub fn silence_song(w: &mut World, services: &mut Services<'_>, song: usize) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::silence_song(w, song);
    }
    let v = &mut w.sound.voices;
    for vo in 0..v.voices.len() {
        if v.voices[vo].owner.song() != Some(song) {
            continue;
        }
        voices::send(v, services, Command::Volume { voice: vo, left: 0, right: 0 }, None, None);
        silence_voice(&mut v.voices[vo]);
        cut(v, services, vo);
    }
    for number in 0..16 {
        v.channel(Owner::Song { song, number }).reset();
    }
}

/// Silences everything: every song's voices and channels, then every voice silenced and cut, and the direct
/// channel reset.
pub fn silence_all(w: &mut World, services: &mut Services<'_>) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::silence_all(w);
    }
    let songs = w.songs.songs.list.len().max(w.sound.voices.channels.len().div_ceil(16));
    for song in 0..songs {
        silence_song(w, services, song);
    }
    let v = &mut w.sound.voices;
    for vo in 0..v.voices.len() {
        voices::send(v, services, Command::Volume { voice: vo, left: 0, right: 0 }, None, None);
        let voice = &mut v.voices[vo];
        voice.playing = 0;
        voice.pan = 64;
        voice.bend_used = 64;
        voice.bend_at_key_on = 64;
        cut(v, services, vo);
    }
    reset_direct(&mut v.direct);
}

/// A voice of a song silenced: not playing, pan 64, no pedal, no swings or random pitch, bend 64.
pub(super) fn silence_voice(voice: &mut super::voices::Voice) {
    voice.playing = 0;
    voice.pan = 64;
    voice.pedal = false;
    for s in [&mut voice.vibrato, &mut voice.tremolo] {
        s.phase = 0;
        s.wait_count = 0;
        s.rise_count = 0;
        s.depth_now = 0;
        s.depth = 0;
        s.out = 0;
    }
    voice.random_offset = 0;
    voice.random_index = 0;
    voice.random_speed = 0;
    voice.random_count = 0;
    voice.random_depth = 0;
    voice.bend_used = 64;
    voice.bend_at_key_on = 64;
}

/// The direct channel reset as silencing everything leaves it.
pub(super) fn reset_direct(c: &mut super::voices::Channel) {
    c.volume = 127;
    c.pan = 64;
    c.bend = 64;
    c.pedal = false;
    c.expression = 127;
    c.left_volume = 127;
    c.right_volume = 127;
    c.modulation = 0;
    c.portamento = 0;
}

/// A voice keyed on takes its channel's vibrato, tremolo and random pitch (when the channel has them); its swings
/// start from nothing.
pub(super) fn take_swings(voice: &mut super::voices::Voice, channel: &super::voices::Channel) {
        voice.vibrato.depth = 0;
        if channel.vibrato.depth != 0 {
            let s = &mut voice.vibrato;
            s.phase = 0;
            s.wait_count = 0;
            s.rise_count = 0;
            s.wait = channel.vibrato.wait;
            s.speed = channel.vibrato.speed;
            s.rise_step = channel.vibrato.rise_step;
            s.depth = channel.vibrato.depth;
            s.rise = channel.vibrato.rise;
            s.flag = channel.vibrato.flag;
        }
        voice.vibrato.depth_now = 0;
        voice.vibrato.out = 0;
        voice.tremolo.depth = 0;
        if channel.tremolo.depth != 0 {
            let s = &mut voice.tremolo;
            s.phase = 0;
            s.wait_count = 0;
            s.rise_count = 0;
            s.wait = channel.tremolo.wait;
            s.speed = channel.tremolo.speed;
            s.rise_step = channel.tremolo.rise_step;
            s.depth = channel.tremolo.depth;
            s.rise = channel.tremolo.rise;
            s.flag = channel.tremolo.flag;
        }
        voice.tremolo.depth_now = 0;
        voice.tremolo.out = 0;
        voice.random_depth = 0;
        if channel.random_speed != 0 {
            voice.random_offset = channel.random_offset;
            voice.random_speed = channel.random_speed;
            voice.random_count = channel.random_count;
            voice.random_depth = channel.random_depth;
        }
}

/// Note `note` keyed on by a song's event (the mod's `note_on`).
pub(super) fn note_on(w: &mut World, services: &mut Services<'_>, song: usize, track: usize, note: i32, velocity: i32) {
    let number = w.songs.songs.list.get(song).and_then(|s| s.tracks.get(track)).map_or(0, |t| t.channel.number);
    key_on(w, services, song, number, note as u8, velocity as u8)
}
