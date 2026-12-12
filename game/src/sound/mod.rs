// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The game's sound (U8a the song reader, U8b the notes, U8c the sound requests): the song player's maths in their own
//! units; at the voice the result becomes the mixer's plain rate (pitch / 4096) and amounts, the one conversion. Every
//! note gets a voice of its own; the mixer has no cap.

pub mod ambience;
pub mod drive;
pub mod notes;
pub mod nowhere;
pub mod original;
pub mod original_set;
pub mod radio;
pub mod requests;
pub mod song;
pub mod voice;

use engine::Services;

use crate::World;

/// The sound requests' and the notes' state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub requests: requests::Requests,
    pub voices: notes::Voices,
    /// The sounds the controller plays too (the owner's controller feel; never read by the game's rules).
    pub controller: OnController,
    /// Sound: Original's own copy of the driver's state (`original`), running from power-on in both settings when its
    /// data set is there; never read by the game's rules, and not among the named values.
    pub original: Option<Box<original::Original>>,
    /// Original's data set from the disc, as the app hands it over (None: absent).
    pub original_set: Option<std::sync::Arc<original::SetData>>,
    /// A fault in Original's copy let it go for good (`original::guarded`): the game goes on with Clear.
    pub original_failed: bool,
    /// Sound: Original's pacing of the spoken lines and streamed music: the drive (`drive`), and the set's streams as
    /// the app hands them over (None: absent, Original keeps Clear's pacing). Never read by the game with Clear.
    pub drive: drive::Drive,
    pub streams: Option<std::sync::Arc<drive::StreamSet>>,
}

/// The game's sounds the controller plays too (the app's table, from the owner's controller feel): each one's share on
/// the controller's speaker and felt in its grips (1 as the game plays it); and the ones started since the app last
/// took them, for their own touch in the grips. Empty: none (a check run, the tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnController {
    pub table: Vec<(u16, [f32; 2])>,
    pub started: Vec<u16>,
}

/// The controller plays `table`'s sounds too from now on.
pub fn on_controller(world: &mut World, table: Vec<(u16, [f32; 2])>) {
    world.sound.controller.table = table;
}

/// The sounds of the table started since the last call.
pub fn controller_started(world: &mut World) -> Vec<u16> {
    std::mem::take(&mut world.sound.controller.started)
}

/// The songs playing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongPlayer {
    pub songs: song::Songs,
}

/// A sound request by its number (`request` and its branches).
pub fn request(world: &mut World, services: &mut Services<'_>, number: i32) {
    requests::request(world, services, number)
}

/// The sound tasks, once a main pass.
pub fn run_tasks(world: &mut World, services: &mut Services<'_>) {
    requests::run_tasks(world, services)
}

/// The song player's ticks that fall in this frame, each voice command at its tick's time inside the frame.
pub fn run_ticks(world: &mut World, services: &mut Services<'_>) {
    notes::run_ticks(world, services);
    original::frame_end(world, services);
}

/// The sound is idle: no voice line playing, nothing loading, no task waiting (the game asks whether its sound tasks
/// are done).
pub fn idle(world: &World) -> bool {
    requests::idle(world)
}

/// The sound tasks reset: every task, voice line and loaded bank forgotten (the warm boot's; U8c).
pub fn reset(world: &mut World, services: &mut Services<'_>) {
    requests::reset(world, services)
}

/// The ambience `ambience` asked for (U8c).
pub fn load_ambience(world: &mut World, services: &mut Services<'_>, ambience: i32) {
    requests::load_ambience(world, services, ambience)
}
