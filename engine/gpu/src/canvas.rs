// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The game's 2D canvas (engine::draw2d) made into corners for the card, drawn over the graded scene (into the
//! floating-point picture, before the final pass).
//!
//! The canvas's coordinate space (its `Screen`: 320x224, 640x448 or 320x448) fills the 4:3 picture the game's screens
//! were made for, fitted in the middle of the picture (`camera::fitted`), so nothing is stretched and the 2D lines up
//! with the original's framing of the 3D. Draws are painted in the canvas's own order (the back layer first, then in
//! the order added): that is the 2D's order as the game decided it, never a sort by depth. Draws that need the same
//! blend and picture one after another become one draw on the card.
//!
//! A picture's texels keep their marks: clear texels are never drawn, solid ones are drawn as they are, see-through
//! ones with the draw's blend (a blended picture is drawn as two runs, its solid texels then its see-through ones).
//! A shape with no picture and a blend is blended whole.
//!
//! Each draw is one write by the renderer's one rule (output.wgsl `laid`), so a corner also says whether the draw is
//! dithered and whether it is a shape of its own colour or a picture's texels, and carries the draw's one colour (a
//! shape's of one colour, or a picture's tint) as the game's bytes. Which draws are dithered is Version 1's rule (its
//! raster.rs): where the game has the dither on, a shaded shape and a line; never a fill nor a shape of one colour. A
//! picture is dithered where the draw says so: the console dithers a picture drawn as a tinted shape (its tint 128,
//! the texel as it is, included: the inventory's portrait) and never one drawn raw or as a rectangle, which the canvas
//! cannot tell from its tint, so the game's draw says which it is.
//!
//! An averaged draw is done as Version 1 does it, on the whole values of what is under it (output.wgsl `fs_canvas`):
//! each is a run of its own, with the area of the picture it covers (`Run::under`), which the renderer copies aside
//! for it to read before it draws.
//!
//! The item view (gpu::item_view, its own 3D picture) is laid in the canvas's order as one more run (`Source::View`):
//! over the draws on its layer and the layers behind, under the layers in front; its picture already weights each
//! colour by how much of the pixel it covers, so it is laid over what is there in one step.

use engine::draw2d::{Canvas, Corners, Plane, Point, Rect, Rgb, Shape, TexId, Tint};
use engine::scene::Blend;

use crate::camera::{Area, fitted};

/// The bytes of one 2D corner: place (3 x f32, the output's clip space: x, y and w, 1 but on a plane), texel place
/// (2 x f32), colour (4 x f32: a shaded shape's corner colour, the game's bytes), which texels with the draw's flags,
/// and the blend with the draw's one colour or tint in the game's bytes (2 x u32: output.wgsl `Shape::info`).
pub const CORNER_BYTES: u64 = 44;

pub const CORNER_ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Float32x2,
    2 => Float32x4,
    3 => Uint32x2,
];


/// What a run's texels come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A picture of the game's.
    Picture(TexId),
    /// No picture: a white texel, solid.
    WhiteSolid,
    /// No picture: a white texel, see-through (the shape is blended whole).
    WhiteSeeThrough,
    /// The item view's picture, laid over what is there by how much of each pixel it covers.
    View,
}

/// The item view laid in the canvas: over the draws on `layer` and the layers behind it; its picture `size` pixels,
/// the size of the picture the canvas is painted over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewRun {
    pub layer: u16,
    pub size: [u32; 2],
}

/// The pipeline a run is drawn with: its blend's (`blend_code`), or the item view's after them.
pub fn pipeline_code(run: &Run) -> usize {
    match run.source {
        Source::View => VIEW_PIPELINE,
        _ => blend_code(run.blend) as usize,
    }
}

/// The item view's pipeline among the canvas's (after the five blends').
pub const VIEW_PIPELINE: usize = 5;
/// A subtracted run's hold: what is under it held at black, drawn just after it over the same corners (the game's
/// subtract stops at black for each draw, so the next draw starts from black, never below it).
pub const HOLD_PIPELINE: usize = 6;
/// An added run's hold (a quarter added too): what is under it held at the game's white, drawn just after it over the
/// same corners (the game's add stops at white for each draw, so a subtract after it starts from white, never above).
pub const HOLD_WHITE_PIPELINE: usize = 7;
pub const PIPELINES: usize = 8;

/// Corners drawn with one blend and one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub blend: Blend,
    pub source: Source,
    pub first: u32,
    pub count: u32,
    /// An averaged run: the area of the picture it covers (left, top, width, height, in pixels), which it reads under
    /// it.
    pub under: Option<[u32; 4]>,
}

/// Corners of added draws that are one kind of light, from one source (a quarter added: each corner's own blend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightRun {
    pub source: Source,
    pub first: u32,
    pub count: u32,
    pub kind: &'static str,
}

/// Which texels a run draws (as the shader reads it).
const ALL: u32 = 0;
const SOLID: u32 = 1;
const SEE_THROUGH: u32 = 2;
/// Beside them in the same word: the draw is dithered; the draw is a shape of its own colour (no picture); that colour
/// is spread across the shape from its corners (a shaded shape).
const DITHERED: u32 = 4;
const OWN_COLOUR: u32 = 8;
const SHADED: u32 = 16;
/// The draw is the game's text (the canvas's tag for it: HDR lifts it on its own, hdr.wgsl `TEXT`).
const TEXT: u32 = 32;
/// The draw is a light the game draws as its own layer, added (`Canvas::add_light`; hdr.wgsl `LIGHT_2D`): it leaves the
/// 3D's light under it as it is.
const LIGHT: u32 = 64;
/// The draw is the Brightness Level's grey (the canvas's tag for it, `Canvas::grey`; hdr.wgsl `GREY_2D`): under HDR the
/// pixel stays what it was under it.
const GREY: u32 = 128;
/// The draw is a picture of full colour (the canvas's tag for it, `Canvas::full_colour`; output.wgsl `FULL_COLOUR`): each
/// texel written as a shaded shape's colour.
const FULL_COLOUR: u32 = 256;
/// The draw is a light the effects' area takes (`Canvas::add_light` or `add_plain_light`, its kind not among those the
/// frame keeps as today: engine::scene `Frame::dots_kept_today`), added: every pixel it writes to is in the effects'
/// area, so its write is the area's (output.wgsl `dithered_write`: the console's own, or Full Color with Effects Full
/// Color), and it marks the area (`Painting::area_lights`; renderer.rs `canvas_marks`).
const AREA_LIGHT: u32 = 512;

pub fn blend_code(blend: Blend) -> u32 {
    match blend {
        Blend::Opaque => 0,
        Blend::Add => 1,
        // (Held at black only as an effect in the scene, which draws its hold as a draw of its own.)
        Blend::Subtract | Blend::SubtractHeld => 2,
        Blend::Average => 3,
        Blend::AddQuarter => 4,
    }
}

/// The Brightness Level's grey laid by the grade (output.wgsl `fs_grade`) where nothing of the 2D lies under it (it is
/// the first thing painted): one colour, added, on a rectangle along the pixels (`folded`). The grade adds it to each
/// pixel whose middle it covers by the 2D's own write and holds it at the game's white, as the draw and its added run's
/// hold do; so it is no 2D draw over the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grey {
    /// The pixels it covers: those whose middles lie from `left`, `top` up to `right`, `bottom` (not on them).
    pub area: [f32; 4],
    /// Its colour, the game's bytes.
    pub rgb: [u8; 3],
    /// Laid as a write the game dithers (`DITHERED`).
    pub dithered: bool,
}

/// The canvas's corners for an output `width` x `height` pixels, and the runs drawing them.
#[derive(Debug, Default)]
pub struct Painting {
    pub bytes: Vec<u8>,
    pub runs: Vec<Run>,
    /// The Brightness Level's grey, laid by the grade instead of among the runs (`Grey`).
    pub grey: Option<Grey>,
    /// The added draws that are lights (`Canvas::add_light`), for HDR's light layer: their corners, in the order painted.
    pub lights: Vec<LightRun>,
    /// The added draws that are lights the effects' area takes (`AREA_LIGHT`), for its marks: their corners, in the
    /// order painted, and the pixels they can cover (left, top, right, bottom: from the first up to the last, not
    /// included; none: no such draw).
    pub area_lights: Vec<LightRun>,
    pub area_reach: Option<[u32; 4]>,
    /// A draw of the game's text is painted (HDR lifts it on its own: gpu::hdr `steps`).
    pub text: bool,
    corners: u32,
    /// The output's size in pixels.
    output: [u32; 2],
    /// Widescreen (engine::picture `Widescreen`): the left and right of the 3D's area in the output's pixels where it is
    /// wider than the game's screen (none: as wide). A plain cover of the game's whole screen reaches them (`widened`).
    pub reach: Option<[f32; 2]>,
    /// The pixels the pictures painted cover (left, top, right, bottom; none: no picture): with Widescreen, a picture
    /// laid past the game's screen (the zoomed movies) is shown there (renderer `screen_alone`).
    pub pictures_cover: Option<[f32; 4]>,
}

/// The canvas's place on the output.
#[derive(Clone, Copy, Debug)]
struct Mapping {
    area: Area,
    scale: [f32; 2],
    output: [f32; 2],
}

impl Mapping {
    /// A point of the canvas (its units) in the output's clip space.
    fn clip(&self, x: f32, y: f32) -> [f32; 3] {
        self.clip_at(x, y, 1.0)
    }

    /// The point (`x` / `w`, `y` / `w`) of the canvas in the output's clip space, its depth kept for the card's divide.
    fn clip_at(&self, x: f32, y: f32, w: f32) -> [f32; 3] {
        let px = self.area.x * w + x * self.scale[0];
        let py = self.area.y * w + y * self.scale[1];
        [px / self.output[0] * 2.0 - w, w - py / self.output[1] * 2.0, w]
    }
}

impl Painting {
    /// The canvas painted onto the 4:3 middle of an output `width` x `height`; `detail_of` gives a picture's detail,
    /// its texels across and down to each of the game's (1, 1 but for a finer picture; None: not on the card, so its
    /// draws are left out).
    pub fn of(canvas: &Canvas, width: u32, height: u32, detail_of: impl Fn(TexId) -> Option<[u32; 2]>) -> Painting {
        let mut painting = Painting::default();
        painting.paint(canvas, width, height, fitted(width, height), None, &engine::hdr::KINDS, detail_of);
        painting
    }

    /// Emptied, keeping its room.
    pub fn clear(&mut self) {
        self.bytes.clear();
        self.runs.clear();
        self.lights.clear();
        self.area_lights.clear();
        self.area_reach = None;
        self.text = false;
        self.grey = None;
        self.corners = 0;
        self.reach = None;
        self.pictures_cover = None;
    }

    /// The canvas painted after what is painted already (as `of`) into the game's screen `area` of a `width` x `height`
    /// picture (`camera::fitted`'s 4:3 at native; the whole picture drawn below the screen's pixels), the item view
    /// laid among its layers (`view`); the 2D lights are in the effects' area but those whose kinds the frame keeps as
    /// today (`kept`: engine::scene `Frame::dots_kept_today`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, canvas: &Canvas, width: u32, height: u32, area: Area, view: Option<ViewRun>, kept: &[&str], detail_of: impl Fn(TexId) -> Option<[u32; 2]>) {
        let painting = self;
        let screen = canvas.screen();
        if screen.width == 0 || screen.height == 0 || width == 0 || height == 0 {
            if let Some(v) = view {
                painting.view(v);
            }
            return;
        }
        let mut view = view;
        painting.output = [width, height];
        let map = Mapping {
            area,
            scale: [area.width / screen.width as f32, area.height / screen.height as f32],
            output: [width as f32, height as f32],
        };
        // (Widescreen: the 3D's area's edges in the canvas's units, a whole unit out.)
        let reach = painting.reach.map(|[left, right]| [((left - area.x) / map.scale[0]).floor() as i32, ((right - area.x) / map.scale[0]).ceil() as i32]);
        for (draw, light) in canvas.painting_order_with_kinds() {
            if let Some(v) = view.filter(|v| draw.layer < v.layer) {
                painting.view(v);
                view = None;
            }
            let shape = reach.map_or(draw.shape, |r| widened(draw.shape, screen.width as i32, r));
            let (source, corners) = match shape {
                Shape::Picture { tex, src, dst, .. } => {
                    let Some(detail) = detail_of(tex) else { continue };
                    (Source::Picture(tex), picture_corners(&map, src, dst, detail))
                }
                Shape::OnPlane { tex, src, plane, at, .. } => {
                    let Some(detail) = detail_of(tex) else { continue };
                    (Source::Picture(tex), plane_corners(&map, [screen.width as f32 / 2.0, screen.height as f32 / 2.0], src, plane, at, detail))
                }
                Shape::Fill { rect, rgb } => {
                    let (x0, y0) = (rect.x as f32, rect.y as f32);
                    let (x1, y1) = (x0 + rect.width as f32, y0 + rect.height as f32);
                    let c = colour(rgb);
                    (Source::WhiteSolid, quad(&map, [[x0, y0], [x1, y0], [x0, y1], [x1, y1]], [c; 4]))
                }
                Shape::Flat { corners, rgb } => (Source::WhiteSolid, shape_corners(&map, corners, [colour(rgb); 4])),
                Shape::Shaded { corners, rgb } => (Source::WhiteSolid, shape_corners(&map, corners, rgb.map(colour))),
                Shape::Line { from, to, rgb } => (Source::WhiteSolid, line(&map, from, to, colour(rgb))),
            };
            // What the draw is (Version 1's raster.rs): the draw's one colour or tint, and whether there is shading or
            // a tint to dither.
            let (kind, one, shading) = match shape {
                Shape::Picture { tint, .. } | Shape::OnPlane { tint, .. } => (0, tint_bytes(tint), true),
                Shape::Fill { rgb, .. } | Shape::Flat { rgb, .. } => (OWN_COLOUR, bytes(rgb), false),
                Shape::Line { rgb, .. } => (OWN_COLOUR, bytes(rgb), true),
                Shape::Shaded { .. } => (OWN_COLOUR | SHADED, [0; 3], true),
            };
            let text = if canvas.text == Some(draw.kind) { TEXT } else { 0 };
            let grey = if canvas.grey == Some(draw.kind) { GREY } else { 0 };
            let full = if canvas.full_colour == Some(draw.kind) && kind == 0 { FULL_COLOUR } else { 0 };
            let flags = kind | text | grey | full | if draw.dither && shading { DITHERED } else { 0 };
            let is_picture = matches!(source, Source::Picture(_));
            // (A light's added write alone is its light: Version 1's light layers over the picture are all added.)
            let added = light.filter(|_| matches!(draw.blend, Blend::Add | Blend::AddQuarter));
            let light = added.filter(|(_, hdr)| *hdr).map(|(kind, _)| kind);
            let taken = added.map(|(kind, _)| kind).filter(|kind| !kept.contains(kind));
            let lit = if light.is_some() { LIGHT } else { 0 } | if taken.is_some() { AREA_LIGHT } else { 0 };
            // The grey with nothing painted under it: laid by the grade.
            if grey != 0 && painting.corners == 0 && draw.blend == Blend::Add && light.is_none() {
                if let Some(g) = folded(&corners, flags, one, painting.output) {
                    painting.grey = Some(g);
                    continue;
                }
            }
            painting.text |= text != 0;
            if matches!(shape, Shape::Picture { .. }) {
                let [x, y, w, h] = covered(&corners, painting.output).map(|v| v as f32);
                let c = painting.pictures_cover.get_or_insert([x, y, x + w, y + h]);
                *c = [c[0].min(x), c[1].min(y), c[2].max(x + w), c[3].max(y + h)];
            }
            let mut push = |blend, source, which| painting.push(blend, source, which | flags, one, &corners);
            match (draw.blend, is_picture) {
                (Blend::Opaque, _) => push(Blend::Opaque, source, ALL),
                (blend, true) => {
                    push(Blend::Opaque, source, SOLID);
                    push(blend, source, SEE_THROUGH | lit);
                }
                (blend, false) => push(blend, Source::WhiteSeeThrough, ALL | lit),
            }
            let count = corners.len() as u32;
            let (first, source) = (painting.corners - count, if is_picture { source } else { Source::WhiteSeeThrough });
            if let Some(kind) = light {
                light_run(&mut painting.lights, LightRun { source, first, count, kind });
            }
            if let Some(kind) = taken {
                light_run(&mut painting.area_lights, LightRun { source, first, count, kind });
                let [x, y, w, h] = covered(&corners, painting.output);
                let r = painting.area_reach.get_or_insert([x, y, x + w, y + h]);
                *r = [r[0].min(x), r[1].min(y), r[2].max(x + w), r[3].max(y + h)];
            }
        }
        if let Some(v) = view {
            painting.view(v);
        }
    }

    /// The item view's picture laid over the whole output, texel for pixel of its own size.
    pub fn view(&mut self, v: ViewRun) {
        let [w, h] = v.size.map(|n| n as f32);
        let clip = [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, -1.0, 1.0], [1.0, -1.0, 1.0]];
        let places = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]];
        let corners = six(|k| (clip[k], places[k], [1.0; 4]));
        self.push(Blend::Opaque, Source::View, ALL, [0; 3], &corners);
    }

    /// `corners` drawn with `blend` from `source`, the texels and the draw's flags `which`, the draw's one colour or
    /// tint `one` (the game's bytes).
    fn push(&mut self, blend: Blend, source: Source, which: u32, one: [u8; 3], corners: &[Painted]) {
        let blend_and_one = blend_code(blend) | u32::from(one[0]) << 8 | u32::from(one[1]) << 16 | u32::from(one[2]) << 24;
        for (position, place, colour) in corners {
            let mut corner = [0u8; CORNER_BYTES as usize];
            let words = position.iter().chain(place).chain(colour).map(|v| v.to_le_bytes());
            let words = words.chain([which, blend_and_one].map(|v| v.to_le_bytes()));
            for (b, w) in corner.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                b.copy_from_slice(&w);
            }
            self.bytes.extend_from_slice(&corner);
        }
        let n = corners.len() as u32;
        // An averaged draw reads what is under it: a run of its own, with the area it covers.
        if blend == Blend::Average {
            let under = covered(corners, self.output);
            self.runs.push(Run { blend, source, first: self.corners, count: n, under: Some(under) });
        } else {
            match self.runs.last_mut() {
                Some(run) if run.blend == blend && run.source == source => run.count += n,
                _ => self.runs.push(Run { blend, source, first: self.corners, count: n, under: None }),
            }
        }
        self.corners += n;
    }
}

/// A light's corners added to `runs`: to the last run where they follow it, of the same kind and source.
fn light_run(runs: &mut Vec<LightRun>, light: LightRun) {
    match runs.last_mut() {
        Some(run) if run.kind == light.kind && run.source == light.source && run.first + run.count == light.first => run.count += light.count,
        _ => runs.push(light),
    }
}

/// A shape of its own colour (`flags`, `one`) on `corners` as the grey the grade lays (`Grey`): one colour, two triangles
/// making a rectangle along the pixels of an output `size`, each edge a 32nd of a pixel or more from the pixels' middles
/// (so the card, which places an edge to a far finer step, covers the same pixels); else none.
fn folded(corners: &[Painted], flags: u32, one: [u8; 3], size: [u32; 2]) -> Option<Grey> {
    let [(tl, _, c0), (tr, _, c1), (bl, _, c2), _, (br, _, c3), _] = corners else { return None };
    let rectangle = [tl, tr, bl, br].iter().all(|p| p[2] == 1.0) && tl[0] == bl[0] && tr[0] == br[0] && tl[1] == tr[1] && bl[1] == br[1];
    if flags & OWN_COLOUR == 0 || !rectangle || tl[0] >= tr[0] || tl[1] <= bl[1] {
        return None;
    }
    let rgb = if flags & SHADED != 0 {
        if [c1, c2, c3].iter().any(|c| c[..3] != c0[..3]) {
            return None;
        }
        [c0[0], c0[1], c0[2]].map(|v| v as u8)
    } else {
        one
    };
    let [w, h] = size.map(|v| v as f32);
    let area = [(tl[0] + 1.0) / 2.0 * w, (1.0 - tl[1]) / 2.0 * h, (tr[0] + 1.0) / 2.0 * w, (1.0 - bl[1]) / 2.0 * h];
    let clear = |e: &f32| ((e - 0.5) - (e - 0.5).round()).abs() >= 1.0 / 32.0;
    let (rgb, dithered) = once_a_frame(rgb, flags & DITHERED != 0);
    area.iter().all(clear).then_some(Grey { area, rgb, dithered })
}

/// A one-colour write `rgb` the game dithers (`dithered`) whose every colour is 4 over one of the console's 5-bit steps
/// is that step at each of the console's 4x4 dots: v plus the dot (-4 .. 3) never leaves the step, so the console's
/// cut, Full Color's value (4 lower), the jitter's (moved by nothing) and Fine Jitter's (cut to a finer step it lies on)
/// are all the step (output.wgsl `laid`, `jittered`). Handed as that step, written as it is, its dot worked out here
/// once a frame instead of at every pixel. The Brightness Level's grey is one wherever the scene's brightness is on
/// (level x 8 + 4, game::environment `screen_brightness`); one partway, while it fades between two scenes', is
/// handed as it is and jittered at every pixel, as any other.
fn once_a_frame(rgb: [u8; 3], dithered: bool) -> ([u8; 3], bool) {
    if dithered && rgb.iter().all(|v| v % 8 == 4) { (rgb.map(|v| v - 4), false) } else { (rgb, dithered) }
}

/// The pixels `corners` cover on an output `size` (left, top, width, height): every pixel whose middle can lie inside.
fn covered(corners: &[Painted], size: [u32; 2]) -> [u32; 4] {
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (p, _, _) in corners {
        let at = [(p[0] / p[2] + 1.0) / 2.0 * size[0] as f32, (1.0 - p[1] / p[2]) / 2.0 * size[1] as f32];
        for k in 0..2 {
            low[k] = low[k].min(at[k]);
            high[k] = high[k].max(at[k]);
        }
    }
    let from = |k: usize| (low[k].floor().max(0.0) as u32).min(size[k]);
    let to = |k: usize| (high[k].ceil().max(0.0) as u32).min(size[k]);
    let (x, y) = (from(0), from(1));
    [x, y, to(0) - x, to(1) - y]
}

type Painted = ([f32; 3], [f32; 2], [f32; 4]);

/// A shape's corners (three, or six for two triangles), kept in place.
struct Few {
    corners: [Painted; 6],
    n: usize,
}

impl std::ops::Deref for Few {
    type Target = [Painted];
    fn deref(&self) -> &[Painted] {
        &self.corners[..self.n]
    }
}

fn six(f: impl Fn(usize) -> Painted) -> Few {
    let order = [0, 1, 2, 1, 3, 2];
    Few { corners: order.map(f), n: 6 }
}

/// A shaded shape's corner colour: the game's bytes, spread across the shape by the card.
fn colour(rgb: Rgb) -> [f32; 4] {
    [rgb.r as f32, rgb.g as f32, rgb.b as f32, 1.0]
}

fn bytes(rgb: Rgb) -> [u8; 3] {
    [rgb.r, rgb.g, rgb.b]
}

/// A picture's tint as the game's bytes (128: the texel as it is).
fn tint_bytes(tint: Tint) -> [u8; 3] {
    [tint.r, tint.g, tint.b].map(|t| (t * 128.0).round().clamp(0.0, 255.0) as u8)
}

/// Four corners (top left, top right, bottom left, bottom right) as two triangles.
fn quad(map: &Mapping, at: [[f32; 2]; 4], colours: [[f32; 4]; 4]) -> Few {
    six(|k| (map.clip(at[k][0], at[k][1]), [0.0; 2], colours[k]))
}

fn point(p: Point) -> [f32; 2] {
    [p.x as f32, p.y as f32]
}

fn shape_corners(map: &Mapping, corners: Corners, colours: [[f32; 4]; 4]) -> Few {
    match corners {
        Corners::Three(c) => {
            let corners = [0, 1, 2, 0, 0, 0].map(|k| (map.clip(c[k].x as f32, c[k].y as f32), [0.0; 2], colours[k]));
            Few { corners, n: 3 }
        }
        Corners::Four(c) => quad(map, c.map(point), colours),
    }
}

/// Widescreen's one rule for the 2D: a plain shape (one colour or shaded, no picture) that covers the game's whole
/// screen across (from its left edge or before to its right edge or past) covers the 3D's whole area: its corners at or
/// left of the screen's left edge reach `reach`'s left at least, those at or past its right edge `reach`'s right (the
/// fades, the Brightness Level's grey, the black bars of the game's scenes: a cover of the picture, which is now wider).
/// Every other draw, and every picture and text, stays on the game's screen.
fn widened(shape: Shape, width: i32, reach: [i32; 2]) -> Shape {
    let out = |x: i32| if x <= 0 { x.min(reach[0]) } else if x >= width { x.max(reach[1]) } else { x };
    let spans = |xs: &[i32]| xs.iter().any(|&x| x <= 0) && xs.iter().any(|&x| x >= width);
    match shape {
        Shape::Fill { rect, rgb } if spans(&[rect.x, rect.x + rect.width]) => {
            let (x0, x1) = (out(rect.x), out(rect.x + rect.width));
            Shape::Fill { rect: Rect { x: x0, width: x1 - x0, ..rect }, rgb }
        }
        Shape::Flat { corners, rgb } if spans(&xs_of(corners)) => Shape::Flat { corners: corners_out(corners, out), rgb },
        Shape::Shaded { corners, rgb } if spans(&xs_of(corners)) => Shape::Shaded { corners: corners_out(corners, out), rgb },
        other => other,
    }
}

/// The corners' x places (a triangle's three).
fn xs_of(corners: Corners) -> Vec<i32> {
    match corners {
        Corners::Three(c) => c.iter().map(|p| p.x).collect(),
        Corners::Four(c) => c.iter().map(|p| p.x).collect(),
    }
}

/// The corners with their x places moved by `out`.
fn corners_out(corners: Corners, out: impl Fn(i32) -> i32) -> Corners {
    let moved = |p: Point| Point { x: out(p.x), ..p };
    match corners {
        Corners::Three(c) => Corners::Three(c.map(moved)),
        Corners::Four(c) => Corners::Four(c.map(moved)),
    }
}

/// The texel places of `src` (the game's texels) on a picture of `detail` texels to each of the game's.
fn places(src: Rect, detail: [u32; 2]) -> [[f32; 2]; 4] {
    let (dx, dy) = (detail[0] as f32, detail[1] as f32);
    let (u0, v0) = (src.x as f32 * dx, src.y as f32 * dy);
    let (u1, v1) = ((src.x + src.width) as f32 * dx, (src.y + src.height) as f32 * dy);
    [[u0, v0], [u1, v0], [u0, v1], [u1, v1]]
}

fn picture_corners(map: &Mapping, src: Rect, dst: [Point; 4], detail: [u32; 2]) -> Few {
    let places = places(src, detail);
    let at = dst.map(point);
    six(|k| (map.clip(at[k][0], at[k][1]), places[k], [0.0; 4]))
}

/// The picture's `src` on the area `at` of `plane`: each corner where the plane puts it, the eye's depth kept in it, so
/// the card divides by it and the texels follow the perspective. `centre`: the screen's centre on the canvas.
fn plane_corners(map: &Mapping, centre: [f32; 2], src: Rect, plane: Plane, at: [f32; 4], detail: [u32; 2]) -> Few {
    let places = places(src, detail);
    let on = [[at[0], at[1]], [at[0] + at[2], at[1]], [at[0], at[1] + at[3]], [at[0] + at[2], at[1] + at[3]]];
    six(|k| {
        let [x, y] = on[k];
        let point: [f32; 3] = std::array::from_fn(|i| plane.origin[i] + x * plane.x_axis[i] + y * plane.y_axis[i]);
        let w = point[2];
        (map.clip_at(centre[0] * w + point[0] * plane.distance, centre[1] * w + point[1] * plane.distance, w), places[k], [0.0; 4])
    })
}

/// A line one unit wide, from `from` to `to`.
fn line(map: &Mapping, from: Point, to: Point, c: [f32; 4]) -> Few {
    quad(map, line_corners(from, to), [c; 4])
}

fn line_corners(from: Point, to: Point) -> [[f32; 2]; 4] {
    let (a, b) = (point(from), point(to));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let n = (dx * dx + dy * dy).sqrt();
    let side = if n > 0.0 { [-dy / n, dx / n] } else { [0.0, 1.0] };
    let along = if n > 0.0 { [dx / n, dy / n] } else { [1.0, 0.0] };
    // From the first unit to the end of the last.
    let end = [b[0] + along[0], b[1] + along[1]];
    [a, end, [a[0] + side[0], a[1] + side[1]], [end[0] + side[0], end[1] + side[1]]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::draw2d::{Draw, DrawKind, Screen};

    fn fill(layer: u16, blend: Blend, rgb: Rgb) -> Draw {
        let rect = Rect { x: 0, y: 0, width: 320, height: 224 };
        Draw { layer, blend, dither: false, kind: DrawKind(0), shape: Shape::Fill { rect, rgb } }
    }

    #[test]
    fn the_screen_fills_the_4_by_3_middle_of_the_output() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
        canvas.add(fill(0, Blend::Opaque, Rgb::default()));
        let painting = Painting::of(&canvas, 160, 90, |_| None);
        let xs: Vec<f32> = painting
            .bytes
            .as_chunks::<{ CORNER_BYTES as usize }>().0.iter()
            .map(|c| f32::from_le_bytes(c[0..4].try_into().unwrap()))
            .collect();
        // 4:3 of 90 high is 120 wide, from 20 to 140 of 160: clip -0.75 to 0.75.
        let (low, high) = xs.iter().fold((f32::MAX, f32::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        assert!((low + 0.75).abs() < 1e-6 && (high - 0.75).abs() < 1e-6, "{low} {high}");
    }

    /// A plane's corner is where the projection puts it: its clip place over its depth, with the depth kept.
    #[test]
    fn a_plane_keeps_its_depth_for_the_card() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
        let plane = Plane { origin: [0.0, 0.0, 240.0], x_axis: [1.0, 0.0, 0.0], y_axis: [0.0, 0.0, 0.0], distance: 120.0 };
        let shape = Shape::OnPlane { tex: TexId(1), src: Rect { x: 0, y: 0, width: 4, height: 4 }, plane, at: [160.0, 0.0, 0.0, 0.0], tint: Tint::NONE };
        canvas.add(Draw { layer: 1, blend: Blend::Opaque, dither: false, kind: DrawKind(0), shape });
        let painting = Painting::of(&canvas, 320, 240, |_| Some([1, 1]));
        let c = painting.bytes.as_chunks::<{ CORNER_BYTES as usize }>().0[0];
        let at = |i: usize| f32::from_le_bytes(c[i..i + 4].try_into().unwrap());
        // 160 across at half the distance's scale: 80 right of the screen's centre, half way to its edge.
        assert_eq!(at(8), 240.0);
        assert!((at(0) / at(8) - 0.5).abs() < 1e-5, "{}", at(0) / at(8));
    }

    #[test]
    fn same_blends_one_after_another_are_one_run_and_pictures_split_by_their_texels() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
        canvas.add(fill(3, Blend::Opaque, Rgb::default()));
        canvas.add(fill(3, Blend::Opaque, Rgb::default()));
        canvas.add(fill(2, Blend::Add, Rgb::default()));
        let src = Rect { x: 0, y: 0, width: 4, height: 4 };
        let dst = [Point { x: 0, y: 0 }, Point { x: 4, y: 0 }, Point { x: 0, y: 4 }, Point { x: 4, y: 4 }];
        let shape = Shape::Picture { tex: TexId(1), src, dst, tint: Tint::NONE };
        canvas.add(Draw { layer: 1, blend: Blend::Subtract, dither: false, kind: DrawKind(0), shape });
        let painting = Painting::of(&canvas, 320, 240, |_| Some([1, 1]));
        let runs: Vec<(Blend, Source, u32)> = painting.runs.iter().map(|r| (r.blend, r.source, r.count)).collect();
        assert_eq!(
            runs,
            [
                (Blend::Opaque, Source::WhiteSolid, 12),
                (Blend::Add, Source::WhiteSeeThrough, 6),
                (Blend::Opaque, Source::Picture(TexId(1)), 6),
                (Blend::Subtract, Source::Picture(TexId(1)), 6),
            ]
        );
        // A picture not on the card is left out.
        assert_eq!(Painting::of(&canvas, 320, 240, |_| None).runs.len(), 2);
    }

    /// Which draws are dithered is Version 1's rule (raster.rs): with the game's dither on, a shaded shape, a line and a
    /// picture the draw says is dithered; never a fill nor a shape of one colour. Each corner carries the draw's one
    /// colour or tint as the game's bytes beside its blend.
    #[test]
    fn dithered_as_version_1_dithers_and_one_colour_in_bytes() {
        let dst = [Point { x: 0, y: 0 }, Point { x: 4, y: 0 }, Point { x: 0, y: 4 }, Point { x: 4, y: 4 }];
        let src = Rect { x: 0, y: 0, width: 4, height: 4 };
        let p = |x, y| Point { x, y };
        let rgb = Rgb { r: 100, g: 37, b: 255 };
        let cases = [
            (Shape::Fill { rect: src, rgb }, false),
            (Shape::Flat { corners: Corners::Three([p(0, 0), p(4, 0), p(0, 4)]), rgb }, false),
            (Shape::Shaded { corners: Corners::Three([p(0, 0), p(4, 0), p(0, 4)]), rgb: [rgb; 4] }, true),
            (Shape::Line { from: p(0, 0), to: p(4, 4), rgb }, true),
            (Shape::Picture { tex: TexId(1), src, dst, tint: Tint::NONE }, true),
            (Shape::Picture { tex: TexId(1), src, dst, tint: Tint { r: 0.5, g: 1.0, b: 255.0 / 128.0 } }, true),
        ];
        for (shape, dithers) in cases {
            let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
            canvas.add(Draw { layer: 0, blend: Blend::Opaque, dither: true, kind: DrawKind(0), shape });
            let painting = Painting::of(&canvas, 320, 224, |_| Some([1, 1]));
            let c = painting.bytes.as_chunks::<{ CORNER_BYTES as usize }>().0[0];
            let word = |i: usize| u32::from_le_bytes(c[i..i + 4].try_into().unwrap());
            assert_eq!(word(36) & DITHERED != 0, dithers, "{shape:?}");
            let one = word(40) >> 8;
            match shape {
                Shape::Picture { tint, .. } if tint == Tint::NONE => assert_eq!(one, 128 | 128 << 8 | 128 << 16),
                Shape::Picture { .. } => assert_eq!(one, 64 | 128 << 8 | 255 << 16),
                Shape::Shaded { .. } => assert_eq!(one, 0),
                _ => assert_eq!(one, 100 | 37 << 8 | 255 << 16),
            }
        }
    }

    /// Each averaged draw is a run of its own, with the area it covers, so it reads what is under it.
    #[test]
    fn each_averaged_draw_is_a_run_with_its_area() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
        let rect = Rect { x: 10, y: 20, width: 30, height: 40 };
        for _ in 0..2 {
            canvas.add(Draw { layer: 0, blend: Blend::Average, dither: false, kind: DrawKind(0), shape: Shape::Fill { rect, rgb: Rgb::default() } });
        }
        // 4:3 of 448 high is 597 wide from 21 1/3: the fill from 40 to 96 across, 40 to 120 down.
        let painting = Painting::of(&canvas, 640, 448, |_| None);
        assert_eq!(painting.runs.len(), 2);
        for run in &painting.runs {
            let [x, y, w, h] = run.under.expect("an averaged run's area");
            assert!((39..=40).contains(&x) && (96..=97).contains(&(x + w)), "{x} {w}");
            assert!((39..=40).contains(&y) && (120..=121).contains(&(y + h)), "{y} {h}");
        }
    }

    /// The item view goes over the draws on its layer and behind it, under the ones in front; with none in front, last;
    /// with no screen, alone.
    #[test]
    fn the_item_view_between_the_layers() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 448 });
        canvas.add(fill(16, Blend::Opaque, Rgb::default()));
        canvas.add(fill(15, Blend::Add, Rgb::default()));
        canvas.add(fill(0, Blend::Subtract, Rgb::default()));
        let run = |layer| {
            let mut p = Painting::default();
            p.paint(&canvas, 640, 480, fitted(640, 480), Some(ViewRun { layer, size: [640, 480] }), &[], |_| None);
            p.runs.iter().map(|r| (r.source, pipeline_code(r))).collect::<Vec<_>>()
        };
        let view = (Source::View, VIEW_PIPELINE);
        let (white, add, subtract) = ((Source::WhiteSolid, 0), (Source::WhiteSeeThrough, 1), (Source::WhiteSeeThrough, 2));
        assert_eq!(run(16), [white, view, add, subtract]);
        assert_eq!(run(0), [white, add, subtract, view]);
        assert_eq!(run(u16::MAX), [view, white, add, subtract]);
        let mut alone = Painting::default();
        alone.paint(&Canvas::new(Screen { width: 0, height: 0 }), 64, 48, fitted(64, 48), Some(ViewRun { layer: 0, size: [64, 48] }), &[], |_| None);
        assert_eq!(alone.runs.len(), 1);
    }

    /// A light the effects' area takes (its kind not kept as today), HDR's or drawn plainly, has its added corners
    /// marked `AREA_LIGHT` and listed for the area's marks, with the pixels they cover; HDR's light layer keeps HDR's
    /// lights alone; with every kind kept (`Painting::of`) nothing is marked.
    #[test]
    fn the_lights_the_area_takes_mark_it() {
        let mut canvas = Canvas::new(Screen { width: 320, height: 224 });
        canvas.add_light(fill(1, Blend::Add, Rgb { r: 9, g: 9, b: 9 }), "lock");
        canvas.add_plain_light(fill(1, Blend::Add, Rgb { r: 9, g: 9, b: 9 }), "boss-halo");
        canvas.add_light(fill(1, Blend::Add, Rgb { r: 9, g: 9, b: 9 }), "flauros");
        let mut painting = Painting::default();
        painting.paint(&canvas, 320, 224, fitted(320, 224), None, &["flauros"], |_| None);
        let kinds = |runs: &[LightRun]| runs.iter().map(|r| (r.kind, r.first, r.count)).collect::<Vec<_>>();
        assert_eq!(kinds(&painting.lights), [("lock", 0, 6), ("flauros", 12, 6)]);
        assert_eq!(kinds(&painting.area_lights), [("lock", 0, 6), ("boss-halo", 6, 6)]);
        // (The screen's 4:3 middle of the 320 x 224 output.)
        assert_eq!(painting.area_reach, Some([11, 0, 309, 224]));
        let flags: Vec<u32> = painting.bytes.as_chunks::<{ CORNER_BYTES as usize }>().0.iter().map(|c| u32::from_le_bytes(c[36..40].try_into().unwrap())).collect();
        assert!(flags[..12].iter().all(|f| f & AREA_LIGHT != 0) && flags[12..].iter().all(|f| f & AREA_LIGHT == 0));
        assert!(flags[6..12].iter().all(|f| f & LIGHT == 0), "drawn plainly: no light of HDR's");
        let today = Painting::of(&canvas, 320, 224, |_| None);
        assert!(today.area_lights.is_empty() && today.area_reach.is_none() && today.lights.len() == 2);
    }

    #[test]
    fn a_dithered_colour_4_over_a_step_is_that_step_at_every_dot() {
        for v in (0..=255u8).filter(|v| v % 8 == 4) {
            // The console's cut of v plus each of its dots, and Full Color's value (4 lower): the step itself.
            assert!((-4..=3).all(|d| (i32::from(v) + d) / 8 * 8 == i32::from(v) - 4));
            assert_eq!(once_a_frame([v; 3], true), ([v - 4; 3], false));
        }
        assert_eq!(once_a_frame([28, 28, 30], true), ([28, 28, 30], true));
        assert_eq!(once_a_frame([28; 3], false), ([28; 3], false));
    }
}
