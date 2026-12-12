// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Fades and the picture functions (U9a, the facts of gfx/display.rs). The screen fades to black or white and back
//! under a tile over the whole screen drawn with a blend, subtractive for black, additive for white, its colour the
//! fade's progress; a fade-out is slower while files load (the default speed divided by the queue's length + 1).
//! Still pictures are drawn at the front of the 3D picture; the screen is the game's own size, its picture moved on
//! the TV by the settings' screen position.
//!
//! Places: the game draws from the screen's centre; the canvas counts from its top left. Order: the game's draws go
//! into numbered layers, the overlay's 0-15 (0 in front) and, behind them all, the 3D picture's; within a layer the
//! game draws what it added last first, so each screen adds its draws to the canvas in the order they are drawn.

use engine::Services;
use engine::draw2d::{Blend, Canvas, Draw, Point, Rect, Rgb, Screen, Shape, TexId, Tint};

use crate::World;

/// What each of the game's 2D draws is (a number the game chooses; the engine knows no meaning).
pub(crate) mod kinds {
    use engine::draw2d::DrawKind;

    pub(crate) const PICTURE: DrawKind = DrawKind(1);
    pub(crate) const TEXT: DrawKind = DrawKind(2);
    pub(crate) const FADE: DrawKind = DrawKind(3);
    pub(crate) const LOGO: DrawKind = DrawKind(4);
    pub(crate) const WHITE_TILE: DrawKind = DrawKind(5);
    pub(crate) const MIST: DrawKind = DrawKind(6);
    pub(crate) const CLEAR: DrawKind = DrawKind(7);
}

/// The overlay's layers (0 in front); the front of the 3D picture, behind every overlay layer; a cleared area,
/// behind everything.
const OVERLAY_LAYERS: i32 = 16;
pub(crate) const PICTURE_LAYER: u16 = OVERLAY_LAYERS as u16;
const CLEAR_LAYER: u16 = u16::MAX;

/// The Brightness Level's grey (`map::hand_over_world`). The game lays it at the front of the 3D picture's table as
/// the world is drawn, first there: what the game put at that front earlier in the step (pictures, 16; a map's glow,
/// 17) lies over it, and so does the overlay; what it put further back in the table (`BEHIND_THE_GREY`: a map's tint
/// over the screen) lies under it, with the 3D.
pub(crate) const GREY_LAYER: u16 = PICTURE_LAYER + 2;
pub(crate) const BEHIND_THE_GREY: u16 = GREY_LAYER + 1;

/// The fade's steps; bit 3 a fade to white. Reset and idle are only these values (black): as white they fall to
/// the end of `update_fade` and draw the tile as it is.
const RESET: i32 = 0;
const IDLE: i32 = 1;
const OUT_START: i32 = 2;
const OUT: i32 = 3;
const IN_RESET_SPEED: i32 = 4;
const OUT_DONE: i32 = 5;
const IN_START: i32 = 6;
const IN: i32 = 7;
const WHITE: i32 = 1 << 3;
const STEP_BITS: i32 = 7;

/// Q12 one; a finished fade-out stops just below it. A whole fade in 1/3 s by default.
const ONE: i32 = 4096;
const FULL: i32 = ONE - 1;
const DEFAULT_SPEED: i32 = 3 * ONE;

/// The fade's tile: over the whole screen at any size, from the centre; its overlay layer.
const FADE_TILE: Rect = Rect { x: -320, y: -240, width: 640, height: 480 };
const FADE_LAYER: i32 = 5;

/// The picture's place on the TV, across and up or down.
const MOST_X: i32 = 11;
const MOST_Y: i32 = 8;

/// The canvas layer of overlay layer `entry`.
pub(crate) fn overlay(entry: i32) -> u16 {
    entry.clamp(0, OVERLAY_LAYERS - 1) as u16
}

/// The canvas point of the game's point (`x`, `y`) from the screen's centre.
pub(crate) fn at(canvas: &Canvas, x: i32, y: i32) -> Point {
    let s = canvas.screen();
    Point { x: x + (s.width / 2) as i32, y: y + (s.height / 2) as i32 }
}

/// The canvas rectangle of the game's rectangle from the screen's centre.
pub(crate) fn rect_at(canvas: &Canvas, r: Rect) -> Rect {
    let p = at(canvas, r.x, r.y);
    Rect { x: p.x, y: p.y, width: r.width, height: r.height }
}

/// A rectangle's four corners: top left, top right, bottom left, bottom right.
pub(crate) fn corners(x: i32, y: i32, width: i32, height: i32) -> [Point; 4] {
    [
        Point { x, y },
        Point { x: x + width, y },
        Point { x, y: y + height },
        Point { x: x + width, y: y + height },
    ]
}

// ---- Fades ----

/// Starts a fade-out to black from a clear picture.
pub(crate) fn start_fade_out(w: &mut World) {
    w.fade.status = OUT_START;
}

/// Fades out from where the fade is.
pub(crate) fn continue_fade_out(w: &mut World) {
    w.fade.status = OUT;
}

/// Starts a fade-in from black.
pub(crate) fn start_fade_in(w: &mut World) {
    w.fade.status = IN_START;
}

/// Fades out or in from where the fade is, to or from black or white.
#[allow(dead_code)]
pub(crate) fn continue_fade(w: &mut World, fade_in: bool, white: bool) {
    w.fade.status = (if fade_in { IN } else { OUT }) | if white { WHITE } else { 0 };
}

/// Fades in at the default speed.
#[allow(dead_code)]
pub(crate) fn fade_in_default_speed(w: &mut World) {
    w.fade.status = IN_RESET_SPEED;
}

/// The picture white at once, then held there: the fade-in's start from white, its speed reset (a fade from white
/// started after it goes on from full).
pub(crate) fn white_at_once(w: &mut World) {
    w.fade.status = IN_RESET_SPEED | WHITE;
}

/// Back to no fade at the next update.
pub(crate) fn reset_fade(w: &mut World) {
    w.fade.status = RESET;
}

/// The picture is faded out.
pub(crate) fn faded_out(w: &World) -> bool {
    w.fade.status & STEP_BITS == OUT_DONE
}

/// No fade is running.
pub(crate) fn fade_idle(w: &World) -> bool {
    w.fade.status == IDLE
}

/// How far a fade-in is, Q12: one less the progress of the frame before.
#[allow(dead_code)]
pub(crate) fn fade_in_progress(w: &World) -> i32 {
    ONE.wrapping_sub(w.fade.previous_progress)
}

/// Starts a fade to (`out`) or from black at `speed` (Q12 a second; 0 or less: the default).
pub(crate) fn start_fade(w: &mut World, out: bool, speed: i32) {
    if out {
        start_fade_out(w);
    } else {
        start_fade_in(w);
    }
    w.fade.speed = speed;
}

/// One frame of the fade. A step that starts or ends moves on to the next one within the same frame. Drawn while it
/// runs: the tile over the screen at overlay layer 5, its level the progress.
pub(crate) fn update_fade(w: &mut World, services: &mut Services<'_>) {
    let f = &mut w.fade;
    f.previous_progress = f.progress;
    match f.status {
        RESET => {
            f.speed = 0;
            f.progress = 0;
            f.status = IDLE;
            return;
        }
        IDLE => return,
        _ => {}
    }
    let delta = w.clock.delta_time_raw;
    match w.fade.status & !WHITE {
        step @ (OUT_START | OUT) => {
            if step == OUT_START {
                w.fade.progress = 0;
                next_step(w);
            }
            // Slower while files are loading: the fade-out covers the loading.
            let waiting = (w.files.length() as i32).wrapping_add(1);
            let speed = speed_or(w, DEFAULT_SPEED / waiting);
            w.fade.progress = w.fade.progress.wrapping_add(q12_mul(speed, delta));
            if w.fade.progress >= FULL {
                w.fade.progress = FULL;
                next_step(w);
            }
        }
        step @ (IN_RESET_SPEED | IN_START | OUT_DONE) => {
            if step == IN_RESET_SPEED {
                w.fade.speed = 0;
            }
            if step != OUT_DONE {
                w.fade.progress = FULL;
                next_step(w);
            }
        }
        IN => {
            let speed = speed_or(w, DEFAULT_SPEED);
            w.fade.progress = w.fade.progress.wrapping_sub(q12_mul(speed, delta));
            if w.fade.progress <= 0 {
                w.fade.progress = 0;
                w.fade.status = RESET;
                return;
            }
        }
        _ => {}
    }
    draw_fade(w, services.canvas);
}

fn next_step(w: &mut World) {
    w.fade.status = w.fade.status.wrapping_add(1);
}

/// The speed the fade was started with, else `default`.
fn speed_or(w: &World, default: i32) -> i32 {
    if w.fade.speed > 0 { w.fade.speed } else { default }
}

/// Q12 multiply on the 64-bit product.
fn q12_mul(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 12) as i32
}

/// The fade's tile: its level from the progress (Q12 to 8 bits), added for white, taken away for black.
fn draw_fade(w: &World, canvas: &mut Canvas) {
    let level = (w.fade.progress >> 4) as u8;
    let blend = if w.fade.status & WHITE != 0 { Blend::Add } else { Blend::Subtract };
    canvas.add(Draw {
        layer: overlay(FADE_LAYER),
        blend,
        dither: false,
        kind: kinds::FADE,
        shape: Shape::Fill { rect: rect_at(canvas, FADE_TILE), rgb: Rgb { r: level, g: level, b: level } },
    });
}

// ---- Pictures and the screen ----

/// Draws `src` of picture `tex` with its top left at (`x`, `y`) of the screen (from its top left), at the front of
/// the 3D picture, as it is.
pub(crate) fn draw_picture(_w: &mut World, canvas: &mut Canvas, tex: TexId, src: Rect, x: i32, y: i32) {
    canvas.add(Draw {
        layer: PICTURE_LAYER,
        blend: Blend::Opaque,
        dither: false,
        kind: kinds::PICTURE,
        shape: Shape::Picture { tex, src, dst: corners(x, y, src.width, src.height), tint: Tint::NONE },
    });
}

/// `draw_picture` on the rectangle `dst` (the canvas's), its texels spread over it (Widescreen's zoomed movies).
pub(crate) fn draw_picture_sized(canvas: &mut Canvas, tex: TexId, src: Rect, dst: Rect) {
    canvas.add(Draw {
        layer: PICTURE_LAYER,
        blend: Blend::Opaque,
        dither: false,
        kind: kinds::PICTURE,
        shape: Shape::Picture { tex, src, dst: corners(dst.x, dst.y, dst.width, dst.height), tint: Tint::NONE },
    });
}

/// A still picture's rows on a screen of one field: its middle row at the screen's middle row.
const PICTURE_ROWS: i32 = 240;

/// A still picture over the whole screen, from its first row and column: its first column at the screen's left, its
/// 240 rows (480 on a 448-line screen) centred on the screen, so a 224-line screen shows its rows 8 to 231 (16 to 463).
/// The picture is drawn from the frame its read is in (`tex` none before). The music is paused every frame this is
/// called, whether or not the picture is in: in play the world stands still under it (display.rs:336).
pub(crate) fn draw_screen_picture(w: &mut World, canvas: &mut Canvas, tex: Option<TexId>) {
    draw_screen_picture_up(w, canvas, tex, 0);
}

/// `draw_screen_picture` with the picture `up` rows higher (the Brightness screen with HDR's rows: its instruction one
/// row up, game screens brightness_rows.rs `picture_up`); 0: as it is.
pub(crate) fn draw_screen_picture_up(w: &mut World, canvas: &mut Canvas, tex: Option<TexId>, up: i32) {
    w.sound.requests.music_flags |= crate::play::MUSIC_PAUSE;
    let Some(tex) = tex else { return };
    let s = canvas.screen();
    let rows = PICTURE_ROWS << (s.height >> 8);
    let top = s.height as i32 / 2 - rows / 2;
    draw_picture(w, canvas, tex, Rect { x: 0, y: 0, width: s.width as i32, height: rows }, 0, top - up);
}

/// A rectangle of the screen (from its top left) cleared to black, behind everything drawn this frame.
pub(crate) fn clear_rect(_w: &mut World, canvas: &mut Canvas, rect: Rect) {
    canvas.add(Draw {
        layer: CLEAR_LAYER,
        blend: Blend::Opaque,
        dither: false,
        kind: kinds::CLEAR,
        shape: Shape::Fill { rect, rgb: Rgb { r: 0, g: 0, b: 0 } },
    });
}

/// The whole screen cleared to black.
pub(crate) fn clear_screen(w: &mut World, canvas: &mut Canvas) {
    let s = canvas.screen();
    clear_rect(w, canvas, Rect { x: 0, y: 0, width: s.width as i32, height: s.height as i32 });
}

/// Sets the screen up at the game's size (the logical screen the camera's rules read too), the picture where the
/// settings put it.
pub(crate) fn init_screen(w: &mut World, canvas: &mut Canvas, screen: Screen) {
    canvas.set_screen(screen);
    w.view.screen = screen;
    let (x, y) = (w.options.screen_x as i32, w.options.screen_y as i32);
    set_screen_position(w, x, y);
}

/// The screen cleared to black and set up again.
pub(crate) fn refresh_screen(w: &mut World, canvas: &mut Canvas, screen: Screen) {
    init_screen(w, canvas, screen);
    clear_screen(w, canvas);
}

/// Moves the picture on the TV, kept within 11 across and 8 up or down, and keeps that in the settings.
pub(crate) fn set_screen_position(w: &mut World, x: i32, y: i32) {
    let x = x.clamp(-MOST_X, MOST_X);
    let y = y.clamp(-MOST_Y, MOST_Y);
    w.options.screen_x = x as i8;
    w.options.screen_y = y as i8;
    w.picture_offset = Point { x, y };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_services<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(std::path::Path::new("/nonexistent"));
        let mut canvas = Canvas::new(crate::FIRST_SCREEN);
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

    /// Frames a fade-out takes from its start to faded out, with `waiting` files in the queue.
    fn frames_to_fade_out(waiting: u32, speed: i32) -> i32 {
        with_services(|services| {
            let mut w = World::default();
            w.clock.delta_time_raw = 68;
            w.files.asked = waiting;
            start_fade(&mut w, true, speed);
            let mut frames = 0;
            while !faded_out(&w) {
                update_fade(&mut w, services);
                frames += 1;
                assert!(frames < 10_000);
            }
            frames
        })
    }

    /// The fade-out at the default speed covers the loading: slowed by the queue's length + 1; a speed it was started
    /// with is kept whatever is loading.
    #[test]
    fn the_fade_slowed_by_the_queue() {
        // 3 x 4096 x 68 >> 12 = 204 a frame: 4095 in 21 frames, faded out on the next.
        assert_eq!(frames_to_fade_out(0, 0), 22);
        // 6144 x 68 >> 12 = 102: 41 frames, then faded out.
        assert_eq!(frames_to_fade_out(1, 0), 42);
        // 3072 x 68 >> 12 = 51: 81 frames.
        assert_eq!(frames_to_fade_out(3, 0), 82);
        // The logos' 819 a second: 13 a frame, 315 frames, whatever the queue.
        assert_eq!(frames_to_fade_out(0, 819), frames_to_fade_out(5, 819));
        assert_eq!(frames_to_fade_out(5, 819), 316);
    }

    /// A fade-in from black: the tile at full, then less each frame until reset, then idle; the tile taken away for
    /// black, added for white, at overlay layer 5.
    #[test]
    fn fade_in_and_tile() {
        with_services(|services| {
            let mut w = World::default();
            w.clock.delta_time_raw = 68;
            start_fade(&mut w, false, 8192);
            update_fade(&mut w, services);
            assert_eq!((w.fade.status, w.fade.progress), (IN, FULL));
            let mut frames = 1;
            while w.fade.status != RESET {
                update_fade(&mut w, services);
                frames += 1;
            }
            // 8192 x 68 >> 12 = 136 a frame from 4095.
            assert_eq!(frames, 1 + 31);
            update_fade(&mut w, services);
            assert!(fade_idle(&w));
            assert_eq!(fade_in_progress(&w), ONE);
            continue_fade(&mut w, false, true);
            w.fade.progress = 1600;
            update_fade(&mut w, services);
            assert_eq!(w.fade.progress, 1600 + 204);
        });
    }

    /// The whole-screen picture pauses the music every frame it is drawn, its picture in or not yet (display.rs:336);
    /// drawn only once in.
    #[test]
    fn screen_picture_pauses_the_music() {
        let mut w = World::default();
        let mut canvas = Canvas::new(crate::FIRST_SCREEN);
        draw_screen_picture(&mut w, &mut canvas, None);
        assert_eq!((w.sound.requests.music_flags & crate::play::MUSIC_PAUSE, canvas.draws().len()), (crate::play::MUSIC_PAUSE, 0));
        w.sound.requests.music_flags = 0;
        draw_screen_picture(&mut w, &mut canvas, Some(TexId(1)));
        assert_eq!((w.sound.requests.music_flags & crate::play::MUSIC_PAUSE, canvas.draws().len()), (crate::play::MUSIC_PAUSE, 1));
    }

    #[test]
    fn screen_position_kept_within_its_range() {
        let mut w = World::default();
        set_screen_position(&mut w, 20, -9);
        assert_eq!((w.options.screen_x, w.options.screen_y, w.picture_offset), (11, -8, Point { x: 11, y: -8 }));
        let mut canvas = Canvas::new(crate::FIRST_SCREEN);
        init_screen(&mut w, &mut canvas, Screen { width: 640, height: 480 });
        assert_eq!(at(&canvas, -192, -192), Point { x: 128, y: 48 });
    }
}
