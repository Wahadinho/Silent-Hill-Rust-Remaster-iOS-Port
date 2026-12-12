// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The movie player (decisions MOVIE-DATA, MOVIE-LOOK, MOVIEFULL): the one player for every movie the game plays, the
//! intro (intro.rs), the opening and the maps' event movies (play_states.rs), as the original plays them all with one.
//! A movie is a video (the owner, Nov 2): its record (records/movies.rs) read when
//! it plays, its frames shown by their show times on the real frames passed since its first frame shown (the clock
//! its sound plays on, never capped: a late frame of ours never leaves the pictures behind the sound), its sound
//! started with that first frame, its pictures read ahead by the player's own stream (engine `Loads::stream`), never
//! as the game's file loads.
//!
//! A playing movie has the screen and runs as its own loop (frame.rs): the state that calls `play_movie` begins it and
//! is held there, inside its tick, while each frame runs only the player (no fade, no sound tasks, no load queue: the
//! game's own loop is stopped while the original's player plays); on the frame it ends the state's function goes on
//! from its call (`play_movie` true) and the tick's rest runs once.
//!
//! The game's rules kept (Version 1 the same: reference/v1/native/src/fmv.rs:209-228 and 282-336): before a movie
//! starts, the game's own frame waits: the file queue's wait (a frame, then the queue looked at once a frame until it
//! is empty, then a frame more), the screen's clear (a frame) and the player's frame before it reads; its stream starts
//! on the frame after them, its first picture shown there (`Start`). No disc drive: a movie starts once the Mac has its
//! record, and nothing of where a drive would have read it is kept. Its sound plays at the input level the game sets,
//! 80 a side. A frame of ours shows the frame whose show time the count reaches, the frame before held until then; a
//! frame with no time is never shown. The movie stops at its last frame (the game's own: the file's block count, less
//! 7 for a movie played whole) or when a frame number falls below the one before (that frame taken, its number the
//! movie's, never shown: the picture shown stays the one before).
//!
//! How it ends (the player's loop, in its order): each frame the picture whose time has come is shown, the
//! controller is read (the skip is the buttons newly down since the movie's read before), the end is checked, then
//! the skip button (START, the game's skip action) or a warm reset stops the movie in that frame, no picture shown
//! after it. Where it stops its sound goes to level 0 and stops. The one rule for its end: the game's player takes a
//! frame once all its sectors are read, so at its last frame its last picture stays until that frame's last sector is
//! read, on the movie's own clock (its record's hold, worked out by the converter from the file); a skip has no hold.
//! Then the game's clear clears the screen to black at the next frame, and its wait for the frame after ends the
//! movie: the skip's press frame, the cleared screen at the next, the caller's state at the one after.
//!
//! The movie plays as a video, at its own frame times: a picture the console showed late (a timing hiccup of the
//! console's) is never matched. Its decoder's lag is not kept either: the original's loop shows, in each pass, the
//! picture it decoded the pass before, and decodes the frame it took the pass before that, so its last picture shown is
//! two frames before the last frame taken (reference/v1/native/src/fmv.rs:282-325); ours shows each frame at its own
//! time, so its last picture is the one just before the last frame, a picture the original decodes but never shows.
//!
//! The picture (MOVIE-LOOK, MOVIEFULL): every frame it plays clears the screen black and shows its 24-bit picture at
//! full colour: one opaque, untinted, undithered draw of solid texels, its whole picture at its own size, its top
//! (224 - its height) / 2 rows down the game's 224-row screen, as the original's screen shows it.

use std::sync::Arc;
use std::time::Duration;

use engine::Services;
use engine::controller::{Buttons, PadFrame};
use engine::draw2d::{Picture, Rect, Screen, TexId};
use engine::loads::{LoadId, Stream};
use engine::mixer::{RecordId, StreamId, StreamPcm, When};
use engine::named::Record;

use crate::records::movies::{MoviePicture, MovieRecord, name_of};
use crate::{GameState, World, fade, files, input, states};

/// The skip action among the 14.
const SKIP: usize = 2;
/// The movie's sound level, a side, of the input's full 128 (the game's 80).
const SOUND_LEVEL: f32 = 80.0 / 128.0;
/// The game's screen rows the picture is centred on.
const SCREEN_ROWS: i32 = 224;
const MOVIE_SCREEN: Screen = Screen { width: 320, height: 224 };
/// The longest a frame waits for the picture of the frame shown when the stream has not brought it yet: a bound,
/// never the pace (the stream reads ahead, so a picture is in long before its show time).
const PICTURE_WAIT: Duration = Duration::from_secs(1);
/// The game's number of the opening movie.
const OPENING_MOVIE: u32 = 17;
/// The frames a movie's start takes from the call, the file queue empty, by the game's steps (`Start`): the queue's
/// look, the screen's clear, the player's frame before it reads. For the tests.
#[cfg(test)]
pub(crate) const START_WAITS: u8 = 3;

/// The game's own steps before a movie's stream starts, a frame each (each ends with the game's wait for the next
/// frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// The call's frame: the file queue's wait waits a frame before it looks.
    #[default]
    Call,
    /// The queue looked at, once a frame until it is empty; then its wait's last frame.
    Look,
    /// The screen's clear: it waits a frame, then clears.
    Clear,
    /// The player's frame before it reads (the screen cleared).
    BeforeReading,
    /// Its stream reads: the movie starts once its record is in.
    Reading,
}

/// The player's state.
#[derive(Debug, Default)]
pub struct Movie {
    /// The player has the screen: from the call that began the movie to the frame it ends.
    pub on: bool,
    /// It has ended and is not handed back to its caller yet.
    pub ended: bool,
    /// The frame number last taken (0 before the first frame is taken).
    pub frame: u32,
    /// Its record, once in.
    pub record: Option<Shown>,
    /// Its record's load while it is asked for.
    pub load: Option<LoadId>,
    /// The wait before it has begun.
    pub waiting: bool,
    /// The game's own step before its stream starts.
    pub start: Start,
    /// It is playing: the wait before it is over and its first frame was shown.
    pub playing: bool,
    /// The real frames passed (the clock's `passed`) at its first frame shown: its count runs from there.
    pub since: u64,
    /// The real frames passed since its first frame shown.
    pub count: u32,
    /// The record's frame last taken (its place in the record's list).
    pub taken: Option<usize>,
    /// The record's frame shown (its place in the record's list).
    pub shown: Option<usize>,
    /// The buttons down at the movie's last controller read (at its start, those of the game's last read).
    pub read_held: Buttons,
    /// Where the movie's end is.
    pub end: Option<End>,
    /// The picture made, and the record's frame it is of.
    pub texture: Option<TexId>,
    pub pictured: Option<usize>,
    /// Its pictures, read ahead in order (each made texels on the stream's thread).
    pub pictures: Option<Stream<Vec<[u8; 4]>>>,
    /// The record's name (its pictures' records are named by it).
    pub name: &'static str,
    /// Its sound.
    pub sound: Option<StreamId>,
    /// Each movie's sound given to the mixer, by the movie's name: the mixer keeps it for every later play of that
    /// movie (a record never changes while the game runs), so a movie played again adds no sound of its own.
    pub sounds: Vec<(&'static str, RecordId)>,
}

/// The movie's end, once it has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Stopped (its sound at level 0): its last picture held to the count `done`; at the next frame after it the
    /// screen is cleared.
    Stopped { done: u32 },
    /// The screen cleared to black: the movie ends at the next frame.
    Cleared,
}

/// A movie's record, read once when it plays.
#[derive(Clone, Default)]
pub struct Shown(pub Arc<MovieRecord>);

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shown({} frames)", self.0.frames.len())
    }
}

/// The opening movie's game state (Version 1 the same: reference/v1/native/src/fmv.rs:193-205): the opening (movie 17)
/// plays; on the
/// frame it ends, the new game's loading.
pub fn movie_opening(w: &mut World, s: &mut Services<'_>) {
    if play_numbered(w, s, OPENING_MOVIE) {
        states::set_game_state(w, GameState::LoadScreen);
    }
}

/// The game's movie `movie` by its number (`records::movies::name_of`: 17 the opening, 16 Cheryl spotted, ...); true
/// when it has ended. A number with no movie ends at once.
pub fn play_numbered(w: &mut World, s: &mut Services<'_>, movie: u32) -> bool {
    let Some(name) = name_of(movie) else {
        eprintln!("[movie] the game has no movie {movie}: not played");
        return true;
    };
    play_movie(w, s, name)
}

/// The movie `name` (its record's): the call that begins it, then the call on the frame it has ended (true, once). Between them the movie has the screen and runs as its own loop
/// (`own_frame`, called by frame.rs). A movie with no record or no frame ends on the frame its record comes in.
pub fn play_movie(w: &mut World, s: &mut Services<'_>, name: &'static str) -> bool {
    if std::mem::take(&mut w.movie.ended) {
        return true;
    }
    if w.movie.on {
        return false;
    }
    begin(w, s, name);
    if own_frame(w, s, &[]) {
        w.movie.ended = false;
        return true;
    }
    false
}

/// A movie has the screen (its own loop runs).
pub fn on(w: &World) -> bool {
    w.movie.on
}

/// The movie has ended and its caller is not handed it back yet.
pub fn ended(w: &World) -> bool {
    w.movie.ended
}

/// The movie begun: its record asked for, its pictures' stream started, the game's last controller read kept.
fn begin(w: &mut World, s: &mut Services<'_>, name: &'static str) {
    // The player shows on a screen of its own, whatever the state before it had (the results' is two fields).
    fade::init_screen(w, s.canvas, MOVIE_SCREEN);
    let read_held = w.input.pads.first().map(|p| p.held).unwrap_or_default();
    let load = Some(s.loads.request::<MovieRecord>(&format!("{}/{name}", MovieRecord::KIND)));
    crate::sound::drive::movie_ask(w, s, name);
    let pictures = s.loads.stream(
        move |place| MoviePicture::name(name, place),
        move |picture: MoviePicture| match picture.texels() {
            Ok(texels) => Some(texels),
            Err(e) => {
                eprintln!("[movie] {name}: a picture: {e}: not shown");
                None
            }
        },
    );
    let sounds = std::mem::take(&mut w.movie.sounds);
    w.movie = Movie { on: true, waiting: true, name, read_held, load, pictures: Some(pictures), sounds, ..Movie::default() };
}

/// One frame of the playing movie's own loop (frame.rs), the controller frame `pads` read at the player's reads;
/// true on the frame it ends (the second frame after its last picture's hold: the screen cleared at the first).
pub fn own_frame(w: &mut World, s: &mut Services<'_>, pads: &[PadFrame]) -> bool {
    fade::clear_screen(w, s.canvas);
    crate::sound::drive::movie_frame(w, s);
    if w.movie.playing {
        w.movie.count = w.clock.passed.saturating_sub(w.movie.since).min(u32::MAX as u64) as u32;
    }
    match w.movie.end {
        // The game's wait for the frame after its clear has passed: the movie ends.
        Some(End::Cleared) => {
            finish(w, s);
            return true;
        }
        Some(End::Stopped { done }) => {
            if w.movie.count > done {
                // The last picture's hold is over, the game's wait for its next frame has passed: the screen cleared.
                if let Some(old) = w.movie.texture.take() {
                    s.textures.remove(old);
                }
                w.movie.pictured = None;
                w.movie.end = Some(End::Cleared);
            } else if let Some(record) = w.movie.record.as_ref().map(|r| r.0.clone()) {
                draw(w, s, &record);
            }
            return false;
        }
        None => {}
    }
    if !w.movie.playing && !start(w, s) {
        return false;
    }
    let Some(record) = w.movie.record.as_ref().map(|r| r.0.clone()).filter(|r| !r.frames.is_empty()) else {
        // No frame to show (its record not converted): the movie ends at once.
        finish(w, s);
        return true;
    };
    // The game's loop in its order: the picture whose time has come shown, the controller read, the end, the skip.
    let ended = match take(w, &record) {
        Take::End => true,
        Take::New(at) => {
            w.movie.shown = Some(at);
            false
        }
        Take::Same => false,
    };
    show(w, s, &record);
    let skip = read_controller(w, pads);
    if ended {
        halt(w, s, record.hold);
    } else if skip {
        halt(w, s, 0);
    }
    false
}

/// The frame the movie's count reaches, against the frame taken before.
enum Take {
    /// No new frame reached.
    Same,
    /// The record's frame at this place taken.
    New(usize),
    /// The movie's end taken: its last frame, or a number falling below the one before (never shown).
    End,
}

/// The frame the movie's count reaches taken when new, its number the movie's.
fn take(w: &mut World, record: &MovieRecord) -> Take {
    let reached = record.frames.partition_point(|f| f.show <= w.movie.count);
    let Some(at) = reached.checked_sub(1) else { return Take::Same };
    if Some(at) == w.movie.taken {
        return Take::Same;
    }
    let before = w.movie.frame;
    let number = record.frames[at].number;
    w.movie.frame = number;
    w.movie.taken = Some(at);
    if at + 1 == record.frames.len() || number < before { Take::End } else { Take::New(at) }
}

/// The movie's controller read, once a frame of its loop: the controller frame read; true when the skip action or a
/// warm reset is among the buttons newly down since the movie's read before.
fn read_controller(w: &mut World, pads: &[PadFrame]) -> bool {
    input::read(w, pads);
    crate::xnote::skippable(true);
    let held = w.input.pads.first().map(|p| p.held).unwrap_or_default();
    let pressed = Buttons(held.0 & !w.movie.read_held.0);
    w.movie.read_held = held;
    pressed.any(w.options.controls[SKIP]) || states::warm_reset_on(w, held, pressed)
}

/// Before the movie, the game's own steps (`Start`), a frame each: the file queue's wait (a frame, then the queue
/// looked at once a frame until it is empty, then a frame more), the screen's clear (a frame, then the clear), the
/// player's frame before it reads; then, its record in, its sound started. True on the frame it starts (its first
/// frame shown, its stream's first read).
fn start(w: &mut World, s: &mut Services<'_>) -> bool {
    let step = w.movie.start;
    let next = match step {
        Start::Call => Start::Look,
        Start::Look if !files::wait_until_empty(w, s) => return false,
        Start::Look => Start::Clear,
        Start::Clear => Start::BeforeReading,
        Start::BeforeReading => Start::Reading,
        Start::Reading => Start::Reading,
    };
    if step != Start::Reading {
        // This step's frame ends with the game's wait for the next.
        w.movie.start = next;
        return false;
    }
    if let Some(load) = w.movie.load {
        if !s.loads.is_done(load) {
            return false;
        }
        w.movie.load = None;
        w.movie.record = Some(Shown(Arc::new(s.loads.take::<MovieRecord>(load).unwrap_or_default())));
    }
    // The movie's sound, moved out of its record to the mixer (read once: no copy of it on the frame).
    let Some(sound) = w.movie.record.as_mut().map(|r| std::mem::take(&mut Arc::make_mut(&mut r.0).sound)) else { return false };
    w.movie.waiting = false;
    w.movie.playing = true;
    w.movie.since = w.clock.passed;
    w.movie.count = 0;
    // With Sound: Original, the drive reads the movie and its sound's sectors go to Original's stream (drive.rs).
    let name = w.movie.name;
    crate::sound::drive::movie_start(w, s, name);
    if let Some(mixer) = s.mixer {
        // Given to the mixer the first time this movie plays; every later play starts the one the mixer keeps.
        let name = w.movie.name;
        let kept = w.movie.sounds.iter().find(|(n, _)| *n == name).map(|&(_, id)| id);
        let id = match kept {
            Some(id) => Some(id),
            None if !sound.pcm.is_empty() => {
                let id: RecordId = mixer.streams().add(StreamPcm { samples: sound.pcm, rate: sound.rate, stereo: sound.stereo });
                w.movie.sounds.push((name, id));
                Some(id)
            }
            None => None,
        };
        if let Some(id) = id {
            let level = SOUND_LEVEL * crate::sound::voice::stream_mix(w);
            w.movie.sound = Some(mixer.start_stream(id, 0, level, level, When(0)));
        }
    }
    true
}

/// The frame shown's picture made and drawn.
fn show(w: &mut World, s: &mut Services<'_>, record: &MovieRecord) {
    if let Some(at) = w.movie.shown {
        picture(w, s, record, at);
    }
    draw(w, s, record);
}

/// The picture of the record's frame `at` (the frame shown) taken from the stream and made the texture, the one
/// before freed; a picture that is not there leaves the one before on screen.
fn picture(w: &mut World, s: &mut Services<'_>, record: &MovieRecord, at: usize) {
    if w.movie.pictured == Some(at) {
        return;
    }
    w.movie.pictured = Some(at);
    let frame = &record.frames[at];
    let texels = w.movie.pictures.as_mut().and_then(|p| p.take(at, PICTURE_WAIT));
    let size = frame.width as usize * frame.height as usize;
    match texels {
        Some(texels) if texels.len() == size => {
            if let Some(old) = w.movie.texture.take() {
                s.textures.remove(old);
            }
            let picture = Picture { width: frame.width as u32, height: frame.height as u32, texels };
            w.movie.texture = Some(s.textures.add(picture));
        }
        Some(texels) => eprintln!("[movie] {} frame {}: {} texels, not {size}: not shown", w.movie.name, frame.number, texels.len()),
        None => eprintln!("[movie] {} frame {}: no picture: not shown", w.movie.name, frame.number),
    }
}

/// The picture made drawn, whole, centred for its height on the game's screen.
fn draw(w: &mut World, s: &mut Services<'_>, record: &MovieRecord) {
    let Some(tex) = w.movie.texture else { return };
    let Some(frame) = w.movie.pictured.and_then(|at| record.frames.get(at)) else { return };
    let height = frame.height as i32;
    let src = Rect { x: 0, y: 0, width: frame.width as i32, height };
    // Widescreen's Zoom Movies (the owner's idea, Dec 11): the film as wide as the picture, its shape kept, centred: its
    // top and bottom past the screen's. Else, and under Widescreen On, whole on the 4:3, black beside it.
    let columns = w.drawn_columns();
    if w.picture.widescreen == engine::picture::Widescreen::ZoomMovies && columns > src.width {
        let tall = (height * columns + src.width / 2) / src.width.max(1);
        let (x, y) = ((src.width - columns) / 2, (SCREEN_ROWS - tall) / 2);
        fade::draw_picture_sized(s.canvas, tex, src, Rect { x, y, width: columns, height: tall });
        return;
    }
    fade::draw_picture(w, s.canvas, tex, src, 0, (SCREEN_ROWS - height) / 2);
}

/// The player leaves its loop: its sound at level 0 and stopped; the picture made stays on screen for `hold` frames
/// more (its last frame's hold, none for a skip), the frame taken the movie's until it ends.
fn halt(w: &mut World, s: &mut Services<'_>, hold: u32) {
    if let (Some(mixer), Some(id)) = (s.mixer, w.movie.sound.take()) {
        mixer.stop_stream(id, When(0));
    }
    crate::sound::drive::movie_stop(w, s);
    w.movie.end = Some(End::Stopped { done: w.movie.count.saturating_add(hold) });
}

/// The movie ends: its sound at level 0, its picture freed, its stream dropped, the screen given back; the frame taken
/// last and its name kept, and it ended for its caller.
fn finish(w: &mut World, s: &mut Services<'_>) {
    if let (Some(mixer), Some(id)) = (s.mixer, w.movie.sound.take()) {
        mixer.stop_stream(id, When(0));
    }
    if let Some(old) = w.movie.texture.take() {
        s.textures.remove(old);
    }
    let (frame, name, sounds) = (w.movie.frame, w.movie.name, std::mem::take(&mut w.movie.sounds));
    w.movie = Movie { frame, name, ended: true, sounds, ..Movie::default() };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::movies::{MovieFrame, OPENING};
    use engine::draw2d::{Blend, Shape, Tint};
    use engine::named::write_record;
    use std::path::{Path, PathBuf};

    /// Services whose loads read the records under `data`.
    fn services_from<R>(data: &Path, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(data);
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

    /// The opening's record of frames (number, show time), each 320 x 208, with `hold`, written under a folder of the
    /// test's own with each frame's picture (one grey of 10 times its place, plus 10).
    fn data(test: &str, frames: &[(u32, u32)], hold: u32) -> PathBuf {
        let data = std::env::temp_dir().join(format!("sh-movie-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let list = frames.iter().map(|&(number, show)| MovieFrame { number, show, width: 320, height: 208 });
        let mut record = MovieRecord { hold, frames: list.collect(), sound: Default::default() };
        write_record(&data, OPENING, &mut record).unwrap();
        for place in 0..frames.len() {
            let rgb = vec![10 * place as u8 + 10; 320 * 208 * 3];
            let mut picture = MoviePicture { rgb: zstd::bulk::compress(&rgb, 3).unwrap() };
            write_record(&data, &MoviePicture::name(OPENING, place), &mut picture).unwrap();
        }
        data
    }

    /// The opening's record as `data` writes it, with a sound of its own.
    fn data_sounding(test: &str, frames: &[(u32, u32)]) -> PathBuf {
        let data = data(test, frames, 0);
        let list = frames.iter().map(|&(number, show)| MovieFrame { number, show, width: 320, height: 208 });
        let sound = crate::records::streams::StreamRecord { rate: 37_800, stereo: true, pcm: vec![100; 256] };
        let mut record = MovieRecord { hold: 0, frames: list.collect(), sound };
        write_record(&data, OPENING, &mut record).unwrap();
        data
    }

    /// The services of `services_from` with a mixer.
    fn services_mixing<R>(data: &Path, mixer: &engine::mixer::Mixer, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        services_from(data, |s| {
            let mut s = Services { pace: s.pace, loads: s.loads, canvas: s.canvas, textures: s.textures, scene: s.scene, mixer: Some(mixer), settings: s.settings, saves: s.saves };
            f(&mut s)
        })
    }

    /// A movie played again (the title's intro at every third attract turn, an event's movie after a load) starts the
    /// sound the mixer kept from its first play: its sound is given to the mixer once, and every play sounds.
    #[test]
    fn a_movie_played_again_gives_its_sound_once() {
        let folder = data_sounding("again", &[(1, 0), (2, 4), (3, 8)]);
        let mixer = engine::mixer::Mixer::new(engine::pace::GAME_FRAME);
        let mut w = world();
        services_mixing(&folder, &mixer, |s| {
            for play in 0..4 {
                w.states.game_state = GameState::MovieOpening;
                begun(&mut w, s);
                frame(&mut w, s, false);
                assert!(w.movie.playing && w.movie.sound.is_some(), "play {play}: its sound plays");
                let mut frames = 0;
                while w.states.game_state == GameState::MovieOpening {
                    frame(&mut w, s, false);
                    frames += 1;
                    assert!(frames < 100, "play {play}: the movie does not end");
                }
                mixer.end_step();
            }
        });
        assert!(mixer.streams().get(engine::mixer::RecordId(0)).is_some(), "the movie's sound kept");
        assert!(mixer.streams().get(engine::mixer::RecordId(1)).is_none(), "no second copy of the movie's sound");
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn world() -> World {
        let mut w = World::default();
        w.states.game_state = GameState::MovieOpening;
        w.options.controls[SKIP] = Buttons::START;
        w
    }

    /// One real frame: the frame counted, the loads asked before it in (the app's frame start), then the opening's
    /// state when no movie has the screen (its call that begins it, or the one after it ended), else the movie's own
    /// loop's frame, START down when `press`; the frame number taken after it.
    fn frame(w: &mut World, s: &mut Services<'_>, press: bool) -> u32 {
        w.clock.passed += 1;
        s.loads.settle();
        crate::files::new_frame(w);
        s.canvas.begin();
        let buttons = if press { Buttons::START } else { Buttons::NONE };
        let pads = [PadFrame { buttons, ..PadFrame::default() }];
        if on(w) {
            if own_frame(w, s, &pads) {
                movie_opening(w, s);
            }
        } else {
            movie_opening(w, s);
        }
        w.movie.frame
    }

    /// The call that begins the movie, then the game's own frame waits before its stream starts: the frame after them
    /// shows its first frame.
    fn begun(w: &mut World, s: &mut Services<'_>) {
        frame(w, s, false);
        for _ in 0..START_WAITS {
            frame(w, s, false);
            assert!(w.movie.waiting && !w.movie.playing && pictures(s).is_empty(), "the game's own waits");
        }
    }

    fn pictures(s: &Services<'_>) -> Vec<engine::draw2d::Draw> {
        s.canvas.draws().into_iter().filter(|d| matches!(d.shape, Shape::Picture { .. })).copied().collect()
    }

    /// The frames shown, by their show times on the real frames passed since the first frame shown: the movie begun
    /// on the first frame (its record asked, nothing shown), its first frame shown after the game's own waits; each frame on the first frame its show time is reached (frame 1 at once, 2 at 4, 3 at 8, 5 at 13: 4 has no
    /// time and is never shown); the movie stops on the frame its last frame (6, at 16) is taken, frame 5's picture
    /// still shown, the frame taken the movie's, and stays so while its last picture is held (its record's 5 frames);
    /// at the next frame the screen is cleared, and at the one after it ends into the new game's loading.
    #[test]
    fn frames_on_their_show_times() {
        let frames = [(1, 0), (2, 4), (3, 8), (5, 13), (6, 16)];
        let folder = data("times", &frames, 5);
        let mut w = world();
        services_from(&folder, |s| {
            assert_eq!(frame(&mut w, s, false), 0);
            assert!(on(&w) && w.movie.waiting && pictures(s).is_empty(), "begun, nothing shown");
            for _ in 0..START_WAITS {
                frame(&mut w, s, false);
                assert!(w.movie.waiting && pictures(s).is_empty(), "the game's own waits");
            }
            let shown: Vec<u32> = (0..16).map(|_| frame(&mut w, s, false)).collect();
            assert_eq!(shown, [1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 3, 5, 5, 5]);
            frame(&mut w, s, false);
            assert_eq!((w.states.game_state, w.movie.frame, w.movie.shown, pictures(s).len()), (GameState::MovieOpening, 6, Some(3), 1));
            for n in 1..=5 {
                frame(&mut w, s, false);
                assert_eq!((w.states.game_state, w.movie.frame, pictures(s).len()), (GameState::MovieOpening, 6, 1), "stopping {n}");
            }
            for state in [GameState::MovieOpening, GameState::LoadScreen] {
                frame(&mut w, s, false);
                assert_eq!((w.states.game_state, w.movie.frame), (state, 6));
                let draws = s.canvas.draws();
                assert!(draws.iter().all(|d| matches!(d.shape, Shape::Fill { .. })), "cleared, no picture: {draws:?}");
            }
            assert!(!on(&w) && !ended(&w) && !w.movie.playing);
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The movie's clock is the real frames passed, never capped and never counted by calls: three frames passed in
    /// one (a late frame of ours) reach frame 2 at 4 at once, the pictures in step with the sound.
    #[test]
    fn real_frames_passed() {
        let folder = data("real", &[(1, 0), (2, 4), (3, 8), (4, 12)], 5);
        let mut w = world();
        services_from(&folder, |s| {
            begun(&mut w, s);
            assert_eq!([frame(&mut w, s, false), frame(&mut w, s, false)], [1, 1]);
            w.clock.passed += 2;
            assert_eq!(frame(&mut w, s, false), 2);
            w.clock.passed += 5;
            assert_eq!(frame(&mut w, s, false), 3);
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A frame number falling below the one before stops the movie on the frame it is taken (the number taken the
    /// movie's); once its last picture's hold is over (5 frames) the screen is cleared at the next frame and it ends
    /// at the one after.
    #[test]
    fn ends_on_a_number_falling() {
        let folder = data("falling", &[(1, 0), (5, 2), (3, 4), (6, 6)], 5);
        let mut w = world();
        services_from(&folder, |s| {
            begun(&mut w, s);
            let shown: Vec<u32> = (0..4).map(|_| frame(&mut w, s, false)).collect();
            assert_eq!(shown, [1, 1, 5, 5]);
            for n in 5..=12 {
                frame(&mut w, s, false);
                let state = if n == 12 { GameState::LoadScreen } else { GameState::MovieOpening };
                assert_eq!((w.states.game_state, w.movie.frame), (state, 3), "frame {n}");
            }
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// START (the skip action) newly down at any frame of the movie stops it in that frame (the game's loop: the
    /// picture whose time has come shown, the controller read, then the skip): pressed at each frame of frame 2's span
    /// (the 5th to the 8th of the movie) and at the 9th, where frame 3's time comes and its picture is shown before the
    /// read. At the press frame its sound is stopped, no hold; no other picture is shown; the screen is cleared at the
    /// next frame and the new game's loading comes at the one after.
    #[test]
    fn skip_on_start() {
        let folder = data("skip", &[(1, 0), (2, 4), (3, 8), (4, 12)], 5);
        for press in 5..=9 {
            let mut w = world();
            services_from(&folder, |s| {
                begun(&mut w, s);
                for n in 1..press {
                    frame(&mut w, s, false);
                    assert_eq!(w.states.game_state, GameState::MovieOpening, "press {press}, frame {n}");
                }
                frame(&mut w, s, true);
                let shown = if press >= 9 { Some(2) } else { Some(1) };
                assert_eq!((w.states.game_state, w.movie.shown, pictures(s).len()), (GameState::MovieOpening, shown, 1), "press {press}");
                assert!(w.movie.sound.is_none() && w.movie.end == Some(End::Stopped { done: w.movie.count }), "press {press}: stopped");
                frame(&mut w, s, true);
                assert_eq!((w.states.game_state, w.movie.shown, pictures(s).len()), (GameState::MovieOpening, shown, 0), "press {press}: cleared");
                assert!(s.canvas.draws().iter().all(|d| matches!(d.shape, Shape::Fill { .. })), "press {press}: no picture");
                frame(&mut w, s, true);
                assert_eq!(w.states.game_state, GameState::LoadScreen, "press {press}: the loading");
            });
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The controller is read at every frame of the movie: START down for one frame only (the 7th) stops it there, the
    /// loading two frames after; START already down at the game's last read before the movie is not a new press; another
    /// button than the skip action does not stop the movie.
    #[test]
    fn skip_read_each_frame() {
        let folder = data("reads", &[(1, 0), (2, 4), (3, 8), (4, 12), (5, 16)], 5);
        let mut w = world();
        services_from(&folder, |s| {
            begun(&mut w, s);
            for n in 1..=9 {
                frame(&mut w, s, n == 7);
                let state = if n == 9 { GameState::LoadScreen } else { GameState::MovieOpening };
                assert_eq!(w.states.game_state, state, "frame {n}");
            }
        });
        let mut w = world();
        w.input.pads = vec![crate::input::Pad { held: Buttons::START, ..Default::default() }];
        services_from(&folder, |s| {
            frame(&mut w, s, true);
            for n in 1..=10 {
                frame(&mut w, s, true);
                assert_eq!(w.states.game_state, GameState::MovieOpening, "held from before, frame {n}");
            }
        });
        let mut w = world();
        w.options.controls[SKIP] = Buttons::EAST;
        services_from(&folder, |s| {
            frame(&mut w, s, false);
            for n in 1..=10 {
                frame(&mut w, s, n == 2);
                assert_eq!(w.states.game_state, GameState::MovieOpening, "frame {n}");
            }
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The movie as the app plays it: every frame it plays clears the screen black, its picture one opaque, untinted,
    /// undithered draw of the frame's whole picture at its size, 8 rows down the 224-row screen for a 208-row frame;
    /// each frame's picture is the frame shown's, a new one at each frame's show time, read ahead by the player's own
    /// stream (no file load asked while it plays).
    #[test]
    fn pictures_streamed_full_colour() {
        let folder = data("streamed", &[(1, 0), (2, 4), (3, 8), (4, 12)], 5);
        let mut w = world();
        services_from(&folder, |s| {
            let mut made = None;
            begun(&mut w, s);
            for n in 0..12 {
                frame(&mut w, s, false);
                assert_eq!(s.loads.waiting(), 0, "no load asked at frame {n}");
                assert!(s.canvas.draws().iter().any(|d| d.kind == crate::fade::kinds::CLEAR), "the screen cleared at frame {n}");
                let pictures = pictures(s);
                assert_eq!(pictures.len(), 1, "frame {n}");
                let d = pictures[0];
                assert_eq!((d.blend, d.dither), (Blend::Opaque, false));
                let Shape::Picture { tex, src, dst, tint } = d.shape else { unreachable!() };
                assert_eq!(tint, Tint::NONE);
                assert_eq!(src, Rect { x: 0, y: 0, width: 320, height: 208 });
                assert_eq!((dst[0], dst[3]), (engine::draw2d::Point { x: 0, y: 8 }, engine::draw2d::Point { x: 320, y: 216 }));
                let place = n / 4;
                assert_eq!((w.movie.frame, w.movie.pictured, Some(tex)), (place as u32 + 1, Some(place), w.movie.texture), "frame {n}");
                if n % 4 == 0 {
                    assert_ne!(Some(tex), made, "a new picture at frame {n}");
                }
                made = Some(tex);
            }
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A movie starts after the game's own waits (the queue's wait's frames, the screen's clear, the player's frame
    /// before it reads), with no wait of the drive's; the state not called meanwhile (the movie's own loop runs it);
    /// its end handed back once.
    #[test]
    fn starts_once_its_record_is_in() {
        let folder = data("start", &[(1, 0), (2, 4), (3, 8)], 6);
        let mut w = world();
        w.states.game_state = GameState::InGame;
        services_from(&folder, |s| {
            w.clock.passed = 1000;
            assert!(!play_movie(&mut w, s, OPENING));
            let mut first = None;
            let mut ended_at = None;
            for f in 1001..1200u64 {
                w.clock.passed = f;
                s.loads.settle();
                crate::files::new_frame(&mut w);
                s.canvas.begin();
                if own_frame(&mut w, s, &[]) {
                    ended_at = Some(f);
                    break;
                }
                if first.is_none() && w.movie.playing {
                    first = Some(f);
                }
            }
            // Its first frame after the game's own waits (its stream's first read).
            assert_eq!(first, Some(1001 + START_WAITS as u64));
            // Its last frame taken 8 frames on, held 6, cleared at the next, ended at the one after.
            assert_eq!(ended_at, Some(1001 + START_WAITS as u64 + 8 + 6 + 2));
            assert!(ended(&w));
            assert!(play_movie(&mut w, s, OPENING), "handed back");
            assert!(!ended(&w) && !on(&w));
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A movie not converted (no record) ends on the frame its record would have come in, the screen cleared black;
    /// a number with no movie ends at once.
    #[test]
    fn no_record() {
        let mut w = world();
        services_from(Path::new("/nonexistent"), |s| {
            begun(&mut w, s);
            assert_eq!(w.states.game_state, GameState::MovieOpening);
            frame(&mut w, s, false);
            assert_eq!((w.states.game_state, w.movie.frame), (GameState::LoadScreen, 0));
            assert!(s.canvas.draws().iter().any(|d| d.kind == crate::fade::kinds::CLEAR), "the screen cleared black");
            assert!(play_numbered(&mut w, s, 18));
        });
    }

    /// Every movie the game plays, from a folder of records converted from the player's disc (`SH_CONVERTED`),
    /// played headless through the one player, a real frame at a time: its first frame shown on the frame its record
    /// comes in, each frame from the frame its show time is reached, every
    /// picture there at its size, its last frame the game's own, its sound there (its length printed beside its
    /// pictures'), its end its last frame's time, its hold and two frames later;
    /// three pictures of each written as PPM under `SH_MOVIE_OUT` to look at. Run by hand: cargo test --release -p
    /// game every_movie -- --ignored --nocapture.
    #[test]
    #[ignore]
    fn every_movie_from_the_disc() {
        use crate::records::movies::{INTRO, INTRO_AFTER_ENDING, NUMBERED};
        let data = PathBuf::from(std::env::var("SH_CONVERTED").expect("SH_CONVERTED: a converted data folder"));
        let out = std::env::var("SH_MOVIE_OUT").ok().map(PathBuf::from);
        let names: Vec<&'static str> = [INTRO, INTRO_AFTER_ENDING].into_iter().chain(NUMBERED).collect();
        for name in names {
            let record = MovieRecord::read(&data, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            let (frames, hold) = (record.frames.len(), record.hold);
            let last = record.frames.last().unwrap().clone();
            let sound = record.sound.frames() as f64 / record.sound.rate as f64 / engine::pace::GAME_FRAME.as_secs_f64();
            let mut w = World::default();
            w.states.game_state = GameState::InGame;
            let (mut first, mut shown, mut ended_at, mut pictures) = (None, Vec::new(), None, 0);
            services_from(&data, |s| {
                w.clock.passed = 100;
                assert!(!play_movie(&mut w, s, name));
                for f in 101..100_000u64 {
                    w.clock.passed = f;
                    s.loads.settle();
                    crate::files::new_frame(&mut w);
                    s.canvas.begin();
                    let before = w.movie.pictured;
                    if own_frame(&mut w, s, &[]) {
                        ended_at = Some(f);
                        break;
                    }
                    if first.is_none() && w.movie.playing {
                        first = Some(f);
                    }
                    if w.movie.pictured != before && let Some(at) = w.movie.pictured {
                        assert!(w.movie.texture.is_some(), "{name}: the picture of place {at} made");
                        let made = &w.movie.record.as_ref().unwrap().0.frames[at];
                        assert_eq!(f - first.unwrap(), made.show as u64, "{name}: place {at} on its show time");
                        shown.push(made.number);
                        pictures += 1;
                        if let Some(out) = &out && [frames / 4, frames / 2, 3 * frames / 4].contains(&at) {
                            let p: MoviePicture = engine::named::read_record(&data, &MoviePicture::name(name, at)).unwrap();
                            let rgb = p.picture(made.width, made.height).unwrap();
                            std::fs::create_dir_all(out).unwrap();
                            let mut ppm = format!("P6\n{} {}\n255\n", made.width, made.height).into_bytes();
                            ppm.extend_from_slice(&rgb);
                            std::fs::write(out.join(format!("{name}-{}.ppm", made.number)), ppm).unwrap();
                        }
                    }
                }
            });
            let first = first.unwrap_or_else(|| panic!("{name}: never shown"));
            // The frame its record comes in (the one after the call that began it).
            assert_eq!(first - 100, 1, "{name}: its start");
            // Every frame but the last (taken, never shown) shown, in order.
            assert_eq!(pictures, frames - 1, "{name}: every picture shown");
            assert!(shown.windows(2).all(|p| p[0] < p[1]), "{name}: in order");
            let ended = ended_at.unwrap_or_else(|| panic!("{name}: never ended"));
            assert_eq!(ended - first, u64::from(last.show + hold) + 2, "{name}: its end");
            let pictures_time = last.show as f64;
            // Its sound, all of its file's (some run a second past its last picture, stopped there; some end a second
            // before it), printed beside its pictures' length.
            assert!(sound > 0.0, "{name}: no sound");
            println!("{name}: {frames} frames to {}, hold {hold}, shown {} to {}, sound {sound:.0} of {pictures_time} frames, ended {} frames after its first",
                last.number, shown[0], shown[shown.len() - 1], ended - first);
        }
    }
}
