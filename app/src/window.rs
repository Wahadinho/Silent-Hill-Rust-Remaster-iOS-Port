// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The window: the engine's loop on the screen's own clock (plat::run_window), the renderer drawing into the
//! window's layer (into the drawables the display link hands out), the sound device fed each step's commands, the controllers and the keyboard
//! read through the Game Controller framework (platform::controllers::mac), the game's motors after each step handed
//! back to them as rumble (tuned by the settings' `rumble.*` keys) with the owner's controller feel (its `feel.*`
//! keys, feel.rs): each motor's vibration, R2, the sounds' touches, and the sounds the controller plays too (the sound
//! device hands them to the controller's player). Wired here; it opens a window, plays sound and
//! rumbles, so it runs only when the owner starts the app.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use engine::controller::TriggerFeel;
use engine::pace::GAME_FRAME;
use engine::save_files::Saves;
use gpu::again::{Again, Way};
use gpu::{Gpu, Output, Renderer};
use metal::foreign_types::ForeignTypeRef as _;
use platform::controllers::mac::{GameControllers, available};
use platform::controllers::RumbleTuning;
use platform::controllers::feel::Hand;
#[cfg(target_os = "macos")]
use platform::mac as plat;
#[cfg(target_os = "ios")]
use platform::ios as plat;
use plat::{LayerDraw, Parts, WindowOptions, run_window};
use platform::{Controllers, Draw, Game, GameFrame, NoControllers, Picture, Stepped};

use crate::feel::{Feel, Steps};
use crate::play::{Play, Shared2d, SoundOut};

/// The room a step's sound commands get before they play (the hand-over to the device's thread). Ours, a first
/// value, to be measured with the line-up of the game's frame 0 and the device's first sample.
const SOUND_RESERVE: Duration = Duration::from_millis(50);

#[derive(Clone)]
pub struct Options {
    pub data: PathBuf,
    pub app_dir: PathBuf,
    /// A test's run ends on its own after this long (`--deadline-secs`); none, the player's own start: never.
    pub deadline: Option<Duration>,
}

/// The game's window. For the player's own start (`player`: the app opened with no disc or records given) a game whose
/// tables do not read never ends the app without a word: the first open's window says it and prepares the game again
/// from the disc (first_open.rs); any other start ends with the reason.
pub fn run(o: Options, player: bool) -> Result<(), String> {
    eprintln!("[window] run() start...");
    let app_dir = o.app_dir.clone();
    #[cfg(target_os = "macos")]
    platform::menu::name_app(crate::APP_NAME);
    let (options, make) = match opening(o.clone()) {
        Ok(opened) => opened,
        #[cfg(target_os = "macos")]
        Err(e) if player => {
            eprintln!("[app] {e}: the first open's window prepares the game again");
            return crate::first_open::run(o, Some(e));
        }
        Err(e) => return Err(e),
    };
    crate::first_open::game_opens();
    // The app menu's Bring Saves… (first_open.rs) and Uninstall (uninstall.rs), added as the window opens (the app's menu
    // made by then).
    #[cfg(target_os = "macos")]
    let make = plat::make(move |window, layer, asks| {
        crate::first_open::add_to_menu(app_dir.clone());
        crate::uninstall::add_to_menu(app_dir);
        make(window, layer, asks)
    });
    #[cfg(not(target_os = "macos"))]
    let _ = app_dir;
    eprintln!("[window] opening() prosao! Pozivam run_window...");
    run_window(options, make).map_err(|e| e.to_string())
}

/// The window's options and the make of its parts, from the app folder's settings and the records (the game's tables
/// read here, before the window opens, so a bad folder never opens one). The first open (first_open.rs) takes them
/// once the game is prepared.
pub fn opening(o: Options) -> Result<(WindowOptions, plat::Make), String> {
    let settings_path = o.app_dir.join("settings.txt");
    let settings = crate::inside::settings(&settings_path);
    let flames = gpu::Flames::from_settings(&settings);
    // HDR's two profiles, as the settings file gives them (engine::hdr; SH Studio's HDR page writes them).
    let looks = engine::hdr::Looks::from_settings(&settings);
    // The new looks (engine::looks `in_game`): the lighting, by the Graphics page's Lighting row, Original or Per-pixel
    // (the picture's `lighting`, the owner, Nov 20), and the grounding by its Grounding row (the picture's `grounding`,
    // the owner, Nov 22), each with the file's numbers, a place's own too; the shadows stay out of his game (parked, the
    // owner, Nov 20) and nothing is traced; SH Studio's Light & Shadows page shows and tunes them all.
    let looks_file = engine::looks::Looks::from_settings(&settings);
    let rumble = RumbleTuning::from_settings(&settings);
    // SH Studio's controller feel (its copy of the feel as it plays, feel-playing.txt; none: the owner's built in), the
    // settings' `feel.*` keys over it.
    let studio_feel = crate::live::read_feel(&crate::live::feel_file());
    let feel = rumble.and(Feel::from_studio(studio_feel.as_deref(), &settings));
    // SH Studio's saves taken while the game runs (live.rs), from the files as they are now.
    let live = crate::live::Live::start(settings_path.clone(), settings.clone(), o.app_dir.join("on-harry"), crate::live::feel_file());
    let from = if studio_feel.is_some() { "SH Studio's copy of the feel as it plays" } else { "the owner's built in: no feel-playing.txt" };
    eprintln!("[settings] controller feel {}", if feel.is_some() { format!("on ({from}; the settings' feel.* keys over it)") } else { "off".into() });
    let [width, height] = crate::window_size(&settings);
    let fullscreen = crate::fullscreen(&settings);
    eprintln!("[settings] window {width}x{height} points, full screen {} ({})", if fullscreen { "on" } else { "off" }, settings_path.display());
    let saves = Saves::open(&o.app_dir.join("saves"));
    let data = o.data.clone();
    // The game's tables read before the window opens, so a bad folder never opens one.
    let mut play = Some(Play::new(&data, settings, saves, SoundOut::Offline(Vec::new()))?);
    if let Some(p) = play.as_mut() {
        p.wear_designs(&o.app_dir.join("on-harry"));
        // Clear Maps: SH Studio's finished pictures of the paper maps, followed as its Maps page saves them.
        p.follow_clear_maps(crate::clear_maps::studio_folder(), false);
    }
    let options = WindowOptions {
        title: crate::APP_NAME.into(),
        width,
        height,
        fullscreen,
        frame_latency: 1.0,
        // The Frame Rate row as the settings file keeps it (`frame_rate`), from the first picture.
        most_pictures: play.as_ref().and_then(Play::most_pictures),
        // The readout's bars beside the picture, where its row is on from the start (`side_bars`).
        side_bars: play.as_ref().is_some_and(side_bars),
        deadline: o.deadline,
    };
    let make = plat::make(move |window, layer, asks| {
        let mut play = play.take().expect("the window opens once");
        // The X note: Continue after a load, hold X to skip (the window only).
        play.x_note.on = true;
        // The game's Options kept in the settings file (the original lost them at the next start).
        play.keep_options();
        // The sounds the controller plays too, from the sound device to the controller's player.
        let controller_sound = Arc::new(engine::controller_sound::Feed::default());
        // With no output now the device plays on unheard and starts once the Mac has one; it fails only when its keeper
        // cannot start: then the window plays on silent and keeps nothing.
        match engine_sound::device::Device::open(GAME_FRAME, SOUND_RESERVE, controller_sound.clone(), asks.off_screen()) {
            Ok(device) => play.sound = SoundOut::Device(device),
            Err(e) => {
                eprintln!("[app] no sound: {e}");
                play.sound = SoundOut::Off;
            }
        }
        let layer_ptr = std::ptr::from_ref(layer).cast_mut().cast::<std::ffi::c_void>();
        // The renderer made on a thread of its own, HDR's drawing with it when the player's HDR is in use; the window
        // shows black and holds the game at its first step until then (`Opening`).
        let (hdr_in_use, first_looks) = {
            let two = play.two.borrow();
            let p = two.picture;
            (two.hdr.in_use(two.black_level.on), looks_file.in_game(p.lighting, p.light_way, p.grounding.then_some(p.ground_way)))
        };
        let view = plat::view_of(window);
        // What the window tells the drawing: the side bars it holds, its screen's pixels to a point (the readout).
        let asks_for_draw = asks.clone();
        // The window's other sizes in pixels: the full screen's (the screen's own) and the window's (the settings', which
        // it opened with and leaves full screen to), for the programs kept made across that switch
        // (`Renderer::set_other_sizes`).
        let other_sizes: Vec<[u32; 2]> = {
            let scale = window.scale_factor();
            let full = window.current_monitor().map(|m| [m.size().width, m.size().height]);
            full.into_iter().chain([[(width * scale).round() as u32, (height * scale).round() as u32]]).collect()
        };
        let draw: Box<dyn LayerDraw> = match Opening::new(layer_ptr, &data, play.two.clone(), hdr_in_use, first_looks) {
            Ok((mut opening, reader, sight)) => {
                // The drawing reads what it draws of every file the game reads.
                if let Some(reader) = reader {
                    play.draw_with(Box::new(reader.clone()));
                    // (Waited for aside: the screen never stops for a step's loads.)
                    play.wait_for_loads_aside(reader);
                }
                // What the pictures say of the place the game asks about.
                play.read_sight(sight);
                let looks_file = looks_file.clone();
                opening.setup = Some(Box::new(move |d: &mut WindowDraw| {
                    d.renderer.set_flames(flames);
                    d.looks_file = looks_file;
                    // (The looks' pipelines made aside: switching the Lighting row never stops the picture.)
                    d.renderer.set_looks_aside(true);
                    d.hdr = Some(WindowHdr { view, layer: layer_ptr, looks, shown: None, new_looks: false, said: None });
                    d.renderer.set_other_sizes(&other_sizes);
                    d.asks = Some(asks_for_draw);
                }));
                Box::new(Window::Opening(opening))
            }
            Err(e) => {
                eprintln!("[app] no drawing: {e}");
                Box::new(NoDraw)
            }
        };
        let (controllers, hand): (Box<dyn Controllers>, _) = if available() {
            let c = GameControllers::new(TriggerFeel::OWNER, rumble, controller_sound);
            let hand = c.hand();
            (Box::new(c), Some(hand))
        } else {
            eprintln!("[app] no Game Controller framework: no controllers, no keyboard");
            (Box::new(NoControllers), None)
        };
        let steps = Steps::new(feel.filter(|_| hand.is_some()));
        let rumble_on = rumble.is_some();
        Parts { controllers, game: Box::new(Rumbling { play, hand, steps, asks, live, studio_feel, rumble_on }), draw }
    });
    Ok((options, make))
}

/// Whether the window is asked for bars beside the game's picture: while the readout's row is on (it stands in the
/// right one, never over the picture: readout.rs).
fn side_bars(play: &Play) -> bool {
    play.readout() != engine::window::Readout::Off
}

/// The game's step, its motors and the controller feel handed to the controllers after each one (they play them at
/// their next read). The controller plays the feel's sounds too while the feel plays (the game's VIBRATION ON).
struct Rumbling {
    play: Play,
    hand: Option<Rc<RefCell<Hand>>>,
    steps: Steps,
    /// What the game asks of the window (the title's EXIT, the Graphics & Music page's Display), and the window's say.
    asks: Rc<platform::WindowAsks>,
    /// SH Studio's saves taken while the game runs; its feel file's text as last read; the rumble on at the start.
    live: crate::live::Live,
    studio_feel: Option<String>,
    rumble_on: bool,
}

impl Rumbling {
    /// A save from SH Studio, applied from this step (Version 1's rule: a new save taken while the game runs).
    fn saved(&mut self, saved: crate::live::Saved) {
        use crate::live::Saved;
        match saved {
            Saved::Settings { before, now } => {
                let keys = self.play.settings_saved(&before, &now);
                if keys.is_empty() {
                    return;
                }
                let any = |prefix: &str| keys.iter().any(|k| k.starts_with(prefix));
                eprintln!("[settings] a new save from outside the game: {} taken from now", keys.join(", "));
                let settings = self.play.settings();
                {
                    let mut two = self.play.two.borrow_mut();
                    if any("fire.") {
                        two.flames = Some(gpu::Flames::from_settings(settings));
                    }
                    if any("hdr.") {
                        two.hdr_looks = Some(engine::hdr::Looks::from_settings(settings));
                    }
                    if any("looks.") {
                        two.looks_file = Some(engine::looks::Looks::from_settings(settings));
                    }
                }
                if any("rumble") && self.rumble_on {
                    match (RumbleTuning::from_settings(settings), &self.hand) {
                        (Some(t), Some(hand)) => hand.borrow_mut().tuning = Some(t),
                        (None, _) => eprintln!("[settings] rumble=off: taken at the next start"),
                        _ => {}
                    }
                }
                if any("feel") {
                    self.new_feel();
                }
                if any("window.") || any("fullscreen") || any("game.") {
                    eprintln!("[settings] the window's size, its full screen and the game's Options in the file: read at the next start, as the game reads them");
                }
            }
            Saved::Feel(text) => {
                eprintln!("[feel] SH Studio's feel file {}", if text.is_some() { "saved again" } else { "gone: the owner's built in" });
                self.studio_feel = text;
                self.new_feel();
            }
            Saved::Designs(files) => {
                eprintln!("[on harry] the designs saved again: {} read, worn from his next draw", files.len());
                self.play.designs_saved(files);
            }
        }
    }

    /// The feel as SH Studio's feel file and the settings give it now, played from the next step.
    fn new_feel(&mut self) {
        if !self.rumble_on || self.hand.is_none() {
            return;
        }
        self.steps.new_feel(Feel::from_studio(self.studio_feel.as_deref(), self.play.settings()));
    }
}

impl Game for Rumbling {
    fn ready(&mut self) -> bool {
        self.play.ready()
    }

    fn step(&mut self, frame: GameFrame<'_>) -> Stepped {
        for saved in self.live.take() {
            self.saved(saved);
        }
        self.play.window_in(self.asks.fullscreen());
        self.play.screen_rate_in(self.asks.screen_rate());
        let stepped = self.play.step(frame);
        self.asks.set_most_pictures(self.play.most_pictures());
        self.asks.set_side_bars(side_bars(&self.play));
        let (quit, fullscreen) = self.play.window_asked();
        if let Some(on) = fullscreen {
            self.asks.set_fullscreen(on);
        }
        if quit {
            eprintln!("[title] EXIT chosen: the app ends");
            self.asks.close();
        }
        if let Some(hand) = &self.hand {
            self.steps.after_step(&mut self.play, &mut hand.borrow_mut());
        }
        stepped
    }
}

/// The renderer drawing into the window's layer. The display link owns the layer's drawables and hands one out with
/// each callback; the picture is drawn into that drawable and presented on the renderer's own queue, after the
/// drawing. Without a link (before macOS 14) the drawing asks the layer for its drawable itself. Nothing else asks the
/// layer for one: two owners of its drawables leave the window empty.
struct WindowDraw {
    /// The settings whose programs this Mac made before (`Prepared`): the game's title shows its preparing words only
    /// for others.
    prepared: Prepared,
    renderer: Renderer,
    layer: metal::MetalLayer,
    /// The drawable the link handed out for the coming picture.
    drawable: Option<metal::MetalDrawable>,
    two: Shared2d,
    /// The window's pixels the picture's size was last logged for.
    logged_size: Option<[u32; 2]>,
    /// HDR on the window (none before it is set up).
    hdr: Option<WindowHdr>,
    /// The settings file's looks (the lighting's and the grounding's numbers, a place's own) as the game started or SH
    /// Studio last saved them, and the Lighting and Grounding rows given to the renderer with them (none: not yet; the
    /// renderer's start is every look off).
    looks_file: engine::looks::Looks,
    game_looks: Option<(bool, engine::looks::LightWay, Option<engine::looks::GroundWay>)>,
    /// The Brightness screen's small pictures (previews.rs): never waited for.
    previews: crate::previews::Previews,
    /// The pictures so far, and those of them that were the one on screen again.
    pictures: (u64, u64),
    /// The performance readout (readout.rs): nothing of it runs while its row is Off.
    #[cfg(target_os = "macos")]
    readout: crate::readout::Readout,
    /// What the window tells (none before it is set up): the side bars it holds, its screen's pixels to a point.
    asks: Option<Rc<platform::WindowAsks>>,
    /// The side bars the picture is laid by (gpu::picture `placed`): the window's last say of them, and the one before
    /// (a picture of the size the window had a moment ago can still come while its edge is dragged).
    bars: [Option<gpu::picture::SideBars>; 2],
    /// The columns the picture is laid on (gpu::picture `columns`) as last found for the readout, and what for.
    beside: Option<((gpu::picture::Picture, [u32; 2], Option<gpu::picture::SideBars>), [u32; 2])>,
    /// The picture held to be shown again, not drawn again (gpu::again).
    again: Again,
    /// Every setting a switch gives asked besides the settings in force (`every_setting`) at the start.
    every_asked: bool,
    /// The settings of the last picture (the Graphics page's, Black Level's, HDR's): a change asks for the settings
    /// one switch from the new ones (`Renderer::prepare_behind`).
    last_settings: Option<Mix>,
    /// The walk of every other mix of settings the menus reach from the settings in force (`Mixes`), made behind the
    /// title and the Options after those one switch away, nearest first; begun again from the new settings when one
    /// changes. None: not begun (or every setting's sets are kept made, `PREPARE_ALL=keep`).
    mixes: Option<Mixes>,
}

/// Up front (the owner, Dec 2: "why don't you prepare all of the settings at once? ... So the switch afterward will be
/// just instant"): on a build's first start on this Mac, every setting one switch gives made with the settings in force
/// under the preparing words (`Renderer::prepare_also`), left in the Mac's store (`PREPARE_ALL` unset or `store`; a
/// switch reads its sets back from it), or kept made as well (`keep`: a switch draws its next picture by them, every
/// start reads them all back), or not (`off`, as before). Any other time (a later start, a setting changed) those not
/// made yet are made behind the title and the Options, holding nothing (`Renderer::prepare_behind`; the owner: "load
/// the most important things and then let it in the background load the rest"). None: off; else whether they are kept
/// made.
pub(crate) fn prepare_all() -> Option<bool> {
    static MODE: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match std::env::var("PREPARE_ALL").as_deref() {
            Ok("off") => None,
            Ok("keep") => Some(true),
            _ => Some(false),
        };
        eprintln!("[prepared] every setting: {}", match mode { None => "off", Some(true) => "kept made", Some(false) => "in the Mac's store" });
        mode
    })
}

/// What of the settings (the picture, Black Level's, HDR's) can pick a program: all but COLOR's values and HDR PEAK,
/// the Brightness screen's two sliders. Their numbers reach the programs as numbers only (a program is made for Black
/// Level on or off and for room above white or none: gpu `OutputPaths::settings_only`, `every_setting_of`), so a tick
/// of either asks nothing: the settings one switch away are read again, and the ones waiting behind replaced, only
/// when these change (a held slider ticks twenty times a second, each tick on the picture's thread).
fn programs_settings((picture, black_level, hdr): (gpu::picture::Picture, gpu::BlackLevel, engine::hdr::Hdr)) -> (gpu::picture::Picture, gpu::BlackLevel, engine::hdr::Profile) {
    (picture, gpu::BlackLevel { colours: [None; 8], ..black_level }, hdr.profile)
}

/// Every settings one switch of the Graphics page or the Brightness screen gives from those in force (`two`): each
/// picture the page's rows give (game `one_switch`) with Black Level, HDR and the looks as they are, then the Brightness
/// screen's rows one at a time: Black Level on or off, Lit Places on or off, HDR round its profiles (in use only with Black
/// Level on, on a screen with room above white: `hdr`, the profiles' looks and the room now and at most; none: never).
/// Each with the looks the Lighting and Grounding rows give from the settings file's (`looks_file`). The page's rows
/// nearest row `near` first (game `one_switch_near`: the likeliest next switch).
pub(crate) fn every_setting_near(two: &crate::play::TwoD, hdr: Option<(&engine::hdr::Looks, f32, f32)>, looks_file: &engine::looks::Looks, near: Option<i32>) -> Vec<gpu::renderer::Settings> {
    every_setting_of((two.picture, two.black_level, two.hdr), two.screen_lines, hdr, looks_file, near)
}

/// `every_setting_near` from the settings `now` (the picture, Black Level's, HDR's) on a screen whose 4:3 is `lines`
/// tall. HDR in use is read as drawn with room above white, whatever the screen gives at this moment (it gives none
/// until a picture has asked for it, a few pictures after the window opens, and none while HDR is off): by the most
/// the screen can reach. (Read by the room now, a start with HDR on prepared every setting without HDR's planes, the
/// ones its pictures never use; the programs are made for room or none, not for how much.)
pub(crate) fn every_setting_of(now: Mix, lines: u32, hdr: Option<(&engine::hdr::Looks, f32, f32)>, looks_file: &engine::looks::Looks, near: Option<i32>) -> Vec<gpu::renderer::Settings> {
    one_switch_from(now, lines, near).into_iter().map(|(label, mix)| settings_of(label, mix, hdr, looks_file)).collect()
}

/// A mix of the settings the menus change that a picture is drawn with: the Graphics page's (the picture), Black
/// Level's and HDR's.
pub(crate) type Mix = (gpu::picture::Picture, gpu::BlackLevel, engine::hdr::Hdr);

/// Every mix one switch of the Graphics page or the Brightness screen gives from `now` (as `every_setting_near` says),
/// `now` first, each with what gives it (for the log).
pub(crate) fn one_switch_from(now: Mix, lines: u32, near: Option<i32>) -> Vec<(String, Mix)> {
    let (p, b, h) = now;
    let mut every: Vec<(String, Mix)> = game::screens::one_switch_near(&p, lines, near).into_iter().map(|(label, q)| (label, (q, b, h))).collect();
    every.push((format!("Black Level {}", if b.on { "off" } else { "on" }), (p, gpu::BlackLevel { on: !b.on, ..b }, h)));
    every.push((format!("Lit Places {}", if b.lit_places { "off" } else { "on" }), (p, gpu::BlackLevel { lit_places: !b.lit_places, ..b }, h)));
    let mut profile = h.profile.stepped(1);
    while profile != h.profile {
        every.push((format!("HDR {}", profile.word()), (p, b, engine::hdr::Hdr { profile, ..h })));
        profile = profile.stepped(1);
    }
    every
}

/// The settings a picture of `mix` is drawn with (`every_setting_of`'s rules: HDR in use read as drawn with room, by
/// the most the screen can reach; the looks the Lighting and Grounding rows give from the settings file's).
pub(crate) fn settings_of(label: String, mix: Mix, hdr: Option<(&engine::hdr::Looks, f32, f32)>, looks_file: &engine::looks::Looks) -> gpu::renderer::Settings {
    let (p, black, h) = mix;
    let hdr_on = hdr.and_then(|(looks, _now, most)| {
        if !h.in_use(black.on) || most <= 1.0 {
            return None;
        }
        looks.of(h.profile).map(|l| gpu::hdr::HdrOn { headroom: h.headroom(most, most), look: l.for_screen(most, most, h.peak) })
    });
    gpu::renderer::Settings { label, picture: p, black_level: black, hdr: hdr_on, looks: looks_file.in_game(p.lighting, p.light_way, p.grounding.then_some(p.ground_way)) }
}

/// Every mix of settings the menus reach from the settings in force (the owner, Dec 2: every Graphics setting switches
/// with no wait, in any order): the Graphics page's rows in any combination, Black Level and Lit Places on and off, each
/// HDR profile. Walked a switch at a time (`one_switch_from`), nearest first: the mixes one switch away, then two, and
/// so on. A mix is handed on when a picture of it asks a set of programs no mix before it asked (the renderer's
/// numbers, `Renderer::sets_of`), and walked on from when no mix before it asked the very sets it asks: about ten
/// million mixes ask some 650 distinct sets, and a switch that changes no program is not walked on from again. (So
/// two rows that change a program only when switched together, neither alone and with no other row bringing them into
/// play, would be missed; the headless check `EVERY_MIX=check` walks every mix whole and says what this walk missed.)
/// A few mixes at a time (`on`), so no picture waits on it.
pub(crate) struct Mixes {
    lines: u32,
    /// The mixes to walk on from, the nearest first, each with how many switches from the settings in force it is.
    from: std::collections::VecDeque<(u32, Mix)>,
    /// The mixes one switch from the one being walked on from that were not looked at yet (the next one last), and how
    /// many switches from the settings in force they are.
    next: Vec<(String, Mix)>,
    away: u32,
    /// The sets met so far (`Renderer::sets_of`'s numbers), and each mix's sets together (as one number).
    sets: std::collections::HashSet<u64>,
    together: std::collections::HashSet<u64>,
    /// How many mixes were looked at, and how many handed on.
    pub(crate) looked: u64,
    pub(crate) handed: u64,
}

impl Mixes {
    /// The walk from the settings in force `now`, on a screen whose 4:3 is `lines` tall: `now` itself looked at first.
    pub(crate) fn from(now: Mix, lines: u32) -> Mixes {
        Mixes { lines, from: Default::default(), next: vec![("in force".to_string(), now)], away: 0, sets: Default::default(), together: Default::default(), looked: 0, handed: 0 }
    }

    /// Every mix was looked at.
    pub(crate) fn done(&self) -> bool {
        self.next.is_empty() && self.from.is_empty()
    }

    /// The distinct sets of programs met so far, and whether `set` is one of them.
    pub(crate) fn distinct(&self) -> usize {
        self.sets.len()
    }

    pub(crate) fn met(&self, set: u64) -> bool {
        self.sets.contains(&set)
    }

    /// The walk taken on by at most `most` mixes: the settings of those that ask a set of programs not met before
    /// (`sets_of`: the renderer's numbers for a picture of the settings), nearest first, each labelled with how many
    /// switches away it is. `hdr` and `looks_file` as `every_setting_of` takes them.
    pub(crate) fn on(&mut self, most: usize, hdr: Option<(&engine::hdr::Looks, f32, f32)>, looks_file: &engine::looks::Looks, sets_of: impl Fn(&gpu::renderer::Settings) -> Vec<u64>) -> Vec<gpu::renderer::Settings> {
        use std::hash::{Hash, Hasher};
        let mut handed = Vec::new();
        for _ in 0..most {
            let Some((label, mix)) = self.next.pop() else {
                let Some((away, from)) = self.from.pop_front() else { break };
                // (`one_switch_from`'s first is the mix itself.)
                self.next = one_switch_from(from, self.lines, None).into_iter().skip(1).rev().collect();
                self.away = away + 1;
                continue;
            };
            self.looked += 1;
            let mut s = settings_of(label, mix, hdr, looks_file);
            let sets = sets_of(&s);
            let mut together = std::collections::hash_map::DefaultHasher::new();
            sets.hash(&mut together);
            if self.together.insert(together.finish()) {
                self.from.push_back((self.away, mix));
            }
            let mut new = false;
            for set in sets {
                new |= self.sets.insert(set);
            }
            if new {
                self.handed += 1;
                if self.away > 0 {
                    s.label = format!("{} away: {}", self.away, s.label);
                }
                handed.push(s);
            }
        }
        handed
    }
}

/// How many mixes the walk of every mix takes on each picture (`Mixes::on`), on the title's menu and in the Options
/// alone: a small, even share of the picture's thread (ours, a first value). Measured headless (Dec 2, his Efficient
/// settings, 2704x1696, HDR's room): the whole walk looks at 54,418 mixes in 0.15 to 0.20 s, about 4 millionths of a
/// second each; so about 0.06 ms a picture, and the walk done after some 3,400 pictures (half a minute at 120 a
/// second). Not measured in the window.
const MIXES_EACH_PICTURE: usize = 16;

/// What a build's first start on this Mac holds play for, under the preparing words ("Preparing the game, First start
/// only"). Every other mix of settings is made behind the title's menu and the Options either way, holding nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirstStartHolds {
    /// The settings in force alone (the shortest first start; a switch made before its mix is made behind waits for it
    /// as before).
    InForceOnly,
    /// The settings in force and every setting one switch from them (`every_setting_near`).
    OneSwitchAway,
}

/// The choice (the lead's, once measured). `FIRST_START_HOLDS=in-force` or `=one-switch` sets it for one run, to
/// measure both from one build.
const FIRST_START_HOLDS: FirstStartHolds = FirstStartHolds::OneSwitchAway;

pub(crate) fn first_start_holds() -> FirstStartHolds {
    static CHOICE: std::sync::OnceLock<FirstStartHolds> = std::sync::OnceLock::new();
    *CHOICE.get_or_init(|| {
        let choice = match std::env::var("FIRST_START_HOLDS").as_deref() {
            Ok("in-force") => FirstStartHolds::InForceOnly,
            Ok("one-switch") => FirstStartHolds::OneSwitchAway,
            _ => FIRST_START_HOLDS,
        };
        eprintln!("[prepared] a first start holds play for: {}", match choice { FirstStartHolds::InForceOnly => "the settings in force only", FirstStartHolds::OneSwitchAway => "the settings in force and those one switch away" });
        choice
    })
}

/// HDR on the window (gpu::hdr, engine::hdr): the window's view (its screen's room above white) and layer, the two
/// profiles' looks, and what the window shows now (the profile and the room given to the renderer; none: today's).
struct WindowHdr {
    view: *mut std::ffi::c_void,
    layer: *mut std::ffi::c_void,
    looks: engine::hdr::Looks,
    /// (With the power the strengths are taken to on this screen at this HDR PEAK, engine::hdr `strengths_power`:
    /// another screen's, or another step's, is another look.)
    shown: Option<(engine::hdr::Profile, f32, f32)>,
    /// The profiles saved again while the game runs: given to the renderer at the next picture.
    new_looks: bool,
    /// HDR PEAK and the screen's room now as last said in the log.
    said: Option<(u16, f32)>,
}

impl WindowHdr {
    /// Before a picture, with the player's HDR `hdr` and Black Level (`black_level` on): the layer asks for the screen's
    /// room above white while HDR is in use (on, with Black Level on: Version 1's rule) and the screen has some (else
    /// it is as the window opened), and the renderer draws with HDR PEAK's share of the room the screen has now.
    /// Whether the screen can show light above white at all.
    fn before_picture(&mut self, renderer: &mut Renderer, hdr: engine::hdr::Hdr, black_level: bool) -> bool {
        let (now, most) = plat::headroom(self.view);
        let on = hdr.in_use(black_level) && most > 1.0;
        let wanted = on.then(|| (hdr.profile, hdr.headroom(now, most), engine::hdr::strengths_power(now, most, hdr.peak)));
        if wanted.is_some() != self.shown.is_some() {
            plat::set_extended_range(self.layer, on);
            eprintln!("[hdr] {}", if on { format!("on ({}, the screen's room above white up to {most:.2})", hdr.profile.word()) } else { "off".into() });
            // The strengths sized for less room than the looks were made for (engine::hdr): said once, with the power.
            if let Some((_, _, power)) = wanted.filter(|w| w.2 != 1.0) {
                eprintln!("[hdr] the strengths are sized for a room of {:.3}, under {}: every strength to the power {power:.3}", engine::hdr::target_room(now, most, hdr.peak), engine::hdr::made_for());
            }
        }
        // The room taken, said when HDR PEAK changes or the screen's room moves by a twentieth of white (the window
        // check reads it: work/hdr-steps/window-check.sh).
        if let Some((_, room, _)) = wanted
            && self.said.is_none_or(|(peak, at)| peak != hdr.peak || (now - at).abs() >= 0.05)
        {
            eprintln!("[hdr] HDR PEAK {}: the screen gives {now:.3} now, up to {most:.3}: the picture takes {room:.3}", hdr.peak);
            self.said = Some((hdr.peak, now));
        }
        if wanted != self.shown || std::mem::take(&mut self.new_looks) {
            let look = wanted.and_then(|(p, headroom, _)| self.looks.of(p).map(|l| gpu::hdr::HdrOn { headroom, look: l.for_screen(now, most, hdr.peak) }));
            renderer.set_hdr(look);
            self.shown = wanted;
        }
        most > 1.0
    }
}

/// The layer's colour format (platform::mac sets it): 16-bit floating point in linear light, deeper than 8 bits.
pub(crate) const WINDOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl WindowDraw {
    /// The drawing once its renderer is made (`Opening`): into `layer`, the link's drawable for the coming picture if
    /// it handed one out already.
    fn opened(renderer: Renderer, again: Again, layer: metal::MetalLayer, drawable: Option<metal::MetalDrawable>, two: Shared2d, data: &Path) -> WindowDraw {
        let device = renderer.gpu().device.clone();
        let gpu = renderer.gpu().clone();
        WindowDraw {
            prepared: Prepared::open(),
            renderer,
            layer,
            drawable,
            two,
            logged_size: None,
            hdr: None,
            looks_file: engine::looks::Looks::default(),
            game_looks: None,
            previews: {
                // (The places made from the window's start, so the Brightness screen has them when it first opens.)
                let mut p = crate::previews::Previews::new(data, None, true);
                p.start(Some(gpu));
                p
            },
            pictures: (0, 0),
            #[cfg(target_os = "macos")]
            readout: crate::readout::Readout::new(device),
            asks: None,
            bars: [None; 2],
            beside: None,
            again,
            every_asked: false,
            last_settings: None,
            mixes: None,
        }
    }

    /// This picture's drawable: the link's, else (no link) the layer's next.
    fn take_drawable(&mut self) -> Option<metal::MetalDrawable> {
        self.drawable.take().or_else(|| self.layer.next_drawable().map(ToOwned::to_owned))
    }
}

/// The window before its drawing is made: the graphics card opened, the renderer made on a thread of its own (its
/// pipelines, and HDR's with the player's HDR in use: `Renderer::make_ahead`), each refresh black meanwhile, the
/// game held at its first step (`ready_for`); so the window answers and shows a picture from its first refresh. The
/// records and the sight, which the game's side holds from the start, are made here first.
struct Opening {
    gpu: Gpu,
    layer: metal::MetalLayer,
    drawable: Option<metal::MetalDrawable>,
    made: std::sync::mpsc::Receiver<(Renderer, Again)>,
    two: Shared2d,
    data: PathBuf,
    /// What the window sets on its drawing once it is made.
    setup: Option<Box<dyn FnOnce(&mut WindowDraw)>>,
    opened: std::time::Instant,
}

impl Opening {
    /// The card opened for `layer`, the renderer begun on its thread (with `hdr`: the player's HDR in use; `looks`: the
    /// settings' looks), and what
    /// the game's side holds from the start: the records' reader for its loads and the sight.
    fn new(layer: *mut std::ffi::c_void, data: &Path, two: Shared2d, hdr: bool, looks: engine::looks::Looks) -> Result<(Opening, Option<gpu::resources::Reader>, gpu::Sight), String> {
        // SAFETY: the window's own CAMetalLayer, alive while the window loop runs; retained here.
        let layer = unsafe { metal::MetalLayerRef::from_ptr(layer.cast()) }.to_owned();
        // The Mac's store of this app's made programs started afresh when it is all but full (`guard_store`), before
        // the card opens it.
        if let Some(folder) = store_folder() {
            let (sizes, removed, known) = guard_store(&folder, &build_stamp(), programs_identity(), STORE_ROOM, [STORE_FULL, STORE_FULL_SECOND], STORE_OWN_SECOND);
            // (Afresh on a start that is not this build's first here: its preparing is not a first start's.)
            STORE_AFRESH_LATER.store(removed && known, std::sync::atomic::Ordering::Relaxed);
            eprintln!(
                "[prepared] the Mac's store of made programs: {} MB of first-stage programs, {} MB of second-stage{}",
                sizes[0] >> 20,
                sizes[1] >> 20,
                if removed { ": no room left, started afresh with the record" } else { "" }
            );
        }
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::METAL, ..Default::default() });
        let adapter = gpu::device::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
        .ok_or("the graphics card did not answer in time")?
        .map_err(|e| e.to_string())?;
        let gpu = Gpu::open(&adapter).map_err(|e| e.to_string())?;
        let (resources, sight) = Renderer::parts(&gpu, Some(data));
        let (reader, seen) = (resources.reader(), sight.clone());
        // Not known until the first picture asks for the programs (0 of 0).
        two.borrow_mut().preparing = Some((0, 0));
        two.borrow_mut().version = app_version();
        let (send, made) = std::sync::mpsc::channel();
        let card = gpu.clone();
        let make = move || {
            eprintln!("[gpu] Pokrecem Renderer::with na iOS-u...");
            let mut renderer = Renderer::with(card.clone(), resources, sight, hdr);
            #[cfg(not(target_os = "ios"))]
            renderer.make_ahead(WINDOW_FORMAT, hdr, looks);
            #[cfg(target_os = "ios")]
            let _ = looks;
            eprintln!("[gpu] Renderer spreman, pravim Again...");
            let again = Again::new(&card, WINDOW_FORMAT);
            let _ = send.send((renderer, again));
        };
        std::thread::Builder::new().name("the drawing".into()).stack_size(8 * 1024 * 1024).spawn(make).map_err(|e| format!("no thread for the drawing ({e})"))?;
        Ok((Opening { gpu, layer, drawable: None, made, two, data: data.to_path_buf(), setup: None, opened: std::time::Instant::now() }, reader, seen))
    }

    /// The drawing, once its renderer is made (set up as the window asked).
    fn open(&mut self) -> Option<WindowDraw> {
        let (renderer, again) = match self.made.try_recv() {
            Ok(made) => made,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                // (Its thread ended without it: made here, the picture waiting this once.)
                eprintln!("[app] the drawing's thread ended without it: made here");
                let (resources, sight) = Renderer::parts(&self.gpu, Some(&self.data));
                (Renderer::with(self.gpu.clone(), resources, sight, false), Again::new(&self.gpu, WINDOW_FORMAT))
            }
        };
        eprintln!("[app] the drawing made {:.2} s after the card opened -> prelazim u Window::Open!", self.opened.elapsed().as_secs_f64());
        let mut d = WindowDraw::opened(renderer, again, self.layer.clone(), self.drawable.take(), self.two.clone(), &self.data);
        if let Some(setup) = self.setup.take() {
            setup(&mut d);
        }
        Some(d)
    }

    /// A black picture into the coming drawable (no pipeline: the pass clears it), presented.
    fn draw_black(&mut self) {
        let Some(drawable) = self.drawable.take().or_else(|| self.layer.next_drawable().map(ToOwned::to_owned)) else {
            return;
        };
        let (_texture, view) = drawable_view(&self.gpu, &drawable);
        let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("black") });
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("black"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        }));
        self.gpu.queue.submit([encoder.finish()]);
        present(&self.gpu, &drawable);
    }
}

/// The window's drawing: opening (`Opening`), then open.
enum Window {
    Opening(Opening),
    Open(Box<WindowDraw>),
}

impl Draw for Window {
    fn handed_over(&mut self, frame: &engine::scene::Frame) {
        if let Window::Open(d) = self {
            d.handed_over(frame);
        }
    }

    /// While opening, the game held (its first step's picture not handed over); open the moment the renderer is made.
    fn ready_for(&mut self, frame: &engine::scene::Frame) -> bool {
        if let Window::Opening(o) = self {
            let Some(d) = o.open() else { return false };
            *self = Window::Open(Box::new(d));
        }
        match self {
            Window::Open(d) => d.ready_for(frame),
            Window::Opening(_) => false,
        }
    }

    fn draw(&mut self, picture: Picture<'_>) {
        if let Window::Opening(o) = self {
            if let Some(d) = o.open() {
                *self = Window::Open(Box::new(d));
            }
        }
        match self {
            Window::Opening(o) => o.draw_black(),
            Window::Open(d) => d.draw(picture),
        }
    }
}

impl LayerDraw for Window {
    fn drawable(&mut self, drawable: plat::Drawable) {
        match self {
            Window::Opening(o) => {
                // SAFETY: the link's CAMetalDrawable, retained here until it is presented or let go.
                let raw = std::ptr::from_ref(&*drawable).cast_mut().cast::<metal::MTLDrawable>();
                o.drawable = Some(unsafe { metal::MetalDrawableRef::from_ptr(raw.cast()) }.to_owned());
            }
            Window::Open(d) => d.drawable(drawable),
        }
    }
}

/// The drawable's texture as the card's, and its view (the layer's format, the drawable's size).
fn drawable_view(gpu: &Gpu, drawable: &metal::MetalDrawableRef) -> (wgpu::Texture, wgpu::TextureView) {
    let raw = drawable.texture().to_owned();
    let (width, height) = (raw.width() as u32, raw.height() as u32);
    // SAFETY: the drawable's texture, 2D, one layer and level, in the layer's format; it lives until presented.
    let hal = unsafe {
        wgpu::hal::metal::Device::texture_from_raw(raw, WINDOW_FORMAT, metal::MTLTextureType::D2, 1, 1, wgpu::hal::CopyExtent { width, height, depth: 1 })
    };
    // SAFETY: the texture was made by the same graphics card's layer and is initialised by the drawing.
    let texture = unsafe {
        gpu.device.create_texture_from_hal::<wgpu::hal::api::Metal>(
            hal,
            &wgpu::TextureDescriptor {
                label: Some("the window's picture"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: WINDOW_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            },
        )
    };
    let view = texture.create_view(&Default::default());
    (texture, view)
}

/// `drawable` presented on the card's queue after what was submitted (the queue keeps the order), as wgpu presents its
/// own.
fn present(gpu: &Gpu, drawable: &metal::MetalDrawableRef) {
    // SAFETY: the card's Metal queue, used on this thread while no other submission is made.
    unsafe {
        gpu.queue.as_hal::<wgpu::hal::api::Metal, _, _>(|queue| {
            if let Some(queue) = queue {
                let queue = queue.as_raw().lock();
                let buffer = queue.new_command_buffer();
                buffer.present_drawable(drawable);
                buffer.commit();
            }
        });
    }
}

impl Draw for WindowDraw {
    /// What the step asked of its picture, asked of the step's own scene, of the game's own screen pixel (whatever the
    /// window's size; never waiting for a record: the window's pictures draw what is in).
    fn handed_over(&mut self, frame: &engine::scene::Frame) {
        self.renderer.ask(frame);
    }

    /// Play's first scene (and the first after a Graphics setting changed) once every program it can ask is made: the
    /// game holds on its own last picture until then, the picture's thread never waiting (gpu `Renderer::ready_for`).
    /// A settings page is not play and is never held, play's last picture shown behind it too (Show the game): its rows
    /// answer at once, and its picture is drawn with what is made (the look last drawn until the new look's pipelines
    /// are made, the general pipelines until the fitted ones are, the same picture); play's first scene after it waits
    /// as any. (Held there, a row changed with the game shown stopped the page until every program was made.)
    fn ready_for(&mut self, frame: &engine::scene::Frame) -> bool {
        let (page, calm) = {
            let two = self.two.borrow();
            (two.settings_page, two.calm)
        };
        // (The step just run may have left the title or the Options for play: no more sets asked behind them.)
        self.renderer.set_quiet(calm);
        if page {
            return true;
        }
        self.renderer.ready_for(frame)
    }

    fn draw(&mut self, picture: Picture<'_>) {
        let Some(drawable) = self.take_drawable() else {
            eprintln!("[app] no picture this time: the window gave no drawable");
            return;
        };
        let raw = drawable.texture().to_owned();
        let (width, height) = (raw.width() as u32, raw.height() as u32);
        if self.logged_size != Some([width, height]) {
            self.logged_size = Some([width, height]);
            eprintln!("[app] the picture: the window's own {width}x{height} pixels");
        }
        {
            let mut two = self.two.borrow_mut();
            self.renderer.sync_textures(&mut two.textures);
            self.renderer.set_brightness_level(two.brightness_level);
            self.renderer.set_black_level(two.black_level);
            self.renderer.set_picture(two.picture);
            // The Lighting row (Original | Per-pixel) and the Grounding row (Off | Original | Contact) as the Graphics page (or SH Studio's
            // save) left them, with the file's numbers as SH Studio last saved them, from this picture on.
            if let Some(file) = two.looks_file.take() {
                self.looks_file = file;
                self.game_looks = None;
            }
            let rows = (two.picture.lighting, two.picture.light_way, two.picture.grounding.then_some(two.picture.ground_way));
            if self.game_looks != Some(rows) {
                self.game_looks = Some(rows);
                self.renderer.set_looks(self.looks_file.in_game(rows.0, rows.1, rows.2));
                eprintln!("[looks] per-pixel lighting {}, grounding {}", if rows.0 { rows.1.name() } else { "off" }, rows.2.map_or("off", |way| way.name()));
            }
            // The window's side bars (the readout stands in one): the picture is laid by the window's own width, so
            // they never move or resize it (gpu::picture `placed`). As the window last said it holds them; said no
            // more, the last ones stand until a picture of another size comes (one more of the wider window can).
            match self.asks.as_ref().and_then(|a| a.bars_held()) {
                Some(held) if self.bars[0] != Some(held) => self.bars = [Some(held), self.bars[0]],
                Some(_) => {}
                None => self.bars = [self.bars[0].filter(|b| b.0 == [width, height]), None],
            }
            // (Those said for this picture's own size: a picture of any other size is laid as ever.)
            let bars = self.bars.iter().flatten().copied().find(|b| b.0 == [width, height]);
            self.renderer.set_side_bars(bars);
            two.screen_lines = gpu::camera::fitted(gpu::picture::own_width([width, height], bars), height).height as u32;
            two.screen_size = [gpu::picture::own_width([width, height], bars), height];
            // The X note over the finished picture, at the window's own pixels.
            let note = two.note;
            let overlay = two.note_draw.overlay(note, width, height);
            self.renderer.set_overlay(overlay);
            // The readout beside the picture, as its row is: its numbers read and drawn on its own thread, the newest
            // taken here without waiting (Off: none, and nothing of it runs).
            // It stands in the bar beside the picture as the picture is really laid with the settings in force (found
            // again only when they, the window's size or its bars change), sized in points of the screen the window
            // is on now, its rate by each picture's own time; where no bar has room for it, none, and the game is told.
            let beside = if two.readout == engine::window::Readout::Off {
                [0, 0]
            } else {
                let key = (two.picture, [width, height], bars);
                match self.beside {
                    Some((found_for, beside)) if found_for == key => beside,
                    _ => {
                        let beside = gpu::picture::columns(&key.0, key.1, key.2);
                        self.beside = Some((key, beside));
                        // (Said once for each: where play's picture is laid, to check the bars against in a log.)
                        let (area, placing) = gpu::picture::placed(&key.0, key.1, key.2, [gpu::picture::GAME_COLUMNS, gpu::picture::GAME_LINES]);
                        let [x, y, w, h] = placing.laid.unwrap_or([area.x, area.y, area.width, area.height].map(|v| v as u32));
                        let own = gpu::picture::own_width(key.1, key.2);
                        eprintln!("[readout] the window's {width}x{height} pixels (its own width {own}): play's picture {w}x{h} at {x},{y}; every screen's on columns {}..{}", beside[0], beside[1]);
                        beside
                    }
                }
            };
            let unit = self.asks.as_ref().map_or(0.0, |a| a.scale()) as f32;
            #[cfg(target_os = "macos")]
            {
                self.renderer.set_readout(self.readout.shown(two.readout, two.readout_side, [width, height], unit, beside, picture.show_at));
                two.readout_no_room = self.readout.no_room();
            }
            // SH Studio's saves of the fires and of HDR's profiles, from this picture on.
            if let Some(flames) = two.flames.take() {
                self.renderer.set_flames(flames);
            }
            if let Some(looks) = two.hdr_looks.take()
                && let Some(hdr) = &mut self.hdr
            {
                hdr.looks = looks;
                hdr.new_looks = true;
            }
            if let Some(hdr) = &mut self.hdr {
                two.hdr_screen = hdr.before_picture(&mut self.renderer, two.hdr, two.black_level.on);
            }
            // The Brightness screen's small pictures' renderer, made on a thread of its own once the Options open
            // (previews.rs), with HDR's drawing and the looks as this picture has them: never on this thread.
            if two.settings_page && self.previews.wants_renderer() {
                let hdr = self.hdr.as_ref().is_some_and(|h| h.shown.is_some());
                self.previews.make_renderer(self.renderer.gpu(), WINDOW_FORMAT, hdr, self.looks_file.in_game(rows.0, rows.1, rows.2));
            }
            // Every refresh shows a picture (the owner, Nov 29: the screen's rate on every screen, as his Remaster). The
            // picture on screen again (the renderer would draw it bit for bit: gpu `Renderer::repeats`) is not drawn
            // again: the held picture is laid on the drawable (gpu::again).
            self.pictures.0 += 1;
            let again = self.renderer.repeats(picture.frames, picture.t, Some(&two.shown), [width, height], WINDOW_FORMAT);
            self.pictures.1 += u64::from(again);
            let way = self.again.way(self.renderer.gpu(), again, [width, height]);
            let (_texture, view) = drawable_view(self.renderer.gpu(), &drawable);
            let output = Output { view: &view, format: WINDOW_FORMAT, width, height };
            // Up front, once the pictures' own settings asked their sets: on this build's first start on this Mac,
            // every setting a switch gives asked besides, under the preparing words (`every_setting`); on any other
            // start, and whenever a setting changes, those not made yet are made behind the title and the Options,
            // the changed row's neighbours first, holding nothing. (What a first start holds for: `FIRST_START_HOLDS`.)
            let now = (two.picture, two.black_level, two.hdr);
            let changed = self.last_settings.is_some_and(|last| programs_settings(last) != programs_settings(now));
            if let Some(keep) = prepare_all()
                && self.renderer.prepared_yet()
                && (!self.every_asked || (changed && !keep))
            {
                let room = self.hdr.as_ref().map(|h| {
                    let (now, most) = plat::headroom(h.view);
                    (&h.looks, now, most)
                });
                // (The Graphics page's row that changed; none for a switch on the Brightness screen, the picture as it was.)
                let near = self.last_settings.filter(|last| changed && last.0 != now.0).and_then(|last| game::screens::changed_row(&last.0, &now.0, two.screen_lines));
                let every = every_setting_near(&two, room, &self.looks_file, near);
                let prepared = &self.prepared;
                if !self.every_asked && (keep || (prepared.first_start && first_start_holds() == FirstStartHolds::OneSwitchAway)) {
                    self.renderer.prepare_also(&every, [width, height], WINDOW_FORMAT, keep, |s| !keep && prepared.made_before(s));
                } else {
                    self.renderer.prepare_behind(&every, [width, height], WINDOW_FORMAT, |s| prepared.made_before(s));
                }
                self.every_asked = true;
                // Every other mix the menus reach is made behind the title and the Options as well, after those, nearest
                // to these settings first: walked from here, a few mixes each picture (`Mixes`). From carried programs
                // only (`Renderer::further_behind`): where those are not used the walk never begins, and it ends for
                // the run once a batch of its mixes had to make a stage the old way; the game then prepares the
                // settings in force and those one switch away, as before the carried programs, nothing more.
                self.mixes = (!keep).then(|| Mixes::from(now, two.screen_lines));
            }
            self.last_settings = Some(now);
            self.renderer.set_quiet(two.calm);
            if two.calm
                && self.mixes.as_ref().is_some_and(|m| !m.done())
                && self.renderer.further_behind()
                && let Some(mixes) = self.mixes.as_mut()
            {
                let room = self.hdr.as_ref().map(|h| {
                    let (now, most) = plat::headroom(h.view);
                    (&h.looks, now, most)
                });
                let renderer = &self.renderer;
                let more = mixes.on(MIXES_EACH_PICTURE, room, &self.looks_file, |s| renderer.sets_of(s, [width, height], WINDOW_FORMAT));
                if !more.is_empty() {
                    let prepared = &self.prepared;
                    self.renderer.prepare_behind_more(&more, [width, height], WINDOW_FORMAT, |s| prepared.made_before(s));
                }
                if mixes.done() {
                    eprintln!(
                        "[prepared] every mix of settings the menus reach: {} looked at, {} distinct sets of programs; {} settings wait to be made behind the title and the Options",
                        mixes.looked,
                        mixes.distinct(),
                        self.renderer.waiting_behind()
                    );
                }
            }
            // The programs being made, for the game: its preparing words (the title's on a first start, the Options' on
            // the way out to play), and whether any is being made at all (the Options waits for them before play).
            (two.preparing, two.preparing_first) = self.prepared.preparing(&mut self.renderer);
            two.making = self.renderer.making();
            two.programs_made = programs_made();
            let made = self.renderer.made_besides();
            if !made.is_empty() {
                self.prepared.record(&made);
            }
            match way {
                Way::Shown => self.again.show(self.renderer.gpu(), &output),
                Way::Drawn => {
                    self.renderer.draw_coming(Some(&two.shown), &output);
                    self.previews.draw(&self.renderer, &two.shown, &output);
                }
                Way::Held(held) => {
                    let into = Output { view: &held, format: WINDOW_FORMAT, width, height };
                    self.renderer.draw_coming(Some(&two.shown), &into);
                    self.previews.draw(&self.renderer, &two.shown, &into);
                    self.again.show(self.renderer.gpu(), &output);
                }
            }
        }
        // Presented on the renderer's queue after its drawing (the queue keeps the order), as wgpu presents its own.
        present(self.renderer.gpu(), &drawable);
    }
}

/// What this Mac made before: a line for each settings whose programs were all made (renderer `preparing`), with the
/// app's build and the Mac's system build, in a file kept beside the Mac's shader store for this app (the user's cache
/// folder under the app's bundle id), so it goes when the store goes; a system update or a new build makes it
/// another line. With no such folder (the app not started as an app), none: the words show whenever programs are made.
struct Prepared {
    file: Option<std::path::PathBuf>,
    lines: Vec<String>,
    stamp: String,
    /// This build made nothing on this Mac yet (no line of its own): its first start, every setting made under the
    /// preparing words.
    first_start: bool,
    /// How many of the settings asked were taken in (`preparing`), and those not written down yet.
    looked_up: usize,
    names: Vec<String>,
    /// The programs play waits for now, being made (`Hold`); none: nothing held.
    hold: Option<Hold>,
    /// No hold has ended yet this run: the start's.
    start: bool,
    /// A first start's preparing may say so (the title's second line): not when the store was started afresh on a
    /// later start (`STORE_AFRESH_LATER`).
    first_line: bool,
    /// When the window opened (for the log).
    opened: std::time::Instant,
}

/// Programs play waits for, being made: since when, how many were made when it began, whether one of its settings was
/// never made on this Mac, the share made as last said (thousandths, never going back), whether the log said it.
struct Hold {
    since: std::time::Instant,
    made: u32,
    unseen: bool,
    share: u32,
    said: bool,
}

/// Programs the record says this Mac made come back from its store in a moment (about 1.5 s for one settings'). Held
/// longer than this, the store did not keep them and they are being made again: the game says so, whatever the record.
const FROM_STORE: std::time::Duration = std::time::Duration::from_secs(2);

/// The Mac's store of an app's made programs keeps no more once its first-stage file reaches about 1.33 GB (measured,
/// docs/notes/prepare-all.md: 1,327 MB): programs made after that are made again at every start. So the store is
/// started afresh, with the record, before the card opens: at a build's first start when what is there leaves no room
/// for that build's own (`ROOM`: every setting's take about 0.4 GB of first-stage programs), and at any start once
/// it is all but full (`FULL`).
const STORE_ROOM: u64 = 800 << 20;
const STORE_FULL: u64 = 1150 << 20;
/// The same guard for the store's second-stage file (`functions.data`). With the carried programs nothing goes into
/// the first-stage file: every mix of settings made is 541 MB of second-stage programs (docs/notes/instant-switch.md),
/// and each build whose shaders changed adds its own. Apple publishes no limit for either file (Dec 3: the Metal
/// documentation and its talks name none; the Metal framework itself has a setting for the store's size,
/// MTL_SHADER_CACHE_SIZE), and what the Mac does when this file is full was not measured: it is taken to do as with the
/// first-stage file (keep no more). The largest second-stage file seen on the owner's Mac is 1,062 MB (the headless
/// runs' store, Dec 3), so the file is known to hold that much: all but full is taken below it. Raise it only on a
/// measurement of where this file stops.
const STORE_FULL_SECOND: u64 = 1000 << 20;
/// What one build's own programs take of the second-stage file once its walk has made every mix of settings behind
/// the menus: 541 to 562 MB (docs/notes/instant-switch.md, the Dec 4 review's finding 7), the largest taken. A build
/// whose programs file differs from the one the store was filled with adds this much, so at its first start the store
/// is started afresh when the file holds more than `STORE_FULL_SECOND` less this (not at a later start, under a second
/// hold of the title).
const STORE_OWN_SECOND: u64 = 562 << 20;

/// This app's folder in the user's cache folder (the Mac's shader store for it, `com.apple.metal`, and the record
/// `prepared.txt`); none when not started as an app. The id is the app's own (its bundle's Info.plist, beside its
/// program), never the `__CFBundleIdentifier` it was handed: a program started from a terminal is handed the
/// terminal's (Ghostty's, seen Dec 4), and the guard would then clear the terminal's own store.
fn store_folder() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let plist = std::fs::read_to_string(exe.parent()?.parent()?.join("Info.plist")).ok()?;
    let bundle = plist.split("<key>CFBundleIdentifier</key>").nth(1)?.split("<string>").nth(1)?.split('<').next()?.trim();
    if bundle.is_empty() {
        return None;
    }
    Some(std::path::PathBuf::from(std::env::var_os("TMPDIR")?).parent()?.join("C").join(bundle))
}

/// The app's version as its bundle carries it: Info.plist's CFBundleShortVersionString, a number (major.minor, e.g.
/// 1.0, from app/macos/VERSION, written once as the app is made: tools/stamp-version.sh), as major and minor. None
/// outside a made app or with no version in it.
fn app_version() -> Option<(u16, u16)> {
    let exe = std::env::current_exe().ok()?;
    let plist = std::fs::read_to_string(exe.parent()?.parent()?.join("Info.plist")).ok()?;
    let value = plist.split("<key>CFBundleShortVersionString</key>").nth(1)?.split("<string>").nth(1)?.split('<').next()?;
    let mut parts = value.trim().split('.').map(|p| p.parse::<u16>().ok());
    let version = match (parts.next(), parts.next(), parts.next()) {
        (Some(Some(major)), Some(Some(minor)), None) => Some((major, minor)),
        _ => None,
    };
    eprintln!("[app] version {}", version.map_or_else(|| format!("{value:?}: not a number like 1.0, not shown"), |(major, minor)| format!("{major}.{minor}")));
    version
}

/// How this Mac's drawing programs were made so far, from the programs file's count of each program's first compile
/// stage (gpu::programs): every one loaded from it, some (the rest made on this Mac), or none (no programs file, or
/// this Mac loaded none of it: all made on this Mac). None: nothing asked of the file yet.
fn programs_made() -> Option<game::ProgramsMade> {
    if !gpu::programs::reading() {
        return Some(game::ProgramsMade::OnThisMac);
    }
    let [loaded, not_held, not_loaded] = gpu::programs::counts();
    match (loaded, not_held + not_loaded) {
        (0, 0) => None,
        (0, _) => Some(game::ProgramsMade::OnThisMac),
        (_, 0) => Some(game::ProgramsMade::Carried),
        _ => Some(game::ProgramsMade::Partly),
    }
}

/// The programs file this app carries (gpu::programs, named as main.rs names it), known by its index (every program's
/// key, made from its text, and its place and lengths): none with no whole programs file.
fn programs_identity() -> Option<u64> {
    let exe = std::env::current_exe().ok()?;
    gpu::programs::identity(&exe.parent()?.join("../Resources/programs.pack"))
}

/// The app's build (its program's size and date) and the Mac's system build: what the record's lines begin with.
fn build_stamp() -> String {
    let build = std::env::current_exe().ok().and_then(|e| std::fs::metadata(e).ok()).map(|m| {
        let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        format!("{}-{modified}", m.len())
    });
    let system = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
        .ok()
        .and_then(|t| t.split("<key>ProductBuildVersion</key>").nth(1).and_then(|r| r.split("<string>").nth(1)).and_then(|r| r.split('<').next()).map(str::to_string));
    format!("{} {}", build.unwrap_or_default(), system.unwrap_or_default())
}

/// The store's guard (`STORE_ROOM`, `STORE_FULL`, `STORE_FULL_SECOND`, `STORE_OWN_SECOND`), before the card opens: the
/// Mac's store of this app's made programs in `folder` and the record beside it removed when the store's largest
/// first-stage file (`libraries.data`) or its largest second-stage file (`functions.data`: where the programs go whose
/// first stage the programs file carries) is past its limit for this start (a first start of the build `stamp`: `room`,
/// or the file's own `full` where that is less, and for the second-stage file `full` less `own` where the store was
/// filled with another programs file than this build's, `programs`; else its `full`: the first stage's, the second's).
/// The programs file the store is filled with is kept beside it (`programs.txt`, written at each start; none: not known,
/// as on every Mac before it was kept, and the rule as before). The next preparing makes this build's programs into a
/// fresh store, under the preparing words. What was there (the first stage's file, the second's), whether it was
/// removed, and whether the record named this build (a start that is not its first here).
fn guard_store(folder: &Path, stamp: &str, programs: Option<u64>, room: u64, full: [u64; 2], own: u64) -> ([u64; 2], bool, bool) {
    let store = folder.join("com.apple.metal");
    // (Each stage's file is in a folder of its own: the first's named by the compiler's build, the second's by the card.)
    let largest = |name: &str| {
        std::fs::read_dir(&store).map(|d| d.flatten().filter_map(|e| std::fs::metadata(e.path().join(name)).ok()).map(|m| m.len()).max().unwrap_or(0)).unwrap_or(0)
    };
    let sizes = [largest("libraries.data"), largest("functions.data")];
    let record = folder.join("prepared.txt");
    let known = std::fs::read_to_string(&record).is_ok_and(|t| t.lines().any(|l| l.starts_with(&format!("{stamp} "))));
    let kept = folder.join("programs.txt");
    let filled_with = std::fs::read_to_string(&kept).ok().and_then(|t| u64::from_str_radix(t.trim(), 16).ok());
    let other_programs = matches!((filled_with, programs), (Some(was), Some(now)) if was != now);
    let limit = |stage: usize| match (known, stage) {
        (true, _) => full[stage],
        (false, 1) if other_programs => room.min(full[1].saturating_sub(own)),
        (false, _) => room.min(full[stage]),
    };
    let removed = !(sizes[0] <= limit(0) && sizes[1] <= limit(1)) && std::fs::remove_dir_all(&store).is_ok();
    if removed {
        let _ = std::fs::remove_file(&record);
    }
    // (From this start the store is filled with this build's programs file.)
    match programs {
        Some(now) => drop(std::fs::create_dir_all(folder).and_then(|_| std::fs::write(&kept, format!("{now:016x}\n")))),
        None => drop(std::fs::remove_file(&kept)),
    }
    (sizes, removed, known)
}

/// The store's guard started the store afresh at this start, which is not this build's first on the Mac (`guard_store`,
/// set before the card opens): every setting is prepared again under the title's words, without their second line,
/// "First start only" (it is not one).
static STORE_AFRESH_LATER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Prepared {
    fn open() -> Prepared {
        let file = store_folder().map(|f| f.join("prepared.txt"));
        let lines: Vec<String> = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
        let stamp = build_stamp();
        let first_start = !lines.iter().any(|l| l.starts_with(&format!("{stamp} ")));
        eprintln!(
            "[prepared] {} ({} settings made before{})",
            file.as_ref().map_or("no shader store folder: the words whenever programs are made".into(), |f| f.display().to_string()),
            lines.len(),
            if first_start { "; this build's first start here" } else { "" }
        );
        let first_line = !STORE_AFRESH_LATER.load(std::sync::atomic::Ordering::Relaxed);
        Prepared { file, lines, stamp, first_start, looked_up: 0, names: Vec::new(), hold: None, start: true, first_line, opened: std::time::Instant::now() }
    }

    /// The settings `made` (as `Renderer::preparing` names them) written down as made on this Mac; how many were new.
    fn record(&mut self, made: &[String]) -> usize {
        let before = self.lines.len();
        for s in made {
            let line = format!("{} {s}", self.stamp);
            if !self.lines.contains(&line) {
                self.lines.push(line);
            }
        }
        let new = self.lines.len() - before;
        if new > 0
            && let Some(f) = &self.file
        {
            let written = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(f, self.lines.join("\n") + "\n"));
            eprintln!("[prepared] {new} settings made: {}", written.map_or_else(|e| format!("not written down ({e})"), |_| "written down".into()));
        }
        new
    }

    /// Whether this Mac made every program of the settings `settings` (as `Renderer::preparing` names them) before.
    fn made_before(&self, settings: &str) -> bool {
        self.lines.contains(&format!("{} {settings}", self.stamp))
    }

    /// The game's word this picture (`game::World::preparing`): the share made, as thousandths of 1000, while programs
    /// play waits for are being made (`Renderer::held`) for settings this Mac never made all of, or the record says
    /// it made yet they did not come back from its store in a moment (`FROM_STORE`); 0 of 0 before the first picture
    /// asks; none while nothing is held (programs made behind the title and the Options hold nothing), and while
    /// what is held was made before (from the Mac's store in a moment). With it, whether this is a first start's
    /// preparing (the title's second line; never after the store was started afresh on a later start). Once nothing is
    /// held, every settings asked is written down as made.
    fn preparing(&mut self, renderer: &mut Renderer) -> (Option<(u32, u32)>, bool) {
        let Some((made, asked, settings)) = renderer.preparing() else {
            return (None, false);
        };
        let new: Vec<String> = settings[self.looked_up.min(settings.len())..].to_vec();
        self.looked_up = settings.len();
        let (yet, held) = (renderer.prepared_yet(), renderer.held());
        self.word(made, asked, new, yet, held, std::time::Instant::now())
    }

    /// `preparing`'s word at the time `now`, from what the renderer says: the programs `made` of those `asked`, the
    /// settings asked since last time (`new`), whether a picture asked any `yet`, and whether play waits for some now
    /// (`held`).
    fn word(&mut self, made: u32, asked: u32, new: Vec<String>, yet: bool, held: bool, now: std::time::Instant) -> (Option<(u32, u32)>, bool) {
        if !yet {
            return (Some((0, 0)), self.first_line);
        }
        if !held {
            self.names.extend(new);
            let names = std::mem::take(&mut self.names);
            let written = self.record(&names);
            if let Some(hold) = self.hold.take() {
                self.start = false;
                if hold.said {
                    eprintln!("[prepared] every program made {:.2} s after the window opened ({asked} programs), held {:.2} s; {written} settings new", self.opened.elapsed().as_secs_f64(), now.duration_since(hold.since).as_secs_f64());
                }
            }
            return (None, false);
        }
        let hold = self.hold.get_or_insert_with(|| Hold { since: now, made, unseen: false, share: 0, said: false });
        for s in &new {
            hold.unseen |= !self.lines.contains(&format!("{} {s}", self.stamp));
        }
        self.names.extend(new);
        if !hold.unseen && now.duration_since(hold.since) < FROM_STORE {
            return (None, false);
        }
        if !hold.said {
            hold.said = true;
            eprintln!(
                "[prepared] programs being made from {:.2} s after the window opened: {made} of {asked}{}",
                self.opened.elapsed().as_secs_f64(),
                if hold.unseen { "" } else { " (made before by the record, yet not back from the Mac's store in time)" }
            );
        }
        let (done, all) = (made.saturating_sub(hold.made), asked.saturating_sub(hold.made).max(1));
        hold.share = hold.share.max((u64::from(done) * 1000 / u64::from(all)) as u32).min(999);
        (Some((hold.share, 1000)), self.start && hold.unseen && self.first_line)
    }
}

impl Drop for WindowDraw {
    fn drop(&mut self) {
        let (all, again) = self.pictures;
        let (shown, held) = (self.again.shown, self.again.drawn_held);
        eprintln!("[app] {again} of {all} pictures were the one on screen again: {shown} shown from the held picture, not drawn ({held} drawn into it)");
    }
}

impl LayerDraw for WindowDraw {
    fn drawable(&mut self, drawable: plat::Drawable) {
        // SAFETY: the link's CAMetalDrawable, retained here until it is presented or let go.
        let raw = std::ptr::from_ref(&*drawable).cast_mut().cast::<metal::MTLDrawable>();
        self.drawable = Some(unsafe { metal::MetalDrawableRef::from_ptr(raw.cast()) }.to_owned());
    }
}

/// No drawing (the card would not open): the game still runs and is heard.
struct NoDraw;

impl Draw for NoDraw {
    fn draw(&mut self, _picture: Picture<'_>) {}
}

impl LayerDraw for NoDraw {}

#[cfg(test)]
mod tests {
    use super::*;

    /// With HDR in use, every setting one switch gives is read with room above white, whatever the screen gives at that
    /// moment (it gives none until a picture has asked for it, and none while HDR is off): the room now 1.0 or 4.0, the
    /// same settings. On a screen that can show none, none.
    #[test]
    fn hdr_settings_are_prepared_with_room_whatever_the_screen_gives_now() {
        let (hdr_looks, looks) = (engine::hdr::Looks::default(), engine::looks::Looks::default());
        let lit = engine::hdr::Hdr { profile: engine::hdr::Profile::LitRoom, ..Default::default() };
        let now = (gpu::picture::Picture::default(), gpu::BlackLevel::default(), lit);
        let rooms = |every: &[gpu::renderer::Settings]| -> Vec<(String, bool)> { every.iter().map(|s| (s.label.clone(), s.hdr.as_ref().is_some_and(|h| h.headroom > 1.0))).collect() };
        let at_start = rooms(&every_setting_of(now, 1696, Some((&hdr_looks, 1.0, 4.0)), &looks, None));
        let later = rooms(&every_setting_of(now, 1696, Some((&hdr_looks, 4.0, 4.0)), &looks, None));
        assert_eq!(at_start, later, "the room the screen gives now changes nothing");
        for (label, room) in &at_start {
            let off = label == "Black Level off" || label.eq_ignore_ascii_case("HDR off");
            assert_eq!(*room, !off, "{label}: HDR's planes exactly where HDR is in use");
        }
        assert!(at_start.iter().any(|(l, _)| l.eq_ignore_ascii_case("HDR off")) && at_start.len() > 10, "{at_start:?}");
        // Started with HDR off: the switch to each profile is prepared with HDR's planes too.
        let off = (now.0, now.1, engine::hdr::Hdr::default());
        let from_off = rooms(&every_setting_of(off, 1696, Some((&hdr_looks, 1.0, 4.0)), &looks, None));
        assert_eq!(from_off.iter().filter(|(_, room)| *room).count(), 2, "HDR Dark room and HDR Lit room: {from_off:?}");
        // A screen with no room above white: never.
        assert!(rooms(&every_setting_of(now, 1696, Some((&hdr_looks, 1.0, 1.0)), &looks, None)).iter().all(|(_, room)| !room));
    }

    /// The Brightness screen's two sliders pick no program: a tick of COLOR or of HDR PEAK is no change of the settings
    /// the programs are made for (the settings one switch away are not read again, those waiting behind are left), and
    /// every setting one switch away has HDR's planes exactly where it had; a switch of any row is one.
    #[test]
    fn the_sliders_ask_for_no_settings_again() {
        let (hdr_looks, looks) = (engine::hdr::Looks::default(), engine::looks::Looks::default());
        let lit = engine::hdr::Hdr { profile: engine::hdr::Profile::LitRoom, ..Default::default() };
        let now = (gpu::picture::Picture::default(), gpu::BlackLevel::default(), lit);
        let rooms = |every: &[gpu::renderer::Settings]| -> Vec<(String, bool)> { every.iter().map(|s| (s.label.clone(), s.hdr.as_ref().is_some_and(|h| h.headroom > 1.0))).collect() };
        let before = rooms(&every_setting_of(now, 1696, Some((&hdr_looks, 4.0, 16.0)), &looks, None));
        for peak in [400u16, 600, 1000, 1600, 2400, 4000] {
            for colour in [None, Some(-50), Some(0), Some(100)] {
                let mut colours = [None; 8];
                colours[3] = colour;
                let ticked = (now.0, gpu::BlackLevel { colours, ..now.1 }, engine::hdr::Hdr { peak, ..lit });
                assert!(programs_settings(ticked) == programs_settings(now), "HDR PEAK {peak}, COLOR {colour:?}");
                assert_eq!(rooms(&every_setting_of(ticked, 1696, Some((&hdr_looks, 4.0, 16.0)), &looks, None)), before, "HDR PEAK {peak}, COLOR {colour:?}");
            }
        }
        let switches = [
            (gpu::picture::Picture { grounding: !now.0.grounding, ..now.0 }, now.1, now.2),
            (now.0, gpu::BlackLevel { on: !now.1.on, ..now.1 }, now.2),
            (now.0, gpu::BlackLevel { lit_places: !now.1.lit_places, ..now.1 }, now.2),
            (now.0, now.1, engine::hdr::Hdr { profile: engine::hdr::Profile::DarkRoom, ..lit }),
        ];
        for (i, s) in switches.into_iter().enumerate() {
            assert!(programs_settings(s) != programs_settings(now), "switch {i}");
        }
    }

    /// The walk of every mix (`Mixes`), with sets told by three of the settings (Lighting on, Grounding on, Black Level
    /// on: 8 sets): every one found, the nearest first (the settings in force, those one switch away, then two, three),
    /// each handed on once, by far fewer looks than there are mixes; a few mixes at a time gives the same.
    #[test]
    fn every_mix_is_walked_nearest_first_and_each_set_handed_on_once() {
        let (hdr_looks, looks) = (engine::hdr::Looks::default(), engine::looks::Looks::default());
        let now: Mix = (gpu::picture::Picture::default(), gpu::BlackLevel::default(), engine::hdr::Hdr::default());
        let sets_of = |s: &gpu::renderer::Settings| vec![u64::from(s.picture.lighting) | u64::from(s.picture.grounding) << 1 | u64::from(s.black_level.on) << 2];
        let hdr = Some((&hdr_looks, 1.0, 4.0));
        let mut whole = Mixes::from(now, 1696);
        let all = whole.on(usize::MAX, hdr, &looks, sets_of);
        assert!(whole.done());
        assert_eq!((all.len(), whole.distinct(), whole.handed), (8, 8, 8));
        let away: Vec<u32> = all.iter().map(|s| s.label.split(" away").next().and_then(|n| n.parse().ok()).unwrap_or(0)).collect();
        assert!(away.windows(2).all(|w| w[0] <= w[1]) && away[0] == 0 && away[1] == 1, "nearest first: {:?}", all.iter().map(|s| &s.label).collect::<Vec<_>>());
        assert_eq!(all[0].label, "in force");
        // Those one switch away are among today's one switch away.
        let one: Vec<Mix> = one_switch_from(now, 1696, None).into_iter().map(|(_, m)| m).collect();
        for s in all.iter().zip(&away).filter(|(_, a)| **a == 1).map(|(s, _)| s) {
            assert!(one.iter().any(|m| m.0 == s.picture && m.1 == s.black_level), "{}", s.label);
        }
        assert!(whole.looked < 2000, "{} mixes looked at", whole.looked);
        // A few at a time: the same settings in the same order.
        let mut slow = Mixes::from(now, 1696);
        let mut labels = Vec::new();
        while !slow.done() {
            labels.extend(slow.on(5, hdr, &looks, sets_of).into_iter().map(|s| s.label));
        }
        assert_eq!(labels, all.iter().map(|s| s.label.clone()).collect::<Vec<_>>());
    }

    /// The game's preparing word, start by start: a build's first start says it with the title's second line until all
    /// is made, then writes the settings down; a later start says nothing while they come back from the Mac's store,
    /// and says it (without "First start only") once that outlasts a moment (the store did not keep them); a setting
    /// never made, changed later, says it too; programs made behind the title and the Options (nothing held) never.
    #[test]
    fn the_preparing_word_start_by_start() {
        let open = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            let first_start = !lines.iter().any(|l| l.starts_with("b s "));
            Prepared { file: None, lines, stamp: "b s".into(), first_start, looked_up: 0, names: Vec::new(), hold: None, start: true, first_line: true, opened: std::time::Instant::now() }
        };
        let t0 = std::time::Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let names = |n: &[&str]| -> Vec<String> { n.iter().map(|s| s.to_string()).collect() };
        // A first start.
        let mut p = open(&["old s A"]);
        assert!(p.first_start);
        assert_eq!(p.word(0, 0, vec![], false, false, at(0)), (Some((0, 0)), true), "nothing asked yet");
        assert_eq!(p.word(0, 100, names(&["A"]), true, true, at(0)), (Some((0, 1000)), true));
        assert_eq!(p.word(50, 1000, names(&["B", "C"]), true, true, at(1)), (Some((50, 1000)), true));
        assert_eq!(p.word(1000, 1000, vec![], true, true, at(200)), (Some((999, 1000)), true), "held until the renderer lets go");
        assert_eq!(p.word(1000, 1000, vec![], true, false, at(201)), (None, false));
        assert_eq!(p.lines, names(&["old s A", "b s A", "b s B", "b s C"]), "written down once nothing is held");
        // Later in that run: programs made behind (nothing held) say nothing; a setting never made says it, not as a first start.
        assert_eq!(p.word(1000, 1200, vec![], true, false, at(300)), (None, false));
        assert_eq!(p.word(1000, 1400, names(&["D"]), true, true, at(301)), (Some((0, 1000)), false));
        assert_eq!(p.word(1200, 1400, vec![], true, true, at(302)), (Some((500, 1000)), false), "the share of this wait's own");
        assert_eq!(p.word(1400, 1400, vec![], true, false, at(303)), (None, false));
        assert!(p.made_before("D"));
        // A setting made before, switched to: from the store, nothing said.
        assert_eq!(p.word(1400, 1600, names(&["B"]), true, true, at(400)), (None, false));
        assert_eq!(p.word(1600, 1600, vec![], true, false, at(401)), (None, false));
        // The store started afresh on a later start: every setting prepared again, said without "First start only".
        let mut p = open(&[]);
        p.first_line = false;
        assert_eq!(p.word(0, 0, vec![], false, false, at(0)), (Some((0, 0)), false));
        assert_eq!(p.word(0, 1000, names(&["A", "B"]), true, true, at(1)), (Some((0, 1000)), false));
        assert_eq!(p.word(100, 1000, vec![], true, true, at(20)), (Some((100, 1000)), false));
        assert_eq!(p.word(1000, 1000, vec![], true, false, at(200)), (None, false));
        // A later start: from the store in a moment, nothing said.
        let mut p = open(&["b s A", "b s B"]);
        assert!(!p.first_start);
        assert_eq!(p.word(0, 100, names(&["A"]), true, true, at(0)), (None, false));
        assert_eq!(p.word(90, 300, names(&["B"]), true, true, at(1)), (None, false));
        assert_eq!(p.word(300, 300, vec![], true, false, at(2)), (None, false));
        // A later start whose programs the store did not keep: said once it outlasts a moment, never wordless.
        let mut p = open(&["b s A"]);
        assert_eq!(p.word(0, 100, names(&["A"]), true, true, at(0)), (None, false));
        assert_eq!(p.word(10, 100, vec![], true, true, at(3)), (Some((100, 1000)), false));
        assert_eq!(p.word(100, 100, vec![], true, false, at(30)), (None, false));
    }

    /// The store's folder is the app's own: a program outside an app started from a terminal, which hands down its own
    /// bundle id in `__CFBundleIdentifier`, has none, so the store's guard never clears the terminal's store.
    #[test]
    fn a_program_started_from_a_terminal_takes_no_store_folder() {
        // SAFETY: no other test reads or sets this variable; std's own lock keeps the environment's calls apart.
        unsafe { std::env::set_var("__CFBundleIdentifier", "com.mitchellh.ghostty") };
        assert_eq!(store_folder(), None, "a test's program is in no app: no store folder, whatever the terminal handed down");
    }

    /// The store's guard: the Mac's store and the record are removed when the store's first-stage file or its
    /// second-stage file (where the programs go whose first stage is carried) leaves no room (a build's first start:
    /// past `room`; a later start: past the file's `full`), and left alone otherwise.
    #[test]
    fn the_store_is_started_afresh_only_when_it_has_no_room() {
        let base = std::env::temp_dir().join(format!("sh-store-guard-{}", std::process::id()));
        // A store with a first-stage file of `first` bytes and a second-stage file of `second` (each in its own folder,
        // as the Mac keeps them; 0: no such file), and the record.
        let make = |name: &str, first: u64, second: u64, record: &str| {
            let folder = base.join(name);
            for (stage, file, bytes) in [("32024", "libraries.data", first), ("16777235_339", "functions.data", second)] {
                let store = folder.join("com.apple.metal").join(stage);
                std::fs::create_dir_all(&store).unwrap();
                if bytes > 0 {
                    std::fs::File::create(store.join(file)).unwrap().set_len(bytes).unwrap();
                }
            }
            std::fs::write(folder.join("prepared.txt"), record).unwrap();
            folder
        };
        let there = |folder: &Path| (folder.join("com.apple.metal").exists(), folder.join("prepared.txt").exists());
        let (room, full, own) = (800, [1150, 1000], 562);
        // This build's first start (the record names another build only).
        let f = make("first-small", 700, 100, "old 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([700, 100], false, false), (true, true)));
        let f = make("first-big", 900, 100, "old 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([900, 100], true, false), (false, false)));
        // A later start of the same build.
        let f = make("later-big", 900, 100, "old 1 Prepared\nnew 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([900, 100], false, true), (true, true)));
        let f = make("later-full", 1200, 100, "new 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([1200, 100], true, true), (false, false)));
        // The carried programs: no first-stage file at all, the second-stage file alone grows. Every mix of one build
        // (541) stays, at its first start and after.
        let f = make("carried-first", 0, 541, "old 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([0, 541], false, false), (true, true)));
        // A build's first start with no room left in the second-stage file for its own.
        let f = make("carried-first-big", 0, 900, "old 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([0, 900], true, false), (false, false)));
        // A later start: left alone up to the second stage's own limit, afresh past it (the first stage's would not
        // have told: 1100 is under 1150).
        let f = make("carried-later", 0, 900, "new 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([0, 900], false, true), (true, true)));
        let f = make("carried-later-full", 300, 1100, "new 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", None, room, full, own), there(&f)), (([300, 1100], true, true), (false, false)));
        // No store yet.
        assert_eq!(guard_store(&base.join("none"), "new 1", None, room, full, own), ([0, 0], false, false));
        // An update whose programs file differs from the one the store was filled with, over the build before's every
        // mix (562): started afresh at its first start, where it holds anyway (its walk then makes its own every mix,
        // 562), and kept at every later start: one hold, not a second (the Dec 4 review, finding 7).
        let (a, b) = (Some(0xA), Some(0xB));
        let filled = |folder: &Path, with: u64| std::fs::write(folder.join("programs.txt"), format!("{with:016x}\n")).unwrap();
        let programs = |folder: &Path| std::fs::read_to_string(folder.join("programs.txt")).ok();
        let f = make("update-first", 0, 562, "old 1 Prepared\n");
        filled(&f, 0xA);
        assert_eq!((guard_store(&f, "new 1", b, room, full, own), there(&f)), (([0, 562], true, false), (false, false)));
        assert_eq!(programs(&f).as_deref(), Some("000000000000000b\n"), "the fresh store is filled with this build's programs");
        let f = make("update-later", 0, 562, "new 1 Prepared\n");
        filled(&f, 0xB);
        assert_eq!((guard_store(&f, "new 1", b, room, full, own), there(&f)), (([0, 562], false, true), (true, true)));
        // An update that carries the same programs file (as 1.1 and 1.2 did): every mix kept, as before.
        let f = make("same-programs", 0, 562, "old 1 Prepared\n");
        filled(&f, 0xA);
        assert_eq!((guard_store(&f, "new 1", a, room, full, own), there(&f)), (([0, 562], false, false), (true, true)));
        // Not known what filled it (every Mac before the file was kept): the rule as before, and it is known from now.
        let f = make("not-known", 0, 562, "old 1 Prepared\n");
        assert_eq!((guard_store(&f, "new 1", b, room, full, own), there(&f)), (([0, 562], false, false), (true, true)));
        assert_eq!(programs(&f).as_deref(), Some("000000000000000b\n"));
        // Another programs file over a store that leaves room for its own: kept.
        let f = make("update-small", 0, 400, "old 1 Prepared\n");
        filled(&f, 0xA);
        assert_eq!(guard_store(&f, "new 1", b, room, full, own), ([0, 400], false, false));
        // A build with no programs file: nothing known kept.
        assert_eq!(guard_store(&f, "new 1", None, room, full, own), ([0, 400], false, false));
        assert_eq!(programs(&f), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
