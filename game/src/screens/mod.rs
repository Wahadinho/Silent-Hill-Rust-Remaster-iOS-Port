// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The screens of part 1: the logos, the intro and the title (U9a), Options (U9b). Each does one frame's work per call
//! and returns.

mod boot;
pub mod credits;
mod intro;
mod logos;
pub(crate) use logos::ITEM_MODELS_FILE;
mod movie;
mod options;
pub mod inventory;
pub mod paper_map;
pub mod results;
pub(crate) mod saves;
mod title;

use engine::Services;
use engine::controller::PadFrame;

use crate::{GameState, World};

pub use boot::{Boot, BootStep};
pub(crate) use logos::options_keys;
#[cfg(test)]
pub(crate) use logos::read_options;
pub use movie::{Movie, movie_opening, play_movie, play_numbered};
pub use options::{BlackLevelRows, ControllerConfig, StartLook, PauseMenu, changed_row, every_reachable, one_switch, one_switch_near};
pub(crate) use options::CONTROLLER_PICTURE;
pub use options::show_game::ShowGame;
pub(crate) use options::show_game::{after_pass as show_game_after_pass, shown as game_shown};
pub(crate) use options::{PauseAction, pause_open, pause_rows, pause_trip};
pub use paper_map::PaperMap;
pub(crate) use movie::{ended as movie_ended, on as movie_on, own_frame as movie_frame};
#[cfg(test)]
pub(crate) use movie::START_WAITS as MOVIE_START_WAITS;
pub use title::Mist;

/// The game is on its title's menu or in the Options, and not on its way from them to play: the app makes programs
/// behind those screens only (the owner, Dec 2: "load the most important things and then let it in the background load
/// the rest"; nothing is made in play).
pub fn menus_at_rest(w: &World) -> bool {
    match w.states.game_state {
        GameState::MainMenu => title::at_rest(w),
        GameState::Options => options::at_rest(w),
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logos {
    pub next_state: GameState,
    /// The Konami logo's picture: its request in the file queue, as the first state's request returned it.
    pub konami_picture: Option<u32>,
    /// The KCET logo's picture: its request in the file queue (U9a).
    pub kcet_picture: Option<u32>,
    /// The effects' picture (BG_ETC: the panels' cursor is on it too): its request in the file queue.
    pub effects_picture: Option<u32>,
    /// The KCET logo's last step has done its once-only work and waits for the file queue to empty (U9a).
    pub leaving: bool,
    /// The KCET logo's save check waits for the save list to be read.
    pub reading_saves: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub state: i32,
    pub selected: i32,
    pub shown: i32,
    pub attract_count: i32,
    pub difficulty_chosen: i32,
    pub saves_before: i32,
    pub mist: Mist,
    pub wave: i32,
    pub frames: i32,
    /// The title picture: its request in the file queue (U9a).
    pub picture: Option<u32>,
    /// The title's start has had its frame's wait inside the tick (the screen is cleared once it is over).
    pub start_waited: bool,
    /// Leaving the title: the screen clear's frame has been waited inside the tick (the translation's refresh_screen,
    /// clear_rect's one-frame wait, gfx/display.rs:493, :503), once, before the wait for the loads.
    pub leave_waited: bool,
}

/// The title as the game starts it: the cursor on START, START and OPTION shown, the difficulty choice on NORMAL.
impl Default for Title {
    fn default() -> Title {
        Title {
            state: 0,
            selected: title::FIRST_SELECTED,
            shown: title::FIRST_SHOWN,
            attract_count: 0,
            difficulty_chosen: title::FIRST_DIFFICULTY,
            saves_before: 0,
            mist: Mist::default(),
            wave: 0,
            frames: 0,
            picture: None,
            start_waited: false,
            leave_waited: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionsScreen {
    pub main_chosen: i32,
    pub main_before: i32,
    /// The main list's first row shown (it moves with the chosen row as the Graphics page's: options.rs
    /// `main_first_shown`).
    pub main_first: i32,
    pub extra_chosen: i32,
    pub extra_before: i32,
    pub highlight_time: i32,
    pub ammo_settings: i32,
    pub blood_chosen: i32,
    pub extra_entries: i32,
    pub arrow_held: bool,
    /// The Options' background picture: its request in the file queue, asked by the title (U9a).
    pub background: Option<u32>,
    /// Where the highlight line slides from (the entry chosen before) and to (the chosen one), main and extra
    /// options, from the screen's centre (U9b).
    pub main_from: engine::draw2d::Point,
    pub main_to: engine::draw2d::Point,
    pub extra_from: engine::draw2d::Point,
    pub extra_to: engine::draw2d::Point,
    /// The Graphics page (Version 1's): its chosen row and the one before, where its underline slides from and to.
    pub graphics_chosen: i32,
    pub graphics_before: i32,
    /// The first of its rows shown (the list moves with the chosen row: graphics_page.rs `first_shown`).
    pub graphics_first: i32,
    pub graphics_from: engine::draw2d::Point,
    pub graphics_to: engine::draw2d::Point,
    /// The frames counted on entering the main options before they set up (the 8-frame wait) (U9b).
    pub entry_wait: i32,
    /// The screen's background colour behind every draw (black but on the screen position's screen) (U9b).
    pub clear: [u8; 3],
    /// The screen position's background: 0 white with a dark grid, 1 black with a light grid; its shade, 0-255; the
    /// position shown (U9b).
    pub inverted: u32,
    pub background_shade: i32,
    pub shown_x: i16,
    pub shown_y: i16,
    /// The Controller Config screen while it is open (the owner's large controller, Nov 26).
    pub controller: ControllerConfig,
    /// The Brightness picture: its request in the file queue (U9b).
    pub brightness_picture: Option<u32>,
    /// Version 1's Black Level rows on the Brightness screen: the chosen row, the buttons kept from the game.
    pub black_level_rows: BlackLevelRows,
    /// The pause menu's rows (play/pause.rs; pause_menu.rs).
    pub pause: PauseMenu,
    /// The 8-pixel font the save screens write the Hyper Blaster's power-up in, once on the GPU, and its record's load
    /// while it is asked for (U9b).
    pub small_font: Option<engine::draw2d::TexId>,
    pub small_font_load: Option<engine::loads::LoadId>,
}

/// The game's boot is over (its first state runs).
pub fn boot_done(world: &World) -> bool {
    boot::done(world)
}

/// One frame of the game's boot; true once it is over (the first state runs in this same frame).
pub fn boot(world: &mut World, services: &mut Services<'_>) -> bool {
    boot::step(world, services)
}

pub fn konami_logo(world: &mut World, services: &mut Services<'_>, pads: &[PadFrame]) {
    logos::konami_logo(world, services, pads)
}

pub fn kcet_logo(world: &mut World, services: &mut Services<'_>, pads: &[PadFrame]) {
    logos::kcet_logo(world, services, pads)
}

/// The intro movie's state: the call that begins its movie, and the one on the frame it ends.
pub fn play_intro(world: &mut World, services: &mut Services<'_>) {
    intro::play_intro(world, services)
}

pub fn title(world: &mut World, services: &mut Services<'_>) {
    title::update(world, services)
}

pub fn options(world: &mut World, services: &mut Services<'_>) {
    options::update(world, services)
}

/// The title picture asked for from the file queue (U9a).
pub fn load_title_image(world: &mut World, services: &mut Services<'_>) {
    title::load_title_image(world, services)
}

/// The title's cursor on "continue" (U9a).
pub fn select_continue(world: &mut World) {
    title::select_continue(world)
}

/// The Options' picture asked for.
pub(crate) fn load_options_screen(world: &mut World, services: &mut Services<'_>) {
    title::load_options_screen(world, services)
}
