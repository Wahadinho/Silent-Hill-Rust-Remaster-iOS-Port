// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The music (U8c, and decision SOUND3D): a song asked for, its layers set up, stopped; the ambience loaded; the music
//! ducked under a menu; the map's song started as the map loads, the room picking it when the map says so; and the
//! layers' frame: the layers asked for (by the map's flags) fading in at twice the map's rate, the others out at it,
//! the ducking toward a mute's, the radio's or a menu's, each layer's channels set from them. A song (2-41) has a load
//! task (its events and instruments) and a layer setup task (`0x300 +` a row of the layer table); 0 and 1 are commands,
//! not songs (keep the layers as they are; let the room pick). The game's rules as the translation has them
//! (audio/music.rs:371, :412, :573-600 and the map's own music, map0_s00.rs:190-207), counted in the game's time step.

use engine::Services;

use super::tasks::{FULL, MUSIC_VOLUME, SET_UP_LAYERS, STOP_MUSIC, finish_task, queue_task, request, song_layers};
use super::volume::set_music_volume;
use crate::World;
use crate::sound::notes::{self, Owner};

/// The map's song commands: no new song, the layers updated; the room picks the song.
const KEEP_SONG: i32 = 0;
const ROOM_SONGS: i32 = 1;

/// The highest layer setup task.
const LAST_LAYER_SETUP: u16 = 0x300 + 40;

/// The layers, and the ducking after them; a song's channels.
const LAYERS: usize = 8;
const CHANNELS: u8 = 15;

/// The music's flags: ducked for a menu (to half), for the radio (to a quarter), to silence; the layers asked to fade
/// out.
const DUCK: u32 = 8;
const RADIO_DUCK: u32 = 4;
const MUTE: u32 = 2;
const FADE_OUT: u32 = 128;

/// Which layers to play: a bit per layer from the first; keep playing whatever Harry's death would change; fade them
/// all out and stop.
pub const FIRST_LAYER: u32 = 1;
pub const KEEP_ALIVE: u32 = 256;
pub const MUTE_ALL: u32 = 512;

/// The layers' fade (4.12 a second) while Harry is dead or the game is over, and the rate the room's first layer
/// fades at when the room's music picked none.
const DEAD_FADE: i32 = 819;
const FIRST_LAYER_FADE: i32 = 0xF0000;
/// A layer's volume full (4.12), the ducking's targets, the ducking's rate (4.12 a second).
const LAYER_FULL: i32 = 4096;
const MUTED: i32 = 4096;
const RADIO_DUCKED: i32 = 3072;
const DUCKED: i32 = 2048;
const DUCK_RATE: i64 = 1024;
/// The song's channel volume's top.
const CHANNEL_FULL: i32 = 127;

/// The control request stopping the music at once.
const STOP_MUSIC_NOW: i32 = 18;

/// The steps of setting up the layers again: set them up, wait two frames, playing.
const SET_UP_AGAIN: i32 = 3;
const WAIT_SETUP: i32 = 2;
const READ_SETUP: i32 = 1;
const PLAYING: i32 = 0;

/// Queues setting up the song's layers as task `task` (`0x300 +` a row of the layer table) unless it is set up or
/// asked for.
pub(super) fn queue_layers(w: &mut World, task: u16) {
    let r = &mut w.sound.requests;
    if r.song_layers_asked != task && r.song_layers != task {
        r.song_layers_asked = task;
        queue_task(w, SET_UP_LAYERS as i32);
    }
}

/// Queues stopping the music (its layer setup 0xFFFF until it has stopped).
pub(super) fn queue_stop(w: &mut World) {
    w.sound.requests.song_layers = 0xFFFF;
    queue_task(w, STOP_MUSIC as i32);
}

/// Whether `song` is a song other than the one asked for (not a command).
pub(super) fn is_new_song(w: &World, song: i32) -> bool {
    song != KEEP_SONG && song != ROOM_SONGS && w.sound.requests.song as i32 != song
}

/// Starts loading song `song` (nothing for a command).
pub(super) fn start_song(w: &mut World, services: &mut Services<'_>, song: i32) {
    if song == KEEP_SONG || song == ROOM_SONGS {
        return;
    }
    w.sound.requests.song = song as i8;
    let task = usize::try_from(song).ok().and_then(|s| w.data.song_loads.get(s)).copied().unwrap_or(0);
    request(w, services, task as i32);
}

/// Starts song `song` if it is a new one.
pub(super) fn play_new_song(w: &mut World, services: &mut Services<'_>, song: i32) {
    if is_new_song(w, song) {
        start_song(w, services, song);
    }
}

/// The layer of the song's channel `channel` in the song's layer setup. The setup's row is its task's low byte (the
/// game never takes away the 0x300).
fn channel_layer(w: &World, channel: u8) -> u8 {
    let row = w.sound.requests.song_layers as u8 as usize;
    w.data.song_layers.get(row).and_then(|r| r.get(channel as usize)).copied().unwrap_or(0)
}

/// The volume of layer `layer` (its first channel's); 0 for layer 0, or past the last layer setup.
pub(super) fn layer_volume(w: &World, layer: u8) -> u8 {
    if layer == 0 || w.sound.requests.song_layers > LAST_LAYER_SETUP {
        return 0;
    }
    for channel in 0..CHANNELS {
        if channel_layer(w, channel) == layer {
            return w.sound.voices.channel_now(Owner::Song { song: 0, number: channel }).volume;
        }
    }
    0
}

/// Sets layer `layer`'s volume on each of its channels (layer 0: the music's volume, 0-127 to 0-40).
pub(super) fn set_layer_volume(w: &mut World, services: &mut Services<'_>, layer: u8, volume: u8) {
    if layer == 0 {
        w.sound.requests.music_volume = (volume as i32 * MUSIC_VOLUME as i32 / FULL as i32) as i16;
    } else if w.sound.requests.song_layers <= LAST_LAYER_SETUP {
        for channel in 0..CHANNELS {
            if channel_layer(w, channel) == layer {
                notes::channel_control(w, services, 0, channel, 7, volume as i32 & 0x7F);
                crate::sound::original::mirror(w, services, false, |w, s| notes::channel_control(w, s, 0, channel, 7, volume as i32 & 0x7F));
            }
        }
    }
}

/// Sets layer `layer`'s volume (`set_layer_volume`).
pub(super) fn set_layer(w: &mut World, services: &mut Services<'_>, layer: i32, volume: i32) {
    set_layer_volume(w, services, layer as u8, volume as u8)
}

/// The task setting up the song's layers: the setup asked for taken, the song played from its start at the usual
/// volume (the task done).
pub(super) fn start_layers(w: &mut World, services: &mut Services<'_>) {
    let r = &mut w.sound.requests;
    let asked = r.song_layers_asked;
    r.music_fade = 0;
    r.song_layers_asked = 0;
    r.song_layers = asked;
    w.songs.songs.play(0, false);
    crate::sound::original::mirror(w, services, true, |w, _| w.songs.songs.play(0, false));
    let r = &mut w.sound.requests;
    r.music_volume = MUSIC_VOLUME;
    r.music_now = MUSIC_VOLUME;
    set_music_volume(w, MUSIC_VOLUME, MUSIC_VOLUME);
    finish_task(w);
}

/// The task stopping the music: faded out by 4 a frame, then stopped (the task done).
pub(super) fn stop_step(w: &mut World, services: &mut Services<'_>) {
    let r = &mut w.sound.requests;
    if r.music_now > 0 {
        r.music_now = r.music_now.wrapping_sub(4);
    }
    if r.music_now <= 0 {
        r.music_now = 0;
        stop_now(w, services);
        finish_task(w);
    }
    let now = w.sound.requests.music_now;
    w.sound.requests.music_volume = now;
    set_music_volume(w, now, now);
}

/// Stops the music at once: silent, the song stopped (its voices silenced), no fade, no layer setup.
pub(super) fn stop_now(w: &mut World, services: &mut Services<'_>) {
    set_music_volume(w, 0, 0);
    if w.songs.songs.status(0) != crate::sound::song::Status::Closed {
        w.songs.songs.stop(0);
        notes::silence_song(w, services, 0);
    }
    crate::sound::original::mirror(w, services, true, |w, s| {
        if w.songs.songs.status(0) != crate::sound::song::Status::Closed {
            w.songs.songs.stop(0);
            notes::silence_song(w, s, 0);
        }
    });
    w.sound.requests.music_fade = 0;
    w.sound.requests.song_layers = 0;
}

/// Silences every layer's volume (and the ducking).
pub(super) fn mute_layers(w: &mut World) {
    w.sound.requests.layer_volumes = [0; LAYERS + 1];
}

/// Takes the layers' volumes from their channels (layer 0 full when no layers are set up), no ducking.
pub(super) fn read_layers(w: &mut World) {
    for i in 1..LAYERS {
        let v = (layer_volume(w, i as u8) as i32) << 5;
        w.sound.requests.layer_volumes[i] = v as i16;
    }
    if song_layers(w) == 0 {
        w.sound.requests.layer_volumes[0] = 4096;
    }
    w.sound.requests.layer_volumes[LAYERS] = 0;
}

/// Sets up the layers of the song asked for (nothing for a command).
pub(super) fn set_up_song_layers(w: &mut World, services: &mut Services<'_>) {
    let song = w.sound.requests.song as i32;
    if song == KEEP_SONG || song == ROOM_SONGS {
        return;
    }
    let task = usize::try_from(song).ok().and_then(|s| w.data.song_layer_setups.get(s)).copied().unwrap_or(0);
    request(w, services, task as i32);
}

/// Lets the running map's music hook pick the layers (`room_song`: also the song for the room, as a map starts); if a
/// hook ran with room song 0 and picked none, the layers are set with the first layer's bit at 0xF0000. No hook:
/// nothing more.
pub(super) fn update_room(w: &mut World, services: &mut Services<'_>, room_song: u32) {
    w.sound.requests.layers_updated = 0;
    if room_music(w, services, room_song) && room_song == 0 && w.sound.requests.layers_updated == 0 {
        update_layers(w, services, FIRST_LAYER, FIRST_LAYER_FADE, None);
    }
}

/// The running map's music hook (maps::room_music); in the tests, a hook the test sets in its place when it sets one.
#[cfg(not(test))]
fn room_music(w: &mut World, services: &mut Services<'_>, room_song: u32) -> bool {
    crate::maps::room_music(w, services, room_song)
}

#[cfg(test)]
type TestHook = fn(&mut World, &mut Services<'_>, u32) -> bool;

#[cfg(test)]
thread_local! {
    static TEST_HOOK: std::cell::Cell<Option<TestHook>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn room_music(w: &mut World, services: &mut Services<'_>, room_song: u32) -> bool {
    match TEST_HOOK.with(|h| h.get()) {
        Some(hook) => hook(w, services, room_song),
        None => crate::maps::room_music(w, services, room_song),
    }
}

/// `volume` a step of `step` toward `target` (at it once within a step).
fn toward(volume: i32, target: i32, step: i32) -> i32 {
    let left = target.wrapping_sub(volume);
    if volume == target {
        volume
    } else if step < left {
        volume.wrapping_add(step)
    } else if left >= step.wrapping_neg() {
        target
    } else {
        volume.wrapping_sub(step)
    }
}

/// One frame of the music's layers: the layers in `layers` (bits from `FIRST_LAYER`; `KEEP_ALIVE`, `MUTE_ALL`) fade
/// in at twice `fade` (4.12 a second), the others out at `fade`, by the frame's time step; the ducking toward a
/// mute's, the radio's or a menu's; then each layer's channels set (times its limit of 128 in `limits`; none: the
/// game's), the first layer under the ducking. When the layer setup was lost (a new song) it is set up again first, the
/// layers silent meanwhile. While Harry is dead (his health at 0 or below) or the game is over the first layer's bit is
/// set, which asks for no layer: every layer fades out at 0.2. The radio hearing an enemy ducks the music to a quarter
/// unless the layers keep alive.
pub(super) fn update_layers(w: &mut World, services: &mut Services<'_>, layers: u32, fade: i32, limits: Option<&[u8; 8]>) {
    let mut layers = layers as i32;
    let mut fade = fade;
    let limit = |w: &World, i: usize| match limits {
        Some(l) => l[i],
        None => w.data.song_layer_limits.get(i).copied().unwrap_or(128),
    };
    if w.harry.health <= 0 || w.states.play_state == crate::PlayState::GameOver {
        layers &= KEEP_ALIVE as i32;
        layers |= FIRST_LAYER as i32;
        fade = DEAD_FADE;
    }
    if layers & KEEP_ALIVE as i32 == 0 && w.sound.requests.radio_hears {
        w.sound.requests.music_flags |= RADIO_DUCK;
    }
    if w.sound.requests.music_flags & FADE_OUT != 0 {
        layers = (FIRST_LAYER | MUTE_ALL) as i32;
        w.sound.requests.music_flags |= MUTE;
    }
    // The first layer's bit means no layer at all (only the flags kept); without it, the first layer plays.
    if layers & FIRST_LAYER as i32 != 0 {
        layers &= (KEEP_ALIVE | MUTE_ALL) as i32;
    } else {
        layers ^= FIRST_LAYER as i32;
    }
    let delta = w.clock.delta_time_raw;
    let flags = w.sound.requests.music_flags;
    for i in 0..=LAYERS {
        let volume = w.sound.requests.layer_volumes[i] as i32;
        let (step, target) = if i == LAYERS {
            let step = ((delta as i64 * DUCK_RATE) >> 12) as i32;
            let target = if flags & MUTE != 0 {
                MUTED
            } else if flags & RADIO_DUCK != 0 {
                RADIO_DUCKED
            } else if flags & DUCK != 0 {
                DUCKED
            } else {
                0
            };
            (step, target)
        } else if layers >> i & 1 != 0 {
            (delta.wrapping_mul(fade) >> 11, LAYER_FULL)
        } else {
            (delta.wrapping_mul(fade) >> 12, 0)
        };
        w.sound.requests.layer_volumes[i] = toward(volume, target, step) as i16;
    }
    let mut any_layer = false;
    let first_layer_share = (LAYER_FULL - w.sound.requests.layer_volumes[LAYERS] as i32) as i16;
    for i in 0..LAYERS {
        let mut volume = w.sound.requests.layer_volumes[i] as i32;
        any_layer |= volume != 0;
        if i == 0 {
            volume = ((volume as i64 * first_layer_share as i64) >> 12) as i32;
        }
        volume = ((volume as i64 * CHANNEL_FULL as i64) >> 12) as i32;
        volume = volume.min(CHANNEL_FULL);
        volume = volume.wrapping_mul(limit(w, i) as i32) >> 7;
        volume = volume.min(CHANNEL_FULL);
        w.sound.requests.channel_volumes[i] = volume as i8;
    }
    let setup = song_layers(w);
    let set_up = setup != 0 && setup != 0xFFFF;
    let mut playing = false;
    if any_layer {
        match w.sound.requests.setup_step {
            SET_UP_AGAIN => {
                mute_layers(w);
                if set_up {
                    w.sound.requests.setup_step = PLAYING;
                } else {
                    set_up_song_layers(w, services);
                    w.sound.requests.setup_step = WAIT_SETUP;
                }
            }
            WAIT_SETUP => {
                mute_layers(w);
                w.sound.requests.setup_step = READ_SETUP;
            }
            READ_SETUP => {
                if set_up {
                    read_layers(w);
                } else {
                    mute_layers(w);
                }
                w.sound.requests.setup_step = PLAYING;
            }
            PLAYING => playing = true,
            _ => {}
        }
    } else if layers & MUTE_ALL as i32 != 0 {
        if w.sound.requests.setup_step != SET_UP_AGAIN {
            w.sound.requests.setup_step = SET_UP_AGAIN;
            request(w, services, STOP_MUSIC_NOW);
        }
    } else if w.sound.requests.setup_step == PLAYING {
        playing = true;
    }
    if playing {
        if set_up {
            for i in 0..LAYERS {
                let v = w.sound.requests.channel_volumes[i] as u8;
                set_layer_volume(w, services, i as u8, v);
            }
        } else {
            mute_layers(w);
            w.sound.requests.setup_step = SET_UP_AGAIN;
        }
    }
    w.sound.requests.layers_updated = 1;
}

/// Sets the map's song to `song` unless it is `KEEP_SONG` (a room change, the map's music changing its own song).
pub(super) fn change_song(w: &mut World, song: i32) {
    if song != KEEP_SONG {
        w.sound.requests.map_song = song as i8 as i32;
    }
}

/// The task that fades the music out (the crossfade's second step).
const FADE_MUSIC_OUT: i32 = 23;

/// One frame of crossfading to song `song`, on the event's sub-step (once the sound is idle and the map's chunks are
/// in): the layers asked to fade out every frame, the music faded out (task 23), the song started once its layers are
/// gone; then the event's next step. A song already playing goes straight to that (the event command's, as Version 2's
/// audio/music.rs `crossfade_to` has it).
pub(super) fn crossfade_to(w: &mut World, services: &mut Services<'_>, song: i32) {
    if !super::tasks::idle(w) || !crate::map::chunks_loaded(w, services) {
        return;
    }
    let set_sub = |w: &mut World, sub: i32| {
        w.states.play_steps[1] = sub;
        w.states.play_step_data[1] = 0;
        w.states.play_steps[2] = 0;
    };
    match w.states.play_steps[1] {
        0 => {
            if !is_new_song(w, song) {
                set_sub(w, 3);
                return;
            }
            w.sound.requests.music_flags |= FADE_OUT;
            set_sub(w, 1);
        }
        1 => {
            w.sound.requests.music_flags |= FADE_OUT;
            request(w, services, FADE_MUSIC_OUT);
            set_sub(w, 2);
        }
        2 => {
            w.sound.requests.music_flags |= FADE_OUT;
            if song_layers(w) == 0 {
                start_song(w, services, song);
                set_sub(w, 3);
            }
        }
        3 => crate::next_play_step(w),
        _ => {}
    }
}

/// Lets the room pick the song when the map's song says so.
pub(super) fn pick_room_song(w: &mut World, services: &mut Services<'_>) {
    if w.sound.requests.map_song == ROOM_SONGS {
        update_room(w, services, 1);
    }
}

/// The sound is busy or files are still coming: a map's sound start waits.
fn busy(w: &World) -> bool {
    !super::tasks::idle(w) || w.files.length() > 0
}

/// One step of starting the map's song (`map_song`, which the room's music may change in step 0) while a map loads, in the game state's second step counter: the
/// room picks it if the map says so; a new song stops the music (the layers silent), then starts once it has stopped.
/// -1 while the sound is busy or files are still coming, 1 for a step done, 0 when done.
pub(super) fn start_map_song(w: &mut World, services: &mut Services<'_>) -> i32 {
    if busy(w) {
        return -1;
    }
    let current = w.states.steps[1];
    if current == 0 {
        pick_room_song(w, services);
        w.states.steps[1] = w.states.steps[1].wrapping_add(1);
    }
    match current {
        0 | 1 => {
            if !is_new_song(w, w.sound.requests.map_song) {
                w.states.steps[1] = w.states.steps[1].wrapping_add(2);
            } else {
                request(w, services, STOP_MUSIC_NOW);
                mute_layers(w);
                w.states.steps[1] = w.states.steps[1].wrapping_add(1);
            }
        }
        2 => {
            if song_layers(w) == 0 {
                start_song(w, services, w.sound.requests.map_song);
                w.states.steps[1] = w.states.steps[1].wrapping_add(1);
            }
        }
        _ => return 0,
    }
    1
}

/// The music under a menu: the radio not heard, ducked, the room's music hook run.
pub(super) fn update_under_menu(w: &mut World, services: &mut Services<'_>) {
    w.sound.requests.radio_hears = false;
    w.sound.requests.music_flags |= DUCK;
    update_room(w, services, 0);
}

/// Whether `ambience` is other than the one loaded.
pub(super) fn is_new_ambience(w: &World, ambience: i32) -> bool {
    w.sound.requests.ambience as i32 != ambience
}

/// Loads ambience `ambience` (its sound bank).
pub(super) fn load_ambience(w: &mut World, services: &mut Services<'_>, ambience: i32) {
    w.sound.requests.ambience = ambience as i8;
    let task = usize::try_from(ambience).ok().and_then(|a| w.data.ambience_loads.get(a)).copied().unwrap_or(0);
    request(w, services, task as i32);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn services_and<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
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

    /// The opening's music (map0_s00.rs:190-207): the base layer and the flagged layers at the map's 0.1 a second
    /// (409), counted at the 30 lock's time step (2 frames: 526 units, 136). A layer asked for fades in at twice the
    /// rate, 136 x 409 >> 11 = 27 a pass, full (4096) at pass 152; once its flag is gone it fades out at 136 x 409 >>
    /// 12 = 13 a pass, silent at pass 316. The base layer at full sets the music's volume to 40 (127 of 127); a menu
    /// ducks it toward half at 136 x 1024 >> 12 = 34 a pass.
    #[test]
    fn layers_fade_at_the_maps_rate() {
        services_and(|s| {
            let mut w = World::default();
            w.clock.delta_time_raw = 136;
            w.sound.requests.song_layers = 0x301;
            w.harry.health = 100 << 12;
            let flagged = KEEP_ALIVE | 1 << 1;
            for pass in 1..=152 {
                update_layers(&mut w, s, flagged, 409, None);
                let expect = if pass < 152 { 27 * pass } else { 4096 };
                assert_eq!(w.sound.requests.layer_volumes[..3], [expect as i16, expect as i16, 0], "pass {pass}");
            }
            assert_eq!(w.sound.requests.channel_volumes[..2], [127, 127]);
            assert_eq!(w.sound.requests.music_volume, 40);
            assert_eq!(w.sound.requests.layers_updated, 1);
            for pass in 1..=316 {
                update_layers(&mut w, s, KEEP_ALIVE, 409, None);
                let expect = if pass < 316 { 4096 - 13 * pass } else { 0 };
                assert_eq!(w.sound.requests.layer_volumes[..2], [4096, expect as i16], "pass {pass}");
            }
            w.sound.requests.music_flags |= DUCK;
            update_layers(&mut w, s, KEEP_ALIVE, 409, None);
            assert_eq!(w.sound.requests.layer_volumes[LAYERS], 34);
            // 4096 x (4096 - 34) >> 12 = 4062; x 127 >> 12 = 125; the music's volume 125 x 40 / 127 = 39.
            assert_eq!(w.sound.requests.channel_volumes[0], 125);
            assert_eq!(w.sound.requests.music_volume, 39);
        });
    }

    /// An event's crossfade, a sub-step each frame: a song already asked goes straight to sub-step 3; a new one asks
    /// the layers out (1), the music's fade-out (2), is started once its layers are gone (3); sub-step 3 moves the
    /// event's step on. (Each frame on a fresh world: the chunks' look holds the next on a world with no map.)
    #[test]
    fn crossfade_to_a_song() {
        services_and(|s| {
            let at = |sub: i32, layers: u16| {
                let mut w = World::default();
                w.sound.requests.song = 9;
                w.sound.requests.song_layers = layers;
                w.states.play_steps[1] = sub;
                w
            };
            let mut w = at(0, 0x301);
            crossfade_to(&mut w, s, 9);
            assert_eq!(w.states.play_steps, [0, 3, 0]);
            let mut w = at(3, 0x301);
            crossfade_to(&mut w, s, 9);
            assert_eq!(w.states.play_steps, [1, 0, 0]);
            let mut w = at(0, 0x301);
            crossfade_to(&mut w, s, 30);
            assert_eq!((w.states.play_steps[1], w.sound.requests.music_flags & FADE_OUT), (1, FADE_OUT));
            let mut w = at(2, 0x301);
            crossfade_to(&mut w, s, 30);
            assert_eq!((w.states.play_steps[1], w.sound.requests.song), (2, 9), "its layers still set up");
            let mut w = at(2, 0);
            crossfade_to(&mut w, s, 30);
            assert_eq!((w.states.play_steps[1], w.sound.requests.song), (3, 30));
        });
    }

    /// Harry dead (his health at 0): the first layer's bit set, which asks for no layer: every layer out at 0.2 (819),
    /// 136 x 819 >> 12 = 27 a pass.
    #[test]
    fn layers_fade_out_once_harry_is_dead() {
        services_and(|s| {
            let mut w = World::default();
            w.clock.delta_time_raw = 136;
            w.sound.requests.song_layers = 0x301;
            w.sound.requests.layer_volumes[1] = 4096;
            w.sound.requests.layer_volumes[0] = 4096;
            w.harry.health = 0;
            update_layers(&mut w, s, KEEP_ALIVE | 1 << 1, 409, None);
            assert_eq!(w.sound.requests.layer_volumes[..2], [4096 - 27, 4096 - 27]);
        });
    }

    /// No layer sounding and all asked to fade out: the music stopped once (its setup to be made again).
    #[test]
    fn layers_all_out_stop_the_music_once() {
        services_and(|s| {
            let mut w = World::default();
            w.sound.requests.started = true;
            w.sound.requests.song_layers = 0x301;
            w.harry.health = 100 << 12;
            update_layers(&mut w, s, FIRST_LAYER | MUTE_ALL, 409, None);
            assert_eq!(w.sound.requests.setup_step, SET_UP_AGAIN);
            assert_eq!(w.sound.requests.tasks, [STOP_MUSIC]);
            update_layers(&mut w, s, FIRST_LAYER | MUTE_ALL, 409, None);
            assert_eq!(w.sound.requests.tasks, [STOP_MUSIC]);
        });
    }

    /// The radio hearing an enemy ducks the music toward a quarter (3072) at 136 x 1024 >> 12 = 34 a pass, unless the
    /// layers keep alive; under a menu the radio is not heard and the ducking is a menu's (DUCK).
    #[test]
    fn the_radio_ducks_unless_kept_alive() {
        services_and(|s| {
            let mut w = World::default();
            w.clock.delta_time_raw = 136;
            w.harry.health = 100 << 12;
            w.sound.requests.song_layers = 0x301;
            w.sound.requests.radio_hears = true;
            update_layers(&mut w, s, KEEP_ALIVE, 409, None);
            assert_eq!(w.sound.requests.music_flags & RADIO_DUCK, 0);
            update_layers(&mut w, s, 1 << 1, 409, None);
            assert_eq!(w.sound.requests.music_flags & RADIO_DUCK, RADIO_DUCK);
            assert_eq!(w.sound.requests.layer_volumes[LAYERS], 34);
            update_under_menu(&mut w, s);
            assert!(!w.sound.requests.radio_hears);
            assert_eq!(w.sound.requests.music_flags & DUCK, DUCK);
        });
    }

    /// The room's music: with no music hook for the running map (none in part 1, maps::room_music) the layers are left
    /// as they are, not updated; the map's song 1 lets the room pick it, other songs do not.
    #[test]
    fn the_room_runs_the_maps_hook_only() {
        services_and(|s| {
            let mut w = World::default();
            w.harry.health = 100 << 12;
            w.sound.requests.layers_updated = 1;
            w.sound.requests.layer_volumes[0] = 100;
            update_room(&mut w, s, 0);
            assert_eq!(w.sound.requests.layers_updated, 0);
            assert_eq!(w.sound.requests.layer_volumes[0], 100);
            assert_eq!(w.sound.requests.setup_step, PLAYING);
            w.sound.requests.map_song = ROOM_SONGS;
            pick_room_song(&mut w, s);
            assert_eq!(w.sound.requests.layers_updated, 0);
        });
    }

    /// The map's song kept on 0 (KEEP_SONG), changed to any other (music.rs:140-143 of the translation).
    #[test]
    fn change_song_keeps_on_keep_song() {
        let mut w = World::default();
        w.sound.requests.map_song = 5;
        change_song(&mut w, KEEP_SONG);
        assert_eq!(w.sound.requests.map_song, 5);
        change_song(&mut w, 7);
        assert_eq!(w.sound.requests.map_song, 7);
    }

    /// A map's hook that ran and picked no layer, and one that picked its own.
    fn hook_picking_none(_w: &mut World, _s: &mut Services<'_>, _room_song: u32) -> bool {
        true
    }

    fn hook_picking_its_own(w: &mut World, s: &mut Services<'_>, _room_song: u32) -> bool {
        update_layers(w, s, KEEP_ALIVE | 1 << 2, 409, None);
        true
    }

    /// The room's song 7, as map0_s00's hook sets it for a room (change_song in its room song 1 pass).
    fn hook_setting_song(w: &mut World, _s: &mut Services<'_>, room_song: u32) -> bool {
        if room_song == 1 {
            change_song(w, 7);
        }
        true
    }

    /// A hook that ran with room song 0 and picked no layer: the layers set with the first layer's bit (no layer) at
    /// 0xF0000, every layer silent at once; one that picked its own: only its layers.
    #[test]
    fn the_room_plays_the_first_layer_when_the_hook_picked_none() {
        services_and(|s| {
            let mut w = World::default();
            w.clock.delta_time_raw = 136;
            w.harry.health = 100 << 12;
            w.sound.requests.song_layers = 0x301;
            w.sound.requests.layer_volumes[0] = 4096;
            w.sound.requests.layer_volumes[3] = 2000;
            TEST_HOOK.with(|h| h.set(Some(hook_picking_none)));
            update_room(&mut w, s, 0);
            assert_eq!(w.sound.requests.layer_volumes[..4], [0, 0, 0, 0]);
            assert_eq!(w.sound.requests.layers_updated, 1);
            let mut w = World::default();
            w.clock.delta_time_raw = 136;
            w.harry.health = 100 << 12;
            w.sound.requests.song_layers = 0x301;
            TEST_HOOK.with(|h| h.set(Some(hook_picking_its_own)));
            update_room(&mut w, s, 0);
            // Its own: layer 2 and, without the first layer's bit, the first layer, each in at 136 x 409 >> 11 = 27;
            // the room's rule not run after it.
            assert_eq!(w.sound.requests.layer_volumes[..3], [27, 0, 27]);
            // Room song 1 (as a map starts): the first-layer rule does not apply.
            let mut w = World::default();
            w.sound.requests.song_layers = 0x301;
            w.sound.requests.layer_volumes[0] = 4096;
            TEST_HOOK.with(|h| h.set(Some(hook_picking_none)));
            update_room(&mut w, s, 1);
            assert_eq!(w.sound.requests.layer_volumes[0], 4096);
            assert_eq!(w.sound.requests.layers_updated, 0);
            TEST_HOOK.with(|h| h.set(None));
        });
    }

    /// The map's song 1 lets the room pick: the song its hook sets through change_song in step 0 is the one checked
    /// (new: the music stopped, the layers muted) and, once stopped, started (music.rs:573-597 of the translation).
    #[test]
    fn the_map_song_starts_the_song_the_room_picked() {
        services_and(|s| {
            let mut w = World::default();
            w.sound.requests.map_song = ROOM_SONGS;
            TEST_HOOK.with(|h| h.set(Some(hook_setting_song)));
            assert_eq!(start_map_song(&mut w, s), 1);
            assert_eq!(w.sound.requests.map_song, 7);
            assert_eq!(w.states.steps[1], 2);
            assert_eq!(w.sound.requests.tasks, [STOP_MUSIC]);
            assert_eq!(start_map_song(&mut w, s), -1);
            // The music has stopped.
            w.sound.requests.tasks.clear();
            w.sound.requests.current_task = 0;
            w.sound.requests.song_layers = 0;
            assert_eq!(start_map_song(&mut w, s), 1);
            assert_eq!(w.sound.requests.song, 7);
            assert_eq!(w.states.steps[1], 3);
            TEST_HOOK.with(|h| h.set(None));
        });
    }
}
