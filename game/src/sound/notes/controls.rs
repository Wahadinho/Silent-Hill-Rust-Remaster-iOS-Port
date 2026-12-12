// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The song events that set a channel (U8b): control changes (Konami's own numbers beside the standard ones:
//! vibrato, tremolo, random pitch, key pan, a song's beat and master volume), program changes, pitch bends, and the
//! data entries that change the tones of the channel's program.
//!
//! A data entry that changes a tone's envelope takes our segments for it from the song's envelope changes, made once
//! at conversion (the game's rule for each setting and value), or turns the tone's sustain, kept both ways: the game
//! never works an envelope out.

use engine::Services;

use super::voices::{Owner, Tone, Voices};
use super::{notes, pitch, volume};
use crate::World;

/// Sets setting `setting` of `tone` to `value` (0-127): 1 its mode, 2-3 the notes it covers, 4-5 the attack, 6 the
/// decay's speed (its time and floor), 7 the decay's end level, 8-9 the sustain's speed (both ways), 10-11 the release, 12 the sustain going
/// down (`value` 64 or less) or up, 13 the envelope saved. `segments` are the song's segments for this setting and
/// value, made at conversion (8-9: going up, then going down); setting 12 takes the tone's own sustain the new way.
fn set_tone(tone: &mut Tone, setting: u8, value: u8, segments: Option<&[super::voices::SegmentRecord]>) {
    let seg = |i: usize| segments.and_then(|s| s.get(i)).copied();
    match setting {
        1 => tone.mode = value,
        2 => tone.lowest = value,
        3 => tone.highest = value,
        4 | 5 => {
            if let Some(s) = seg(0) {
                tone.envelope.attack = s;
            }
        }
        6 => {
            if let Some(s) = seg(0) {
                tone.envelope.decay.time = s.time;
                tone.envelope.decay.floor = s.floor;
            }
        }
        7 => {
            if let Some(s) = seg(0) {
                tone.envelope.decay.to_level = s.to_level;
            }
        }
        8 | 9 => {
            if let (Some(rising), Some(falling)) = (seg(0), seg(1)) {
                tone.sustain.rising = rising;
                tone.sustain.falling = falling;
                tone.envelope.sustain = tone.sustain.segment();
            }
        }
        10 | 11 => {
            if let Some(s) = seg(0) {
                tone.envelope.release = s;
            }
        }
        12 => {
            tone.sustain.goes_down = value <= 0x40;
            tone.envelope.sustain = tone.sustain.segment();
        }
        13 => {
            tone.envelope = tone.saved_envelope;
            tone.sustain = tone.saved_sustain;
        }
        _ => {}
    }
}

/// A data entry on channel `owner`: with NRPN 0x10 and a setting below 14, the setting of every tone of the
/// channel's program; else of tone `NRPN high & 15`, and setting 23 the note the next portamento starts from.
fn data_entry(w: &mut World, owner: Owner) {
    let v = &mut w.sound.voices;
    let channel = *v.channel(owner);
    let setting = channel.nrpn_lsb;
    let value = channel.data_entry;
    if setting == 23 && !(channel.nrpn_msb == 0x10 && setting < 14) {
        v.channel(owner).last_note = value;
        return;
    }
    let song = owner.song();
    let bank_no = if channel.bank > 16 {
        song.and_then(|s| w.songs.songs.list.get(s)).map_or(-1, |s| s.bank)
    } else {
        channel.bank as i32
    };
    if let Some(x) = v.exact.as_deref_mut() {
        let all = channel.nrpn_msb == 0x10 && setting < 14;
        x.tone_setting(bank_no, channel.program as usize, (!all).then_some((channel.nrpn_msb & 0xF) as usize), setting, value);
    }
    let Voices { banks, envelope_changes, .. } = v;
    let segments = song
        .and_then(|s| envelope_changes.get(s))
        .and_then(|c| c.iter().find(|c| c.setting == setting && c.value == value))
        .map(|c| c.segments.as_slice());
    let Some(Some(bank)) = usize::try_from(bank_no).ok().and_then(|n| banks.get_mut(n)) else { return };
    let Some(program) = bank.program_mut(channel.program as usize) else { return };
    if channel.nrpn_msb == 0x10 && setting < 14 {
        for tone in program.tones.iter_mut() {
            set_tone(tone, setting, value, segments);
        }
    } else if let Some(tone) = program.tones.get_mut((channel.nrpn_msb & 0xF) as usize) {
        set_tone(tone, setting, value, segments);
    }
}

/// Works out again and sends the pitch of each voice playing for channel `owner`.
fn send_pitches(w: &mut World, services: &mut Services<'_>, owner: Owner) {
    for vo in 0..w.sound.voices.voices.len() {
        if w.sound.voices.voices[vo].owner == owner {
            pitch::update(w, services, vo, true);
        }
    }
}

/// Puts back the envelope of each tone of bank `bank` as it was saved.
pub fn restore_envelopes(v: &mut Voices, bank: i32) {
    if let Some(x) = v.exact.as_deref_mut() {
        x.restore_envelopes(bank);
    }
    if let Some(b) = v.bank_mut(bank) {
        for tone in b.programs.iter_mut().flat_map(|p| p.tones.iter_mut()) {
            tone.envelope = tone.saved_envelope;
            tone.sustain = tone.saved_sustain;
        }
    }
}

/// Saves the envelope of each tone of bank `bank`, for `restore_envelopes`.
pub fn save_envelopes(v: &mut Voices, bank: i32) {
    if let Some(b) = v.bank_mut(bank) {
        for tone in b.programs.iter_mut().flat_map(|p| p.tones.iter_mut()) {
            tone.saved_envelope = tone.envelope;
            tone.saved_sustain = tone.sustain;
        }
    }
}

/// Control change `control` to `value` on channel `owner`. Besides the standard controls (0 bank, 1 modulation, 5
/// portamento time, 6 data entry, 7 volume, 10 pan, 11 expression, 64 sustain pedal, 91 reverb, 98-99 NRPN, 120,
/// 121 and 123 every note off), Konami's: 2 the modulation's speed or depth and 3 which of the two controls 1 and 2
/// set, 4 no pitch effects, 12 the volumes squared, 13-14 the random pitch's speed and depth, 15 wide, 16 key pan,
/// 20-23 the vibrato's wait, speed, depth and rise, 25-28 the tremolo's, 30 the song's master volume (set by the
/// song reader), 119 the song bank's envelopes restored, 126 mono. A change of volume, pan, expression or volume
/// mode is sent to the channel's voices at once; the pedal let up keys off the notes it held.
pub(super) fn control_on(w: &mut World, services: &mut Services<'_>, owner: Owner, control: u8, value: u8) {
    let song = owner.song().unwrap_or(0);
    let mut volumes_changed = false;
    let v = &mut w.sound.voices;
    match control {
        0 => v.channel(owner).bank = value,
        1 => {
            let c = v.channel(owner);
            c.modulation = value;
            // Below 64, this control sets the depth (its limit either way) and control 2 the speed; else the other
            // way round.
            let depth_first = c.modulation_mode < 64;
            if depth_first {
                c.modulation_limit = (value as i16) << 1;
            } else {
                c.modulation_speed = value as u16;
            }
            let speed = c.modulation_speed as i32;
            let limit = c.modulation_limit as i32;
            let mut resend = false;
            if speed != 0 && limit != 0 {
                let step = if depth_first { limit * 4 / speed } else { limit / speed * 2 };
                c.modulation_step = step as i16;
            } else {
                c.modulation_depth = 0;
                resend = true;
            }
            if resend {
                send_pitches(w, services, owner);
            }
            let c = w.sound.voices.channel(owner);
            if value == 0 || c.modulation_step == 0 {
                c.modulation_depth = 0;
                send_pitches(w, services, owner);
            }
        }
        2 if v.channel(owner).modulation_mode < 64 => v.channel(owner).modulation_speed = value as u16,
        2 => v.channel(owner).modulation_limit = (value as i16) << 1,
        3 => v.channel(owner).modulation_mode = value,
        4 => v.channel(owner).bend_mode = value,
        5 => v.channel(owner).portamento = value as i16,
        6 => {
            let c = v.channel(owner);
            c.data_entry = value;
            // NRPN 0x14 and 0x1E take no data entry here.
            if c.nrpn_msb != 0x14 && c.nrpn_msb != 0x1E {
                data_entry(w, owner);
            }
        }
        7 => {
            v.channel(owner).volume = value;
            volumes_changed = true;
        }
        10 => {
            // 0 is taken as 1: the pan's range is 1-127, 64 in the middle.
            v.channel(owner).pan = if value != 0 { value } else { 1 };
            volumes_changed = true;
        }
        11 => {
            v.channel(owner).expression = value;
            volumes_changed = true;
        }
        12 => {
            v.channel(owner).volume_mode = value;
            volumes_changed = true;
        }
        13 => {
            v.channel(owner).random_speed = value;
            for voice in v.voices.iter_mut().filter(|x| x.owner == owner) {
                voice.random_speed = value;
            }
        }
        14 => {
            v.channel(owner).random_depth = value;
            for voice in v.voices.iter_mut().filter(|x| x.owner == owner) {
                voice.random_depth = value;
            }
        }
        15 => v.channel(owner).wide = value,
        16 => v.channel(owner).key_pan = value as u16,
        20 => v.channel(owner).vibrato.wait = value << 1,
        21 => v.channel(owner).vibrato.speed = value,
        22 => {
            let s = &mut v.channel(owner).vibrato;
            s.depth = (value as u16) << 4;
            s.depth_now = (value as u16) << 4;
            s.rise = 0;
            s.flag = 1;
        }
        23 => {
            let s = &mut v.channel(owner).vibrato;
            s.rise = value;
            if value != 0 && s.depth != 0 {
                s.rise_step = (s.depth / value as u16).max(1);
            }
        }
        25 => v.channel(owner).tremolo.wait = value << 1,
        26 => v.channel(owner).tremolo.speed = value,
        27 => {
            let s = &mut v.channel(owner).tremolo;
            s.depth = (value as u16) << 7;
            s.depth_now = (value as u16) << 7;
            s.rise = 0;
            s.flag = 1;
        }
        28 => {
            let s = &mut v.channel(owner).tremolo;
            s.rise = value;
            if value != 0 && s.depth != 0 {
                s.rise_step = (s.depth / value as u16).max(1);
            }
        }
        30 => volume::send_song(w, services, song),
        64 => {
            for vo in 0..v.voices.len() {
                if v.voices[vo].owner != owner {
                    continue;
                }
                if value < 64 {
                    // Let up: every voice of the channel the pedal held after its note was let go is keyed off.
                    for held in 0..v.voices.len() {
                        let voice = v.voices[held];
                        if voice.owner == owner && voice.pedal && voice.velocity & 0x80 != 0 {
                            notes::release(v, services, held);
                            v.voices[held].pedal = false;
                            v.voices[held].playing = 0;
                        }
                    }
                    v.voices[vo].pedal = false;
                } else {
                    v.voices[vo].pedal = true;
                }
            }
            v.channel(owner).pedal = value >= 64;
        }
        91 => v.channel(owner).reverb = value & 0x7F,
        98 => v.channel(owner).nrpn_lsb = value,
        99 => v.channel(owner).nrpn_msb = value,
        119 => {
            let bank = w.songs.songs.list.get(song).map_or(-1, |s| s.bank);
            restore_envelopes(v, bank);
        }
        120 | 121 | 123 => notes::silence_song(w, services, song),
        126 => v.channel(owner).mono = value,
        _ => {}
    }
    if volumes_changed {
        for vo in 0..w.sound.voices.voices.len() {
            let voice = w.sound.voices.voices[vo];
            if voice.owner == owner && voice.playing != 0 {
                let (bank, master) = volume::bank_and_master(w, vo);
                volume::compute(&mut w.sound.voices, bank, master, vo);
                let voice = w.sound.voices.voices[vo];
                volume::set(w, services, vo, voice.left as i32, voice.right as i32);
            }
        }
    }
}

/// Program change: channel `owner` plays program `program`.
pub(super) fn set_program(v: &mut Voices, owner: Owner, program: u8) {
    v.channel(owner).program = program;
}

/// Pitch bend on channel `owner` (0-127, 64 none); the voices take it at the next slower update.
pub(super) fn bend(v: &mut Voices, owner: Owner, value: u8) {
    v.channel(owner).bend = value & 0x7F;
}

/// A control event on track `track` of song `song` (the mod's `control`), on the track's channel.
pub(super) fn control(w: &mut World, services: &mut Services<'_>, song: usize, track: usize, control: i32, value: i32) {
    let number = w.songs.songs.list.get(song).and_then(|s| s.tracks.get(track)).map_or(0, |t| t.channel.number);
    control_on(w, services, Owner::Song { song, number }, control as u8, value as u8)
}
