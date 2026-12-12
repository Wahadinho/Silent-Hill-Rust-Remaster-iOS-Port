// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The notes (U8b): controls, notes, pitch, the tick, volume, direct play, and the voice choice by priority among
//! the sounds playing (no table of places, no count).

mod controls;
mod direct;
pub mod exact;
mod exact_notes;
pub(crate) use exact_notes::silence_all as silence_all_original;
mod notes;
mod pitch;
mod tick;
mod volume;
mod voices;

pub use voices::Voices;
#[cfg(test)]
pub(crate) use voices::Command;
pub use voices::{Bank, BankSound, Channel, EnvelopeChange, EnvelopeChanges, Owner, Program, SustainWays, Tone, Voice};
pub use notes::{RADIO_VOICES, silence_all, silence_song};
pub use volume::{send_all, set_master_volume, set_mono};
pub use tick::{set_auto_key_off, set_reverb_depth, set_reverb_type};
pub use controls::{restore_envelopes, save_envelopes};
pub use direct::{
    DirectNote, KeyedOn, ToneNote, change_voice, cut_voice, key_off as direct_key_off, key_off_voice, key_on as direct_key_on,
    key_on_tone, key_on_voice, read_back, voice_pitch,
};

use engine::Services;

use crate::World;

pub fn run_ticks(world: &mut World, services: &mut Services<'_>) {
    tick::run_ticks(world, services)
}

/// One tick of the song player (Original's timer runs its own).
pub fn tick_once(world: &mut World, services: &mut Services<'_>) {
    tick::one_tick(world, services)
}

/// The song player's pitch (the pitch table's 4096 units) as the mixer's plain rate.
pub fn rate_of(pitch: i32) -> f32 {
    pitch::rate_of(pitch)
}

/// A note started on a voice of its own.
pub fn note_on(world: &mut World, services: &mut Services<'_>, song: usize, track: usize, note: i32, velocity: i32) {
    notes::note_on(world, services, song, track, note, velocity)
}

/// A control event on a track.
pub fn control(world: &mut World, services: &mut Services<'_>, song: usize, track: usize, control: i32, value: i32) {
    controls::control(world, services, song, track, control, value)
}

/// A control event on channel `channel` of song `song` (added by U8c: a song's layer volumes).
pub fn channel_control(world: &mut World, services: &mut Services<'_>, song: usize, channel: u8, control: i32, value: i32) {
    controls::control_on(world, services, Owner::Song { song, number: channel }, control as u8, value as u8)
}

/// A voice's left and right amounts from the game's volumes.
pub fn voice_volume(world: &World, volume: i32, pan: i32) -> (f32, f32) {
    volume::voice_volume(world, volume, pan)
}
