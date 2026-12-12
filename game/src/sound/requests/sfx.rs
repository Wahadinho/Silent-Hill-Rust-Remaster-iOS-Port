// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Sound effects (U8c): a sound keyed on, stopped; the radio's two loops on voices of their own, stopped. A sound is a
//! tone of a bank's program on a note (the game's sound effect table, by sound number less the first's). Its volume
//! is the effects' volume plus the sound's own offset, made quieter by the loudness asked for (0 loudest, 255
//! silent) and scaled by the options' effects volume; stereo moves it to one side by the balance. The game's rules
//! as the translation has them (audio/sfx.rs). A sound at a place in the world (decision SOUND3D) is quieter with the
//! camera's distance from Harry and the sound's from him (the game's 2^-x table), and moved to the side it is on from
//! the camera; a sound playing can be changed (its loudness, balance and pitch) on its voice (translation sfx.rs:166,
//! :176-211, :330-426; the side rule, camera/game.rs:169-187).

use engine::Services;

use super::volume::effects_level;
use crate::World;
use crate::data::SoundEffect;
use crate::maths::{Vector, normalize, sqrt, sqrt12};
use crate::sound::notes::{self, Owner};

/// The first sound number (none), and the radio's two loops: its interference and its static.
const FIRST_SOUND: i32 = 1280;
const RADIO_INTERFERENCE: i32 = 1321;
const RADIO_STATIC: i32 = 1322;
/// The radio's static loop's fine tune.
const RADIO_STATIC_FINE: i32 = 120;
/// No voice.
const NO_VOICE: i32 = -1;

/// How a sound at a place plays: in the middle, as loud wherever it is, changing the one playing instead of keying it
/// on again.
pub const IN_THE_MIDDLE: i32 = 1;
pub const ANY_DISTANCE: i32 = 2;
pub const UPDATE: i32 = 4;

/// 1.0 in 4.12; the camera's distance from Harry heard as full (2.5 m) and a halving's length past it (10 m); the
/// sound's from him heard as full (6 m) and a halving's length (4 m); the loudest a distance can make a sound (2.0).
const ONE: i32 = 4096;
const CAMERA_NEAR: i32 = 10240;
const CAMERA_HALVING: i32 = 10;
const SOURCE_NEAR: i32 = 24576;
const SOURCE_HALVING: i32 = 4;
const LOUDEST_FACTOR: i32 = 8192;

/// Sound `sound`'s entry in the game's table (none past it).
fn entry(w: &World, sound: u16) -> Option<SoundEffect> {
    let i = sound as i32 - FIRST_SOUND;
    let e = usize::try_from(i).ok().and_then(|i| w.data.sound_effects.get(i)).copied();
    if e.is_none() {
        eprintln!("[sound] sound {sound} is past the game's sound effect table");
    }
    e
}

/// `level` made quieter by `loudness` (0 as loud, 255 silent).
fn quieter(level: i16, loudness: u8) -> i16 {
    (level as i32 - level as i32 * loudness as i32 / 255) as i16
}

/// Moves the sound last keyed on to one side in stereo by `balance` (negative: the right side quieter by `level`
/// times its share, else the left side).
fn balance_key_on(w: &mut World, balance: i8, level: i16) {
    let r = &mut w.sound.requests;
    if r.stereo == 1 {
        let share = (balance as i32).abs();
        let side = if balance < 0 { &mut r.key_on.right } else { &mut r.key_on.left };
        *side = (*side as i32 - (level as i32 * share >> 7)) as i16;
    }
}

/// Keeps the sound last keyed on's volumes at 0 or more.
fn clamp_key_on(w: &mut World) {
    let k = &mut w.sound.requests.key_on;
    k.left = k.left.max(0);
    k.right = k.right.max(0);
}

/// Which of the radio's two loops `sound` is.
fn radio_loop(sound: u16) -> Option<usize> {
    match sound as i32 {
        RADIO_INTERFERENCE => Some(0),
        RADIO_STATIC => Some(1),
        _ => None,
    }
}

/// Keeps sound `sound`, played directly by the game, while the line records (never a request).
fn played(w: &mut World, sound: i32) {
    if w.sound.requests.recording {
        let r = &mut w.sound.requests;
        r.played_at.push(r.made.len());
        r.played.push(sound);
    }
}

/// Plays a menu's sound `sound` as the app's own: the whole game's volume (the pause's mute, a fade) never takes it
/// (Version 1 mixes its menus' sounds in after the game's, at their own level). Not the console's: never played on
/// Original's copy; with Original the device puts it after Original's samples.
pub(super) fn play_own(w: &mut World, services: &mut Services<'_>, sound: i32, balance: i32, loudness: i32) {
    w.sound.voices.own = true;
    played(w, sound);
    play_sound_here(w, services, sound as u16, balance as i8, loudness as u8);
    w.sound.voices.own = false;
}

/// Plays sound `sound` at loudness `loudness` (0 loudest) and stereo balance `balance`.
pub(super) fn play(w: &mut World, services: &mut Services<'_>, sound: i32, balance: i32, loudness: i32) {
    played(w, sound);
    play_sound(w, services, sound as u16, balance as i8, loudness as u8);
}

/// Plays sound `sound` at loudness `loudness` (0 loudest) and stereo balance `balance`; the voice it plays on (-1
/// none). The radio's two loops each play on their own voice (`notes::RADIO_VOICES`), what it still plays cut first.
pub(super) fn play_sound(w: &mut World, services: &mut Services<'_>, sound: u16, balance: i8, loudness: u8) -> i32 {
    let voice = play_sound_here(w, services, sound, balance, loudness);
    crate::sound::original::mirror_at(w, services, true, crate::sound::original::EFFECT_FROM, |w, s| {
        play_sound_here(w, s, sound, balance, loudness);
    });
    voice
}

fn play_sound_here(w: &mut World, services: &mut Services<'_>, sound: u16, balance: i8, loudness: u8) -> i32 {
    let voice = key_on_sound(w, services, sound, balance, loudness);
    let own = w.sound.voices.own;
    let r = &mut w.sound.requests;
    let pitch = usize::try_from(voice).ok().and_then(|vo| r.voice_pitches.get(vo).copied()).unwrap_or(0);
    let note = super::tasks::Keyed { sound: sound as i32, voice, left: r.key_on.left, right: r.key_on.right, game_volume: r.game_volume, pitch: pitch as u16, own };
    if let Some(keyed) = &mut r.keyed {
        keyed.push(note);
    }
    voice
}

fn key_on_sound(w: &mut World, services: &mut Services<'_>, sound: u16, balance: i8, loudness: u8) -> i32 {
    if sound as i32 == FIRST_SOUND {
        return NO_VOICE;
    }
    let Some(e) = entry(w, sound) else { return NO_VOICE };
    let level = quieter((w.sound.requests.effects_volume as i32 + e.volume_offset as i32) as i16, loudness);
    let k = &mut w.sound.requests.key_on;
    k.bank = e.bank as i16;
    k.program = e.program as i16;
    k.note = e.note as i16;
    k.left = level;
    k.right = level;
    let left = k.left;
    balance_key_on(w, balance, left);
    clamp_key_on(w);
    on_controller(w, sound);
    let voice = if let Some(n) = radio_loop(sound) {
        let fine = if n == 1 { RADIO_STATIC_FINE } else { 0 };
        w.sound.requests.key_on.tone = e.tone as i16;
        let k = w.sound.requests.key_on;
        let (l, r) = (effects_level(w, k.left) as i32, effects_level(w, k.right) as i32);
        let t = notes::ToneNote { bank: k.bank as i32, program: k.program as usize, tone: k.tone as usize, note: k.note as i32, fine };
        let vo = notes::RADIO_VOICES[n];
        if notes::key_on_voice(w, services, vo, t, l, r) { vo as i32 } else { NO_VOICE }
    } else {
        let k = w.sound.requests.key_on;
        let (left, right) = (effects_level(w, k.left) as u16, effects_level(w, k.right) as u16);
        let n = notes::DirectNote { bank: e.bank as i32, program: e.program as usize, note: k.note as i32, left, right };
        // The game takes the left volume for the voice when no tone covers the note.
        notes::direct_key_on(w, services, n).voice_or(left as i32)
    };
    w.sound.voices.controller = None;
    w.sound.requests.key_on.voice = voice;
    let r = &mut w.sound.requests;
    for playing in &mut r.voice_sounds {
        if *playing == sound {
            *playing = 0;
        }
    }
    let voice = r.key_on.voice;
    if let Some(vo) = usize::try_from(voice).ok().filter(|&vo| vo < w.sound.voices.voices.len()) {
        notes::read_back(w, vo);
        let pitch = notes::voice_pitch(w, vo);
        let r = &mut w.sound.requests;
        if r.voice_sounds.len() <= vo {
            r.voice_sounds.resize(vo + 1, 0);
        }
        if r.voice_pitches.len() <= vo {
            r.voice_pitches.resize(vo + 1, 0);
        }
        r.voice_sounds[vo] = sound;
        r.voice_pitches[vo] = pitch;
        return voice;
    }
    NO_VOICE
}

/// Changes sound `sound` while it plays: its loudness (0 loudest, 255 silent), balance and pitch (`pitch` steps of 2
/// from the pitch it started at), on the last voice playing it (the radio's loops on theirs). Nothing if none plays it.
pub(super) fn update_playing(w: &mut World, services: &mut Services<'_>, sound: u16, balance: i8, loudness: u8, pitch: i8) {
    update_playing_here(w, services, sound, balance, loudness, pitch);
    crate::sound::original::mirror(w, services, false, |w, s| update_playing_here(w, s, sound, balance, loudness, pitch));
}

fn update_playing_here(w: &mut World, services: &mut Services<'_>, sound: u16, balance: i8, loudness: u8, pitch: i8) {
    if sound as i32 == FIRST_SOUND {
        return;
    }
    let Some(e) = entry(w, sound) else { return };
    let level = (w.sound.requests.effects_volume as i32 + e.volume_offset as i32) as i16;
    let r = &w.sound.requests;
    let voice = match radio_loop(sound) {
        Some(n) => Some(notes::RADIO_VOICES[n]),
        None => r.voice_sounds.iter().rposition(|&s| s == sound),
    };
    let Some(vo) = voice else { return };
    let start = r.voice_pitches.get(vo).copied().unwrap_or(0);
    let new_pitch = (start as i16 as i32 + pitch as i32 * 2) as u16;
    let level = quieter(level, loudness);
    let k = &mut w.sound.requests.key_on;
    k.pitch = 0;
    k.note = e.note as i16;
    k.left = level;
    k.right = level;
    balance_key_on(w, balance, level);
    clamp_key_on(w);
    let k = w.sound.requests.key_on;
    let right = effects_level(w, (k.right as i32 * 128) as i16) as i32;
    let left = effects_level(w, (k.left as i32 * 128) as i16) as i32;
    notes::change_voice(w, services, vo, left, right, new_pitch);
}

/// Plays sound `sound` at loudness `loudness` and balance `balance`, `pitch` (-128..127) moving its note by up to 5
/// semitones and fine-tuning it; not kept as a voice's sound.
pub(super) fn play_with_pitch(w: &mut World, services: &mut Services<'_>, sound: i32, balance: i32, loudness: i32, pitch: i32) {
    play_with_pitch_here(w, services, sound, balance, loudness, pitch);
    crate::sound::original::mirror_at(w, services, true, crate::sound::original::EFFECT_FROM, |w, s| play_with_pitch_here(w, s, sound, balance, loudness, pitch));
}

fn play_with_pitch_here(w: &mut World, services: &mut Services<'_>, sound: i32, balance: i32, loudness: i32, pitch: i32) {
    played(w, sound);
    let (sound, balance, loudness, pitch) = (sound as u16, balance as i8, loudness as u8, pitch as i8);
    if sound as i32 == FIRST_SOUND {
        return;
    }
    let Some(e) = entry(w, sound) else { return };
    let steps = pitch as i32 * 5;
    let fine = steps.abs() % 127;
    let level = quieter((w.sound.requests.effects_volume as i32 + e.volume_offset as i32) as i16, loudness);
    let k = &mut w.sound.requests.key_on;
    k.bank = e.bank as i16;
    k.program = e.program as i16;
    k.tone = e.tone as i16;
    k.note = (e.note as i32 + (steps / 127) as i8 as i32) as i16;
    k.pitch = (if pitch > 0 { fine } else { 127 - fine }) as i16;
    k.left = level;
    k.right = level;
    let side = if balance < 0 { k.right } else { k.left };
    balance_key_on(w, balance, side);
    clamp_key_on(w);
    let k = w.sound.requests.key_on;
    let (l, r) = (effects_level(w, k.left) as i32, effects_level(w, k.right) as i32);
    let t = notes::ToneNote { bank: k.bank as i32, program: k.program as usize, tone: k.tone as usize, note: k.note as i32, fine: k.pitch as i32 };
    on_controller(w, sound);
    w.sound.requests.key_on.voice = notes::key_on_tone(w, services, t, l, r).map_or(NO_VOICE, |vo| vo as i32);
    w.sound.voices.controller = None;
}

/// The controller's own: a sound of its table plays there too (its voices marked as they key on, until the key-on's
/// end sets the mark back; one with nothing on the speaker or in the grips, only its touch, is not marked), and is
/// noted as started (for its touch in the grips).
fn on_controller(w: &mut World, sound: u16) {
    let shares = w.sound.controller.table.iter().find(|(id, _)| *id == sound).map(|(_, s)| *s);
    if shares.is_some() {
        w.sound.controller.started.push(sound);
    }
    w.sound.voices.controller = shares.filter(|s| *s != [0.0; 2]);
}

/// 2 to the power `-x` (`x` and the result 4.12, so 1.0 at 0): 32 steps an octave from the game's table, linear in
/// between; 0 from 2^-12 on, the largest value above 2^20.
fn exp2_neg(w: &World, x: i32) -> i32 {
    let octave = x >> 12;
    if octave >= 12 {
        return 0;
    }
    if octave < -20 {
        return 0x7FFF_FFFF;
    }
    let step = (x & 0xFFF) >> 7;
    let weight = (x & 0x7F) << 5;
    let scaled = |i: i32| {
        let v = w.data.exp2_neg.get(i as usize).copied().unwrap_or(0) as i32;
        if octave > 0 { v >> octave } else { v << -octave }
    };
    let value = scaled(step);
    if weight == 0 {
        return value;
    }
    let next = scaled(step + 1);
    (((value as i64 * (ONE - weight) as i64) >> 12) as i32).wrapping_add(((next as i64 * weight as i64) >> 12) as i32)
}

/// `exp2_neg(x)`, within 0 and 4.0.
fn exp2_neg_clamped(w: &World, x: i32) -> i32 {
    exp2_neg(w, x).clamp(0, 4 * ONE)
}

/// The squared distance (4.12) from `a` to `b`, each component's square kept to 32 bits.
fn distance_sq(a: Vector, b: Vector) -> i32 {
    let square = |d: i32| ((d as i64 * d as i64) >> 12) as i32;
    square(a[0].wrapping_sub(b[0])).wrapping_add(square(a[1].wrapping_sub(b[1]))).wrapping_add(square(a[2].wrapping_sub(b[2])))
}

/// The hearer's camera: its position (4.12, the view's camera position) and its side (its system's first column).
fn camera(w: &World) -> (Vector, Vector) {
    let c = &w.view.camera_world;
    let position = c.translation.map(|t| t.wrapping_mul(16));
    let side = [c.rotation[0][0], c.rotation[1][0], c.rotation[2][0]];
    (position, side)
}

/// `loudness` (0-255 as loud as can be) made quieter by distance: halved for every 10 m the camera is past 2.5 m from
/// Harry (at most full), and for every 4 m the sound at `at` is past 6 m from him.
pub(super) fn volume_at_distance(w: &World, at: Vector, loudness: i32) -> i32 {
    let (camera_at, _) = camera(w);
    let harry_at = w.harry.position;
    let distance = sqrt12(distance_sq(camera_at, harry_at) as u32) as i32;
    let near_camera = exp2_neg_clamped(w, distance.wrapping_sub(CAMERA_NEAR) / CAMERA_HALVING).min(ONE);
    let distance = sqrt12(distance_sq(harry_at, at) as u32) as i32;
    let near_source = exp2_neg_clamped(w, distance.wrapping_sub(SOURCE_NEAR) / SOURCE_HALVING);
    let factor = ((near_camera as i64 * near_source as i64) >> 12) as i32;
    let factor = factor.clamp(0, LOUDEST_FACTOR);
    let loudness = ((loudness as i64 * factor as i64) >> 12) as i32;
    loudness.clamp(0, 255)
}

/// The side a sound at `at` is on, -127 (left) to 127 (right): how far its direction from the camera points along the
/// camera's side; 0 in mono.
pub(super) fn stereo_balance(w: &World, at: Vector) -> i32 {
    if w.options.mono {
        return 0;
    }
    let (camera_at, side) = camera(w);
    let offset: Vector = std::array::from_fn(|i| at[i].wrapping_sub(camera_at[i]) >> 6);
    let (direction, _) = normalize(offset);
    let along = |i: usize| side[i].wrapping_mul(direction[i]);
    let dot = along(0).wrapping_add(along(1)).wrapping_add(along(2)) >> 17;
    dot.clamp(-127, 127)
}

/// The balance of a sound at `at`: 0 in the middle when the flags or the options' mono say so.
fn balance_at(w: &World, at: Vector, in_the_middle: bool) -> i32 {
    if in_the_middle || w.options.mono { 0 } else { stereo_balance(w, at) }
}

/// Plays sound `sound` at `at` with `loudness` (0-255 loudest) and `flags` (`IN_THE_MIDDLE`, ...).
pub(super) fn play_at(w: &mut World, services: &mut Services<'_>, sound: i32, at: Vector, loudness: i32, flags: i32) {
    play_at_with_pitch(w, services, sound, at, loudness, flags, 0);
}

/// Plays sound `sound` at `at` with `loudness` (0-255 loudest) and `flags`, or with `UPDATE` changes it as it plays
/// (`pitch` then moves its pitch).
pub(super) fn play_at_with_pitch(w: &mut World, services: &mut Services<'_>, sound: i32, at: Vector, loudness: i32, flags: i32, pitch: i32) {
    let balance = balance_at(w, at, flags & IN_THE_MIDDLE != 0);
    let loudness = loudness.clamp(0, 255);
    let loudness = if flags & ANY_DISTANCE != 0 { loudness } else { volume_at_distance(w, at, loudness) }.min(255);
    // How much quieter: the loudness's complement as a byte.
    if flags & UPDATE != 0 {
        update_playing(w, services, sound as u16, balance as i8, !loudness as u8, pitch as i8);
    } else {
        play(w, services, sound, balance as i8 as i32, !loudness as u8 as i32);
    }
}

/// Plays sound `sound` at `at` with `loudness` (0-255 loudest), quieter with distance, at pitch `pitch`.
pub(super) fn play_pitched_at(w: &mut World, services: &mut Services<'_>, sound: i32, at: Vector, loudness: i32, pitch: i8) {
    let balance = balance_at(w, at, false);
    let loudness = volume_at_distance(w, at, loudness.clamp(0, 255)).min(255);
    play_with_pitch(w, services, sound, balance as i8 as i32, !loudness as u8 as i32, pitch as i32);
}

/// The fade of a sound with no falloff (`falloff` 0, the wind's, maps/mod.rs:90): -1, the game's rule. The sound
/// does not fade with Harry's distance and plays one step louder than its loudness (quietness 254 - loudness, none
/// for 254 and 255). Reached every frame the wind's sound follows Harry on map0_s00.
const NO_FALLOFF_FADE: i32 = -1;

/// Changes sound `sound` as it plays at `at`: `loudness` (0-255 loudest; below 0 nothing) fading out linearly with
/// Harry's distance over `falloff` (0: no fade, `NO_FALLOFF_FADE`), its pitch `pitch`.
pub(super) fn update_with_falloff(w: &mut World, services: &mut Services<'_>, sound: i32, at: Vector, loudness: i32, falloff: i32, pitch: i8) {
    let balance = balance_at(w, at, false);
    let loudness = loudness.min(255);
    if loudness < 0 {
        return;
    }
    let harry = w.harry.position;
    let d: Vector = std::array::from_fn(|i| harry[i].wrapping_sub(at[i]) >> 6);
    let sum = d[0].wrapping_mul(d[0]).wrapping_add(d[1].wrapping_mul(d[1])).wrapping_add(d[2].wrapping_mul(d[2]));
    let distance = (sqrt(sum as u32) as i32) << 6;
    let fade = if falloff == 0 { NO_FALLOFF_FADE } else { loudness.wrapping_mul(distance) / falloff };
    // How much quieter: `fade - loudness - 1` as a byte while it is within 0-254 of `loudness - 255`; 255 past that.
    let below = loudness - 255;
    let over = fade.wrapping_sub(below);
    let quietness: u8 = if over >= 255 || over >= 0 {
        if over < 255 { fade.wrapping_sub(loudness + 1) as u8 } else { 255 }
    } else {
        0
    };
    update_playing(w, services, sound as u16, balance as i8, quietness, pitch);
}

/// Stops the radio's static loop, on its own voice.
pub(super) fn stop_last_voice(w: &mut World, services: &mut Services<'_>) {
    notes::key_off_voice(w, services, notes::RADIO_VOICES[1]);
    crate::sound::original::mirror(w, services, true, |w, s| notes::key_off_voice(w, s, notes::RADIO_VOICES[1]));
}

/// Stops sound `sound` (`key_off`).
pub(super) fn stop(w: &mut World, services: &mut Services<'_>, sound: i32) {
    key_off(w, services, sound as u16);
}

/// Keys off sound `sound`: the voices playing its bank's program on its note directly are released.
pub(super) fn key_off(w: &mut World, services: &mut Services<'_>, sound: u16) {
    if sound as i32 == FIRST_SOUND {
        return;
    }
    let Some(e) = entry(w, sound) else { return };
    notes::direct_key_off(w, services, e.bank as i32, e.program as usize, e.note as i32);
    crate::sound::original::mirror(w, services, true, |w, s| notes::direct_key_off(w, s, e.bank as i32, e.program as usize, e.note as i32));
}

/// Keys off every voice (each fades by its release).
pub(super) fn stop_all(w: &mut World, services: &mut Services<'_>) {
    for vo in 0..w.sound.voices.voices.len() {
        notes::key_off_voice(w, services, vo);
    }
    crate::sound::original::mirror(w, services, true, |w, s| {
        for vo in 0..w.sound.voices.voices.len() {
            notes::key_off_voice(w, s, vo);
        }
    });
}

/// Cuts every voice (keyed off with no release) but those playing the area change's leaving sound, which plays out.
/// The cut is a new ambience's: on the console the new map's reads came first, so the leaving sound had ended; ours
/// are at once (docs/notes/door-leaving-sound.md).
pub(super) fn cut_all(w: &mut World, services: &mut Services<'_>) {
    cut_all_here(w, services);
    crate::sound::original::mirror(w, services, true, cut_all_here);
}

fn cut_all_here(w: &mut World, services: &mut Services<'_>) {
    let leaving = match w.sound.requests.leaving_sound as i32 {
        0 | FIRST_SOUND => None,
        sound => entry(w, sound as u16),
    };
    for vo in 0..w.sound.voices.voices.len() {
        let v = &w.sound.voices.voices[vo];
        let plays_leaving = leaving.is_some_and(|e| {
            v.owner == Owner::Direct && v.bank == e.bank && v.program == e.program && v.note == e.note as u16
        });
        if !plays_leaving {
            notes::cut_voice(w, services, vo);
        }
    }
}

/// Stops the radio's two loops; its channels follow no enemy next.
pub(super) fn stop_radio(w: &mut World, services: &mut Services<'_>) {
    for channel in &mut w.sound.requests.radio_noise {
        channel.previous = -1;
    }
    for sound in [RADIO_INTERFERENCE, RADIO_STATIC] {
        stop(w, services, sound);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use engine::Services;

    use crate::World;
    use crate::data::GameData;
    use super::SoundEffect;
    use crate::sound::notes::Command;
    use crate::sound::requests;

    /// The game's direct plays are kept, in order, while the line records, apart from the requests; never otherwise.
    #[test]
    fn direct_plays_kept_apart_from_requests() {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut s = Services { pace: &mut pace, loads: &mut loads, canvas: &mut canvas, textures: &mut textures, scene: &mut scene, mixer: None, settings: &mut settings, saves: &mut saves };
        let mut w = World::new(Arc::new(GameData::default()));
        requests::play(&mut w, &mut s, 1281, 0, 0);
        assert!(w.sound.requests.played.is_empty(), "nothing kept while the line does not record");
        w.sound.requests.recording = true;
        requests::play(&mut w, &mut s, 1281, 0, 64);
        super::super::tasks::request(&mut w, &mut s, 1283);
        requests::play_with_pitch(&mut w, &mut s, 1282, 0, 0, 10);
        assert_eq!(w.sound.requests.played, [1281, 1282]);
        assert_eq!(w.sound.requests.made, [1283], "a request's own play is the request's, not a direct play");
    }

    /// The controller's own: a sound of its table is noted as started each time it plays (for its touch in the grips)
    /// and marks its voices only while it keys on; a sound not in it is not; the game's own play is the same.
    #[test]
    fn the_controllers_sounds() {
        with_services(|s| {
            let mut w = place_world();
            crate::sound::on_controller(&mut w, vec![(1281, [0.9, 1.5])]);
            requests::play(&mut w, s, 1281, 0, 0);
            requests::play_with_pitch(&mut w, s, 1281, 0, 0, 10);
            assert_eq!(w.sound.voices.controller, None, "marked only while it keys on");
            assert_eq!(crate::sound::controller_started(&mut w), [1281, 1281]);
            assert!(crate::sound::controller_started(&mut w).is_empty());
            let mut plain = place_world();
            requests::play(&mut plain, s, 1281, 0, 0);
            requests::play_with_pitch(&mut plain, s, 1281, 0, 0, 10);
            assert_eq!(plain.sound.requests, w.sound.requests);
            crate::sound::on_controller(&mut w, Vec::new());
            requests::play(&mut w, s, 1281, 0, 0);
            assert!(crate::sound::controller_started(&mut w).is_empty());
            // Only its touch (nothing on the speaker or in the grips): still noted as started.
            crate::sound::on_controller(&mut w, vec![(1281, [0.0, 0.0])]);
            requests::play(&mut w, s, 1281, 0, 0);
            assert_eq!(crate::sound::controller_started(&mut w), [1281]);
        });
    }

    /// The findings (S9, S11): the added menus' own sounds are the app's, not the console's (Version 1 mixes them after
    /// the game's). With Original, `play_own` plays on the game's own voices alone; Original's copy is never asked (its
    /// key-on as it was), where before its master volume, which the pause holds at nothing, took the sound. The game's own
    /// play still reaches the copy.
    #[test]
    fn the_menus_own_sounds_stay_out_of_originals_copy() {
        use crate::sound::original;
        with_services(|s| {
            let mut w = place_world();
            w.sound_original = true;
            w.sound.original_set = Some(Arc::new(original::SetData::default()));
            original::mirror_state(&mut w, |_| {});
            let copy = |w: &mut World| {
                let mut k = None;
                original::mirror_state(w, |w| k = Some(w.sound.requests.key_on));
                k.expect("Original's copy runs")
            };
            let before = copy(&mut w);
            requests::play_own(&mut w, s, 1281, 0, 0);
            assert_eq!(copy(&mut w), before, "the menu's sound played on Original's copy");
            assert_eq!(w.sound.requests.key_on.bank, 1, "the menu's sound keyed on the game's own voices");
            requests::play(&mut w, s, 1281, 0, 0);
            assert_ne!(copy(&mut w), before, "the game's own play reaches the copy");
        });
    }

    /// The game's 2^-x table (BODYPROG, straight after the arc cosine).
    const EXP2_NEG: [i16; 34] = [
        4096, 4045, 3922, 3838, 3756, 3675, 3596, 3519, 3443, 3370, 3298, 3227, 3158, 3090, 3024, 2959, 2896, 2834, 2773,
        2714, 2655, 2598, 2543, 2488, 2435, 2383, 2332, 2282, 2233, 2185, 2138, 2092, 2048, 0,
    ];

    fn with_services<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut s = Services { pace: &mut pace, loads: &mut loads, canvas: &mut canvas, textures: &mut textures, scene: &mut scene, mixer: None, settings: &mut settings, saves: &mut saves };
        f(&mut s)
    }

    /// A world with the game's 2^-x table and sound 1281 (bank 1, program 2, note 60, no offset); the camera and Harry
    /// at the origin, the camera facing along z (its side along x).
    fn place_world() -> World {
        let mut data = GameData::default();
        data.exp2_neg = EXP2_NEG.to_vec();
        data.sound_effects = vec![SoundEffect::default(), SoundEffect { tone: 0, bank: 1, program: 2, note: 60, volume_offset: 0 }];
        let mut w = World::new(Arc::new(data));
        w.view.camera_world.rotation = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];
        w
    }

    /// The distance rule (translation sfx.rs:330-347): the camera within 2.5 m of Harry hears in full (4096); a sound
    /// 10 m from him (4 m halvings past 6 m: 2^-1) at half, 7 m (2^-(8/32): the table's 3443), 1 m (-5120: the table's
    /// 2435 at step 24 of octave -2, 9740, held at 2.0); the camera 16 m away (5529: octave 1, step 11 and 800/4096 of
    /// the way to step 12: 3227 and 3158 halved, 1613 x 3296 >> 12 + 1579 x 800 >> 12 = 1297 + 308 = 1605).
    #[test]
    fn a_sound_at_a_place_is_quieter_with_distance() {
        let mut w = place_world();
        assert_eq!(super::volume_at_distance(&w, [40960, 0, 0], 255), 255 * 2048 >> 12);
        assert_eq!(super::volume_at_distance(&w, [28672, 0, 0], 200), 200 * 3443 >> 12);
        assert_eq!(super::volume_at_distance(&w, [4096, 0, 0], 100), 100 * 8192 >> 12);
        assert_eq!(super::volume_at_distance(&w, [4096, 0, 0], 255), 255);
        // The camera 16 m from Harry: its share 1605; the sound 1 m from him 9740: 1605 x 9740 >> 12 = 3816.
        w.view.camera_world.translation = [65536 / 16, 0, 0];
        assert_eq!(super::volume_at_distance(&w, [4096, 0, 0], 255), 255 * 3816 >> 12);
    }

    /// The side rule (camera/game.rs:169-187): a sound along the camera's side is fully right (127), the other way fully
    /// left (-127), straight ahead in the middle; in mono, or played in the middle, 0.
    #[test]
    fn a_sound_at_a_place_is_on_its_side() {
        let mut w = place_world();
        assert_eq!(super::stereo_balance(&w, [40960, 0, 0]), 127);
        assert_eq!(super::stereo_balance(&w, [-40960, 0, 0]), -127);
        assert_eq!(super::stereo_balance(&w, [0, 0, 40960]), 0);
        // 45 degrees right: the direction's x 2896 (4096 / root 2), 4096 x 2896 >> 17 = 90.
        assert_eq!(super::stereo_balance(&w, [40960, 0, 40960]), 90);
        assert_eq!(super::balance_at(&w, [40960, 0, 0], true), 0);
        w.options.mono = true;
        assert_eq!(super::balance_at(&w, [40960, 0, 0], false), 0);
    }

    /// The wheel's change (translation sfx.rs:398-426, :176-211): sound 1281 playing on voice 3 that started at pitch
    /// 4096, changed 5 m from Harry with loudness 200 over a 10 m falloff and pitch 10: the fade 200 x 20480 / 40960 =
    /// 100, quieter by 100 - 201 as a byte (155): the effects' 100 to 100 - 100 x 155 / 255 = 40; on the right, the
    /// left side quieter by 40 x 127 >> 7 (1); times 128 and the options' 127 over 128: left 127, right 5080; the pitch
    /// 4096 + 10 x 2.
    #[test]
    fn a_playing_sound_is_changed_by_harrys_distance() {
        with_services(|s| {
            let mut w = place_world();
            w.sound.requests.effects_volume = 100;
            w.sound.requests.option_effects = 127;
            w.sound.requests.stereo = 1;
            w.sound.voices.voices = vec![Default::default(); 4];
            w.sound.voices.voices[3].pitch = 4096;
            w.sound.requests.voice_sounds = vec![0, 0, 0, 1281];
            w.sound.requests.voice_pitches = vec![0, 0, 0, 4096];
            w.sound.voices.keep_log();
            requests::update_with_falloff(&mut w, s, 1281, [20480, 0, 0], 200, 40960, 10);
            let log = w.sound.voices.take_log();
            assert_eq!(log, [Command::Volume { voice: 3, left: 127, right: 5080 }, Command::Pitch { voice: 3, pitch: 4116 }]);
            assert_eq!(w.sound.voices.voices[3].pitch, 4116);
            // Below 0 loud, or a sound no voice plays: nothing.
            requests::update_with_falloff(&mut w, s, 1281, [20480, 0, 0], -1, 40960, 10);
            requests::update_with_falloff(&mut w, s, 1282, [20480, 0, 0], 200, 40960, 10);
            assert!(w.sound.voices.take_log().is_empty());
        });
    }

    /// A world for the voices' tests: the place world's sound 1281 (bank 1, program 2, note 60), a footstep 1282
    /// (program 1), the radio's two loops 1321 and 1322 (program 0's tone 0, notes 60 and 62), a pitch table, bank 1
    /// open with a tone for each program, and a song open on bank 0 (the same tones) for a music note.
    fn voices_world() -> World {
        use crate::data::{Song, SongTrack};
        use crate::sound::notes::{Bank, Program, Tone};
        let mut w = place_world();
        let mut data = (*w.data).clone();
        data.pitches = (0..1536).map(|i| (4096.0 * 2f64.powf(i as f64 / 1536.0)) as u16).collect();
        data.sound_effects.resize(43, SoundEffect::default());
        data.sound_effects[2] = SoundEffect { tone: 0, bank: 1, program: 1, note: 60, volume_offset: 0 };
        data.sound_effects[41] = SoundEffect { tone: 0, bank: 1, program: 0, note: 60, volume_offset: 0 };
        data.sound_effects[42] = SoundEffect { tone: 0, bank: 1, program: 0, note: 62, volume_offset: 0 };
        w.data = Arc::new(data);
        let tone = Tone { volume: 127, pan: 64, centre: 60, lowest: 0, highest: 127, sample: 1, ..Tone::default() };
        let program = Program { volume: 127, pan: 64, tones: vec![tone] };
        let bank = Bank { volume: 127, pan: 64, programs: vec![program.clone(), program.clone(), program], sounds: Vec::new() };
        w.sound.voices.open_bank(0, bank.clone());
        w.sound.voices.open_bank(1, bank);
        w.songs.songs.open(&Song { time_base: 0, tracks: vec![SongTrack { events: vec![0, 0xFF, 0] }] }, 0);
        w.sound.requests.effects_volume = 100;
        w.sound.requests.option_effects = 127;
        w
    }

    /// The voice a command is for.
    fn voice_of(c: &Command) -> usize {
        match *c {
            Command::Play { voice, .. }
            | Command::Pitch { voice, .. }
            | Command::Volume { voice, .. }
            | Command::Reverb { voice, .. }
            | Command::KeyOff { voice }
            | Command::Cut { voice } => voice,
        }
    }

    /// The radio's static starting again touches no other sound: the static heard and gone, another sound playing
    /// since; the static starts again and is changed as it plays: nothing is sent for the other sound's voice (not cut,
    /// its volume and pitch left alone), and it plays on.
    #[test]
    fn the_radios_static_starting_again_touches_no_other_sound() {
        with_services(|s| {
            let mut w = voices_world();
            assert!(super::play_sound(&mut w, s, 1321, 0, 0) >= 0);
            requests::stop(&mut w, s, 1321);
            let other = super::play_sound(&mut w, s, 1281, 0, 0) as usize;
            w.sound.voices.keep_log();
            assert!(super::play_sound(&mut w, s, 1321, 0, 0) >= 0);
            requests::update_playing(&mut w, s, 1321, 0, 64, 0);
            let log = w.sound.voices.take_log();
            assert!(log.iter().any(|c| matches!(c, Command::Play { .. })), "the static plays: {log:?}");
            assert!(!log.iter().any(|c| voice_of(c) == other), "the other sound's voice {other} left alone: {log:?}");
            assert_eq!(w.sound.voices.voices[other].playing, 1, "the other sound plays on");
        });
    }

    /// The radio's two layers both play after both were heard once: both heard and gone, a music note playing since;
    /// the first layer starts, then the second: the first is not cut by the second's start.
    #[test]
    fn the_radios_second_layer_leaves_the_first_playing() {
        with_services(|s| {
            let mut w = voices_world();
            super::play_sound(&mut w, s, 1321, 0, 0);
            super::play_sound(&mut w, s, 1322, 0, 0);
            requests::stop_radio(&mut w, s);
            crate::sound::notes::note_on(&mut w, s, 0, 0, 60, 100);
            w.sound.voices.keep_log();
            let first = super::play_sound(&mut w, s, 1321, 0, 0);
            let second = super::play_sound(&mut w, s, 1322, 0, 0);
            let log = w.sound.voices.take_log();
            assert!(first >= 0 && second >= 0 && first != second, "each layer on a voice: {first}, {second}: {log:?}");
            assert!(!log.contains(&Command::Cut { voice: first as usize }), "the first layer not cut: {log:?}");
            assert!(w.sound.voices.voices[first as usize].sounding && w.sound.voices.voices[second as usize].sounding);
        });
    }

    /// The services with a mixer: a sound's sample plays out there.
    fn with_mixer<R>(mixer: &engine::mixer::Mixer, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut s = Services { pace: &mut pace, loads: &mut loads, canvas: &mut canvas, textures: &mut textures, scene: &mut scene, mixer: Some(mixer), settings: &mut settings, saves: &mut saves };
        f(&mut s)
    }

    /// Bank 1's sample in the mixer: a one-shot of 100 samples, over within the frame it starts in.
    fn one_shot(w: &mut World, mixer: &engine::mixer::Mixer) {
        use crate::sound::notes::BankSound;
        let id = mixer.samples().add(engine::mixer::Pcm { samples: vec![0; 100], rate: 44_100, loop_start: None });
        w.sound.voices.bank_mut(1).expect("open").sounds = vec![BankSound { id, loop_start: None }];
    }

    /// A sound that has played out is forgotten by its voice (Split Head's first roar, changed every step long after
    /// its sound ended): a one-shot plays out, a footstep takes its voice; the change meant for the one-shot sends
    /// nothing, the footstep's volume and pitch are its own.
    #[test]
    fn a_sound_played_out_is_not_changed_on_anothers_voice() {
        let mixer = engine::mixer::Mixer::new(engine::pace::GAME_FRAME);
        with_mixer(&mixer, |s| {
            let mut w = voices_world();
            one_shot(&mut w, &mixer);
            let roar = super::play_sound(&mut w, s, 1281, 0, 0);
            assert!(roar >= 0);
            mixer.end_step();
            requests::play_with_pitch(&mut w, s, 1282, 0, 0, 0);
            assert_eq!(w.sound.requests.key_on.voice, roar, "the footstep takes the voice the one-shot played out on");
            mixer.end_step();
            w.sound.voices.keep_log();
            requests::update_with_falloff(&mut w, s, 1281, [0; 3], 200, 40960, 10);
            let log = w.sound.voices.take_log();
            assert!(log.is_empty(), "nothing changed on the footstep's voice: {log:?}");
        });
    }

    /// Version 1's rule (its driver's check of the voices keyed on and silent, every 11th tick): a sound that has
    /// played out with nobody taking its voice is keyed off and forgotten at the check after the one that first
    /// finds it so; the changes meant for it then find no voice.
    #[test]
    fn a_sound_played_out_is_forgotten_at_the_check() {
        let mixer = engine::mixer::Mixer::new(engine::pace::GAME_FRAME);
        with_mixer(&mixer, |s| {
            let mut w = voices_world();
            one_shot(&mut w, &mixer);
            let roar = super::play_sound(&mut w, s, 1281, 0, 0) as usize;
            assert_eq!(w.sound.requests.voice_sounds[roar], 1281);
            // Five frames: 48 ticks, four checks.
            for _ in 0..5 {
                mixer.end_step();
                crate::sound::run_ticks(&mut w, s);
            }
            assert_eq!((w.sound.requests.voice_sounds[roar], w.sound.voices.voices[roar].playing), (0, 0));
            w.sound.voices.keep_log();
            requests::update_with_falloff(&mut w, s, 1281, [0; 3], 200, 40960, 10);
            assert!(w.sound.voices.take_log().is_empty());
        });
    }

    /// The door's leaving sound plays out whole through a change of ambience after the radio's static was heard: the
    /// static heard and gone, the leaving sound playing since; the new ambience's cut (request 17, which also stops
    /// the static's own voice) sends nothing for the leaving sound's voice.
    #[test]
    fn the_cut_leaves_the_leaving_sound_after_static() {
        with_services(|s| {
            let mut w = voices_world();
            requests::control(&mut w, s, 2);
            super::play_sound(&mut w, s, 1322, 0, 0);
            requests::stop_radio(&mut w, s);
            let door = super::play_sound(&mut w, s, 1281, 0, 0) as usize;
            w.sound.requests.leaving_sound = 1281;
            w.sound.voices.keep_log();
            requests::control(&mut w, s, 17);
            let log = w.sound.voices.take_log();
            assert!(!log.iter().any(|c| voice_of(c) == door), "nothing for the leaving sound's voice {door}: {log:?}");
            assert_eq!(w.sound.voices.voices[door].playing, 1, "the leaving sound plays on");
        });
    }

    /// The radio's loops have voices 22 and 23 to themselves (Version 1's rule): each starts, starts again and is
    /// changed there, the last voice's stop (request 0xB00) keys off the static's, and of thirty other sounds playing
    /// at once none is given either, before the radio is first heard or after.
    #[test]
    fn the_radios_loops_have_voices_of_their_own() {
        with_services(|s| {
            let others = |w: &mut World, s: &mut Services<'_>| -> Vec<i32> { (0..30).map(|_| super::play_sound(w, s, 1281, 0, 0)).collect() };
            let not_the_radios: Vec<i32> = (0..22).chain(24..32).collect();
            let mut w = voices_world();
            assert_eq!(others(&mut w, s), not_the_radios);
            assert_eq!((super::play_sound(&mut w, s, 1321, 0, 0), super::play_sound(&mut w, s, 1322, 0, 0)), (22, 23));
            let mut w = voices_world();
            assert_eq!((super::play_sound(&mut w, s, 1321, 0, 0), super::play_sound(&mut w, s, 1322, 0, 0)), (22, 23));
            assert_eq!(others(&mut w, s), not_the_radios);
            assert_eq!((w.sound.requests.voice_sounds[22], w.sound.requests.voice_sounds[23]), (1321, 1322));
            // Each starts again on its own voice, what it still played there cut first, and is changed there.
            w.sound.voices.keep_log();
            assert_eq!(super::play_sound(&mut w, s, 1322, 0, 0), 23);
            requests::update_playing(&mut w, s, 1321, 0, 64, 0);
            super::super::tasks::request(&mut w, s, 0xB00);
            let log = w.sound.voices.take_log();
            let voices: Vec<usize> = log.iter().map(voice_of).collect();
            assert_eq!(voices, [23, 23, 22, 22, 23], "{log:?}");
            assert!(matches!(log[..], [Command::Cut { .. }, Command::Play { .. }, Command::Volume { .. }, Command::Pitch { .. }, Command::KeyOff { .. }]), "{log:?}");
            assert_eq!((w.sound.voices.voices[22].playing, w.sound.voices.voices[23].playing), (1, 0));
        });
    }

    /// A new ambience's cut (request 17) cuts every sound but the area change's leaving sound, which plays out: voice
    /// 0 plays the leaving sound 1281 (bank 1, program 2, note 60), voice 1 sound 1282 (program 3), voice 2 a song's
    /// note of the same bank, program and note. Once Harry has arrived (no leaving sound) the cut takes it too.
    #[test]
    fn the_cut_leaves_the_leaving_sound() {
        use crate::sound::notes::{Owner, Voice};
        with_services(|s| {
            let mut w = place_world();
            let mut data = (*w.data).clone();
            data.sound_effects.push(SoundEffect { tone: 0, bank: 1, program: 3, note: 60, volume_offset: 0 });
            w.data = Arc::new(data);
            let playing = |owner, program| Voice { owner, bank: 1, program, note: 60, playing: 1, sounding: true, ..Voice::default() };
            w.sound.voices.voices = vec![playing(Owner::Direct, 2), playing(Owner::Direct, 3), playing(Owner::Song { song: 0, number: 0 }, 2)];
            w.sound.requests.leaving_sound = 1281;
            w.sound.voices.keep_log();
            requests::control(&mut w, s, 17);
            assert_eq!(w.sound.voices.take_log(), [Command::Cut { voice: 1 }]);
            assert_eq!(w.sound.voices.voices[0].playing, 1, "the leaving sound plays on");
            w.sound.requests.leaving_sound = 0;
            requests::control(&mut w, s, 17);
            assert_eq!(w.sound.voices.take_log(), [Command::Cut { voice: 0 }]);
        });
    }
}
