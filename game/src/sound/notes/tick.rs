// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The song player's tick as a rate in time units (U8b): each frame the ticks that fall in it run, each at its own
//! place inside the frame, so the commands it sends start at that sample. At each tick every song's events due are
//! read and played; every 11th tick the slower updates run (modulation, portamento, vibrato, tremolo, random pitch,
//! each voice's pitch and volume sent again, a reverb fading in) and the voices whose envelopes ended are keyed
//! off. The game's reverb choice (its type and depth).

use engine::Services;
use engine::mixer::{RATE, ReverbSettings};
use engine::pace::GAME_FRAME;

use super::voices::{self, Command, Owner, Swing};
use super::{controls, notes, pitch, volume};
use crate::World;

/// The song player's tick: 7,329 / 96 of an output sample (577.65 ticks a second), as the original plays its songs. Its
/// song timer asks for a tick every 7,328 counts at 96 counts an output sample, and the count back to zero after the 7,328th takes one count more, so 7,329 counts pass between two
/// ticks (Version 1 the same: reference/v1/engine/src/clock/rules.rs, its timer's tick, a period of the target + 1).
/// The song timer runs on its own clock, never the frame's: a game frame (the engine's, `GAME_FRAME`, 59.8173 a
/// second) holds 9.657 ticks, as Version 1's field does (its timer at the same rate against 263 lines a field).
const TICK_PARTS: u64 = 7_329;
/// The places inside a frame are counted in 96ths of an output sample, so a tick's length is whole...
const PARTS: u64 = 96;
/// ... and each of those in billionths, so a game frame's length (whole nanoseconds) is whole too.
const BILLION: u64 = 1_000_000_000;
/// The slower updates come every 11th tick.
const SLOWER_EVERY: i32 = 11;

/// A tick's length and a game frame's, in billionths of a 96th of an output sample.
fn tick_length() -> u64 {
    TICK_PARTS * BILLION
}

fn frame_length() -> u64 {
    GAME_FRAME.as_nanos() as u64 * RATE as u64 * PARTS
}

/// One frame of the song player: each tick that falls in it, at its place.
pub(super) fn run_ticks(w: &mut World, services: &mut Services<'_>) {
    let (tick, frame) = (tick_length(), frame_length());
    while w.sound.voices.next_tick < frame {
        w.sound.voices.at = (w.sound.voices.next_tick / (PARTS * BILLION)) as u32;
        one_tick(w, services);
        w.sound.voices.next_tick += tick;
    }
    w.sound.voices.next_tick -= frame;
    w.sound.voices.at = 0;
}

/// One tick: every song's events due read and played in their order, and every 11th tick the slower updates and the
/// key offs of the voices whose envelopes ended.
pub(super) fn one_tick(w: &mut World, services: &mut Services<'_>) {
    for song in 0..w.songs.songs.list.len() {
        crate::sound::song::read_tick(w, song);
        play_events(w, services);
    }
    let v = &mut w.sound.voices;
    if v.ticks >= SLOWER_EVERY {
        update(w, services);
        auto_key_off(w, services);
        w.sound.voices.ticks = 0;
    }
    w.sound.voices.ticks = w.sound.voices.ticks.wrapping_add(1);
}

/// The events read, played in order.
fn play_events(w: &mut World, services: &mut Services<'_>) {
    for e in w.songs.songs.take_events() {
        let owner = Owner::Song { song: e.channel.song, number: e.channel.number };
        if let Some((note, velocity)) = e.note_on() {
            notes::key_on(w, services, e.channel.song, e.channel.number, note, velocity);
        } else if let Some(note) = e.note_off() {
            notes::key_off(w, services, e.channel.song, e.channel.number, note);
        } else if let Some((control, value)) = e.control() {
            controls::control_on(w, services, owner, control, value);
        } else if let Some(value) = e.bend() {
            controls::bend(&mut w.sound.voices, owner, value);
        } else if let Some(program) = e.program() {
            controls::set_program(&mut w.sound.voices, owner, program);
        }
    }
}

fn playing(w: &World, song: usize) -> bool {
    w.songs.songs.status(song as i32) == crate::sound::song::Status::Playing
}

/// The slower updates.
fn update(w: &mut World, services: &mut Services<'_>) {
    for song in 0..w.songs.songs.list.len() {
        if playing(w, song) {
            for number in 0..16 {
                modulation(w, Owner::Song { song, number });
                portamento(w, Owner::Song { song, number });
            }
        }
    }
    for vo in 0..w.sound.voices.voices.len() {
        let Some(song) = w.sound.voices.voices[vo].owner.song() else { continue };
        if !playing(w, song) {
            continue;
        }
        let voice = &mut w.sound.voices.voices[vo];
        if voice.vibrato.depth != 0 {
            voice.vibrato.step(10);
        }
        tremolo(w, services, vo);
        random_pitch(w, vo);
        pitch::update(w, services, vo, false);
        let voice = w.sound.voices.voices[vo];
        if w.songs.songs.list[song].volume_changed {
            volume::set(w, services, vo, voice.left as i32, voice.right as i32);
        }
    }
    for song in 0..w.songs.songs.list.len() {
        if playing(w, song) {
            fade_in_reverb(w, services, song);
            w.songs.songs.list[song].volume_changed = false;
        }
    }
}

impl Swing {
    /// One tick of the swing (on): it waits out its wait, else its depth rises and its phase moves, and `out` is the
    /// depth times the triangle of the phase (0 at 0, 254 at ±127), over `1 << shift`, rounded toward zero.
    fn step(&mut self, shift: u32) {
        if self.wait_count != self.wait {
            self.wait_count = self.wait_count.wrapping_add(1);
            return;
        }
        if self.rise_count >= self.rise {
            self.depth_now = self.depth;
        } else {
            if self.rise_count != 0 {
                self.depth_now = self.depth_now.wrapping_add(self.rise_step);
            } else {
                self.depth_now = self.rise_step;
            }
            self.rise_count = self.rise_count.wrapping_add(1);
        }
        self.phase = self.phase.wrapping_add(self.speed as i8);
        self.flag2 = 0;
        let phase = self.phase;
        // Twice the phase as a byte, made positive (-128 stays): the triangle.
        let triangle = (phase as i32 * 2) as i8;
        let swing = self.depth_now as i32 * triangle.wrapping_abs() as i32;
        let swing = if phase < 0 { -swing.abs() } else { swing.abs() };
        self.out = (swing / (1 << shift)) as i16;
    }
}

/// One tick of voice `vo`'s tremolo (an offset to its volumes), sent when it changed (without the song's volumes),
/// each side kept in 0-0x3FFF.
fn tremolo(w: &mut World, services: &mut Services<'_>, vo: usize) {
    let v = &mut w.sound.voices;
    let voice = &mut v.voices[vo];
    if voice.tremolo.depth == 0 {
        return;
    }
    voice.tremolo.step(8);
    let out = voice.tremolo.out;
    if voice.tremolo_sent == out {
        return;
    }
    voice.tremolo_sent = out;
    let with = |volume: u16| (volume as i32 + out as i32).clamp(0, 0x3FFF);
    let command = Command::Volume { voice: vo, left: with(voice.left), right: with(voice.right) };
    voices::send(v, services, command, None, None);
}

/// One tick of voice `vo`'s random pitch: its count goes up by its speed, and past 127 (or at speed 127 every tick)
/// the offset is the next random value times its depth, over 4.
fn random_pitch(w: &mut World, vo: usize) {
    let voice = &mut w.sound.voices.voices[vo];
    let speed = voice.random_speed;
    if speed == 0 {
        return;
    }
    voice.random_count = voice.random_count.wrapping_add(speed);
    if voice.random_count < 127 && voice.random_speed != 127 {
        return;
    }
    voice.random_count &= 0x7F;
    let random = w.data.random_pitches.get(voice.random_index as usize).copied().unwrap_or(0);
    voice.random_index = voice.random_index.wrapping_add(1);
    voice.random_offset = if random != 0 { (random as i32 * voice.random_depth as i32 / 4) as u16 } else { 0 };
}

/// One tick of channel `owner`'s modulation: its offset swings by its step between its limits either way (0 when
/// the modulation is off).
fn modulation(w: &mut World, owner: Owner) {
    let c = w.sound.voices.channel(owner);
    if c.modulation == 0 {
        c.modulation_depth = 0;
        return;
    }
    let (step, limit, depth) = (c.modulation_step, c.modulation_limit, c.modulation_depth);
    if c.modulation_rising {
        if (depth as i32 + step as i32) < limit as i32 {
            c.modulation_depth = depth.wrapping_add(step);
        } else {
            c.modulation_rising = false;
            c.modulation_depth = limit;
        }
    } else if depth as i32 - step as i32 > -(limit as i32) {
        c.modulation_depth = depth.wrapping_sub(step);
    } else {
        c.modulation_rising = true;
        c.modulation_depth = limit.wrapping_neg();
    }
}

/// One tick of channel `owner`'s portamento: its offset moves by its step up or down to its limit.
fn portamento(w: &mut World, owner: Owner) {
    let c = w.sound.voices.channel(owner);
    if c.portamento == 0 {
        return;
    }
    let (depth, step, limit) = (c.portamento_depth, c.portamento_step, c.portamento_limit);
    c.portamento_depth = if c.portamento_rising {
        if (depth as i32 + step as i32) < limit as i32 { depth.wrapping_add(step) } else { limit as i16 }
    } else if (step as i32 - depth as i32) < limit as i32 {
        depth.wrapping_sub(step)
    } else {
        (limit as i16).wrapping_neg()
    };
}

/// Our reverb settings for the game's reverb type `kind` (the converted table's).
fn settings(w: &World, kind: i32) -> ReverbSettings {
    w.data.reverb_settings.iter().find(|(k, _)| *k == kind).map(|(_, s)| s.clone()).unwrap_or_default()
}

/// One tick of song `song`'s reverb fading in: the depth on both sides 512 more each tick until it reaches the
/// song's reverb depth. The full depth is never sent (the game returns there).
fn fade_in_reverb(w: &mut World, services: &mut Services<'_>, song: usize) {
    let s = &mut w.songs.songs.list[song];
    let fade = s.reverb_fade;
    if fade == 0 {
        return;
    }
    if fade & 1 != 0 {
        if ((fade as i32) << 8) < s.reverb_depth as i32 {
            let depth = ((fade as i32) << 8) as i16 as i32;
            w.sound.voices.reverb_left = depth;
            w.sound.voices.reverb_right = depth;
        } else {
            s.reverb_fade = 0;
            return;
        }
        let kind = w.sound.voices.reverb_type;
        voices::send_reverb(&w.sound.voices, services, settings(w, kind));
    }
    let s = &mut w.songs.songs.list[song];
    s.reverb_fade = s.reverb_fade.wrapping_add(2);
}

/// Sets the reverb's type, the game's choice; our settings for it.
pub fn set_reverb_type(w: &mut World, services: &mut Services<'_>, kind: i32) {
    w.sound.voices.reverb_type = kind;
    voices::send_reverb(&w.sound.voices, services, settings(w, kind));
}

/// Sets the reverb's depth, 0-127 a side.
pub fn set_reverb_depth(w: &mut World, services: &mut Services<'_>, left: i16, right: i16) {
    w.sound.voices.reverb_left = ((left as i32) << 8) as i16 as i32;
    w.sound.voices.reverb_right = ((right as i32) << 8) as i16 as i32;
    let kind = w.sound.voices.reverb_type;
    voices::send_reverb(&w.sound.voices, services, settings(w, kind));
}

/// Sets whether voices whose envelopes ended are keyed off (0) or not.
pub fn set_auto_key_off(w: &mut World, mode: i16) {
    w.sound.voices.key_off_mode = mode;
}

/// Keys off the voices whose envelopes ended (keyed on, but silent; a sample played out too): at the third check that
/// finds one so (each check counts in its `playing`), it is keyed off and freed, and the sound effects forget it
/// (Version 1's audio/seq/driver.rs:229-251): a change meant for a sound that has ended finds no voice.
fn auto_key_off(w: &mut World, services: &mut Services<'_>) {
    if w.sound.voices.exact.is_some() {
        return super::exact_notes::auto_key_off(w);
    }
    let v = &mut w.sound.voices;
    if v.key_off_mode != 0 {
        return;
    }
    for vo in 0..v.voices.len() {
        if v.voices[vo].playing == 0 || !voices::envelope_ended(v, services, vo) {
            continue;
        }
        if v.voices[vo].playing >= 2 {
            notes::release(v, services, vo);
            v.voices[vo].playing = 0;
            w.sound.requests.forget_voice(vo);
        } else {
            v.voices[vo].playing += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::voices::{Bank, Channel, Command, Program, Tone, Voice};
    use super::*;
    use crate::data::{GameData, Song, SongTrack};
    use crate::sound::song::Songs;

    /// The player's game data file `SILENT` (`SH_FILES`, else `rom/` in a folder above this crate; read in place).
    fn data_file() -> Vec<u8> {
        let path = std::env::var_os("SH_FILES").map(std::path::PathBuf::from).or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("rom")).find(|p| p.join("SILENT").exists())
        });
        let path = path.expect("the player's extracted files: set SH_FILES or keep them in a rom/ folder above the project");
        std::fs::read(path.join("SILENT")).expect("the game's data file reads")
    }

    fn u16_at(d: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([d[at], d[at + 1]])
    }

    fn u32_at(d: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    }

    /// A bank file's programs and tones as the bank record holds them (its header, a fact of the file: the programs
    /// at 32, 16 bytes each; the tone blocks at 2080, 512 bytes each, one for each program with tones in order).
    fn bank(d: &[u8]) -> Bank {
        let blocks = u16_at(d, 18) as usize;
        let mut programs = Vec::new();
        let mut block = 0;
        for p in 0..128 {
            let at = 32 + p * 16;
            let count = d[at] as usize;
            let mut program = Program { volume: d[at + 1], pan: d[at + 4], tones: Vec::new() };
            if count > 0 && block < blocks {
                for t in 0..count.min(16) {
                    let a = 2080 + block * 512 + t * 32;
                    program.tones.push(Tone {
                        mode: d[a + 1],
                        volume: d[a + 2],
                        pan: d[a + 3],
                        centre: d[a + 4],
                        fine: d[a + 5],
                        lowest: d[a + 6],
                        highest: d[a + 7],
                        bend_down: d[a + 12],
                        bend_up: d[a + 13],
                        sample: u16_at(d, a + 22),
                        ..Tone::default()
                    });
                }
                block += 1;
            }
            programs.push(program);
        }
        while programs.last().is_some_and(|p| p.tones.is_empty()) {
            programs.pop();
        }
        Bank { volume: d[24], pan: d[25], programs, sounds: Vec::new() }
    }

    /// Each song on the disc with the bank that follows it there (the one it plays).
    fn songs_and_banks() -> Vec<(Song, Bank)> {
        let d = data_file();
        let mut out = Vec::new();
        let mut song: Option<Song> = None;
        for at in (0..d.len().saturating_sub(16)).step_by(2048) {
            let tag = &d[at..at + 4];
            if tag == b"KDT1" || tag == b"KDT " {
                let count = u32_at(&d, at + 12) as usize;
                let mut from = if tag == b"KDT1" { at + 16 + count * 2 } else { at + 80 };
                let mut tracks = Vec::new();
                for t in 0..count {
                    let len = u16_at(&d, at + 16 + t * 2) as usize;
                    tracks.push(SongTrack { events: d[from..from + len].to_vec() });
                    from += len;
                }
                song = Some(Song { time_base: u32_at(&d, at + 8), tracks });
            } else if tag == b"pBAV" {
                if let Some(s) = song.take() {
                    out.push((s, bank(&d[at..])));
                }
            }
        }
        out
    }

    /// A pitch table (each 1/128 note of an octave over 4096) and random offsets, for both sides alike.
    fn data() -> Arc<GameData> {
        let pitches = (0..1536).map(|i| (4096.0 * 2f64.powf(i as f64 / 1536.0)) as u16).collect();
        let random_pitches = (0..512).map(|i: i32| ((i * 37 + 11) % 256 - 128) as i8).collect();
        Arc::new(GameData { pitches, random_pitches, ..GameData::default() })
    }

    /// The translation's notes (audio/seq/controls.rs, notes.rs, pitch.rs, volume.rs, tick.rs), on its channel
    /// numbers (`song * 16 + channel`) and a table of voices, a voice keyed off silent at once, as the headless run's
    /// are; fed the same song reader's events.
    struct Translation {
        ch: Vec<Channel>,
        vo: Vec<Voice>,
        on: Vec<bool>,
        bank: Bank,
        data: Arc<GameData>,
        log: Vec<Command>,
        ticks: i32,
    }

    impl Translation {
        fn new(bank: Bank, data: Arc<GameData>) -> Translation {
            Translation { ch: vec![Channel::default(); 32], vo: Vec::new(), on: Vec::new(), bank, data, log: Vec::new(), ticks: 0 }
        }
        fn chan(o: Owner) -> usize {
            match o {
                Owner::Song { song, number } => song * 16 + number as usize,
                Owner::Direct => 99,
            }
        }
        fn first_voice(&self, f: impl Fn(usize) -> bool) -> Option<usize> {
            (0..self.vo.len()).find(|&v| f(v))
        }
        fn free_voice(&mut self) -> usize {
            if let Some(v) = self.first_voice(|v| !self.on[v]) {
                return v;
            }
            self.vo.push(Voice::default());
            self.on.push(false);
            self.vo.len() - 1
        }
        fn cut(&mut self, v: usize) {
            if self.on[v] {
                self.log.push(Command::Cut { voice: v });
            }
            self.on[v] = false;
        }
        fn key_off_voice(&mut self, v: usize) {
            self.log.push(Command::KeyOff { voice: v });
            self.on[v] = false;
        }
        fn note_pitch(&self, note: i16, cent: i16, center: i16, fine: i16) -> u16 {
            let p = &self.data.pitches;
            let cents = cent.wrapping_add(fine) as i32;
            let notes = cents / 128;
            let cent = cents - notes * 128;
            let above = note.wrapping_add(notes as i16).wrapping_sub(center) as i32;
            if above >= 0 {
                (p[(above % 12 * 128 + cent) as usize] as i32).wrapping_shl((above / 12) as u32) as u16
            } else {
                let below = (above as i16).wrapping_neg() as i32;
                (p[((12 - below % 12) % 12 * 128 + cent) as usize] as i32).wrapping_shr(((below + 11) / 12) as u32) as u16
            }
        }
        fn bend(v: &Voice, bend: u32) -> i32 {
            let o = if bend < 64 {
                if v.bend_down == 0 {
                    return 0;
                }
                (v.bend_down as u32 * 2).wrapping_mul(64 - bend).wrapping_neg()
            } else if bend == 64 {
                return 0;
            } else {
                if v.bend_up == 0 {
                    return 0;
                }
                (v.bend_up as u32 * 2).wrapping_mul(bend - 63)
            };
            o as i16 as i32
        }
        fn pitch_update(&mut self, vo: usize, force: bool) {
            let v = self.vo[vo];
            let c = self.ch[Self::chan(v.owner)];
            if v.vibrato.depth != 0 || c.modulation != 0 || c.portamento != 0 || v.random_speed != 0 || c.bend as u16 != v.bend_used || force {
                self.vo[vo].bend_used = c.bend as u16;
                let p = (v.random_offset as i32)
                    .wrapping_add(v.vibrato.out as u16 as i32)
                    .wrapping_add(c.modulation_depth as u16 as i32)
                    .wrapping_add(c.portamento_depth as u16 as i32)
                    .wrapping_add((v.base_note as i32) << 7)
                    .wrapping_add(Self::bend(&v, c.bend as u32)) as i16;
                let pitch = self.note_pitch(p >> 7, p & 0x7F, v.centre as i16, v.fine as i16);
                self.log.push(Command::Pitch { voice: vo, pitch });
            }
            if self.vo[vo].vibrato.depth != 0 && !self.on[vo] {
                self.vo[vo].vibrato.depth = 0;
                self.vo[vo].vibrato.out = 0;
            }
        }
        fn compute(&mut self, vo: usize, ch: usize, s: &Songs) {
            let v = self.vo[vo];
            let c = self.ch[ch];
            let song = &s.list[v.owner.song().unwrap()];
            let b = if song.bank == 0 { (self.bank.volume as i32, self.bank.pan as i32) } else { (0, 0) };
            let mut pan = b.1 + v.program_pan as i32 + v.tone_pan as i32 + c.pan as i32 - 192;
            if c.key_pan != 0 {
                pan += ((v.note as i32).wrapping_mul(c.key_pan as i32) >> 6) - c.key_pan as i32;
            }
            let pan = pan.clamp(0, 127);
            let level = b.0 * song.master_volume as i32 * c.expression as i32 * c.volume as i32 >> 14;
            let level = level * v.program_volume as i32 * v.tone_volume as i32 >> 14;
            let (l, r) = match pan {
                64 => (level, level),
                65.. => ((64 - (pan & 0x3F)) * (level * 2) >> 7, level),
                _ => (level, pan * (level * 2) >> 7),
            };
            let vel = (v.velocity & 0x7F) as i32;
            let x = &mut self.vo[vo];
            x.pan = pan as u16;
            x.left = (l * vel >> 7) as u16;
            x.right = (r * vel >> 7) as u16;
            if c.volume_mode >= 64 {
                x.left = ((x.left as i32 * x.left as i32) >> 14) as u16;
                x.right = ((x.right as i32 * x.right as i32) >> 14) as u16;
            }
        }
        fn set(&mut self, vo: usize, l: i32, r: i32, s: &Songs) {
            let v = self.vo[vo];
            let (mut a, mut b) = (0, 0);
            if l | r != 0 {
                let song = &s.list[v.owner.song().unwrap()];
                a = (l * song.left_volume as i32 >> 7) as i16 as i32;
                b = (r * song.right_volume as i32 >> 7) as i16 as i32;
                if self.ch[Self::chan(v.owner)].wide != 0 {
                    b = (b as i16).wrapping_neg() as i32;
                }
            }
            self.log.push(Command::Volume { voice: vo, left: a, right: b });
        }
        fn key_on(&mut self, o: Owner, note: u8, velocity: u8, s: &Songs) {
            let ch = Self::chan(o);
            let song = &s.list[o.song().unwrap()];
            let c = self.ch[ch];
            let bank_no = if c.bank > 16 { song.bank } else { c.bank as i32 };
            if bank_no != 0 || c.program as usize >= self.bank.programs.len() {
                return;
            }
            let program = self.bank.programs[c.program as usize].clone();
            for (i, tone) in program.tones.iter().enumerate() {
                if tone.sample == 0 || note < tone.lowest || tone.highest < note {
                    continue;
                }
                let mut gliding = false;
                let mut vo = None;
                if self.ch[ch].mono != 0 {
                    match self.first_voice(|v| self.vo[v].owner == o) {
                        Some(v) => {
                            vo = Some(v);
                            if self.vo[v].playing == 0 {
                                self.cut(v);
                            } else {
                                gliding = true;
                            }
                        }
                        None => vo = Some(self.free_voice()),
                    }
                }
                // start_portamento
                let cc = &mut self.ch[ch];
                let mut from = note as u16;
                cc.portamento_depth = 0;
                if cc.portamento != 0 {
                    from = (cc.last_note & 0x7F) as u16;
                    let last = cc.last_note;
                    if last < note {
                        cc.portamento_rising = true;
                        cc.portamento_limit = ((note as i32 - last as i32) << 7) as u16;
                        cc.portamento_step = (cc.portamento_limit as i32 * 4 / cc.portamento as i32) as i16;
                    } else if last == note {
                        cc.portamento_step = 0;
                        from = note as u16;
                    } else {
                        cc.portamento_rising = false;
                        cc.portamento_limit = ((last as i32 - note as i32) << 7) as u16;
                        cc.portamento_step = (cc.portamento_limit as i32 * 4 / cc.portamento as i32) as i16;
                    }
                }
                let v = vo.unwrap_or_else(|| self.free_voice());
                if self.ch[ch].mono == 0 {
                    self.cut(v);
                }
                self.ch[ch].last_note = note;
                self.ch[ch].velocity = velocity;
                self.ch[ch].modulation_depth = 0;
                let c = self.ch[ch];
                let x = &mut self.vo[v];
                *x = Voice {
                    owner: o,
                    centre: tone.centre,
                    fine: tone.fine,
                    bend_down: tone.bend_down,
                    bend_up: tone.bend_up,
                    program: c.program,
                    tone: i as u16,
                    note: from & 0x7F,
                    base_note: from & 0x7F,
                    playing: 1,
                    program_volume: program.volume,
                    program_pan: program.pan,
                    tone_volume: tone.volume,
                    tone_pan: tone.pan,
                    velocity,
                    random_index: x.random_index,
                    tremolo_sent: x.tremolo_sent,
                    ..Voice::default()
                };
                if c.vibrato.depth != 0 {
                    x.vibrato = Swing { depth_now: 0, out: 0, flag2: x.vibrato.flag2, ..c.vibrato };
                    x.vibrato.phase = 0;
                    x.vibrato.wait_count = 0;
                    x.vibrato.rise_count = 0;
                }
                if c.tremolo.depth != 0 {
                    x.tremolo = Swing { depth_now: 0, out: 0, flag2: x.tremolo.flag2, ..c.tremolo };
                    x.tremolo.phase = 0;
                    x.tremolo.wait_count = 0;
                    x.tremolo.rise_count = 0;
                }
                if c.random_speed != 0 {
                    x.random_offset = c.random_offset;
                    x.random_speed = c.random_speed;
                    x.random_count = c.random_count;
                    x.random_depth = c.random_depth;
                }
                self.compute(v, ch, s);
                let x = self.vo[v];
                let l = (x.left as i32 * song.left_volume as i32 >> 7) as i16 as i32;
                let mut r = (x.right as i32 * song.right_volume as i32 >> 7) as i16 as i32;
                if c.wide != 0 {
                    r = (r as i16).wrapping_neg() as i32;
                }
                self.vo[v].pedal = c.pedal;
                self.vo[v].note = (note & 0x7F) as u16;
                self.vo[v].bend_at_key_on = c.bend as u16;
                self.vo[v].bend_used = 0xFFFF;
                let x = self.vo[v];
                let pitch = if c.bend_mode < 64 {
                    let p = (x.vibrato.out as i32 + c.modulation_depth as i32 + c.portamento_depth as i32 + ((x.base_note as i32) << 7)
                        + Self::bend(&x, c.bend as u32)) as i16;
                    self.note_pitch(p >> 7, p & 0x7F, tone.centre as i16, tone.fine as i16)
                } else {
                    self.ch[ch].bend = 64;
                    self.note_pitch(from as i16, 0, tone.centre as i16, tone.fine as i16)
                };
                let reverb = match self.ch[ch].reverb {
                    0 => tone.mode & 4 != 0,
                    1 => false,
                    _ => true,
                };
                if !gliding && (l | r) != 0 {
                    self.log.push(Command::Play { voice: v, pitch, left: l, right: r, reverb });
                    self.on[v] = true;
                } else {
                    self.log.push(Command::Reverb { voice: v, on: reverb });
                }
            }
        }
        fn key_off(&mut self, o: Owner, note: u8) {
            for v in 0..self.vo.len() {
                let x = self.vo[v];
                if x.owner == o && note as u16 == x.note {
                    if !x.pedal {
                        self.key_off_voice(v);
                        self.vo[v].playing = 0;
                    } else {
                        self.vo[v].velocity |= 0x80;
                    }
                }
            }
        }
        fn control(&mut self, o: Owner, control: u8, value: u8, s: &Songs) {
            let ch = Self::chan(o);
            let mut changed = false;
            let send_pitches = |t: &mut Translation| {
                for v in 0..t.vo.len() {
                    if t.vo[v].owner == o {
                        t.pitch_update(v, true);
                    }
                }
            };
            match control {
                0 => self.ch[ch].bank = value,
                1 => {
                    let c = &mut self.ch[ch];
                    c.modulation = value;
                    let first = c.modulation_mode < 64;
                    if first { c.modulation_limit = (value as i16) << 1 } else { c.modulation_speed = value as u16 }
                    let (sp, li) = (c.modulation_speed as i32, c.modulation_limit as i32);
                    if sp != 0 && li != 0 {
                        c.modulation_step = (if first { li * 4 / sp } else { li / sp * 2 }) as i16;
                    } else {
                        c.modulation_depth = 0;
                        send_pitches(self);
                    }
                    if value == 0 || self.ch[ch].modulation_step == 0 {
                        self.ch[ch].modulation_depth = 0;
                        send_pitches(self);
                    }
                }
                2 if self.ch[ch].modulation_mode < 64 => self.ch[ch].modulation_speed = value as u16,
                2 => self.ch[ch].modulation_limit = (value as i16) << 1,
                3 => self.ch[ch].modulation_mode = value,
                4 => self.ch[ch].bend_mode = value,
                5 => self.ch[ch].portamento = value as i16,
                6 => self.ch[ch].data_entry = value,
                7 => (self.ch[ch].volume, changed) = (value, true),
                10 => (self.ch[ch].pan, changed) = (if value != 0 { value } else { 1 }, true),
                11 => (self.ch[ch].expression, changed) = (value, true),
                12 => (self.ch[ch].volume_mode, changed) = (value, true),
                13 | 14 => {
                    for v in 0..self.vo.len() {
                        if self.vo[v].owner == o {
                            if control == 13 { self.vo[v].random_speed = value } else { self.vo[v].random_depth = value }
                        }
                    }
                    if control == 13 { self.ch[ch].random_speed = value } else { self.ch[ch].random_depth = value }
                }
                15 => self.ch[ch].wide = value,
                16 => self.ch[ch].key_pan = value as u16,
                20 => self.ch[ch].vibrato.wait = value << 1,
                21 => self.ch[ch].vibrato.speed = value,
                22 | 27 => {
                    let (s, sh) = if control == 22 { (&mut self.ch[ch].vibrato, 4) } else { (&mut self.ch[ch].tremolo, 7) };
                    s.depth = (value as u16) << sh;
                    s.depth_now = s.depth;
                    s.rise = 0;
                    s.flag = 1;
                }
                23 | 28 => {
                    let s = if control == 23 { &mut self.ch[ch].vibrato } else { &mut self.ch[ch].tremolo };
                    s.rise = value;
                    if value != 0 && s.depth != 0 {
                        s.rise_step = (s.depth / value as u16).max(1);
                    }
                }
                25 => self.ch[ch].tremolo.wait = value << 1,
                26 => self.ch[ch].tremolo.speed = value,
                30 => {
                    for v in 0..self.vo.len() {
                        let x = self.vo[v];
                        if x.owner.song() == o.song() {
                            self.set(v, x.left as i32, x.right as i32, s);
                        }
                    }
                }
                64 => {
                    for v in 0..self.vo.len() {
                        if self.vo[v].owner != o {
                            continue;
                        }
                        if value < 64 {
                            for h in 0..self.vo.len() {
                                let x = self.vo[h];
                                if x.owner == o && x.pedal && x.velocity & 0x80 != 0 {
                                    self.key_off_voice(h);
                                    self.vo[h].pedal = false;
                                    self.vo[h].playing = 0;
                                }
                            }
                            self.vo[v].pedal = false;
                        } else {
                            self.vo[v].pedal = true;
                        }
                    }
                    self.ch[ch].pedal = value >= 64;
                }
                91 => self.ch[ch].reverb = value & 0x7F,
                98 => self.ch[ch].nrpn_lsb = value,
                99 => self.ch[ch].nrpn_msb = value,
                120 | 121 | 123 => {
                    let song = o.song().unwrap();
                    for v in 0..self.vo.len() {
                        if self.vo[v].owner.song() != Some(song) {
                            continue;
                        }
                        self.log.push(Command::Volume { voice: v, left: 0, right: 0 });
                        let x = &mut self.vo[v];
                        (x.playing, x.pan, x.pedal) = (0, 64, false);
                        for l in [&mut x.vibrato, &mut x.tremolo] {
                            (l.phase, l.wait_count, l.rise_count, l.depth_now, l.depth, l.out) = (0, 0, 0, 0, 0, 0);
                        }
                        (x.random_offset, x.random_index, x.random_speed, x.random_count, x.random_depth) = (0, 0, 0, 0, 0);
                        (x.bend_used, x.bend_at_key_on) = (64, 64);
                        self.cut(v);
                    }
                    for c in &mut self.ch[song * 16..song * 16 + 16] {
                        c.reset();
                    }
                }
                126 => self.ch[ch].mono = value,
                _ => {}
            }
            if changed {
                for v in 0..self.vo.len() {
                    if self.vo[v].owner == o && self.vo[v].playing != 0 {
                        self.compute(v, ch, s);
                        let x = self.vo[v];
                        self.set(v, x.left as i32, x.right as i32, s);
                    }
                }
            }
        }
        fn update(&mut self, s: &mut Songs) {
            let playing = |s: &Songs, n: usize| s.status(n as i32) == crate::sound::song::Status::Playing;
            for n in 0..s.list.len() {
                if !playing(s, n) {
                    continue;
                }
                for c in &mut self.ch[n * 16..n * 16 + 16] {
                    if c.modulation == 0 {
                        c.modulation_depth = 0;
                    } else if c.modulation_rising {
                        if (c.modulation_depth as i32 + c.modulation_step as i32) < c.modulation_limit as i32 {
                            c.modulation_depth += c.modulation_step;
                        } else {
                            c.modulation_rising = false;
                            c.modulation_depth = c.modulation_limit;
                        }
                    } else if c.modulation_depth as i32 - c.modulation_step as i32 > -(c.modulation_limit as i32) {
                        c.modulation_depth -= c.modulation_step;
                    } else {
                        c.modulation_rising = true;
                        c.modulation_depth = -c.modulation_limit;
                    }
                    if c.portamento != 0 {
                        let (d, st, li) = (c.portamento_depth as i32, c.portamento_step as i32, c.portamento_limit as i32);
                        c.portamento_depth = if c.portamento_rising {
                            if d + st < li { (d + st) as i16 } else { li as i16 }
                        } else if st - d < li {
                            (d - st) as i16
                        } else {
                            (li as i16).wrapping_neg()
                        };
                    }
                }
            }
            for v in 0..self.vo.len() {
                let Some(n) = self.vo[v].owner.song() else { continue };
                if !playing(s, n) {
                    continue;
                }
                if self.vo[v].vibrato.depth != 0 {
                    self.vo[v].vibrato.step(10);
                }
                if self.vo[v].tremolo.depth != 0 {
                    self.vo[v].tremolo.step(8);
                    let x = self.vo[v];
                    if x.tremolo_sent != x.tremolo.out {
                        self.vo[v].tremolo_sent = x.tremolo.out;
                        let w = |q: u16| (q as i32 + x.tremolo.out as i32).clamp(0, 0x3FFF);
                        self.log.push(Command::Volume { voice: v, left: w(x.left), right: w(x.right) });
                    }
                }
                let x = &mut self.vo[v];
                if x.random_speed != 0 {
                    x.random_count = x.random_count.wrapping_add(x.random_speed);
                    if x.random_count >= 127 || x.random_speed == 127 {
                        x.random_count &= 0x7F;
                        let r = self.data.random_pitches[x.random_index as usize];
                        x.random_index = x.random_index.wrapping_add(1);
                        x.random_offset = if r != 0 { (r as i32 * x.random_depth as i32 / 4) as u16 } else { 0 };
                    }
                }
                self.pitch_update(v, false);
                if s.list[n].volume_changed {
                    let x = self.vo[v];
                    self.set(v, x.left as i32, x.right as i32, s);
                }
            }
            for n in 0..s.list.len() {
                if playing(s, n) {
                    let song = &mut s.list[n];
                    if song.reverb_fade & 1 != 0 && ((song.reverb_fade as i32) << 8) >= song.reverb_depth as i32 {
                        song.reverb_fade = 0;
                    } else if song.reverb_fade != 0 {
                        song.reverb_fade += 2;
                    }
                    song.volume_changed = false;
                }
            }
        }
        fn tick(&mut self, s: &mut Songs) {
            for n in 0..s.list.len() {
                s.read_tick(n);
                for e in s.take_events() {
                    let o = Owner::Song { song: e.channel.song, number: e.channel.number };
                    if let Some((note, velocity)) = e.note_on() {
                        self.key_on(o, note, velocity, s);
                    } else if let Some(note) = e.note_off() {
                        self.key_off(o, note);
                    } else if let Some((c, v)) = e.control() {
                        self.control(o, c, v, s);
                    } else if let Some(b) = e.bend() {
                        self.ch[Self::chan(o)].bend = b & 0x7F;
                    } else if let Some(p) = e.program() {
                        self.ch[Self::chan(o)].program = p;
                    }
                }
            }
            if self.ticks >= 11 {
                self.update(s);
                self.ticks = 0;
            }
            self.ticks += 1;
        }
    }

    fn services_and<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(std::path::Path::new("/nonexistent"));
        let mut canvas = engine::draw2d::Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(std::path::Path::new("/nonexistent/settings.txt"));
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

    /// The ticks compared: the first 600, then on to about 17 seconds of each song. (Many of the songs' channels
    /// start at volume 0, raised by the game's song layers, so their notes key on silent: their voices are compared,
    /// with no sound sent.)
    const FIRST: usize = 600;
    const TICKS: usize = 10_000;

    /// Every song on the disc with its bank, its first 600 ticks and on: the pitches, volumes, key ons, key offs and cuts
    /// each tick sends, against the translation's; and every note keyed on with a tone that covers it and a volume
    /// gets a voice of its own.
    #[test]
    fn first_600_ticks_of_every_song() {
        let all = songs_and_banks();
        assert_eq!(all.len(), 40);
        let data = data();
        let (mut plays, mut first) = (0, 0);
        services_and(|services| {
            for (i, (song, bank)) in all.into_iter().enumerate() {
                let mut w = World::new(data.clone());
                w.sound.voices.open_bank(0, bank.clone());
                w.sound.voices.keep_log();
                assert_eq!(w.songs.songs.open(&song, 0), 0);
                w.songs.songs.play(0, false);
                let mut theirs = Translation::new(bank, data.clone());
                let mut their_songs = Songs::default();
                their_songs.open(&song, 0);
                their_songs.play(0, false);
                for tick in 0..TICKS {
                    one_tick(&mut w, services);
                    theirs.tick(&mut their_songs);
                    let ours = w.sound.voices.take_log();
                    let want = std::mem::take(&mut theirs.log);
                    assert_eq!(ours, want, "song {i} tick {tick}");
                    // Each note sounding is on a voice of its own.
                    let sounding: Vec<usize> = (0..w.sound.voices.voices.len()).filter(|&v| w.sound.voices.voices[v].sounding).collect();
                    assert_eq!(sounding.len(), theirs.on.iter().filter(|&&o| o).count());
                    if tick < FIRST {
                        first += ours.iter().filter(|c| matches!(c, Command::Play { .. })).count();
                    }
                    plays += ours.iter().filter(|c| matches!(c, Command::Play { .. })).count();
                }
            }
        });
        assert!(first > 50 && plays > 500, "the songs played {first} notes in their first {FIRST} ticks, {plays} in all");
    }

    /// Many notes at once each get a voice: no count of voices.
    #[test]
    fn every_note_gets_a_voice() {
        let tone = Tone { volume: 127, pan: 64, centre: 60, lowest: 0, highest: 127, sample: 1, ..Tone::default() };
        let bank = Bank { volume: 127, pan: 64, programs: vec![Program { volume: 127, pan: 64, tones: vec![tone] }], sounds: Vec::new() };
        // 64 notes on one tick: a key on each (0x00-0x3F at velocity 100, each with another at once), then the end.
        let mut events = vec![0];
        for n in 0..64u8 {
            events.extend([n, 100 | 0x80]);
        }
        events.extend([0xFF, 0]);
        let song = Song { time_base: 0, tracks: vec![SongTrack { events }] };
        let mut w = World::new(data());
        w.sound.voices.open_bank(0, bank);
        w.sound.voices.keep_log();
        w.songs.songs.open(&song, 0);
        w.songs.songs.play(0, false);
        services_and(|services| {
            for _ in 0..4 {
                one_tick(&mut w, services);
            }
        });
        let played: Vec<(usize, u16)> = w
            .sound
            .voices
            .take_log()
            .into_iter()
            .filter_map(|c| match c {
                Command::Play { voice, pitch, .. } => Some((voice, pitch)),
                _ => None,
            })
            .collect();
        assert_eq!(played.len(), 64);
        let voices: std::collections::BTreeSet<usize> = played.iter().map(|p| p.0).collect();
        assert_eq!(voices.len(), 64, "each on a voice of its own");
        // Note 60, the tone's centre, at the sample's own rate; an octave down, half.
        assert_eq!(played[60].1, 4096);
        assert_eq!(played[48].1, 2048);
        assert_eq!(rate_of_pitch(played[60].1), 1.0);
    }

    fn rate_of_pitch(p: u16) -> f32 {
        voices::rate_of(p)
    }

    /// The tick in time units: 7,329 / 96 of an output sample (577.65 a second), each at its own sample inside its
    /// frame; a game frame of 16,717,562 ns holds 9.657 of them (Version 1's field: 70,775.47 counts of its song
    /// timer), so 1,000 game frames run 9,656 or 9,657 ticks.
    #[test]
    fn ticks_in_time() {
        let mut w = World::new(data());
        services_and(|services| {
            let mut count = 0;
            let mut ats = Vec::new();
            for _ in 0..1000 {
                let before = w.sound.voices.ticks;
                run_ticks(&mut w, services);
                count += (w.sound.voices.ticks - before).rem_euclid(SLOWER_EVERY) as u64;
                if ats.len() < 3 {
                    ats.push(w.sound.voices.next_tick);
                }
            }
            assert_eq!(count, 9_657);
            assert_eq!(tick_length(), 7_329_000_000_000);
            assert_eq!(frame_length(), 70_775_470_483_200);
            assert_eq!(ats, [2_514_529_516_800, 5_029_059_033_600, 214_588_550_400], "each frame's first tick where the last frame's ticks left it");
        });
    }

    /// A sound effect plays its program's own tone with its program's volume and pan, an empty program before it
    /// taking nothing from it.
    #[test]
    fn direct_note_takes_its_programs_tone_volume_and_pan() {
        let tone = |volume| Tone { volume, pan: 64, centre: 60, lowest: 0, highest: 127, sample: 1, ..Tone::default() };
        let programs = vec![
            Program { volume: 10, pan: 64, tones: Vec::new() },
            Program { volume: 100, pan: 64, tones: vec![tone(127)] },
            Program { volume: 50, pan: 64, tones: vec![tone(90)] },
        ];
        let bank = Bank { volume: 127, pan: 64, programs, sounds: Vec::new() };
        let mut w = World::new(data());
        w.sound.voices.open_bank(0, bank);
        services_and(|services| {
            let t = super::super::direct::ToneNote { bank: 0, program: 1, tone: 0, note: 60, fine: 0 };
            assert!(super::super::direct::play_tone(&mut w, services, 0, t, 127, 127));
        });
        let x = w.sound.voices.voices[0];
        assert_eq!((x.program_volume, x.program_pan, x.tone_volume), (100, 64, 127));
        // Full = 127 * 100 * 127 >> 7; at the centre pan both sides full, then the bank's volume and the call's.
        let full = (127 * 100 * 127) >> 7;
        let side = (((full * 127) >> 7) * 127) >> 7;
        assert_eq!((x.left as i32, x.right as i32), (side, side));
    }

    /// A note past the songs' last plays nothing directly, even on a tone that says it covers it.
    #[test]
    fn no_note_past_the_last_plays_directly() {
        let tone = Tone { lowest: 100, highest: 159, sample: 1, ..Tone::default() };
        assert!(super::super::direct::covers(&tone, 127));
        assert!(!super::super::direct::covers(&tone, 128));
    }

    /// Every key-on sets the voice's reverb: a mono channel's note gliding on in a voice still sounding sends the
    /// reverb its tone or channel says, as a new note's Play carries it.
    #[test]
    fn a_glide_sets_the_voices_reverb() {
        let tone = Tone { volume: 127, pan: 64, centre: 60, lowest: 0, highest: 127, sample: 1, mode: 4, ..Tone::default() };
        let bank = Bank { volume: 127, pan: 64, programs: vec![Program { volume: 127, pan: 64, tones: vec![tone] }], sounds: Vec::new() };
        let mut w = World::new(data());
        w.sound.voices.open_bank(0, bank);
        w.sound.voices.keep_log();
        w.songs.songs.open(&Song { time_base: 0, tracks: vec![SongTrack { events: vec![0, 0xFF, 0] }] }, 0);
        let owner = Owner::Song { song: 0, number: 0 };
        let c = w.sound.voices.channel(owner);
        (c.mono, c.volume, c.expression) = (1, 127, 127);
        services_and(|services| {
            super::super::notes::key_on(&mut w, services, 0, 0, 60, 100);
            let first = w.sound.voices.take_log();
            assert!(first.iter().any(|c| matches!(c, Command::Play { reverb: true, .. })), "{first:?}");
            // The channel turns reverb off; the next note glides on in the same voice.
            w.sound.voices.channel(owner).reverb = 1;
            super::super::notes::key_on(&mut w, services, 0, 0, 62, 100);
            let glide = w.sound.voices.take_log();
            assert!(!glide.iter().any(|c| matches!(c, Command::Play { .. })), "{glide:?}");
            assert!(glide.contains(&Command::Reverb { voice: 0, on: false }), "{glide:?}");
        });
    }
}
