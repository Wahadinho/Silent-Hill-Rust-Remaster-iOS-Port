// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The camera: the game's camera (`scene::Camera`) as the GPU's view and lens.
//!
//! The view keeps the game's own axes (x right, y down, z ahead of the camera) to the end: the vertex shader turns a
//! world place into the view with the camera's turn undone, then the lens makes it a clip place:
//! `(fx * x, -fy * y, NEAR, z)`. The depth this gives is NEAR / z: 1 at the near plane, falling toward 0 far away and
//! never reaching it, so the depth buffer is reversed (cleared to 0, nearer is greater) with no far plane, in floating
//! point. The scene cuts nothing for being near: as Version 1, it draws a face whole however near the camera it comes,
//! the card cutting it only at the camera itself and holding a depth nearer than the near plane at 1 (scene.wgsl
//! `vs_scene`).
//!
//! **The vertical view** is the game's: its logical screen's height (`camera.screen[1]`, 224 lines unless a state says
//! otherwise) seen from its projection distance (`camera.distance`, in the same lines).
//!
//! **The view's picture aspect** (docs/notes/picture-height.md): the game's
//! world-to-view takes a world height at 3822/4096 of a width or a depth (`PICTURE_ASPECT`), because its 320x224
//! picture was shown on a 4:3
//! screen, and it does so before the camera's turn: its matrix is the turn undone times the aspect. `world_to_view` is
//! that, in that order, so a camera that looks down sees what the game's sees: taken after the turn instead, the whole
//! picture sat about 15 lines times the pitch's tangent lower (4 lines in the street). The size of the lens's vertical
//! view stays `fy = 2 * distance * 3822/4096 / height`, the y row of the view being over the aspect for it. With square
//! pixels (`fx = fy * height / width` of the drawn area), a 4:3 area then shows exactly the original's framing (to
//! 0.03%: 3822/4096 is the game's rounding of 0.9333), and the picture is never stretched. The game's library makes
//! that number from the logical screen's size (`picture_aspect`): 3822 on the 224-line screens, 7645 on the
//! inventory's 320x448, where the item view draws.
//!
//! **The window's real aspect.** The original's 4:3 picture is fitted inside the output (`fitted`): the scene is drawn
//! only in that 4:3 area, with bars beside it (or above and below on a tall window). The item view is drawn into the
//! same area of a picture of its own, with the same lens: the game drew it in its one picture with the 2D, so nothing
//! of it shows outside the screen and it stands where the 2D's screen stands, to the pixel.
//!
//! **The area is whole pixels** (docs/notes/picture-in-whole-pixels.md), as Version 1 places its picture: the side
//! that fills the window as it is, the other its 4:3 rounded down, centred in whole numbers. So the 3D's viewport,
//! the 2D's place and the grey laid over the world have one edge, and no layer takes a pixel the others leave. (With
//! an area of part pixels the card kept the 3D to every pixel the area touched and the 2D to the pixels whose centres
//! were inside: a column of 3D showed beside an event's bars.) The game's screen fills that area, for the 3D as for
//! the 2D: where the window is not 4:3 in whole pixels the area is under a pixel off 4:3, and the lens takes up
//! that part of a pixel (`lens`), so the 3D and the 2D line up at every size as they do at an exact one. A window too
//! small for a line of the picture (under 2 pixels wide) has no area: nothing is drawn, as Version 1 draws nothing.
//!
//! Fixed numbers here, who decided them:
//! - `PICTURE_ASPECT` 3822/4096: the game's own number (game/src/maths/matrix.rs), kept exactly.
//! - `SCREEN_ASPECT` 4:3: the screen the game's pictures were made for (its 3D, and its 2D screens of 320x224,
//!   640x448 and 320x448, all filled a 4:3 picture). The creators' intent, kept so nothing is stretched.
//! - `NEAR` 0.05 m: ours (study 2, piece 3), where the depth reaches its nearest. No far plane.

use engine::scene::Camera;

/// The game's world-to-view height (a world height taken at 3822 of 4096): its 320x224 picture shown at 4:3.
pub const PICTURE_ASPECT: f32 = 3822.0 / 4096.0;

/// The game's world-to-view height for its logical screen `screen` (width, lines), as the game's graphics library
/// makes it from the screen's size when the screen is set up: (lines << 14) / width / 3 of 4096, in whole numbers
/// (3822 for 320x224 and 640x448, 7645 for the inventory's 320x448): a 4:3 picture's pixels' shape. None for a
/// screen of no size.
pub fn picture_aspect(screen: [f32; 2]) -> Option<f32> {
    let (width, lines) = (screen[0] as i32, screen[1] as i32);
    if width <= 0 || lines <= 0 {
        return None;
    }
    Some(((lines << 14) / width / 3) as f32 / 4096.0)
}

/// The shape of the picture the game's screens were made for: width over height.
pub const SCREEN_ASPECT: f32 = 4.0 / 3.0;

/// The view depth where the depth reaches its nearest (1), in metres (ours); anything nearer is drawn at 1. There is
/// no far plane.
pub const NEAR: f32 = 0.05;

/// An area of a picture, in pixels from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The game's 4:3 screen in a `width` x `height` picture, in whole pixels, by Version 1's rule for its picture's place
/// (its `picture_rect_sized`, Fill): the height the 4:3 that fits takes (the picture's height, or its width's 3/4
/// rounded down, whichever is less), the width that height's 4/3 rounded down (never more than the picture's), centred
/// in whole numbers. Empty when the picture is too narrow for a line (under 2 pixels).
pub fn fitted(width: u32, height: u32) -> Area {
    let (w, h) = (u64::from(width), u64::from(height));
    let down = h.min(w * 3 / 4);
    let across = (down * 4 / 3).min(w);
    Area { x: ((w - across) / 2) as f32, y: ((h - down) / 2) as f32, width: across as f32, height: down as f32 }
}

/// Where the game's whole screen (`screen`: its own pixels) lies on a picture of `size` showing only its piece `window`
/// (x, y, width, height in the screen's pixels): the piece fills the picture, the rest of the screen past its edges.
pub fn window_area(window: [f32; 4], screen: [u32; 2], size: [u32; 2]) -> Area {
    let [x, y, w, h] = window;
    let (sx, sy) = (size[0] as f32 / w.max(1e-3), size[1] as f32 / h.max(1e-3));
    Area { x: -x * sx, y: -y * sy, width: screen[0] as f32 * sx, height: screen[1] as f32 * sy }
}

/// The lens `lens` of the game's whole screen made to draw its piece `window` alone (`window_area`), and the piece's
/// middle as the scene's `pick` (clip x = fx * x - pick x * depth: the piece's middle at the picture's).
pub fn window_lens(lens: Lens, window: [f32; 4], screen: [u32; 2]) -> (Lens, [f32; 2]) {
    let [x, y, w, h] = window;
    let [sw, sh] = screen.map(|v| v.max(1) as f32);
    let (kx, ky) = (sw / w.max(1e-3), sh / h.max(1e-3));
    let middle = [(x + w / 2.0) / (sw / 2.0) - 1.0, 1.0 - (y + h / 2.0) / (sh / 2.0)];
    (Lens { fx: lens.fx * kx, fy: lens.fy * ky, near: lens.near }, [middle[0] * kx, middle[1] * ky])
}

/// The lens: clip x = `fx` * view x, clip y = -`fy` * view y (the view's y is down), clip w = view depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub fx: f32,
    pub fy: f32,
    pub near: f32,
}

/// The lens for `camera` drawn into the game's screen, an area `width` x `height` pixels (`fitted`'s): the scene and
/// the item view alike. None when the camera sets no view (no distance or no screen: nothing 3D this step) or the
/// area is empty.
pub fn lens(camera: &Camera, width: f32, height: f32) -> Option<Lens> {
    let (distance, lines) = (camera.distance, camera.screen[1]);
    if !(distance > 0.0 && lines > 0.0 && width > 0.0 && height > 0.0) {
        return None;
    }
    let aspect = picture_aspect(camera.screen)?;
    let fy = 2.0 * distance * aspect / lines;
    // Square pixels on an area of exactly 4:3 (the last number is then exactly 1). In whole pixels the area can be a
    // little off 4:3, and the view fills it as the 2D does.
    let fx = fy * height / width * ((width * 3.0) / (height * 4.0));
    Some(Lens { fx, fy, near: NEAR })
}

/// World to view, the game's: the camera's world system undone (its turn inverted, its place taken away), a world
/// height taken at the picture's aspect before that turn, as three rows of (turn | move); the y row over the aspect,
/// which the lens carries (`lens`). So x and depth are the game's, and `fy` times y is the game's height on the screen.
/// None when the camera's turn has no inverse or there is no screen.
pub fn world_to_view(camera: &Camera) -> Option<[[f32; 4]; 3]> {
    let aspect = picture_aspect(camera.screen)? as f64;
    let r = camera.world.rotation.map(|row| row.map(|v| v as f64));
    let t = camera.world.translation.map(|v| v as f64);
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = [
        [
            (r[1][1] * r[2][2] - r[1][2] * r[2][1]) / det,
            (r[0][2] * r[2][1] - r[0][1] * r[2][2]) / det,
            (r[0][1] * r[1][2] - r[0][2] * r[1][1]) / det,
        ],
        [
            (r[1][2] * r[2][0] - r[1][0] * r[2][2]) / det,
            (r[0][0] * r[2][2] - r[0][2] * r[2][0]) / det,
            (r[0][2] * r[1][0] - r[0][0] * r[1][2]) / det,
        ],
        [
            (r[1][0] * r[2][1] - r[1][1] * r[2][0]) / det,
            (r[0][1] * r[2][0] - r[0][0] * r[2][1]) / det,
            (r[0][0] * r[1][1] - r[0][1] * r[1][0]) / det,
        ],
    ];
    Some(std::array::from_fn(|row| {
        let over = if row == 1 { 1.0 / aspect } else { 1.0 };
        let m = [inv[row][0] * over, inv[row][1] * aspect * over, inv[row][2] * over];
        let moved = -(m[0] * t[0] + m[1] * t[1] + m[2] * t[2]);
        [m[0] as f32, m[1] as f32, m[2] as f32, moved as f32]
    }))
}

/// The world's way of one step across the screen (`c` 0) or down it (`c` 1) in the view, whatever the camera's turn:
/// `world_to_view` turns it into exactly that step. What a thing drawn square to the screen spreads along.
pub fn screen_way(camera: &Camera, c: usize) -> [f32; 3] {
    let r = camera.world.rotation;
    let a = picture_aspect(camera.screen).unwrap_or(1.0);
    if c == 0 { [r[0][0], r[1][0] / a, r[2][0]] } else { [r[0][1] * a, r[1][1], r[2][1] * a] }
}

/// A world place in the view (`rows` from `world_to_view`).
pub fn in_view(rows: &[[f32; 4]; 3], p: [f32; 3]) -> [f32; 3] {
    rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

/// One pixel of the game's own screen drawn alone (the game's question, `scene::Probe`): the lens and its move (`pick`:
/// clip x and y taken away per view depth) that make the pixel of the game's screen centred on a world place the whole
/// of a picture of one pixel, and that place's view depth. The game's screen is its logical screen (`camera.screen`,
/// 320 by 224 pixels unless a state says otherwise) filling a 4:3 area, as it fills the picture: so the pixel is the
/// game's, the same at every size of window and picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GamePixel {
    pub lens: Lens,
    pub pick: [f32; 2],
    pub depth: f32,
}

impl GamePixel {
    /// The game's screen pixel centred on the world place `p` seen by `camera` (`rows` its world to view). None when
    /// the camera sets no view or the place is nearer than the near plane or behind the camera.
    pub fn at(camera: &Camera, rows: &[[f32; 4]; 3], p: [f32; 3]) -> Option<GamePixel> {
        let screen = lens(camera, SCREEN_ASPECT, 1.0)?;
        let v = in_view(rows, p);
        if !(v[2] > screen.near) {
            return None;
        }
        // The place in the screen's clip space (x right, y up), and the game's pixels across and down it.
        let (cx, cy) = (screen.fx * v[0] / v[2], -screen.fy * v[1] / v[2]);
        let (across, down) = (camera.screen[0], camera.screen[1]);
        let one = Lens { fx: screen.fx * across, fy: screen.fy * down, near: screen.near };
        Some(GamePixel { lens: one, pick: [cx * across, cy * down], depth: v[2] })
    }

    /// The whole picture's view for the view test (renderer `gather`): the lens `lens` and its move `pick` made
    /// `margin` times wider, and its near side at the camera itself, never at the lens's near plane: the scene draws a
    /// face whole however near the camera it comes (what-we-changed, Faces at the camera), so only a box wholly behind
    /// the camera lies past it (at the near plane, a wall the camera grazes, wholly within it, was left out).
    pub fn whole_view(lens: Lens, pick: [f32; 2], margin: f32) -> GamePixel {
        GamePixel { lens: Lens { fx: lens.fx / margin, fy: lens.fy / margin, near: 0.0 }, pick: [pick[0] / margin, pick[1] / margin], depth: 0.0 }
    }

    /// Whether anything inside the world box with these `corners` can cover the pixel: false when every corner lies
    /// past the same side of the pixel's view (its four sides, or nearer than the near plane). A box is convex, so then
    /// nothing in it reaches the pixel.
    pub fn may_cover(&self, rows: &[[f32; 4]; 3], corners: impl IntoIterator<Item = [f32; 3]>) -> bool {
        // Bits of the sides every corner is past: right, left, below, above, before the near plane.
        let mut past_all = 0b11111u8;
        for c in corners {
            let v = in_view(rows, c);
            let (x, y, w) = (self.lens.fx * v[0] - self.pick[0] * v[2], -self.lens.fy * v[1] - self.pick[1] * v[2], v[2]);
            let past = (x > w) as u8 | ((x < -w) as u8) << 1 | ((y > w) as u8) << 2 | ((y < -w) as u8) << 3 | ((w < self.lens.near) as u8) << 4;
            past_all &= past;
            if past_all == 0 {
                return true;
            }
        }
        past_all == 0
    }
}

/// The eight corners of the box `bounds` (least x, y, z, then most) placed by `world`.
pub fn box_corners<'a>(world: &'a engine::scene::Transform, bounds: &'a [f32; 6]) -> impl Iterator<Item = [f32; 3]> + 'a {
    (0..8).map(move |k| {
        let corner = [bounds[if k & 1 == 0 { 0 } else { 3 }], bounds[if k & 2 == 0 { 1 } else { 4 }], bounds[if k & 4 == 0 { 2 } else { 5 }]];
        world.apply(corner)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The view test keeps a part the camera grazes, wholly nearer than the lens's near plane (the scene draws it whole
    /// up to the camera), and leaves out one wholly behind the camera or wholly beside the picture.
    #[test]
    fn the_view_test_keeps_a_part_at_the_camera() {
        let view = GamePixel::whole_view(Lens { fx: 0.9, fy: 1.2, near: NEAR }, [0.0, 0.0], 1.05);
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let block = |least: [f32; 3], most: [f32; 3]| box_corners(&engine::scene::Transform::IDENTITY, &[least[0], least[1], least[2], most[0], most[1], most[2]]).collect::<Vec<_>>();
        assert!(view.may_cover(&rows, block([-0.5, -0.5, 0.01], [0.5, 0.5, 0.04])), "a wall section 1 to 4 cm ahead");
        assert!(view.may_cover(&rows, block([-0.5, -0.5, -0.3], [0.5, 0.5, 0.02])), "from behind the camera to 2 cm ahead");
        assert!(!view.may_cover(&rows, block([-0.5, -0.5, -0.3], [0.5, 0.5, -0.01])), "wholly behind the camera");
        assert!(!view.may_cover(&rows, block([5.0, -0.5, 1.0], [6.0, 0.5, 2.0])), "wholly beside the picture");
        assert!(view.may_cover(&rows, block([-0.5, -0.5, 1.0], [0.5, 0.5, 2.0])), "ahead, in the picture");
    }

    /// A piece of the game's screen drawn alone: the whole screen is the lens as it is; a piece's lens puts each point
    /// of the screen where the whole picture had it, moved and scaled to the piece (its corners at the picture's), and
    /// the screen lies past the picture's edges as far.
    #[test]
    fn a_piece_of_the_screen() {
        let lens = Lens { fx: 0.9, fy: 1.2, near: NEAR };
        let screen = [320, 224];
        assert_eq!(window_lens(lens, [0.0, 0.0, 320.0, 224.0], screen), (lens, [0.0, 0.0]));
        let window = [40.0, 83.0, 44.0, 44.0];
        let (piece, pick) = window_lens(lens, window, screen);
        // A view point at depth 1 lands, on the whole screen, at the screen's pixel `full`; on the piece's picture at the
        // same pixel less the piece's corner, over its size.
        let ndc_full = |vx: f32, vy: f32| (lens.fx * vx, -lens.fy * vy);
        let ndc_piece = |vx: f32, vy: f32| (piece.fx * vx - pick[0], -piece.fy * vy - pick[1]);
        for (vx, vy) in [(0.1, -0.2), (-0.5, 0.3), (0.0, 0.0)] {
            let (fx, fy) = ndc_full(vx, vy);
            let full = [(fx + 1.0) * 160.0, (1.0 - fy) * 112.0];
            let (px, py) = ndc_piece(vx, vy);
            let on_piece = [(px + 1.0) / 2.0 * window[2], (1.0 - py) / 2.0 * window[3]];
            assert!((on_piece[0] - (full[0] - window[0])).abs() < 1e-3 && (on_piece[1] - (full[1] - window[1])).abs() < 1e-3, "{full:?} {on_piece:?}");
        }
        let a = window_area(window, screen, [88, 88]);
        assert_eq!((a.x, a.y, a.width, a.height), (-80.0, -166.0, 640.0, 448.0));
    }
    use engine::scene::Transform;

    fn camera() -> Camera {
        Camera { world: Transform::IDENTITY, distance: 224.0, screen: [320.0, 224.0], cut: false }
    }

    /// The original's own lens, to check ours against: the game's logical screen over its whole picture, its width
    /// seen from the projection distance and its height at the game's 3822/4096.
    fn original_lens(camera: &Camera) -> Option<Lens> {
        let (distance, [w, h]) = (camera.distance, camera.screen);
        let aspect = picture_aspect(camera.screen)?;
        Some(Lens { fx: 2.0 * distance / w, fy: 2.0 * distance * aspect / h, near: NEAR })
    }

    /// The lens over the game's screen fitted in a picture `width` x `height`.
    fn lens_in(camera: &Camera, width: u32, height: u32) -> Option<Lens> {
        let screen = fitted(width, height);
        lens(camera, screen.width, screen.height)
    }

    /// Version 1's own rectangle for its picture in a `ww` x `wh` window, as its `picture_rect_sized` (Fill, its size
    /// Auto) works it out in `usize`: `fit_h = wh.min(ww * 3 / 4)`, then `centred((dh * 4 / 3).min(ww), dh)`.
    fn version_1s(ww: usize, wh: usize) -> Area {
        let dh = wh.min(ww * 3 / 4);
        let dw = (dh * 4 / 3).min(ww);
        Area { x: ((ww - dw) / 2) as f32, y: ((wh - dh) / 2) as f32, width: dw as f32, height: dh as f32 }
    }

    /// The area is Version 1's own rectangle at every size, wide and tall (the owner's full screen: 2618 x 1964 from
    /// column 203; a tall 1081 x 1920: 1080 x 810, Version 1's rounding taking a column), so whole pixels inside the
    /// picture, at most a pixel short of the exact 4:3 across (under one down) and centred to half a pixel; empty on a picture under 2 pixels
    /// wide, where Version 1 draws nothing.
    #[test]
    fn a_fitted_area_is_version_1s_rectangle() {
        assert_eq!(fitted(3024, 1964), Area { x: 203.0, y: 0.0, width: 2618.0, height: 1964.0 });
        assert_eq!(fitted(1081, 1920), Area { x: 0.0, y: 555.0, width: 1080.0, height: 810.0 });
        assert_eq!(fitted(71, 100), Area { x: 0.0, y: 23.0, width: 70.0, height: 53.0 });
        assert_eq!(fitted(1, 1), Area { x: 0.0, y: 0.0, width: 0.0, height: 0.0 });
        assert_eq!(fitted(2, 1), Area { x: 0.0, y: 0.0, width: 1.0, height: 1.0 });
        let sizes = (1..200u32).flat_map(|w| (1..200u32).map(move |h| (w, h)));
        for (w, h) in sizes.chain([(3024, 1964), (2560, 1440), (1512, 982), (1080, 1920), (1081, 1920), (982, 1512)]) {
            let a = fitted(w, h);
            assert_eq!(a, version_1s(w as usize, h as usize), "{w}x{h}");
            if w < 2 {
                assert_eq!([a.width, a.height], [0.0, 0.0], "{w}x{h}");
                continue;
            }
            let (wf, hf) = (w as f32, h as f32);
            assert!(a.x + a.width <= wf && a.y + a.height <= hf && a.width >= 1.0 && a.height >= 1.0, "{w}x{h}: {a:?}");
            let exact = [wf.min(hf * SCREEN_ASPECT), hf.min(wf / SCREEN_ASPECT)];
            assert!(a.width <= exact[0] + 1e-3 && a.width >= exact[0] - 1.0 - 1e-3, "{w}x{h}: {a:?}");
            assert!(a.height <= exact[1] + 1e-3 && a.height > exact[1] - 1.0, "{w}x{h}: {a:?}");
            assert!((a.width - a.height * SCREEN_ASPECT).abs() < 1.0, "under a pixel off 4:3: {w}x{h}: {a:?}");
            assert!((a.x + a.width / 2.0 - wf / 2.0).abs() <= 0.5 && (a.y + a.height / 2.0 - hf / 2.0).abs() <= 0.5);
        }
    }

    /// On a screen of exactly 4:3 the lens is square pixels' own, to the last bit (what it was before the area was
    /// whole pixels, so the picture there is the same pixel for pixel); on one a part of a pixel off 4:3 the view fills
    /// the screen, across and down, as the 2D does.
    #[test]
    fn the_view_fills_a_screen_in_whole_pixels() {
        let cam = camera();
        let fy = 2.0 * cam.distance * PICTURE_ASPECT / cam.screen[1];
        for (w, h) in [(960u32, 720u32), (640, 480), (1440, 1080), (4, 3), (2880, 2160), (1024, 768)] {
            let a = fitted(w, h);
            assert_eq!([a.width, a.height], [w as f32, h as f32]);
            let l = lens(&cam, a.width, a.height).unwrap();
            assert_eq!((l.fx.to_bits(), l.fy.to_bits()), ((fy * h as f32 / w as f32).to_bits(), fy.to_bits()), "{w}x{h}");
        }
        // The owner's full screen (2618 x 1964 of it), a tall window, a size whose bars are an odd number of pixels:
        // the screen's lines fill the area's height and its width the area's.
        for (w, h) in [(3024, 1964), (1081, 1920), (1512, 982)] {
            let l = lens_in(&cam, w, h).unwrap();
            assert_eq!(l.fy, fy, "{w}x{h}");
            assert!((l.fx / (fy * 0.75) - 1.0).abs() < 1e-6, "{w}x{h}: {}", l.fx);
        }
        assert!(lens_in(&cam, 1, 1).is_none(), "no view in an empty area");
    }

    #[test]
    fn a_4_by_3_area_shows_the_originals_framing() {
        // The original: a point at view (x, y, z) lands x * d / z pixels right of the centre of its 320 wide picture
        // and y * 3822/4096 * d / z below it (of 224).
        let cam = camera();
        let lens = lens_in(&cam, 640, 480).unwrap();
        let (x, y, z) = (1.0f32, 0.5f32, 4.0f32);
        let ours_x = lens.fx * x / z;
        let ours_y = lens.fy * y / z;
        let original_x = x * 224.0 / z / 160.0;
        let original_y = y * PICTURE_ASPECT * 224.0 / z / 112.0;
        assert!((ours_x / original_x - 1.0).abs() < 0.001, "{ours_x} {original_x}");
        assert!((ours_y / original_y - 1.0).abs() < 1e-6, "{ours_y} {original_y}");
        let own = original_lens(&cam).unwrap();
        assert!((own.fx * x / z - original_x).abs() < 1e-6 && (own.fy * y / z - original_y).abs() < 1e-6);
    }

    /// The aspect as the game's library makes it: 3822 for the 224-line screens, 7645 for the inventory's 448 lines
    /// on 320, so a square shows square on the 4:3 picture either way.
    #[test]
    fn the_aspect_by_the_screens_size() {
        assert_eq!(picture_aspect([320.0, 224.0]), Some(PICTURE_ASPECT));
        assert_eq!(picture_aspect([640.0, 448.0]), Some(PICTURE_ASPECT));
        assert_eq!(picture_aspect([320.0, 448.0]), Some(7645.0 / 4096.0));
        assert_eq!(picture_aspect([0.0, 224.0]), None);
        let tall = Camera { screen: [320.0, 448.0], ..camera() };
        let lens = lens_in(&tall, 640, 480).unwrap();
        assert!((lens.fx * 640.0 - lens.fy * 480.0).abs() < 0.01, "a square shows square on 4:3");
    }

    /// A wide window or a tall one shows the game's 4:3 screen whole, in its own area: the same lens as on 4:3.
    #[test]
    fn a_wide_or_tall_window_keeps_the_view_and_square_pixels() {
        let cam = camera();
        let four_three = lens_in(&cam, 640, 480).unwrap();
        for (w, h) in [(1920, 1080), (480, 960)] {
            let a = fitted(w, h);
            let l = lens_in(&cam, w, h).unwrap();
            assert_eq!(l.fy, four_three.fy, "{w}x{h}");
            assert!((l.fx - four_three.fx).abs() < 1e-6, "{w}x{h}");
            assert!((l.fx * a.width - l.fy * a.height).abs() < 1e-3, "square pixels");
        }
    }

    #[test]
    fn fitted_areas_are_centred() {
        assert_eq!(fitted(1600, 900), Area { x: 200.0, y: 0.0, width: 1200.0, height: 900.0 });
        assert_eq!(fitted(400, 600), Area { x: 0.0, y: 150.0, width: 400.0, height: 300.0 });
        assert_eq!(fitted(960, 720), Area { x: 0.0, y: 0.0, width: 960.0, height: 720.0 });
    }

    /// A camera 2 m right of the origin and 1 m up (y is down), looking down by `s` over `c`.
    fn looking_down(s: f32, c: f32) -> Camera {
        let rotation = [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]];
        Camera { world: Transform { rotation, translation: [2.0, -1.0, 0.0] }, ..camera() }
    }

    /// The game's own: world to view is the camera's turn undone times the aspect, on the camera's place taken away;
    /// a point lands `224 x / z` right of the screen's centre and `224 y / z` below it.
    fn games_screen(cam: &Camera, p: [f32; 3]) -> [f32; 2] {
        let r = cam.world.rotation;
        let t = cam.world.translation;
        let d = [p[0] - t[0], (p[1] - t[1]) * PICTURE_ASPECT, p[2] - t[2]];
        let v: [f32; 3] = std::array::from_fn(|i| r[0][i] * d[0] + r[1][i] * d[1] + r[2][i] * d[2]);
        [224.0 * v[0] / v[2], 224.0 * v[1] / v[2]]
    }

    #[test]
    fn a_point_lands_where_the_games_view_puts_it() {
        let (s, c) = (15f32.to_radians().sin(), 15f32.to_radians().cos());
        for cam in [looking_down(s, c), looking_down(0.0, 1.0), looking_down(c, s)] {
            let rows = world_to_view(&cam).unwrap();
            let own = original_lens(&cam).unwrap();
            for p in [[0.0, 0.0, 6.0], [1.0, 2.0, 3.0], [-4.0, 0.5, 9.0], [3.0, -2.0, 20.0]] {
                let v = in_view(&rows, p);
                let ours = [own.fx * v[0] / v[2] * 160.0, own.fy * v[1] / v[2] * 112.0];
                let games = games_screen(&cam, p);
                assert!((ours[0] - games[0]).abs() < 1e-3 && (ours[1] - games[1]).abs() < 1e-3, "{ours:?} {games:?}");
            }
        }
        assert!(lens_in(&Camera::default(), 10, 10).is_none(), "no view without a distance");
    }

    #[test]
    fn looking_down_lifts_the_picture_by_the_aspect_before_the_turn() {
        // The street's camera, 15 degrees down: a point far ahead on the eye's level, seen with the aspect after the
        // turn and as the game does.
        let (s, c) = (15f32.to_radians().sin(), 15f32.to_radians().cos());
        let cam = looking_down(s, c);
        let far = [2.0, -1.0, 500.0];
        let after_the_turn = 224.0 * PICTURE_ASPECT * (-s * 500.0) / (c * 500.0);
        let lifted = games_screen(&cam, far)[1] - after_the_turn;
        assert!((lifted + 4.0).abs() < 0.1, "about 4 lines higher, {lifted}");
    }

    #[test]
    fn a_screen_way_is_one_step_along_the_screen() {
        let (s, c) = (40f32.to_radians().sin(), 40f32.to_radians().cos());
        let cam = looking_down(s, c);
        let rows = world_to_view(&cam).unwrap();
        let at = [1.0, 2.0, 7.0];
        let from = in_view(&rows, at);
        for (axis, step) in [(0usize, [1.0, 0.0, 0.0]), (1, [0.0, 1.0, 0.0])] {
            let w = screen_way(&cam, axis);
            let to = in_view(&rows, [at[0] + w[0], at[1] + w[1], at[2] + w[2]]);
            for k in 0..3 {
                assert!((to[k] - from[k] - step[k]).abs() < 1e-5, "{axis}: {to:?} {from:?}");
            }
        }
    }
}
