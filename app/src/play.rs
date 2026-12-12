// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The game wrapped for the engine's loop: the World and the game's services, built around the `GameFrame` each game
//! frame is handed. At each step's start the loads and saves settle (the step boundary: with the game's loads, the
//! records the drawing read with them are on the card), the 2D canvas begins afresh, then the game's step runs once;
//! after it the mixer's step ends and its commands go to the sound.
//!
//! The 2D canvas is shared with the drawing (`Shared2d`): the canvas of the last step that drew is the one shown, so a
//! step that changed nothing shows the same picture again.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine::Services;
use engine::draw2d::{Canvas, Textures};
use engine::loads::Loads;
use engine::mixer::{Mixer, StepCommands};
use engine::pace::GAME_FRAME;
use engine::save_files::Saves;
use engine::settings::Settings;
use game::{GameData, Step, World};
use platform::controllers::Motors;
use platform::{Game, GameFrame, Spread, Stepped};

/// The game's 2D: the canvas it draws into this step, the canvas shown (the last step that drew), its pictures; and
/// the game's Brightness Level and Black Level as that step left them (the picture's Black Level: gpu::BlackLevel;
/// the Brightness screen's rows change it while the game plays).
pub struct TwoD {
    pub canvas: Canvas,
    pub shown: Canvas,
    pub textures: Textures,
    pub brightness_level: u8,
    pub black_level: gpu::BlackLevel,
    /// HDR as that step left it (engine::hdr; the Brightness screen's rows change it), and the window's say whether its
    /// screen can show light above white (the rows show only then).
    pub hdr: engine::hdr::Hdr,
    pub hdr_screen: bool,
    /// The picture's resolution, Screen Scale and jitter as that step left them (the Graphics page changes them); and
    /// how many of the screen's pixels the picture's 4:3 is tall, as the drawing last found it (0: not known).
    pub picture: gpu::picture::Picture,
    pub screen_lines: u32,
    /// The picture's own size (beside the window's side bars), as the drawing last found it (0: not known).
    pub screen_size: [u32; 2],
    /// That step was on a settings page (the game's Options; on its Brightness screen and Graphics page Show the game
    /// puts play's last picture behind it: game screens show_game.rs): not play, so the window never holds it while
    /// programs are made (window.rs `ready_for`).
    pub settings_page: bool,
    /// The pictures' programs being made before the logos, for the game's boot (the window's, `game::World::preparing`;
    /// none: nothing to show).
    pub preparing: Option<(u32, u32)>,
    /// That preparing is a first start's (the title's second line), and whether the window is making any program now
    /// (`game::World::preparing_first`, `making`).
    pub preparing_first: bool,
    pub making: bool,
    /// The app's version and how this Mac's programs were made (the window's: `game::World::version`,
    /// `programs_made`; the title's corner and the line under its preparing bar). None: not known (headless).
    pub version: Option<(u16, u16)>,
    pub programs_made: Option<game::ProgramsMade>,
    /// That step was on the title's menu or in the Options, not on its way to play (`game::screens::menus_at_rest`):
    /// only then are programs made behind (gpu `Renderer::prepare_behind`).
    pub calm: bool,
    /// The window's note this step (the X note: Continue, or Skip with its ring), and what makes it.
    pub note: Option<crate::x_note_art::Note>,
    pub note_draw: crate::x_note::NoteDraw,
    /// The performance readout as that step left it (the Graphics & Music page's row; the window shows it: readout.rs).
    pub readout: engine::window::Readout,
    pub readout_side: engine::window::Side,
    /// The window has no room beside the picture for it, as the drawing last found (told to the game for the rows'
    /// help line; nothing of it is drawn then).
    pub readout_no_room: bool,
    /// A save made outside the game while it runs (SH Studio's), for the drawing's next picture: the fires, HDR's two
    /// profiles, the looks' numbers (none: nothing new).
    pub flames: Option<gpu::Flames>,
    pub hdr_looks: Option<engine::hdr::Looks>,
    pub looks_file: Option<engine::looks::Looks>,
}

pub type Shared2d = Rc<RefCell<TwoD>>;

/// Where each step's sound commands go.
pub enum SoundOut {
    /// Kept for an offline render after the run (headless).
    Offline(Vec<StepCommands>),
    /// Played on the sound device (the window).
    Device(engine_sound::device::Device),
    /// Let go, nothing kept (the window when its sound cannot start at all).
    Off,
}

/// What the game's steps cost, measured on the processor.
#[derive(Clone, Debug, Default)]
pub struct StepCosts {
    /// The game's step alone.
    pub step: Spread,
    /// The step boundary's wait for loads and saves asked before it.
    pub settle: Spread,
    /// Of that, the wait for the records the drawing read with the loads.
    pub drawing: Spread,
    /// The waits for an answer to a step's question to its picture still being drawn where the game read it (the lens
    /// flare's step: game::effects::flare `take_answer`), each the card finishing that question; none at a frame's start.
    pub answer: Spread,
}

/// A step boundary that waited for the records the drawing read with the game's loads: the step's game frame (its
/// picture's), how many were still out, and how long it took.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waited {
    pub frame: u64,
    pub out: usize,
    pub took: Duration,
}

pub struct Play {
    world: World,
    loads: Loads,
    settings: Settings,
    saves: Saves,
    mixer: Mixer,
    /// The original's sound as last told to the sound (the Options' Sound row; off: Clear, as the sound starts).
    sound_original: bool,
    pub two: Shared2d,
    pub sound: SoundOut,
    /// A check run's stand-in for the sound device (headless.rs, SH_SOUND_STANDIN): each step also handed to the
    /// device's own parts, as the window hands it; none in the game.
    pub stand_in: Option<engine_sound::device::Device>,
    /// Game frames run so far (read by a recorded controller list).
    pub frames_run: Rc<Cell<u64>>,
    pub costs: StepCosts,
    /// The step ends that waited for the drawing's records, kept for a check's run (`keep_waits`; none: not kept).
    waited: Option<Rc<RefCell<Vec<Waited>>>>,
    /// A check run's named-state line, written each step (none: not written).
    named: Option<NamedLine>,
    /// A check run's note of every sound the game keys on directly, one line each with the game frame (`--sound-log`).
    sound_log: Option<std::io::BufWriter<std::fs::File>>,
    /// The waits for the drawing's answers to the place the game asks about (the lens flare's light: in sight or
    /// hidden), where the game read one still being drawn (`SightAnswers`).
    answer_waits: Rc<RefCell<Spread>>,
    /// The X note's holds (the window's; off in a replay).
    pub x_note: crate::x_note::XNote,
    /// Clear Maps' finer pictures followed (the window's; none: the game's own maps).
    clear_maps: Option<crate::clear_maps::ClearMaps>,
    /// The window's: the records' reader its steps wait for aside, and since when the next one waits (`Game::ready`);
    /// none in a run without a window, whose step boundary waits.
    loads_aside: Option<(gpu::resources::Reader, Option<Instant>)>,
    /// What each step hands the mixer with its sound for the controller's grips while the feel plays (feel.rs
    /// `WithSound`: the touches of the sounds it starts, the sine its vibrations leave).
    with_sound: crate::feel::WithSound,
}

/// The settings a new player starts with (what the Brightness screen's Default brings back, game `StartLook`): those
/// the app carries in its bundle (`Contents/Resources/inside/settings.txt`, beside `Contents/MacOS/`: the packaged
/// app's), else none (the game's own defaults: the Efficient game, a build run outside a bundle).
fn start_settings() -> Settings {
    let carried = std::env::current_exe().ok().and_then(|program| {
        let macos = program.parent()?;
        (macos.file_name()? == "MacOS").then(|| macos.parent().map(|c| c.join("Resources").join("inside").join("settings.txt")))?
    });
    match carried {
        Some(path) if path.is_file() => Settings::open(&path),
        _ => Settings::default(),
    }
}

/// The named-state line written to a file each step: the step's moments, then every named value as a `step` line
/// (its time the step's number), so two runs can be compared byte for byte.
struct NamedLine {
    moments: engine::named::Moments,
    out: std::io::BufWriter<std::fs::File>,
}

impl Play {
    /// The game from the records under `data`, its settings and saves (`None`: kept in memory only), its sound to
    /// `sound`.
    pub fn new(data: &Path, settings: Settings, saves: Saves, sound: SoundOut) -> Result<Play, String> {
        let tables = GameData::read(data).map_err(|e| format!("the game's tables in {}: {e}", data.display()))?;
        let mut world = World::new(Arc::new(tables));
        world.black_level = gpu::BlackLevel::from_settings(&settings);
        world.hdr = engine::hdr::Hdr::from_settings(&settings);
        world.start_look = game::screens::StartLook::from_settings(&start_settings());
        let (black_level, hdr) = (world.black_level, world.hdr);
        world.picture = gpu::picture::Picture::from_settings(&settings);
        world.window.frame_rate = engine::window::FrameRate::from_settings(&settings);
        world.window.readout = engine::window::Readout::from_settings(&settings);
        world.window.readout_side = engine::window::Side::from_settings(&settings);
        world.speaker_off = game::speaker_off(&settings);
        world.sound_original = game::sound_original(&settings);
        // Sound: Original's data set, in the records (made with them from the disc, records.rs); SH_ORIGINAL_SET, a
        // check's own folder, before it. Absent, Clear plays (sound::original::give_set).
        let set = std::env::var_os("SH_ORIGINAL_SET").map_or_else(|| data.join(game::sound::original_set::FOLDER), std::path::PathBuf::from);
        game::sound::original::give_set(&mut world, game::sound::original::load_set(&set));
        game::sound::drive::give_set(&mut world, &set);
        let (readout, readout_side) = (world.window.readout, world.window.readout_side);
        let picture = world.picture;
        // The game's button icons (its file 1920), for the X note.
        let buttons_record = world.data.record_name(1920);
        Ok(Play {
            world,
            loads: Loads::new(data),
            settings,
            saves,
            mixer: Mixer::new(GAME_FRAME),
            sound_original: false,
            two: Rc::new(RefCell::new(TwoD {
                canvas: Canvas::new(game::FIRST_SCREEN),
                shown: Canvas::new(game::FIRST_SCREEN),
                textures: Textures::new(),
                brightness_level: 0,
                black_level,
                hdr,
                hdr_screen: false,
                picture,
                screen_lines: 0,
                screen_size: [0, 0],
                settings_page: false,
                preparing: None,
                preparing_first: false,
                making: false,
                version: None,
                programs_made: None,
                calm: false,
                note: None,
                note_draw: crate::x_note::NoteDraw::new(data, buttons_record),
                readout,
                readout_side,
                readout_no_room: false,
                flames: None,
                hdr_looks: None,
                looks_file: None,
            })),
            sound,
            stand_in: None,
            frames_run: Rc::new(Cell::new(0)),
            costs: StepCosts::default(),
            waited: None,
            named: None,
            sound_log: None,
            with_sound: crate::feel::WithSound::default(),
            answer_waits: Rc::default(),
            x_note: crate::x_note::XNote::default(),
            clear_maps: None,
            loads_aside: None,
        })
    }

    /// The designs of Harry's flashlight and radio the settings pick, read from `folder` (the app folder's
    /// `on-harry`; a feature: on_harry.rs).
    pub fn wear_designs(&mut self, folder: &Path) {
        self.world.chars.on_harry.files = crate::on_harry::read(&self.settings, folder);
    }

    /// Clear Maps' finer pictures followed from `dir` from here on (`at_once`: each read on the game's thread, a run
    /// without a window).
    pub fn follow_clear_maps(&mut self, dir: std::path::PathBuf, at_once: bool) {
        self.clear_maps = Some(crate::clear_maps::ClearMaps::new(dir, at_once));
    }

    /// The settings as the game holds them.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The settings file saved from outside while the game runs (SH Studio's pages): `before` is the file as last read,
    /// `now` as it is. The keys it changed that the game's own copy does not already hold (the game's own writes of
    /// its Options are held already, so they change nothing) are taken into the game's copy, and what they set is
    /// applied from the next step: Black Level, HDR and the picture's settings (jitter among them), Cybil's design (made
    /// again at its next draw). Returns those keys (the app applies the rest: the fires,
    /// HDR's profiles, the rumble and the feel).
    pub fn settings_saved(&mut self, before: &Settings, now: &Settings) -> Vec<String> {
        let keys = outside_keys(before, now, &self.settings);
        if keys.is_empty() {
            return keys;
        }
        let old = self.settings.clone();
        for key in &keys {
            match now.get(key) {
                Some(value) => self.settings.set(key, value),
                None => self.settings.remove(key),
            }
        }
        let new = &self.settings;
        let mut two = self.two.borrow_mut();
        if gpu::BlackLevel::from_settings(&old) != gpu::BlackLevel::from_settings(new) {
            self.world.black_level = gpu::BlackLevel::from_settings(new);
            two.black_level = self.world.black_level;
        }
        if engine::hdr::Hdr::from_settings(&old) != engine::hdr::Hdr::from_settings(new) {
            self.world.hdr = engine::hdr::Hdr::from_settings(new);
            two.hdr = self.world.hdr;
        }
        if gpu::picture::Picture::from_settings(&old) != gpu::picture::Picture::from_settings(new) {
            self.world.picture = gpu::picture::Picture::from_settings(new);
            two.picture = self.world.picture;
        }
        if keys.iter().any(|k| k.starts_with("cybil.")) {
            self.world.chars.on_back.saved_again();
        }
        keys
    }

    /// The designs of Harry's flashlight and radio saved again while the game runs (`files`: the app folder's
    /// `on-harry` as now): the picks read again from the settings and made again at his next draw.
    pub fn designs_saved(&mut self, files: Vec<game::chars::on_harry::DesignFiles>) {
        self.world.chars.on_harry.saved_again(files);
    }

    /// The drawing told of the game's loads from here on: it reads what it draws of each file the game reads
    /// (game::files `drawn_with_their_files`), on the card at the step boundary that shows the load done.
    pub fn draw_with(&mut self, drawing: Box<dyn engine::loads::Drawing>) {
        self.loads.draw_with(game::files::drawn_with_their_files(self.world.data.clone(), drawing));
    }

    /// Every step boundary waits for the loads for the drawing alone (engine::loads `request_drawn`) as for the game's
    /// own: a check's run, so its pictures are the same every run (the window never waits for them).
    pub fn wait_for_drawn(&mut self) {
        self.loads.wait_for_drawn();
    }

    /// The steps wait for the loads asked before them aside from here on (`Game::ready`), `reader` telling when what
    /// the drawing reads with them is on the card: the screen goes on with its picture meanwhile, and the step boundary
    /// finds them in.
    pub fn wait_for_loads_aside(&mut self, reader: gpu::resources::Reader) {
        self.loads_aside = Some((reader, None));
    }

    /// Each step boundary that waits for the drawing's records kept from here on, in the list returned (its reader
    /// takes them).
    pub fn keep_waits(&mut self) -> Rc<RefCell<Vec<Waited>>> {
        self.waited.get_or_insert_with(Rc::default).clone()
    }

    /// The drawing's answers (`gpu::Renderer::sight`) taken by the game from here on: as each frame starts when back,
    /// else where it reads them (game::effects::flare `take_answer`).
    pub fn read_sight(&mut self, sight: gpu::Sight) {
        self.world.answers = Some(Box::new(SightAnswers { sight, waits: self.answer_waits.clone() }));
    }

    /// The game's Options kept in the settings file from here on (the window's rule: game::keep_options; a check run
    /// leaves it off, so nothing of the run reaches a settings file). The file is written aside from here on, on a
    /// thread of its own: a write and its flushes to the disk never hold a step (engine settings `write_aside`).
    pub fn keep_options(&mut self) {
        game::keep_options_from_now(&mut self.world);
        self.settings.write_aside();
    }

    /// Writes the named-state line to `path` from the next step on.
    pub fn write_named(&mut self, path: &Path) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let moments = game::moments::start(&mut self.world);
        self.named = Some(NamedLine { moments, out: std::io::BufWriter::new(file) });
        Ok(())
    }

    /// Writes a line to `path` for each sound the game keys on directly, from the next step on: the game frame, the
    /// game's state and its play state, the sound, the voice it got, its loudness each side and the whole game's volume.
    pub fn write_sound_log(&mut self, path: &Path) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        game::sound::requests::start_keyed(&mut self.world);
        self.sound_log = Some(std::io::BufWriter::new(file));
        Ok(())
    }

    /// The sound note's file finished.
    pub fn end_sound_log(&mut self) -> Result<(), String> {
        use std::io::Write as _;
        match self.sound_log.take() {
            Some(mut out) => out.flush().map_err(|e| format!("the sound log: {e}")),
            None => Ok(()),
        }
    }

    /// The named-state line's file finished.
    pub fn end_named(&mut self) -> Result<(), String> {
        use std::io::Write as _;
        match self.named.take() {
            Some(mut line) => line.out.flush().map_err(|e| format!("the named line: {e}")),
            None => Ok(()),
        }
    }

    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// The game starts from the save numbered `number` (a check run's start: the boot loads it).
    pub fn start_from_save(&mut self, number: u32) {
        game::saves::start_from(&mut self.world, number);
    }

    /// The game's motors after its last step (the small one on or off, the large one 0-255), for the rumble.
    pub fn motors(&self) -> Motors {
        let v = &self.world.vibration;
        Motors { small: v.small, large: v.large }
    }

    /// Which of the owner's vibrations each motor plays after the last step (the controller feel's note).
    pub fn feel_moment(&self) -> game::input::feel::Moment {
        game::input::feel::moment(&self.world)
    }

    /// The window's full screen, told to the game before each step (the Graphics & Music page's Display row shows it).
    pub fn window_in(&mut self, fullscreen: bool) {
        self.world.window.tell_fullscreen(fullscreen);
    }

    /// The window's screen's refreshes a second, told to the game before each step (the Frame Rate row's help line).
    pub fn screen_rate_in(&mut self, hertz: u32) {
        self.world.window.screen_rate = hertz;
    }

    /// The performance readout the game asks the window for (its Performance row).
    pub fn readout(&self) -> engine::window::Readout {
        self.world.window.readout
    }

    /// The most pictures a second the game asks for (its Frame Rate row; none: the screen's own rate).
    pub fn most_pictures(&self) -> Option<u32> {
        self.world.window.frame_rate.most()
    }

    /// What the game asked of the window in its last step: to end the app, full screen in or out (each given once).
    pub fn window_asked(&mut self) -> (bool, Option<bool>) {
        self.world.window.take()
    }

    /// The controller's own speaker silenced (the Options' Speaker row Off): the sounds it plays too play there on
    /// none of it (feel.rs `Steps`).
    pub fn speaker_off(&self) -> bool {
        self.world.speaker_off
    }

    /// The controller plays `table`'s sounds too (none: none).
    pub fn sounds_on_controller(&mut self, table: Vec<(u16, [f32; 2])>) {
        game::sound::on_controller(&mut self.world, table);
    }

    /// The feel whose touches and sine each step hands the mixer with its sound, from the next step (none: off).
    pub fn feel_with_sound(&mut self, feel: Option<&crate::feel::Feel>) {
        self.with_sound.feel(feel);
    }
}

/// The renderer's answers as the game takes them (game::effects::flare `Answers`): as each frame starts, never waiting;
/// where the game reads one still being drawn, the card waited for, each wait counted (`StepCosts::answer`).
struct SightAnswers {
    sight: gpu::Sight,
    waits: Rc<RefCell<Spread>>,
}

impl game::effects::flare::Answers for SightAnswers {
    fn now(&mut self) -> Option<Option<(u64, bool)>> {
        self.sight.answer_now()
    }

    fn wait(&mut self) -> Option<(u64, bool)> {
        let started = Instant::now();
        let answer = self.sight.answer();
        self.waits.borrow_mut().add(started.elapsed());
        answer
    }
}

impl Game for Play {
    /// The window's: the next step runs once every load asked before it is in and what the drawing reads with them is
    /// on the card, and every save asked before it is on the disk (its flush takes about 8 ms: engine save_files),
    /// looked at without waiting, or once it has waited as long as the step boundary would.
    fn ready(&mut self) -> bool {
        let Some((reader, since)) = &mut self.loads_aside else { return true };
        let saves_in = self.saves.in_now();
        if self.loads.in_now() && reader.loads_in() && saves_in {
            *since = None;
            return true;
        }
        if since.get_or_insert_with(Instant::now).elapsed() < engine::loads::SETTLE_DEADLINE {
            return false;
        }
        *since = None;
        true
    }

    fn step(&mut self, frame: GameFrame<'_>) -> Stepped {
        let settle = Instant::now();
        self.loads.settle();
        self.saves.settle();
        let started = Instant::now();
        self.costs.settle.add(started - settle);
        let wait = self.loads.drawing_wait();
        self.costs.drawing.add(wait.took);
        if let Some(waited) = self.waited.as_ref().filter(|_| wait.out > 0) {
            waited.borrow_mut().push(Waited { frame: self.frames_run.get() + 1, out: wait.out, took: wait.took });
        }

        // The X note (the window's): the load hold and hold to skip act on the pads the game gets.
        let held_pads;
        let pads: &[engine::controller::PadFrame] = if self.x_note.on {
            held_pads = self.x_note.before(&mut self.world, frame.pads);
            &held_pads
        } else {
            frame.pads
        };
        let mut two = self.two.borrow_mut();
        let TwoD { canvas, shown, textures, brightness_level, black_level, hdr, hdr_screen, picture, screen_lines, screen_size, settings_page, preparing, preparing_first, making, version, programs_made, calm, note, readout, readout_side, readout_no_room, .. } = &mut *two;
        self.world.hdr_screen = *hdr_screen;
        self.world.window.readout_no_room = *readout_no_room;
        self.world.screen_lines = *screen_lines;
        self.world.screen_size = *screen_size;
        self.world.preparing = *preparing;
        self.world.preparing_first = *preparing_first;
        self.world.making = *making;
        self.world.version = *version;
        self.world.programs_made = *programs_made;
        canvas.begin();
        if let Some(c) = &mut self.clear_maps {
            c.follow(&mut self.world, textures);
        }
        let mut services = Services {
            pace: frame.pace,
            loads: &mut self.loads,
            canvas,
            textures,
            scene: frame.scene,
            mixer: Some(&self.mixer),
            settings: &mut self.settings,
            saves: &mut self.saves,
        };
        // (The step that leaves such a screen ran as the screen and drew nothing of the world, the game in play already
        // by its end; the one that enters it drew the world: the screen at either end of the step is the step's.)
        let paused_from = world_paused(&self.world);
        let step = game::step(&mut self.world, &mut services, pads);
        services.scene.world_paused = paused_from || world_paused(&self.world);
        self.costs.answer = *self.answer_waits.borrow();
        if self.x_note.on {
            *note = self.x_note.after(&self.world);
        }
        game::keep_options(&mut self.world, &mut self.settings);
        if let Some(out) = &mut self.sound_log {
            use std::io::Write as _;
            let (state, play) = (self.world.states.game_state, self.world.states.play_state);
            for k in game::sound::requests::take_keyed(&mut self.world) {
                let line = format!("{} {state:?}/{play:?} {} voice={} loud={}/{} game_volume={} pitch={:04X}{}\n", self.frames_run.get(), k.sound, k.voice, k.left, k.right, k.game_volume, k.pitch, if k.own { " own" } else { "" });
                if let Err(e) = out.write_all(line.as_bytes()) {
                    eprintln!("[app] the sound log: {e}");
                    break;
                }
            }
        }
        // What comes with the step's sound for the controller's grips (feel.rs `WithSound`).
        self.with_sound.step(&mut self.world, &self.mixer);
        // The Options' Sound row: with Original heard (its data set there, no fault in its copy) the device plays
        // Original's samples; else Clear's.
        self.sound_original = game::sound::original::heard(&self.world);
        let commands = self.mixer.end_step();
        self.costs.step.add(started.elapsed());
        if let Some(line) = &mut self.named {
            use std::io::Write as _;
            let time = self.frames_run.get() as f64;
            let mut text = String::new();
            for (_, moment) in game::moments::frame(&mut line.moments, time, &mut self.world) {
                text.push_str(&moment);
                text.push('\n');
            }
            text.push_str(&engine::named::moment_line("step", time, &game::moments::values(&self.world)));
            text.push('\n');
            if let Err(e) = line.out.write_all(text.as_bytes()) {
                eprintln!("[app] the named line: {e}");
                self.named = None;
            }
        }

        // With Original the device plays the samples Original made in the step (taken each step, sent while the row is
        // on Original); a run without a device keeps them for its file (headless.rs), unless a stand-in device takes them.
        match &mut self.sound {
            SoundOut::Offline(steps) => {
                if let Some(device) = &mut self.stand_in {
                    let made = game::sound::original::take_samples(&mut self.world);
                    device.send(commands.clone(), self.mixer.samples(), self.mixer.streams(), self.sound_original.then_some(made));
                }
                steps.push(commands);
            }
            SoundOut::Device(device) => {
                let made = game::sound::original::take_samples(&mut self.world);
                device.send(commands, self.mixer.samples(), self.mixer.streams(), self.sound_original.then_some(made));
            }
            SoundOut::Off => drop(game::sound::original::take_samples(&mut self.world)),
        }
        self.frames_run.set(self.frames_run.get() + 1);
        match step {
            Step::Drew => {
                shown.clone_from(canvas);
                *brightness_level = self.world.options.brightness;
                *black_level = self.world.black_level;
                *hdr = self.world.hdr;
                *picture = self.world.picture;
                *readout = self.world.window.readout;
                *readout_side = self.world.window.readout_side;
                *settings_page = self.world.states.game_state == game::GameState::Options;
                *calm = game::screens::menus_at_rest(&self.world);
                Stepped::Drew
            }
            Step::Same => Stepped::Same,
        }
    }
}

/// The game is in a screen the world stands paused behind, and comes back from as it was left (`Frame::world_paused`):
/// its status screen, from its loading to its return to play (its results screen, after the end, leads to the title
/// instead), and its paper map. Those steps run in place of play's and leave to it, so nothing of the world moves
/// meanwhile.
impl Play {
    /// What Sound: Original made and said since the last call: its notes (for the comparison), its samples at 44,100,
    /// and its ticks run and lost.
    pub fn original_out(&mut self) -> (Vec<String>, Vec<[i16; 2]>, (u64, u64)) {
        let notes = game::sound::original::take_notes(&mut self.world)
            .into_iter()
            .map(|n| match n.from {
                game::sound::notes::exact::From::Tick { number, began } => format!("T {number} {began} {} {}", n.at, n.what),
                game::sound::notes::exact::From::Main { frame, began } => format!("M {frame} {began} {} {}", n.at, n.what),
            })
            .collect();
        let samples = game::sound::original::take_samples(&mut self.world);
        (notes, samples, game::sound::original::ticks(&self.world))
    }
}

fn world_paused(w: &World) -> bool {
    use game::GameState;
    use game::screens::inventory::step;
    match w.states.game_state {
        GameState::LoadStatusScreen | GameState::PaperMapScreen | GameState::LoadMapScreen => true,
        GameState::InventoryScreen => !(step::RESULTS..=step::TO_TITLE).contains(&w.states.steps[1]),
        _ => false,
    }
}

/// The keys the settings file changed between `before` and `now` that `ours` (the game's copy) does not already hold:
/// a save from outside the game. The game's own write of its Options gives none, so it never takes itself back.
pub fn outside_keys(before: &Settings, now: &Settings, ours: &Settings) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (key, value) in now.under("") {
        if before.get(key) != Some(value) && ours.get(key) != Some(value) {
            keys.push(key.to_string());
        }
    }
    for (key, _) in before.under("") {
        if now.get(key).is_none() && ours.get(key).is_some() {
            keys.push(key.to_string());
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(text: &[(&str, &str)]) -> Settings {
        let mut s = Settings::default();
        for (k, v) in text {
            s.set(k, v);
        }
        s
    }

    /// The game's own write (its copy holds it already): nothing; SH Studio's: its keys, a line taken out among them;
    /// a key the game changed and SH Studio did not: left to the game.
    #[test]
    fn only_a_save_from_outside_is_taken() {
        let before = settings(&[("hdr", "dark"), ("jitter", "off"), ("fire.size", "100"), ("cybil.size", "76")]);
        let ours = settings(&[("hdr", "lit"), ("jitter", "off"), ("fire.size", "100"), ("cybil.size", "76")]);
        let own = settings(&[("hdr", "lit"), ("jitter", "off"), ("fire.size", "100"), ("cybil.size", "76")]);
        assert!(outside_keys(&before, &own, &ours).is_empty(), "the game's own write");
        let studio = settings(&[("hdr", "lit"), ("jitter", "on"), ("fire.size", "140")]);
        assert_eq!(outside_keys(&own, &studio, &ours), ["fire.size", "jitter", "cybil.size"]);
        let ours_pending = settings(&[("hdr", "off"), ("jitter", "off"), ("fire.size", "100"), ("cybil.size", "76")]);
        assert_eq!(outside_keys(&own, &studio, &ours_pending), ["fire.size", "jitter", "cybil.size"], "hdr: the game's, not the file's");
    }

    /// The whole way, with the game's records (REMASTER_DATA=<the app folder's data>, only read) and a copy of the
    /// settings: SH Studio's save of a copy found by the following thread within about a second and taken into the
    /// game (its copy, the picture's jitter, HDR); the same file again: nothing.
    #[test]
    #[ignore = "reads the game's records: REMASTER_DATA=<folder>"]
    fn a_studio_save_reaches_the_running_game() {
        let data = std::path::PathBuf::from(std::env::var_os("REMASTER_DATA").expect("REMASTER_DATA"));
        let dir = std::env::temp_dir().join(format!("app-live-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.txt");
        std::fs::write(&path, "hdr=off\njitter=off\nfire.size=100\n").unwrap();
        let settings = Settings::open(&path);
        let mut play = Play::new(&data, settings.clone(), Saves::open(&dir.join("saves")), SoundOut::Offline(Vec::new())).unwrap();
        let live = crate::live::Live::start(path.clone(), settings, dir.join("on-harry"), dir.join("feel.txt"));
        let mut studio = Settings::open(&path);
        studio.keep_all(&[("jitter", "on"), ("hdr", "lit"), ("fire.size", "130"), ("cybil.size", "90")]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut keys = Vec::new();
        while keys.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            for saved in live.take() {
                if let crate::live::Saved::Settings { before, now } = saved {
                    keys = play.settings_saved(&before, &now);
                }
            }
        }
        assert_eq!(keys, ["cybil.size", "fire.size", "hdr", "jitter"]);
        assert_eq!(play.settings().get("fire.size"), Some("130"));
        let two = play.two.borrow();
        assert!(two.picture.jitter.on);
        assert_eq!(two.hdr.profile, engine::hdr::Profile::LitRoom);
        drop(two);
        // The game's own write of the same values: taken as nothing.
        let mut own = play.settings().clone();
        own.keep_all(&[("jitter", "on")]).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        for saved in live.take() {
            if let crate::live::Saved::Settings { before, now } = saved {
                assert!(play.settings_saved(&before, &now).is_empty());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A time in milliseconds, for the counters.
pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
