// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Silent Hill's kept logic and its data types (design section 4): the maths,
//! branches, order and values as the translation has them, with the state in `World`'s named fields, the tables from
//! `GameData` by name, and calls going straight to the engine's services. It never sees a window, a device or a thread,
//! and never waits: every state does one frame's work per `step` and returns.

pub mod anim;
pub mod camera;
pub mod chars;
pub mod combat;
pub mod effects;
pub mod environment;
pub mod events;
pub mod files;
pub mod harry;
pub mod input;
pub mod items;
pub mod map;
pub mod maps;
pub mod maths;
pub mod moments;
pub mod physics;
pub mod play;
pub mod previews;
pub mod records;
pub mod saves;
pub mod screens;
pub mod sound;
pub mod xnote;

mod clock;
#[cfg(feature = "compare")]
pub use clock::{Given, StepRecord, StepRow};
#[cfg(feature = "compare")]
pub use clock::take_draws;
mod data;
mod fade;
mod frame;
mod named;
mod settings;
mod states;
mod text;
mod world;

pub use data::{GameData, PICTURE, VibrationStep};
pub use settings::{KeptOptions, keep_options, keep_options_from_now, sound_original, speaker_off};
pub use world::{ProgramsMade, World};

use engine::Services;
use engine::controller::{Buttons, PadFrame};
use engine::draw2d::{Canvas, Rect, Screen};

/// The screen the game sets first, before its boot sets its own.
pub const FIRST_SCREEN: Screen = Screen { width: 320, height: 224 };

/// What a step did: drew a new picture, or (in gameplay below its least frames) changed nothing, so the app presents
/// the same picture again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Drew,
    Same,
}

/// The game's time step (`main_loop.rs`'s rule, made from whole real-time frames only; clock.rs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub ticks: u32,
    pub frames: i32,
    pub uncapped_frames: i32,
    /// The least frames a step in gameplay (the 30 lock: the app's setting); 1 as the game starts.
    pub min_frames: i32,
    pub delta_time: i32,
    pub delta_time_raw: i32,
    pub gravity: i32,
    /// Frames the game waits inside the frame it is in (the Options' entry wait): the main pass holds, taking no
    /// time step, then finishes that frame; the step after counts every frame passed (at most 4).
    pub wait_frames: i32,
    /// A held frame is to be finished at the next main pass (its time step and controller read already taken).
    pub finish_held: bool,
    /// A state with a loop of its own (the logos, the intro) is in its tick: the tick's top (its time step) is taken,
    /// the rest of the tick runs once its loop ends.
    pub in_own_loop: bool,
    /// Its loop has ended: this frame is the rest of its tick.
    pub own_loop_ended: bool,
    /// The first state's wait for its loads, inside its tick (frames pass, the tick does not end).
    pub load_wait: LoadWait,
    /// The whole real-time frames passed (the app's pace, read at each frame's start).
    pub passed: u64,
    /// `passed` at the last count of a step's frames, and at the last tick's top.
    pub counted_at: u64,
    pub top_at: u64,
    /// A tick ended in gameplay: the next step's frames counted so far toward the least a step (the next tick waits
    /// until they reach it).
    pub counting: Option<i32>,
    /// The tick that ended found no frame to wait for: the next tick runs in the same frame.
    pub next_now: bool,
    /// The step to come is an attract demo's: the frames its recorded frame was recorded with (the step waits for
    /// them and takes its time from them).
    pub demo_step: Option<i32>,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock {
            ticks: 0,
            frames: 0,
            uncapped_frames: 0,
            min_frames: 1,
            delta_time: 0,
            delta_time_raw: 0,
            gravity: 0,
            wait_frames: 0,
            finish_held: false,
            in_own_loop: false,
            own_loop_ended: false,
            load_wait: LoadWait::None,
            passed: 0,
            counted_at: 0,
            top_at: 0,
            counting: None,
            next_now: false,
            demo_step: None,
        }
    }
}

/// The first state's wait for its loads: none; its first frame (a frame passes before the queue is looked at); the
/// queue looked at each frame until empty; the frame after it emptied (the wait's last frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadWait {
    #[default]
    None,
    Begun,
    Waiting,
    Emptied,
}

/// The game's states (the 22 named; U0 confirms their order against the state table).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GameState {
    #[default]
    Init,
    KonamiLogo,
    KcetLogo,
    MovieIntroFadeIn,
    AutoLoadSavegame,
    MovieIntroAlternate,
    MovieIntro,
    MainMenu,
    LoadSavegameScreen,
    MovieOpening,
    LoadScreen,
    InGame,
    MapEvent,
    ExitMovie,
    InventoryScreen,
    PaperMapScreen,
    SaveScreen,
    DebugMoviePlayer,
    Options,
    LoadStatusScreen,
    LoadMapScreen,
    Credits,
}

/// The play states (the 15 named; U0 confirms their order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayState {
    #[default]
    Gameplay,
    OptionsMenu,
    StatusMenu,
    MapScreen,
    Movie,
    LoadArea,
    LoadAreaNext,
    ReadMessage,
    SaveMenuOpen,
    SaveMenu,
    EventCall,
    EventSetFlag,
    EventPlaySound,
    GameOver,
    Paused,
}

/// The game state and play state with their steps and times.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct States {
    pub game_state: GameState,
    pub previous: GameState,
    pub steps: [i32; 3],
    pub state_time: i32,
    pub step_time: i32,
    pub play_state: PlayState,
    pub play_steps: [i32; 3],
    pub play_step_data: [i32; 2],
    pub play_state_time: i32,
    /// Frames SELECT and START have been held together (the warm reset's 2-second hold), counted every frame and
    /// cleared by `warm_reset_step` when they are not both held.
    pub reset_hold: i32,
    /// The pause menu's Return to Title was answered Yes: the warm reset runs at the main pass's next check (once).
    pub title_asked: bool,
    /// The game's boot before its first state (decision G): where it is.
    pub boot: screens::Boot,
}

/// The warm boot back to the title, a step a frame: where it is (`Off` while none runs). Each step waits, as the
/// original's warm boot does, on the sound going idle or the file queue emptying, checked once a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WarmBoot {
    #[default]
    Off,
    /// The sounds stopped (sound request 19): waiting for the sound to go idle.
    StoppingSounds,
    /// The music stopped (sound request 20): waiting for the sound to go idle.
    StoppingMusic,
    /// The file queue reset: waiting for it to empty.
    EmptyingQueue,
    /// The sound reset and the first ambience asked for: waiting for the sound to go idle.
    LoadingAmbience,
    /// The title picture asked for: waiting for the file queue to empty.
    LoadingTitle,
}

/// The game's options (the translation's `Config`, less the PAL language and the unused bytes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The buttons for each of the 14 actions.
    pub controls: [Buttons; 14],
    /// The picture's offset, -11..=11 and -8..=8.
    pub screen_x: i8,
    pub screen_y: i8,
    pub mono: bool,
    /// 0-128.
    pub music_volume: u8,
    pub effects_volume: u8,
    /// 0 off, 128 on.
    pub vibration: u8,
    /// 0-7.
    pub brightness: u8,
    pub weapon_control: u8,
    pub blood_colour: u8,
    pub auto_load: bool,
    /// A bit each extra option unlocked.
    pub extras_unlocked: u8,
    pub view_reversed: bool,
    pub self_view: bool,
    pub retreat_turn: bool,
    pub walk_run: bool,
    pub auto_aim: bool,
    pub more_ammo: i8,
    /// A bit per game over tip seen.
    pub tips_seen: u16,
}

/// The screen's fade.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fade {
    pub status: i32,
    pub progress: i32,
    pub previous_progress: i32,
    pub speed: i32,
}

/// Where and how text is drawn next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub x: i32,
    pub y: i32,
    pub colour: i32,
    pub layer: i32,
    /// Where a new line starts (U9a).
    pub line_start: i32,
    /// The font: its glyph atlas once on the GPU, its record's load while it is asked for, each glyph's width (U9a).
    pub font: Option<engine::draw2d::TexId>,
    pub font_load: Option<engine::loads::LoadId>,
    pub widths: Vec<u8>,
    /// Glyphs in half height (set by a map message's `~H`, cleared as the message is reset or finished).
    pub half_height: bool,
}

/// One main pass, called by the app once a frame after its wait and its controller read (`pads`: the frames
/// `Controller::frames` gave). Never waits.
pub fn step(world: &mut World, services: &mut Services<'_>, pads: &[PadFrame]) -> Step {
    frame::step(world, services, pads)
}

pub fn set_game_state(world: &mut World, state: GameState) {
    states::set_game_state(world, state)
}

pub fn next_game_step(world: &mut World) {
    states::next_game_step(world)
}

pub fn set_play_state(world: &mut World, state: PlayState) {
    states::set_play_state(world, state)
}

pub fn end_play_steps(world: &mut World) {
    states::end_play_steps(world)
}

pub fn set_play_step(world: &mut World, step: i32) {
    states::set_play_step(world, step)
}

pub fn set_play_step_at(world: &mut World, index: usize, step: i32) {
    states::set_play_step_at(world, index, step)
}

pub fn next_play_step(world: &mut World) {
    states::next_play_step(world)
}

pub fn next_play_step_at(world: &mut World, index: usize) {
    states::next_play_step_at(world, index)
}

/// The warm reset's buttons held on the controller frame read.
pub fn warm_reset_wanted(world: &World) -> bool {
    states::warm_reset_wanted(world)
}

pub fn warm_boot(world: &mut World, services: &mut Services<'_>) {
    states::warm_boot(world, services)
}

/// The warm reset check of a main pass: `warm_reset_wanted` and the 2-second hold of SELECT and START, the hold cleared
/// when they are not both held.
pub fn warm_reset_step(world: &mut World) -> bool {
    states::warm_reset_step(world)
}

/// The fade, once a frame: a `Fill` over the screen at layer 5 of the overlay with the fade's blend (U9a).
pub fn update_fade(world: &mut World, services: &mut Services<'_>) {
    fade::update_fade(world, services)
}

/// Starts a fade to (`out`) or from black at `speed` (Q12 a second).
pub fn start_fade(world: &mut World, out: bool, speed: i32) {
    fade::start_fade(world, out, speed)
}

/// A picture's part drawn on the screen.
pub fn draw_picture(world: &mut World, canvas: &mut Canvas, tex: engine::draw2d::TexId, src: Rect, x: i32, y: i32) {
    fade::draw_picture(world, canvas, tex, src, x, y)
}

pub fn clear_rect(world: &mut World, canvas: &mut Canvas, rect: Rect) {
    fade::clear_rect(world, canvas, rect)
}

/// The canvas's `Screen` as the game sets it.
pub fn init_screen(world: &mut World, canvas: &mut Canvas, screen: Screen) {
    fade::init_screen(world, canvas, screen)
}

/// The picture's offset (-11..=11, -8..=8).
pub fn set_screen_position(world: &mut World, x: i32, y: i32) {
    fade::set_screen_position(world, x, y)
}

pub fn draw_string(world: &mut World, canvas: &mut Canvas, text: &str) {
    text::draw_string(world, canvas, text)
}

pub fn draw_number(world: &mut World, canvas: &mut Canvas, number: i32) {
    text::draw_number(world, canvas, number)
}

pub fn set_string_position(world: &mut World, x: i32, y: i32) {
    text::set_string_position(world, x, y)
}

pub fn set_string_colour(world: &mut World, colour: i32) {
    text::set_string_colour(world, colour)
}

/// The drawn width of glyph `glyph` from the font's record (U9a).
pub fn glyph_width_of(world: &World, glyph: u8) -> i32 {
    text::glyph_width_of(world, glyph)
}

/// Draws the game's own string bytes (its codes kept) where the last string ended; true if it ended (U9a).
pub fn draw_text(world: &mut World, canvas: &mut Canvas, text: &[u8]) -> bool {
    text::draw_text(world, canvas, text)
}

/// The font's record asked for once and its atlas put on the GPU once in (U9a); called by the screens each frame.
pub fn keep_font(world: &mut World, services: &mut Services<'_>) {
    text::keep_font(world, services)
}

/// The options applied (volumes, mono, the screen's position).
pub fn apply_settings(world: &mut World, services: &mut Services<'_>) {
    settings::apply(world, services)
}

/// The options' defaults as the game sets them, applied between the volumes and the blood colour (U9b).
pub fn restore_defaults(world: &mut World, services: &mut Services<'_>) {
    settings::restore_defaults(world, services)
}

pub fn restore_controls(options: &mut Options, data: &GameData, layout: usize) {
    settings::restore_controls(options, data, layout)
}
