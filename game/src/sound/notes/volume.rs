// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! A voice's volume (U8b): its left and right volumes from the bank, the song, the channel, the program, the tone and
//! the velocity, balanced by the pan; sent with the song's volumes; the master volume and mono.

use engine::Services;

use super::voices::{self, Command, Voices};
use crate::World;

/// Works out voice `vo`'s pan and its left and right volumes (before the song's): the bank's, program's, tone's and
/// channel's pans added (in the middle in mono; moved by the note when the channel's key pan is on), the bank's
/// (`bank`, the song's), song's (`master`), channel's, program's and tone's volumes multiplied, the side away from
/// the pan made quieter, then the velocity; squared when the channel's volume mode asks.
pub(super) fn compute(v: &mut Voices, bank: i32, master: u16, vo: usize) {
    let voice = v.voices[vo];
    let channel = v.channel_now(voice.owner);
    let (bank_volume, bank_pan) = v.bank(bank).map_or((0, 0), |b| (b.volume as i32, b.pan as i32));
    let mut pan: i32 = 64;
    if !v.mono {
        pan = bank_pan + voice.program_pan as i32 + voice.tone_pan as i32 + channel.pan as i32 - 192;
        let key_pan = channel.key_pan as i32;
        if key_pan != 0 {
            let by_note = (voice.note as i32).wrapping_mul(key_pan) >> 6;
            pan += by_note - key_pan;
        }
    }
    let pan = pan.clamp(0, 127);
    let level = bank_volume
        .wrapping_mul(master as i32)
        .wrapping_mul(channel.expression as i32)
        .wrapping_mul(channel.volume as i32)
        >> 14;
    let level = level.wrapping_mul(voice.program_volume as i32);
    let level = level.wrapping_mul(voice.tone_volume as i32) >> 14;
    // Panned left, the right side is pan / 64 of it; panned right, the left side is (128 - pan) / 64.
    let (left, right) = match pan {
        64 => (level, level),
        65.. => ((64 - (pan & 0x3F)).wrapping_mul(level.wrapping_mul(2)) >> 7, level),
        _ => (level, pan.wrapping_mul(level.wrapping_mul(2)) >> 7),
    };
    let velocity = (voice.velocity & 0x7F) as i32;
    let x = &mut v.voices[vo];
    x.pan = pan as u16;
    x.left = (left.wrapping_mul(velocity) >> 7) as u16;
    x.right = (right.wrapping_mul(velocity) >> 7) as u16;
    if channel.volume_mode >= 64 {
        let square = |v: u16| ((v as i32).wrapping_mul(v as i32) >> 14) as u16;
        x.left = square(x.left);
        x.right = square(x.right);
    }
}

/// The song's bank and master volume for voice `vo`'s owner (a voice keyed on directly: its own bank, 127).
pub(super) fn bank_and_master(w: &World, vo: usize) -> (i32, u16) {
    let voice = w.sound.voices.voices[vo];
    match voice.owner.song() {
        Some(song) => w.songs.songs.list.get(song).map_or((-1, 127), |s| (s.bank, s.master_volume)),
        None => (voice.bank as i32, 127),
    }
}

/// Sends volumes `left` and `right` of voice `vo` times its song's volumes (phase-inverted on the right when its
/// channel is wide); both 0, silent. A voice keyed on directly has no song: its volumes go as they are.
pub(super) fn set(w: &mut World, services: &mut Services<'_>, vo: usize, left: i32, right: i32) {
    let v = &mut w.sound.voices;
    let owner = v.voices[vo].owner;
    let (mut l, mut r) = (0, 0);
    if left | right != 0 {
        let (song_left, song_right) = owner
            .song()
            .and_then(|s| w.songs.songs.list.get(s))
            .map_or((127, 127), |s| (s.left_volume as i32, s.right_volume as i32));
        l = (left.wrapping_mul(song_left) >> 7) as i16 as i32;
        r = (right.wrapping_mul(song_right) >> 7) as i16 as i32;
        if v.channel_now(owner).wide != 0 {
            r = (r as i16).wrapping_neg() as i32;
        }
    }
    if let Some(x) = v.exact.as_deref_mut() {
        // Original's copy: the console's step, which a tick falling due in its middle interrupts.
        if x.set_volumes_pausable(vo, l as i16, r as i16) {
            crate::sound::original::tick_in_step(w, services);
            if let Some(x) = w.sound.voices.exact.as_deref_mut() {
                x.resume();
            }
        }
        return;
    }
    voices::send(v, services, Command::Volume { voice: vo, left: l, right: r }, None, None);
}

/// Works out again and sends every voice's volumes.
pub fn send_all(w: &mut World, services: &mut Services<'_>) {
    for vo in 0..w.sound.voices.voices.len() {
        let (bank, master) = bank_and_master(w, vo);
        compute(&mut w.sound.voices, bank, master, vo);
        let voice = w.sound.voices.voices[vo];
        set(w, services, vo, voice.left as i32, voice.right as i32);
    }
}

/// Sends again the volumes of the voices playing for song `song`, after its master volume changed.
pub(super) fn send_song(w: &mut World, services: &mut Services<'_>, song: usize) {
    for vo in 0..w.sound.voices.voices.len() {
        let voice = w.sound.voices.voices[vo];
        if voice.owner.song() == Some(song) {
            set(w, services, vo, voice.left as i32, voice.right as i32);
        }
    }
}

/// The amounts for a voice at volume `volume` (0-127) and pan `pan` (0-127, 64 the middle): the far side of the pan
/// quieter, the near side full, as the game's own volumes go to the mixer.
pub(super) fn voice_volume(w: &World, volume: i32, pan: i32) -> (f32, f32) {
    let pan = if w.sound.voices.mono { 64 } else { pan.clamp(0, 127) };
    let full = volume << 7;
    let (l, r) = if pan >= 0x40 { (((0x40 - (pan & 0x3F)) * (full * 2)) >> 7, full) } else { (full, (pan * (full * 2)) >> 7) };
    (voices::amount_of(l), voices::amount_of(r))
}

/// The master volume, 0-127 a side (the mixer has one: the louder side's).
pub fn set_master_volume(services: &mut Services<'_>, left: i16, right: i16) {
    if let Some(mixer) = services.mixer {
        mixer.master_volume(voices::amount_of((left.max(right) as i32) << 7));
    }
}

/// Mono (every pan in the middle) or stereo.
pub fn set_mono(w: &mut World, services: &mut Services<'_>, mono: bool) {
    w.sound.voices.mono = mono;
    if let Some(mixer) = services.mixer {
        mixer.mono(mono);
    }
}
