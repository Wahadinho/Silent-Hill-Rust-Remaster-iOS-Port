// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The game's sound requests and its queue of sound tasks (U8c): `request` takes a task number, a sound played or
//! stopped at once, or control (mono or stereo, stop every sound, fade the music out, mute the game) and loads,
//! queued. The queue holds task numbers: 1 start the voice line asked for, 2 stop it, 6 seek to one ahead of time, 7
//! set up the song's layers, 8 stop the music, 32-71 load a song (its events, then its instruments' bank), 160-244
//! load a sound bank. A task queued again moves to the end; stopping the voice line also drops a start not begun.
//!
//! The game's rules are kept as the translation has them (audio/tasks.rs, loading.rs, voice.rs's stop). What goes:
//! the sound chip's and the disc drive's set-up, the disc commands, seeks, reads and their error count, and the
//! reading of a bank or song in pieces: a bank or song task asks `loads` for its record and, once it is in, opens it
//! (a bank's samples added to the mixer). A voice line (decision STREAMS) is started and stopped by the game's own
//! steps, a step a pass: its volume, the music's drop to 24 while it plays, its clock in frames, and its stop's fade by
//! 24 a pass with the music back to 40 (translation voice.rs:160-175, :282-321; tasks.rs's queue and clock); its sound
//! is a stream of ours (sound/voice.rs). No disc drive (the owner, Nov 11): the original's steps that only command its
//! drive (the read mode, the filter, the seek, the read, the pause) are gone, so a line starts once the Mac has its
//! sound, and is no longer pending from the pass it starts (docs/notes/spoken-lines.md).

use engine::Services;
use engine::loads::LoadId;
use engine::mixer::Pcm;
use engine::named::{Field, Named, Record, Visitor};

use super::music::{queue_layers, queue_stop, start_layers, stop_now, stop_step};
use super::sfx::{cut_all, key_off, play_sound, stop_all, stop_last_voice};
use super::volume::{effects_level, set_music_volume, set_reverb_depth};
use crate::World;
use crate::data::Song;
use crate::sound::notes::{self, Bank, BankSound, EnvelopeChanges};
use crate::sound::{drive, voice};

/// Queued tasks: start the voice line asked for, stop it, seek to one ahead of time; set up the song's layers, stop
/// the music.
pub(super) const START_VOICE_LINE: u8 = 1;
pub(super) const STOP_VOICE_LINE: u8 = 2;
pub(super) const SEEK_VOICE_LINE: u8 = 6;
pub(super) const SET_UP_LAYERS: u8 = 7;
pub(super) const STOP_MUSIC: u8 = 8;

/// What the sound system is doing (`streaming_state`).
pub(super) const IDLE: u8 = 0;
const VOICE_LINE_PLAYING: u8 = 1;
const LOADING: u8 = 2;
const VOICE_LINE_SEEKING: u8 = 3;
const VOICE_LINE_WAITING: u8 = 4;
const TASKS_WAITING: u8 = 5;

/// A load's steps: which bank or song, its kind's one closed, its record asked for, waited on and opened.
const PICK: u8 = 0;
const CLOSE: u8 = 1;
const ASK: u8 = 2;
const OPEN: u8 = 3;

/// The voice line's stop steps, a pass each: faded out by 24 a pass, muted, then cleaned up.
const FADE: u8 = 0;
const MUTE: u8 = 1;
const CLEAN_UP: u8 = 2;

/// Sound: Original's steps of a voice line (the drive's pacing, sound::drive), numbered apart from Clear's so a line
/// under way keeps its path whatever the setting does meanwhile. The start's, after its first: the reading set for a
/// stream, the line followed, the follow sent, its place worked out, the drive sent there, the reading begun, playing.
/// Seeking ahead takes the same up to the drive sent there, then stops it there. The stop's, after the mute: the
/// reading stopped.
const SET_FOR_STREAM: u8 = 11;
const FOLLOW: u8 = 12;
const SEND_FOLLOW: u8 = 13;
const FIND_PLACE: u8 = 14;
const SEND_THERE: u8 = 15;
const BEGIN_READING: u8 = 16;
const PLAY_READING: u8 = 17;
const STOP_THERE: u8 = 16;
const STOP_READING: u8 = 11;

/// The voice line's start, a step a pass, the game's own two: its volumes set, its length worked out and its sound
/// asked for; then, once the Mac has its sound, playing and no longer pending. Seeking to a line ahead of time takes
/// the same two: its voice silent and its sound asked for; then, once the sound is in, no longer pending.
const START_LINE: u8 = 0;
const PLAY_LINE: u8 = 1;
/// The music's volume while a voice line plays, and the frames a line's clock runs past its own length.
const MUSIC_UNDER_VOICE: i16 = 24;
const LENGTH_PAST: u32 = 32;
/// A voice line's own volume: the quieter lines at the effects' level of 84, three quieter still.
const VOICE_AT_EFFECTS_LEVEL: [u16; 12] = [53, 56, 596, 597, 598, 600, 602, 612, 614, 620, 657, 606];
const VOICE_50: [u16; 2] = [723, 725];
const VOICE_40: u16 = 724;

/// The bank tasks and the song tasks: a bank's entry in the game's list of banks and songs is its task less 160, a
/// song's its task plus 54; a song's instruments' bank is its task plus 173. The ambiences' banks (170-204) set the
/// reverb's depth from the ambience reverb table (by task less 170).
const FIRST_BANK_TASK: i32 = 160;
const LAST_BANK_TASK: i32 = 245;
const FIRST_SONG_TASK: u16 = 32;
const LAST_SONG_TASK: u16 = 72;
const SONG_ENTRY: usize = 54;
const SONG_BANK: u16 = 173;
const FIRST_AMBIENCE_TASK: u8 = 170;
const LAST_AMBIENCE_TASK: u8 = 204;
/// The bank number a song's channels play (its instruments' kind).
const SONG_INSTRUMENTS: i32 = 3;

/// The volumes the game starts with and goes back to: full, the music's usual 40, the voice lines' 84, reverb 20 of
/// type 1.
pub(super) const FULL: i16 = 127;
pub(super) const MUSIC_VOLUME: i16 = 40;
const VOICE_VOLUME: i16 = 84;
const REVERB_TYPE: i32 = 1;
const REVERB_DEPTH: u8 = 20;

/// The sound last keyed on: the voice it plays on (-1 none), its bank, program, tone and note, its pitch, its left
/// and right volumes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyOn {
    pub voice: i32,
    pub bank: i16,
    pub program: i16,
    pub tone: i16,
    pub note: i16,
    pub pitch: i16,
    pub left: i16,
    pub right: i16,
}

/// One sound played directly, as a check run notes it: the sound, the voice it got (-1 none), the loudness it was keyed
/// on at (left, right: 0 silent) and the whole game's volume then (127 full, 0 muted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyed {
    pub sound: i32,
    pub voice: i32,
    pub left: i16,
    pub right: i16,
    pub game_volume: i16,
    /// The pitch it was keyed on at (0 with no voice).
    pub pitch: u16,
    /// Played as the app's own (a menu's sound): the game's volume does not take it.
    pub own: bool,
}

/// The sound requests' state: what the sound system is doing, its queue, its volumes, the sound last keyed on, the
/// song and its layers, and the requests made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Requests {
    /// The sound system has been started (`init`, run before the first request or task).
    pub started: bool,
    /// The voice line asked for, and the one playing, 0 none.
    pub voice_line_asked: u16,
    pub voice_line: u16,
    /// The song loaded (its load task, 32-71).
    pub song_loaded: u16,
    /// The bank loaded for each kind after the base one: weapons, ambience, the song's instruments (their load task).
    pub bank_loaded: [u16; 3],
    /// The song's layer setup (its task, 0x301-0x328: `0x300 +` a row of the layer table; 0 no music, 0xFFFF
    /// stopping), and the one asked for, not set up yet.
    pub song_layers: u16,
    pub song_layers_asked: u16,
    /// Stereo (1), not mono (0).
    pub stereo: u8,
    /// Stopping a voice line.
    pub voice_line_stopping: u8,
    /// How fast the music fades out, 0 not fading.
    pub music_fade: u8,
    /// A bank or a song is loading.
    pub loading: u8,
    /// The voice line was stopped.
    pub voice_line_stopped: u8,
    /// The whole game fading to silence.
    pub muted: u8,
    /// The steps of a load and of stopping the voice line.
    pub load_step: u8,
    pub voice_stop_step: u8,
    /// The volumes: the voice lines', the effects', the music's to reach and the one set now (a step a frame toward
    /// it), the whole game's (fading when muted), the options' per kind (0-127), the reverb's depth.
    pub voice_volume: i16,
    pub effects_volume: i16,
    pub music_volume: i16,
    pub music_now: i16,
    pub game_volume: i16,
    pub option_voice: u8,
    pub option_music: u8,
    pub option_effects: u8,
    pub reverb_depth: u8,
    pub key_on: KeyOn,
    /// The tasks waiting, the first being worked on, and the first as the frame's update saw it.
    pub tasks: Vec<u8>,
    pub current_task: u8,
    /// A voice line is being started or sought.
    pub voice_line_pending: u8,
    /// The area change's leaving sound, from the change until the arrival (0 none): it plays out, the new ambience's
    /// cut leaves it (docs/notes/door-leaving-sound.md).
    pub leaving_sound: u16,
    /// The sound last started on each voice, 0 none (by voice), and the pitch it started at.
    pub voice_sounds: Vec<u16>,
    pub voice_pitches: Vec<u16>,
    /// The bank or song being loaded: its entry in the game's list of banks and songs, its kind, the load asked.
    pub load_entry: usize,
    pub load_kind: u8,
    pub load: Option<LoadId>,
    /// The song asked for (`song`, 0 none; 0 and 1 are commands, not songs), the ambience loaded.
    pub song: i8,
    pub ambience: i8,
    /// The running map's song command (0 keep the song, 1 the room picks it, else the song) and its ambience, set
    /// from the map's record as the map loads (decision MAPSONG); the room change and the map's music change the song,
    /// Old Silent Hill's streets their ambience.
    pub map_song: i32,
    pub map_ambience: i32,
    /// The layers' volumes (4096 full): 8 layers, then the ducking.
    pub layer_volumes: [i16; 9],
    /// The step of setting up the layers again (3 set them up, 2 and 1 wait, 0 playing), and whether the map's
    /// music updated the layers itself.
    pub setup_step: i32,
    pub layers_updated: i32,
    /// The volumes the layers' frame worked out for each layer's channels (0-127).
    pub channel_volumes: [i8; 8],
    /// The music's flags (ducked for a menu, for the radio, muted, fading out).
    pub music_flags: u32,
    /// The radio on and hearing an enemy (the music ducked to a quarter); a new game starts without.
    pub radio_hears: bool,
    /// The radio's two channels of static (`sound::radio`).
    pub radio_noise: [crate::sound::radio::Channel; 2],
    /// The wobbling layer limit's phase (the old town's and the shop's music).
    pub wobble_phase: u32,
    /// The running place's room music's own values from step to step (`maps::music`).
    pub room_music: crate::maps::music::RoomMusic,
    /// The requests made since the named-state line last took them, in the order made (`sound.requests`); kept only
    /// while the line records (`recording`, off in the app the player runs, so nothing is kept there).
    pub made: Vec<i32>,
    /// The sounds the game played directly, not through a request (the Options screen's move, confirm and cancel), in
    /// the order played; kept only while the line records, for the comparison's sound list, never a request; with each, the
    /// requests made before it (`made`'s length then), so the list keeps the order of the two.
    pub played: Vec<i32>,
    pub played_at: Vec<usize>,
    pub recording: bool,
    /// A check run's note of every sound played directly (`--sound-log`): kept while it is `Some`, taken each step.
    pub keyed: Option<Vec<Keyed>>,
    /// The step of starting a voice line, and the line being started.
    pub voice_start_step: u8,
    pub start_line: u16,
    /// The voice line's clock in frames: the frame count it started at, the frames it has played, its length (the
    /// line's own and 32 more); and the frames counted at the last sound pass.
    pub voice_started: u32,
    pub voice_played: u32,
    pub voice_length: u32,
    pub frames: u32,
    /// The voice lines' volume as last set (0-127, before the options' voice volume): what the stream sounds at.
    pub voice_level: i16,
    /// The voice line's sound (decision STREAMS).
    pub voice: voice::Lines,
    /// Seeking to a voice line ahead of time: its step, and the line.
    pub voice_seek_step: u8,
    pub seek_line: u16,
    /// Each bank's samples given to the mixer, by the bank's record name: the mixer keeps them for every later load
    /// of that bank (never cleared by a reset: the mixer keeps them through it).
    pub banks_given: Vec<(String, Vec<BankSound>)>,
}

impl Requests {
    /// Voice `vo` no longer plays the sound last started on it: that sound has ended (the notes' check of the voices
    /// keyed on and silent, Version 1's audio/sfx.rs:295), or another note has the voice. A change meant for that
    /// sound finds no voice from here on.
    pub(crate) fn forget_voice(&mut self, vo: usize) {
        if let Some(sound) = self.voice_sounds.get_mut(vo) {
            *sound = 0;
        }
    }
}

/// A bank record as a load gives it: the bank as the notes read it, and its samples.
#[derive(Default)]
struct BankFile {
    bank: Bank,
    samples: Vec<SampleRecord>,
}

#[derive(Default)]
struct SampleRecord {
    pcm: Vec<i16>,
    rate: u32,
    looped: bool,
    loop_start: u32,
}

impl Named for BankFile {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.bank.visit(v);
        self.samples.visit_field("samples", v);
    }
}

impl Record for BankFile {
    const KIND: &'static str = "banks";
}

impl Named for SampleRecord {
    fn visit(&mut self, v: &mut dyn Visitor) {
        let mut bytes: Vec<u8> = self.pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        bytes.visit_field("pcm", v);
        self.pcm = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        self.rate.visit_field("rate", v);
        self.looped.visit_field("looped", v);
        self.loop_start.visit_field("loop_start", v);
    }
}

/// A song record as a load gives it: its events, and the envelope changes its events make.
#[derive(Default)]
struct SongFile {
    song: Song,
    changes: EnvelopeChanges,
}

impl Named for SongFile {
    fn visit(&mut self, v: &mut dyn Visitor) {
        self.song.visit(v);
        self.changes.visit(v);
    }
}

impl Record for SongFile {
    const KIND: &'static str = "songs";
}

/// Starts the sound system once, before its first request or task: stereo, full volumes in the options, then
/// `reset`.
fn started(w: &mut World, services: &mut Services<'_>) {
    if w.sound.requests.started {
        return;
    }
    w.sound.requests.started = true;
    set_stereo(w, services, 1);
    let r = &mut w.sound.requests;
    r.option_effects = FULL as u8;
    r.option_music = FULL as u8;
    r.option_voice = FULL as u8;
    voice::ask_table(w, services);
    reset(w, services);
}

/// Does sound task `task`: by its high byte, control and loads (0), a song's layers (3-4), a sound played (5-6) or
/// stopped (7-8: the sound `task - 0x200`), the last voice stopped (11-12), a voice line (16-22).
pub(crate) fn request(w: &mut World, services: &mut Services<'_>, task: i32) {
    started(w, services);
    if w.sound.requests.recording {
        w.sound.requests.made.push(task);
    }
    let task = task as u32;
    match task >> 8 & 0xFF {
        0 => control(w, services, task as u16 as i32),
        3 | 4 => queue_layers(w, task as u16),
        5 | 6 => {
            play_sound(w, services, task as u16, 0, 0);
        }
        7 | 8 => key_off(w, services, task.wrapping_sub(0x200) as u16),
        11 | 12 => stop_last_voice(w, services),
        16..=22 => queue_voice_line(w, task as u16),
        _ => {}
    }
}

/// Whether the sound system is idle (no voice line playing, nothing loading or waiting).
pub(crate) fn idle(w: &World) -> bool {
    streaming_state(w) == IDLE
}

/// What the sound system is doing: a voice line playing, a bank or a song loading, a voice line being sought ahead of
/// time, one waiting to start, other tasks waiting; or idle.
pub(super) fn streaming_state(w: &World) -> u8 {
    let r = &w.sound.requests;
    if r.voice_line != 0 {
        return VOICE_LINE_PLAYING;
    }
    if r.loading != 0 {
        return LOADING;
    }
    if r.voice_seek_step != 0 {
        return VOICE_LINE_SEEKING;
    }
    if r.voice_line_pending != 0 {
        return VOICE_LINE_WAITING;
    }
    if r.current_task == 0 {
        return IDLE;
    }
    TASKS_WAITING
}

/// Whether a voice line is playing.
pub(super) fn voice_line_playing(w: &World) -> bool {
    streaming_state(w) == VOICE_LINE_PLAYING
}

/// The control tasks (0-255): mono (1) or stereo (2); stop every sound (16), cut them (17); stop the music (18), the
/// voice line (19), all of it (20), cut first (21); fade the music out (22 slowly, 23 faster); mute the game (3) and
/// back (4). Tasks 160-244 load a sound bank, 32-71 a song.
pub(crate) fn control(w: &mut World, services: &mut Services<'_>, task: i32) {
    started(w, services);
    let task = task as u16;
    match task {
        1 => set_stereo(w, services, 0),
        2 => set_stereo(w, services, 1),
        16 => {
            stop_all(w, services);
            stop_last_voice(w, services);
        }
        17 => {
            cut_all(w, services);
            stop_last_voice(w, services);
        }
        18 => queue_stop(w),
        19..=21 => {
            if task == 21 {
                cut_all(w, services);
            }
            if task != 19 {
                stop_all(w, services);
                stop_last_voice(w, services);
                queue_stop(w);
            }
            queue_voice_stop(w);
        }
        22 => w.sound.requests.music_fade = 1,
        23 => w.sound.requests.music_fade = 2,
        3 => w.sound.requests.muted = 1,
        4 => w.sound.requests.muted = 0,
        _ => {}
    }
    if (FIRST_BANK_TASK..LAST_BANK_TASK).contains(&(task as i32)) {
        queue_bank_load(w, task as u8);
    }
    if (FIRST_SONG_TASK..LAST_SONG_TASK).contains(&task) {
        queue_song_load(w, services, task);
    }
}

/// Sets the sound to stereo (1) or mono (0), the effects' volume full. Anything else does nothing.
pub(super) fn set_stereo(w: &mut World, services: &mut Services<'_>, stereo: u8) {
    match stereo {
        0 => notes::set_mono(w, services, true),
        1 => notes::set_mono(w, services, false),
        _ => return,
    }
    w.sound.requests.effects_volume = FULL;
    w.sound.requests.stereo = stereo;
}

/// The song's layer setup (0 no music, 0xFFFF stopping).
pub(super) fn song_layers(w: &World) -> u16 {
    w.sound.requests.song_layers
}

// ---- The queue ----

/// Queues `task`: moved to the end if it is already waiting (not the one being worked on, the first); stopping the
/// voice line (2) also drops a start of one (1) waiting, and the voice line is no longer pending. As the game walks
/// on from the same place after a drop, of two equal entries in a row the second stays.
pub(crate) fn queue_task(w: &mut World, task: i32) {
    let task = task as u8;
    let r = &mut w.sound.requests;
    let drop_all = |tasks: &mut Vec<u8>, task: u8| -> bool {
        let mut dropped = false;
        let mut i = 1;
        while i < tasks.len() {
            if tasks[i] == task {
                tasks.remove(i);
                dropped = true;
            }
            i += 1;
        }
        dropped
    };
    if task == STOP_VOICE_LINE && drop_all(&mut r.tasks, START_VOICE_LINE) {
        r.voice_line_pending = 0;
    }
    drop_all(&mut r.tasks, task);
    r.tasks.push(task);
    r.current_task = r.tasks[0];
}

/// Ends the task being worked on: the queue moves up one, if it holds any.
pub(super) fn finish_task(w: &mut World) {
    let r = &mut w.sound.requests;
    if !r.tasks.is_empty() {
        r.tasks.remove(0);
    }
}

/// Queues loading sound bank `task` (160-244), after stopping the voice line if one plays.
fn queue_bank_load(w: &mut World, task: u8) {
    if w.sound.requests.voice_line != 0 {
        queue_task(w, STOP_VOICE_LINE as i32);
    }
    queue_task(w, task as i32);
    w.sound.requests.loading = 1;
}

/// Queues loading song `task` (32-71) unless it is loaded: the voice line and the music stopped, the song's
/// instruments' bank (`task + 173`) loaded first.
fn queue_song_load(w: &mut World, services: &mut Services<'_>, task: u16) {
    if w.sound.requests.song_loaded == task {
        return;
    }
    if w.sound.requests.voice_line != 0 {
        queue_task(w, STOP_VOICE_LINE as i32);
    }
    queue_stop(w);
    request(w, services, task.wrapping_add(SONG_BANK) as i32);
    queue_task(w, task as i32);
    w.sound.requests.song_loaded = task;
    w.sound.requests.loading = 1;
}

/// Plays voice line `task & 0xFFF` if the game has it: the one playing stopped, then it started, its clock from now.
fn queue_voice_line(w: &mut World, task: u16) {
    let asked = task & 0xFFF;
    w.sound.requests.voice_line_asked = asked;
    if voice::line(w, asked).is_none() {
        return;
    }
    let now = frame_count(w);
    let r = &mut w.sound.requests;
    r.voice_line_pending = 1;
    r.voice_started = now;
    r.voice_played = 0;
    queue_task(w, STOP_VOICE_LINE as i32);
    w.sound.requests.voice_line = asked;
    queue_task(w, START_VOICE_LINE as i32);
}

/// The frames counted so far: those to the last sound pass and this pass's own (the voice line's clock, in frames).
pub(super) fn frame_count(w: &World) -> u32 {
    w.sound.requests.frames.wrapping_add(w.clock.uncapped_frames as u32)
}

/// Queues stopping the voice line.
fn queue_voice_stop(w: &mut World) {
    queue_task(w, STOP_VOICE_LINE as i32);
    w.sound.requests.voice_line_stopped = 1;
}

// ---- Each frame, and the start ----

/// The sound system's work each frame: a step of the first task (a task it doesn't know is dropped); the voice
/// line's clock; the music fading out (by the fade speed a frame, then stopped) or moving a step toward its volume; a
/// voice line that has run its length stopped; the whole game fading to silence (8 a frame) or back (4).
pub(crate) fn run_tasks(w: &mut World, services: &mut Services<'_>) {
    started(w, services);
    drive::follow_reads(w);
    voice::take_table(w, services);
    let now = frame_count(w);
    let first = w.sound.requests.tasks.first().copied().unwrap_or(0);
    w.sound.requests.current_task = first;
    match first {
        0 => {}
        START_VOICE_LINE => voice_line_start_step(w, services, now),
        STOP_VOICE_LINE => voice_line_stop_step(w, services),
        SET_UP_LAYERS => start_layers(w, services),
        STOP_MUSIC => stop_step(w, services),
        task if task >= FIRST_BANK_TASK as u8 => bank_load_step(w, services),
        task if task >= FIRST_SONG_TASK as u8 => song_load_step(w, services),
        SEEK_VOICE_LINE => voice_line_seek_step(w, services),
        _ => finish_task(w),
    }
    let r = &mut w.sound.requests;
    // While a line is sought ahead of time its clock starts again each pass (the game's busy check does it).
    if r.voice_seek_step != 0 {
        r.voice_started = now;
        r.voice_played = 0;
    }
    if r.voice_line != 0 {
        r.voice_played = now.wrapping_sub(r.voice_started);
    }
    if r.music_fade != 0 {
        r.song_layers = 0xFFFF;
        if r.music_now <= 0 {
            r.music_now = 0;
            stop_now(w, services);
        } else {
            r.music_now = r.music_now.wrapping_sub(r.music_fade as i16);
            if r.music_now <= 0 {
                r.music_now = 0;
                stop_now(w, services);
            }
        }
        let now = w.sound.requests.music_now;
        w.sound.requests.music_volume = now;
        set_music_volume(w, now, now);
    } else if r.music_volume != r.music_now {
        let step = if r.music_now < r.music_volume { 1 } else { -1 };
        r.music_now = r.music_now.wrapping_add(step);
        if (r.music_now as i32 - r.music_volume as i32).abs() < 2 {
            r.music_now = r.music_volume;
        }
        let now = r.music_now;
        set_music_volume(w, now, now);
    }
    let r = &mut w.sound.requests;
    if r.voice_played > r.voice_length && r.current_task == 0 {
        if r.voice_line_stopped == 0 {
            queue_task(w, STOP_VOICE_LINE as i32);
        }
        let r = &mut w.sound.requests;
        r.voice_started = now;
        r.voice_played = 0;
    }
    let r = &mut w.sound.requests;
    if r.muted == 1 {
        if r.game_volume > 0 {
            r.game_volume = r.game_volume.wrapping_sub(8);
            if r.game_volume <= 0 {
                r.game_volume = 0;
            }
            let g = r.game_volume;
            notes::set_master_volume(services, g, g);
            crate::sound::original::master(w, services, g, g);
        }
    } else if r.game_volume < FULL {
        r.game_volume = r.game_volume.wrapping_add(4);
        if r.game_volume >= FULL {
            r.game_volume = FULL;
        }
        let g = r.game_volume;
        notes::set_master_volume(services, g, g);
        crate::sound::original::master(w, services, g, g);
    }
    w.sound.requests.frames = now;
    voice::update_volume(w, services);
}

/// Sets the sound system to its start: the reverb (type 1, depth 20), no auto key-off, an empty queue, no sound on
/// any voice, nothing loaded or playing, full game volume, the music's volume 40 and the voice lines' 84.
pub(crate) fn reset(w: &mut World, services: &mut Services<'_>) {
    if !w.sound.requests.started {
        started(w, services);
        return;
    }
    notes::set_auto_key_off(w, 0);
    notes::set_reverb_type(w, services, REVERB_TYPE);
    crate::sound::original::echo_type(w, services);
    w.sound.requests.reverb_depth = REVERB_DEPTH;
    notes::set_reverb_depth(w, services, REVERB_DEPTH as i16, REVERB_DEPTH as i16);
    crate::sound::original::echo_depth(w, services, REVERB_DEPTH as i16, REVERB_DEPTH as i16);
    set_voice_level(w, 0);
    voice::stop(w, services);
    let r = &mut w.sound.requests;
    r.tasks.clear();
    r.voice_sounds.clear();
    r.voice_pitches.clear();
    r.song_loaded = 0;
    r.bank_loaded = [0; 3];
    r.voice_line = 0;
    r.voice_line_stopping = 0;
    r.music_fade = 0;
    r.loading = 0;
    r.voice_line_stopped = 0;
    r.muted = 0;
    r.game_volume = FULL;
    // Original's copy keeps its own book of the sounds on its voices: emptied too (Version 1 zeroes its 24 voices').
    crate::sound::original::mirror_state(w, |w| w.sound.requests.voice_sounds.fill(0));
    notes::set_master_volume(services, FULL, FULL);
    crate::sound::original::master(w, services, FULL, FULL);
    let r = &mut w.sound.requests;
    r.voice_line_pending = 0;
    r.song_layers = 0;
    r.song_layers_asked = 0;
    r.load_step = PICK;
    r.voice_stop_step = FADE;
    r.voice_start_step = START_LINE;
    r.voice_seek_step = START_LINE;
    r.load = None;
    r.voice_volume = VOICE_VOLUME;
    r.music_now = MUSIC_VOLUME;
    r.music_volume = MUSIC_VOLUME;
    set_music_volume(w, MUSIC_VOLUME, MUSIC_VOLUME);
}

// ---- Loading a bank or a song ----

/// The record name of entry `entry` of the game's list of banks and songs (`banks/FOLDER-NAME`, `songs/NAME`).
fn record_name(w: &World, entry: usize, kind: &str) -> Option<String> {
    let file = w.data.audio.get(entry)?.file;
    let f = w.data.files.get(usize::try_from(file).ok()?)?;
    let name = f.name.split_once('.').map_or(f.name.as_str(), |(n, _)| n);
    Some(if kind == "banks" { format!("banks/{}-{}", f.folder, name) } else { format!("songs/{name}") })
}

/// One step of loading the sound bank of the queue's first task: which bank (none if that kind's bank is loaded; an
/// ambience sets its reverb depth), its kind's bank closed, its record asked for, then, once in, its samples added to
/// the mixer and the bank opened as that kind's (the task done).
fn bank_load_step(w: &mut World, services: &mut Services<'_>) {
    match w.sound.requests.load_step {
        PICK => {
            let task = w.sound.requests.tasks[0];
            let entry = task as usize - FIRST_BANK_TASK as usize;
            let kind = w.data.audio.get(entry).map_or(0, |a| a.kind) as u8;
            let r = &mut w.sound.requests;
            r.load_entry = entry;
            r.load_kind = kind;
            if let Some(loaded) = (kind as usize).checked_sub(1).and_then(|k| r.bank_loaded.get_mut(k)) {
                if *loaded == task as u16 {
                    r.load_step = PICK;
                    r.loading = 0;
                    finish_task(w);
                    return;
                }
                *loaded = task as u16;
            }
            if (FIRST_AMBIENCE_TASK..=LAST_AMBIENCE_TASK).contains(&task) {
                let depth = w.data.reverb_depths.get((task - FIRST_AMBIENCE_TASK) as usize).copied().unwrap_or(0);
                if depth != w.sound.requests.reverb_depth {
                    set_reverb_depth(w, services, depth);
                }
            }
            w.sound.requests.load_step = CLOSE;
        }
        CLOSE => {
            let kind = w.sound.requests.load_kind as usize;
            if let Some(bank) = w.sound.voices.banks.get_mut(kind) {
                *bank = None;
            }
            crate::sound::original::bank_closed(w, services, kind);
            w.sound.requests.load_step = ASK;
        }
        ASK => {
            let entry = w.sound.requests.load_entry;
            let name = record_name(w, entry, "banks").unwrap_or_else(|| format!("banks/entry-{entry}"));
            w.sound.requests.load = Some(services.loads.request::<BankFile>(&name));
            w.sound.requests.load_step = OPEN;
        }
        OPEN => {
            let Some(id) = w.sound.requests.load else { return };
            if !services.loads.is_done(id) {
                return;
            }
            if let Some(file) = services.loads.take::<BankFile>(id) {
                let mut bank = file.bank;
                // A bank's samples are given to the mixer the first time it is loaded; every later load of it opens
                // the ones the mixer keeps (a record never changes while the game runs).
                let name = record_name(w, w.sound.requests.load_entry, "banks");
                let kept = name.as_ref().and_then(|n| w.sound.requests.banks_given.iter().find(|(b, _)| b == n)).map(|(_, s)| s.clone());
                let fresh = kept.is_none();
                bank.sounds = match kept {
                    Some(sounds) => sounds,
                    None => file
                        .samples
                        .into_iter()
                        .filter_map(|s| {
                            let loop_start = s.looped.then_some(s.loop_start as usize);
                            let mixer = services.mixer?;
                            let id = mixer.samples().add(Pcm { samples: s.pcm, rate: s.rate, loop_start });
                            Some(BankSound { id, loop_start })
                        })
                        .collect(),
                };
                if let (Some(name), true, Some(_)) = (name, fresh, services.mixer) {
                    w.sound.requests.banks_given.push((name, bank.sounds.clone()));
                }
                if let Some(name) = record_name(w, w.sound.requests.load_entry, "banks") {
                    drive::record_read(w, &name);
                }
                let kind = w.sound.requests.load_kind as usize;
                let copy = w.sound.original.is_some().then(|| bank.clone());
                w.sound.voices.open_bank(kind, bank);
                if let Some(bank) = copy {
                    let name = record_name(w, w.sound.requests.load_entry, "banks");
                    crate::sound::original::bank_opened(w, services, kind, &bank, name.as_deref());
                }
            }
            let r = &mut w.sound.requests;
            r.load = None;
            r.load_step = PICK;
            r.loading = 0;
            finish_task(w);
        }
        _ => {}
    }
}

/// One step of loading the song of the queue's first task: which song, the music stopped and the song of its kind
/// closed (its bank's envelopes put back), its record asked for, then, once in, opened on the song's instruments'
/// bank, with the envelope changes its events make (the task done).
fn song_load_step(w: &mut World, services: &mut Services<'_>) {
    match w.sound.requests.load_step {
        PICK => {
            let entry = SONG_ENTRY + w.sound.requests.tasks[0] as usize;
            let kind = w.data.audio.get(entry).map_or(0, |a| a.kind) as u8;
            let r = &mut w.sound.requests;
            r.load_entry = entry;
            r.load_kind = kind;
            r.load_step = CLOSE;
        }
        CLOSE => {
            stop_now(w, services);
            let kind = w.sound.requests.load_kind as i32;
            if let Some(bank) = w.songs.songs.close(kind) {
                notes::restore_envelopes(&mut w.sound.voices, bank);
            }
            crate::sound::original::mirror(w, services, true, |w, _| {
                if let Some(bank) = w.songs.songs.close(kind) {
                    notes::restore_envelopes(&mut w.sound.voices, bank);
                }
            });
            w.sound.requests.load_step = ASK;
        }
        ASK => {
            let entry = w.sound.requests.load_entry;
            let name = record_name(w, entry, "songs").unwrap_or_else(|| format!("songs/entry-{entry}"));
            w.sound.requests.load = Some(services.loads.request::<SongFile>(&name));
            w.sound.requests.load_step = OPEN;
        }
        OPEN => {
            let Some(id) = w.sound.requests.load else { return };
            if !services.loads.is_done(id) {
                return;
            }
            if let Some(file) = services.loads.take::<SongFile>(id) {
                if let Some(name) = record_name(w, w.sound.requests.load_entry, "songs") {
                    drive::record_read(w, &name);
                }
                let copy = w.sound.original.is_some().then(|| (file.song.clone(), file.changes.envelope_changes.clone()));
                let n = w.songs.songs.open(&file.song, SONG_INSTRUMENTS) as usize;
                let changes = &mut w.sound.voices.envelope_changes;
                if changes.len() <= n {
                    changes.resize(n + 1, Vec::new());
                }
                changes[n] = file.changes.envelope_changes;
                if let Some((song, kept)) = copy {
                    crate::sound::original::mirror(w, services, true, |w, _| {
                        let n = w.songs.songs.open(&song, SONG_INSTRUMENTS) as usize;
                        let changes = &mut w.sound.voices.envelope_changes;
                        if changes.len() <= n {
                            changes.resize(n + 1, Vec::new());
                        }
                        changes[n] = kept.clone();
                    });
                }
            }
            let r = &mut w.sound.requests;
            r.load = None;
            r.load_step = PICK;
            r.loading = 0;
            finish_task(w);
        }
        _ => {}
    }
}

// ---- The voice line's start and stop ----

/// Sets the voice lines' volume (0-127, before the options' voice volume): the stream follows it at the pass's end.
fn set_voice_level(w: &mut World, level: i16) {
    w.sound.requests.voice_level = level;
}

/// Voice line `line`'s own volume: 84, or the effects' level of 84, 50 or 40 for the lines that have their own.
fn line_volume(w: &World, line: u16) -> i16 {
    if VOICE_AT_EFFECTS_LEVEL.contains(&line) {
        effects_level(w, VOICE_VOLUME)
    } else if VOICE_50.contains(&line) {
        50
    } else if line == VOICE_40 {
        40
    } else {
        VOICE_VOLUME
    }
}

/// One step of starting the voice line asked for, a step a pass: the music quieter (24, unless a music fade runs),
/// the line's volume, its length (its own and 32 frames) and its sound asked for; then, once its sound is in, its sound
/// started at its first frame, no longer pending, its clock from `now` (the task done).
fn voice_line_start_step(w: &mut World, services: &mut Services<'_>, now: u32) {
    match w.sound.requests.voice_start_step {
        START_LINE => {
            let r = &mut w.sound.requests;
            if r.music_fade == 0 {
                r.music_volume = MUSIC_UNDER_VOICE;
            }
            r.start_line = r.voice_line_asked;
            let line = r.start_line;
            let volume = line_volume(w, line);
            w.sound.requests.voice_volume = volume;
            set_voice_level(w, volume);
            let length = voice::line(w, line).map_or(0, |l| l.length);
            w.sound.requests.voice_length = length.wrapping_add(LENGTH_PAST);
            voice::ask_stream(w, services, line);
            drive::ask_line(w, services, line);
            drive::stream_volume(w, services, volume);
            w.sound.requests.voice_start_step = if drive::pacing(w) { SET_FOR_STREAM } else { PLAY_LINE };
        }
        PLAY_LINE => {
            // Held while its sound is not in.
            if !voice::stream_ready(w, services) {
                return;
            }
            let line = w.sound.requests.start_line;
            w.sound.requests.voice_line = line;
            voice::start(w, services, line);
            let r = &mut w.sound.requests;
            r.voice_line_pending = 0;
            r.voice_started = now;
            r.voice_played = 0;
            r.voice_start_step = START_LINE;
            finish_task(w);
            w.sound.requests.voice_line_stopped = 0;
        }
        SET_FOR_STREAM => {
            if drive::set_for_stream(w) {
                w.sound.requests.voice_start_step = FOLLOW;
            }
        }
        FOLLOW => w.sound.requests.voice_start_step = SEND_FOLLOW,
        SEND_FOLLOW => {
            if drive::free(w) {
                w.sound.requests.voice_start_step = FIND_PLACE;
            }
        }
        FIND_PLACE => w.sound.requests.voice_start_step = SEND_THERE,
        SEND_THERE => {
            let line = w.sound.requests.start_line;
            if drive::travel_to_line(w, line) {
                w.sound.requests.voice_start_step = BEGIN_READING;
            }
        }
        BEGIN_READING => {
            let line = w.sound.requests.start_line;
            if drive::read_line(w, services, line) {
                w.sound.requests.voice_line_pending = 0;
                w.sound.requests.voice_start_step = PLAY_READING;
            }
        }
        PLAY_READING => {
            // Its sound for the Mac's mixer in long before (asked in the first step).
            if !voice::stream_ready(w, services) {
                return;
            }
            let line = w.sound.requests.start_line;
            w.sound.requests.voice_line = line;
            voice::start(w, services, line);
            crate::sound::original::stream_heard(w, services, true);
            let r = &mut w.sound.requests;
            r.voice_started = now;
            r.voice_played = 0;
            r.voice_start_step = START_LINE;
            finish_task(w);
            w.sound.requests.voice_line_stopped = 0;
        }
        _ => {}
    }
}

/// One step of stopping the voice line, a pass each: faded out by 24 a pass, then muted (its sound stopped), then the
/// voice line gone and the music back to its volume (the task done).
fn voice_line_stop_step(w: &mut World, services: &mut Services<'_>) {
    w.sound.requests.voice_line_stopping = 1;
    match w.sound.requests.voice_stop_step {
        FADE => {
            let voice = w.sound.requests.voice_volume;
            set_voice_level(w, voice);
            drive::stream_volume(w, services, voice);
            let r = &mut w.sound.requests;
            r.voice_volume = r.voice_volume.wrapping_sub(24);
            if r.voice_volume < 2 {
                r.voice_stop_step = MUTE;
            }
        }
        MUTE => {
            w.sound.requests.voice_volume = 0;
            set_voice_level(w, 0);
            voice::stop(w, services);
            drive::stream_volume(w, services, 0);
            crate::sound::original::stream_heard(w, services, false);
            w.sound.requests.voice_stop_step = if drive::pacing(w) { STOP_READING } else { CLEAN_UP };
        }
        STOP_READING => {
            if drive::stop_reading(w) {
                w.sound.requests.voice_stop_step = CLEAN_UP;
            }
        }
        CLEAN_UP => {
            let r = &mut w.sound.requests;
            r.voice_line_stopping = 0;
            r.voice_line = 0;
            r.voice_stop_step = FADE;
            if r.music_fade == 0 {
                r.music_volume = MUSIC_VOLUME;
            }
            finish_task(w);
        }
        _ => {}
    }
}

/// One step of seeking to the voice line asked for ahead of time, a pass each, as the start's: the line's voice silent
/// and its sound asked for; then, once its sound is in, no longer pending (the task done).
fn voice_line_seek_step(w: &mut World, services: &mut Services<'_>) {
    match w.sound.requests.voice_seek_step {
        START_LINE => {
            let r = &mut w.sound.requests;
            r.seek_line = r.voice_line_asked;
            let line = r.seek_line;
            set_voice_level(w, 0);
            drive::stream_volume(w, services, 0);
            voice::ask_stream(w, services, line);
            w.sound.requests.voice_seek_step = if drive::pacing(w) { SET_FOR_STREAM } else { PLAY_LINE };
        }
        SET_FOR_STREAM => {
            if drive::set_for_stream(w) {
                w.sound.requests.voice_seek_step = FOLLOW;
            }
        }
        FOLLOW => w.sound.requests.voice_seek_step = SEND_FOLLOW,
        SEND_FOLLOW => {
            if drive::free(w) {
                w.sound.requests.voice_seek_step = FIND_PLACE;
            }
        }
        FIND_PLACE => w.sound.requests.voice_seek_step = SEND_THERE,
        SEND_THERE => {
            let line = w.sound.requests.seek_line;
            if drive::travel_to_line(w, line) {
                w.sound.requests.voice_seek_step = STOP_THERE;
            }
        }
        STOP_THERE => {
            // Its sound for the Mac's mixer taken, as Clear's seek takes it (in long before: asked in the first step),
            // so no ask is left untaken.
            if !voice::stream_ready(w, services) {
                return;
            }
            if drive::stop_reading(w) {
                let r = &mut w.sound.requests;
                r.voice_seek_step = START_LINE;
                r.voice_line_pending = 0;
                finish_task(w);
            }
        }
        PLAY_LINE => {
            if !voice::stream_ready(w, services) {
                return;
            }
            let r = &mut w.sound.requests;
            r.voice_seek_step = START_LINE;
            r.voice_line_pending = 0;
            finish_task(w);
        }
        _ => {}
    }
}

/// Seeks to voice line `line & 0xFFF` ahead of time, after stopping the one playing: the line asked for and pending.
pub(super) fn seek_voice_line(w: &mut World, line: i32) {
    let r = &mut w.sound.requests;
    r.voice_line_asked = (line & 0xFFF) as u16;
    r.voice_line_pending = 1;
    if r.voice_line != 0 {
        queue_task(w, STOP_VOICE_LINE as i32);
    }
    queue_task(w, SEEK_VOICE_LINE as i32);
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::GameData;
    use crate::data::{AudioFile, FileInfo, SongTrack, SoundEffect};
    use crate::sound::notes::{Owner, Program, Tone};
    use super::super::sfx;
    use crate::sound::requests;
    use crate::sound::song::Status;

    /// The tables a request reads: the title's and the menus' first sound (1281: tone 0, bank 2, program 0, note 48,
    /// offset -30, as the player's table has it), the song and ambience tasks, the banks and songs by file.
    fn data() -> Arc<GameData> {
        let mut sound_effects = vec![SoundEffect::default(); 50];
        sound_effects[1] = SoundEffect { tone: 0, bank: 2, program: 0, note: 48, volume_offset: -30 };
        let pitches = (0..1536).map(|i| (4096.0 * 2f64.powf(i as f64 / 1536.0)) as u16).collect();
        let mut audio = vec![AudioFile { kind: 0, file: -1 }; 127];
        audio[0] = AudioFile { kind: 0, file: 0 };
        audio[2] = AudioFile { kind: 2, file: 1 };
        audio[10] = AudioFile { kind: 2, file: 1 };
        audio[SONG_ENTRY + 35] = AudioFile { kind: 0, file: 2 };
        let file = |folder: &str, name: &str| FileInfo { folder: folder.into(), name: name.into(), kind: String::new(), size: 0 };
        let mut song_loads = vec![0u16; 42];
        song_loads[5] = 35;
        let mut song_layers = vec![vec![0u8; 16]; 41];
        song_layers[1] = vec![0, 1, 1, 2, 2, 3, 3, 4, 5, 6, 7, 0, 0, 0, 0, 0];
        Arc::new(GameData {
            sound_effects,
            pitches,
            audio,
            files: vec![file("1ST", "BASE"), file("1ST", "AMB"), file("SND", "A2")],
            song_loads,
            ambience_loads: vec![0, 162],
            song_layers,
            reverb_depths: vec![40, 10],
            ..GameData::default()
        })
    }

    fn services_and<R>(records: &Path, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(records);
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut services = Services {
            pace: &mut pace,
            loads: &mut loads,
            canvas: &mut canvas,
            textures: &mut textures,
            scene: &mut scene,
            mixer: None,
            settings: &mut settings,
            saves: &mut saves,
        };
        f(&mut services)
    }

    /// Bank 2 with program 0's one tone covering every note.
    fn a_bank() -> Bank {
        let tone = Tone { volume: 127, pan: 64, centre: 60, lowest: 0, highest: 127, sample: 1, ..Tone::default() };
        Bank { volume: 127, pan: 64, programs: vec![Program { volume: 127, pan: 64, tones: vec![tone] }], sounds: Vec::new() }
    }

    /// Runs the tasks a frame at a time until the sound is idle; the frames it took.
    fn frames_until_idle(w: &mut World, s: &mut Services<'_>) -> usize {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut frames = 0;
        while !idle(w) {
            assert!(std::time::Instant::now() < deadline, "the sound is not idle after 10 s");
            s.loads.settle();
            run_tasks(w, s);
            frames += 1;
        }
        frames
    }

    /// The start, the control tasks, the queue's rules, a sound played and stopped, the music stopped and faded, the
    /// game muted, a song's and a bank's loads and the song's layers: each outcome as the translation's code gives
    /// it (audio/tasks.rs, sfx.rs, volume.rs, music.rs, loading.rs, voice.rs's stop), worked by hand.
    #[test]
    fn each_request_kind() {
        services_and(Path::new("/nonexistent"), |s| {
            let mut w = World::new(data());
            // The start (the sound set up and its state reset), and mono and stereo.
            request(&mut w, s, 1);
            let r = &w.sound.requests;
            assert_eq!((r.option_voice, r.option_music, r.option_effects), (127, 127, 127));
            assert_eq!((r.music_now, r.music_volume, r.voice_volume, r.game_volume, r.reverb_depth), (40, 40, 84, 127, 20));
            assert_eq!((r.stereo, r.effects_volume, w.sound.voices.mono, w.sound.voices.reverb_type), (0, 127, true, 1));
            assert_eq!(w.songs.songs.list[0].left_volume, 40 * 127 >> 7);
            request(&mut w, s, 2);
            assert_eq!((w.sound.requests.stereo, w.sound.voices.mono), (1, false));

            // A sound (task 1281): 127 - 30 = 97 a side, scaled by the options' 127 to 96, on a voice of its own.
            w.sound.voices.open_bank(2, a_bank());
            request(&mut w, s, 1281);
            let k = w.sound.requests.key_on;
            assert_eq!((k.bank, k.program, k.note, k.left, k.right, k.voice), (2, 0, 48, 97, 97, 0));
            assert_eq!(w.sound.requests.voice_sounds, [1281]);
            let v = w.sound.voices.voices[0];
            assert_eq!((v.playing, v.note, v.bank, v.owner), (1, 48, 2, Owner::Direct));
            // A menu sound at a quarter loudness (`play(sound, 0, 64)`): 97 - 97 x 64 / 255 = 73; to the left by
            // half: the right side 97 - 48.
            requests::play(&mut w, s, 1281, 0, 64);
            assert_eq!((w.sound.requests.key_on.left, w.sound.requests.key_on.right), (73, 73));
            requests::play(&mut w, s, 1281, -64, 0);
            assert_eq!((w.sound.requests.key_on.left, w.sound.requests.key_on.right), (97, 49));
            // Stopped (task 0x701: the sound 0x701 - 0x200): its voices released.
            request(&mut w, s, 0x701);
            assert!(w.sound.voices.voices.iter().all(|v| v.playing == 0));
            // The first sound number is none; a sound past the table plays nothing.
            assert_eq!(sfx::play_sound(&mut w, s, 1280, 0, 0), -1);
            assert_eq!(sfx::play_sound(&mut w, s, 1500, 0, 0), -1);
            // No cap on the voices: with 300 still sounding, a sound plays on voice 300 and is kept as its sound.
            w.sound.voices.voices = vec![Default::default(); 300];
            w.sound.voices.voices.iter_mut().for_each(|v| v.sounding = true);
            assert_eq!(sfx::play_sound(&mut w, s, 1281, 0, 0), 300);
            assert_eq!((w.sound.requests.key_on.voice, w.sound.requests.voice_sounds[300]), (300, 1281));

            // The queue: a task queued again moves to the end, the first (being worked on) stays; of two equal in a
            // row the second stays; stopping the voice line drops a start of one waiting.
            let mut q = World::new(data());
            for t in [7, 8, 7, 8] {
                queue_task(&mut q, t);
            }
            assert_eq!(q.sound.requests.tasks, [7, 7, 8]);
            q.sound.requests.tasks = vec![5, 9, 9];
            queue_task(&mut q, 9);
            assert_eq!(q.sound.requests.tasks, [5, 9, 9]);
            q.sound.requests.tasks = vec![5, 1, 1];
            q.sound.requests.voice_line_pending = 1;
            queue_task(&mut q, 2);
            assert_eq!((q.sound.requests.tasks.as_slice(), q.sound.requests.voice_line_pending), (&[5, 1, 2][..], 0));

            // Stop the music (18): 4 a frame from 40, stopped on the 10th frame, its layer setup 0xFFFF meanwhile;
            // idle from the frame after (the task the frame's update saw is the one it finished).
            request(&mut w, s, 18);
            assert_eq!((w.sound.requests.song_layers, w.sound.requests.tasks.as_slice()), (0xFFFF, &[STOP_MUSIC][..]));
            assert!(!idle(&w));
            assert_eq!(frames_until_idle(&mut w, s), 11);
            let r = &w.sound.requests;
            assert_eq!((r.music_now, r.music_volume, r.song_layers), (0, 0, 0));

            // Everything (20, the warm boot's): the music's stop, then the voice line's: faded from 84 by 24 a frame
            // (4 frames), muted, cleaned up (the music's volume back to 40, a step a frame from then), idle the frame
            // after.
            reset(&mut w, s);
            request(&mut w, s, 20);
            assert_eq!(w.sound.requests.tasks, [STOP_MUSIC, STOP_VOICE_LINE]);
            assert_eq!(w.sound.requests.voice_line_stopped, 1);
            assert_eq!(frames_until_idle(&mut w, s), 17);
            assert_eq!((w.sound.requests.music_volume, w.sound.requests.music_now), (40, 2));

            // Fade the music out slowly (22): 1 a frame from 40, stopped on the 40th.
            reset(&mut w, s);
            request(&mut w, s, 22);
            let mut frames = 0;
            while w.sound.requests.music_fade != 0 {
                run_tasks(&mut w, s);
                frames += 1;
                assert!(frames <= 40);
            }
            assert_eq!((frames, w.sound.requests.music_now, w.sound.requests.song_layers), (40, 0, 0));

            // Mute the game (3): 8 a frame from 127, then back (4) by 4 a frame.
            request(&mut w, s, 3);
            for _ in 0..15 {
                run_tasks(&mut w, s);
            }
            assert_eq!(w.sound.requests.game_volume, 7);
            run_tasks(&mut w, s);
            assert_eq!(w.sound.requests.game_volume, 0);
            request(&mut w, s, 4);
            run_tasks(&mut w, s);
            assert_eq!(w.sound.requests.game_volume, 4);

            // A song (35): the music stopped, the song's instruments' bank (35 + 173) asked first, then the song.
            reset(&mut w, s);
            assert!(w.sound.requests.made.is_empty(), "nothing kept while the line does not record");
            w.sound.requests.recording = true;
            requests::start_song(&mut w, s, 5);
            let r = &w.sound.requests;
            assert_eq!((r.song, r.made.as_slice(), r.tasks.as_slice()), (5, &[35, 208][..], &[STOP_MUSIC, 208, 35][..]));
            assert_eq!((r.song_loaded, r.loading, r.song_layers), (35, 1, 0xFFFF));
            assert!(!requests::is_new_song(&w, 5) && requests::is_new_song(&w, 6) && !requests::is_new_song(&w, 1));
            // Asked again while loaded: nothing more queued.
            request(&mut w, s, 35);
            assert_eq!(w.sound.requests.tasks, [STOP_MUSIC, 208, 35]);

            // The song's layers (0x301): queued once, set up as a task (the music at 40), the setup's layer volumes
            // read from its channels.
            reset(&mut w, s);
            request(&mut w, s, 0x301);
            request(&mut w, s, 0x301);
            assert_eq!(w.sound.requests.tasks, [SET_UP_LAYERS]);
            run_tasks(&mut w, s);
            let r = &w.sound.requests;
            assert_eq!((r.song_layers, r.song_layers_asked, r.music_now, r.tasks.len()), (0x301, 0, 40, 0));
            request(&mut w, s, 0x301);
            assert!(w.sound.requests.tasks.is_empty());
            requests::set_layer(&mut w, s, 2, 100);
            assert_eq!((requests::layer_volume(&w, 2), requests::layer_volume(&w, 0)), (100, 0));
            requests::set_layer(&mut w, s, 0, 127);
            assert_eq!(w.sound.requests.music_volume, 40);
            requests::read_layers(&mut w);
            assert_eq!(w.sound.requests.layer_volumes[2], 100 << 5);
            // The options' volumes: the music's applied to the playing song at once.
            requests::set_volumes_to(&mut w, s, 127, 64, 100);
            assert_eq!((w.songs.songs.list[0].left_volume, w.sound.requests.option_effects), (20, 100));

            // Every request is kept, in order, for the named-state line.
            assert_eq!(requests::take_made(&mut w), [35, 208, 35, 0x301, 0x301, 0x301]);
            assert!(w.sound.requests.made.is_empty());
        });
    }

    /// The warm boot's stops (19 the voice line, then 20 everything), each waited on until the sound is idle as the
    /// warm boot waits (its tasks run once a frame while busy), then the reset and the title's ambience: never idle
    /// in the first frame (the voice line's stop takes its steps even with none playing).
    #[test]
    fn the_warm_boot_waits_for_the_stops() {
        services_and(Path::new("/nonexistent"), |s| {
            let mut w = World::new(data());
            w.sound.requests.recording = true;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut frames = 0;
            let mut wait = |w: &mut World, s: &mut Services<'_>| {
                while !requests::idle(w) {
                    s.loads.settle();
                    run_tasks(w, s);
                    frames += 1;
                    assert!(std::time::Instant::now() < deadline, "the sound is not idle after 10 s");
                }
            };
            request(&mut w, s, 19);
            assert!(!requests::idle(&w));
            wait(&mut w, s);
            request(&mut w, s, 20);
            wait(&mut w, s);
            requests::reset(&mut w, s);
            requests::load_ambience(&mut w, s, 1);
            wait(&mut w, s);
            assert!(frames > 20, "{frames}");
            assert_eq!(&w.sound.requests.made[..3], [19, 20, 162]);
            assert_eq!(w.sound.requests.ambience, 1);
        });
    }

    /// A bank and a song loaded from their records: a bank of its kind loaded once, an ambience's reverb depth set,
    /// a song opened on its instruments' bank.
    #[test]
    fn banks_and_songs_from_their_records() {
        let dir = std::env::temp_dir().join(format!("sh-sound-requests-{}", std::process::id()));
        let mut bank = BankFile {
            bank: a_bank(),
            samples: vec![SampleRecord { pcm: vec![1, -2, 3], rate: 44_100, looped: true, loop_start: 1 }],
        };
        engine::named::write_record(&dir, "1ST-BASE", &mut bank).unwrap();
        engine::named::write_record(&dir, "1ST-AMB", &mut bank).unwrap();
        let song = Song { time_base: 480, tracks: vec![SongTrack { events: vec![0, 0xFF, 0] }] };
        let mut file = SongFile { song, changes: EnvelopeChanges::default() };
        engine::named::write_record(&dir, "A2", &mut file).unwrap();
        services_and(&dir, |s| {
            let mut w = World::new(data());
            request(&mut w, s, 160);
            assert_eq!((w.sound.requests.tasks.as_slice(), w.sound.requests.loading), (&[160][..], 1));
            frames_until_idle(&mut w, s);
            let b = w.sound.voices.bank(0).expect("the base bank open");
            assert_eq!((b.volume, b.programs[0].tones[0].sample, b.programs[0].tones[0].lowest), (127, 1, 0));
            // Task 162: kind 2 (ambience), loaded; asked again, done in its first frame (idle the frame after).
            request(&mut w, s, 162);
            frames_until_idle(&mut w, s);
            assert!(w.sound.voices.bank(2).is_some());
            assert_eq!(w.sound.requests.bank_loaded, [0, 162, 0]);
            w.sound.voices.banks[2] = None;
            request(&mut w, s, 162);
            assert_eq!(frames_until_idle(&mut w, s), 2);
            assert!(w.sound.voices.bank(2).is_none());
            // Task 170, an ambience bank: the reverb depth from the ambience reverb table.
            request(&mut w, s, 170);
            frames_until_idle(&mut w, s);
            assert_eq!(w.sound.requests.reverb_depth, 40);
            // The title's ambience (1: task 162).
            requests::load_ambience(&mut w, s, 1);
            assert_eq!(w.sound.requests.ambience, 1);
            assert!(!requests::is_new_ambience(&w, 1));
            // Song 35 (its instruments' bank 208 has no record: finished empty): opened as song 0 on bank 3.
            request(&mut w, s, 35);
            frames_until_idle(&mut w, s);
            assert_eq!((w.songs.songs.status(0), w.songs.songs.list[0].bank, w.songs.songs.list[0].time_base), (Status::Stopped, 3, 480));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bank loaded again (an ambience changed back and forth, the base bank at each load, the banks after a warm
    /// boot's reset) opens the samples the mixer kept from its first load: each bank's samples are given to the mixer
    /// once.
    #[test]
    fn a_bank_loaded_again_opens_the_samples_kept() {
        let dir = std::env::temp_dir().join(format!("sh-sound-banks-again-{}", std::process::id()));
        let samples = vec![
            SampleRecord { pcm: vec![1, -2, 3], rate: 44_100, looped: true, loop_start: 1 },
            SampleRecord { pcm: vec![4, 5], rate: 22_050, looped: false, loop_start: 0 },
        ];
        let mut bank = BankFile { bank: a_bank(), samples };
        engine::named::write_record(&dir, "1ST-BASE", &mut bank).unwrap();
        engine::named::write_record(&dir, "1ST-AMB", &mut bank).unwrap();
        let mixer = engine::mixer::Mixer::new(engine::pace::GAME_FRAME);
        services_and(&dir, |s| {
            let mut s = Services { pace: s.pace, loads: s.loads, canvas: s.canvas, textures: s.textures, scene: s.scene, mixer: Some(&mixer), settings: s.settings, saves: s.saves };
            let s = &mut s;
            let mut w = World::new(data());
            request(&mut w, s, 160);
            frames_until_idle(&mut w, s);
            let base = w.sound.voices.bank(0).expect("the base bank open").sounds.clone();
            request(&mut w, s, 162);
            frames_until_idle(&mut w, s);
            let ambience = w.sound.voices.bank(2).expect("the ambience open").sounds.clone();
            assert_eq!((base.len(), ambience.len()), (2, 2));
            for turn in 0..5 {
                // Tasks 170 and 162 load the same record as another bank of kind 2: each load reads it again.
                for task in [170, 162] {
                    request(&mut w, s, task);
                    frames_until_idle(&mut w, s);
                    assert_eq!(w.sound.requests.bank_loaded[1], task as u16);
                    assert_eq!(w.sound.voices.bank(2).expect("open").sounds, ambience, "turn {turn}, task {task}");
                }
                request(&mut w, s, 160);
                frames_until_idle(&mut w, s);
                assert_eq!(w.sound.voices.bank(0).expect("open").sounds, base, "turn {turn}: the base bank");
            }
            reset(&mut w, s);
            request(&mut w, s, 162);
            frames_until_idle(&mut w, s);
            assert_eq!(w.sound.voices.bank(2).expect("open").sounds, ambience, "after a reset");
        });
        // Nothing more was given to the mixer: the next sample it is given follows the two banks' four.
        let next = mixer.samples().add(Pcm { samples: vec![0], rate: 44_100, loop_start: None });
        assert_eq!(next.0, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A voice line through its steps, a frame a pass, worked by hand from the translation (voice.rs:160-175,
    /// :282-321, tasks.rs's clock) less its drive's steps: line 724 (its own volume 40, 90 frames long) asked while the
    /// music is at 40. The stop of the line before fades from 84 by 24 a frame (84, 60, 36, 12), mutes, cleans up (frame
    /// 6); the start sets the music to 24 and works out its length 90 + 32 (frame 7), plays (frame 8); the music steps
    /// down a frame at a time to 24 (frame 21). Past its length (frame 131) its stop is queued: 40, 16, muted, and the
    /// music back to 40 (frame 135), stepping up to it (frame 149).
    #[test]
    fn voice_line_drops_the_music_to_24_and_back_to_40() {
        services_and(Path::new("/nonexistent"), |s| {
            let mut w = World::new(data());
            w.sound.requests.started = true;
            reset(&mut w, s);
            w.clock.uncapped_frames = 1;
            let line = crate::records::streams::VoiceLine { stream: "a-1-0".into(), from: 0, length: 90 };
            w.sound.requests.voice.table = vec![Default::default(); 725];
            w.sound.requests.voice.table[724] = line;
            // The stream given to the mixer already: no load to wait on, so every frame is counted as the game's.
            w.sound.requests.voice.records.push(("a-1-0".into(), engine::mixer::RecordId(0)));
            request(&mut w, s, 0x1000 | 724);
            assert_eq!((w.sound.requests.voice_line, w.sound.requests.voice_line_pending), (724, 1));
            let mut levels = Vec::new();
            let mut music = Vec::new();
            let mut lines = Vec::new();
            for _ in 0..160 {
                run_tasks(&mut w, s);
                levels.push(w.sound.requests.voice_level);
                music.push((w.sound.requests.music_volume, w.sound.requests.music_now));
                lines.push(w.sound.requests.voice_line);
            }
            let frame = |n: usize| n - 1;
            assert_eq!(levels[..6], [84, 60, 36, 12, 0, 0], "the stop of the line before");
            assert_eq!(lines[frame(5)], 724, "muted");
            assert_eq!(lines[frame(6)], 0, "cleaned up");
            assert_eq!(music[frame(6)], (40, 40));
            assert_eq!(levels[frame(7)], 40, "line 724's own volume");
            assert_eq!(music[frame(7)], (24, 39), "the music to reach 24, a step a frame");
            assert_eq!(w.sound.requests.voice_length, 122);
            assert_eq!(lines[frame(7)], 0);
            assert_eq!(lines[frame(8)], 724, "playing from the second frame of its start");
            assert_eq!(music[frame(20)], (24, 26));
            assert_eq!(music[frame(21)], (24, 24));
            assert_eq!(levels[frame(131)], 40, "still playing at frame 131, its stop queued");
            assert_eq!(levels[frame(132)..frame(135)], [40, 16, 0], "its stop: faded by 24, muted");
            assert_eq!(lines[frame(134)], 724, "muted");
            assert_eq!(lines[frame(135)], 0);
            assert_eq!(music[frame(135)], (40, 25), "the music back to 40");
            assert_eq!(music[frame(148)], (40, 38));
            assert_eq!(music[frame(149)], (40, 40));
            assert!(idle(&w));
        });
    }

    /// The frame a voice line starts its sound and its clock, counted in frames from the frame it is asked in (frame 0,
    /// its first pass), the frame it is no longer pending: the stop's six passes, then the start's two, the second held
    /// until the Mac has the line's sound. Its sound in already: on frame 7. Its sound to load: on the first pass that
    /// finds it in.
    #[test]
    fn a_voice_line_starts_once_its_sound_is_in() {
        assert_eq!(start_frame(), 7, "its sound in");
        fn start_frame() -> usize {
            services_and(Path::new("/nonexistent"), |s| {
                let mut w = World::new(data());
                w.sound.requests.started = true;
                reset(&mut w, s);
                w.clock.uncapped_frames = 1;
                let line = crate::records::streams::VoiceLine { stream: "a-1-0".into(), from: 0, length: 90 };
                w.sound.requests.voice.table = vec![Default::default(); 725];
                w.sound.requests.voice.table[724] = line;
                w.sound.requests.voice.records.push(("a-1-0".into(), engine::mixer::RecordId(0)));
                request(&mut w, s, 0x1000 | 724);
                let asked_at = w.sound.requests.voice_started;
                for frame in 0..120 {
                    if frame > 0 {
                        w.files.new_frame();
                    }
                    run_tasks(&mut w, s);
                    // Its start's last step: the line playing, no longer pending, its clock from this frame, its task done.
                    let r = &w.sound.requests;
                    if r.voice_started != asked_at {
                        assert_eq!(r.voice_line_pending, 0, "no longer pending as it starts");
                        assert_eq!(r.voice_started, r.frames, "its clock from the frame it starts (this pass's count)");
                        assert_eq!((r.voice_line, r.voice_played, r.voice_line_stopped), (724, 0, 0));
                        assert!(r.tasks.is_empty(), "its start task done");
                        return frame;
                    }
                    assert_eq!(r.voice_line_pending, 1, "pending until it starts (frame {frame})");
                }
                panic!("the line did not start in 120 frames");
            })
        }
    }

    /// With Original's pacing (finding S13, Dec 12): a line sought ahead takes the sound it asked for (for the Mac's
    /// mixer) before its seek is done, as Clear's seek does, so no ask is left untaken in the loads, seek after seek (the
    /// phone in map1_s02 seeks every pass).
    #[test]
    fn an_original_seek_takes_the_sound_it_asked_for() {
        services_and(Path::new("/nonexistent"), |s| {
            let mut w = World::new(data());
            w.sound.requests.started = true;
            reset(&mut w, s);
            w.clock.uncapped_frames = 1;
            w.sound_original = true;
            w.sound.streams = Some(Arc::new(drive::StreamSet { dir: "/nonexistent".into(), lines: vec![0; 725], files: Default::default() }));
            assert!(drive::pacing(&w));
            let line = crate::records::streams::VoiceLine { stream: "a-1-0".into(), from: 0, length: 90 };
            w.sound.requests.voice.table = vec![Default::default(); 725];
            w.sound.requests.voice.table[724] = line;
            for seek in 0..3 {
                seek_voice_line(&mut w, 724);
                frames_until_idle(&mut w, s);
                assert_eq!(w.sound.requests.voice_line_pending, 0, "seek {seek}: done");
                assert_eq!(w.sound.requests.voice.load, None, "seek {seek}: its ask taken");
            }
        });
    }

    /// The lines with their own volume: 84 at the effects' level for 53 and the like, 50 for 723 and 725, 40 for 724,
    /// else 84.
    #[test]
    fn voice_line_volumes() {
        let mut w = World::new(data());
        w.sound.requests.option_effects = 64;
        assert_eq!(line_volume(&w, 53), 42);
        assert_eq!(line_volume(&w, 606), 42);
        assert_eq!((line_volume(&w, 723), line_volume(&w, 725), line_volume(&w, 724)), (50, 50, 40));
        assert_eq!(line_volume(&w, 15), 84);
    }

}
