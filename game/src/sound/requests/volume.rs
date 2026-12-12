// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Volumes (U8c): each kind's volume (0-127) scaled by the options' volume for it, given to the song player (the
//! music) or with each sound keyed on (the effects). The voice lines' volume is kept as the game keeps it; it reaches
//! their sound with the voice lines' stream (part 2).

use engine::Services;

use super::tasks::FULL;
use crate::World;
use crate::sound::notes;

/// `level` scaled by the options' effects volume.
pub(super) fn effects_level(w: &World, level: i16) -> i16 {
    (level as i32 * w.sound.requests.option_effects as i32 >> 7) as i16
}

/// The options' volumes from the options: the voice lines' full, the music's and the effects' as set.
pub(super) fn set_volumes(w: &mut World, _services: &mut Services<'_>) {
    let (music, effects) = (w.options.music_volume as i16, w.options.effects_volume);
    set_volumes_to(w, FULL as u8, music, effects)
}

/// Sets the options' voice, music and effects volumes (0-127), applied at once to the music and the voice line
/// playing.
pub(super) fn set_volumes_to(w: &mut World, voice: u8, music: i16, effects: u8) {
    let r = &mut w.sound.requests;
    r.option_voice = voice;
    r.option_music = music as u8;
    r.option_effects = effects;
    if r.song_layers != 0 {
        let now = r.music_now;
        set_music_volume(w, now, now);
    }
    if w.sound.requests.voice_line != 0 {
        let voice = w.sound.requests.voice_volume;
        set_voice_volume(w, voice, voice);
    }
}

/// Sets the music's left and right volumes (scaled by the options'): the first song's.
pub(super) fn set_music_volume(w: &mut World, left: i16, right: i16) {
    let option = w.sound.requests.option_music as i32;
    let scale = |v: i16| (v as i32 * option >> 7) as i16;
    w.songs.songs.set_volume(0, scale(left), scale(right));
    crate::sound::original::mirror_state(w, |w| w.songs.songs.set_volume(0, scale(left), scale(right)));
}

/// The voice lines' left and right volumes (scaled by the options'), for their stream (part 2).
pub(super) fn set_voice_volume(w: &mut World, left: i16, right: i16) {
    let option = w.sound.requests.option_voice as i32;
    let _scaled = ((left as i32 * option) >> 7, (right as i32 * option) >> 7);
}

/// Sets the reverb's depth.
pub(super) fn set_reverb_depth(w: &mut World, services: &mut Services<'_>, depth: u8) {
    w.sound.requests.reverb_depth = depth;
    notes::set_reverb_depth(w, services, depth as i16, depth as i16);
    crate::sound::original::echo_depth(w, services, depth as i16, depth as i16);
}
