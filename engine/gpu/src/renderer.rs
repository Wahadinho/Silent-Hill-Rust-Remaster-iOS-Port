// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The renderer: a `scene::Frame` (what exists this step, blended for the show time) and the game's 2D canvas drawn
//! into an output picture, the game's own picture as Version 1 shows it in Full Color (scene.wgsl), at the output's
//! own pixels:
//!
//! 1. **scene**: into the floating-point scene picture with its depth, in the 4:3 middle of the output
//!    (`camera::fitted`). The sky (the fog's colour) first; on a step whose game asks its motion blur, the whole
//!    picture last shown drawn again behind the rest (`blur`); then opaque and cut-out texels, writing depth, shaded and
//!    fogged as the game shades them (`lighting`, scene.wgsl); then the see-through texels (average, add, subtract,
//!    add a quarter), far to near as the game draws them, each laid over what the ones before it left and held in
//!    the console's range, tested against the depth and never writing it.
//! 2. Then what the game asks of the whole picture: the step before's laid over it (`relit`), the picture softened
//!    (`softened`); and the item view into a picture of its own (`item_view`).
//! 3. **grade**: the picture into a second one that holds the game's whole values themselves (output.wgsl
//!    `fs_grade`), then the 2D canvas over it (the Brightness Level's grey among its draws, where the game lays it),
//!    each 2D draw a write by the same rule as the 3D's (output.wgsl `laid`); an averaged 2D draw reads what is under
//!    it, copied aside just before it.
//! 4. **final**: that picture laid onto the output, pixel for pixel, its values as the screen shows them (output.wgsl
//!    `shown`), with Black Level when it is on (`black_level`), taken into light (or, onto a plain 8-bit output, as
//!    those bytes).
//! 5. On a picture drawn at the output's own pixels whose 2D draws nothing (in play, mostly), 3 and 4 as one pass
//!    (`shown_pass`, output.wgsl `fs_shown`): each pixel graded, written to the graded picture, and shown as the final
//!    pass shows what it reads back there.
//!
//! Each frame writes only what is new each frame (the camera, the light and the fog, the draws' records, the bones, the
//! effects' corners and the 2D corners); meshes and pictures are on the card already (`Resources`). The writes go
//! through a staging belt whose room is reused from frame to frame (no buffer made per write), and every list a frame
//! fills is kept and refilled, so drawing a frame makes nothing new once the first frames have grown them.
//!
//! The blood's marking (`scene::Mark`) is kept in a stencil beside the depth: a marking draw marks where it draws, a
//! draw only where unmarked draws where no mark is yet; the stencil is cleared each frame.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::Path;

use engine::draw2d::Canvas;
use engine::scene::{Blend, Frame, Frames, Handed, Item, Mark, Shape, Transform};

use crate::black_level::{self, BlackLevel, OnPicture as _};
use crate::flames::{FireLook, Flames};
use crate::hdr;
use crate::camera::{self, Area};
use crate::canvas::{self, Painting, Source};
use crate::device::Gpu;
use crate::item_view::ItemViews;
use crate::lighting;
use crate::looks::Ways;
use crate::picture::{OutputPaths, Paths};
use crate::resources::{self, Corner, GpuMaterial, GpuMesh, MeshId, PictureId, Resources};
use crate::sight::Sight;
use crate::timing::{self, PassTimes, Timer};

/// The scene's colour: 16-bit floating point, so the sums of the game's blends are kept whole between layers.
pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The depth: 32-bit floating point, reversed (cleared to 0, nearer is greater), no far plane; with the blood's marks
/// in a stencil beside it where the card keeps one (`DEPTH_ONLY` where it does not).
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32FloatStencil8;
const DEPTH_ONLY: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Each pixel's mark (1 marked), as the console kept one beside every pixel: the scene pass writes it on a frame that
/// reads it, and the blends' pass lays it into the stencil under each draw that draws only where unmarked (`blend_pass`).
pub(crate) const MARK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// The bytes of one draw's record (scene.wgsl `Draw`).
const RECORD_BYTES: usize = 128;
/// The bytes of one bone (scene.wgsl `Bone`).
const BONE_BYTES: usize = 48;

/// Which texels a draw draws (scene.wgsl `texels.y`).
const ALL: u32 = 0;
const SOLID: u32 = 1;
const SEE_THROUGH: u32 = 2;
/// Every texel not clear, of a see-through primitive the game draws as one quad (`add_part`'s `one_quad`).
const ONE_QUAD: u32 = 3;
/// Every texel, clear ones as black: a whole model made see-through (`scene::Look::whole`).
const EVERY: u32 = 4;
/// The solid texels and the see-through ones but black: a whole model made solid (`scene::Look::whole`).
const MADE_SOLID: u32 = 5;
/// The clear texels alone: where a see-through shape's fog's second write lands on what shows through (`fog_overlay`),
/// or where a plain face's fog layer under it shows (`add_part`'s `under`).
const CLEAR_TEXELS: u32 = 6;

/// The see-through share of the game's averaged blend: half the new, half what is behind.
const AVERAGE_SHARE: f32 = 0.5;

/// How a draw is lit (scene.wgsl `texels.w`): a surface, a character, an item lit by the renderer, an item as handed,
/// a part the game draws flat (`Material::flat`).
const SURFACE: u32 = 0;
const CHARACTER: u32 = 1;
const LIT_ITEM: u32 = 2;
const AS_HANDED: u32 = 3;
const FLAT: u32 = 4;

/// A draw's marking: none, marks where it draws, draws only where unmarked (and marks there).
pub(crate) const NO_MARK: u8 = 0;
pub(crate) const RAISE: u8 = 1;
pub(crate) const ONCE: u8 = 2;
/// The stencil's bit of the blood's marks, and the passes' reference.
const BLOOD_MARK: u32 = 1;
/// The stencil's bit of the effects' area's marks made in the scene's own pass (`Renderer::layers_marks`), and the
/// reference of the draws that raise it. Apart from the blood's: each is read and written by its own bit alone.
pub(crate) const AREA_MARK: u32 = 0x80;

fn mark_code(mark: Option<Mark>) -> u8 {
    match mark {
        None => NO_MARK,
        Some(Mark::Raise) => RAISE,
        // (Draws only where unmarked and marks there, `depth`.)
        Some(Mark::Once) => ONCE,
    }
}

/// Where the renderer draws: a window's picture, or an offscreen one. Its format is a floating-point one (linear
/// values kept), an sRGB one (the card encodes the linear values) or a plain 8-bit one (the screen's values written as
/// they are, each exact: a headless run's pictures).
pub struct Output<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub width: u32,
    pub height: u32,
}

/// What the last frame drew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Draws handed to the card (3D and 2D).
    pub draws: u32,
    /// Things named this frame that were not on the card yet (left out).
    pub left_out: u32,
    /// The passes drawn.
    pub passes: u32,
    /// Draws of the 3D scene (its rooms, models, characters and effects), and rooms, models and characters left out
    /// as wholly past the game's drawing limit.
    pub scene_draws: u32,
    pub fogged_out: u32,
}

/// A check's drawing (tools/drawn-check; none of it is in the app's picture). A check draws each picture three times
/// from the same records: `Names` first (each opaque pixel written as its draw's number: `Renderer::names_texture`), then
/// `Shaken` (every corner up to `SHAKE` nearer or farther in depth only: where the picture comes out different from
/// the plain one, what is seen there was decided by less than that), then `Picture`, the picture as it is, last, so
/// what the next picture reads of this one is the plain one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Picture,
    Shaken,
    Names,
}

/// How far a check shakes a corner in depth (metres; the check's own): an eighth of a stack's step. Faces a quarter of
/// a millimetre apart or more are never told apart by it; faces in one plane always are.
pub const SHAKE: f64 = 0.000125;

/// What kind of thing of the game's frame a draw belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Thing {
    Room,
    Model,
    Character,
    Effect,
    /// An item of the item view (the item picked up, the inventory's).
    Item,
}

/// One draw by what the game named (kept only for a check: `Renderer::watch`): the thing's kind and id, its mesh and
/// the mesh's part (none: an effect), and the picture it is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Named {
    pub thing: Thing,
    pub id: u64,
    pub mesh: Option<MeshId>,
    pub part: u32,
    pub picture: Option<PictureId>,
}

/// Why a thing the game named was not drawn: its mesh or its picture still on its way to the card, or no record of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    MeshNotIn,
    NoMesh,
    PictureNotIn,
    NoPicture,
    /// Wholly past the game's drawing limit (the game's own rule: not a fault).
    PastTheFog,
    /// Drawn, from a layer its picture does not have: no texture of its own.
    NoLayer,
}

/// What a check is told of one picture: each record's draw by name (the record's number is its place here), and the
/// things named and not drawn.
#[derive(Default)]
struct Watched {
    now: Option<Named>,
    draws: Vec<Named>,
    left: Vec<(Named, Why)>,
}

#[derive(Clone, Copy, Debug)]
enum Geometry {
    Mesh { mesh: MeshId, first: u32, count: u32 },
    Items { first: u32, count: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Texels {
    Picture(PictureId),
    /// A finer picture handed in for the part's colour row (resources.rs `finer`: its number), the draw's record
    /// naming its detail (`with_finer`).
    Finer(u32),
    WhiteSolid,
    WhiteSeeThrough,
    /// An effect with no picture (the game's untextured shapes): its colours are the game's bytes as they are.
    Untextured,
}

#[derive(Clone, Copy, Debug)]
struct Cmd {
    /// Its pass's blend (opaque in the opaque list).
    blend: Blend,
    geometry: Geometry,
    texels: Texels,
    record: u32,
    /// Its marking (`NO_MARK`, `RAISE`, `ONCE`).
    mark: u8,
    /// Some texel it can reach is cut out (drawn with the cut; false: every one drawn, so its pipeline has none and
    /// the card leaves its hidden pixels unshaded).
    cuts: bool,
    /// One-sided: a face turned away from the camera is not drawn, a quad as a whole (every mesh, as the original drew
    /// them: facing.wgsl).
    one_sided: bool,
    /// The hold after a blend that can leave the console's range (0: none): after a subtract the same shape drawn again
    /// as black, the greater of it and what is behind kept (`HOLD`); after an add or a quarter added, as white, the
    /// lesser kept (`HOLD_WHITE`).
    hold: u32,
    /// The game draws it in front of everything (`scene::IN_FRONT`): after the place it asks about is read
    /// (`Renderer::ask` leaves it out).
    front: bool,
    /// The view depth of its fixed place of the game's drawing order (`Item::ordered_at`, `Material::ordered_at`);
    /// 0: drawn at its own depth.
    place: f32,
    /// Its own view depth in the game's drawing order (metres; the farther drawn first): where a see-through draw is
    /// laid among the others (`How::order`).
    order: f32,
    /// One of the game's light layers (HDR's kinds of light: `Item::light`, `Look::light`): it marks the effects'
    /// area (gpu::area).
    light: bool,
    /// A light layer black everywhere (`black_everywhere`): every write of it is black, so it marks nothing
    /// (`area_marks_pass` leaves it out).
    black: bool,
    /// One of the light layers HDR takes (the effects' area's or HDR's alone: scene.wgsl `light_layer`). An opaque draw
    /// that is none is drawn by the program made without a light layer's steps (`Kind::no_layer`).
    layer: bool,
    /// One of the game's flat added light models drawn in Version 1's drawing order (`Scratch::lights_in_order`): no
    /// depth test, each pixel left out where the order's picture says the game draws an opaque face there after it
    /// (scene.wgsl `IN_ORDER`; `Renderer::order_pass`).
    in_order: bool,
    /// (An opaque draw in the order's picture, `Renderer::order_pass`.) Where on the screen its faces can be (its box's
    /// rays; `Reach::All`: anywhere), and the latest place in Version 1's order any of its faces can have (infinite: any):
    /// `order_box`.
    reach: Reach,
    latest: f32,
    /// A room's draw shown only in the picture's sides (`Frame::beside`): cut at the game's screen's sides, each side
    /// strip drawn by itself (`side_cuts`, `draw_beside`); with no side strip, not drawn.
    sides: bool,
}

// ---- The game's flat added light models in Version 1's drawing order (docs/notes/hdr-study.md, cause 3; SH Studio's
// study, effect-texels 0a9a5768 and 1b3344d9) ----
//
// Version 1 draws with no depth: each face goes into its drawing order at a place, its depth in the order's steps
// plus its model's layer's steps, and the places are drawn far to near (V1's gfx/mesh.rs `entry`). A light the game
// lays on what it lights as a model of its own, drawn flat and added (flat mode 2, `draw_flat_mesh`: the boiler
// switch's red light on its panel), goes in at each face's farthest corner, and shows wherever the faces under it come
// earlier in the order; the card's depth hides it wherever it lies a little behind them. So the frame's opaque faces
// are drawn first into the order's picture, each pixel the time its last face is drawn in that order (scene.wgsl
// `fs_order`: a room's or an object's face at its farthest corner, `visible_quad`; a character's at its corners'
// average, `draw_lit_mesh`; an effect at its own depth); then each such light's faces are drawn with no depth test, a
// pixel left out where its face comes earlier than what is there (`in_order`). Among faces at one place the thing
// linked first is drawn last (the characters, the effects, the world's objects, then the rooms: core/game_states.rs,
// gfx/world.rs `draw`). The meshes the game keeps as today's drawing: `Frame::lights_kept_today`.

/// How a draw's faces go into the order (scene.wgsl `orders`' y): at their farthest corner, or their corners' average.
const FARTHEST: f32 = 0.0;
const AVERAGE: f32 = 1.0;
/// Where among faces at one place a thing's faces lie (scene.wgsl `orders`' z): the higher, the later drawn.
const LINKED_CHARACTER: f32 = 0.8;
const LINKED_EFFECT: f32 = 0.6;
const LINKED_OBJECT: f32 = 0.4;
const LINKED_ROOM: f32 = 0.2;
/// An item the game links after everything else the frame draws (`Frame::hand_item_in_order`: the flare's hidden halo
/// and core, linked by Version 1's main loop after the game state's drawing, core/main_loop.rs `after_update`): drawn
/// first among faces at one place.
const LINKED_LAST: f32 = 0.0;
/// A draw that may be anywhere on the screen and at any place in the order (`Cmd::reach`, `Cmd::latest`).
const ANY_BOX: (Reach, f32) = (Reach::All, f32::INFINITY);
/// The order's picture and its own depth (`order_pass`; its value where no face is: scene.wgsl `ORDER_NONE`).
const ORDER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const ORDER_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The order's picture at the scene's size, and its depth (`order_pass`).
struct OrderPictures {
    size: [u32; 2],
    picture: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Cmd {
    /// One of the light layers' draws that mark the effects' area: a light layer not black everywhere, its own draw and
    /// not the hold after it.
    fn marks(&self) -> bool {
        self.light && !self.black && self.hold == 0
    }
}

/// The pipelines' code of a hold at black, after the blends' (`canvas::blend_code`).
const HOLD: u32 = 5;
/// The pipelines' code of a hold at white.
const HOLD_WHITE: u32 = 6;
/// The pipelines' code of the picture's marks laid into the stencil under a draw only where unmarked (`blend_pass`).
const LAY: u32 = 7;

/// The frame's draws, by pass.
#[derive(Default)]
struct Lists {
    opaque: Vec<Cmd>,
    /// The see-through draws (average, add, subtract, add a quarter, and the holds after them), far to near as the game
    /// draws them (`gather`'s end), each laid over what the ones before it left.
    blends: Vec<Cmd>,
    /// A draw marks or reads the marks (the stencil is kept between the passes only then).
    marked: bool,
}

impl Lists {
    fn clear(&mut self) {
        self.opaque.clear();
        self.blends.clear();
        self.marked = false;
    }

    /// Some draw draws only where unmarked: the scene pass writes the marks picture, and the blends are drawn in a pass
    /// of their own, which reads it and lays the marks into the stencil under each such draw first (`blend_pass`).
    fn checks(&self) -> bool {
        self.blends.iter().any(|c| c.mark == ONCE)
    }
}

/// Where on the screen the picture's light layers' draws can write (`Scratch::light_records`, `gather`), as the view's
/// rays (a view place's x and y over its depth): the least and the most of each over the boxes round those draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Reach {
    /// No light layer's draw in the picture.
    #[default]
    None,
    /// (The least x and y, the most x and y.)
    Rays([f32; 4]),
    /// A draw that cannot be boxed (a bent mesh's, a box that reaches the near plane): anywhere.
    All,
}

impl Reach {
    /// With a draw inside the box of these world `corners` (`rows`: the camera's world to view): a box wholly past the
    /// near plane is seen inside its corners' rays.
    fn with(self, rows: &[[f32; 4]; 3], corners: impl IntoIterator<Item = [f32; 3]>) -> Reach {
        let mut reach = self;
        for c in corners {
            let v = camera::in_view(rows, c);
            if !(v[2] > camera::NEAR) {
                return Reach::All;
            }
            let (x, y) = (v[0] / v[2], v[1] / v[2]);
            reach = match reach {
                Reach::None => Reach::Rays([x, y, x, y]),
                Reach::Rays(r) => Reach::Rays([r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]),
                Reach::All => return Reach::All,
            };
        }
        reach
    }

    /// The pixels of a picture of `size` those rays cover, drawn through `lens` (its move `pick`) on the game's screen
    /// `area` (scene.wgsl `seen_corner`), and `margin` pixels more each way.
    fn on(self, lens: Option<camera::Lens>, pick: [f32; 2], area: Area, margin: f32, size: [u32; 2]) -> LayersAt {
        let (rays, lens) = match (self, lens) {
            (Reach::None, _) => return LayersAt::Nowhere,
            (Reach::Rays(rays), Some(lens)) => (rays, lens),
            _ => return LayersAt::Anywhere,
        };
        let across = |x: f32| area.x + (lens.fx * x - pick[0] + 1.0) / 2.0 * area.width;
        let down = |y: f32| area.y + (1.0 - (-lens.fy * y - pick[1])) / 2.0 * area.height;
        let (xa, xb, ya, yb) = (across(rays[0]), across(rays[2]), down(rays[1]), down(rays[3]));
        let edges = [xa.min(xb) - margin, ya.min(yb) - margin, xa.max(xb) + margin, ya.max(yb) + margin];
        if !edges.iter().all(|e| e.is_finite()) {
            return LayersAt::Anywhere;
        }
        let low = |v: f32, most: u32| (v.floor().max(0.0) as u32).min(most);
        let high = |v: f32, most: u32| (v.ceil().max(0.0) as u32).min(most);
        LayersAt::Within([low(edges[0], size[0]), low(edges[1], size[1]), high(edges[2], size[0]), high(edges[3], size[1])])
    }
}

/// The picture's pixels a light layer of the picture can change (`Reach::on`): those its draws write, and those the
/// effects' area marked from them reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LayersAt {
    Nowhere,
    /// From (x, y) up to (x, y), the last not included; possibly no pixel.
    Within([u32; 4]),
    Anywhere,
}

/// A picture's rectangle `whole` as the light layers' part of it and the rest (`Renderer::shown_pass`), each (x, y,
/// width, height): the pixels of `layers` in it (none: no pixel), then what lies around them, the strips above and
/// below across the whole width and those left and right between (none: an empty one).
fn regions_of(whole: [u32; 4], layers: [u32; 4]) -> (Option<[u32; 4]>, [Option<[u32; 4]>; 4]) {
    let rect = |x0: u32, y0: u32, x1: u32, y1: u32| (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0]);
    let i = [layers[0].max(whole[0]), layers[1].max(whole[1]), layers[2].min(whole[2]), layers[3].min(whole[3])];
    if i[2] <= i[0] || i[3] <= i[1] {
        return (None, [rect(whole[0], whole[1], whole[2], whole[3]), None, None, None]);
    }
    let around = [rect(whole[0], whole[1], whole[2], i[1]), rect(whole[0], i[3], whole[2], whole[3]), rect(whole[0], i[1], i[0], i[3]), rect(i[2], i[1], whole[2], i[3])];
    (rect(i[0], i[1], i[2], i[3]), around)
}

/// What a frame writes for the card, kept from frame to frame so its room is reused.
#[derive(Default)]
struct Scratch {
    records: Vec<u8>,
    bones: Vec<u8>,
    /// The effects' corners as gathered (each effect's six), then laid out for the card draw by draw (`items`).
    item_shapes: Vec<u8>,
    items: Vec<u8>,
    /// The fog's ramp.
    ramp: Vec<u8>,
    /// How much nearer each sheet of each mesh drawn is drawn (`InPlane`; metres), from an unused first.
    sheets: Vec<u8>,
    /// The rooms' and models' planes in the world (`InPlane`), kept from picture to picture.
    placed: Placed,
    /// `InPlane`'s working room, kept from picture to picture so its room is reused.
    in_plane: InPlaneWork,
    lists: Lists,
    /// The see-through list as its holds are put in (`hold_in_range`), kept from picture to picture.
    held: Vec<Cmd>,
    left_out: u32,
    fogged_out: u32,
    /// This step's layers of the pictures the game chooses a layer of (`Frame::picture_layers`).
    picture_layers: Vec<(PictureId, u32)>,
    /// A check's names of this picture's draws (none: no check is watching).
    watched: Option<Watched>,
    /// The fog is on this picture (a leaf quad's fog's second write is drawn: `fog_overlay`).
    fog_on: bool,
    /// The game lays a surface's fog as a layer of its own this picture (the fog on, and its colour not black or no
    /// light: `fog_layered`), so a surface's see-through shape takes its fog's second write (`fog_overlay`).
    fog_layered: bool,
    /// HDR's numbers of the draws recorded next (scene.wgsl `Draw::light`): the Glow of the kind of light they are,
    /// and 1 when they are a light layer; then 1 when they are a character's drawing (Steady 3D's Moving Only); then 1
    /// when they are a light layer of HDR's alone, which the effects' area does not take (`added`).
    light: [f32; 4],
    /// The Glow of the light the frame's flat added models are (`Frame::added_light`; none: they are no light).
    added: Option<f32>,
    /// The effects' area takes the lights the game hands to HDR alone this picture (none for the game's question), but
    /// the kinds the frame keeps as today (`Frame::dots_kept_today`, taken by `gather`); and it takes the frame's flat
    /// added models' kind (`added`): those draws, and the lights of HDR's alone of the kinds it takes, mark its area as
    /// a light layer does (`gather`, `add_part`).
    takes_lights: bool,
    added_taken: bool,
    /// A draw recorded this picture is one of the light layers HDR takes (`light`: the effects' area's or HDR's alone;
    /// scene.wgsl `light_layer`): its share is written beside the picture (gpu::hdr `planes_read`).
    layers: bool,
    /// How many of the draws recorded this picture are a light layer's (`layers`), and where on the screen they can
    /// write: `gather` boxes each thing whose draws raised the count.
    light_records: u32,
    layers_reach: Reach,
    /// The looks' own records of the draws (gpu::looks; none: every look off, or the flare's question).
    looks: Option<LookScratch>,
    /// The finer pictures handed in are drawn this picture (`Renderer::show_finer`; `add_part`).
    finer: bool,
    /// A light layer's write is worked at its game pixel's middle this picture (Effects Large: scene.wgsl
    /// `worked_from`), so the texel it is cut by can lie past its own places (`none_solid`).
    layers_moved: bool,
    /// The kinds of effect (an item's `Id` kind) that keep today's texels this picture (`Frame::today_texels`, taken
    /// by `gather`): every other effect takes its texels as Version 1's drawing takes them (`add_item`).
    today_texels: &'static [u16],
    /// The game's flat added light models are drawn in Version 1's drawing order this picture (none for a check and the
    /// game's question), but the meshes the frame keeps as today's (`Frame::lights_kept_today`, taken by `gather`); the
    /// thing gathered now is one of those (`kept_now`).
    lights_in_order: bool,
    lights_kept_today: &'static [&'static str],
    kept_now: bool,
    /// The thing gathered now is a room shown only in the picture's sides (`Frame::beside`): its draws' `Cmd::sides`.
    sides_now: bool,
    /// Each draw's place in Version 1's order (scene.wgsl `orders`), written beside its record while
    /// `lights_in_order`; the next draws' (`order_now`); the next draw is a light drawn in that order (`in_order_now`).
    orders: Vec<u8>,
    order_now: [f32; 4],
    in_order_now: bool,
    /// The draws of lights in Version 1's order gathered so far, and where on the screen they can write (`Reach`, as
    /// `layers_reach`): the order's picture is drawn there alone (`Renderer::order_pass`).
    in_order_draws: u32,
    order_reach: Reach,
    /// A frame with a light the game links in its order by its own place (`Frame::hand_item_in_order`: the flare's
    /// hidden halo and core), gathered for the order's picture (`boxing`): each room's and model's part's box
    /// (`box_now`, its draws' `Cmd::reach` and `Cmd::latest`), and the earliest place in the order a light drawn in
    /// that order can have (`order_floor`; minus infinity: unknown), of the draws of such lights counted so far
    /// (`floored`, as `in_order_draws`).
    boxing: bool,
    box_now: (Reach, f32),
    order_floor: f32,
    floored: u32,
    /// The whole picture's view, a little wider (`VIEW_MARGIN`): what the view test leaves out lies wholly outside it.
    view: Option<camera::GamePixel>,
}

/// The looks' own record of each draw (looks.wgsl `look_draws`), and what the next ones take: where each room's and
/// model's corners' places in the grounding's atlas begin, by its place in the frame's lists.
#[derive(Default)]
struct LookScratch {
    draws: Vec<u8>,
    now: [u32; 4],
    rooms: Vec<u32>,
    models: Vec<u32>,
    /// The light's bearer and his bones that cast (`scene::Light::carried`).
    carried: Option<engine::scene::Carried>,
    /// He casts from his own light (`looks.shadows.harry`): by the beam all of him, by the cube his arms and what he
    /// holds; else nothing of him casts.
    bearer_casts: bool,
    /// The frame's light's place (the shadow map's middle).
    light: [f32; 3],
    /// The beam's picture of the frame (`looks.shadows.system=beam` and a point light).
    beam: Option<crate::looks::BeamFrame>,
}

impl Scratch {
    fn clear(&mut self) {
        self.picture_layers.clear();
        self.records.clear();
        self.orders.clear();
        self.bones.clear();
        self.item_shapes.clear();
        self.items.clear();
        self.sheets.clear();
        self.sheets.extend_from_slice(&0f32.to_le_bytes());
        self.lists.clear();
        self.layers = false;
        self.light_records = 0;
        self.layers_reach = Reach::None;
        self.in_order_draws = 0;
        self.order_reach = Reach::None;
        self.boxing = false;
        self.box_now = ANY_BOX;
        self.order_floor = f32::INFINITY;
        self.floored = 0;
        self.left_out = 0;
        self.fogged_out = 0;
        self.layers_moved = false;
        if let Some(w) = &mut self.watched {
            w.now = None;
            w.draws.clear();
            w.left.clear();
        }
    }

    /// (A check's.) The thing the draws that follow belong to.
    fn name(&mut self, thing: Thing, id: u64, mesh: Option<MeshId>, part: u32) {
        if let Some(w) = &mut self.watched {
            w.now = Some(Named { thing, id, mesh, part, picture: None });
        }
    }

    /// (A check's.) The thing named last was not drawn, and why.
    fn left(&mut self, why: Why) {
        if let Some(w) = &mut self.watched
            && let Some(now) = w.now
        {
            w.left.push((now, why));
        }
    }

    fn record(&mut self, world: [[f32; 4]; 3], colour: [f32; 4], bones: [u32; 4], texels: [u32; 4], extra: [f32; 4]) -> u32 {
        let n = (self.records.len() / RECORD_BYTES) as u32;
        if let Some(w) = &mut self.watched {
            let unnamed = Named { thing: Thing::Effect, id: 0, mesh: None, part: 0, picture: None };
            w.draws.push(w.now.unwrap_or(unnamed));
        }
        for v in world.iter().flatten().chain(&colour) {
            self.records.extend_from_slice(&v.to_le_bytes());
        }
        for v in bones.iter().chain(&texels) {
            self.records.extend_from_slice(&v.to_le_bytes());
        }
        for v in extra.iter().chain(&self.light) {
            self.records.extend_from_slice(&v.to_le_bytes());
        }
        if self.lights_in_order {
            for v in self.order_now {
                self.orders.extend_from_slice(&v.to_le_bytes());
            }
        }
        if self.light[1] > 0.5 || self.light[3] > 0.5 {
            self.layers = true;
            self.light_records += 1;
        }
        if let Some(l) = &mut self.looks {
            for v in l.now {
                l.draws.extend_from_slice(&v.to_le_bytes());
            }
        }
        n
    }

    fn item_corners(&self) -> u32 {
        (self.item_shapes.len() as u64 / resources::CORNER_BYTES) as u32
    }

    /// The effects' corners laid out for the card in each list's order, each corner naming its own draw's record
    /// (scene.wgsl `EFFECT`), and effects that follow one another in a list with the same picture, blend and marking
    /// made one draw: the same triangles in the same order, so the same pixels, with far fewer draws.
    fn lay_out_items(&mut self) {
        let size = resources::CORNER_BYTES as usize;
        let Scratch { item_shapes, items, lists, .. } = self;
        for list in [&mut lists.opaque, &mut lists.blends] {
            let mut kept = 0usize;
            for i in 0..list.len() {
                let mut cmd = list[i];
                if let Geometry::Items { first, count } = cmd.geometry {
                    let at = (items.len() / size) as u32;
                    let shapes = &item_shapes[first as usize * size..(first + count) as usize * size];
                    for corner in shapes.chunks_exact(size) {
                        let bone = resources::CORNER_BONE_AT;
                        items.extend_from_slice(&corner[..bone]);
                        items.extend_from_slice(&(cmd.record | EFFECT).to_le_bytes());
                        items.extend_from_slice(&corner[bone + 4..]);
                    }
                    cmd.geometry = Geometry::Items { first: at, count };
                    if let Some(before) = kept.checked_sub(1).map(|k| &mut list[k])
                        && let Geometry::Items { first: f, count: n } = before.geometry
                        && f + n == at
                        && (before.texels, before.blend, before.mark, before.cuts, before.hold, before.front, before.light, before.black, before.layer, before.in_order)
                            == (cmd.texels, cmd.blend, cmd.mark, cmd.cuts, cmd.hold, cmd.front, cmd.light, cmd.black, cmd.layer, cmd.in_order)
                    {
                        before.geometry = Geometry::Items { first: f, count: n + count };
                        continue;
                    }
                }
                list[kept] = cmd;
                kept += 1;
            }
            list.truncate(kept);
        }
    }
}

/// An effect's corner names its draw's record with this bit set (scene.wgsl `EFFECT`); a mesh's corner names a bone.
const EFFECT: u32 = 1 << 31;

fn rows_of(t: &Transform) -> [[f32; 4]; 3] {
    std::array::from_fn(|r| [t.rotation[r][0], t.rotation[r][1], t.rotation[r][2], t.translation[r]])
}

/// A buffer rewritten each frame, grown (to the next power of two) when a frame needs more.
pub(crate) struct Grow {
    pub(crate) buffer: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl Grow {
    pub(crate) fn new(gpu: &Gpu, label: &'static str, usage: wgpu::BufferUsages) -> Grow {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 256, usage, mapped_at_creation: false });
        Grow { buffer, usage, label }
    }

    /// `bytes` written; true when the buffer was made anew (bind groups naming it must be made again).
    pub(crate) fn write(&mut self, gpu: &Gpu, belt: &mut Belt<'_>, bytes: &[u8]) -> bool {
        let mut grown = false;
        if bytes.len() as u64 > self.buffer.size() {
            let size = (bytes.len() as u64).next_power_of_two();
            self.buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size,
                usage: self.usage,
                mapped_at_creation: false,
            });
            grown = true;
        }
        belt.write(gpu, &self.buffer, bytes);
        grown
    }
}

/// The frame's writes on their way to the card: copied into the staging belt's reused room, then copied on the card at
/// the start of the frame's commands (before any pass reads them).
pub(crate) struct Belt<'a> {
    belt: &'a mut wgpu::util::StagingBelt,
    encoder: &'a mut wgpu::CommandEncoder,
}

impl Belt<'_> {
    pub(crate) fn write(&mut self, gpu: &Gpu, buffer: &wgpu::Buffer, bytes: &[u8]) {
        // Copies on the card are whole 4-byte words (every record here is).
        let size = (bytes.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        let Some(size) = wgpu::BufferSize::new(size) else { return };
        let mut view = self.belt.write_buffer(self.encoder, buffer, 0, size, &gpu.device);
        view[..bytes.len()].copy_from_slice(bytes);
        view[bytes.len()..].fill(0);
    }
}

/// The staging belt's room per piece: a frame's records, effects and 2D corners fit in one.
const BELT_ROOM: u64 = 1 << 20;

/// The pictures sized to the output.
struct Targets {
    size: [u32; 2],
    scene: wgpu::TextureView,
    /// The scene's texture (copied from where the game asks its picture held or softened).
    scene_texture: wgpu::Texture,
    depth: wgpu::TextureView,
    /// The depth's stencil as the effects' area reads the light layers' marks from it (`Renderer::layers_marks`;
    /// gpu::area `EffectsArea::stencil_group`); none where the card keeps no stencil.
    area_marks: Option<wgpu::BindGroup>,
    mark: wgpu::TextureView,
    marks_group: wgpu::BindGroup,
    /// The scene's picture in whole values, with the 2D canvas drawn over it; the groups that read the
    /// scene into it and it onto the output.
    graded: wgpu::TextureView,
    /// The graded picture's texture: the picture shown (copied from where the game asks its motion blur).
    graded_texture: wgpu::Texture,
    grade_group: wgpu::BindGroup,
    final_group: wgpu::BindGroup,
    /// What is under an averaged 2D draw: the area of the graded picture it covers, copied before it draws.
    under: wgpu::Texture,
    under_group: wgpu::BindGroup,
}

/// The picture of one pixel the game's question is drawn in (`Renderer::ask`), with its marks and depth.
struct OnePixel {
    scene_texture: wgpu::Texture,
    scene: wgpu::TextureView,
    depth: wgpu::TextureView,
    mark: wgpu::TextureView,
    marks_group: wgpu::BindGroup,
}

/// The pictures a scene is drawn into: the picture's own (`Targets`) or the one pixel the game asks about.
struct SceneInto<'a> {
    scene: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    mark: &'a wgpu::TextureView,
    marks_group: &'a wgpu::BindGroup,
    /// HDR's planes beside the scene (over, layer, lit: gpu::hdr), drawn with HDR's pipelines; none without HDR.
    planes: Option<[&'a wgpu::TextureView; 3]>,
    /// The looks' mesh pipelines and their group (gpu::looks); none: every look off (and the flare's question).
    looks: Option<(&'a HashMap<Kind, wgpu::RenderPipeline>, &'a wgpu::BindGroup)>,
    /// The scene's group its draws read (the view among it); none: the picture's own (`Renderer::scene_group`).
    group: Option<&'a wgpu::BindGroup>,
    /// The scene's pipelines fitted to the picture (`Renderer::fit`); none: the general ones (`pipelines_into`).
    fitted: Option<&'a ScenePipelines>,
    /// The light layers' marking pipelines for this drawing's own pass, where the effects' area's marks are made in it
    /// (`Renderer::layers_marks`); none: in a pass of their own, or no marks.
    beside: Option<&'a ScenePipelines>,
    /// The pipelines of the game's flat added light models in Version 1's order for this drawing (`Ordered`), and for
    /// its marks made beside it; none: a picture with none.
    ordered: Option<&'a HashMap<Kind, wgpu::RenderPipeline>>,
    ordered_beside: Option<&'a HashMap<Kind, wgpu::RenderPipeline>>,
}

impl<'a> From<&'a Targets> for SceneInto<'a> {
    fn from(t: &'a Targets) -> SceneInto<'a> {
        SceneInto {
            scene: &t.scene,
            depth: &t.depth,
            mark: &t.mark,
            marks_group: &t.marks_group,
            planes: None,
            looks: None,
            group: None,
            fitted: None,
            beside: None,
            ordered: None,
            ordered_beside: None,
        }
    }
}

impl<'a> From<&'a OnePixel> for SceneInto<'a> {
    fn from(t: &'a OnePixel) -> SceneInto<'a> {
        SceneInto {
            scene: &t.scene,
            depth: &t.depth,
            mark: &t.mark,
            marks_group: &t.marks_group,
            planes: None,
            looks: None,
            group: None,
            fitted: None,
            beside: None,
            ordered: None,
            ordered_beside: None,
        }
    }
}

/// How a scene's drawing starts and what it draws besides the step's draws: the colour and depth it is cleared to,
/// the sky, the game's motion blur, the draws the game makes in front of everything, the card's pass times, the
/// pipelines.
struct Start {
    colour: wgpu::Color,
    depth: f32,
    sky: bool,
    blurred: bool,
    front: bool,
    timed: bool,
    /// The pipelines it is drawn with: the picture's own, or a check's (`Check`).
    check: Check,
    /// The looks' shadow map was drawn just before (its time counted as the scene's: its start stamped then).
    shadowed: bool,
    /// The depth kept after the pass (the effects' area's marks are drawn against it: gpu::area).
    keep_depth: bool,
    /// The depth laid before the pass and kept, not cleared (the effects' area's: nearest outside the area, so nothing
    /// is drawn there: gpu::area `EffectsArea::gather`).
    depth_laid: bool,
}

/// How far past a character's bones its body reaches (metres; ours, generous: an arm's or a monster's length), so one
/// is left out at the game's drawing limit from its bones alone.
const BODY_REACH: f32 = 1.5;
/// How much wider than the picture the view test's view is (a picture moved by less than a pixel, a box's own rounding).
const VIEW_MARGIN: f32 = 1.05;

/// Up front: every look a place can have by the looks `looks` (the general look and each place's own), as `prepare`
/// asks for them: its flags and its ways' settings' part; (0, `Ways::ALL`) where no look is on.
fn up_front_looks_of(looks_given: &engine::looks::Looks) -> Vec<(u8, Ways)> {
    let mut looks = Vec::new();
    let every = std::iter::once(looks_given.general).chain(looks_given.places.iter().map(|(place, _)| looks_given.at(place)));
    for look in every.filter(|_| looks_given.any()) {
        let flags = crate::looks::flags_of(&look);
        let ways = if flags == 0 || fit_mode() == 1 || flags & crate::looks::LIGHTING == 0 { Ways::ALL } else { Ways::of_look(&look) };
        let one = (flags, if flags == 0 { Ways::ALL } else { ways });
        if !looks.contains(&one) {
            looks.push(one);
        }
    }
    if looks.is_empty() {
        looks.push((0, Ways::ALL));
    }
    looks
}

/// Up front (UP_FRONT, read once): every pipeline made before the first picture of play, nothing made in play
/// (`Renderer::prepare`): "simple" (1), fitted to the Graphics settings alone, what changes from picture to picture left
/// to each program's tests; "whole" (2, the game's way: unset means this), every saving kept, each set every picture of
/// the settings can take; "off" (0), as cs12, each set made when a picture first asks it (for comparing only).
pub(crate) fn fit_mode() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let m = match std::env::var("UP_FRONT").as_deref() {
            Ok("simple") => 1,
            Ok("off") => 0,
            _ => 2,
        };
        eprintln!("[up-front] mode {m}");
        m
    })
}

/// A job for the up-front threads (`up_front_pool`).
type Job = Box<dyn FnOnce() + Send>;

/// How many up-front threads (`up_front_pool`): as many as the Mac's cores less two, two at least.
fn up_front_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).max(2)
}

/// The up-front threads: as many as the Mac's cores less two (the picture's thread and the game's sound keep theirs),
/// each making one set at a time, in the order asked.
fn up_front_pool() -> &'static std::sync::Mutex<std::sync::mpsc::Sender<Job>> {
    static POOL: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Job>>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let (send, take) = std::sync::mpsc::channel::<Job>();
        let take = std::sync::Arc::new(std::sync::Mutex::new(take));
        for i in 0..up_front_threads() {
            let take = take.clone();
            let spawned = std::thread::Builder::new().name(format!("up-front {i}")).spawn(move || {
                loop {
                    let job = match take.lock() {
                        Ok(t) => t.recv(),
                        Err(_) => break,
                    };
                    match job {
                        Ok(job) => job(),
                        Err(_) => break,
                    }
                }
            });
            if let Err(e) = spawned {
                eprintln!("[up-front] no thread {i} ({e})");
            }
        }
        std::sync::Mutex::new(send)
    })
}

/// What a picture's settings are for the up-front sets (`Renderer::prepare`): its looks' paths without the picture's own
/// (`Paths::settings_part`; fitted to the settings alone, `Paths::settings_only`), the grade's and the final pass's
/// (`OutputPaths::settings_only`), HDR in use and its planes made, the looks' flags and the lighting's ways without the
/// lamp (`Ways::settings_part`), the output's format, the effects' area drawn again or its dots marked (with the stencil),
/// the 2D's jitter on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Prepared {
    paths: Paths,
    output: OutputPaths,
    lit: bool,
    hdr_on: bool,
    /// Every look a place can have (the general look and each place's own, `Looks`): its flags and its ways (the
    /// settings' part); none (0, `Ways::ALL`) where no look is on.
    looks: Vec<(u8, Ways)>,
    format: wgpu::TextureFormat,
    area: bool,
    dots: bool,
    stencil: bool,
    jitter_2d: bool,
    /// HDR's look's game light at the picture's place (gpu::hdr `steps`, `Paths::with_hdr`).
    game_light: bool,
}

/// Up front: the pipeline sets a picture of some settings can be drawn by (`Renderer::set_keys`), by kind: the looks'
/// general sets (flags, HDR's planes), the scene's and the looks' (`ask_fit`), the light layers' marks', the lights in
/// Version 1's order, and the paths of the grade's and the final pass's (each its final, grade and the two as one, for
/// the output's format, HDR's planes or not).
#[derive(Clone, Debug)]
struct SetKeys {
    looks: Vec<(u8, bool)>,
    scene: Vec<(Paths, bool, bool, u8, Ways)>,
    area_marks: Vec<(Paths, Option<bool>)>,
    ordered: Vec<Ordered>,
    outputs: Vec<OutputPaths>,
    format: wgpu::TextureFormat,
    hdr_on: bool,
}

impl SetKeys {
    /// Each set of these on its own, in the order they are asked (`Renderer::ask_keys`).
    fn singles(&self) -> Vec<SetKeys> {
        let none = || SetKeys { looks: Vec::new(), scene: Vec::new(), area_marks: Vec::new(), ordered: Vec::new(), outputs: Vec::new(), format: self.format, hdr_on: self.hdr_on };
        let mut all = Vec::new();
        all.extend(self.looks.iter().map(|&k| SetKeys { looks: vec![k], ..none() }));
        all.extend(self.scene.iter().map(|&k| SetKeys { scene: vec![k], ..none() }));
        all.extend(self.area_marks.iter().map(|&k| SetKeys { area_marks: vec![k], ..none() }));
        all.extend(self.ordered.iter().map(|&k| SetKeys { ordered: vec![k], ..none() }));
        all.extend(self.outputs.iter().map(|&k| SetKeys { outputs: vec![k], ..none() }));
        all
    }
}

/// Settings a picture can be drawn with, for `Renderer::prepare_also`: the Graphics page's (the picture), Black Level's,
/// HDR's (its look and the screen's room, none: off) and the looks the Lighting and Grounding rows give.
#[derive(Clone, Debug)]
pub struct Settings {
    /// What gives them (for the log): the row and its value's step, or "in force".
    pub label: String,
    pub picture: crate::picture::Picture,
    pub black_level: BlackLevel,
    pub hdr: Option<hdr::HdrOn>,
    pub looks: engine::looks::Looks,
}

/// Every setting's sets asked up front (`Renderer::prepare_also`): kept made (`keep`), or let go once all are made, left
/// in the Mac's store; how many settings and sets, and since when (for the log).
struct AlsoAsked {
    keep: bool,
    /// All made (and let go, unless kept).
    done: bool,
    settings: usize,
    sets: usize,
    since: std::time::Instant,
}

/// A settings waiting to be made behind the title and the Options (`Renderer::prepare_behind`): as `preparing` names
/// it, whether its sets need HDR's drawing, and its sets not asked yet, one to a `SetKeys`, the next one last.
struct BehindSettings {
    name: String,
    hdr_on: bool,
    sets: Vec<SetKeys>,
    /// A mix further than one switch away (`Renderer::prepare_behind_more`): made from carried programs only
    /// (`NoFurther`).
    further: bool,
}

/// Why no mix of settings further than one switch away is made behind the title and the Options (any more) this run.
/// They are made from carried programs only (the owner's choice, Dec 3: where the carried programs are not used the
/// game does by itself what it did before them, his settings and every one-step change prepared, "nothing more"):
/// made the old way, the 648 sets take about 21 minutes and overfill the Mac's store (docs/notes/instant-switch.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoFurther {
    /// No programs file is read (none in the app, not a whole one, or SH_PROGRAMS=off).
    NoFile,
    /// Every program the pictures' own settings asked was made, and no stage of any came from the programs file (a
    /// Mac that does not load its libraries, or one whose keys are others: another macOS, another build's file).
    NoneLoaded,
    /// A batch of further mixes had to make this many stages the old way (the file does not hold them, or the Mac
    /// did not take them).
    OldWay(u64),
}

impl std::fmt::Display for NoFurther {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoFurther::NoFile => write!(f, "no programs file is read"),
            NoFurther::NoneLoaded => write!(f, "no stage came from the programs file"),
            NoFurther::OldWay(n) => write!(f, "a batch of further mixes had to make {n} stages the old way"),
        }
    }
}

/// Whether mixes further than one switch away may be handed over now (`Renderer::further_behind`): never once they
/// `ended` this run; ended (the reason) where no programs file is read (`reading`) or none of the stages of the
/// pictures' own settings came from it (`none_loaded`, once those are made); else only once a stage has come from it
/// (`loaded`).
pub(crate) fn further_now(ended: bool, reading: bool, none_loaded: Option<bool>, loaded: u64) -> Result<bool, NoFurther> {
    if ended {
        return Ok(false);
    }
    if !reading {
        return Err(NoFurther::NoFile);
    }
    if none_loaded == Some(true) {
        return Err(NoFurther::NoneLoaded);
    }
    Ok(loaded > 0)
}

thread_local! {
    /// While a batch of further mixes asks its sets on this thread (`Renderer::behind_making`): where the stages their
    /// making takes the old way are counted (`watched`).
    static OLD_WAY_INTO: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicU64>>> = const { std::cell::RefCell::new(None) };
}

/// The stages this thread made the old way so far though a programs file is read (gpu::programs).
#[cfg(not(test))]
fn old_way_here() -> u64 {
    crate::programs::old_way_here()
}

/// (The tests': with those a test says its thread made.)
#[cfg(test)]
fn old_way_here() -> u64 {
    crate::programs::old_way_here() + tests::OLD_WAY_HERE.with(Cell::get)
}

/// `make` as its thread runs it: asked by a batch of further mixes (`OLD_WAY_INTO`, read here, on the asking thread),
/// the stages its making takes the old way are added to the batch's count; asked by anything else, `make` itself.
fn watched<V>(make: impl FnOnce() -> V + Send + 'static) -> impl FnOnce() -> V + Send + 'static {
    let into = OLD_WAY_INTO.with(|w| w.borrow().clone());
    move || {
        let Some(into) = into else { return make() };
        let before = old_way_here();
        let made = make();
        into.fetch_add(old_way_here() - before, std::sync::atomic::Ordering::Relaxed);
        made
    }
}

/// Behind the title and the Options (`Renderer::prepare_behind`; the owner, Dec 2: "load the most important things and
/// then let it in the background load the rest"): the settings waiting, the next first; those whose sets were all asked
/// in the batch being made; and whether a batch is being made (its sets let go once made: the Mac's store keeps them).
#[derive(Default)]
struct Behind {
    settings: std::collections::VecDeque<BehindSettings>,
    asked: Vec<String>,
    batch: bool,
    /// The sets of the settings waiting (a set two settings share is asked for the first of them).
    seen: std::collections::HashSet<String>,
    /// Why no further mix is made any more this run (`NoFurther`); none: they may be.
    no_further: Option<NoFurther>,
    /// Once every program the pictures' own settings asked is made: whether no stage of any came from the programs
    /// file though it was asked (`Renderer::behind_making`); none: not known yet.
    none_loaded: Option<bool>,
    /// The stages the batch of further mixes being made took the old way (`watched`).
    old_way: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Behind {
    /// The next set of the batch being asked, a batch of further mixes (`further`) or of the settings one switch away:
    /// the next set of the settings waiting first, a settings whose sets are all asked named as asked (`asked`); none
    /// when nothing waits, or when the next settings is of the other kind (a batch is of one kind, so the stages a
    /// batch of further mixes made the old way are its own).
    fn next(&mut self, further: bool) -> Option<SetKeys> {
        loop {
            let front = self.settings.front_mut()?;
            if front.further != further {
                return None;
            }
            if let Some(keys) = front.sets.pop() {
                return Some(keys);
            }
            if let Some(s) = self.settings.pop_front() {
                self.asked.push(s.name);
            }
        }
    }

    /// No further mix from here on this run, for `why` (the first reason stands): those waiting are let go, the
    /// settings one switch away stay. How many were let go; none when they had ended before.
    fn end_further(&mut self, why: NoFurther) -> Option<usize> {
        if self.no_further.is_some() {
            return None;
        }
        self.no_further = Some(why);
        let before = self.settings.len();
        self.settings.retain(|s| !s.further);
        Some(before - self.settings.len())
    }
}

/// Up front: the settings the sets were asked for, whether the first picture of play waited for them since, whether play
/// began (nothing made from then on), and the pictures that found no set made (drawn by the general pipelines).
#[derive(Default)]
struct UpFront {
    prepared: Option<Prepared>,
    /// Every settings the pictures drawn asked for (`prepare`), and every setting's asked besides (`prepare_also`).
    own: Vec<Prepared>,
    also: Option<AlsoAsked>,
    also_settings: Vec<Prepared>,
    /// The settings waiting to be made behind the title and the Options, a few sets at a time (`prepare_behind`).
    behind: Behind,
    /// The sizes in pixels the window's picture has after a switch between the full screen and the window
    /// (`set_other_sizes`): the pictures' own settings are kept made for them too (`elsewhere`).
    other_outs: Vec<[u32; 2]>,
    /// The game is on its title's menu or in the Options, not on its way to play (the window's say, `set_quiet`): only
    /// then are the sets behind asked.
    quiet: bool,
    /// Sets the pictures' own settings asked (`prepare`), or a first start's (`prepare_also`), are being made: play
    /// waits for them and the game says so; false while only sets behind are (`held`).
    held: bool,
    /// How many sets were being made when last looked (`up_front_making`).
    making: usize,
    /// The programs of the sets made and of those asked as last counted (`preparing`), and how many times the sets
    /// had changed by then (`sets_changes`; none: never counted): counted again only once that has moved, so the
    /// count is right whenever it is read and no set is walked while none is asked, made or let go (play).
    programs: (u64, u64),
    counted_at: Option<u64>,
    /// How many times the looks' general sets asked or made changed (as `Fitted::changes`).
    looks_changes: u64,
    /// The sets asked now are the pictures' own settings' (`prepare`): each kept by its name when the sets made for
    /// other settings are let go (`drop_unmarked`), whoever asked it first.
    keeping: bool,
    /// The settings whose sets were all made behind the title and the Options (`prepare_behind`), as `preparing` names
    /// them, for the window's record of what this Mac made (`made_besides`).
    made_besides: Vec<String>,
    /// The game holds play's first scene until every set is made (`ready_for`, the window): no picture waits.
    gated: bool,
    /// Every settings the sets were asked for so far (`prepare`), as written (`preparing`).
    asked_for: Vec<String>,
    /// The game's first step offered (`ready_for`), and since when the game holds play's scene (for the log).
    first_step: Option<std::time::Instant>,
    held_since: Option<std::time::Instant>,
    ready: bool,
    in_play: bool,
    played: bool,
    misses: u64,
}

/// Pipelines fitted to a picture (`Renderer::fit`), by what they are made for: made on a thread of their own when first
/// asked; until then, or where they could not be made, none, and the general pipelines draw the same picture.
struct Fitted<K, V> {
    made: HashMap<K, Option<V>>,
    making: HashMap<K, (std::sync::mpsc::Receiver<V>, std::time::Instant)>,
    /// How many pipelines each set asked for makes (`counted`; 1 each when not counted): its weight in the share made.
    weights: HashMap<K, u32>,
    /// The sets asked before every setting's were (`Renderer::prepare_also`, kept in the Mac's store alone): the others
    /// are let go once all are made (`drop_unmarked`).
    marked: Option<std::collections::HashSet<K>>,
    /// How many times the sets asked or made changed (one asked, made or given up, some let go): what was counted of
    /// them (`weighed`) stands until it moves.
    changes: u64,
}

impl<K: Copy + Eq + std::hash::Hash + std::fmt::Debug, V: Send + 'static> Fitted<K, V> {
    fn new() -> Fitted<K, V> {
        Fitted { made: HashMap::new(), making: HashMap::new(), weights: HashMap::new(), marked: None, changes: 0 }
    }

    /// The sets asked so far marked: those asked after them are let go at `drop_unmarked`.
    fn mark(&mut self) {
        self.marked = Some(self.made.keys().chain(self.making.keys()).copied().collect());
    }

    /// While marked: the set `key` marked as well, kept at `drop_unmarked` whoever asked it and whenever.
    fn keep(&mut self, key: K) {
        if let Some(marked) = &mut self.marked {
            marked.insert(key);
        }
    }

    /// The sets made since `mark` let go (their pipelines stay in the Mac's store): how many. None while one is being made.
    fn drop_unmarked(&mut self) -> usize {
        let Some(marked) = self.marked.take() else { return 0 };
        self.changes += 1;
        let before = self.made.len();
        self.made.retain(|key, _| marked.contains(key));
        self.weights.retain(|key, _| marked.contains(key) || self.making.contains_key(key));
        before - self.made.len()
    }

    /// Whether the pipelines for `key` were asked for.
    fn asked(&self, key: &K) -> bool {
        self.made.contains_key(key) || self.making.contains_key(key)
    }

    /// The pipelines for `key` made by `make`, on a thread of their own.
    fn ask(&mut self, key: K, make: impl Fn() -> V + Send + 'static) {
        self.changes += 1;
        self.weights.insert(key, counted(&make));
        // (Asked by a batch of further mixes: the stages it makes the old way counted, `watched`.)
        let make = watched(make);
        let (send, made) = std::sync::mpsc::channel();
        if fit_mode() != 0 {
            // (Up front: on the up-front threads.)
            let job: Job = Box::new(move || {
                let _ = send.send(make());
            });
            if let Ok(pool) = up_front_pool().lock() {
                let _ = pool.send(job);
            }
            self.making.insert(key, (made, std::time::Instant::now()));
            return;
        }
        let spawned = std::thread::Builder::new().name("fitted pipelines".into()).spawn(move || {
            let _ = send.send(make());
        });
        match spawned {
            Ok(_) => {
                self.making.insert(key, (made, std::time::Instant::now()));
            }
            Err(e) => {
                eprintln!("[pipelines] no thread for the pipelines fitted to {key:?} ({e}): the general ones draw it");
                self.made.insert(key, None);
            }
        }
    }

    /// The pipelines for `key` once made (asked before), waited for unless `aside`.
    fn get(&mut self, key: &K, aside: bool) -> Option<&V> {
        if let Some((made, since)) = self.making.get(key) {
            let got = if aside { made.try_recv() } else { made.recv().map_err(|_| std::sync::mpsc::TryRecvError::Disconnected) };
            match got {
                Ok(set) => {
                    eprintln!("[pipelines] fitted to {key:?} made in {} ms", since.elapsed().as_millis());
                    self.made.insert(*key, Some(set));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    eprintln!("[pipelines] the pipelines fitted to {key:?} could not be made: the general ones draw it");
                    self.made.insert(*key, None);
                }
            }
            self.making.remove(key);
            self.changes += 1;
        }
        self.made.get(key).and_then(Option::as_ref)
    }

    /// How many sets were asked for.
    fn count(&self) -> usize {
        self.made.len() + self.making.len()
    }

    /// The pipelines of the sets made (or given up), and of every set asked for (`weights`).
    fn weighed(&self) -> (u64, u64) {
        let weight = |key: &K| u64::from(self.weights.get(key).copied().unwrap_or(1));
        (self.made.keys().map(weight).sum(), self.made.keys().chain(self.making.keys()).map(weight).sum())
    }

    /// The sets made by now taken in, never waiting: how many are still being made.
    fn poll_all(&mut self) -> usize {
        let keys: Vec<K> = self.making.keys().copied().collect();
        for key in &keys {
            self.get(key, true);
        }
        self.making.len()
    }

    /// Every set asked for and still being made waited for: how many.
    fn wait_all(&mut self) -> usize {
        let keys: Vec<K> = self.making.keys().copied().collect();
        for key in &keys {
            self.get(key, false);
        }
        keys.len()
    }

    /// Whether the pipelines for `key` are still being made.
    fn making(&self, key: &K) -> bool {
        self.making.contains_key(key)
    }

    /// The pipelines for `key` if made.
    fn made(&self, key: &K) -> Option<&V> {
        self.made.get(key).and_then(Option::as_ref)
    }
}

/// A scene pipeline's kind: its blend code (`canvas::blend_code`), marking, whether it cuts texels, whether it is
/// one-sided, whether it writes the marks picture (an opaque draw's, on a frame that reads the marks: `Marking`), and
/// whether it is an opaque draw that is none of the light layers (`no_layer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Kind {
    blend: u32,
    mark: u8,
    cuts: bool,
    one_sided: bool,
    marks_picture: bool,
    /// An opaque draw that is none of the light layers HDR takes (`Cmd::layer`): drawn by the program made without what
    /// only a light layer takes (scene.wgsl `NO_LAYER`), in a set made for a picture's own paths; a set made for any
    /// picture has none, and draws it by the opaque program with the tests (`pipeline_of`), the same pixels.
    no_layer: bool,
}

/// Which of a set's opaque pipelines (and its sky's) are made: those that write the marks picture (for a frame that reads
/// the marks: `Lists::checks`), those that do not, or both (the general sets, which draw any frame). A blend writes no
/// mark into the picture, so a blend's pipeline never names it, and the blends' pass can read it (`blend_pass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marking {
    Without,
    With,
    Both,
}

impl Marking {
    /// A set for frames that read the marks (`marks_picture`) or that do not.
    fn of(marks_picture: bool) -> Marking {
        if marks_picture { Marking::With } else { Marking::Without }
    }

    /// The opaque pipelines made: without the marks picture, with it.
    fn made(self) -> &'static [bool] {
        match self {
            Marking::Without => &[false],
            Marking::With => &[true],
            Marking::Both => &[false, true],
        }
    }

    /// With the marks picture: the layings of the marks are made too (`LAY`).
    fn with(self) -> bool {
        self != Marking::Without
    }
}

/// The pipelines of the game's flat added light models in Version 1's order (`Cmd::in_order`), made on a thread when a
/// picture first draws by them (`Renderer::fit_ordered`): the order pass's (`order_pipelines`), a scene pass's (with
/// HDR's planes, with the marks picture, with the looks of these flags or none: `scene_pipelines`, `looks_pipelines`),
/// and the effects' area's marks' (in their own pass, or in the scene's with HDR's planes or not:
/// `area_mark_pipelines`). Each for any picture (`Paths::ALL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Ordered {
    Order,
    Scene { lit: bool, looks: u8 },
    Marks(Option<bool>),
}

/// The pipelines of the game's flat added light models in Version 1's order for the effects' area's drawing and for its
/// marks (`Renderer::area_pass`).
type OrderedSets<'a> = (Option<&'a HashMap<Kind, wgpu::RenderPipeline>>, Option<&'a HashMap<Kind, wgpu::RenderPipeline>>);

/// The marks picture in a pass whose draws `draw_cmds` draws: not in it, written by its opaque draws, or read by each
/// draw's laying of the marks under it (`blend_pass`; the group it is read by, in the place of the draw's picture).
#[derive(Clone, Copy)]
enum MarksPicture<'a> {
    None,
    Written,
    Read(&'a wgpu::BindGroup),
}


/// The scene's pipelines: one per kind (`Kind`), and the sky without the marks picture and with it (each where made:
/// `Marking`).
struct ScenePipelines {
    drawn: HashMap<Kind, wgpu::RenderPipeline>,
    sky: [Option<wgpu::RenderPipeline>; 2],
}

impl ScenePipelines {
    /// The pipeline for blend code `blend`, marking `mark`, whether the draw cuts texels, whether it is one-sided, (an
    /// opaque draw) whether it writes the marks picture, and whether it is a light layer (`layer`). Only opaque texels
    /// are drawn without the cut.
    fn of(&self, blend: u32, mark: u8, cuts: bool, one_sided: bool, marks_picture: bool, layer: bool) -> &wgpu::RenderPipeline {
        pipeline_of(&self.drawn, kind_of(blend, mark, cuts, one_sided, marks_picture, layer))
    }

    /// The sky's pipeline, writing the marks picture or not.
    fn sky(&self, marks_picture: bool) -> &wgpu::RenderPipeline {
        self.sky[usize::from(marks_picture)].as_ref().expect("the sky made for the frames its set draws")
    }
}

/// The kind of a draw of blend code `blend`, marking `mark`, cutting texels or not, one-sided or not, in a pass whose
/// opaque draws write the marks picture or not, a light layer or not (`layer`): only opaque texels are drawn without
/// the cut, only they write it, and only they take a program of their own when they are no light layer.
fn kind_of(blend: u32, mark: u8, cuts: bool, one_sided: bool, marks_picture: bool, layer: bool) -> Kind {
    let opaque = blend == canvas::blend_code(Blend::Opaque);
    Kind { blend, mark, cuts: cuts || !opaque, one_sided, marks_picture: marks_picture && opaque, no_layer: opaque && !layer }
}

/// The pipeline of `kind` in a set's `drawn`: an opaque draw that is no light layer by its own where the set has it
/// (a set made for a picture's own paths), else by the opaque program with the tests.
fn pipeline_of(drawn: &HashMap<Kind, wgpu::RenderPipeline>, kind: Kind) -> &wgpu::RenderPipeline {
    drawn.get(&kind).unwrap_or_else(|| &drawn[&Kind { no_layer: false, ..kind }])
}

/// The beam's shadows' ease (the step it was last taken at, how far in) taken on to `frame`'s step: in over
/// `SHADOW_EASE` game steps while the light is carried, none without it.
fn shadow_ease((last, eased): (u64, f32), frame: &Frame) -> (u64, f32) {
    let carried = frame.lights.first().is_some_and(|x| x.kind == engine::scene::LightKind::Point && x.carried.is_some());
    (frame.clock.step, if carried { (eased + frame.clock.step.saturating_sub(last) as f32 / SHADOW_EASE).min(1.0) } else { 0.0 })
}

/// A frame whose picture is the same at any step: it draws nothing of the world (so nothing the looks ground or ease
/// step by step) and no item view, and asks nothing of the pictures of the steps before it (the motion blur, the
/// picture relit or left as a trail, the kept picture, the vision's softening).
fn same_at_any_step(frame: &Frame) -> bool {
    !frame.has_view() && frame.item_view.is_none() && !frame.relit && frame.feedback.is_none() && frame.blur.is_none() && frame.kept.is_none() && !frame.softened
}

/// Which of the scene's pictures hold their clear at every pixel, nothing drawn on them since they were cleared (by the
/// scene pass, or the light layers' plane by `clear_layer`): the scene's picture (`Start`'s colour, black), and HDR's
/// planes beside it (none of the light). Each false where it is not known so: made anew, or drawn on.
#[derive(Clone, Copy, Debug, Default)]
struct Cleared {
    scene: bool,
    /// HDR's over and lit planes.
    over_lit: bool,
    /// HDR's light layers' plane.
    layer: bool,
}

/// What a picture was drawn from besides its frame, its canvas and the renderer's settings: the records on the card
/// (their count) and its output's size and format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drawn {
    uploads: u64,
    out: [u32; 2],
    format: wgpu::TextureFormat,
}

/// What the steps handed over since the trail's and the motion blur's pictures were last held asked of them: how many
/// in a row asked the trail or the picture lit over itself (each lays the held picture once), and the darkest level a
/// step asked of the motion blur (a darkening on any of them darkens the held picture). None counted (`ask` not
/// called): the step drawn alone. Each step once, however often it is asked (`last`: its number).
#[derive(Clone, Copy, Debug, Default)]
struct StepsAsked {
    trail: u32,
    blur: Option<u8>,
    last: Option<u64>,
}

impl StepsAsked {
    /// A step handed over.
    fn handed(&mut self, frame: &Frame) {
        if self.last.replace(frame.clock.step) == Some(frame.clock.step) {
            return;
        }
        self.trail = if frame.relit || frame.feedback.is_some_and(|f| !f.own) { self.trail + 1 } else { 0 };
        self.blur = frame.blur.map(|b| self.blur.map_or(b.level, |l| l.min(b.level)));
    }
}

pub struct Renderer {
    gpu: Gpu,
    /// HDR's general scene set made with the others (`with`'s `hdr_ahead`), for HDR's drawing to take (`make_hdr`).
    lit_general: Option<ScenePipelines>,
    pub resources: Resources,
    /// The finer pictures handed in are drawn (`show_finer`).
    finer_shown: bool,
    timer: Option<Timer>,
    depth_format: wgpu::TextureFormat,
    scene_layout: wgpu::BindGroupLayout,
    marks_layout: wgpu::BindGroupLayout,
    final_layout: wgpu::BindGroupLayout,
    under_layout: wgpu::BindGroupLayout,
    final_pipeline_layout: wgpu::PipelineLayout,
    /// The grade's: the final's, and the effects' area it reads (gpu::area `EffectsArea::grade_group`).
    grade_pipeline_layout: wgpu::PipelineLayout,
    output_module: wgpu::ShaderModule,
    scene_pipelines: ScenePipelines,
    /// What the scene's pipelines are made from (a check makes its own two sets from them: `watch`).
    scene_parts: (wgpu::ShaderModule, SceneLayouts),
    /// A check's pipelines: the shaken ones and the ones that write names (none: no check is watching).
    check_pipelines: Option<[ScenePipelines; 2]>,
    /// The canvas's pipelines, by blend (`canvas::blend_code`), drawn in the grade pass.
    canvas_pipelines: [wgpu::RenderPipeline; canvas::PIPELINES],
    /// The 2D lights the effects' area takes, marking it (`canvas_marks`; output.wgsl `fs_canvas_mark`): into the marks
    /// picture, and into the stencil's own bit where the 3D's marks are made in the scene's own pass (none without the
    /// stencil).
    canvas_mark: wgpu::RenderPipeline,
    canvas_mark_stencil: Option<wgpu::RenderPipeline>,
    /// The final pass's pipeline, by output format; the grade pass's.
    finals: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// The final pass's pipelines fitted to the picture (`fit_final`): by the output's format, HDR's (`fs_final_hdr`) or
    /// today's, and the picture's paths (gpu::picture `OutputPaths`).
    fitted_finals: Fitted<(wgpu::TextureFormat, bool, OutputPaths), wgpu::RenderPipeline>,
    /// The grade's pipelines fitted to the picture (`fit_grade`): HDR's or today's, by the picture's paths.
    fitted_grades: Fitted<(bool, OutputPaths), wgpu::RenderPipeline>,
    /// The grade and the final pass as one, fitted to the picture (`fit_shown`): by the output's format, HDR's
    /// (`fs_shown_hdr`) or today's (`fs_shown`), and the picture's paths, the two passes' (and HDR's steps).
    fitted_shown: Fitted<(wgpu::TextureFormat, bool, OutputPaths), wgpu::RenderPipeline>,
    grade_pipeline: wgpu::RenderPipeline,
    /// The item view (E3): its own camera, lights and depth, drawn into a picture of its own the canvas lays.
    item_views: ItemViews,
    view: wgpu::Buffer,
    records: Grow,
    bones: Grow,
    items: Grow,
    ramp: Grow,
    sheets: Grow,
    canvas: Grow,
    /// The game's flat added light models in Version 1's order (`Cmd::in_order`): the draws' places in it (scene.wgsl
    /// `orders`), the order's picture (made with the scene's pictures: `make_targets`), the picture bound while there is
    /// none, the scene's group for the order pass (the stand-in in the picture's place), and their pipelines (`Ordered`),
    /// each set made when a picture first draws by it.
    orders: Grow,
    order: Option<OrderPictures>,
    no_order: wgpu::TextureView,
    order_group: Option<wgpu::BindGroup>,
    ordered: Fitted<Ordered, HashMap<Kind, wgpu::RenderPipeline>>,
    scene_group: Option<wgpu::BindGroup>,
    /// The effects' area (gpu::area): its view, its scene group, its marking pipelines, its pictures and passes.
    view_area: wgpu::Buffer,
    scene_group_area: Option<wgpu::BindGroup>,
    area_marks: ScenePipelines,
    effects_area: crate::area::EffectsArea,
    /// The pictures sized to the output.
    targets: Option<Targets>,
    /// The picture of the step before, held while the game asks it laid over this one (`Frame::relit`).
    relit: crate::relit::Relit,
    /// A step's 3D picture kept while the game asks it laid over later ones (`Frame::kept`).
    kept: crate::kept::Kept,
    /// The 3D picture softened over itself while the game asks it (`Frame::softened`).
    softened: crate::softened::Softened,
    /// The window's note over the finished picture (`set_overlay`).
    overlay: crate::overlay::Overlays,
    /// The answers to the place the game asks about (`Frame::sight`), and the picture of one pixel it is asked in.
    sight: Sight,
    asked_in: Option<OnePixel>,
    /// The draws the last question made (`ask`).
    asked_draws: u32,
    /// The picture last shown, held while the game asks its motion blur (`Frame::blur`).
    blur: crate::blur::Blur,
    /// What the steps handed over since the trail's and the motion blur's pictures were last held asked of them
    /// (`ask`): a step not drawn (two run at a callback, Frame Rate 30) lays and darkens them too.
    steps_asked: StepsAsked,
    scratch: Scratch,
    /// The canvas's corners and runs, refilled each frame.
    painting: Painting,
    belt: wgpu::util::StagingBelt,
    blended: Frame,
    /// The frame the coming picture is drawn from (`repeats`), and what the last picture was drawn from besides its
    /// frame and canvas (none: a picture of a frame or a check of its own, never repeated).
    coming: Frame,
    drawn: Option<Drawn>,
    /// The canvas the last picture was drawn with.
    canvas_drawn: Option<Canvas>,
    /// Something a picture is drawn from was set anew since the last picture.
    set_anew: bool,
    /// The side bars the window holds beside its picture (`set_side_bars`; none: none).
    side_bars: Option<crate::picture::SideBars>,
    /// Widescreen's side strips of the picture being drawn: where the game's own screen begins and ends across the
    /// 3D's area, as shares of the area's width (none: the 3D's area is the game's screen, no strip). A room shown
    /// only in the picture's sides is cut there (`side_cuts`).
    side_strips: Option<[f32; 2]>,
    /// The last picture read the grounding's store (`Ground::load`), with this many meshes known by name then: what is
    /// still to come in there, and a mesh the picture's own drawing first named after it (the store takes a model
    /// from the picture after), change the next.
    ground_read: Option<usize>,
    /// The last picture went without pipelines still being made on their threads (fitted ones, a look's): the next
    /// may be drawn by them.
    fitting: bool,
    /// Which of the scene's pictures hold their clear at every pixel as the drawing left them (`Cleared`): a scene pass
    /// with nothing to draw is not drawn again over them (`draw_as`).
    cleared: Cleared,
    stats: Stats,
    /// Black Level (`set_black_level`), the game's Brightness Level of the coming picture (`set_brightness_level`), and
    /// the final pass's numbers for it.
    black_level: BlackLevel,
    brightness_level: u8,
    black_numbers: wgpu::Buffer,
    /// What the last picture drawn carries for Black Level (a picture shown again keeps it: `black_level::Shown`).
    black_shown: black_level::Shown,
    /// The fire's look, the whole game's and each fire's own (`set_flames`).
    flames: Flames,
    /// The picture's resolution, its Screen Scale and the jitter (`set_picture`), and the final pass's and the 2D's
    /// numbers for it (gpu::picture).
    picture: crate::picture::Picture,
    look_numbers: wgpu::Buffer,
    /// A piece of the game's screen drawn alone (`set_window`; none: the whole picture), and where the last picture had
    /// the game's screen on its output (`screen_on_output`).
    window: Option<[f32; 4]>,
    screen_shown: [f32; 4],
    game_pixel: f32,
    looks_pending: bool,
    /// HDR (gpu::hdr) for the coming pictures (`set_hdr`; none: today's picture), its look at the frame's place, and
    /// its drawing, made when it is first on.
    hdr: Option<hdr::HdrOn>,
    hdr_at: hdr::AtPlace,
    hdr_gpu: Option<HdrGpu>,
    /// HDR's drawing being made on a thread of its own (`hdr_made`, the looks made aside), taken in once made.
    hdr_making: Option<std::sync::mpsc::Receiver<HdrGpu>>,
    /// HDR's drawing made for every setting's sets alone (`prepare_also`): let go with them where they are let go.
    hdr_made_for_also: bool,
    /// The looks' general sets asked before every setting's were (`mark_asked`).
    looks_marked: Option<std::collections::HashSet<(u8, bool)>>,
    /// The new looks (gpu::looks; engine::looks) for the coming pictures (`set_looks`; all off, the renderer's start:
    /// today's picture exactly, by today's pipelines), and their drawing, made when one is first on.
    looks: engine::looks::Looks,
    looks_gpu: Option<crate::looks::LooksGpu>,
    /// The game step last drawn and how far the beam's shadows have eased in (0 .. 1).
    shadow_ease: (u64, f32),
    /// The point the bearer's shadows are taken from, as it has eased, and the game step it was at.
    beam_eye: Option<([f32; 3], u64)>,
    /// The grounding's yardstick is traced for the coming picture (`set_reference_due`; a headless run's pictures it
    /// writes): it is slow, so the pictures in between keep the last one traced.
    reference_due: bool,
    /// The looks' pipelines made on a thread of their own, today's picture drawn until they are (`set_looks_aside`).
    looks_aside: bool,
    /// The look the last picture was drawn with at its place (none: today's picture), drawn again while a new one's
    /// pipelines are being made aside.
    looks_drawn: Option<engine::looks::Look>,
    /// The scene's and the looks' pipelines fitted to the picture (`fit`), by its paths, HDR's planes and the marks
    /// picture (the looks' by their flags too).
    fitted_scene: Fitted<(Paths, bool, bool), ScenePipelines>,
    fitted_looks: Fitted<(u8, Ways, bool, Paths, bool), HashMap<Kind, wgpu::RenderPipeline>>,
    /// The light layers' marking pipelines fitted to the picture (`fit_area_marks`), by its paths.
    fitted_area_marks: Fitted<(Paths, Option<bool>), ScenePipelines>,
    /// Up front (`fit_mode`): the sets asked before play (`prepare`).
    up: UpFront,
}

/// HDR's drawing (gpu::hdr): the scene's, the 2D's and the final pass's pipelines that write and read the planes, the
/// planes, and the final pass's numbers.
struct HdrGpu {
    scene: ScenePipelines,
    grade: wgpu::RenderPipeline,
    canvas: [wgpu::RenderPipeline; canvas::PIPELINES],
    /// The 2D lights' layer (`canvas_lights_pass`).
    canvas_light: wgpu::RenderPipeline,
    finals: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    final_layout: wgpu::PipelineLayout,
    numbers: wgpu::Buffer,
    planes: Option<hdr::Planes>,
}

/// What HDR's drawing is made of (`Renderer::hdr_parts`), to make it on any thread.
struct HdrParts {
    gpu: Gpu,
    final_layout: wgpu::BindGroupLayout,
    grade_layout: wgpu::BindGroupLayout,
    scene_parts: (wgpu::ShaderModule, SceneLayouts),
    depth_format: wgpu::TextureFormat,
    picture_layout: wgpu::BindGroupLayout,
    under_layout: wgpu::BindGroupLayout,
    grade_pipeline_layout: wgpu::PipelineLayout,
    /// HDR's general scene set where it was made ahead (`Renderer::with`'s `hdr_ahead`).
    lit_general: Option<ScenePipelines>,
}

/// HDR's drawing (`Renderer::make_hdr`, `hdr_made`).
fn make_hdr_gpu(p: HdrParts) -> HdrGpu {
    let gpu = &p.gpu;
    let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("hdr"),
        source: wgpu::ShaderSource::Wgsl(concat!(include_str!("output.wgsl"), include_str!("hdr.wgsl")).into()),
    });
    let layout = hdr::layout(gpu);
    // (The effects' area's group second, which the grade and the final pass as one read: `fs_shown_hdr`.)
    let final_layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("hdr final"),
        bind_group_layouts: &[&p.final_layout, &p.grade_layout, &layout],
        push_constant_ranges: &[],
    });
    let (scene_module, layouts) = &p.scene_parts;
    let scene = match p.lit_general {
        Some(made) => made,
        None => scene_pipelines(gpu, scene_module, layouts, p.depth_format, Check::Picture, true, Paths::ALL, Marking::Both, None),
    };
    let canvas_layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("hdr canvas"),
        bind_group_layouts: &[&p.picture_layout, &p.under_layout],
        push_constant_ranges: &[],
    });
    let canvas = canvas_pipelines(gpu, &module, &canvas_layout, true);
    // A 2D light's share: added to the light layers' picture, its Glow written over the one there (the newest
    // light layer's kind is the pixel's: hdr.wgsl `fs_canvas_light`).
    let newest = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add };
    let canvas_light = pipeline(
        gpu,
        "hdr canvas light",
        PipelineParts {
            module: &module,
            layout: &canvas_layout,
            vertex: "vs_canvas_light",
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: canvas::CORNER_BYTES,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &canvas::CORNER_ATTRIBUTES,
            }],
            fragment: Some("fs_canvas_light"),
            targets: &[target(hdr::PLANE, Some(wgpu::BlendState { color: ADD, alpha: newest }), true)],
            depth: None,
            constants: &[],
            whole: false,
        },
    );
    let grade = pipeline(
        gpu,
        "hdr grade",
        PipelineParts {
            module: &module,
            layout: &p.grade_pipeline_layout,
            vertex: "vs_whole",
            buffers: &[],
            fragment: Some("fs_grade"),
            targets: &[target(SCENE_FORMAT, None, true), target(hdr::LEFT, None, false)],
            depth: None,
            constants: &[],
            whole: false,
        },
    );
    let numbers = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("hdr numbers"),
        size: hdr::NUMBERS_BYTES as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    HdrGpu { scene, grade, canvas, canvas_light, finals: HashMap::new(), module, layout, final_layout, numbers, planes: None }
}

impl Renderer {
    /// A renderer on `gpu`, reading records from under `records` (none: only what is added by hand).
    pub fn new(gpu: Gpu, records: Option<&Path>) -> Renderer {
        let (resources, sight) = Renderer::parts(&gpu, records);
        Renderer::with(gpu, resources, sight, false)
    }

    /// The two parts the game's side holds from the start, made first: the records (their reader for the game's
    /// loads) and the sight (`sight`). `with` makes the rest, on another thread if wanted.
    pub fn parts(gpu: &Gpu, records: Option<&Path>) -> (Resources, Sight) {
        (Resources::new(gpu, records), Sight::new(gpu))
    }

    /// A renderer on `gpu` with its records and sight (`parts`).
    /// With `hdr_ahead` (the player's HDR in use) HDR's general scene set is made with the others.
    pub fn with(gpu: Gpu, resources: Resources, sight: Sight, hdr_ahead: bool) -> Renderer {
        let device = &gpu.device;
        let depth_format = if gpu.depth_stencil { DEPTH_FORMAT } else { DEPTH_ONLY };
        let entry = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let storage = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uniform =
            wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        // The view, the draws' records, the bones, the fog's ramp and the sheets' moves (`InPlane`).
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[
                entry(0, both, uniform),
                entry(1, both, storage),
                entry(2, both, storage),
                entry(3, both, storage),
                entry(4, both, storage),
                // (The game's flat added light models in Version 1's order: the order's picture and the draws' places.)
                entry(5, wgpu::ShaderStages::FRAGMENT, texture),
                entry(6, both, storage),
            ],
        });
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let marks_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("marks"),
            entries: &[entry(7, fragment, texture)],
        });
        let final_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("final"),
            entries: &[entry(1, fragment, texture), entry(2, fragment, uniform), entry(3, fragment, uniform)],
        });
        let under_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("under"),
            entries: &[entry(0, fragment, texture), entry(1, fragment, uniform)],
        });
        let scene_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("scene.wgsl"), include_str!("facing.wgsl")).into()),
        });
        let output_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("output"),
            source: wgpu::ShaderSource::Wgsl(include_str!("output.wgsl").into()),
        });
        let layout = |label: &str, groups: &[&wgpu::BindGroupLayout]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                push_constant_ranges: &[],
            })
        };
        let scene_layouts = SceneLayouts {
            scene: layout("scene", &[&scene_layout, &resources.picture_layout]),
            mesh: layout("scene's meshes", &[&scene_layout, &resources.picture_layout, &resources.face_layout]),
            lay: layout("marks laid", &[&scene_layout, &marks_layout]),
            lay_mesh: layout("marks laid under meshes", &[&scene_layout, &marks_layout, &resources.face_layout]),
        };
        let final_pipeline_layout = layout("final", &[&final_layout]);
        let canvas_pipeline_layout = layout("canvas", &[&resources.picture_layout, &under_layout]);
        // The general sets (a pass's every kind of draw: the scene's, the light layers' marks, and HDR's scene with
        // `hdr_ahead`) made side by side on threads of their own while the rest is made here; each made here where no
        // thread could be had.
        let beside = |lit: Option<bool>| {
            let (gpu, module, layouts) = (gpu.clone(), scene_module.clone(), scene_layouts.clone());
            std::thread::Builder::new()
                .name("general pipelines".into())
                .spawn(move || match lit {
                    Some(lit) => scene_pipelines(&gpu, &module, &layouts, depth_format, Check::Picture, lit, Paths::ALL, Marking::Both, None),
                    None => area_mark_pipelines(&gpu, &module, &layouts, depth_format, Paths::ALL, None, false),
                })
                .ok()
        };
        let (scene_set, area_set, lit_set) = (beside(Some(false)), beside(None), if hdr_ahead { beside(Some(true)) } else { None });
        let effects_area = crate::area::EffectsArea::new(&gpu, depth_format);
        let grade_pipeline_layout = layout("grade", &[&final_layout, &effects_area.grade_layout]);
        let canvas_pipelines = canvas_pipelines(&gpu, &output_module, &canvas_pipeline_layout, false);
        let canvas_marking = |stencil: bool| {
            let raised = wgpu::StencilFaceState { compare: wgpu::CompareFunction::Always, pass_op: wgpu::StencilOperation::Replace, ..Default::default() };
            let marks = [target(MARK_FORMAT, None, true)];
            let buffers = [wgpu::VertexBufferLayout { array_stride: canvas::CORNER_BYTES, step_mode: wgpu::VertexStepMode::Vertex, attributes: &canvas::CORNER_ATTRIBUTES }];
            let parts = PipelineParts {
                module: &output_module,
                layout: &canvas_pipeline_layout,
                vertex: "vs_canvas",
                buffers: &buffers,
                fragment: Some(if stencil { "fs_canvas_mark_stencil" } else { "fs_canvas_mark" }),
                targets: if stencil { &[] } else { &marks },
                depth: stencil.then(|| wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::Always,
                    stencil: wgpu::StencilState { front: raised, back: raised, read_mask: AREA_MARK, write_mask: AREA_MARK },
                    bias: Default::default(),
                }),
                constants: &[],
                whole: false,
            };
            pipeline(&gpu, "effects' area: the 2D lights' marks", parts)
        };
        let canvas_mark = canvas_marking(false);
        let canvas_mark_stencil = (depth_format == DEPTH_FORMAT).then(|| canvas_marking(true));
        let item_views = ItemViews::new(&gpu, &resources);
        let relit = crate::relit::Relit::new(&gpu);
        let kept = crate::kept::Kept::new(&gpu);
        let softened = crate::softened::Softened::new(&gpu);
        let overlay = crate::overlay::Overlays::new(&gpu);
        let blur = crate::blur::Blur::new(&gpu, depth_format);
        let grade_pipeline = pipeline(
            &gpu,
            "grade",
            PipelineParts {
                module: &output_module,
                layout: &grade_pipeline_layout,
                vertex: "vs_whole",
                buffers: &[],
                fragment: Some("fs_grade"),
                targets: &[target(SCENE_FORMAT, None, true)],
                depth: None,
                constants: &[],
                whole: false,
            },
        );
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: lighting::VIEW_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_area = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view: the effects' area"),
            size: lighting::VIEW_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let black_numbers = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("black level"),
            size: black_level::NUMBERS_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let look_numbers = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture"),
            size: crate::picture::LOOK_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let records = Grow::new(&gpu, "draws", wgpu::BufferUsages::STORAGE);
        let bones = Grow::new(&gpu, "bones", wgpu::BufferUsages::STORAGE);
        let items = Grow::new(&gpu, "effects", wgpu::BufferUsages::VERTEX);
        let ramp = Grow::new(&gpu, "fog ramp", wgpu::BufferUsages::STORAGE);
        let sheets = Grow::new(&gpu, "sheets", wgpu::BufferUsages::STORAGE);
        let canvas = Grow::new(&gpu, "canvas", wgpu::BufferUsages::VERTEX);
        let orders = Grow::new(&gpu, "places in the order", wgpu::BufferUsages::STORAGE);
        let no_order = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("no order"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: ORDER_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let joined = |set: Option<std::thread::JoinHandle<ScenePipelines>>| set.and_then(|h| h.join().ok());
        let scene_pipelines = joined(scene_set).unwrap_or_else(|| scene_pipelines(&gpu, &scene_module, &scene_layouts, depth_format, Check::Picture, false, Paths::ALL, Marking::Both, None));
        let area_marks = joined(area_set).unwrap_or_else(|| area_mark_pipelines(&gpu, &scene_module, &scene_layouts, depth_format, Paths::ALL, None, false));
        let lit_general = joined(lit_set);
        Renderer {
            lit_general,
            sight,
            gpu,
            resources,
            timer: None,
            depth_format,
            scene_layout,
            marks_layout,
            final_layout,
            under_layout,
            final_pipeline_layout,
            grade_pipeline_layout,
            output_module,
            scene_pipelines,
            scene_parts: (scene_module, scene_layouts),
            check_pipelines: None,
            canvas_pipelines,
            canvas_mark,
            canvas_mark_stencil,
            relit,
            kept,
            softened,
            overlay,
            blur,
            steps_asked: StepsAsked::default(),
            finals: HashMap::new(),
            fitted_finals: Fitted::new(),
            fitted_grades: Fitted::new(),
            fitted_shown: Fitted::new(),
            grade_pipeline,
            item_views,
            view,
            records,
            bones,
            items,
            ramp,
            sheets,
            canvas,
            orders,
            order: None,
            no_order,
            order_group: None,
            ordered: Fitted::new(),
            scene_group: None,
            view_area,
            scene_group_area: None,
            area_marks,
            effects_area,
            targets: None,
            asked_in: None,
            asked_draws: 0,
            scratch: Scratch::default(),
            painting: Painting::default(),
            belt: wgpu::util::StagingBelt::new(BELT_ROOM),
            blended: Frame::default(),
            coming: Frame::default(),
            drawn: None,
            canvas_drawn: None,
            set_anew: true,
            side_bars: None,
            side_strips: None,
            ground_read: None,
            fitting: false,
            cleared: Cleared::default(),
            stats: Stats::default(),
            black_level: BlackLevel::OFF,
            black_shown: black_level::Shown::default(),
            brightness_level: 0,
            black_numbers,
            flames: Flames::OWN_DEPTH,
            picture: crate::picture::Picture::PLAIN,
            finer_shown: true,
            look_numbers,
            window: None,
            screen_shown: [0.0; 4],
            game_pixel: 0.0,
            looks_pending: false,
            hdr: None,
            hdr_at: hdr::AtPlace::default(),
            hdr_gpu: None,
            hdr_making: None,
            hdr_made_for_also: false,
            looks_marked: None,
            looks: engine::looks::Looks::default(),
            looks_gpu: None,
            shadow_ease: (0, 0.0),
            beam_eye: None,
            reference_due: true,
            looks_aside: false,
            looks_drawn: None,
            fitted_scene: Fitted::new(),
            fitted_looks: Fitted::new(),
            fitted_area_marks: Fitted::new(),
            up: UpFront::default(),
        }
    }

    /// The new looks from here on (engine::looks; all off, the renderer's start: today's picture exactly, by today's
    /// pipelines; nothing of the looks is made or runs).
    pub fn set_looks(&mut self, looks: engine::looks::Looks) {
        self.set_anew |= self.looks != looks;
        self.looks = looks;
    }

    /// Whether the grounding's yardstick (`looks.grounding.reference`) is traced for the coming picture (true, the
    /// renderer's start: every picture; a headless run asks it only of the pictures it writes).
    pub fn set_reference_due(&mut self, due: bool) {
        // (Read by a picture with the yardstick on alone.)
        self.set_anew |= self.reference_due != due && self.looks_drawn.is_some_and(|l| l.reference);
        self.reference_due = due;
    }

    /// The looks' pipelines made on a thread of their own (`make_looks`), the look last drawn drawn until they are
    /// (today's picture when there is none): the window's, so switching the Lighting or the Grounding row never stops the
    /// picture (a set takes a second or more) and changes it once, when the new look's are made. Off (the renderer's
    /// start): the picture waits for them, so a run's pictures are the same every run.
    pub fn set_looks_aside(&mut self, aside: bool) {
        self.looks_aside = aside;
    }

    /// The looks' drawing (gpu::looks), made the first time a look is on, with the pipelines for `flags` (and HDR's
    /// planes: `lit`): whether they are made (`set_looks_aside`: being made on their thread, not yet).
    fn make_looks(&mut self, flags: u8, lit: bool) -> bool {
        if self.looks_gpu.is_none() {
            self.looks_gpu = Some(crate::looks::LooksGpu::new(&self.gpu, &self.scene_layout, &self.resources.picture_layout, &self.resources.face_layout, &self.marks_layout));
        }
        let g = self.looks_gpu.as_mut().expect("made above");
        // (The shadows' and the grounding's own only when they are on: none with the lighting alone, the game's.)
        if flags & crate::looks::SHADOWS != 0 {
            g.make_shadows(&self.gpu);
        }
        if flags & crate::looks::GROUNDING != 0 {
            g.make_ground(&self.gpu);
        }
        if flags & crate::looks::BEAM != 0 {
            g.make_beam(&self.gpu);
        }
        let key = (flags, lit);
        if self.up.keeping
            && let Some(marked) = &mut self.looks_marked
        {
            marked.insert(key);
        }
        if g.sets.contains_key(&key) {
            return true;
        }
        if !g.making.contains_key(&key) {
            let (gpu, module, layouts, format) = (self.gpu.clone(), g.module.clone(), (g.mesh_layout.clone(), g.lay_layout.clone()), self.depth_format);
            let make = move || looks_pipelines(&gpu, &module, (&layouts.0, &layouts.1), format, flags, lit, Paths::ALL, Ways::ALL, Marking::Both, false);
            self.up.looks_changes += 1;
            g.weights.insert(key, counted(&make));
            let make = watched(make);
            let (send, made) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("looks pipelines".into())
                .spawn(move || {
                    let _ = send.send(make());
                });
            if let Err(e) = spawned {
                eprintln!("[looks] no thread for the pipelines ({e}): made here");
                let set = looks_pipelines(&self.gpu, &g.module, (&g.mesh_layout, &g.lay_layout), self.depth_format, flags, lit, Paths::ALL, Ways::ALL, Marking::Both, false);
                g.sets.insert(key, set);
                return true;
            }
            g.making.insert(key, (made, std::time::Instant::now()));
        }
        let (made, since) = g.making.get(&key).expect("asked above");
        let set = if self.looks_aside { made.try_recv().ok() } else { made.recv().ok() };
        let Some(set) = set else {
            self.fitting = true;
            return false;
        };
        eprintln!("[looks] the pipelines for looks {flags}{} made in {} ms", if lit { " with HDR" } else { "" }, since.elapsed().as_millis());
        g.making.remove(&key);
        g.sets.insert(key, set);
        self.up.looks_changes += 1;
        true
    }

    /// Whether the pipelines for `flags` (and HDR's planes: `lit`; and without them too: `area_too`) are made.
    fn looks_made(&self, flags: u8, lit: bool, area_too: bool) -> bool {
        self.looks_gpu.as_ref().is_some_and(|g| g.sets.contains_key(&(flags, lit)) && (!area_too || g.sets.contains_key(&(flags, false))))
    }

    /// Whether the picture's own scene pipelines are made: fitted to its looks' `paths` (gpu::picture `Paths`), with
    /// HDR's planes (`lit`) and with the marks picture only where a draw reads it (`marking`), and with a look on
    /// (`look_flags`, its general pipelines made) the looks' likewise, and to the lighting's `ways` (gpu::looks `Ways`).
    /// Each pixel program then has only the paths the picture takes. Asked the first time (up front: before play,
    /// `prepare`); made on threads of their own, waited for unless the looks' are made aside (`set_looks_aside`):
    /// until then the general pipelines draw the same picture.
    fn fit(&mut self, paths: Paths, lit: bool, marking: bool, look_flags: u8, ways: Ways) -> bool {
        let scene = (paths, lit, marking);
        let looks = (look_flags, ways, lit, paths, marking);
        if (!self.fitted_scene.asked(&scene) || (look_flags != 0 && !self.fitted_looks.asked(&looks))) && (self.refused(&looks) || !self.ask_fit(paths, lit, marking, look_flags, ways)) {
            return false;
        }
        let aside = self.looks_aside;
        let scene_made = self.fitted_scene.get(&scene, aside).is_some();
        let made = scene_made && (look_flags == 0 || self.fitted_looks.get(&looks, aside).is_some());
        self.fitting |= self.fitted_scene.making(&scene) || (look_flags != 0 && self.fitted_looks.making(&looks));
        made
    }

    /// The asking half of `fit`: false where the looks' drawing is not made yet.
    fn ask_fit(&mut self, paths: Paths, lit: bool, marking: bool, look_flags: u8, ways: Ways) -> bool {
        // (Fitted to the settings alone: both markings in one set.)
        let marks = if fit_mode() == 1 { Marking::Both } else { Marking::of(marking) };
        let scene = (paths, lit, marking);
        let looks = (look_flags, ways, lit, paths, marking);
        if self.up.keeping {
            self.fitted_scene.keep(scene);
            if look_flags != 0 {
                self.fitted_looks.keep(looks);
            }
        }
        if !self.fitted_scene.asked(&scene) {
            let (gpu, (module, layouts), format) = (self.gpu.clone(), self.scene_parts.clone(), self.depth_format);
            self.fitted_scene.ask(scene, move || scene_pipelines(&gpu, &module, &layouts, format, Check::Picture, lit, paths, marks, None));
        }
        if look_flags != 0 && !self.fitted_looks.asked(&looks) {
            let Some(g) = &self.looks_gpu else { return false };
            let (gpu, module, layouts, format) = (self.gpu.clone(), g.module.clone(), (g.mesh_layout.clone(), g.lay_layout.clone()), self.depth_format);
            self.fitted_looks.ask(looks, move || looks_pipelines(&gpu, &module, (&layouts.0, &layouts.1), format, look_flags, lit, paths, ways, marks, false));
        }
        true
    }

    /// Up front (`fit_mode` 1 or 2): nothing is made in play. A picture's set not made before play is drawn by the
    /// general pipelines (as until a set is made), said loudly: true. Before play, and never up front: false (asked).
    fn refused(&mut self, key: &dyn std::fmt::Debug) -> bool {
        if fit_mode() == 0 || !self.up.in_play {
            return false;
        }
        self.up.misses += 1;
        eprintln!("[up-front] MISS in play: {key:?} was not made before play: the general pipelines draw it");
        true
    }

    /// Whether the light layers' marking pipelines fitted to the picture's `paths` (gpu::picture `Paths`, of the Color
    /// Look's view they draw by) are made: each pixel program then works a light layer's colour by the paths the picture
    /// takes alone. `beside`: those for the scene's own pass (`layers_marks`), with HDR's planes in it or not; none: for
    /// the marks' own pass. Asked the first time; made on a thread of its own, waited for unless the looks' are made
    /// aside (`set_looks_aside`): until then the general pipelines mark the same pixels, in the marks' own pass.
    fn fit_area_marks(&mut self, paths: Paths, beside: Option<bool>) -> bool {
        let key = (paths, beside);
        if !self.fitted_area_marks.asked(&key) {
            if self.refused(&key) {
                return false;
            }
            self.ask_area_marks(paths, beside);
        }
        let made = self.fitted_area_marks.get(&key, self.looks_aside).is_some();
        self.fitting |= self.fitted_area_marks.making(&key);
        made
    }

    /// The asking half of `fit_area_marks`.
    fn ask_area_marks(&mut self, paths: Paths, beside: Option<bool>) {
        let key = (paths, beside);
        if self.up.keeping {
            self.fitted_area_marks.keep(key);
        }
        if !self.fitted_area_marks.asked(&key) {
            let (gpu, (module, layouts), format) = (self.gpu.clone(), self.scene_parts.clone(), self.depth_format);
            self.fitted_area_marks.ask(key, move || area_mark_pipelines(&gpu, &module, &layouts, format, paths, beside, false));
        }
    }

    /// Whether the pipelines of the game's flat added light models in Version 1's order for `key` are made (`Ordered`).
    /// Asked the first time; made on a thread of their own, waited for unless the looks' are made aside
    /// (`set_looks_aside`): until then those lights are drawn as today.
    fn fit_ordered(&mut self, key: Ordered) -> bool {
        if !self.ordered.asked(&key) && (self.refused(&key) || !self.ask_ordered(key)) {
            return false;
        }
        let made = self.ordered.get(&key, self.looks_aside).is_some();
        self.fitting |= self.ordered.making(&key);
        made
    }

    /// The asking half of `fit_ordered`: false where the looks' drawing is not made yet.
    fn ask_ordered(&mut self, key: Ordered) -> bool {
        if self.up.keeping {
            self.ordered.keep(key);
        }
        if self.ordered.asked(&key) {
            return true;
        }
        let (gpu, (module, layouts), format) = (self.gpu.clone(), self.scene_parts.clone(), self.depth_format);
        match key {
            Ordered::Order => self.ordered.ask(key, move || order_pipelines(&gpu, &module, &layouts)),
            Ordered::Scene { lit, looks: 0 } => {
                self.ordered.ask(key, move || scene_pipelines(&gpu, &module, &layouts, format, Check::Picture, lit, Paths::ALL, Marking::Both, Some(&[false, true])).drawn)
            }
            Ordered::Scene { lit, looks } => {
                let Some(g) = &self.looks_gpu else { return false };
                let (looks_module, looks_layouts) = (g.module.clone(), (g.mesh_layout.clone(), g.lay_layout.clone()));
                self.ordered.ask(key, move || {
                    // (An effect in that order is drawn by the scene's program, as every effect: never a look's.)
                    let mut made = looks_pipelines(&gpu, &looks_module, (&looks_layouts.0, &looks_layouts.1), format, looks, lit, Paths::ALL, Ways::ALL, Marking::Both, true);
                    made.extend(scene_pipelines(&gpu, &module, &layouts, format, Check::Picture, lit, Paths::ALL, Marking::Both, Some(&[false])).drawn);
                    made
                });
            }
            Ordered::Marks(beside) => self.ordered.ask(key, move || area_mark_pipelines(&gpu, &module, &layouts, format, Paths::ALL, beside, true).drawn),
        }
        true
    }

    /// Whether the final pass's pipeline fitted to the picture's `paths` (gpu::picture `OutputPaths`) is made, for the
    /// output's `format`, HDR's (`hdr`) or today's: its program then has only the paths the picture takes. Asked the
    /// first time; made on a thread of its own, waited for unless the looks' are made aside (`set_looks_aside`): until
    /// then the general pipeline draws the same picture.
    fn fit_final(&mut self, format: wgpu::TextureFormat, hdr: bool, paths: OutputPaths) -> bool {
        let key = (format, hdr, paths);
        if !self.fitted_finals.asked(&key) && (self.refused(&key) || !self.ask_final(format, hdr, paths)) {
            return false;
        }
        let aside = self.looks_aside;
        let made = self.fitted_finals.get(&key, aside).is_some();
        self.fitting |= self.fitted_finals.making(&key);
        made
    }

    /// The asking half of `fit_final`: false without HDR's drawing for HDR's.
    fn ask_final(&mut self, format: wgpu::TextureFormat, hdr: bool, paths: OutputPaths) -> bool {
        let key = (format, hdr, paths);
        if self.up.keeping {
            self.fitted_finals.keep(key);
        }
        if self.fitted_finals.asked(&key) {
            return true;
        }
        let (module, layout, entry) = match (&self.hdr_gpu, hdr) {
            (Some(h), true) => (h.module.clone(), h.final_layout.clone(), "fs_final_hdr"),
            (None, true) => return false,
            (_, false) => (self.output_module.clone(), self.final_pipeline_layout.clone(), "fs_final"),
        };
        let gpu = self.gpu.clone();
        let in_light = format.is_srgb() || matches!(format, wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float);
        self.fitted_finals.ask(key, move || {
            let mut constants = paths.constants(false, hdr);
            if !in_light {
                constants.push(("IN_LIGHT", 0.0));
            }
            let parts = PipelineParts {
                module: &module,
                layout: &layout,
                vertex: "vs_whole",
                buffers: &[],
                fragment: Some(entry),
                targets: &[target(format, None, true)],
                depth: None,
                constants: &constants,
                whole: false,
            };
            pipeline(&gpu, "final", parts)
        });
        true
    }

    /// Whether the grade's pipeline fitted to the picture's `paths` (gpu::picture `OutputPaths::of_grade`) is made, HDR's
    /// (`hdr`: it writes the left light too) or today's; as `fit_final`.
    fn fit_grade(&mut self, hdr: bool, paths: OutputPaths) -> bool {
        let key = (hdr, paths);
        if !self.fitted_grades.asked(&key) && (self.refused(&key) || !self.ask_grade(hdr, paths)) {
            return false;
        }
        let aside = self.looks_aside;
        let made = self.fitted_grades.get(&key, aside).is_some();
        self.fitting |= self.fitted_grades.making(&key);
        made
    }

    /// The asking half of `fit_grade`: false without HDR's drawing for HDR's.
    fn ask_grade(&mut self, hdr: bool, paths: OutputPaths) -> bool {
        let key = (hdr, paths);
        if self.up.keeping {
            self.fitted_grades.keep(key);
        }
        if self.fitted_grades.asked(&key) {
            return true;
        }
        let module = match (&self.hdr_gpu, hdr) {
            (Some(h), true) => h.module.clone(),
            (None, true) => return false,
            (_, false) => self.output_module.clone(),
        };
        let (gpu, layout) = (self.gpu.clone(), self.grade_pipeline_layout.clone());
        self.fitted_grades.ask(key, move || {
            let constants = paths.constants(true, false);
            let targets = if hdr { vec![target(SCENE_FORMAT, None, true), target(hdr::LEFT, None, false)] } else { vec![target(SCENE_FORMAT, None, true)] };
            let parts = PipelineParts {
                module: &module,
                layout: &layout,
                vertex: "vs_whole",
                buffers: &[],
                fragment: Some("fs_grade"),
                targets: &targets,
                depth: None,
                constants: &constants,
                whole: false,
            };
            pipeline(&gpu, "grade", parts)
        });
        true
    }

    /// Whether the grade and the final pass as one (`shown_pass`), fitted to the picture's `paths` (gpu::picture
    /// `OutputPaths`, the two passes' and HDR's steps), are made, for the output's `format`, HDR's (`hdr`) or today's; as
    /// `fit_final`. There is no general one: until it is made the two passes draw the same picture.
    fn fit_shown(&mut self, format: wgpu::TextureFormat, hdr: bool, paths: OutputPaths) -> bool {
        let key = (format, hdr, paths);
        if !self.fitted_shown.asked(&key) && (self.refused(&key) || !self.ask_shown(format, hdr, paths)) {
            return false;
        }
        let aside = self.looks_aside;
        let made = self.fitted_shown.get(&key, aside).is_some();
        self.fitting |= self.fitted_shown.making(&key);
        made
    }

    /// The asking half of `fit_shown`: false without HDR's drawing for HDR's.
    fn ask_shown(&mut self, format: wgpu::TextureFormat, hdr: bool, paths: OutputPaths) -> bool {
        let key = (format, hdr, paths);
        if self.up.keeping {
            self.fitted_shown.keep(key);
        }
        if self.fitted_shown.asked(&key) {
            return true;
        }
        let (module, layout, entry) = match (&self.hdr_gpu, hdr) {
            (Some(h), true) => (h.module.clone(), h.final_layout.clone(), "fs_shown_hdr"),
            (None, true) => return false,
            (_, false) => (self.output_module.clone(), self.grade_pipeline_layout.clone(), "fs_shown"),
        };
        let gpu = self.gpu.clone();
        let in_light = format.is_srgb() || matches!(format, wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float);
        self.fitted_shown.ask(key, move || {
            let mut constants = paths.constants_shown(hdr);
            if !in_light {
                constants.push(("IN_LIGHT", 0.0));
            }
            let parts = PipelineParts {
                module: &module,
                layout: &layout,
                vertex: "vs_whole",
                buffers: &[],
                fragment: Some(entry),
                targets: &[target(format, None, true), target(SCENE_FORMAT, None, true)],
                depth: None,
                constants: &constants,
                whole: false,
            };
            pipeline(&gpu, "shown", parts)
        });
        true
    }

    /// Up front (`fit_mode` 1 or 2): every pipeline set a picture of the settings `s` can be drawn by, asked at once
    /// (made on the up-front threads, `up_front_pool`) the first time a picture of these settings is drawn: at the
    /// start, behind the first screens, and again only when a Graphics setting changes (there, in the menu). The first
    /// picture of play waits for all of them (`wait_up_front`); after it nothing is made. Fitted to the settings alone
    /// (1): the picture's own (the fog, the point light, HDR's two plane values and steps, the grey, Black Level's two
    /// levels, the lamp, the marks picture read or not) are left to each program's tests, so the sets are the planes
    /// drawn or not. Every saving kept (2): every value of the picture's own each set can take, by the rules that make
    /// the keys (no list of places).
    fn prepare(&mut self, s: Prepared) {
        if self.up.prepared.as_ref() == Some(&s) {
            return;
        }
        self.up.prepared = Some(s.clone());
        self.up.asked_for.push(format!("{s:?}"));
        if !self.up.own.contains(&s) {
            self.up.own.push(s.clone());
        }
        self.up.ready = false;
        self.up.held = true;
        // (Each set's pipelines counted as it is asked: the share made weighs them.)
        make_counted(&self.gpu);
        let started = std::time::Instant::now();
        let asked_before = self.asked_sets();
        // The window's note over the finished picture (`set_overlay`): its program for this output, shown in play.
        self.overlay.make(&self.gpu, s.format);
        self.overlay.make_beside(&self.gpu, s.format, SCENE_FORMAT);
        let keys = self.set_keys(&s);
        // (While other settings' sets are being made, to be let go once made (`mark_asked`): these settings' own are
        // kept, each by its name, whoever asked it first: the sets behind for a neighbouring settings', or this
        // picture's own drawing before it came here, as the look's general set, `draw_as`. Kept only where newly
        // asked here, such a set was let go with the others and the picture drawn without its look until it was
        // back from the store.)
        self.up.keeping = true;
        self.ask_keys(&keys);
        let own_sets = self.asked_sets() - asked_before;
        // The same settings on the window's other sizes (`elsewhere`): the pictures' own from here, kept made, so the
        // switch between the window and the full screen finds nothing to make.
        let elsewhere = self.elsewhere(&s);
        for p in &elsewhere {
            let keys = self.set_keys(p);
            self.ask_keys(&keys);
            self.up.asked_for.push(format!("{p:?}"));
            self.up.own.push(p.clone());
        }
        if !elsewhere.is_empty() {
            eprintln!(
                "[up-front] the settings in force on the window's other size: {} more settings kept made ({} new sets): {elsewhere:?}",
                elsewhere.len(),
                self.asked_sets() - asked_before - own_sets
            );
        }
        self.up.keeping = false;
        eprintln!(
            "[up-front] {} sets asked for {s:?} in {} ms ({}), at={:.3}",
            own_sets,
            started.elapsed().as_millis(),
            if fit_mode() == 2 { "every saving" } else { "fitted to the settings" },
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
        );
    }

    /// The window's other sizes in pixels (the full screen's from a window, the window's from full screen): a
    /// Resolution level's picture is laid on an output taller than it and native on one no taller, so the switch
    /// between the two in play can meet settings no picture has asked yet. From here on, whenever a picture's own
    /// settings are first asked (`prepare`), the same settings as they read on these sizes are asked with them and kept
    /// made (`elsewhere`).
    pub fn set_other_sizes(&mut self, sizes: &[[u32; 2]]) {
        self.up.other_outs = sizes.to_vec();
    }

    /// The settings in force (the renderer's own: the picture, Black Level, HDR, the looks) as a picture of them reads
    /// on the window's other sizes (`set_other_sizes`, by `prepared_of`'s rules), those not asked yet: in the form of
    /// the picture's own settings `s`, just asked (with HDR's planes exactly where it has them, and its game light:
    /// asked with HDR's off ones alone, as the first pictures of a start are while the screen gives no room yet, the
    /// switch under HDR found none of its own made). Every saving kept (`fit_mode` 2) alone.
    fn elsewhere(&self, s: &Prepared) -> Vec<Prepared> {
        let mut all: Vec<Prepared> = Vec::new();
        if fit_mode() != 2 || self.up.other_outs.is_empty() {
            return all;
        }
        let in_force = Settings { label: "in force".into(), picture: self.picture, black_level: self.black_level, hdr: self.hdr.clone(), looks: self.looks.clone() };
        for &other in &self.up.other_outs {
            for p in self.prepared_of(&in_force, other, s.format) {
                if (p.lit, p.hdr_on, p.game_light) == (s.lit, s.hdr_on, s.game_light) && p != *s && !self.up.own.contains(&p) && !all.contains(&p) {
                    all.push(p);
                }
            }
        }
        all
    }

    /// Up front: the pipeline sets a picture of the settings `s` can be drawn by (`prepare`), by kind, in the order
    /// they are asked.
    fn set_keys(&self, s: &Prepared) -> SetKeys {
        let whole = fit_mode() == 2;
        let mut keys = SetKeys { looks: Vec::new(), scene: Vec::new(), area_marks: Vec::new(), ordered: Vec::new(), outputs: Vec::new(), format: s.format, hdr_on: s.hdr_on };
        // The looks' general sets, with HDR's planes and without (a picture under HDR drawn without them).
        for &(flags, _) in &s.looks {
            if flags != 0 {
                keys.looks.push((flags, s.lit));
                if s.lit {
                    keys.looks.push((flags, false));
                }
            }
        }
        let planes: Vec<bool> = if s.hdr_on { vec![false, true] } else { vec![false] };
        // The scene's and the looks' sets.
        let scenes: Vec<(bool, Paths, bool)> = if whole { s.paths.frame_variants(s.lit, s.game_light) } else { planes.iter().map(|&p| (p, s.paths, false)).collect() };
        let markings: &[bool] = if whole { &[false, true] } else { &[false] };
        for &(flags, look_ways) in &s.looks {
            for &(lit, paths, point) in &scenes {
                let ways = if whole { look_ways.variants(point) } else { vec![Ways::ALL] };
                for &marking in markings {
                    for &w in &ways {
                        keys.scene.push((paths, lit, marking, flags, w));
                    }
                }
            }
        }
        // The light layers' marks: in their own pass (the effects' area drawn again) or beside the scene (the effects'
        // dots, with the stencil), with HDR's planes or without.
        let besides: Vec<Option<bool>> = match (s.area, s.dots && s.stencil, s.dots) {
            (true, _, _) => vec![None],
            (false, true, _) => planes.iter().map(|&p| Some(p)).collect(),
            (false, false, true) => vec![None],
            _ => Vec::new(),
        };
        let marks: Vec<Paths> = if whole { s.paths.marks_variants() } else { vec![s.paths] };
        for &beside in &besides {
            for &paths in &marks {
                keys.area_marks.push((paths, beside));
            }
        }
        // The lights in Version 1's order: the order's own, the scene's with the planes and without (the looks' made
        // before play), and the marks'.
        keys.ordered.push(Ordered::Order);
        for &(flags, _) in &s.looks {
            for &lit in &planes {
                if !keys.ordered.contains(&Ordered::Scene { lit, looks: flags }) {
                    keys.ordered.push(Ordered::Scene { lit, looks: flags });
                }
            }
        }
        if s.area || s.dots {
            keys.ordered.push(Ordered::Marks(None));
        }
        if s.dots && s.stencil {
            keys.ordered.extend(planes.iter().map(|&p| Ordered::Marks(Some(p))));
        }
        // The grade's and the final pass's, and the two as one (and its plain regions').
        keys.outputs = if whole { s.output.content_variants(s.hdr_on, s.jitter_2d, s.game_light) } else { vec![s.output] };
        keys
    }

    /// The sets `keys` asked (made on the up-front threads), those asked before left as they are.
    fn ask_keys(&mut self, keys: &SetKeys) {
        for &(flags, lit) in &keys.looks {
            self.make_looks(flags, lit);
        }
        for &(paths, lit, marking, flags, w) in &keys.scene {
            self.ask_fit(paths, lit, marking, flags, w);
        }
        for &(paths, beside) in &keys.area_marks {
            self.ask_area_marks(paths, beside);
        }
        for &key in &keys.ordered {
            self.ask_ordered(key);
        }
        let (format, hdr_on) = (keys.format, keys.hdr_on);
        for &o in &keys.outputs {
            self.ask_final(format, hdr_on, o.final_of(hdr_on));
            self.ask_grade(hdr_on, o.of_grade());
            self.ask_shown(format, hdr_on, o);
            self.ask_shown(format, hdr_on, o.without_layers());
        }
    }

    /// Up front: every look a place can have by the settings (the general look and each place's own), as `prepare`
    /// asks for them: its flags and its ways' settings' part; (0, `Ways::ALL`) where no look is on.
    fn up_front_looks(&self) -> Vec<(u8, Ways)> {
        up_front_looks_of(&self.looks)
    }

    /// Up front: what `draw_as` hands `prepare` for a picture drawn with the settings `s` into an output of `out`
    /// pixels and `format`, by its rules (the jitter's, Steady 3D's, the look's and Black Level's numbers the paths are
    /// read from): for play's screen and the menus' (the game's 224 lines and 448), each also with Clear Maps' finer
    /// pictures where the picture is laid below the screen's pixels, and with HDR for each game light its places' looks
    /// give. Every saving kept (`fit_mode` 2) alone.
    fn prepared_of(&self, s: &Settings, out: [u32; 2], format: wgpu::TextureFormat) -> Vec<Prepared> {
        use crate::picture::{GAME_COLUMNS, GAME_LINES};
        let picture = &s.picture;
        let out = out.map(|v| v.max(1));
        let lit = s.hdr.as_ref().is_some_and(|h| h.headroom > 1.0) && self.gpu.hdr_planes;
        let mut game_lights = Vec::new();
        match s.hdr.as_ref().filter(|_| lit) {
            Some(on) => {
                for light in std::iter::once(on.look.general.game_light).chain(on.look.places.iter().map(|(place, _)| on.look.at(place).game_light)) {
                    if !game_lights.contains(&light) {
                        game_lights.push(light);
                    }
                }
            }
            None => game_lights.push(false),
        }
        let looks = up_front_looks_of(&s.looks);
        let black_bytes = s.black_level.numbers(black_level::Shown::default(), self.brightness_level, s.hdr.is_some());
        let mut all: Vec<Prepared> = Vec::new();
        for screen in [[GAME_COLUMNS, GAME_LINES], [GAME_COLUMNS, 2 * GAME_LINES]] {
            let (out_area, placing) = crate::picture::placed(picture, out, self.side_bars, screen);
            let square = if placing.laid.is_some() { crate::picture::square_screen(screen) } else { screen };
            let steady = crate::picture::steady_numbers(picture, &placing, square);
            let game_drawn = placing.drawn;
            let placings = if picture.clear_maps && placing.laid.is_some() { vec![placing, placing.finer()] } else { vec![placing] };
            for placing in placings {
                let size = placing.drawn;
                let area = if placing.laid.is_some() {
                    Area { x: 0.0, y: 0.0, width: size[0] as f32, height: size[1] as f32 }
                } else if size == out {
                    out_area
                } else {
                    camera::fitted(size[0], size[1])
                };
                // (The game's screen in it, as `draw_frames_checked` finds it: with Widescreen below native its middle.)
                let shown = if placing.laid.is_some() { crate::picture::laid_screen(area, size, game_drawn, square) } else { area };
                let jitter = crate::picture::jitter_numbers(picture, shown, square);
                let jitter_2d = crate::picture::jitter_numbers(picture, shown, screen);
                let look_bytes = crate::picture::look_bytes(&placing, picture.scale, area, jitter_2d, jitter, picture.smooth_2d, None, crate::picture::area_write(picture));
                for &game_light in &game_lights {
                    let p = Prepared {
                        paths: Paths::of(&jitter, &steady, false, false).settings_part(),
                        output: OutputPaths::of(&look_bytes, &black_bytes).settings_only(),
                        lit,
                        hdr_on: lit,
                        looks: looks.clone(),
                        format,
                        area: crate::picture::area_numbers(picture, jitter).is_some(),
                        dots: crate::picture::effects_dots(picture),
                        stencil: self.depth_format == DEPTH_FORMAT,
                        jitter_2d: jitter_2d[0] > 0.0,
                        game_light,
                    };
                    if !all.contains(&p) {
                        all.push(p);
                    }
                }
            }
        }
        all
    }

    /// Up front, besides the settings in force (the owner, Dec 2: "why don't you prepare all of the settings at once? ...
    /// So the switch afterward will be just instant"): the sets of every settings in `every` asked now, with the
    /// pictures' own, into an output of `out` pixels and `format`, those whose settings `known` names left out (made
    /// before: in the Mac's store). The first picture of play waits for them all, as for its own (nothing is made in
    /// play). Kept made (`keep`: a switch to them draws its next picture by them), or let go once all are made, so play
    /// holds no more than its own: the Mac's store keeps them, and a switch reads them back from it. Once only; every
    /// saving kept (`fit_mode` 2) alone. How many settings were asked.
    pub fn prepare_also(&mut self, every: &[Settings], out: [u32; 2], format: wgpu::TextureFormat, keep: bool, known: impl Fn(&str) -> bool) -> usize {
        if fit_mode() != 2 || self.up.also.is_some() {
            return 0;
        }
        let started = std::time::Instant::now();
        // (The settings in force, `every`'s first, read by these rules as the pictures drawn so far asked: a check of the
        // rules against `draw_as`'s.)
        let in_force = every.first().map(|s| self.prepared_of(s, out, format)).unwrap_or_default();
        let as_drawn = in_force.iter().filter(|p| self.up.own.contains(p)).count();
        let mut list: Vec<Prepared> = Vec::new();
        let mut labels: Vec<Vec<String>> = Vec::new();
        for s in every {
            for p in self.prepared_of(s, out, format) {
                if self.up.own.contains(&p) || known(&format!("{p:?}")) {
                    continue;
                }
                match list.iter().position(|q| *q == p) {
                    Some(at) => labels[at].push(s.label.clone()),
                    None => {
                        list.push(p);
                        labels.push(vec![s.label.clone()]);
                    }
                }
            }
        }
        // (HDR's sets need its drawing: made aside when the settings in force have none, and asked once it is in.)
        if list.iter().any(|p| p.hdr_on) && self.hdr_gpu.is_none() {
            let aside = std::mem::replace(&mut self.looks_aside, true);
            self.hdr_made_for_also = !self.hdr_made();
            self.looks_aside = aside;
        }
        if !keep {
            self.mark_asked();
        }
        make_counted(&self.gpu);
        let asked_before = self.asked_sets();
        for (p, given) in list.iter().zip(&labels) {
            let before = (self.asked_sets(), self.programs().1);
            let keys = self.set_keys(p);
            self.ask_keys(&keys);
            self.up.asked_for.push(format!("{p:?}"));
            eprintln!(
                "[up-front] every setting: {} new sets ({} programs) for {} ({p:?})",
                self.asked_sets() - before.0,
                self.programs().1 - before.1,
                given.join(", ")
            );
        }
        let sets = self.asked_sets() - asked_before;
        self.up.ready = false;
        self.up.held = true;
        self.up.also = Some(AlsoAsked { keep, done: false, settings: list.len(), sets, since: started });
        self.up.also_settings = list;
        eprintln!(
            "[up-front] every setting: the settings in force {as_drawn} of {} as drawn; {} settings of {} asked besides ({} sets{}) in {} ms",
            in_force.len(),
            self.up.also_settings.len(),
            every.len(),
            sets,
            if keep { ", kept made" } else { ", let go once made: kept in the Mac's store" },
            started.elapsed().as_millis()
        );
        self.up.also_settings.len()
    }

    /// Whether the pictures drawn so far asked the sets of their settings (`prepare`): every setting's are asked after
    /// those (`prepare_also`).
    pub fn prepared_yet(&self) -> bool {
        self.up.prepared.is_some()
    }

    /// Behind the title and the Options (the owner, Dec 2: "load the most important things and then let it in the
    /// background load the rest"): the settings in `every` (one switch from those in force, the likeliest next first)
    /// whose sets were not asked this run and not made before (`known`), to be made on the up-front threads a batch of
    /// sets at a time (as many as the threads), only while the game is on its title's menu or in the Options
    /// (`set_quiet`) and no set of the pictures' own is being made; each batch let go once made (the Mac's store keeps
    /// its programs, a switch reads them back), each settings named for the window's record once all its sets are made
    /// (`made_besides`). They take the place of those waiting before. Nothing is made in play: leaving for play asks
    /// no more, and play waits for the batch being made (`ready_for`). Every saving kept (`fit_mode` 2) alone. How
    /// many settings wait.
    pub fn prepare_behind(&mut self, every: &[Settings], out: [u32; 2], format: wgpu::TextureFormat, known: impl Fn(&str) -> bool) -> usize {
        if fit_mode() != 2 {
            return 0;
        }
        let started = std::time::Instant::now();
        let waited = self.up.behind.settings.len();
        self.up.behind.settings.clear();
        self.up.behind.seen.clear();
        self.behind_add(every, out, format, known, false);
        let settings = &self.up.behind.settings;
        if !settings.is_empty() || waited > 0 {
            eprintln!(
                "[up-front] behind: {} settings of {} to make behind the title and the Options ({} sets; {waited} waited before), read in {} ms",
                settings.len(),
                every.len(),
                settings.iter().map(|s| s.sets.len()).sum::<usize>(),
                started.elapsed().as_millis()
            );
        }
        self.up.behind.settings.len()
    }

    /// More settings to make behind the title and the Options, after those waiting (`prepare_behind`, by its rules):
    /// every other mix of settings the menus reach, handed over nearest to the settings in force first as the window
    /// reads them (the owner, Dec 2: every Graphics setting switches with no wait, in any order). How many were new.
    /// From carried programs only (`further_behind`): none where those are not used, or once a batch of these had to
    /// make a stage the old way.
    pub fn prepare_behind_more(&mut self, more: &[Settings], out: [u32; 2], format: wgpu::TextureFormat, known: impl Fn(&str) -> bool) -> usize {
        if fit_mode() != 2 || !self.further_behind() {
            return 0;
        }
        let before = self.up.behind.settings.len();
        self.behind_add(more, out, format, known, true);
        self.up.behind.settings.len() - before
    }

    /// Whether the mixes further than one switch away may be handed over now (`prepare_behind_more`). They are made
    /// behind the title and the Options from carried programs only (the owner's choice, Dec 3: where the carried
    /// programs are not used, the game prepares the settings in force and every one-step change, "nothing more"): not
    /// before a stage has come from the programs file; and never this run where no file is read, where none of the
    /// stages of the pictures' own settings came from it, or once a batch of further mixes had to make a stage the old
    /// way (`NoFurther`, said once in the log; those waiting are let go).
    pub fn further_behind(&mut self) -> bool {
        match further_now(self.up.behind.no_further.is_some(), crate::programs::reading(), self.up.behind.none_loaded, crate::programs::counts()[0]) {
            Ok(go) => go,
            Err(why) => {
                self.end_further(why);
                false
            }
        }
    }

    /// The further mixes ended for the run (`Behind::end_further`), said once.
    fn end_further(&mut self, why: NoFurther) {
        if let Some(let_go) = self.up.behind.end_further(why) {
            eprintln!(
                "[up-front] behind: {why}: the mixes further than one switch away are not made behind the title and the Options this run ({let_go} waiting let go); the settings in force and those one switch away as before"
            );
        }
    }

    /// The settings in `every` put after those waiting behind the title and the Options (`prepare_behind`): those whose
    /// sets were not asked this run, not made before (`known`) and not waiting already.
    fn behind_add(&mut self, every: &[Settings], out: [u32; 2], format: wgpu::TextureFormat, known: impl Fn(&str) -> bool, further: bool) {
        for s in every {
            for p in self.prepared_of(s, out, format) {
                let name = format!("{p:?}");
                if self.up.own.contains(&p) || self.up.asked_for.contains(&name) || self.up.behind.asked.contains(&name) || known(&name) || self.up.behind.settings.iter().any(|q| q.name == name) {
                    continue;
                }
                // (A set two settings share is asked for the first of them.)
                let mut sets: Vec<SetKeys> = self.set_keys(&p).singles();
                sets.retain(|k| self.up.behind.seen.insert(format!("{k:?}")));
                sets.reverse();
                self.up.behind.settings.push_back(BehindSettings { name, hdr_on: p.hdr_on, sets, further });
            }
        }
    }

    /// The sets of programs a picture drawn with the settings `s` into an output of `out` pixels and `format` asks up
    /// front (`prepared_of`), each by a number of its own (the same while the app runs): two settings with the same
    /// numbers ask no program more than one of them. Every saving kept (`fit_mode` 2) alone: none otherwise.
    pub fn sets_of(&self, s: &Settings, out: [u32; 2], format: wgpu::TextureFormat) -> Vec<u64> {
        use std::hash::{Hash, Hasher};
        if fit_mode() != 2 {
            return Vec::new();
        }
        self.prepared_of(s, out, format)
            .iter()
            .map(|p| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                p.hash(&mut h);
                h.finish()
            })
            .collect()
    }

    /// How many settings wait to be made behind the title and the Options (`prepare_behind`).
    pub fn waiting_behind(&self) -> usize {
        self.up.behind.settings.len()
    }

    /// Whether the game is on its title's menu or in the Options and not on its way to play (the window's say, each
    /// picture and before play's scene is offered): the sets behind are asked only then (`prepare_behind`).
    pub fn set_quiet(&mut self, quiet: bool) {
        self.up.quiet = quiet;
    }

    /// Sets the pictures' own settings asked, or a first start's, are being made (as last looked, `preparing`): play
    /// waits for them, and the game says so.
    pub fn held(&self) -> bool {
        self.up.held
    }

    /// Any set is being made (as last looked, `preparing`), or HDR's drawing is, made aside for the pictures' own HDR
    /// (switched on in a game started without it: its sets are asked the picture it arrives): play's scene would wait.
    pub fn making(&self) -> bool {
        self.up.making > 0 || (self.hdr.is_some() && self.hdr_gpu.is_none() && self.hdr_making.is_some())
    }

    /// The settings whose sets were all made behind the title and the Options since last asked (`prepare_behind`), as
    /// `preparing` names them: for the window's record of what this Mac made.
    pub fn made_besides(&mut self) -> Vec<String> {
        std::mem::take(&mut self.up.made_besides)
    }

    /// Every set asked so far marked (`Fitted::mark`), the looks' general ones too.
    fn mark_asked(&mut self) {
        self.fitted_scene.mark();
        self.fitted_looks.mark();
        self.fitted_area_marks.mark();
        self.ordered.mark();
        self.fitted_finals.mark();
        self.fitted_grades.mark();
        self.fitted_shown.mark();
        self.looks_marked = self.looks_gpu.as_ref().map(|g| g.sets.keys().chain(g.making.keys()).copied().collect());
    }

    /// Every set made since `mark_asked` let go (the Mac's store keeps their programs) but those the pictures' own
    /// settings named meanwhile (`prepare`): how many. HDR's drawing made for them alone goes too (`hdr_too`; not
    /// while more of its sets wait behind).
    fn drop_unmarked(&mut self, hdr_too: bool) -> usize {
        let mut n = self.fitted_scene.drop_unmarked()
            + self.fitted_looks.drop_unmarked()
            + self.fitted_area_marks.drop_unmarked()
            + self.ordered.drop_unmarked()
            + self.fitted_finals.drop_unmarked()
            + self.fitted_grades.drop_unmarked()
            + self.fitted_shown.drop_unmarked();
        if let (Some(marked), Some(g)) = (self.looks_marked.take(), &mut self.looks_gpu) {
            let before = g.sets.len();
            g.sets.retain(|key, _| marked.contains(key));
            g.weights.retain(|key, _| marked.contains(key) || g.making.contains_key(key));
            self.up.looks_changes += 1;
            n += before - g.sets.len();
        }
        // (HDR's drawing made for them alone goes too: the settings in force draw without HDR.)
        if hdr_too && self.hdr.is_none() && self.hdr_made_for_also {
            self.hdr_gpu = None;
            self.hdr_made_for_also = false;
        }
        n
    }

    /// How many fitted sets were asked for so far.
    fn asked_sets(&self) -> usize {
        self.fitted_scene.count() + self.fitted_looks.count() + self.fitted_area_marks.count() + self.ordered.count() + self.fitted_finals.count() + self.fitted_grades.count() + self.fitted_shown.count()
    }

    /// Up front: every set asked (`prepare`) waited for, the looks' general ones too: the first picture of play (and
    /// the first after a Graphics setting changed) is drawn by them; from here on nothing is made.
    /// Whether the picture of `frame` can be drawn now with nothing made for it: a scene seen through the camera (play)
    /// once every set prepared is made, anything else at once. Never waits: the window's game holds the scene until
    /// then (platform `Draw::ready_for`), on its own last picture, so no picture waits for a program either.
    pub fn ready_for(&mut self, frame: &Frame) -> bool {
        self.up.gated = true;
        self.up.first_step.get_or_insert_with(std::time::Instant::now);
        if fit_mode() == 0 || self.up.ready || self.up.prepared.is_none() {
            return true;
        }
        if camera::world_to_view(&frame.camera).is_none() || camera::lens(&frame.camera, 1.0, 1.0).is_none() {
            return true;
        }
        if self.up_front_making() > 0 {
            self.up.held_since.get_or_insert_with(std::time::Instant::now);
            return false;
        }
        if let (Some(first), Some(held)) = (self.up.first_step, self.up.held_since.take()) {
            eprintln!("[up-front] the game held play's scene {:.3} s, let go {:.3} s after the game's first step", held.elapsed().as_secs_f64(), first.elapsed().as_secs_f64());
        }
        self.wait_up_front();
        true
    }

    /// The sets made up front by now taken in, never waiting: how many are still being made (the looks' general ones
    /// too).
    fn up_front_making(&mut self) -> usize {
        let mut making = self.fitted_scene.poll_all() + self.fitted_looks.poll_all() + self.fitted_area_marks.poll_all() + self.ordered.poll_all() + self.fitted_finals.poll_all() + self.fitted_grades.poll_all() + self.fitted_shown.poll_all();
        if let Some(g) = &mut self.looks_gpu {
            let (pending, sets) = (&mut g.making, &mut g.sets);
            let before = pending.len();
            pending.retain(|key, (made, _)| match made.try_recv() {
                Ok(set) => {
                    sets.insert(*key, set);
                    false
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
            });
            if pending.len() != before {
                self.up.looks_changes += 1;
            }
            making += pending.len();
        }
        self.up.making = self.also_making(making, false);
        self.up.making
    }

    /// With `making` of all sets still being made: a first start's every setting (`every_making`), then the sets
    /// behind the title and the Options (`behind_making`). How many are being made.
    fn also_making(&mut self, making: usize, wait: bool) -> usize {
        let making = self.every_making(making, wait);
        self.behind_making(making, wait)
    }

    /// Every setting's sets asked besides (`prepare_also`), with `making` of all sets still being made: HDR's drawing
    /// made aside for them taken in (waited for: `wait`) and their HDR sets asked then; once every set is made, those
    /// let go unless kept, and the settings in force asked again for any of theirs among them. How many are being made.
    fn every_making(&mut self, making: usize, wait: bool) -> usize {
        if self.up.also.as_ref().is_none_or(|a| a.done) {
            return making;
        }
        if self.hdr_made_for_also && self.hdr_gpu.is_none() {
            let got = match &self.hdr_making {
                Some(made) if wait => made.recv().map_err(|_| std::sync::mpsc::TryRecvError::Disconnected),
                Some(made) => made.try_recv(),
                None => Err(std::sync::mpsc::TryRecvError::Disconnected),
            };
            match got {
                Ok(h) => {
                    self.hdr_gpu = Some(h);
                    self.hdr_making = None;
                    let list = self.up.also_settings.clone();
                    for p in &list {
                        let keys = self.set_keys(p);
                        self.ask_keys(&keys);
                    }
                    return making + 1;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return making + 1,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    eprintln!("[up-front] every setting: HDR's drawing not made, its sets left out");
                    self.hdr_making = None;
                    self.hdr_made_for_also = false;
                }
            }
        }
        if making > 0 {
            return making;
        }
        let Some(also) = &mut self.up.also else { return 0 };
        also.done = true;
        let (keep, settings, sets, since) = (also.keep, also.settings, also.sets, also.since);
        eprintln!("[up-front] every setting made: {settings} settings, {sets} sets besides, {:.2} s after they were asked; {} programs in all", since.elapsed().as_secs_f64(), self.programs().1);
        if keep {
            return 0;
        }
        let n = self.drop_unmarked(true);
        eprintln!("[up-front] every setting: {n} sets let go (the Mac's store keeps their programs)");
        0
    }

    /// The sets behind the title and the Options (`prepare_behind`), with `making` of all sets still being made. Once
    /// none is: nothing holds play (`held`); the batch that was being made is let go (the Mac's store keeps its
    /// programs; the pictures' own settings' sets among it kept, `prepare`), its settings named for the record; then,
    /// while the game is on its title's menu or in the Options (`set_quiet`; never when play's first
    /// picture waits: `wait`), the next batch asked: as many sets as the up-front threads, HDR's drawing made aside
    /// first when the settings in force draw without it. A batch is of one kind (`Behind::next`): the settings one
    /// switch away, made as ever; or mixes further away, from carried programs only (`NoFurther`): none asked where no
    /// stage of the pictures' own settings came from the programs file, and the stages a batch of them makes the old
    /// way counted (`watched`), which ends them for the run at the batch's end. How many are being made.
    fn behind_making(&mut self, making: usize, wait: bool) -> usize {
        if making > 0 {
            return making;
        }
        self.up.held = false;
        // (Every set asked so far is made. Once the pictures' own settings asked theirs: whether no stage of all those
        // came from the programs file though it was asked, for the further mixes: `further_behind`.)
        if self.up.behind.none_loaded.is_none() && self.up.prepared.is_some() {
            let [loaded, not_held, not_loaded] = crate::programs::counts();
            self.up.behind.none_loaded = Some(loaded == 0 && not_held + not_loaded > 0);
        }
        if self.up.behind.batch {
            self.up.behind.batch = false;
            // (A batch of further mixes that had to make a stage the old way: no more of them this run.)
            let old_way = self.up.behind.old_way.swap(0, std::sync::atomic::Ordering::Relaxed);
            if old_way > 0 {
                self.end_further(NoFurther::OldWay(old_way));
            }
            let made = std::mem::take(&mut self.up.behind.asked);
            let hdr_next = self.up.behind.settings.iter().any(|s| s.hdr_on);
            let n = self.drop_unmarked(!hdr_next);
            if !made.is_empty() {
                eprintln!(
                    "[up-front] behind: {} settings made, {} still to make; {n} sets let go (the Mac's store keeps their programs)",
                    made.len(),
                    self.up.behind.settings.len()
                );
            }
            self.up.made_besides.extend(made);
        }
        if wait || !self.up.quiet || self.up.behind.settings.is_empty() {
            return 0;
        }
        let further = self.up.behind.settings.front().is_some_and(|s| s.further);
        if further && self.up.behind.none_loaded == Some(true) {
            self.end_further(NoFurther::NoneLoaded);
            return 0;
        }
        if self.up.behind.settings.iter().any(|s| s.hdr_on) && self.hdr_gpu.is_none() {
            let aside = std::mem::replace(&mut self.looks_aside, true);
            let made = self.hdr_made();
            self.looks_aside = aside;
            if !made {
                self.hdr_made_for_also = true;
                return 1;
            }
        }
        self.mark_asked();
        self.up.behind.batch = true;
        self.up.ready = false;
        self.up.behind.old_way.store(0, std::sync::atomic::Ordering::Relaxed);
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = further.then(|| self.up.behind.old_way.clone()));
        let looks_asked = |r: &Renderer| r.looks_gpu.as_ref().map_or(0, |g| g.sets.len() + g.making.len());
        let mut asked = 0;
        while asked < up_front_threads() {
            let Some(keys) = self.up.behind.next(further) else { break };
            let before = self.asked_sets() + looks_asked(self);
            self.ask_keys(&keys);
            asked += self.asked_sets() + looks_asked(self) - before;
        }
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = None);
        asked
    }

    /// Up front, never waiting: the sets made of those asked so far (the looks' general ones too), and every settings
    /// they were asked for (`prepare`); 0 of 0 before the first picture asks; none when nothing is made up front
    /// (`fit_mode` 0). The share is counted again only when a set was asked, made or let go since it was last counted
    /// (`sets_changes`): right whenever it is read, and in play, where every picture comes here and nothing is asked
    /// or made, no set is walked.
    pub fn preparing(&mut self) -> Option<(u32, u32, &[String])> {
        if fit_mode() == 0 {
            return None;
        }
        self.up_front_making();
        let changes = self.sets_changes();
        if self.up.counted_at != Some(changes) {
            self.up.programs = self.programs();
            self.up.counted_at = Some(changes);
        }
        let (made, asked) = self.up.programs;
        Some((made as u32, asked as u32, &self.up.asked_for))
    }

    /// How many times the sets asked or made changed so far, the looks' general ones too: what `programs` counts
    /// stands while this does.
    fn sets_changes(&self) -> u64 {
        self.fitted_scene.changes
            + self.fitted_looks.changes
            + self.fitted_area_marks.changes
            + self.ordered.changes
            + self.fitted_finals.changes
            + self.fitted_grades.changes
            + self.fitted_shown.changes
            + self.up.looks_changes
    }

    /// The programs of the sets made and of every set asked for, the looks' general ones too.
    fn programs(&self) -> (u64, u64) {
        let (mut made, mut asked) = (0, 0);
        for (m, a) in [
            self.fitted_scene.weighed(),
            self.fitted_looks.weighed(),
            self.fitted_area_marks.weighed(),
            self.ordered.weighed(),
            self.fitted_finals.weighed(),
            self.fitted_grades.weighed(),
            self.fitted_shown.weighed(),
        ] {
            made += m;
            asked += a;
        }
        if let Some(g) = &self.looks_gpu {
            for (key, &w) in &g.weights {
                asked += u64::from(w);
                made += if g.sets.contains_key(key) { u64::from(w) } else { 0 };
            }
        }
        (made, asked)
    }

    fn wait_up_front(&mut self) {
        let started = std::time::Instant::now();
        let mut n = 0;
        loop {
            n += self.fitted_scene.wait_all() + self.fitted_looks.wait_all() + self.fitted_area_marks.wait_all() + self.ordered.wait_all() + self.fitted_finals.wait_all() + self.fitted_grades.wait_all() + self.fitted_shown.wait_all();
            if let Some(g) = &mut self.looks_gpu {
                let keys: Vec<(u8, bool)> = g.making.keys().copied().collect();
                for key in keys {
                    self.up.looks_changes += 1;
                    if let Some((made, _)) = g.making.remove(&key)
                        && let Ok(set) = made.recv()
                    {
                        g.sets.insert(key, set);
                    }
                }
            }
            // (Every setting's asked besides: HDR's drawing for them, and their sets let go once made.)
            if self.also_making(0, true) == 0 {
                break;
            }
        }
        self.up.ready = true;
        self.up.in_play = true;
        eprintln!(
            "[up-front] every program made: {} sets in all, the first picture of play waited {} ms for the last {n}",
            self.asked_sets(),
            started.elapsed().as_millis()
        );
        // (The programs file, crate::programs: how much of the making it answered so far.)
        let [loaded, not_held, not_loaded] = crate::programs::counts();
        if loaded + not_held + not_loaded > 0 {
            eprintln!("[programs] {loaded} stages from the programs file, {not_held} it does not hold, {not_loaded} this Mac did not load (those made as before)");
        }
    }

    /// The picture's resolution, Screen Scale and jitter from here on (`Picture::PLAIN`, the renderer's start: native,
    /// no jitter: the picture exactly as the game draws it, pixel for pixel).
    pub fn set_picture(&mut self, picture: crate::picture::Picture) {
        self.set_anew |= self.picture != picture;
        self.picture = picture;
    }

    /// A finer picture handed in (docs/notes/clear-textures-hook.md; SH Studio's Clear Textures page, never the game):
    /// colour row `layer` of the 3D picture `name` (`pictures3d/...`) is drawn from `finer` from now on, a picture of
    /// one layer with `detail` texels across and down to each of the game's; none: the game's own row again.
    pub fn set_finer_picture(&mut self, name: &str, layer: u32, finer: Option<(&engine::assets::Picture, u32)>) {
        self.resources.set_finer(&self.gpu, name, layer, finer);
        self.set_anew = true;
    }

    /// Whether the finer pictures handed in are drawn (the renderer's start: drawn) or the game's own in their place
    /// (SH Studio's flip between the two).
    pub fn show_finer(&mut self, on: bool) {
        self.set_anew |= self.finer_shown != on;
        self.finer_shown = on;
    }

    /// From here on each picture is the piece `window` of the game's screen alone (x, y, width, height in its own
    /// pixels: 320 x 224 in play), filling the output, drawn at the output's own pixels, with every other rule as the
    /// whole picture's (the 2D, the jitter's dots on the game's pixels, Black Level, HDR); none: the whole picture (the
    /// renderer's start). The Brightness screen's small pictures.
    pub fn set_window(&mut self, window: Option<[f32; 4]>) {
        self.set_anew |= self.window != window;
        self.window = window;
    }

    /// Where the last picture had the game's screen on its output (x, y, width, height in the output's pixels: its 4:3
    /// middle at native, where it was laid below the screen's pixels), and how many of the picture's own pixels a pixel
    /// of the game's screen took (1 at Resolution Original). Zero before the first.
    pub fn screen_on_output(&self) -> ([f32; 4], f32) {
        (self.screen_shown, self.game_pixel)
    }

    /// HDR from here on (gpu::hdr; none, the renderer's start: today's picture exactly, by today's pipelines; a room
    /// above white of 1 or less too).
    pub fn set_hdr(&mut self, on: Option<hdr::HdrOn>) {
        if self.hdr.as_ref().map(|h| &h.look) != on.as_ref().map(|h| &h.look) {
            self.hdr_at.forget();
        }
        self.set_anew |= self.hdr != on;
        self.hdr = on;
    }

    /// HDR's drawing made (`make_hdr`), its planes for a picture of `size` and its final pipeline for `format`.
    fn make_hdr_for(&mut self, size: [u32; 2], format: wgpu::TextureFormat) {
        self.make_hdr();
        let h = self.hdr_gpu.as_mut().expect("made above");
        if h.planes.as_ref().is_none_or(|p| p.size != size) {
            let scene = &self.targets.as_ref().expect("targets made").scene;
            h.planes = Some(hdr::Planes::new(&self.gpu, &h.layout, size, scene, &h.numbers));
            self.cleared.over_lit = false;
            self.cleared.layer = false;
        }
        self.make_hdr_final(format);
    }

    /// HDR's final pipeline for `format`, made the first time (`make_hdr` before).
    fn make_hdr_final(&mut self, format: wgpu::TextureFormat) {
        let h = self.hdr_gpu.as_mut().expect("made before");
        if !h.finals.contains_key(&format) {
            let in_light = format.is_srgb() || matches!(format, wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float);
            let last = pipeline(
                &self.gpu,
                "hdr final",
                PipelineParts {
                    module: &h.module,
                    layout: &h.final_layout,
                    vertex: "vs_whole",
                    buffers: &[],
                    fragment: Some("fs_final_hdr"),
                    targets: &[target(format, None, true)],
                    depth: None,
                    constants: if in_light { &[] } else { &[("IN_LIGHT", 0.0)] },
                    whole: false,
                },
            );
            h.finals.insert(format, last);
        }
    }

    /// What a first picture into `format` makes on the picture's thread, made now (the window makes its renderer on a
    /// thread of its own before its first picture): the final pass's pipeline, the X note's, the counting's stand-in,
    /// with `hdr` (the player's HDR in use) HDR's drawing and its final pipeline, and the drawing of `looks` (the
    /// settings' looks, given here as the picture gives them).
    pub fn make_ahead(&mut self, format: wgpu::TextureFormat, hdr: bool, looks: engine::looks::Looks) {
        self.make_final_pipeline(format);
        self.overlay.make(&self.gpu, format);
        self.overlay.make_beside(&self.gpu, format, SCENE_FORMAT);
        make_counted(&self.gpu);
        if hdr {
            self.make_hdr();
            self.make_hdr_final(format);
        }
        // The looks the settings start with: their drawing, and their general sets begun on their threads (never
        // waited for here).
        self.set_looks(looks);
        let aside = std::mem::replace(&mut self.looks_aside, true);
        for (flags, _) in self.up_front_looks() {
            if flags != 0 {
                self.make_looks(flags, hdr);
            }
        }
        self.looks_aside = aside;
    }

    /// HDR's drawing, made the first time it is needed (here; one being made aside waited for).
    fn make_hdr(&mut self) {
        if self.hdr_gpu.is_some() {
            return;
        }
        if let Some(made) = self.hdr_making.take()
            && let Ok(h) = made.recv()
        {
            self.hdr_gpu = Some(h);
            return;
        }
        let parts = self.hdr_parts();
        self.hdr_gpu = Some(make_hdr_gpu(parts));
    }

    /// Whether HDR's drawing is made: made here the first time, or with the looks made aside (`set_looks_aside`, the
    /// window's) on a thread of its own, the picture drawn without HDR until it is made (the look last drawn: HDR is
    /// turned on from the Brightness screen), so the picture never stops for it.
    fn hdr_made(&mut self) -> bool {
        if self.hdr_gpu.is_some() {
            return true;
        }
        if !self.looks_aside {
            self.make_hdr();
            return true;
        }
        if self.hdr_making.is_none() {
            let parts = self.hdr_parts();
            let (send, made) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new().name("hdr's drawing".into()).spawn(move || {
                let _ = send.send(make_hdr_gpu(parts));
            });
            match spawned {
                Ok(_) => self.hdr_making = Some(made),
                Err(e) => {
                    eprintln!("[hdr] no thread for its drawing ({e}): made here");
                    self.make_hdr();
                    return true;
                }
            }
        }
        match self.hdr_making.as_ref().map(std::sync::mpsc::Receiver::try_recv) {
            Some(Ok(h)) => {
                self.hdr_gpu = Some(h);
                self.hdr_making = None;
                true
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                eprintln!("[hdr] its drawing's thread ended without it: made here");
                self.hdr_making = None;
                self.make_hdr();
                true
            }
            _ => false,
        }
    }

    /// What HDR's drawing is made of (`make_hdr_gpu`), HDR's general scene set too where it was made ahead.
    fn hdr_parts(&mut self) -> HdrParts {
        HdrParts {
            gpu: self.gpu.clone(),
            final_layout: self.final_layout.clone(),
            grade_layout: self.effects_area.grade_layout.clone(),
            scene_parts: self.scene_parts.clone(),
            depth_format: self.depth_format,
            picture_layout: self.resources.picture_layout.clone(),
            under_layout: self.under_layout.clone(),
            grade_pipeline_layout: self.grade_pipeline_layout.clone(),
            lit_general: self.lit_general.take(),
        }
    }

    /// A picture over the finished picture from here on (none, the renderer's start: nothing over it): the window's own
    /// pixels, never graded, never in the game's picture.
    pub fn set_overlay(&mut self, overlay: Option<crate::overlay::Overlay>) {
        self.set_anew |= self.overlay.set(overlay);
    }

    /// The readout over the finished picture from here on (none, the renderer's start: nothing made, written or drawn
    /// for it): the app's small picture of its numbers at the window's own pixels, never graded, never in the game's
    /// picture, laid by a draw at the end of the pass that writes the output (gpu::overlay). A new reading is a new
    /// picture: drawn with the next one.
    pub fn set_readout(&mut self, readout: Option<crate::overlay::Strip>) {
        self.set_anew |= self.overlay.set_readout(readout);
    }

    /// The side bars the window holds beside its picture from here on (none, the renderer's start: none): on the
    /// output of that size the picture is laid as on the window's output without them, in its middle
    /// (`picture::placed`), so the bars never move or resize it; any other output as ever.
    pub fn set_side_bars(&mut self, bars: Option<crate::picture::SideBars>) {
        self.set_anew |= self.side_bars != bars;
        self.side_bars = bars;
    }

    /// Black Level from here on (`BlackLevel::OFF`, the renderer's start: the picture exactly as the game draws it).
    pub fn set_black_level(&mut self, black_level: BlackLevel) {
        self.set_anew |= self.black_level != black_level;
        self.black_level = black_level;
    }

    /// The fire's look from here on (`Flames::OWN_DEPTH`, the renderer's start: the flakes at their own depth and the
    /// game's size, as the game draws them).
    pub fn set_flames(&mut self, flames: Flames) {
        self.set_anew |= self.flames != flames;
        self.flames = flames;
    }

    /// The game's Brightness Level (0-7) of the pictures from here on: Black Level's COLOR is that level's.
    pub fn set_brightness_level(&mut self, level: u8) {
        self.set_anew |= self.brightness_level != level;
        self.brightness_level = level;
    }

    /// This renderer's settings made `other`'s: its Brightness Level, Black Level, picture, HDR, looks and fires (a
    /// second renderer whose pictures are shown in `other`'s: the Brightness screen's small pictures). Whether any
    /// changed.
    pub fn dress_like(&mut self, other: &Renderer) -> bool {
        let changed = self.brightness_level != other.brightness_level
            || self.black_level != other.black_level
            || self.picture != other.picture
            || self.hdr != other.hdr
            || self.looks != other.looks
            || self.flames != other.flames;
        if changed {
            self.set_brightness_level(other.brightness_level);
            self.set_black_level(other.black_level);
            self.set_picture(other.picture);
            self.set_hdr(other.hdr.clone());
            self.set_looks(other.looks.clone());
            self.set_flames(other.flames.clone());
        }
        changed
    }

    /// The last picture was drawn without a look it has, its pipelines still being made aside (`set_looks_aside`).
    pub fn looks_pending(&self) -> bool {
        self.looks_pending
    }

    /// Whether the last picture was drawn whole: every record it names in, its looks' pipelines made, and nothing of the
    /// grounding's store still to come for what it drew (the main picture asks the same before it is left as it is:
    /// `repeats`). A picture that is not is drawn again (the Brightness screen's small ones: app previews.rs).
    pub fn drawn_whole(&self) -> bool {
        self.stats.left_out == 0 && !self.looks_pending && !self.ground_coming()
    }

    /// The last picture laid the grounding's store and something of it is still to come: records came since that
    /// picture, or the store has rooms or still models read and not yet laid.
    fn ground_coming(&self) -> bool {
        self.ground_read.is_some_and(|known| known != self.resources.meshes_known() || self.looks_gpu.as_ref().and_then(|g| g.ground.as_ref()).is_some_and(|g| g.coming()))
    }

    /// The answers to the place the game asks about (`Frame::sight`), for the game's side to read before its steps.
    pub fn sight(&self) -> Sight {
        self.sight.clone()
    }

    /// The draws the last question made of its one pixel (`ask`; 0 when it asked nothing).
    pub fn asked_draws(&self) -> u32 {
        self.asked_draws
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// The card's time for each pass measured from the next frame on (`pass_times`), for a run that reads it (the
    /// headless run's counters). A renderer nobody asks this of times nothing: no timestamps in its passes, no resolve
    /// and no read-back each frame (the window's picture).
    pub fn time_passes(&mut self) {
        if self.timer.is_none() {
            self.timer = Timer::new(&self.gpu);
        }
    }

    /// The card's time for each pass of a recent frame (None before `time_passes`, on a card without timestamps, or
    /// before the first is read back).
    pub fn pass_times(&self) -> Option<PassTimes> {
        self.timer.as_ref()?.last()
    }

    /// The card times passes (`time_passes` was asked, and the card can).
    pub fn times_passes(&self) -> bool {
        self.timer.is_some()
    }

    /// What the last frame drew.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The game's 2D pictures brought up to date on the card (each added picture once).
    pub fn sync_textures(&mut self, textures: &mut engine::draw2d::Textures) {
        self.set_anew |= self.resources.sync_2d(&self.gpu, textures);
    }

    /// A mesh made in memory put on the card under `name` (as if read from its record).
    pub fn add_mesh(&mut self, name: &str, mesh: &engine::assets::Mesh) -> MeshId {
        self.set_anew = true;
        self.resources.add_mesh(&self.gpu, name, mesh)
    }

    /// A picture made in memory put on the card under `name`.
    pub fn add_picture(&mut self, name: &str, picture: &engine::assets::Picture) -> PictureId {
        self.set_anew = true;
        self.resources.add_picture(&self.gpu, name, picture)
    }

    /// A skeleton made in memory kept under `name`.
    pub fn add_skeleton(&mut self, name: &str, skeleton: &engine::assets::Skeleton) -> crate::SkeletonId {
        self.set_anew = true;
        self.resources.add_skeleton(&self.gpu, name, skeleton)
    }

    /// Waits until every record asked for is in and on the card (up to `deadline`): for a loading screen and tests.
    /// True when all are in.
    pub fn wait_for_records(&mut self, deadline: std::time::Duration) -> bool {
        self.set_anew = true;
        let all = self.resources.wait(deadline);
        // (The grounding's too: the rooms' bakes asked for, and the still models' worked; the models last drawn
        // stand still in the picture.)
        match self.looks_gpu.as_mut().and_then(|g| g.ground.as_mut()) {
            Some(ground) => ground.settle(&self.gpu, &self.resources, deadline) && all,
            None => all,
        }
    }

    /// TEST ONLY (the headless run's `--small-between`): everything the grounding's store asked of its threads is in
    /// before the next picture (gpu::ground `Ground::wait_in`), waited for up to `deadline`. Never called by the window.
    pub fn wait_for_ground_in(&mut self, deadline: std::time::Duration) -> bool {
        match self.looks_gpu.as_mut().and_then(|g| g.ground.as_mut()) {
            Some(ground) => ground.wait_in(deadline),
            None => true,
        }
    }

    /// The last two steps blended at `t` (engine::scene::Frames), and the canvas over them, drawn into `output`.
    /// The 3D's area of a picture of `size` (the output `out`, its placing `placing`, the whole drawn picture `whole`)
    /// whose game's screen is `area`: with Widescreen on and a view of the world this step, the picture's whole width at
    /// the screen's height (at native: the window's own width, beside its side bars; below native: the whole drawn
    /// picture, drawn as wide: `picture::placed`); else `area`. A piece of the screen drawn alone (`window`): the
    /// whole picture, as ever (the game's own question, never widened).
    #[allow(clippy::too_many_arguments)]
    fn wide_area(&self, frame: &engine::scene::Frame, window: bool, placing: &engine::picture::Placing, out: [u32; 2], size: [u32; 2], area: camera::Area, whole: camera::Area) -> camera::Area {
        if window {
            return whole;
        }
        if !self.picture.widescreen.on() || camera::world_to_view(&frame.camera).is_none() {
            return area;
        }
        match placing.laid {
            None if size == out => {
                let own = crate::picture::own_width(out, self.side_bars);
                camera::Area { x: ((out[0] - own) / 2) as f32, y: area.y, width: own as f32, height: area.height }
            }
            Some(_) => whole,
            None => area,
        }
    }

    pub fn draw_frames(&mut self, frames: &Frames, t: f32, canvas: Option<&Canvas>, output: &Output<'_>) {
        frames.blend_into(t, &mut self.coming);
        self.draw_coming(canvas, output);
    }

    /// Whether the picture of the last two steps blended at `t` with `canvas` over it, for an output of `out` pixels
    /// in `format`, would be the last one drawn there (`draw_frames`, `draw_coming`) again, bit for bit. Its frame and
    /// its canvas are that picture's own, as are the records on the card, every setting, and the output's size and
    /// format; nothing that picture went without is still to come (pipelines being made, the grounding's store);
    /// and the canvas shows no picture of another scene (the Brightness screen's small ones come in on their
    /// own: previews.rs). A later step's frame is that picture's own when only its clock differs and it is one a
    /// step leaves as it is (`same_at_any_step`). Such a picture is left undrawn, and what the output shows stands. The
    /// records that came are taken in here as a picture takes them in, and the card's answers come back (a step's
    /// question to its picture: `ask`). The frame is kept for `draw_coming`.
    pub fn repeats(&mut self, frames: &Frames, t: f32, canvas: Option<&Canvas>, out: [u32; 2], format: wgpu::TextureFormat) -> bool {
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        self.resources.receive();
        frames.blend_into(t, &mut self.coming);
        let ground = self.ground_coming();
        if self.set_anew
            || self.looks_pending
            || self.fitting
            || ground
            || self.drawn != Some(Drawn { uploads: self.resources.uploads(), out, format })
            || canvas != self.canvas_drawn.as_ref()
            || canvas.is_some_and(|c| !c.views.is_empty())
        {
            return false;
        }
        if self.coming == self.blended {
            return true;
        }
        // Another step of the same frame: the step passes for the drawing as a picture of it would have it pass.
        let (drawn_at, now) = (self.blended.clock, self.coming.clock);
        self.blended.clock = now;
        if !same_at_any_step(&self.coming) || self.coming != self.blended {
            self.blended.clock = drawn_at;
            return false;
        }
        self.shadow_ease = shadow_ease(self.shadow_ease, &self.coming);
        true
    }

    /// The frame `repeats` kept, and the canvas over it, drawn into `output`.
    pub fn draw_coming(&mut self, canvas: Option<&Canvas>, output: &Output<'_>) {
        let blended = std::mem::take(&mut self.coming);
        self.draw_as(&blended, canvas, output, Check::Picture, true);
        self.coming = std::mem::replace(&mut self.blended, blended);
        match (canvas, &mut self.canvas_drawn) {
            (Some(c), Some(d)) => {
                if d != c {
                    d.clone_from(c);
                }
            }
            (c, d) => *d = c.cloned(),
        }
        self.drawn = Some(Drawn { uploads: self.resources.uploads(), out: [output.width, output.height], format: output.format });
        self.set_anew = false;
    }

    /// `frame`, and `canvas` over it, drawn into `output`.
    pub fn draw(&mut self, frame: &Frame, canvas: Option<&Canvas>, output: &Output<'_>) {
        self.draw_as(frame, canvas, output, Check::Picture, true);
        self.drawn = None;
    }

    // ---- A check's (tools/drawn-check): nothing of these four is used when the app draws its picture ----

    /// A check watches from here on: its two sets of pipelines are made, and each picture's draws are kept by name.
    pub fn watch(&mut self) {
        if self.check_pipelines.is_none() {
            let (module, layouts) = &self.scene_parts;
            let made = [Check::Shaken, Check::Names].map(|c| scene_pipelines(&self.gpu, module, layouts, self.depth_format, c, false, Paths::ALL, Marking::Both, None));
            self.check_pipelines = Some(made);
            self.scratch.watched = Some(Watched::default());
        }
    }

    /// `draw_frames` as a check draws a picture: three times, `Check::Names` first (it alone takes in the records that
    /// came, so all three are drawn from the same ones), then `Check::Shaken`, then `Check::Picture`.
    pub fn draw_frames_checked(&mut self, frames: &Frames, t: f32, canvas: Option<&Canvas>, output: &Output<'_>, check: Check) {
        let mut blended = std::mem::take(&mut self.blended);
        frames.blend_into(t, &mut blended);
        self.draw_as(&blended, canvas, output, check, check == Check::Names);
        self.blended = blended;
        self.drawn = None;
    }

    /// The last picture's draws by name: a record's number is its place here (watched pictures only).
    pub fn named_draws(&self) -> &[Named] {
        self.scratch.watched.as_ref().map_or(&[], |w| w.draws.as_slice())
    }

    /// The things the last picture named and did not draw, and why (watched pictures only).
    pub fn named_left(&self) -> &[(Named, Why)] {
        self.scratch.watched.as_ref().map_or(&[], |w| w.left.as_slice())
    }

    /// The effects' area's own picture of the last drawing (the scene drawn again on the area: gpu::area), the
    /// output's size in the scene's format, as a check reads it; none where the area was never drawn again.
    pub fn area_texture(&self) -> Option<&wgpu::Texture> {
        self.effects_area.pictures.as_ref()?.again.as_ref().map(|a| &a.scene_texture)
    }

    /// After a `Check::Names` drawing, its picture (each opaque pixel its record's number: scene.wgsl `NAMES`), the
    /// output's size; none before the first drawing.
    pub fn names_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.scene_texture)
    }

    /// `frame`, and `canvas` over it, drawn into `output`, as the picture or as one of a check's drawings; `receive`:
    /// the records that came are taken in first.
    fn draw_as(&mut self, frame: &Frame, canvas: Option<&Canvas>, output: &Output<'_>, check: Check, receive: bool) {
        // The staging belt's room and the pass times the card is done with come back (never waits).
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        if receive {
            self.resources.receive();
        }
        self.fitting = false;
        let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if let Some(timer) = &mut self.timer {
            timer.begin(&mut encoder);
        }
        // The picture is the output's own size (or, drawn below the screen's pixels, the Resolution's: gpu::picture);
        // the 3D is drawn in its 4:3 middle, the game's framing.
        let out = [output.width.max(1), output.height.max(1)];
        // At n times the lines the game set its screen to for this picture (224 in play, 448 on its menus and maps).
        // The game's screen in its own pixels for this picture (320 x 224 in play, 320 x 448 on its menus and maps):
        // the picture is drawn at n times it, and the console's dots sit on its pixels.
        let play = [crate::picture::GAME_COLUMNS, crate::picture::GAME_LINES];
        let screen = canvas.map(|c| [c.screen().width, c.screen().height]).filter(|s| s[0] > 0 && s[1] > 0).unwrap_or(play);
        // Clear Maps (Version 1's rule): while a finer picture is drawn, the picture is drawn at the pixels it is laid
        // on (`Placing::finer`).
        let finest = canvas.map_or(1, |c| {
            c.draws()
                .iter()
                .filter_map(|d| match d.shape {
                    engine::draw2d::Shape::Picture { tex, .. } | engine::draw2d::Shape::OnPlane { tex, .. } => self.resources.picture_2d(tex).map(|p| p.detail[0].max(p.detail[1])),
                    _ => None,
                })
                .max()
                .unwrap_or(1)
        });
        // A piece of the game's screen alone (`set_window`): drawn at the output's pixels.
        let window = self.window.filter(|_| check == Check::Picture);
        // (A window's side bars leave the picture where it is without them: `picture::placed`.)
        let (out_area, placed) = crate::picture::placed(&self.picture, out, self.side_bars, screen);
        let placing = match window {
            Some(_) => engine::picture::Placing { drawn: out, laid: None },
            None => placed,
        };
        // The 3D's screen: drawn below the screen's pixels, the game's on square pixels (engine::picture
        // `square_screen`: 640 x 448 on a 448-line screen of 320 columns), which the picture is drawn at n times; the
        // 3D's corners and dots sit on its pixels, the 2D's on the game's own (`screen`). At native the game's own, as
        // before.
        let square = if placing.laid.is_some() { crate::picture::square_screen(screen) } else { screen };
        // Steady 3D (gpu::picture): what the console did to the 3D left on it at Resolution Original.
        let steady = crate::picture::steady_numbers(&self.picture, &placing, square);
        // (The picture as drawn at the game's own pixels, where a finer one's game's screen is found: `laid_screen`.)
        let game_drawn = placing.drawn;
        let placing = if finest > 1 { placing.finer() } else { placing };
        let size = placing.drawn;
        let shown_before = self.make_targets(size);
        self.make_final_pipeline(output.format);
        // HDR (gpu::hdr): its look at the frame's place, on a picture of the app's own (never a check's) with room
        // above white; none: today's picture, by today's pipelines.
        let look = match &self.hdr {
            Some(on) if on.headroom > 1.0 && check == Check::Picture && self.gpu.hdr_planes => Some((self.hdr_at.of(on, &frame.place).clone(), on.headroom)),
            _ => None,
        };
        // (Its drawing made aside in the window: until it is made, the picture as without HDR, the look last drawn.)
        let hdr_wanted = look.is_some();
        let look = look.filter(|_| self.hdr_made());
        if look.is_some() {
            self.make_hdr_for(size, output.format);
        }
        let lit = look.is_some();
        let (look, headroom) = (look.as_ref().map(|(l, _)| l.clone()), look.map_or(1.0, |(_, h)| h));
        // The new looks (gpu::looks): their look at the frame's place, on a picture of the app's own (never a check's);
        // none, every look off there: today's picture, by today's pipelines.
        let mut place_look = (check == Check::Picture && self.looks.any())
            .then(|| self.looks.at(&frame.place))
            .filter(|l| crate::looks::flags_of(l) != 0);
        // The game's screen in the picture: at native its 4:3 middle (square pixels); drawn below the screen's pixels the
        // whole picture, the game's own 320 x 224 times n, laid on the 4:3 by the final pass.
        let area = if placing.laid.is_some() || window.is_some() {
            camera::Area { x: 0.0, y: 0.0, width: size[0] as f32, height: size[1] as f32 }
        } else if size == out {
            out_area
        } else {
            camera::fitted(size[0], size[1])
        };
        // Where the game's whole screen is on the picture: its area, or with a piece alone the screen the piece is of,
        // past the picture's edges (the 2D, the jitter's dots and the lens follow it).
        // (Widescreen below native: the game's screen the drawn picture's middle, `picture::laid_screen`.)
        let whole = area;
        let shown = match window {
            Some(w) => camera::window_area(w, screen, size),
            None if placing.laid.is_some() => crate::picture::laid_screen(area, size, game_drawn, square),
            None => area,
        };
        let laid = placing.laid.map(|r| r.map(|v| v as f32));
        self.screen_shown = match laid {
            // (The game's screen's part of the laid picture.)
            Some(r) => {
                let k = r[2] / size[0].max(1) as f32;
                [r[0] + shown.x * k, r[1], shown.width * k, r[3]]
            }
            None => [shown.x, shown.y, shown.width, shown.height],
        };
        self.game_pixel = shown.height / screen[1].max(1) as f32;
        // The jitter's numbers: the 3D's (the scene's, its effects' and the item view's) dots on its square pixels, the
        // 2D's on the game's own (in play the same).
        let jitter = crate::picture::jitter_numbers(&self.picture, shown, square);
        let jitter_2d = crate::picture::jitter_numbers(&self.picture, shown, screen);
        // Widescreen (engine::picture `Widescreen`): on a step with a view of the world, the 3D's area is the whole
        // picture's width (the window's own, beside its side bars), at the game's screen's height; the game's screen,
        // where the 2D and the item view stand, stays the 4:3 `shown`. Off, or a step with no view (the flat screens):
        // the 3D's area is the game's screen, as before.
        let screen_area = if window.is_some() { area } else { shown };
        let area = self.wide_area(frame, window.is_some(), &placing, out, size, screen_area, whole);
        let wide = area != screen_area && window.is_none();
        self.side_strips = (wide && area.width > 0.0).then(|| [(screen_area.x - area.x) / area.width, (screen_area.x + screen_area.width - area.x) / area.width]);
        // The effects' area's picture's numbers (gpu::area; none: it looks as the rest, nothing drawn again), on a
        // picture of the app's own (never a check's).
        let area_jitter = if check == Check::Picture { crate::picture::area_numbers(&self.picture, jitter) } else { None };
        // The looks' pipelines for the picture, and without HDR's planes for the effects' area under HDR: both asked at
        // once; until both are made (`set_looks_aside`), the look last drawn where its own are made, else today's
        // picture.
        // Up front: the first picture of play (one with a view of the world), and the first after a Graphics setting changed,
        // drawn by the sets asked for its settings (`prepare`), every one waited for here, before its looks are picked.
        let view_now = check == Check::Picture && camera::world_to_view(&frame.camera).is_some() && camera::lens(&frame.camera, shown.width, shown.height).is_some();
        if view_now && fit_mode() != 0 && !self.up.ready && !self.up.gated && self.up.prepared.is_some() {
            self.wait_up_front();
        }
        let wanted = place_look;
        if let Some(l) = &place_look {
            let flags = crate::looks::flags_of(l);
            let area_too = area_jitter.is_some() && lit;
            if !(self.make_looks(flags, lit) & (!area_too || self.make_looks(flags, false))) {
                place_look = self.looks_drawn.filter(|d| self.looks_made(crate::looks::flags_of(d), lit, area_too));
            }
        }
        // (HDR's look too, while its drawing is made aside: the picture is drawn again until it is in. A picture without
        // HDR goes without nothing of it: HDR turned off again while its drawing is still being made holds no picture.)
        self.looks_pending = (wanted.is_some() && place_look != wanted) || (hdr_wanted && !lit);
        if check == Check::Picture {
            self.looks_drawn = place_look;
        }
        let look_flags = place_look.as_ref().map_or(0, crate::looks::flags_of);
        // The scene is drawn into that area alone: the game's screen is the whole of what its lens covers (with a piece
        // alone, the piece: the lens made to draw it, `pick` its middle).
        // (Widescreen: the same height of view, its across the 3D's whole area on square pixels.)
        let lens = camera::lens(&frame.camera, shown.width, shown.height).map(|mut l| {
            if wide && area.width > 0.0 {
                l.fx *= shown.width / area.width;
            }
            l
        });
        let (lens, pick) = match (lens, window) {
            (Some(l), Some(w)) => {
                let (l, pick) = camera::window_lens(l, w, screen);
                (Some(l), pick)
            }
            (l, _) => (l, [0.0; 2]),
        };

        // The picture of the step before, held once a step where the game asks it laid over this one.
        if frame.relit || frame.feedback.is_some() {
            let scene = &self.targets.as_ref().expect("targets made").scene_texture;
            let steps = std::mem::take(&mut self.steps_asked.trail);
            self.relit.hold(&self.gpu, &mut encoder, scene, size, frame.clock.step, frame.relit, steps);
        } else {
            self.relit.rest();
        }
        // The picture last shown, held once a step where the game asks its motion blur.
        // (A window resized this frame: the picture last shown is the one at the size before.) With the base carried
        // smooth (the jitter's numbers' eleventh, `picture::SMOOTH`) it keeps the look it was shown with.
        if let Some(blur) = frame.blur {
            let graded = &self.targets.as_ref().expect("targets made").graded_texture;
            let (shown, shown_size) = shown_before.as_ref().map_or((graded, size), |(t, s)| (t, *s));
            let smooth = jitter[10] == crate::picture::SMOOTH;
            let level = self.steps_asked.blur.take().map_or(blur.level, |l| l.min(blur.level));
            self.blur.hold(&self.gpu, &mut encoder, shown, shown_size, size, frame.clock.step, level, smooth);
        }

        // What the frame names, as records for the card.
        let mut belt = Belt { belt: &mut self.belt, encoder: &mut encoder };
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let view = camera::world_to_view(&frame.camera).zip(lens);
        let has_view = view.is_some();
        scratch.finer = self.finer_shown;
        scratch.takes_lights = true;
        scratch.lights_in_order = check == Check::Picture;
        // (The view's `jitter.w` as scene.wgsl tests it: the effects written as the original writes them, the dots not
        // fine.)
        scratch.layers_moved = jitter[3] < -0.5 && jitter[3] >= -1.5;
        // (The looks: the grounding's bakes of what is new in the frame, and each draw's own record kept beside it.)
        scratch.looks = None;
        self.ground_read = None;
        if let (Some(l), Some(g)) = (&place_look, &mut self.looks_gpu) {
            let none = (vec![crate::looks::NO_PLACES; frame.rooms.len()], vec![crate::looks::NO_PLACES; frame.models.len()]);
            // (A step whose screen the world stands paused behind, the status screen or the paper map, naming nothing of
            // it, says nothing of what stands there: the store keeps what it holds, and when play comes back its still
            // models are where they stood and nothing is laid again. Every other frame is taken, those naming nothing too:
            // an arrival's black pictures go on laying the store before the world first shows.)
            let paused = frame.world_paused && frame.rooms.is_empty() && frame.models.is_empty();
            let (rooms, models) = match &mut g.ground {
                Some(ground) if l.grounding && !l.reference && !paused => {
                    self.ground_read = Some(self.resources.meshes_known());
                    ground.load(&self.gpu, frame, &self.resources)
                }
                _ => none,
            };
            let light = frame.lights.first();
            let mut beam = (look_flags & crate::looks::BEAM != 0).then(|| crate::looks::beam_frame(l, frame)).flatten();
            // The point behind the bearer his shadows are taken from eases toward where it should be (it is ours, not
            // the game's light, so it may: his shadow slides, never jumps), and jumps only when it moved too far.
            let eased_from = beam.as_mut().and_then(|b| b.bearer_eye.map(|e| (b, e)));
            self.beam_eye = match eased_from {
                Some((b, to)) => {
                    let steps = self.beam_eye.map_or(0, |(_, s)| frame.clock.step.saturating_sub(s)) as i32;
                    let eye = match self.beam_eye {
                        Some((e, _)) if (0..3).map(|i| (e[i] - to[i]).powi(2)).sum::<f32>() < EYE_SNAP * EYE_SNAP => {
                            let k = 1.0 - (1.0 - EYE_EASE).powi(steps);
                            std::array::from_fn(|i| e[i] + (to[i] - e[i]) * k)
                        }
                        _ => to,
                    };
                    b.bearer_eye = Some(eye);
                    Some((eye, frame.clock.step))
                }
                None => None,
            };
            scratch.looks = Some(LookScratch {
                rooms,
                models,
                carried: light.and_then(|x| x.carried),
                light: light.map_or([0.0; 3], |x| x.place),
                beam,
                bearer_casts: l.harry_casts(),
                ..Default::default()
            });
        }
        if let Some((rows, lens)) = view {
            let lit_area = look.as_ref().map_or([0.0; 4], |l| hdr::lit_area(l, frame));
            let bytes = lighting::view_bytes(&rows, &lens, pick, &frame.environment, lighting::light_of(&frame.lights), jitter, lit_area, steady);
            belt.write(&self.gpu, &self.view, &bytes);
            if let Some(j) = area_jitter {
                let bytes = lighting::view_bytes(&rows, &lens, pick, &frame.environment, lighting::light_of(&frame.lights), j, lit_area, steady);
                belt.write(&self.gpu, &self.view_area, &bytes);
            }
            scratch.view = Some(camera::GamePixel::whole_view(lens, pick, VIEW_MARGIN));
            gather(&mut scratch, &mut self.resources, frame, &rows, None, &self.flames, look.as_ref());
            scratch.lay_out_items();
        }
        lighting::ramp_bytes(&frame.environment.fog, &mut scratch.ramp);
        // (The game's flat added light models in Version 1's order: the draws' places in the order.)
        let in_order = scratch.lights_in_order && scratch.lists.opaque.iter().chain(&scratch.lists.blends).any(|c| c.in_order);
        let mut grown = false;
        if in_order {
            // (Drawn with no depth test, a light's solid texels come after every opaque draw, as the blends do.)
            scratch.lists.opaque.sort_by_key(|c| c.in_order);
            grown |= self.orders.write(&self.gpu, &mut belt, &scratch.orders);
        }
        let grown = grown
            | self.records.write(&self.gpu, &mut belt, &scratch.records)
            | self.bones.write(&self.gpu, &mut belt, &scratch.bones)
            | self.ramp.write(&self.gpu, &mut belt, &scratch.ramp)
            | self.sheets.write(&self.gpu, &mut belt, &scratch.sheets);
        self.items.write(&self.gpu, &mut belt, &scratch.items);
        if grown || self.scene_group.is_none() {
            self.scene_group = Some(scene_group(&self.gpu, &self.scene_layout, &self.view, [&self.records, &self.bones, &self.ramp, &self.sheets, &self.orders], self.order.as_ref().map_or(&self.no_order, |o| &o.picture)));
            self.scene_group_area = None;
            self.order_group = None;
        }
        if area_jitter.is_some() && self.scene_group_area.is_none() {
            self.scene_group_area = Some(scene_group(&self.gpu, &self.scene_layout, &self.view_area, [&self.records, &self.bones, &self.ramp, &self.sheets, &self.orders], self.order.as_ref().map_or(&self.no_order, |o| &o.picture)));
        }
        // The beam's shadows ease in when the light comes on (over `SHADOW_EASE` game steps), as Silent Hill 2's.
        self.shadow_ease = shadow_ease(self.shadow_ease, frame);
        let eased = self.shadow_ease.1;
        // The looks' numbers, each draw's own record and the occluders (gpu::looks).
        let mut shadow_casts = false;
        if let (Some(l), Some(g), Some(ls)) = (&place_look, &mut self.looks_gpu, &scratch.looks) {
            let eased_look = engine::looks::Look { shadow_strength: l.shadow_strength * if ls.beam.is_some() { eased } else { 1.0 }, ..*l };
            let l = &eased_look;
            let occluders = if l.grounding { crate::looks::occluders(frame) } else { crate::looks::Occluders::none() };
            let (numbers, casts) = crate::looks::numbers(l, frame, occluders.spheres, occluders.boxes, ls.beam.as_ref());
            shadow_casts = casts && (look_flags & crate::looks::BEAM == 0 || ls.beam.is_some());
            let mut draws = ls.draws.clone();
            // Each draw's own lists of the characters and boxes near it (its record's z and w; the light's bearer's
            // are his bones that cast): a pixel looks at those alone.
            if l.grounding {
                for cmd in scratch.lists.opaque.iter().chain(scratch.lists.blends.iter()) {
                    let at = cmd.record as usize * 16;
                    let Some(own) = draws.get_mut(at..at + 16) else { continue };
                    if u32::from_le_bytes([own[4], own[5], own[6], own[7]]) & crate::looks::BY_BONES != 0 {
                        continue;
                    }
                    let (people, things) = match world_bounds(&self.resources, &scratch.records, cmd) {
                        Some(b) => occluders.near_masks(&b, l.ground_reach),
                        None => (u32::MAX, u32::MAX),
                    };
                    own[8..12].copy_from_slice(&people.to_le_bytes());
                    own[12..16].copy_from_slice(&things.to_le_bytes());
                }
            }
            if draws.is_empty() {
                draws.resize(16, 0);
            }
            let grown = g.draws.write(&self.gpu, &mut belt, &draws) | g.occluders.write(&self.gpu, &mut belt, &occluders.bytes);
            belt.write(&self.gpu, &g.numbers, &numbers);
            let made = l.reference && g.reference_at(&self.gpu, size);
            if grown || made || g.group.is_none() || g.ground.as_ref().is_some_and(|x| x.grew) {
                g.make_groups(&self.gpu);
            }
        }
        // The item view (E3): drawn at the picture's size into a picture of its own, framed as the 2D, laid among the
        // canvas's layers.
        let mut items_left = Vec::new();
        let view_run = frame.item_view.as_ref().and_then(|v| {
            let drawn = self.item_views.prepare(&self.gpu, &mut self.resources, &mut belt, v, size, screen_area, jitter, steady, &mut items_left);
            drawn.then_some(canvas::ViewRun { layer: v.layer, size })
        });
        scratch.left_out += items_left.len() as u32;
        if let Some(w) = &mut scratch.watched {
            w.left.extend(items_left);
        }
        let mut painting = std::mem::take(&mut self.painting);
        painting.clear();
        painting.reach = wide.then_some([area.x, area.x + area.width]);
        match (canvas, view_run) {
            (Some(c), view) => painting.paint(c, size[0], size[1], shown, view, frame.dots_kept_today, |id| self.resources.picture_2d(id).map(|p| p.detail)),
            (None, Some(view)) => painting.view(view),
            (None, None) => {}
        }
        let painted = !painting.runs.is_empty();
        if painted {
            self.canvas.write(&self.gpu, &mut belt, &painting.bytes);
        }
        // The game's Brightness Level's grey on a step that draws the world (the game lays it among its 2D draws, after
        // the relit pass).
        let grey = if frame.screen_effects { frame.environment.brightness.clamp(0.0, 1.0) } else { 0.0 };
        // Black Level's numbers for this picture (the final pass's), from what it carries: a picture shown again keeps
        // the look of the picture it shows.
        self.black_shown = self.black_level.shown(frame, self.black_shown, self.brightness_level);
        let black_bytes = self.black_level.numbers(self.black_shown, self.brightness_level, self.hdr.is_some());
        belt.write(&self.gpu, &self.black_numbers, &black_bytes);
        // (Below native the final pass lays the whole drawn picture: with Widescreen wider than the game's screen.)
        let drawn = if placing.laid.is_some() && window.is_none() { whole } else { shown };
        let look_bytes = crate::picture::look_bytes(&placing, self.picture.scale, drawn, jitter_2d, jitter, self.picture.smooth_2d, painting.grey, crate::picture::area_write(&self.picture));
        belt.write(&self.gpu, &self.look_numbers, &look_bytes);
        // The grade's and the final pass's paths, by the same numbers.
        let output_paths = OutputPaths::of(&look_bytes, &black_bytes);
        let mut hdr_steps = None;
        if let (Some(look), Some(h)) = (&look, &self.hdr_gpu) {
            let shows = canvas.map_or(engine::draw2d::Shows::Play, |c| c.shows);
            let screen = canvas.and_then(|c| c.screen_name.as_deref());
            let lifts = self.hdr.as_ref().map_or([engine::hdr::Lift { lift: 0.0, start: 50.0 }; 2], |on| on.look.lifts(look, shows, screen));
            belt.write(&self.gpu, &h.numbers, &hdr::numbers(look, lifts, frame, shows, headroom));
            // (The steps its final pass can take on this picture: its pipeline made for them, `fit_final`.)
            let layers = scratch.layers || !painting.lights.is_empty();
            hdr_steps = Some(hdr::steps(look, lifts, frame, shows, painting.text, layers));
        }
        self.belt.finish();
        // The looks' shadow map, before the scene that reads it.
        if look_flags & crate::looks::SHADOWS != 0 && shadow_casts {
            if scratch.looks.as_ref().is_some_and(|l| l.beam.is_some()) {
                self.beam_pass(&mut encoder, &scratch);
            } else {
                self.shadow_pass(&mut encoder, &scratch);
            }
        }
        // The grounding's yardstick: the picture's places drawn and the frame's records with them handed over, then
        // every pixel traced, then the frame's drawing goes on.
        if look_flags & crate::looks::REFERENCE != 0 && has_view && self.reference_due {
            self.reference_places(&mut encoder, &scratch.lists, area);
            let done = std::mem::replace(&mut encoder, self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") }));
            self.gpu.queue.submit([done.finish()]);
            self.belt.recall();
            let triangles = self.looks_gpu.as_mut().and_then(|g| g.ground.as_mut()).expect("made with the grounding").frame_triangles(frame, &mut self.resources);
            let g = self.looks_gpu.as_ref().expect("made");
            let r = g.reference.as_ref().expect("made");
            let reach = place_look.as_ref().map_or(1.0, |l| l.ground_reach);
            g.ground.as_ref().expect("made with the grounding").trace_picture(&self.gpu, &triangles, &r.places, &r.facings, &r.traced, size, reach);
        }

        // (A check's names: the opaque draws alone, nothing over them.)
        let plain = check != Check::Names;
        let checks = plain && scratch.lists.checks();
        // The effects' area is drawn where the frame has one of the game's light layers (gpu::area), or a 2D light it
        // takes (`Painting::area_lights`).
        let lights = has_view && plain && (scratch.lists.opaque.iter().chain(&scratch.lists.blends).any(|c| c.light) || !painting.area_lights.is_empty());
        let area_on = area_jitter.is_some() && lights;
        // With Effects Fine or Large the same area is only marked for the grade, which gives it the original's dots
        // (`EffectsArea::mark`), on a picture of the app's own.
        let dots_on = check == Check::Picture && crate::picture::effects_dots(&self.picture) && lights;
        // The hold after the frame's last run of adds left out where every reader of the scene after it holds its own
        // (`last_hold_left_out`); drawn on a check's drawing, and where the scene is read as the holds leave it: kept,
        // or the kept picture blended over it (`Frame::kept`); the step before's picture blended over it (`relit`,
        // `feedback`); softened over itself; the effects' area drawn again and laid over it (`area_on`); Effects Large's
        // grade, which adds its game pixel's move to the pixel's own value before the cut at white (output.wgsl
        // `graded_at`).
        let read_as_held = frame.kept.is_some()
            || frame.relit
            || frame.feedback.is_some()
            || frame.softened
            || area_on
            || (dots_on && self.picture.effects == crate::picture::Effects::Large);
        if check == Check::Picture && !read_as_held {
            last_hold_left_out(&mut scratch.lists.blends);
        }
        if area_on || dots_on {
            self.effects_area.make(&self.gpu, size, area, jitter[6], wide_of(&jitter), self.depth_format, dots_on);
        }
        // The light layers' marks drawn by pipelines fitted to the paths of the Color Look's view they draw by (the
        // scene's, without HDR's planes: they write none).
        let fog_on = lighting::fog_on(&frame.environment.fog);
        let point = lighting::light_of(&frame.lights).is_some_and(|l| l.kind == engine::scene::LightKind::Point);
        let marks_paths = Paths::of(&jitter, &steady, fog_on, point);
        // (Fitted to the settings alone: the frame's own left to the program's tests.)
        let marks_paths = if fit_mode() == 1 { marks_paths.settings_only() } else { marks_paths };
        let mut passes = 3;
        let mut start = Start {
            colour: wgpu::Color::BLACK,
            depth: 0.0,
            sky: has_view && frame.screen_effects,
            blurred: frame.blur.is_some(),
            front: true,
            timed: true,
            check,
            shadowed: look_flags & crate::looks::SHADOWS != 0 && shadow_casts,
            keep_depth: area_on || dots_on,
            depth_laid: false,
        };
        // The grade's and the final pass's own pipelines: fitted to the picture's paths (made before the scene's, which
        // borrow).
        let hdr_on = lit && self.hdr_gpu.as_ref().is_some_and(|h| h.planes.is_some());
        // (The lighting's ways by the look the picture is drawn with: the Lighting row's alone.)
        let ways = place_look.as_ref().filter(|_| look_flags & crate::looks::LIGHTING != 0).map_or(Ways::ALL, |l| Ways::of(l, frame));
        // Up front (`prepare`): every set a picture of these settings can be drawn by, asked the first time they are met;
        // the first picture of play waits for them all, and from then on nothing is made. (Not the Brightness screen's
        // small pictures, each a piece of the screen alone, `set_window`: their own renderer makes what they ask, as
        // before.)
        if fit_mode() != 0 && check == Check::Picture && self.window.is_none() {
            self.prepare(Prepared {
                paths: if fit_mode() == 1 { marks_paths } else { marks_paths.settings_part() },
                output: output_paths.settings_only(),
                lit,
                hdr_on,
                // (Every look the settings give any place, not only this frame's: play's first scene, wherever it is, finds
                // its sets made before the title.)
                looks: self.up_front_looks(),
                format: output.format,
                area: area_jitter.is_some(),
                dots: crate::picture::effects_dots(&self.picture),
                stencil: self.depth_format == DEPTH_FORMAT,
                jitter_2d: jitter_2d[0] > 0.0,
                game_light: look.as_ref().is_some_and(|l| l.game_light),
            });
            if view_now && !self.up.ready && !self.up.gated {
                self.wait_up_front();
            }
        }
        if view_now && !self.up.played {
            self.up.played = true;
            eprintln!("[up-front] play from at={:.3}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()));
        }
        let (final_paths, grade_paths) = (output_paths.of_final(), output_paths.of_grade());
        let final_paths = match hdr_steps {
            Some(steps) if hdr_on => final_paths.with_steps(steps),
            _ => final_paths,
        };
        // The grade and the final pass as one where the picture is drawn at the output's own pixels and nothing of the 2D
        // is drawn over it (no run, no item view, no 2D light), by its pipeline made for the picture's paths
        // (`shown_pass`); else, and until that pipeline is made, the two passes.
        let one_pass = check == Check::Picture && !painted && placing.laid.is_none() && size == [output.width, output.height];
        let shown_paths = match hdr_steps {
            Some(steps) if hdr_on => output_paths.with_steps(steps),
            _ => output_paths,
        };
        // (Fitted to the settings alone: the picture's own left to the program's tests.)
        let (shown_paths, final_paths, grade_paths) =
            if fit_mode() == 1 { (shown_paths.settings_only(), final_paths.settings_only(), grade_paths.settings_only()) } else { (shown_paths, final_paths, grade_paths) };
        let shown_fitted = (one_pass && self.fit_shown(output.format, hdr_on, shown_paths)).then_some(shown_paths);
        // The same pass by regions: only where a light layer of the picture can change a pixel (its draws' boxes on the
        // screen; the effects' area marked from them reaches `area::REACH` of the game's pixels past the game's pixel a
        // mark lies in, taken one more, and two pixels) does a pixel take the effects' dots or HDR's light layers' step,
        // so the rest is drawn by the program without them (its own pipeline, as fitted; until it is made, the whole by
        // the picture's).
        let plain_paths = shown_paths.without_layers();
        let game_pixel = if jitter[6] > 0.0 { (1.0 / jitter[6]).max(1.0 / (jitter[6] * wide_of(&jitter))) } else { f32::INFINITY };
        let layers_at = scratch.layers_reach.on(lens, pick, area, (crate::area::REACH + 2.0) * game_pixel + 2.0, size);
        let shown_plain = (shown_fitted.is_some() && plain_paths != shown_paths && layers_at != LayersAt::Anywhere && self.fit_shown(output.format, hdr_on, plain_paths))
            .then_some((plain_paths, layers_at));
        let two = shown_fitted.is_none();
        let final_fitted = (two && check == Check::Picture && self.fit_final(output.format, hdr_on, final_paths)).then_some(final_paths);
        let grade_fitted = (two && check == Check::Picture && self.fit_grade(hdr_on, grade_paths)).then_some(grade_paths);
        if !two {
            passes -= 1;
        }
        // The picture's own pipelines: fitted to the looks' paths it takes, with no marks picture where nothing reads it.
        // HDR's planes beside the scene, drawn only on a picture whose final pass reads them (gpu::hdr `planes_read`)
        // or whose 3D HDR's pixel program draws otherwise (`drawn_otherwise`): else the scene is drawn as without HDR,
        // by today's pipelines (its looks' made: until then with the planes), and the light layers' plane cleared for
        // the 2D's lights.
        let shows = canvas.map_or(engine::draw2d::Shows::Play, |c| c.shows);
        let planes = lit
            && (hdr::planes_read(frame, shows, scratch.layers)
                || hdr::drawn_otherwise(&jitter, look_flags)
                || (look_flags != 0 && !self.make_looks(look_flags, false)));
        // (HDR's planes worked out only where its final pass reads them, none on a picture with HDR in use drawn without
        // them, whose today's programs then work the light as HDR's opaque program does: gpu::picture `Paths::with_hdr`.)
        let paths = match look.as_ref() {
            Some(l) => Paths::of(&jitter, &steady, fog_on, point).with_hdr(planes && l.game_light && hdr::quad(frame), planes && hdr::lit_area(l, frame)[0] > 0.0),
            None => Paths::of(&jitter, &steady, fog_on, point),
        };
        // (Fitted to the settings alone: the lighting's ways and the marking left to the program's tests.)
        let (fit_paths, fit_ways, fit_checks) = if fit_mode() == 1 { (paths.settings_only(), Ways::ALL, false) } else { (paths, ways, checks) };
        let fitted = check == Check::Picture && self.fit(fit_paths, planes, fit_checks, look_flags, fit_ways);
        // Where the area is only marked (Effects Fine and Large), the marks are made in the scene's own pass
        // (`layers_marks`) by pipelines made for it; until those are made, in a pass of their own by the general ones.
        let beside = (dots_on && !area_on && check == Check::Picture && self.depth_format == DEPTH_FORMAT).then_some(planes);
        let marks_fitted = (area_on || dots_on) && check == Check::Picture && self.fit_area_marks(marks_paths, beside);
        let beside = beside.filter(|_| marks_fitted);
        // (The scene's depth is then kept for nothing.)
        start.keep_depth &= beside.is_none();
        // The game's flat added light models in Version 1's order (`Cmd::in_order`), by their own pipelines for each pass
        // that draws them (`Ordered`), the order's picture drawn first (`order_pass`). Those this picture would draw them
        // by are asked on any picture of the world, so they are made before such a light first shows (until then, as
        // today).
        let looks_on = |lit: bool| look_flags != 0 && self.looks_gpu.as_ref().is_some_and(|g| g.group.is_some() && g.sets.contains_key(&(look_flags, lit)));
        let scene_key = Ordered::Scene { lit: planes, looks: if looks_on(planes) { look_flags } else { 0 } };
        let area_key = Ordered::Scene { lit: false, looks: if looks_on(false) { look_flags } else { 0 } };
        let mut ordered_on = scratch.lights_in_order && has_view;
        if ordered_on {
            for (key, wanted) in [(Ordered::Order, true), (scene_key, true), (area_key, area_on), (Ordered::Marks(None), area_on || dots_on), (Ordered::Marks(beside), beside.is_some())] {
                if wanted {
                    ordered_on &= self.fit_ordered(key);
                }
            }
        }
        let ordered_on = ordered_on && in_order;
        if ordered_on && self.order_group.is_none() {
            // (The scene's group with the stand-in at the order's picture, which the order pass draws.)
            self.order_group = Some(scene_group(&self.gpu, &self.scene_layout, &self.view, [&self.records, &self.bones, &self.ramp, &self.sheets, &self.orders], &self.no_order));
        }
        // A scene pass with nothing to draw (no view of the world, so no draws; no sky, no motion blur, no marks made
        // beside it, no depth kept or laid) only clears the scene's picture and HDR's planes it draws with (its depth,
        // the stencil and the marks are kept for no one): where each holds its clear already, nothing drawn on it since,
        // it is not drawn (a screen of the game's 2D alone: the opening's film, a fade, the menus, the item screen).
        let nothing = scratch.lists.opaque.is_empty() && scratch.lists.blends.is_empty() && !start.sky && !start.blurred && beside.is_none() && !start.keep_depth && !start.depth_laid;
        let was = self.cleared;
        let scene_cleared = nothing && was.scene && (!planes || (was.over_lit && was.layer));
        if let Some(timer) = &mut self.timer {
            timer.ran([!scene_cleared, checks, two, two, !two]);
        }
        if scene_cleared {
            passes -= 1;
        }
        let mut into: SceneInto<'_> = self.targets().into();
        into.beside = self.fitted_area_marks.made(&(marks_paths, beside)).filter(|_| beside.is_some());
        if planes {
            into.planes = self.hdr_gpu.as_ref().and_then(|h| h.planes.as_ref()).map(|p| [&p.over, &p.layer, &p.lit]);
        } else if lit && !was.layer {
            // (Cleared already, nothing drawn on it since: as it is.)
            self.clear_layer(&mut encoder);
        }
        if fitted {
            into.fitted = self.fitted_scene.made(&(fit_paths, planes, fit_checks));
        }
        if look_flags != 0
            && let Some(g) = &self.looks_gpu
            && let (Some(set), Some(group)) = (g.sets.get(&(look_flags, planes)), &g.group)
        {
            let set = if fitted { self.fitted_looks.made(&(look_flags, fit_ways, planes, fit_paths, fit_checks)).unwrap_or(set) } else { set };
            into.looks = Some((set, group));
        }
        if ordered_on {
            into.ordered = self.ordered.made(&scene_key);
            into.ordered_beside = self.ordered.made(&Ordered::Marks(beside)).filter(|_| beside.is_some());
        }
        let ordered_area: OrderedSets<'_> = if ordered_on { (self.ordered.made(&area_key), self.ordered.made(&Ordered::Marks(None))) } else { (None, None) };
        let mut scene_draws = 0;
        if ordered_on {
            // (Drawn only where those lights can write: their boxes on the screen, and two of the game's pixels more,
            // as far as Steady 3D's snapping and the jitter can move a corner; outside it no such light reads it.)
            let margin = 2.0 * game_pixel + 2.0;
            let order_at = scratch.order_reach.on(lens, pick, area, margin, size);
            // (Of the opaque draws, only those that can change what a light in that order reads: whose box reaches its
            // rectangle on the screen, by the same margin, and whose faces can come at or after the earliest of those
            // lights in the order (`Cmd::latest`, `Scratch::order_floor`); one later than none of them changes no
            // light's pixel, whatever it leaves in the picture. The rest are left out: the same picture, less of the card.)
            let floor = if scratch.floored == scratch.in_order_draws { scratch.order_floor } else { f32::NEG_INFINITY };
            let reaches = |c: &Cmd| {
                c.latest >= floor
                    && match (order_at, c.reach.on(lens, pick, area, margin, size)) {
                        (_, LayersAt::Nowhere) => false,
                        (LayersAt::Within(w), LayersAt::Within(r)) => r[0] < w[2] && w[0] < r[2] && r[1] < w[3] && w[1] < r[3],
                        _ => true,
                    }
            };
            scene_draws += self.order_pass(&mut encoder, &scratch.lists, area, order_at, &reaches);
            passes += 1;
        }
        scene_draws += if scene_cleared { 0 } else { self.scene_pass(&mut encoder, &scratch.lists, &into, area, &start) };
        if checks {
            scene_draws += self.blend_pass(&mut encoder, &scratch.lists, &into, area, &start);
            passes += 1;
        }
        let marks_set = if marks_fitted { self.fitted_area_marks.made(&(marks_paths, None)) } else { None };
        // (The light layers' marks, and the area grown from them, lie in the light layers' rectangle and the 2D lights'
        // the area takes, grown as far: gathered and grown there alone.)
        let reach = (crate::area::REACH + 2.0) * game_pixel + 2.0;
        let canvas_within = painting.area_reach.map(|r| {
            let low = |v: u32| (v as f32 - reach).max(0.0) as u32;
            let high = |v: u32, most: u32| (v as f32 + reach).min(most as f32) as u32;
            [low(r[0]), low(r[1]), high(r[2], size[0]), high(r[3], size[1])]
        });
        let marks_within = match (layers_at, canvas_within) {
            (LayersAt::Within(w), Some(c)) => Some([w[0].min(c[0]), w[1].min(c[1]), w[2].max(c[2]), w[3].max(c[3])]),
            (LayersAt::Within(w), None) => Some(w),
            (LayersAt::Nowhere, c) => c,
            (LayersAt::Anywhere, _) => None,
        };
        if area_on {
            scene_draws += self.area_pass(&mut encoder, &scratch.lists, &painting, &start, area, look_flags, jitter[6], wide_of(&jitter), marks_set, marks_within, ordered_area);
            passes += 6;
        }
        if dots_on && beside.is_some() {
            // (The marks are made, in the stencil, the 2D lights' after them: only gathered and grown.)
            scene_draws += self.canvas_marks(&mut encoder, &painting, true);
            let marks = self.targets().area_marks.as_ref();
            scene_draws += self.effects_area.mark(&self.gpu, &mut encoder, area, jitter[6], wide_of(&jitter), marks_within, marks);
            passes += 2;
        } else if dots_on {
            scene_draws += self.dots_pass(&mut encoder, &scratch.lists, &painting, area, jitter[6], wide_of(&jitter), marks_set, marks_within, ordered_area.1);
            passes += 3;
        }
        let targets = self.targets.as_ref().expect("targets made");
        // The game's kept picture: this step's 3D picture kept, or the kept one laid over it as it dissolves.
        match frame.kept {
            Some(engine::scene::Kept::Keep) if plain => self.kept.keep(&self.gpu, &mut encoder, &targets.scene_texture, size, [area.x, area.y, area.width, area.height]),
            Some(engine::scene::Kept::Lay { level }) if plain => {
                scene_draws += self.kept.pass(&self.gpu, &mut encoder, &targets.scene, [area.x, area.y, area.width, area.height], level);
                passes += 1;
            }
            _ => {}
        }
        // The step before's picture over this one (the game's picture lit over itself).
        if plain && (frame.relit || frame.feedback.is_some()) {
            // (The held colours as the picture's look holds them: the original's own colours, the base smooth, or the
            // console's 5 bits.)
            let look = if jitter[3] == crate::picture::ORIGINAL {
                2.0
            } else if jitter[10] == crate::picture::SMOOTH {
                1.0
            } else {
                0.0
            };
            scene_draws += self.relit.pass(&self.gpu, &mut encoder, &targets.scene, frame.feedback, grey, look);
            passes += 1;
        }
        // The vision's blurred picture: the 3D picture over itself, one of the game's pixels each way.
        if plain && frame.softened {
            scene_draws += self.softened.pass(&self.gpu, &mut encoder, &targets.scene_texture, &targets.scene, size, area.width);
            passes += 1;
        }
        // The scene's pictures hold their clear as this picture leaves them where nothing was drawn on them: the scene
        // pass had nothing to draw, and nothing was laid over its picture after.
        let untouched = nothing && !(plain && (matches!(frame.kept, Some(engine::scene::Kept::Lay { .. })) || frame.relit || frame.feedback.is_some() || frame.softened));
        // The grade of a scene's picture that holds its clear, with no grey laid and no effects' dots read, is the same at
        // every pixel (black with the scene's fourth value, marked where the base is carried smooth: output.wgsl
        // `graded_at`): its picture is cleared to that, and the scene is not read.
        let blank = (untouched && painting.grey.is_none() && !dots_on).then(|| {
            let mark = if output_paths.smooth_base() { crate::picture::SMOOTH_MARK } else { 0.0 };
            wgpu::Color { a: wgpu::Color::BLACK.a + mark, ..wgpu::Color::BLACK }
        });
        let mut draws = scene_draws;
        let mut lights_2d = 0;
        if view_run.is_some() {
            draws += self.item_views.pass(&mut encoder, &self.resources);
            passes += 1;
        }
        // The readout's new reading written (none set: nothing), for the draw that ends the output's pass.
        self.overlay.readout_ready(&self.gpu, &mut encoder, out, output.format, SCENE_FORMAT, check == Check::Picture);
        if let Some(paths) = shown_fitted {
            // The bars beside the game's screen are as the scene's pass clears them unless a pass laid a whole picture
            // over the scene's (the motion blur's held one, the game's kept one, the step before's, the vision's): the
            // shown pass then draws the game's screen alone.
            let laid_over = start.blurred || matches!(frame.kept, Some(engine::scene::Kept::Lay { .. })) || frame.relit || frame.feedback.is_some() || frame.softened;
            // (Widescreen: a picture laid past the game's screen, the zoomed movies, shown where it lies.)
            let reach = match painting.pictures_cover.filter(|_| self.picture.widescreen.on()) {
                Some([l, t, r, b]) => {
                    let (x0, y0) = (area.x.min(l), area.y.min(t));
                    camera::Area { x: x0, y: y0, width: (area.x + area.width).max(r) - x0, height: (area.y + area.height).max(b) - y0 }
                }
                None => area,
            };
            let only = if laid_over { None } else { screen_alone(reach, painting.grey, size) };
            draws += self.shown_pass(&mut encoder, output, lit, dots_on, paths, only, shown_plain, blank.is_some());
        } else {
            draws += self.grade_pass(&mut encoder, painted.then_some(&painting), lit, dots_on, grade_fitted, blank);
            if let Some(look) = &look {
                lights_2d = self.canvas_lights_pass(&mut encoder, &painting, look);
                draws += lights_2d;
            }
            draws += self.final_pass(&mut encoder, output, lit, final_fitted);
        }
        if check == Check::Picture {
            draws += self.overlay.pass(&self.gpu, &mut encoder, output.view, output.format, out);
        }
        // The step's first frame keeps the 3D picture it leaves for the next step to hold (gpu::relit).
        if frame.relit || frame.feedback.is_some() {
            let scene = &self.targets.as_ref().expect("targets made").scene_texture;
            self.relit.keep(&mut encoder, scene, size, frame.clock.step);
        }
        self.gpu.queue.submit([encoder.finish()]);
        self.belt.recall();
        if let Some(timer) = &mut self.timer {
            timer.submitted(&self.gpu);
        }
        self.stats = Stats { draws, left_out: scratch.left_out, passes, scene_draws, fogged_out: scratch.fogged_out };
        self.cleared = Cleared {
            scene: untouched,
            over_lit: if planes { untouched } else { was.over_lit },
            // (Cleared by `clear_layer` where the scene is drawn without the planes under HDR; a 2D light drawn into it.)
            layer: (if planes { untouched } else { lit || was.layer }) && lights_2d == 0,
        };
        self.scratch = scratch;
        self.painting = painting;
    }

    /// The game's question about a step's own scene (`Frame::sight`), asked as the step hands it over, never of a
    /// blend between steps: the scene drawn again into a picture of one pixel, the game's screen pixel the question
    /// names (the console's white pixel; the game's own, so the same at any size of window or picture): it starts
    /// white, with its depth at the white pixel's, and every draw of the scene that can reach it is made over it in the
    /// scene's order with the scene's own pipelines, but those the game draws in front of everything (after the console
    /// read its pixel) and the passes over the whole picture. The pixel is then read back (`Sight`): still white, the
    /// place is in sight. A step that asks nothing, or about a place behind the camera, answers "not in sight". The
    /// records the scene named and the card does not have yet (left out of it).
    pub fn ask(&mut self, frame: &Frame) -> u32 {
        let step = frame.clock.step;
        self.steps_asked.handed(frame);
        let at = frame.sight.zip(camera::world_to_view(&frame.camera)).and_then(|(probe, rows)| {
            camera::GamePixel::at(&frame.camera, &rows, probe.place).map(|pixel| (rows, pixel))
        });
        self.asked_draws = 0;
        let Some((rows, pixel)) = at else {
            self.sight.unseen(step);
            return 0;
        };
        let slot = self.sight.ask(step);
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        self.resources.receive();
        if self.asked_in.is_none() {
            self.asked_in = Some(self.one_pixel());
        }
        let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("asked") });
        let mut belt = Belt { belt: &mut self.belt, encoder: &mut encoder };
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        // (Always today's drawing: the looks and a finer picture never touch the game's question.)
        scratch.looks = None;
        scratch.finer = false;
        scratch.takes_lights = false;
        scratch.lights_in_order = false;
        // The scene's view, its lens made to draw that one pixel; the scene's records, as `draw` writes them, of what
        // can reach the pixel.
        let bytes = lighting::view_bytes(&rows, &pixel.lens, pixel.pick, &frame.environment, lighting::light_of(&frame.lights), [0.0; 12], [0.0; 4], [0.0; 4]);
        belt.write(&self.gpu, &self.view, &bytes);
        gather(&mut scratch, &mut self.resources, frame, &rows, Some(&pixel), &self.flames, None);
        scratch.lay_out_items();
        lighting::ramp_bytes(&frame.environment.fog, &mut scratch.ramp);
        let grown = self.records.write(&self.gpu, &mut belt, &scratch.records)
            | self.bones.write(&self.gpu, &mut belt, &scratch.bones)
            | self.ramp.write(&self.gpu, &mut belt, &scratch.ramp)
            | self.sheets.write(&self.gpu, &mut belt, &scratch.sheets);
        self.items.write(&self.gpu, &mut belt, &scratch.items);
        if grown || self.scene_group.is_none() {
            self.scene_group = Some(scene_group(&self.gpu, &self.scene_layout, &self.view, [&self.records, &self.bones, &self.ramp, &self.sheets, &self.orders], self.order.as_ref().map_or(&self.no_order, |o| &o.picture)));
            self.scene_group_area = None;
            self.order_group = None;
        }
        self.belt.finish();
        let asked_in = self.asked_in.as_ref().expect("made above");
        let into = SceneInto::from(asked_in);
        let one_px = Area { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        let start = Start {
            colour: wgpu::Color::WHITE,
            depth: pixel.lens.near / pixel.depth,
            sky: false,
            blurred: false,
            front: false,
            timed: false,
            check: Check::Picture,
            shadowed: false,
            keep_depth: false,
            depth_laid: false,
        };
        let mut draws = self.scene_pass(&mut encoder, &scratch.lists, &into, one_px, &start);
        if scratch.lists.checks() {
            draws += self.blend_pass(&mut encoder, &scratch.lists, &into, one_px, &start);
        }
        self.asked_draws = draws;
        self.sight.read(&mut encoder, &asked_in.scene_texture, slot);
        self.gpu.queue.submit([encoder.finish()]);
        self.belt.recall();
        self.sight.submitted();
        let left_out = scratch.left_out;
        self.scratch = scratch;
        left_out
    }

    /// `ask`, again while it left out records that came in after it (so its answer never depends on how fast the records
    /// were read; each record waited for up to `wait`): for a check run and the headless run, whose pictures wait too.
    pub fn ask_with_records(&mut self, frame: &Frame, wait: std::time::Duration) {
        loop {
            let uploads = self.resources.uploads();
            let left_out = self.ask(frame);
            self.resources.wait(wait);
            if !(left_out > 0 && self.resources.uploads() > uploads) {
                break;
            }
        }
    }

    /// The picture of one pixel the game's question is drawn in, with its marks and its depth.
    fn one_pixel(&self) -> OnePixel {
        let device = &self.gpu.device;
        let extent = wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 };
        let texture = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let drawn_and_read = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let scene_texture = texture("asked", SCENE_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let scene = scene_texture.create_view(&Default::default());
        let depth = texture("asked depth", self.depth_format, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
        let mark = texture("asked marks", MARK_FORMAT, drawn_and_read).create_view(&Default::default());
        let marks_group = self.marks_group(&mark);
        OnePixel { scene_texture, scene, depth, mark, marks_group }
    }

    fn targets(&self) -> &Targets {
        self.targets.as_ref().expect("targets made")
    }

    /// The group the marks pass reads `mark` by.
    fn marks_group(&self, mark: &wgpu::TextureView) -> wgpu::BindGroup {
        self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("marks"),
            layout: &self.marks_layout,
            entries: &[wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(mark) }],
        })
    }

    /// The pictures made for `size` where they are another size; then the picture last shown (the graded one) at the
    /// size before, given back for the frame (the game's motion blur holds it).
    fn make_targets(&mut self, size: [u32; 2]) -> Option<(wgpu::Texture, [u32; 2])> {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return None;
        }
        let before = self.targets.take().map(|t| (t.graded_texture, t.size));
        self.cleared.scene = false;
        // HDR's planes read the scene's picture (hdr.rs `Planes::new`): let go with it, made again with the new one by
        // the next picture drawn under HDR (`make_hdr_for`), whatever sizes come between.
        if let Some(h) = &mut self.hdr_gpu {
            h.planes = None;
        }
        let device = &self.gpu.device;
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texture = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let drawn_and_read = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let make = |label: &str, format: wgpu::TextureFormat| texture(label, format, drawn_and_read).create_view(&Default::default());
        let scene_texture = texture("scene", SCENE_FORMAT, drawn_and_read | wgpu::TextureUsages::COPY_SRC);
        let scene = scene_texture.create_view(&Default::default());
        // (Read too: the stencil, by the effects' area.)
        let depth_texture = texture("depth", self.depth_format, drawn_and_read);
        let depth = depth_texture.create_view(&Default::default());
        let area_marks = (self.depth_format == DEPTH_FORMAT).then(|| {
            let stencil = depth_texture.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::StencilOnly, ..Default::default() });
            self.effects_area.stencil_group(&self.gpu, &stencil)
        });
        let mark = make("marks", MARK_FORMAT);
        let marks_group = self.marks_group(&mark);
        let graded_texture = texture("graded", SCENE_FORMAT, drawn_and_read | wgpu::TextureUsages::COPY_SRC);
        let graded = graded_texture.create_view(&Default::default());
        let under = texture("under", SCENE_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let under_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("under"),
            layout: &self.under_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&under.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: self.look_numbers.as_entire_binding() },
            ],
        });
        let reading = |label: &str, picture: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.final_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(picture) },
                    wgpu::BindGroupEntry { binding: 2, resource: self.black_numbers.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: self.look_numbers.as_entire_binding() },
                ],
            })
        };
        let grade_group = reading("grade", &scene);
        let final_group = reading("final", &graded);
        // (The order's picture at the scene's size, made with the scene's own pictures, never during play; the scene's
        // group, which reads it, made again.)
        if make_order(&self.gpu, &mut self.order, size) {
            self.scene_group = None;
        }
        self.targets = Some(Targets {
            size,
            scene,
            scene_texture,
            depth,
            area_marks,
            mark,
            marks_group,
            graded,
            graded_texture,
            grade_group,
            final_group,
            under,
            under_group,
        });
        before
    }

    fn make_final_pipeline(&mut self, format: wgpu::TextureFormat) {
        if self.finals.contains_key(&format) {
            return;
        }
        // A floating-point output and an sRGB one take light; a plain 8-bit one the screen's values as they are.
        let in_light = format.is_srgb() || matches!(format, wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float);
        let last = pipeline(
            &self.gpu,
            "final",
            PipelineParts {
                module: &self.output_module,
                layout: &self.final_pipeline_layout,
                vertex: "vs_whole",
                buffers: &[],
                fragment: Some("fs_final"),
                targets: &[target(format, None, true)],
                depth: None,
                constants: if in_light { &[] } else { &[("IN_LIGHT", 0.0)] },
                whole: false,
            },
        );
        self.finals.insert(format, last);
    }

    /// The scene drawn into `into` from `start`: the sky (the fog's colour) where the step lays it, the picture last
    /// shown where the game asks its motion blur, then the opaque draws, writing the marks picture on a frame with a draw
    /// only where unmarked; in a frame with none, the blends after them (a check's names: the opaque draws alone). Its
    /// draws.
    fn scene_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, into: &SceneInto<'_>, area: Area, start: &Start) -> u32 {
        let set = self.pipelines_into(start.check, into);
        let names = start.check == Check::Names;
        let colour = |view, clear: wgpu::Color| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })
        };
        // The blends in a pass of their own after this one, which reads the marks picture this one writes.
        let checks = !names && lists.checks();
        let split = checks;
        let kept = |keep: bool| if keep { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard };
        let marks = if checks { MarksPicture::Written } else { MarksPicture::None };
        let mut pictures = vec![
            colour(into.scene, start.colour),
            // (The picture's marks, on a frame that reads them: kept for the blends' pass.)
            checks.then_some(wgpu::RenderPassColorAttachment {
                view: into.mark,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            }),
        ];
        // (HDR's planes: none of the light at the start.)
        for plane in into.planes.into_iter().flatten() {
            pictures.push(colour(plane, wgpu::Color::TRANSPARENT));
        }
        // The depth and the stencil's marks are kept only for the blend pass; the stencil for the effects' area too,
        // where its marks are made here (`layers_marks`).
        let stencil = (self.depth_format == DEPTH_FORMAT)
            .then_some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: kept(if split { lists.marked } else { into.beside.is_some() }) });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &pictures,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: into.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if start.depth_laid { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(start.depth) },
                    store: kept(split || start.keep_depth),
                }),
                stencil_ops: stencil,
            }),
            timestamp_writes: if start.timed {
                // (After the looks' shadow map, stamped at its start: the scene's time takes it in.)
                self.timer.as_ref().and_then(|t| t.pass(timing::SCENE)).map(|mut t| {
                    if start.shadowed {
                        t.beginning_of_pass_write_index = None;
                    }
                    t
                })
            } else {
                None
            },
            occlusion_query_set: None,
        });
        // A window with no room for the picture: the scene is only cleared. (With no view the lists are empty and
        // the sky is off; the game's motion blur is still drawn.)
        if area.width < 1.0 || area.height < 1.0 {
            return 0;
        }
        pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
        pass.set_stencil_reference(BLOOD_MARK);
        if into.planes.is_some() {
            // (HDR's planes are halved by an averaged draw by this constant: `scene_pipelines`.)
            pass.set_blend_constant(wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 0.5 });
        }
        let mut draws = 0;
        if let Some(group) = into.group.or(self.scene_group.as_ref()) {
            pass.set_bind_group(0, group, &[]);
            if start.sky && !names {
                // The sky: the fog's colour (black with no fog) behind everything in the scene's area.
                pass.set_pipeline(set.sky(checks));
                pass.set_bind_group(1, &self.resources.white_solid.group, &[]);
                pass.draw(0..3, 0..1);
                draws += 1;
            }
            if start.blurred && !names {
                // The game's motion blur: the whole picture last shown, behind everything the step draws.
                draws += self.blur.draw(&mut pass, self.targets().size, into.planes.is_some(), checks);
                pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
                pass.set_bind_group(0, group, &[]);
            }
            draws += self.draw_cmds(&mut pass, set, lists.opaque.iter(), start.front, into.looks, marks, into.ordered, area);
            if !names && !checks {
                draws += self.draw_cmds(&mut pass, set, lists.blends.iter(), start.front, into.looks, MarksPicture::None, into.ordered, area);
                if let Some(marks) = into.beside {
                    draws += self.layers_marks(&mut pass, lists, marks, into.ordered_beside, area);
                }
            }
        }
        draws
    }

    /// The effects' area's marks made in the scene's own pass (Effects Fine and Large, where the area is only marked:
    /// `dots_pass`): at the end of the pass that drew the blends (the scene's pass; on a frame with a draw only where
    /// unmarked, the blends' pass), where the scene's depth is whole and nothing after writes it, each marking draw is
    /// drawn by the marks' own program and depth test as the marks' pass draws it (`area_marks_pass`), and raises the
    /// stencil's own bit (`AREA_MARK`) where that pass writes its picture of marks. The stencil is kept in place of the
    /// depth, and the area is gathered from it (gpu::area `EffectsArea::mark`): no pass of its own loads the scene's
    /// depth and draws the layers into a picture of the picture's size. Its draws.
    ///
    /// (The mark is the stencil's, not one more picture's beside the scene's: with HDR's planes a fifth picture costs the
    /// scene's pass half of what the marks' pass cost. docs/notes/marks-scene.md.)
    fn layers_marks(&self, pass: &mut wgpu::RenderPass<'_>, lists: &Lists, pipelines: &ScenePipelines, ordered: Option<&HashMap<Kind, wgpu::RenderPipeline>>, area: Area) -> u32 {
        pass.set_stencil_reference(AREA_MARK);
        let marking = lists.opaque.iter().chain(lists.blends.iter()).filter(|c| c.marks());
        self.draw_cmds(pass, pipelines, marking, true, None, MarksPicture::None, ordered, area)
    }

    /// The looks' shadow map (gpu::looks): the frame's opaque mesh draws that cast, seen from its light on each of the
    /// six faces. Six passes.
    fn shadow_pass(&self, encoder: &mut wgpu::CommandEncoder, scratch: &Scratch) {
        let (Some(g), Some(group), Some(looks)) = (&self.looks_gpu, &self.scene_group, &scratch.looks) else { return };
        let (Some(shadow_group), Some(shadows)) = (&g.shadow_group, &g.shadows) else { return };
        let word = |bytes: &[u8], at: usize| bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let float = |bytes: &[u8], at: usize| f32::from_bits(word(bytes, at));
        let light = looks.light;
        // Each draw's box's corners from the light (none: a bent mesh, or a part with no box: never left out).
        let corners_of = |cmd: &Cmd| -> Option<[[f32; 3]; 8]> {
            let Geometry::Mesh { mesh, first, .. } = cmd.geometry else { return None };
            let r = cmd.record as usize * RECORD_BYTES;
            if word(&scratch.records, r + 76) == 1 {
                return None;
            }
            let m = self.resources.mesh(mesh)?;
            let part = m.parts.iter().position(|p| p.first == first)?;
            let b = m.part_bounds.get(part).copied().flatten()?;
            let row = |i: usize| [float(&scratch.records, r + i * 16), float(&scratch.records, r + i * 16 + 4), float(&scratch.records, r + i * 16 + 8), float(&scratch.records, r + i * 16 + 12)];
            let rows = [row(0), row(1), row(2)];
            Some(std::array::from_fn(|k| {
                let p = [b[if k & 1 == 0 { 0 } else { 3 }], b[if k & 2 == 0 { 1 } else { 4 }], b[if k & 4 == 0 { 2 } else { 5 }]];
                std::array::from_fn(|i| rows[i][0] * p[0] + rows[i][1] * p[1] + rows[i][2] * p[2] + rows[i][3] - light[i])
            }))
        };
        let boxes: Vec<Option<[[f32; 3]; 8]>> = scratch.lists.opaque.iter().map(corners_of).collect();
        for (f, face) in shadows.faces.iter().enumerate() {
            let [right, up, ahead] = crate::looks::FACES[f];
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            // A box wholly outside one of the face's four sides, or wholly behind it, is not seen on it.
            let unseen = |c: &[[f32; 3]; 8]| {
                let all = |test: &dyn Fn([f32; 3]) -> bool| c.iter().all(|&p| test(p));
                all(&|p| dot(p, ahead) <= 0.0)
                    || all(&|p| dot(p, right) > dot(p, ahead))
                    || all(&|p| -dot(p, right) > dot(p, ahead))
                    || all(&|p| dot(p, up) > dot(p, ahead))
                    || all(&|p| -dot(p, up) > dot(p, ahead))
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: face,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                // (The scene's time starts here: `Start::shadowed`.)
                timestamp_writes: self.timer.as_ref().and_then(|t| t.pass(timing::SCENE)).filter(|_| f == 0).map(|mut t| {
                    t.end_of_pass_write_index = None;
                    t
                }),
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, group, &[]);
            pass.set_bind_group(3, shadow_group, &[(f as u64 * 256) as u32]);
            let mut corners: Option<MeshId> = None;
            let mut texels: Option<Texels> = None;
            let mut cut: Option<bool> = None;
            for (cmd, corners_box) in scratch.lists.opaque.iter().zip(&boxes) {
                let Geometry::Mesh { mesh: id, first, count } = cmd.geometry else { continue };
                let r = cmd.record as usize;
                // Its own record casts, and it is not the fog's layer under a face (it draws the clear texels only).
                if word(&looks.draws, r * 16 + 4) & crate::looks::CASTS == 0 || word(&scratch.records, r * RECORD_BYTES + 84) == CLEAR_TEXELS {
                    continue;
                }
                if corners_box.as_ref().is_some_and(unseen) {
                    continue;
                }
                let Some(m) = self.resources.mesh(id) else { continue };
                let picture = match cmd.texels {
                    Texels::Picture(p) => match self.resources.picture(p) {
                        Some(p) => &p.group,
                        None => continue,
                    },
                    Texels::Finer(f) => match self.resources.finer(f) {
                        Some(f) => &f.group,
                        None => continue,
                    },
                    Texels::WhiteSolid => &self.resources.white_solid.group,
                    Texels::WhiteSeeThrough => &self.resources.white_see_through.group,
                    Texels::Untextured => &self.resources.untextured.group,
                };
                if cut != Some(cmd.cuts) {
                    pass.set_pipeline(&shadows.pipelines[cmd.cuts as usize]);
                    cut = Some(cmd.cuts);
                }
                if texels != Some(cmd.texels) {
                    pass.set_bind_group(1, picture, &[]);
                    texels = Some(cmd.texels);
                }
                if corners != Some(id) {
                    pass.set_vertex_buffer(0, m.corners.slice(..));
                    pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.set_bind_group(2, &m.faces, &[]);
                    corners = Some(id);
                }
                pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1);
            }
        }
    }

    /// The beam's depth picture (gpu::looks `Beam`): the frame's opaque mesh draws that cast, seen from its eye along
    /// its way, those wholly behind it, past its reach or outside its sides left out; then its blocks' ranges.
    fn beam_pass(&self, encoder: &mut wgpu::CommandEncoder, scratch: &Scratch) {
        let (Some(g), Some(group), Some(looks)) = (&self.looks_gpu, &self.scene_group, &scratch.looks) else { return };
        let (Some(shadow_group), Some(beam), Some(frame)) = (&g.shadow_group, &g.beam, &looks.beam) else { return };
        let word = |bytes: &[u8], at: usize| bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let float = |bytes: &[u8], at: usize| f32::from_bits(word(bytes, at));
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let tangent = crate::looks::beam_tangent();
        // A draw's box (none: a bent mesh, or a part with no box: never left out) wholly behind the eye, past the
        // reach, or outside one of the picture's four sides is not seen.
        let unseen = |cmd: &Cmd, eye: [f32; 3]| -> bool {
            let Geometry::Mesh { mesh, first, .. } = cmd.geometry else { return false };
            let r = cmd.record as usize * RECORD_BYTES;
            if word(&scratch.records, r + 76) == 1 {
                return false;
            }
            let Some(m) = self.resources.mesh(mesh) else { return false };
            let Some(part) = m.parts.iter().position(|p| p.first == first) else { return false };
            let Some(b) = m.part_bounds.get(part).copied().flatten() else { return false };
            let row = |i: usize| [float(&scratch.records, r + i * 16), float(&scratch.records, r + i * 16 + 4), float(&scratch.records, r + i * 16 + 8), float(&scratch.records, r + i * 16 + 12)];
            let rows = [row(0), row(1), row(2)];
            let corners: [[f32; 3]; 8] = std::array::from_fn(|k| {
                let p = [b[if k & 1 == 0 { 0 } else { 3 }], b[if k & 2 == 0 { 1 } else { 4 }], b[if k & 4 == 0 { 2 } else { 5 }]];
                std::array::from_fn(|i| rows[i][0] * p[0] + rows[i][1] * p[1] + rows[i][2] * p[2] + rows[i][3] - eye[i])
            });
            let all = |test: &dyn Fn([f32; 3]) -> bool| corners.iter().all(|&p| test(p));
            all(&|p| dot(p, frame.ahead) <= 0.0)
                || all(&|p| dot(p, frame.ahead) > frame.reach)
                || all(&|p| dot(p, frame.right) > tangent * dot(p, frame.ahead))
                || all(&|p| -dot(p, frame.right) > tangent * dot(p, frame.ahead))
                || all(&|p| dot(p, frame.up) > tangent * dot(p, frame.ahead))
                || all(&|p| -dot(p, frame.up) > tangent * dot(p, frame.ahead))
        };
        // The world's picture from the light, then the bearer's from behind him.
        for (which, eye) in [Some(frame.eye), frame.bearer_eye].into_iter().enumerate() {
            let Some(eye) = eye else { continue };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("beam"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &beam.maps[which].map,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    // (The scene's time starts here: `Start::shadowed`.)
                    timestamp_writes: self.timer.as_ref().and_then(|t| t.pass(timing::SCENE)).filter(|_| which == 0).map(|mut t| {
                        t.end_of_pass_write_index = None;
                        t
                    }),
                    occlusion_query_set: None,
                });
                pass.set_bind_group(0, group, &[]);
                pass.set_bind_group(3, shadow_group, &[(which * 256) as u32]);
                let mut corners: Option<MeshId> = None;
                let mut texels: Option<Texels> = None;
                let mut cut: Option<bool> = None;
                for cmd in scratch.lists.opaque.iter() {
                    let Geometry::Mesh { mesh: id, first, count } = cmd.geometry else { continue };
                    let r = cmd.record as usize;
                    // Its own record casts, and it is not the fog's layer under a face (it draws the clear texels only).
                    let flags = word(&looks.draws, r * 16 + 4);
                    // (The world's picture: all that casts but the bearer; the bearer's: him and what he holds alone.)
                    if flags & crate::looks::CASTS == 0 || (flags & crate::looks::BEARER != 0) != (which == 1) || word(&scratch.records, r * RECORD_BYTES + 84) == CLEAR_TEXELS {
                        continue;
                    }
                    if unseen(cmd, eye) {
                        continue;
                    }
                    let Some(m) = self.resources.mesh(id) else { continue };
                    let picture = match cmd.texels {
                        Texels::Picture(p) => match self.resources.picture(p) {
                            Some(p) => &p.group,
                            None => continue,
                        },
                        Texels::Finer(f) => match self.resources.finer(f) {
                            Some(f) => &f.group,
                            None => continue,
                        },
                        Texels::WhiteSolid => &self.resources.white_solid.group,
                        Texels::WhiteSeeThrough => &self.resources.white_see_through.group,
                        Texels::Untextured => &self.resources.untextured.group,
                    };
                    if cut != Some(cmd.cuts) {
                        pass.set_pipeline(&beam.pipelines[cmd.cuts as usize]);
                        cut = Some(cmd.cuts);
                    }
                    if texels != Some(cmd.texels) {
                        pass.set_bind_group(1, picture, &[]);
                        texels = Some(cmd.texels);
                    }
                    if corners != Some(id) {
                        pass.set_vertex_buffer(0, m.corners.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.set_bind_group(2, &m.faces, &[]);
                        corners = Some(id);
                    }
                    pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1);
                }
            }
            beam.ranges_pass(encoder, which);
        }
    }

    /// The grounding's yardstick's places (gpu::looks): each pixel's nearest opaque surface, its place and facing, drawn
    /// by the frame's opaque mesh draws.
    fn reference_places(&mut self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, area: Area) {
        let Some(g) = &mut self.looks_gpu else { return };
        g.places_pipeline(&self.gpu);
        let g = self.looks_gpu.as_ref().expect("made");
        let (Some(r), Some(group), Some(looks_group), Some(pipeline)) = (&g.reference, &self.scene_group, &g.group, &g.places_pipeline) else { return };
        let target = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("reference places"),
            color_attachments: &[target(&r.places), target(&r.facings)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &r.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if area.width < 1.0 || area.height < 1.0 {
            return;
        }
        pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_bind_group(3, looks_group, &[]);
        for cmd in lists.opaque.iter().filter(|c| !c.front) {
            let Geometry::Mesh { mesh: id, first, count } = cmd.geometry else { continue };
            let Some(m) = self.resources.mesh(id) else { continue };
            let picture = match cmd.texels {
                Texels::Picture(p) => match self.resources.picture(p) {
                    Some(p) => &p.group,
                    None => continue,
                },
                Texels::Finer(f) => match self.resources.finer(f) {
                    Some(f) => &f.group,
                    None => continue,
                },
                Texels::WhiteSolid => &self.resources.white_solid.group,
                Texels::WhiteSeeThrough => &self.resources.white_see_through.group,
                Texels::Untextured => &self.resources.untextured.group,
            };
            pass.set_bind_group(1, picture, &[]);
            pass.set_vertex_buffer(0, m.corners.slice(..));
            pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_bind_group(2, &m.faces, &[]);
            if cmd.sides {
                draw_beside(&mut pass, side_cuts(self.side_strips, area), None, |pass| pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1));
            } else {
                pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1);
            }
        }
    }

    /// The order's picture (`Cmd::in_order`): the frame's opaque draws' faces, each pixel the time its last one is drawn in
    /// Version 1's order (scene.wgsl `fs_order`), before the scene's passes read it, where those lights can write
    /// (`at`: `Scratch::order_reach`). Its draws.
    ///
    /// Only that box is cleared (by a draw: `fs_order_clear`) and drawn; the rest of the picture is kept as it is
    /// (loaded, not cleared), never read. A cleared picture is written out whole, every tile of the screen, though only
    /// the box is read (measured on the M5: two thirds of the pass's time).
    fn order_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, area: Area, at: LayersAt, reaches: &dyn Fn(&Cmd) -> bool) -> u32 {
        let (Some(order), Some(pipelines), Some(group)) = (&self.order, self.ordered.made(&Ordered::Order), &self.order_group) else { return 0 };
        let within = match at {
            LayersAt::Nowhere => return 0,
            LayersAt::Within(w) => w,
            LayersAt::Anywhere => [0, 0, order.size[0], order.size[1]],
        };
        if area.width < 1.0 || area.height < 1.0 || within[2] <= within[0] || within[3] <= within[1] {
            return 0;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lights' order"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &order.picture,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &order.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
        pass.set_scissor_rect(within[0], within[1], within[2] - within[0], within[3] - within[1]);
        if let Some(clear) = pipelines.get(&ORDER_CLEAR) {
            pass.set_pipeline(clear);
            pass.draw(0..3, 0..1);
        }
        pass.set_bind_group(0, group, &[]);
        let opaque = canvas::blend_code(Blend::Opaque);
        let (mut set, mut texels, mut corners): (Option<&wgpu::RenderPipeline>, Option<Texels>, Option<Option<MeshId>>) = (None, None, None);
        let mut draws = 0;
        for cmd in lists.opaque.iter().filter(|c| !c.in_order && reaches(c)) {
            let group = match cmd.texels {
                Texels::Picture(id) => self.resources.picture(id).map(|p| &p.group),
                Texels::Finer(f) => self.resources.finer(f).map(|f| &f.group),
                Texels::WhiteSolid => Some(&self.resources.white_solid.group),
                Texels::WhiteSeeThrough => Some(&self.resources.white_see_through.group),
                Texels::Untextured => Some(&self.resources.untextured.group),
            };
            let Some(group) = group else { continue };
            let kind = Kind { blend: opaque, mark: NO_MARK, cuts: cmd.cuts, one_sided: cmd.one_sided, marks_picture: false, no_layer: false };
            let Some(wanted) = pipelines.get(&kind) else { continue };
            if !set.is_some_and(|p| std::ptr::eq(p, wanted)) {
                pass.set_pipeline(wanted);
                set = Some(wanted);
            }
            if texels != Some(cmd.texels) {
                pass.set_bind_group(1, group, &[]);
                texels = Some(cmd.texels);
            }
            match cmd.geometry {
                Geometry::Mesh { mesh, first, count } => {
                    let Some(m) = self.resources.mesh(mesh) else { continue };
                    if corners != Some(Some(mesh)) {
                        pass.set_vertex_buffer(0, m.corners.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.set_bind_group(2, &m.faces, &[]);
                        corners = Some(Some(mesh));
                    }
                    if cmd.sides {
                        let within = [within[0], within[1], within[2] - within[0], within[3] - within[1]];
                        draw_beside(&mut pass, side_cuts(self.side_strips, area), Some(within), |pass| pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1));
                    } else {
                        pass.draw_indexed(first..first + count, 0, cmd.record..cmd.record + 1);
                    }
                }
                Geometry::Items { first, count } => {
                    if corners != Some(None) {
                        pass.set_vertex_buffer(0, self.items.buffer.slice(..));
                        corners = Some(None);
                    }
                    pass.draw(first..first + count, 0..1);
                }
            }
            draws += 1;
        }
        draws
    }

    /// The effects' area (gpu::area), after the Color Look's scene: the light layers' draws mark the pixels they write
    /// something to, after its whole depth; the area is gathered to the game's pixels and grown, and every other pixel
    /// kept out of the area's drawing; the scene is drawn again into the area's picture by the area's view
    /// (`Renderer::view_area`), as the scene's own drawing goes (sky, opaque, marks, blends), on the area alone; then
    /// the area's picture is laid over the Color Look's there. Its draws.
    /// (`marks_set`: the light layers' marking pipelines fitted to the picture, `fit_area_marks`; none: the general ones.)
    #[allow(clippy::too_many_arguments)]
    /// (`ordered`: the pipelines of the game's flat added light models in Version 1's order for the area's drawing and
    /// for its marks, `Ordered`.)
    fn area_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, painting: &Painting, start: &Start, area: Area, look_flags: u8, per: f32, wide: f32, marks_set: Option<&ScenePipelines>, within: Option<[u32; 4]>, ordered: OrderedSets<'_>) -> u32 {
        let (Some(p), Some(group)) = (&self.effects_area.pictures, &self.scene_group_area) else { return 0 };
        let Some(again) = &p.again else { return 0 };
        let t = self.targets();
        let mut draws = self.area_marks_pass(encoder, lists, painting, area, marks_set, ordered.1);
        draws += self.effects_area.gather(&self.gpu, encoder, area, per, wide, start.depth, within);
        let marks_group = self.marks_group(&again.mark);
        let looks = (look_flags != 0)
            .then_some(self.looks_gpu.as_ref())
            .flatten()
            .and_then(|g| g.sets.get(&(look_flags, false)).zip(g.group.as_ref()));
        let into = SceneInto { scene: &again.scene, depth: &again.depth, mark: &again.mark, marks_group: &marks_group, planes: None, looks, group: Some(group), fitted: None, beside: None, ordered: ordered.0, ordered_beside: None };
        let again = Start {
            colour: start.colour,
            depth: start.depth,
            sky: start.sky,
            blurred: start.blurred,
            front: start.front,
            timed: false,
            check: start.check,
            shadowed: false,
            keep_depth: false,
            depth_laid: true,
        };
        draws += self.scene_pass(encoder, lists, &into, area, &again);
        if lists.checks() {
            draws += self.blend_pass(encoder, lists, &into, area, &again);
        }
        draws + self.effects_area.lay(encoder, &t.scene, area)
    }

    /// The light layers' draws mark the pixels they write something to (the effects' area's marks), after the Color
    /// Look's scene and its whole depth. A light layer black everywhere writes nothing above black anywhere, so it is
    /// left out (`Cmd::black`: the same marks, its pixels' colour never worked). By `marks_set` (fitted to the picture,
    /// `fit_area_marks`), else the general pipelines; then the 2D lights' (`canvas_marks`). Its draws.
    fn area_marks_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, painting: &Painting, area: Area, marks_set: Option<&ScenePipelines>, ordered: Option<&HashMap<Kind, wgpu::RenderPipeline>>) -> u32 {
        let (Some(p), Some(scene_group)) = (&self.effects_area.pictures, &self.scene_group) else { return 0 };
        let t = self.targets();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effects' area: marks"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &p.marks,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            // (The Color Look's depth, only read.)
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth, depth_ops: None, stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
        pass.set_bind_group(0, scene_group, &[]);
        let lights = lists.opaque.iter().chain(lists.blends.iter()).filter(|c| c.marks());
        let draws = self.draw_cmds(&mut pass, marks_set.unwrap_or(&self.area_marks), lights, true, None, MarksPicture::None, ordered, area);
        drop(pass);
        draws + self.canvas_marks(encoder, painting, false)
    }

    /// The 2D lights the effects' area takes (`Painting::area_lights`) mark it, after the 3D's marks: each pixel their
    /// added writes put something into, over everything (output.wgsl `fs_canvas_mark`), into the marks picture
    /// (`area_marks_pass`), or into the stencil's own bit where the 3D's marks are made in the scene's own pass
    /// (`stencil`: `layers_marks`). No pass on a frame without one. Its draws.
    fn canvas_marks(&self, encoder: &mut wgpu::CommandEncoder, painting: &Painting, stencil: bool) -> u32 {
        if painting.area_lights.is_empty() {
            return 0;
        }
        let t = self.targets();
        let (marks, pipeline) = match (stencil, &self.effects_area.pictures, &self.canvas_mark_stencil) {
            (true, _, Some(p)) => (None, p),
            (false, Some(pictures), _) => (Some(&pictures.marks), &self.canvas_mark),
            _ => return 0,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effects' area: the 2D lights' marks"),
            color_attachments: &[marks.map(|view| wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })][..usize::from(marks.is_some())],
            depth_stencil_attachment: stencil.then(|| wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: None,
                stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let [w, h] = t.size.map(|v| v as f32);
        pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_stencil_reference(AREA_MARK);
        pass.set_bind_group(1, &t.under_group, &[]);
        pass.set_vertex_buffer(0, self.canvas.buffer.slice(..));
        let mut draws = 0;
        for run in &painting.area_lights {
            let group = match run.source {
                Source::Picture(id) => match self.resources.picture_2d(id) {
                    Some(p) => &p.group,
                    None => continue,
                },
                _ => &self.resources.white_see_through.group,
            };
            pass.set_bind_group(0, group, &[]);
            pass.draw(run.first..run.first + run.count, 0..1);
            draws += 1;
        }
        draws
    }

    /// The effects' area marked for the grade (Effects Fine and Large; gpu::area `mark`), after the Color Look's scene:
    /// the light layers' draws mark the pixels they write something to, and the marks are gathered to the game's
    /// pixels and grown, which the grade reads (`grade_pass`). Nothing is drawn again. Its draws.
    /// (With the marks in a pass of their own: until the pipelines that make them in the scene's own pass are made,
    /// `layers_marks`.)
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn dots_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, painting: &Painting, area: Area, per: f32, wide: f32, marks_set: Option<&ScenePipelines>, within: Option<[u32; 4]>, ordered: Option<&HashMap<Kind, wgpu::RenderPipeline>>) -> u32 {
        let draws = self.area_marks_pass(encoder, lists, painting, area, marks_set, ordered);
        draws + self.effects_area.mark(&self.gpu, encoder, area, per, wide, within, None)
    }

    /// The blends over the scene in `into`, on a frame with a draw only where unmarked (`Lists::checks`), after the scene
    /// pass that wrote the picture's marks: first the marks laid into the stencil under each such draw (each pixel it
    /// covers marked where the last write there left the see-through mark, as the console kept it: the marks picture
    /// read, scene.wgsl `fs_lay`), then the blends, far to near. Every stencil write raises the one mark, so the marks
    /// laid before the first blend are those a draw only where unmarked finds, at every pixel it can draw: the scene's,
    /// the picture's and those of the blends before it. The scene's draws.
    fn blend_pass(&self, encoder: &mut wgpu::CommandEncoder, lists: &Lists, into: &SceneInto<'_>, area: Area, start: &Start) -> u32 {
        let set = self.pipelines_into(start.check, into);
        // (Kept after it for the effects' area, where its marks are made here: `layers_marks`.)
        let kept_after = if into.beside.is_some() { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard };
        let marks = match lists.marked {
            true => wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            false => wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: kept_after },
        };
        let stencil = (self.depth_format == DEPTH_FORMAT).then_some(marks);
        let kept = |view| Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        });
        // (The marks picture is read here, not drawn: its place among the pictures left empty.)
        let mut pictures = vec![kept(into.scene), None];
        pictures.extend(into.planes.into_iter().flatten().map(kept));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blend"),
            color_attachments: &pictures,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: into.depth,
                depth_ops: None,
                stencil_ops: stencil,
            }),
            timestamp_writes: if start.timed { self.timer.as_ref().and_then(|t| t.pass(timing::BLEND)) } else { None },
            occlusion_query_set: None,
        });
        pass.set_viewport(area.x, area.y, area.width, area.height, 0.0, 1.0);
        pass.set_stencil_reference(BLOOD_MARK);
        if into.planes.is_some() {
            pass.set_blend_constant(wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 0.5 });
        }
        let mut draws = 0;
        if let Some(group) = into.group.or(self.scene_group.as_ref()) {
            pass.set_bind_group(0, group, &[]);
            if self.depth_format == DEPTH_FORMAT {
                let once = lists.blends.iter().filter(|c| c.mark == ONCE);
                draws += self.draw_cmds(&mut pass, set, once, start.front, into.looks, MarksPicture::Read(into.marks_group), into.ordered, area);
            }
            draws += self.draw_cmds(&mut pass, set, lists.blends.iter(), start.front, into.looks, MarksPicture::None, into.ordered, area);
            if let Some(marks) = into.beside {
                draws += self.layers_marks(&mut pass, lists, marks, into.ordered_beside, area);
            }
        }
        draws
    }

    /// The scene's pipelines for a drawing into `into`: those fitted to its picture where it has them, else HDR's where
    /// it has HDR's planes.
    fn pipelines_into<'s>(&'s self, check: Check, into: &SceneInto<'s>) -> &'s ScenePipelines {
        if let Some(fitted) = into.fitted {
            return fitted;
        }
        match (&into.planes, &self.hdr_gpu) {
            (Some(_), Some(h)) => &h.scene,
            _ => self.pipelines(check),
        }
    }

    /// The scene's pipelines for a drawing: the picture's own, or a check's (made by `watch`; the picture's without).
    fn pipelines(&self, check: Check) -> &ScenePipelines {
        match (check, &self.check_pipelines) {
            (Check::Shaken, Some(sets)) => &sets[0],
            (Check::Names, Some(sets)) => &sets[1],
            _ => &self.scene_pipelines,
        }
    }

    /// The scene's picture into the graded picture (`fs_grade`; with `dots` the effects' area marked this frame read
    /// beside it: `dots_pass`), then the 2D canvas drawn over it. Before each averaged 2D run the area it covers is
    /// copied aside for it to read (`Run::under`), so the pass is cut there. Its draws.
    /// (`fitted`: the paths the grade's pipeline is fitted to, `fit_grade`; none: the general one. `blank`: what the
    /// grade makes of every pixel of a scene's picture that holds its clear, `draw_as`: the graded picture is cleared to
    /// it, and the scene is not read.)
    fn grade_pass(&self, encoder: &mut wgpu::CommandEncoder, painting: Option<&Painting>, lit: bool, dots: bool, fitted: Option<OutputPaths>, blank: Option<wgpu::Color>) -> u32 {
        let targets = self.targets();
        let dots_group = self.effects_area.grade_group(dots);
        // With HDR: what the 2D leaves of the 3D's light written beside it (all of it at the start), by HDR's pipelines.
        let hdr = self.hdr_gpu.as_ref().filter(|_| lit).and_then(|h| h.planes.as_ref().map(|p| (h, p)));
        let runs = painting.map_or(&[][..], |p| &p.runs[..]);
        // Where the pass is cut: before each averaged run.
        let cuts: Vec<usize> = runs.iter().enumerate().filter(|(_, r)| r.under.is_some()).map(|(i, _)| i).collect();
        let mut draws = 0;
        let mut from = 0;
        for piece in 0..=cuts.len() {
            let to = cuts.get(piece).copied().unwrap_or(runs.len());
            let (first, last) = (piece == 0, piece == cuts.len());
            if !first {
                let [x, y, width, height] = runs[from].under.expect("an averaged run");
                if width > 0 && height > 0 {
                    let origin = wgpu::Origin3d { x, y, z: 0 };
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo { texture: &targets.graded_texture, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                        wgpu::TexelCopyTextureInfo { texture: &targets.under, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    );
                }
            }
            // The pass's time from the first piece's start to the last's end.
            let timed = self.timer.as_ref().and_then(|t| t.pass(timing::GRADE)).filter(|_| first || last).map(|mut t| {
                t.beginning_of_pass_write_index = t.beginning_of_pass_write_index.filter(|_| first);
                t.end_of_pass_write_index = t.end_of_pass_write_index.filter(|_| last);
                t
            });
            let load = if first { wgpu::LoadOp::Clear(blank.unwrap_or(wgpu::Color::BLACK)) } else { wgpu::LoadOp::Load };
            let mut pictures = vec![Some(wgpu::RenderPassColorAttachment {
                view: &targets.graded,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })];
            if let Some((_, planes)) = hdr {
                let all = wgpu::Color { r: 1.0, g: 0.0, b: 0.0, a: 0.0 };
                let load = if first { wgpu::LoadOp::Clear(all) } else { wgpu::LoadOp::Load };
                pictures.push(Some(wgpu::RenderPassColorAttachment {
                    view: &planes.left,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                }));
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("grade"),
                color_attachments: &pictures,
                depth_stencil_attachment: None,
                timestamp_writes: timed,
                occlusion_query_set: None,
            });
            if hdr.is_some() {
                pass.set_blend_constant(wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 0.5 });
            }
            if first && blank.is_none() {
                let general = hdr.map_or(&self.grade_pipeline, |(h, _)| &h.grade);
                pass.set_pipeline(fitted.and_then(|paths| self.fitted_grades.made(&(hdr.is_some(), paths))).unwrap_or(general));
                pass.set_bind_group(0, &targets.grade_group, &[]);
                pass.set_bind_group(1, dots_group, &[]);
                pass.draw(0..3, 0..1);
                draws += 1;
            }
            if let Some(p) = painting {
                let pipelines = hdr.map_or(&self.canvas_pipelines, |(h, _)| &h.canvas);
                draws += self.draw_canvas(&mut pass, p, from..to, pipelines);
            }
            from = to;
        }
        draws
    }

    /// The commands drawn in `pass` (its scene group set), each with its kind's
    /// pipeline from `kinds` (set only when it changes); those the game draws in front of everything only with `front`.
    /// With the marks picture `Read`, each is drawn as the laying of the picture's marks under it (`LAY`), the marks
    /// read in the place of its picture. A light in Version 1's order (`Cmd::in_order`) by its kind's pipeline in
    /// `ordered` (the pass's: `Ordered`).
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn draw_cmds<'c>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        kinds: &ScenePipelines,
        cmds: impl Iterator<Item = &'c Cmd>,
        front: bool,
        looks: Option<(&HashMap<Kind, wgpu::RenderPipeline>, &wgpu::BindGroup)>,
        marks: MarksPicture<'_>,
        ordered: Option<&HashMap<Kind, wgpu::RenderPipeline>>,
        area: Area,
    ) -> u32 {
        // (Widescreen's side strips in this pass's area: where a room shown only in the picture's sides is drawn.)
        let cut = side_cuts(self.side_strips, area);
        // What is set in the pass, so each is set only when it changes.
        let mut set: Option<&wgpu::RenderPipeline> = None;
        let mut looks_group = false;
        let mut texels: Option<Texels> = None;
        let mut corners: Option<Option<MeshId>> = None;
        let mut draws = 0;
        let laid = match marks {
            MarksPicture::Read(group) => {
                pass.set_bind_group(1, group, &[]);
                true
            }
            _ => false,
        };
        let written = matches!(marks, MarksPicture::Written);
        for cmd in cmds.filter(|c| front || !c.front) {
            let group = match cmd.texels {
                Texels::Picture(id) => match self.resources.picture(id) {
                    Some(p) => &p.group,
                    None => continue,
                },
                Texels::Finer(f) => match self.resources.finer(f) {
                    Some(f) => &f.group,
                    None => continue,
                },
                Texels::WhiteSolid => &self.resources.white_solid.group,
                Texels::WhiteSeeThrough => &self.resources.white_see_through.group,
                Texels::Untextured => &self.resources.untextured.group,
            };
            let mesh = match cmd.geometry {
                Geometry::Mesh { mesh, .. } => match self.resources.mesh(mesh) {
                    Some(m) => Some((mesh, m)),
                    None => continue,
                },
                Geometry::Items { .. } => None,
            };
            let mark = if self.depth_format == DEPTH_FORMAT { cmd.mark } else { NO_MARK };
            let (code, mark) = match (laid, cmd.hold) {
                (true, _) => (LAY, RAISE),
                (false, 0) => (canvas::blend_code(cmd.blend), mark),
                (false, hold) => (hold, mark),
            };
            // (A light in Version 1's order by its own pipeline, the looks' when a look is on: `Ordered`.)
            let in_order = ordered.filter(|_| cmd.in_order && !laid).and_then(|o| {
                let kind = kind_of(code, mark, cmd.cuts, cmd.one_sided, written, cmd.layer);
                o.get(&kind).or_else(|| o.get(&Kind { no_layer: false, ..kind }))
            });
            // (A mesh's draw takes the looks' pipeline when a look is on: gpu::looks.)
            let wanted = match (looks, mesh.is_some(), in_order) {
                (Some((_, group)), true, Some(p)) => {
                    if !looks_group {
                        pass.set_bind_group(3, group, &[]);
                        looks_group = true;
                    }
                    p
                }
                (_, _, Some(p)) => p,
                (Some((set, group)), true, None) => {
                    if !looks_group {
                        pass.set_bind_group(3, group, &[]);
                        looks_group = true;
                    }
                    pipeline_of(set, kind_of(code, mark, cmd.cuts, cmd.one_sided, written, cmd.layer))
                }
                _ => kinds.of(code, mark, cmd.cuts, cmd.one_sided, written, cmd.layer),
            };
            if !set.is_some_and(|p| std::ptr::eq(p, wanted)) {
                pass.set_pipeline(wanted);
                set = Some(wanted);
            }
            if !laid && texels != Some(cmd.texels) {
                pass.set_bind_group(1, group, &[]);
                texels = Some(cmd.texels);
            }
            let r = cmd.record;
            match (cmd.geometry, mesh) {
                (Geometry::Mesh { first, count, .. }, Some((id, m))) => {
                    if corners != Some(Some(id)) {
                        pass.set_vertex_buffer(0, m.corners.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.set_bind_group(2, &m.faces, &[]);
                        corners = Some(Some(id));
                    }
                    if cmd.sides {
                        draw_beside(pass, cut, None, |pass| pass.draw_indexed(first..first + count, 0, r..r + 1));
                    } else {
                        pass.draw_indexed(first..first + count, 0, r..r + 1);
                    }
                }
                (Geometry::Items { first, count }, _) => {
                    if corners != Some(None) {
                        pass.set_vertex_buffer(0, self.items.buffer.slice(..));
                        corners = Some(None);
                    }
                    // Each corner names its own record (`EFFECT`).
                    pass.draw(first..first + count, 0..1);
                }
                (Geometry::Mesh { .. }, None) => continue,
            }
            draws += 1;
        }
        draws
    }

    /// The graded picture with the 2D on it laid onto the output, pixel for pixel. Its draws.
    /// (`fitted`: the paths its pipeline is fitted to, `fit_final`; none: the general one.)
    fn final_pass(&self, encoder: &mut wgpu::CommandEncoder, output: &Output<'_>, lit: bool, fitted: Option<OutputPaths>) -> u32 {
        let targets = self.targets();
        let hdr = self.hdr_gpu.as_ref().filter(|_| lit).and_then(|h| h.planes.as_ref().map(|p| (h, p)));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("final"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output.view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.timer.as_ref().and_then(|t| t.pass(timing::FINAL)),
            occlusion_query_set: None,
        });
        let fitted = fitted.and_then(|paths| self.fitted_finals.made(&(output.format, hdr.is_some(), paths)));
        match hdr {
            Some((h, planes)) => {
                pass.set_pipeline(fitted.unwrap_or(&h.finals[&output.format]));
                pass.set_bind_group(1, self.effects_area.grade_group(false), &[]);
                pass.set_bind_group(2, &planes.group, &[]);
            }
            None => pass.set_pipeline(fitted.unwrap_or(&self.finals[&output.format])),
        }
        pass.set_bind_group(0, &targets.final_group, &[]);
        pass.draw(0..3, 0..1);
        1 + self.overlay.draw_readout(&mut pass, output.format, None, [output.width.max(1), output.height.max(1)])
    }

    /// The grade and the final pass as one (output.wgsl `fs_shown`, hdr.wgsl `fs_shown_hdr`), on a picture drawn at the
    /// output's own pixels whose 2D draws nothing: the scene's picture graded (with `dots` the effects' area marked this
    /// frame read beside it: `dots_pass`) into the graded picture, as the grade pass does, and shown on the output as
    /// the final pass shows what it reads back there, with HDR's steps on a picture with HDR (`lit`; the left light as the
    /// grade clears it: nothing of the 2D over the 3D). The graded picture is still written: the motion blur's next step
    /// holds it as the picture last shown. Its draws. (`paths`: the paths its pipeline is fitted to, `fit_shown`.)
    ///
    /// `only` (`screen_alone`): the pixels drawn, the game's screen, on a picture whose bars beside it are as the scene's
    /// pass clears them (black, all fog: nothing drawn there, HDR's planes as cleared). The program makes of such a
    /// pixel black on the output (Black Level and HDR's steps leave black as it is) and, in the graded picture, black
    /// with the scene's fourth value, marked where the base is carried smooth: the two pictures are cleared to those,
    /// so the bars hold what the program would write.
    ///
    /// `plain`: the picture's paths without those only a light layer's pixels take (`OutputPaths::without_layers`), and
    /// where a light layer can change a pixel (`LayersAt`): those pixels are drawn by the picture's program, the rest
    /// by the plain one, which draws a pixel no light layer reaches as the picture's does (it leaves out only the
    /// effects' dots, never marked there, and HDR's light layers' step, whose share is none there).
    ///
    /// `blank`: the scene's picture holds its clear at every pixel and the grade makes the same of each (`draw_as`):
    /// every pixel is then as a bar's, which the clears hold, and nothing is drawn.
    #[allow(clippy::too_many_arguments)]
    fn shown_pass(&self, encoder: &mut wgpu::CommandEncoder, output: &Output<'_>, lit: bool, dots: bool, paths: OutputPaths, only: Option<[u32; 4]>, plain: Option<(OutputPaths, LayersAt)>, blank: bool) -> u32 {
        let targets = self.targets();
        let planes = self.hdr_gpu.as_ref().filter(|_| lit).and_then(|h| h.planes.as_ref());
        let Some(pipeline) = self.fitted_shown.made(&(output.format, planes.is_some(), paths)) else { return 0 };
        let cleared = |view, colour| {
            Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(colour), store: wgpu::StoreOp::Store } })
        };
        let mark = if paths.smooth_base() { crate::picture::SMOOTH_MARK } else { 0.0 };
        let graded_bars = wgpu::Color { a: wgpu::Color::BLACK.a + mark, ..wgpu::Color::BLACK };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shown"),
            color_attachments: &[cleared(output.view, wgpu::Color::BLACK), cleared(&targets.graded, graded_bars)],
            depth_stencil_attachment: None,
            timestamp_writes: self.timer.as_ref().and_then(|t| t.pass(timing::SHOWN)),
            occlusion_query_set: None,
        });
        // (The readout's draw ends the pass, whatever it drew before: `set_readout`.)
        let readout = |pass: &mut wgpu::RenderPass<'_>| self.overlay.draw_readout(pass, output.format, Some(SCENE_FORMAT), [output.width.max(1), output.height.max(1)]);
        if blank {
            return readout(&mut pass);
        }
        pass.set_bind_group(0, &targets.grade_group, &[]);
        pass.set_bind_group(1, self.effects_area.grade_group(dots), &[]);
        if let Some(planes) = planes {
            pass.set_bind_group(2, &planes.group, &[]);
        }
        let by_regions = plain.and_then(|(plain, at)| {
            let layers = match at {
                LayersAt::Nowhere => [0; 4],
                LayersAt::Within(layers) => layers,
                LayersAt::Anywhere => return None,
            };
            Some((self.fitted_shown.made(&(output.format, planes.is_some(), plain))?, layers))
        });
        let Some((plain, layers)) = by_regions else {
            if let Some([x, y, width, height]) = only {
                pass.set_scissor_rect(x, y, width, height);
            }
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
            return 1 + readout(&mut pass);
        };
        let whole = only.map_or([0, 0, targets.size[0], targets.size[1]], |[x, y, width, height]| [x, y, x + width, y + height]);
        let (layered, around) = regions_of(whole, layers);
        let mut draws = 0;
        if let Some([x, y, width, height]) = layered {
            pass.set_pipeline(pipeline);
            pass.set_scissor_rect(x, y, width, height);
            pass.draw(0..3, 0..1);
            draws += 1;
        }
        pass.set_pipeline(plain);
        for [x, y, width, height] in around.into_iter().flatten() {
            pass.set_scissor_rect(x, y, width, height);
            pass.draw(0..3, 0..1);
            draws += 1;
        }
        draws + readout(&mut pass)
    }

    /// The light layers' plane beside the scene cleared, none of their light in it, on a picture whose scene is drawn
    /// without HDR's planes (gpu::hdr `planes_read`), as the scene pass clears it before its draws: the 2D's lights add
    /// theirs onto it (`canvas_lights_pass`), and the final pass reads it. (Its other planes are not read there.)
    fn clear_layer(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(planes) = self.hdr_gpu.as_ref().and_then(|h| h.planes.as_ref()) else { return };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hdr layer cleared"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &planes.layer,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
    }

    /// The 2D canvas's `runs` drawn over the graded picture, over the whole of it whatever the scene's area.
    /// The 2D lights' layer (HDR's): each added 2D draw that is a light (`Canvas::add_light`) drawn once more into the
    /// light layers' picture beside the scene, its share added there and its kind's Glow at the place written over
    /// the one there (hdr.wgsl `fs_canvas_light`: the newest layer's kind is the pixel's, as Version 1's), so the final
    /// pass shows the pixel's share 1 + Glow times as it does the scene's light layers. No pass on a frame without
    /// one. (What a later 2D draw covers of it is taken out with the 3D's light, by `left`.)
    fn canvas_lights_pass(&self, encoder: &mut wgpu::CommandEncoder, painting: &Painting, look: &engine::hdr::Look) -> u32 {
        let Some((hdr, planes)) = self.hdr_gpu.as_ref().and_then(|h| h.planes.as_ref().map(|p| (h, p))) else { return 0 };
        if painting.lights.is_empty() {
            return 0;
        }
        let targets = self.targets();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("2D lights"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &planes.layer,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let [w, h] = targets.size.map(|v| v as f32);
        pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
        pass.set_pipeline(&hdr.canvas_light);
        pass.set_bind_group(1, &targets.under_group, &[]);
        pass.set_vertex_buffer(0, self.canvas.buffer.slice(..));
        let mut draws = 0;
        for run in &painting.lights {
            let group = match run.source {
                Source::Picture(id) => match self.resources.picture_2d(id) {
                    Some(p) => &p.group,
                    None => continue,
                },
                _ => &self.resources.white_see_through.group,
            };
            // The kind's Glow, in thousandths, as the draw's instance number.
            let glow = (look.glow_of(run.kind).max(0.0) * 1000.0).round() as u32;
            pass.set_bind_group(0, group, &[]);
            pass.draw(run.first..run.first + run.count, glow..glow + 1);
            draws += 1;
        }
        draws
    }

    fn draw_canvas(&self, pass: &mut wgpu::RenderPass<'_>, painting: &Painting, runs: std::ops::Range<usize>, pipelines: &[wgpu::RenderPipeline; canvas::PIPELINES]) -> u32 {
        if runs.is_empty() {
            return 0;
        }
        let targets = self.targets();
        let [w, h] = targets.size.map(|v| v as f32);
        pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
        pass.set_bind_group(1, &targets.under_group, &[]);
        let mut draws = 0;
        pass.set_vertex_buffer(0, self.canvas.buffer.slice(..));
        for run in &painting.runs[runs] {
            let group = match run.source {
                Source::Picture(id) => match self.resources.picture_2d(id) {
                    Some(p) => &p.group,
                    None => continue,
                },
                Source::WhiteSolid => &self.resources.white_solid.group,
                Source::WhiteSeeThrough => &self.resources.white_see_through.group,
                Source::View => match self.item_views.picture_group() {
                    Some(g) => g,
                    None => continue,
                },
            };
            pass.set_pipeline(&pipelines[canvas::pipeline_code(run)]);
            pass.set_bind_group(0, group, &[]);
            pass.draw(run.first..run.first + run.count, 0..1);
            draws += 1;
            // A subtracted run held at black where it drew, an added one (or a quarter added) at white, before anything
            // is drawn over it.
            let code = canvas::pipeline_code(run);
            let hold = if code == canvas::blend_code(Blend::Subtract) as usize {
                Some(canvas::HOLD_PIPELINE)
            } else if code == canvas::blend_code(Blend::Add) as usize || code == canvas::blend_code(Blend::AddQuarter) as usize {
                Some(canvas::HOLD_WHITE_PIPELINE)
            } else {
                None
            };
            if let Some(hold) = hold {
                pass.set_pipeline(&pipelines[hold]);
                pass.draw(run.first..run.first + run.count, 0..1);
                draws += 1;
            }
        }
        draws
    }
}

// ---- What a frame names, as draws ----

/// How one part is drawn: its look's blend, how it is lit, its marking, whether it reaches past the game's drawing
/// limit, and the rest of its record (`extra`: a character's fog, the depth bias, whether the game dithers it).
#[derive(Clone, Copy)]
struct How {
    blend: Blend,
    lit: u32,
    mark: u8,
    /// It reaches past the game's drawing limit: its pipeline is the one that cuts (scene.wgsl `colour_of`).
    clipped: bool,
    extra: [f32; 4],
    /// The whole model made see-through or solid by the rules (`scene::Look::whole`); none: as loaded.
    whole: Option<bool>,
    /// Its view depth for the game's drawing order (metres): the game draws far to near, each shape laid over what is
    /// drawn before it, so a see-through draw is laid in this order among the others.
    order: f32,
}

/// Widescreen's cut of a room shown only in the picture's sides (`Cmd::sides`), in a pass drawing into `area`: the two
/// side strips (x, y, width, height in the pass's pixels: left of the game's own screen and right of it, `strips` the
/// screen's two sides as shares of the area's width; a pixel column the screen reaches into is in neither), and the
/// area's own pixels, the scissor put back after it. None with no strips (`Renderer::side_strips`).
fn side_cuts(strips: Option<[f32; 2]>, area: Area) -> Option<([[u32; 4]; 2], [u32; 4])> {
    let [left, right] = strips?;
    // (The screen's sides lie on whole pixels in the picture's own area: the small step keeps a float's error from
    // moving one a pixel.)
    let (x0, x1) = (area.x.floor().max(0.0), (area.x + area.width).ceil().max(0.0));
    let (y0, y1) = (area.y.floor().max(0.0), (area.y + area.height).ceil().max(0.0));
    let l = (area.x + left * area.width + 1e-3).floor().clamp(x0, x1);
    let r = (area.x + right * area.width - 1e-3).ceil().clamp(x0, x1);
    let rect = |a: f32, b: f32| [a as u32, y0 as u32, (b - a).max(0.0) as u32, (y1 - y0).max(0.0) as u32];
    Some(([rect(x0, l), rect(r, x1)], rect(x0, x1)))
}

/// `draw` drawn in each of the side strips of `cut` alone (`side_cuts`; none: not drawn), within the pass's own
/// scissor `within` when it has one (x, y, width, height), which is put back after it (else the area's own pixels).
fn draw_beside(pass: &mut wgpu::RenderPass<'_>, cut: Option<([[u32; 4]; 2], [u32; 4])>, within: Option<[u32; 4]>, draw: impl Fn(&mut wgpu::RenderPass<'_>)) {
    let Some((strips, whole)) = cut else { return };
    let inside = |r: [u32; 4]| match within {
        None => r,
        Some(w) => {
            let (x0, y0) = (r[0].max(w[0]), r[1].max(w[1]));
            let (x1, y1) = ((r[0] + r[2]).min(w[0] + w[2]), (r[1] + r[3]).min(w[1] + w[3]));
            [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
        }
    };
    let mut drawn = false;
    for strip in strips.map(inside) {
        if strip[2] > 0 && strip[3] > 0 {
            pass.set_scissor_rect(strip[0], strip[1], strip[2], strip[3]);
            draw(pass);
            drawn = true;
        }
    }
    let back = within.unwrap_or(whole);
    if drawn && back[2] > 0 && back[3] > 0 {
        pass.set_scissor_rect(back[0], back[1], back[2], back[3]);
    }
}

/// The pixels of a picture of `size` the shown pass draws where the bars beside the game's screen are as the scene's
/// pass clears them (`Renderer::shown_pass`): the game's screen `area`, with the pixels the grade's grey covers past it
/// (x, y, width, height); none where that is the whole picture, or no pixel.
fn screen_alone(area: Area, grey: Option<canvas::Grey>, size: [u32; 2]) -> Option<[u32; 4]> {
    let mut edges = [area.x, area.y, area.x + area.width, area.y + area.height];
    if let Some(g) = grey {
        edges = [edges[0].min(g.area[0]), edges[1].min(g.area[1]), edges[2].max(g.area[2]), edges[3].max(g.area[3])];
    }
    let low = |v: f32, most: u32| (v.floor().max(0.0) as u32).min(most);
    let high = |v: f32, most: u32| (v.ceil().max(0.0) as u32).min(most);
    let (x0, y0, x1, y1) = (low(edges[0], size[0]), low(edges[1], size[1]), high(edges[2], size[0]), high(edges[3], size[1]));
    (x1 > x0 && y1 > y0 && [x0, y0, x1, y1] != [0, 0, size[0], size[1]]).then(|| [x0, y0, x1 - x0, y1 - y0])
}

/// The frame's rooms, models, characters and effects as records and draws (`rows`: the camera's world to view). A
/// room, model or character wholly past the game's drawing limit is left out; drawn for one of the game's pixels
/// (`only`, the game's question), so is a room's or model's part and an effect that cannot reach that pixel.
fn gather(scratch: &mut Scratch, resources: &mut Resources, frame: &Frame, rows: &[[f32; 4]; 3], only: Option<&camera::GamePixel>, flames: &Flames, look: Option<&engine::hdr::Look>) {
    let still = [0u32; 4];
    // HDR's numbers of a thing's draws: a light layer's Glow (the look's; 0 without HDR), and that it is one.
    let light_of = |kind: Option<&str>| kind.map_or([0.0; 4], |k| [look.map_or(0.0, |l| l.glow_of(k)), 1.0, 0.0, 0.0]);
    scratch.light = [0.0; 4];
    scratch.added = frame.added_light.map(|kind| look.map_or(0.0, |l| l.glow_of(kind)));
    // (The kinds of light the effects' area takes, all but those the frame keeps as today: a light of HDR's alone of
    // one marks the area as a light layer does.)
    let (takes_lights, kept) = (scratch.takes_lights, frame.dots_kept_today);
    let takes = move |kind: &str| takes_lights && !kept.contains(&kind);
    scratch.added_taken = frame.added_light.is_some_and(takes);
    scratch.today_texels = frame.today_texels;
    scratch.lights_kept_today = frame.lights_kept_today;
    // (A frame with a light linked in the game's order by its own place: the parts' boxes for the order's picture.)
    scratch.boxing = scratch.lights_in_order && !frame.in_order.is_empty();
    scratch.kept_now = false;
    scratch.sides_now = false;
    for (name, layer) in &frame.picture_layers {
        let id = resources.picture_id(name.as_str(), true);
        scratch.picture_layers.push((id, *layer));
    }
    let fog = &frame.environment.fog;
    scratch.fog_on = lighting::fog_on(fog);
    scratch.fog_layered = fog_layered(scratch.fog_on, fog.colour, lighting::light_of(&frame.lights).is_some());
    // What the game draws (`Fog::drawn_to`): nothing wholly past its limit; what straddles it is cut there at each pixel.
    let limit = fog.drawn_to();
    let past_fog = |world: &Transform, bounds: &[f32; 6]| limit.is_some_and(|w| lighting::nearest_depth(rows, world, bounds) > w);
    let straddles = |world: &Transform, bounds: &[f32; 6]| limit.is_some_and(|w| lighting::farthest_depth(rows, world, bounds) > w);
    let character_past_fog = |character: &engine::scene::Character| {
        let nearest = character.bones.iter().map(|b| camera::in_view(rows, b.translation)[2]).fold(f32::INFINITY, f32::min);
        limit.is_some_and(|w| !character.bones.is_empty() && nearest > w + BODY_REACH)
    };
    // Whether a part, by its box `bounds` placed by `world`, can reach the one pixel drawn (always, in a whole picture).
    let reaches = |world: &Transform, bounds: Option<&[f32; 6]>| match (only, bounds) {
        (None, _) => true,
        (Some(pixel), Some(b)) => pixel.may_cover(rows, camera::box_corners(world, b)),
        (Some(_), None) => false,
    };
    // The view test (the original's own saving, on the lens the picture is drawn with, so a wider picture is tested as
    // wide as it is): a part whose box lies wholly outside the picture is not handed to the card. A part that casts a
    // shadow in this picture stays, on the screen or off it: its shadow can fall on what is seen.
    let view = if only.is_none() { scratch.view } else { None };
    let off_screen = |world: &Transform, bounds: Option<&[f32; 6]>| view.is_some_and(|v| bounds.is_some_and(|b| !v.may_cover(rows, camera::box_corners(world, b))));
    // And the fog's limit by the part's own box, as by the whole mesh's above (the original cut there face by face): a
    // part wholly past it has every pixel cut, so it is not handed over either.
    let unseen = |world: &Transform, bounds: Option<&[f32; 6]>| off_screen(world, bounds) || (view.is_some() && bounds.is_some_and(|b| past_fog(world, b)));
    // Each effect's shape; and how much nearer each thing's faces are drawn over faces of other things lying in their
    // plane (`InPlane`): of everything handed over, whether drawn in this picture or not.
    // The fire's flakes at its look's size, round its foot (`Flames`; the game's own at 100%).
    let fire = flames.of(frame.fire.as_ref().map(|f| f.name));
    let sized = frame.fire.map(|f| (fire, f.foot)).filter(|(look, _)| look.size != 1.0);
    let shapes: Vec<ItemShape> = frame.items.iter().map(|item| item_shape(item, &frame.camera, rows, sized.filter(|_| item.flame))).collect();
    let in_plane = InPlane::of(resources, frame, &shapes, &mut scratch.sheets, &mut scratch.placed, &mut scratch.in_plane);
    for (r, room) in frame.rooms.iter().enumerate() {
        // (A room shown only in the picture's sides, or one that mends a hole in the set, is ours, not the game's: no
        // part of the game's question about a pixel of its screen.)
        let beside = frame.beside.contains(&room.id);
        let ours = beside || frame.mended.contains(&room.id);
        if ours && only.is_some() {
            continue;
        }
        let id = resources.mesh_id(room.mesh.as_str(), true);
        scratch.name(Thing::Room, room.id.0, Some(id), 0);
        let Some(mesh) = resources.mesh(id) else {
            scratch.left_out += 1;
            scratch.left(if resources.no_mesh(id) { Why::NoMesh } else { Why::MeshNotIn });
            continue;
        };
        if past_fog(&room.world, &mesh.bounds) {
            scratch.fogged_out += 1;
            scratch.left(Why::PastTheFog);
            continue;
        }
        let colour = [1.0, 1.0, 1.0, AVERAGE_SHARE];
        if let Some(l) = &mut scratch.looks {
            // (By the beam the rooms cast nothing: only characters and objects cast live, the world's light is fixed,
            // as Silent Hill 2 and 3.)
            // (Nor does a room shown only in the picture's sides: it is cut on the screen, not from the light.)
            let casts = if l.beam.is_some() || ours { 0 } else { crate::looks::CASTS };
            l.now = [l.rooms.get(r).copied().unwrap_or(crate::looks::NO_PLACES), casts, 0, 0];
        }
        let how = How { blend: Blend::Opaque, lit: SURFACE, mark: NO_MARK, clipped: straddles(&room.world, &mesh.bounds), extra: [0.0, 0.0, 0.0, in_plane.sheets_of(Handed::Room, r, 0)], whole: None, order: centre_depth(rows, &room.world, &mesh.bounds) };
        scratch.kept_now = scratch.lights_kept_today.contains(&room.mesh.as_str());
        scratch.sides_now = beside;
        let parts = mesh.parts.iter().enumerate().filter(|(_, p)| room.groups.contains(&p.group));
        let casts = scratch.looks.as_ref().is_some_and(|l| l.now[1] & crate::looks::CASTS != 0);
        for (i, part) in parts.filter(|&(i, _)| reaches(&room.world, mesh.part_bounds[i].as_ref()) && (casts || !unseen(&room.world, mesh.part_bounds[i].as_ref()))) {
            let geometry = Geometry::Mesh { mesh: id, first: part.first, count: part.count };
            let material = mesh.materials.get(part.material as usize);
            scratch.name(Thing::Room, room.id.0, Some(id), i as u32);
            scratch.order_now = [part.behind as f32, FARTHEST, LINKED_ROOM, 0.0];
            let (lights, in_order) = (scratch.light_records, scratch.in_order_draws);
            let bounds = mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds);
            scratch.box_now = order_box(scratch.boxing, rows, &room.world, bounds, LINKED_ROOM - part.behind as f32);
            // (The cutting program only for a part that itself reaches past the limit: the others have no pixel to cut.)
            let how = How { clipped: how.clipped && straddles(&room.world, bounds), ..how };
            add_part(scratch, resources, (mesh, i), geometry, material, how, |s, texels, extra| {
                s.record(rows_of(&room.world), colour, still, texels, extra)
            });
            scratch.box_now = ANY_BOX;
            // (Where a light layer's draws can write: inside the part's box; and a light's in Version 1's order.)
            if scratch.light_records != lights {
                scratch.layers_reach = scratch.layers_reach.with(rows, camera::box_corners(&room.world, mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds)));
            }
            if scratch.in_order_draws != in_order {
                scratch.order_reach = scratch.order_reach.with(rows, camera::box_corners(&room.world, mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds)));
                scratch.order_floor = scratch.order_floor.min(earliest(LINKED_ROOM - part.behind as f32, lighting::farthest_depth(rows, &room.world, bounds)));
                scratch.floored += scratch.in_order_draws - in_order;
            }
        }
        scratch.sides_now = false;
    }
    for (m, model) in frame.models.iter().enumerate() {
        let id = resources.mesh_id(model.mesh.as_str(), true);
        scratch.name(Thing::Model, model.id.0, Some(id), 0);
        let Some(mesh) = resources.mesh(id) else {
            scratch.left_out += 1;
            scratch.left(if resources.no_mesh(id) { Why::NoMesh } else { Why::MeshNotIn });
            continue;
        };
        if past_fog(&model.world, &mesh.bounds) {
            scratch.fogged_out += 1;
            scratch.left(Why::PastTheFog);
            continue;
        }
        let f = model.look.fade;
        let dither = model.look.dither as u8 as f32;
        scratch.light = light_of(model.look.light);
        scratch.light[2] = model.look.with_character as u8 as f32;
        if let Some(l) = &mut scratch.looks {
            // (A light the game draws as its own layer casts nothing.)
            let casts = if model.look.light.is_some() { 0 } else { crate::looks::CASTS };
            // (What the light's bearer holds casts as his arms do, and only when they cast: `looks.shadows.harry`; by
            // the beam, from behind him.)
            let held = l.carried.is_some_and(|c| c.held == model.id);
            let casts = match (held, l.beam.is_some(), l.bearer_casts) {
                (false, _, _) => casts,
                (true, true, true) => casts | crate::looks::BEARER,
                (true, true, false) => crate::looks::BEARER,
                (true, false, true) => casts | crate::looks::FRONT_ONLY | crate::looks::BEARER,
                (true, false, false) => crate::looks::BEARER,
            };
            l.now = [l.models.get(m).copied().unwrap_or(crate::looks::NO_PLACES), casts | ((m as u32 + 1) << 8), 0, 0];
        }
        scratch.kept_now = scratch.lights_kept_today.contains(&model.mesh.as_str());
        let how = How { blend: model.look.blend, lit: SURFACE, mark: NO_MARK, clipped: straddles(&model.world, &mesh.bounds), extra: [0.0, 0.0, dither, in_plane.sheets_of(Handed::Model, m, 0)], whole: model.look.whole, order: centre_depth(rows, &model.world, &mesh.bounds) };
        let casts = scratch.looks.as_ref().is_some_and(|l| l.now[1] & crate::looks::CASTS != 0);
        for (i, part) in mesh.parts.iter().enumerate().filter(|&(i, _)| reaches(&model.world, mesh.part_bounds[i].as_ref()) && (casts || !unseen(&model.world, mesh.part_bounds[i].as_ref()))) {
            let geometry = Geometry::Mesh { mesh: id, first: part.first, count: part.count };
            let material = mesh.materials.get(part.material as usize);
            scratch.name(Thing::Model, model.id.0, Some(id), i as u32);
            scratch.order_now = [part.behind as f32, FARTHEST, LINKED_OBJECT, 0.0];
            let (lights, in_order) = (scratch.light_records, scratch.in_order_draws);
            let bounds = mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds);
            scratch.box_now = order_box(scratch.boxing, rows, &model.world, bounds, LINKED_OBJECT - part.behind as f32);
            let how = How { clipped: how.clipped && straddles(&model.world, bounds), ..how };
            add_part(scratch, resources, (mesh, i), geometry, material, how, |s, texels, extra| {
                s.record(rows_of(&model.world), [f, f, f, AVERAGE_SHARE], still, texels, extra)
            });
            scratch.box_now = ANY_BOX;
            if scratch.light_records != lights {
                scratch.layers_reach = scratch.layers_reach.with(rows, camera::box_corners(&model.world, mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds)));
            }
            if scratch.in_order_draws != in_order {
                scratch.order_reach = scratch.order_reach.with(rows, camera::box_corners(&model.world, mesh.part_bounds[i].as_ref().unwrap_or(&mesh.bounds)));
                scratch.order_floor = scratch.order_floor.min(earliest(LINKED_OBJECT - part.behind as f32, lighting::farthest_depth(rows, &model.world, bounds)));
                scratch.floored += scratch.in_order_draws - in_order;
            }
        }
    }
    for (c, character) in frame.characters.iter().enumerate() {
        // Wholly past the game's drawing limit (every bone a body's reach past it): not drawn.
        if character_past_fog(character) {
            scratch.fogged_out += 1;
            scratch.name(Thing::Character, character.id.0, None, 0);
            scratch.left(Why::PastTheFog);
            continue;
        }
        // (A character's drawing: Steady 3D's Moving Only.)
        scratch.light = [0.0, 0.0, 1.0, 0.0];
        if let Some(l) = &mut scratch.looks {
            // (The light's bearer, by the beam: all of him casts from behind him with `looks.shadows.harry`, else
            // nothing; by the cube: his arms alone, and only with `looks.shadows.harry`: his body never, the light at
            // his chest as a real chest light.)
            l.now = match l.carried.filter(|c| c.by == character.id) {
                Some(_) if l.beam.is_some() => [crate::looks::NO_PLACES, crate::looks::BEARER | if l.bearer_casts { crate::looks::CASTS } else { 0 }, 0, 0],
                Some(_) if !l.bearer_casts => [crate::looks::NO_PLACES, crate::looks::BEARER, 0, 0],
                Some(c) => [
                    crate::looks::NO_PLACES,
                    crate::looks::CASTS | crate::looks::BY_BONES | crate::looks::FRONT_ONLY | crate::looks::BEARER,
                    c.casting_bones as u32,
                    (c.casting_bones >> 32) as u32,
                ],
                None => [crate::looks::NO_PLACES, crate::looks::CASTS, 0, 0],
            };
        }
        let base = (scratch.bones.len() / BONE_BYTES) as u32;
        for bone in &character.bones {
            for v in rows_of(bone).iter().flatten() {
                scratch.bones.extend_from_slice(&v.to_le_bytes());
            }
        }
        let f = character.look.fade;
        let fogged = lighting::character_fog(rows, fog, character);
        let dither = character.look.dither as u8 as f32;
        let mut how = How { blend: character.look.blend, lit: CHARACTER, mark: NO_MARK, clipped: false, extra: [fogged, 0.0, dither, 0.0], whole: character.look.whole, order: 0.0 };
        for (k, on) in character.meshes.iter().enumerate() {
            how.extra[3] = in_plane.sheets_of(Handed::Character, c, k);
            if on.bone as usize >= character.bones.len() {
                continue;
            }
            let id = resources.mesh_id(on.mesh.as_str(), true);
            scratch.name(Thing::Character, character.id.0, Some(id), 0);
            let Some(mesh) = resources.mesh(id) else {
                scratch.left_out += 1;
                scratch.left(if resources.no_mesh(id) { Why::NoMesh } else { Why::MeshNotIn });
                continue;
            };
            let bones = [base, on.bone as u32, mesh.own_bones as u32, 1];
            // (A part is laid in the game's order by its bone's place.)
            how.order = camera::in_view(rows, character.bones[on.bone as usize].translation)[2];
            // The character's own fade; the fog fades each part's light in the light's own sum (scene.wgsl
            // `character_light`, `part_fade`), and the fog's colour is then laid over by the character's one amount
            // (`fogged`).
            let lit = f;
            scratch.kept_now = scratch.lights_kept_today.contains(&on.mesh.as_str());
            for (i, part) in mesh.parts.iter().enumerate() {
                let geometry = Geometry::Mesh { mesh: id, first: part.first, count: part.count };
                let material = mesh.materials.get(part.material as usize);
                scratch.name(Thing::Character, character.id.0, Some(id), i as u32);
                scratch.order_now = [part.behind as f32, AVERAGE, LINKED_CHARACTER, 0.0];
                // (A bent mesh's world rows are unused.)
                let (lights, in_order) = (scratch.light_records, scratch.in_order_draws);
                add_part(scratch, resources, (mesh, i), geometry, material, how, |s, texels, extra| {
                    s.record([[0.0; 4]; 3], [lit, lit, lit, AVERAGE_SHARE], bones, texels, extra)
                });
                // (A light layer on a bent mesh: its bones place it, no box of its own; a light in order alike.)
                if scratch.light_records != lights {
                    scratch.layers_reach = Reach::All;
                }
                if scratch.in_order_draws != in_order {
                    scratch.order_reach = Reach::All;
                    scratch.order_floor = f32::NEG_INFINITY;
                    scratch.floored += scratch.in_order_draws - in_order;
                }
            }
        }
    }
    if let Some(l) = &mut scratch.looks {
        l.now = [crate::looks::NO_PLACES, 0, 0, 0];
    }
    // (The items that are lights of HDR's alone, in the items' order: `Frame::hand_light`.)
    let mut alone = frame.lights_alone.iter().peekable();
    let mut in_order = frame.in_order.iter().peekable();
    for (e, (item, shape)) in frame.items.iter().zip(&shapes).enumerate() {
        let over = if item.flame { fire.over_figure } else { 0.0 };
        scratch.light = light_of(item.light);
        while alone.next_if(|(i, _)| *i < e).is_some() {}
        if let Some((_, kind)) = alone.next_if(|(i, _)| *i == e) {
            let area = if takes(kind) { 1.0 } else { scratch.light[1] };
            scratch.light = [look.map_or(0.0, |l| l.glow_of(kind)), area, 0.0, 1.0];
        }
        let lifted = ItemShape { corners: shape.corners.map(|p| add3(p, in_plane.lifts[e])), ..*shape };
        scratch.kept_now = false;
        scratch.order_now = [0.0, FARTHEST, LINKED_EFFECT, 0.0];
        // (An item the game links at a place of Version 1's order, `Frame::hand_item_in_order`, drawn in that order as the
        // flat added light models are: at a fixed place (`Item::ordered_at`: the ending's spark glow, linked row by row
        // among the floor's faces), the order's picture then drawn everywhere; at its own depth, linked after the frame's
        // drawing (the flare's hidden halo and core), first among faces at its place, the order's picture drawn where it
        // can write, its corners' box.)
        while in_order.next_if(|&&i| i < e).is_some() {}
        scratch.in_order_now = scratch.lights_in_order && in_order.next_if(|&&i| i == e).is_some();
        if scratch.in_order_now {
            scratch.in_order_draws += 1;
            scratch.floored += 1;
            if item.ordered_at.is_some() {
                scratch.order_reach = Reach::All;
                scratch.order_floor = f32::NEG_INFINITY;
            } else {
                scratch.order_now[2] = LINKED_LAST;
                scratch.order_reach = scratch.order_reach.with(rows, lifted.corners);
                // (Its corners at their own depth less its bias, its record's extra y, `add_item`; scene.wgsl `vs_scene`.)
                let far = lifted.corners.iter().map(|&c| camera::in_view(rows, c)[2]).fold(f32::NEG_INFINITY, f32::max);
                scratch.order_floor = scratch.order_floor.min(earliest(LINKED_LAST, far - (item.nearer + in_plane.items[e] + over)));
            }
        }
        let lights = scratch.light_records;
        add_item(scratch, resources, item, &lifted, in_plane.items[e] + over, rows, only);
        scratch.in_order_now = false;
        if scratch.light_records != lights {
            scratch.layers_reach = scratch.layers_reach.with(rows, lifted.corners);
        }
    }
    // The see-through draws far to near, as the game draws them, each laid over what the ones before it left (an
    // averaged shape halves what is drawn before it, never what comes after; an add behind it is halved with the
    // rest): what the game draws at a fixed place of its order at that place's depth, the rest at their own. Draws at
    // the same depth (a thing's passes, a hold after its blend) keep the game's order.
    let at = |c: &Cmd| if c.place > 0.0 { c.place } else { c.order };
    scratch.lists.blends.sort_by(|a, b| at(b).total_cmp(&at(a)));
    // Where a draw draws only where unmarked, a see-through texel blended before it marks its pixel as every write of
    // one does (its picture's see-through mark: Version 1 keeps it), so it is marked in the stencil as it draws.
    if scratch.lists.checks() {
        for c in scratch.lists.blends.iter_mut().filter(|c| c.mark == NO_MARK && c.hold == 0 && matches!(c.texels, Texels::Picture(_) | Texels::Finer(_))) {
            c.mark = RAISE;
        }
    }
    hold_in_range(&mut scratch.lists.blends, &mut scratch.held);
    // The light layers black everywhere (each by its own record, before the effects are joined: `lay_out_items`).
    let Scratch { lists, records, .. } = scratch;
    for c in lists.opaque.iter_mut().chain(lists.blends.iter_mut()).filter(|c| c.light) {
        c.black = black_everywhere(records, c.record);
    }
    scratch.light = [0.0; 4];
}

/// Whether the draw of record `r` (in `records`) writes black at every pixel: its colour is black (0, 0, 0) and it is lit
/// by that colour alone (an effect as handed, or flat: no light and no fog of the place added; not a fog's second
/// write). Every corner's light is then 0 (scene.wgsl `game_corner`: the colour times the corner's shade; the hair over
/// it, `seen_corner`, floored away at the pixel), so every pixel's colour is 0 (its texel times 0), and every write of
/// it, by any of the picture's rules, black (`written`, `laid_on`: the console's cut of 0 plus a dot under 8 is 0; the
/// jitter moves a 0 by nothing).
fn black_everywhere(records: &[u8], r: u32) -> bool {
    let at = r as usize * RECORD_BYTES;
    let word = |i: usize| records.get(at + i..at + i + 4).map_or(1, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let colour_black = (0..3).all(|k| f32::from_bits(word(48 + 4 * k)) == 0.0);
    let (which, lit) = (word(84), word(92));
    colour_black && matches!(lit, AS_HANDED | FLAT) && which != CLEAR_TEXELS
}

/// A face's stack step (scene.wgsl `STACK_STEP`, metres).
const STACK_STEP: f32 = 0.001;

/// How far back an effect's faces stand in the game's drawing order (`MeshPart::behind`): none. The game links an
/// effect at its own depth, moved by that effect's own rule only (Version 1's gfx/fx: `Item::nearer` here), where a
/// mesh's face goes its layer's steps farther (gfx/mesh.rs, its layers' places).
const EFFECT_BEHIND: u8 = 0;

/// The game's drawing order where the card's depth cannot tell faces apart. The game draws far to near with no depth,
/// by each face's depth plus its layer's steps (`MeshPart::behind`); at one place in that order the face of the thing
/// handed over first is drawn last and seen (each face is linked in front of those already there: Version 1's
/// gfx/mesh.rs, its layers' places, `entry`). Where faces lie in one plane the card's depth tells them apart only by
/// rounding, pixel by pixel and frame by frame, so that order decides: of two faces in one plane the one of the nearer
/// layer, and of one layer the one of the thing handed over first (`Frame::handed`). Within one mesh the stacks hold
/// it (`Mesh::stacks`, a stack's step each); between things it is the same rule a level up: where a mesh's faces lie
/// in one plane with another thing's faces that the game draws before them, that mesh's faces in that plane (its
/// sheet, `resources::Flat::sheet`) are drawn a stack's step over the highest stack of those, as one more face of the
/// stack. Nothing else moves: not the mesh's faces in any other plane, nor a thing lying in no other thing's plane;
/// and whether two things lie in one plane is a matter of their shapes alone, so the order holds whatever else comes
/// into the picture or leaves it.
struct InPlane {
    /// Each room's, model's and character mesh's `Draw::extra.w` (its sheets' moves in `Scratch::sheets`, 0 none), by
    /// kind (`kind_number`) and place in its list (a character's meshes in turn).
    owners: [Vec<f32>; 3],
    /// Where each character's meshes begin in `owners[2]`.
    character_meshes: Vec<usize>,
    /// How much nearer each item is drawn (metres).
    items: Vec<f32>,
    /// How far each item is moved onto the face it lies on (world metres; `lying_on`), none where it lies on none.
    lifts: Vec<[f32; 3]>,
}

/// A mesh's plane placed in the world: its way, offset and box, and its patches (`resources::Patch`) with their boxes
/// in the world. The patches' boxes are read only where the plane meets another (`meet`, `lying_on`), and most planes
/// meet none: so each is worked out from the placing (`rows`) when first asked (`patches`), once for the placing.
#[derive(Default)]
struct PlacedFlat {
    normal: [f32; 3],
    offset: f32,
    bounds: [f32; 6],
    /// The placing as rows (`rows_of`), its patches' boxes worked out by.
    rows: [[f32; 4]; 3],
    /// The patches, each with its box in the world once worked out (`boxed`; before, its box in the mesh).
    patches: Vec<(resources::Patch, Cell<[f32; 6]>)>,
    boxed: Cell<bool>,
    /// Its sheets' patches of a farther place under those of a nearer (`resources::Flat::layered`).
    layered: Vec<(u32, u32, u32)>,
}

impl PlacedFlat {
    fn of(flat: &resources::Flat, world: &Transform) -> PlacedFlat {
        let mut placed = PlacedFlat::default();
        placed.place(flat, world);
        placed
    }

    /// This plane made `flat` placed by `world` (its patches' room reused), its patches' boxes left to be worked out.
    fn place(&mut self, flat: &resources::Flat, world: &Transform) {
        (self.normal, self.offset) = world_plane(world, flat.normal, flat.offset);
        self.rows = rows_of(world);
        self.patches.clear();
        self.patches.extend(flat.patches.iter().map(|p| (*p, Cell::new(p.bounds))));
        self.layered.clear();
        self.layered.extend_from_slice(&flat.layered);
        self.boxed.set(false);
        self.bounds = rows_box(&self.rows, &flat.bounds);
    }

    /// This plane made one patch of its own, its box `bounds` already in the world.
    fn place_one(&mut self, normal: [f32; 3], offset: f32, patch: resources::Patch) {
        (self.normal, self.offset, self.bounds) = (normal, offset, patch.bounds);
        self.patches.clear();
        self.patches.push((patch, Cell::new(patch.bounds)));
        self.layered.clear();
        self.boxed.set(true);
    }

    /// The patches with their boxes in the world, worked out at the first ask.
    fn patches(&self) -> &[(resources::Patch, Cell<[f32; 6]>)] {
        if !self.boxed.get() {
            for (_, b) in &self.patches {
                b.set(rows_box(&self.rows, &b.get()));
            }
            self.boxed.set(true);
        }
        &self.patches
    }
}

/// `InPlane`'s working room for the moving things, kept from picture to picture (each picture fills it anew; nothing
/// in it carries over): the models', characters' and items' planes placed in the world (the first `count`, each with
/// its place in the hand-over and the unit its sheets begin at), those planes by cell and the items' planes that may
/// lie in another's by cell (`fill_cells`), those items' planes, the order's steps and the patches' boxes `meet`
/// sweeps.
#[derive(Default)]
struct InPlaneWork {
    moving: Vec<(usize, usize, PlacedFlat)>,
    count: usize,
    cells: Cells<Vec<usize>>,
    by_items: Cells<Vec<usize>>,
    candidates: Vec<(usize, usize, [f32; 3], f32, [f32; 6])>,
    over: Vec<Order>,
    boxes: [Vec<(usize, [f32; 6])>; 2],
}

impl InPlaneWork {
    /// The next moving plane, its room reused: its place in the hand-over, its unit, and the plane to fill.
    fn next(&mut self, rank: usize, first: usize) -> &mut PlacedFlat {
        if self.count == self.moving.len() {
            self.moving.push((rank, first, PlacedFlat::default()));
        }
        let entry = &mut self.moving[self.count];
        self.count += 1;
        (entry.0, entry.1) = (rank, first);
        &mut entry.2
    }
}

/// `cells` made the planes' cells (`resources::plane_key`; the i-th key the i-th plane's): each cell's list of planes
/// emptied and filled anew in the planes' order, its room kept from the last picture; a cell no plane lay in at the
/// last fill let go, so the map holds only the cells in use of late. A cell's list may be kept empty (`in_cell`).
fn fill_cells(cells: &mut Cells<Vec<usize>>, keys: impl Iterator<Item = [i32; 4]>) {
    cells.retain(|_, list| {
        let used = !list.is_empty();
        list.clear();
        used
    });
    for (i, key) in keys.enumerate() {
        cells.entry(key).or_default().push(i);
    }
}

/// The planes in `cell` (none: no list, or a list kept empty).
fn in_cell<'a>(cells: &'a Cells<Vec<usize>>, cell: &[i32; 4]) -> &'a [usize] {
    cells.get(cell).map_or(&[][..], Vec::as_slice)
}

/// The rooms handed over and what they give the order, kept while the same rooms are handed over in the same places
/// (each frame does only what changed): each room's mesh, place and sheet count; their planes placed in the world, each
/// with its room and the unit its sheets begin at; those planes by cell; and the order among the rooms' own faces.
#[derive(Default)]
struct Placed {
    rooms: Vec<(MeshId, [u32; 12], u32)>,
    flats: Vec<(usize, usize, PlacedFlat)>,
    cells: Cells<Vec<usize>>,
    over: Vec<Order>,
}

/// One of the order's steps: (the unit under, the unit over it, how many stack steps over, whether by their layers).
type Order = (usize, usize, u32, bool);

/// A plane of a thing's faces in the world: its thing's place in the hand-over, the unit its sheets begin at, and the
/// plane.
struct WorldFlat<'a> {
    handed: usize,
    first: usize,
    flat: &'a PlacedFlat,
}

/// A plane's cell (`resources::plane_key`) hashed by multiplying its words in (the std hash's resistance to chosen keys
/// is not needed for a frame's planes, and its cost was most of `InPlane`'s).
#[derive(Default)]
struct CellHasher(u64);

impl std::hash::Hasher for CellHasher {
    fn finish(&self) -> u64 {
        // The high words folded into the low bits the table picks its slot by.
        let h = (self.0 ^ (self.0 >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^ (h >> 29)
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u64(u64::from(v as u32));
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type Cells<V> = HashMap<[i32; 4], V, std::hash::BuildHasherDefault<CellHasher>>;

/// The cells a plane may share with another: its own and the two beside it in offset.
fn cells_near(normal: [f32; 3], offset: f32) -> [[i32; 4]; 3] {
    let k = resources::plane_key(normal, offset);
    [-1, 0, 1].map(|d| [k[0], k[1], k[2], k[3] + d])
}

/// A kind of thing as `InPlane` numbers it.
fn kind_number(kind: Handed) -> usize {
    match kind {
        Handed::Room => 0,
        Handed::Model => 1,
        Handed::Character => 2,
        Handed::Item => 3,
    }
}

impl InPlane {
    /// The frame's order among faces in one plane, each moved sheet's move written into `sheets` (metres); the rooms'
    /// part kept in `placed` while the rooms stay.
    fn of(resources: &mut Resources, frame: &Frame, shapes: &[ItemShape], sheets: &mut Vec<u8>, placed: &mut Placed, work: &mut InPlaneWork) -> InPlane {
        // Each thing's place in the hand-over (`Frame::handed`); a thing put in its list without it, after all of them.
        let lengths = [frame.rooms.len(), frame.models.len(), frame.characters.len(), frame.items.len()];
        let mut handed: [Vec<usize>; 4] = std::array::from_fn(|k| Vec::with_capacity(lengths[k]));
        for (n, &kind) in frame.handed.iter().enumerate() {
            handed[kind_number(kind)].push(n);
        }
        let mut after = frame.handed.len();
        for kind in [Handed::Character, Handed::Item, Handed::Model, Handed::Room] {
            let k = kind_number(kind);
            while handed[k].len() < lengths[k] {
                handed[k].push(after);
                after += 1;
            }
        }
        let ids: [Vec<MeshId>; 3] = [
            frame.rooms.iter().map(|r| resources.mesh_id(r.mesh.as_str(), true)).collect(),
            frame.models.iter().map(|m| resources.mesh_id(m.mesh.as_str(), true)).collect(),
            frame.characters.iter().flat_map(|c| c.meshes.iter()).map(|m| resources.mesh_id(m.mesh.as_str(), true)).collect(),
        ];
        let resources = &*resources;
        // The units moved as one (a mesh's sheet, an item): the rooms' first, as `placed` keeps them.
        let mut units = 0usize;
        let mut firsts: [Vec<(usize, u32)>; 3] = Default::default();
        let sheets_of = |units: &mut usize, id: MeshId| -> (usize, u32) {
            let count = resources.mesh(id).map_or(0, |m| m.sheets);
            *units += count as usize;
            (*units - count as usize, count)
        };
        for &id in &ids[0] {
            firsts[0].push(sheets_of(&mut units, id));
        }
        let rooms: Vec<(MeshId, [u32; 12], u32)> = frame
            .rooms
            .iter()
            .zip(&ids[0])
            .zip(&firsts[0])
            .map(|((r, &id), &(_, count))| {
                let mut bits = [0u32; 12];
                for (k, v) in r.world.rotation.iter().flatten().chain(&r.world.translation).enumerate() {
                    bits[k] = v.to_bits();
                }
                (id, bits, count)
            })
            .collect();
        if rooms != placed.rooms {
            placed.flats.clear();
            placed.cells.clear();
            placed.over.clear();
            for (r, room) in frame.rooms.iter().enumerate() {
                for f in resources.mesh(ids[0][r]).map_or(&[][..], |m| m.flats.as_slice()) {
                    placed.flats.push((r, firsts[0][r].0, PlacedFlat::of(f, &room.world)));
                }
            }
            for (i, (_, _, f)) in placed.flats.iter().enumerate() {
                placed.cells.entry(resources::plane_key(f.normal, f.offset)).or_default().push(i);
            }
            let mut boxes = Default::default();
            for (i, (r, first, f)) in placed.flats.iter().enumerate() {
                let a = WorldFlat { handed: handed[0][*r], first: *first, flat: f };
                for cell in cells_near(f.normal, f.offset) {
                    for &j in placed.cells.get(&cell).map_or(&[][..], |v| v.as_slice()) {
                        let (s, first, g) = &placed.flats[j];
                        if j > i && s != r {
                            meet(&a, &WorldFlat { handed: handed[0][*s], first: *first, flat: g }, &mut boxes, &mut placed.over);
                        }
                    }
                }
            }
            placed.rooms = rooms;
        }
        // The models, characters and items placed for this picture.
        work.count = 0;
        for (n, model) in frame.models.iter().enumerate() {
            let first = sheets_of(&mut units, ids[1][n]);
            firsts[1].push(first);
            for f in resources.mesh(ids[1][n]).map_or(&[][..], |m| m.flats.as_slice()) {
                work.next(handed[1][n], first.0).place(f, &model.world);
            }
        }
        let models_end = work.count;
        let mut character_meshes = Vec::with_capacity(frame.characters.len());
        let mut k = 0;
        for (c, character) in frame.characters.iter().enumerate() {
            character_meshes.push(firsts[2].len());
            for on in &character.meshes {
                let first = sheets_of(&mut units, ids[2][k]);
                firsts[2].push(first);
                if let Some(mesh) = resources.mesh(ids[2][k]) {
                    // A part's faces are placed by its bone, or a bent part's by each corner's own (scene.wgsl
                    // `system_of`).
                    for f in &mesh.flats {
                        let bone = usize::from(if mesh.own_bones { f.bone } else { on.bone });
                        if let Some(world) = character.bones.get(bone) {
                            work.next(handed[2][c], first.0).place(f, world);
                        }
                    }
                }
                k += 1;
            }
        }
        // The items' planes: an item is placed only where its plane is a mesh's or another item's (a snowflake facing
        // the camera lies in none, a ring on the ground in the ground's).
        let mut item_units: Vec<usize> = Vec::with_capacity(frame.items.len());
        let mut lifts: Vec<[f32; 3]> = Vec::with_capacity(frame.items.len());
        let mut candidates = std::mem::take(&mut work.candidates);
        candidates.clear();
        for (e, (item, shape)) in frame.items.iter().zip(shapes).enumerate() {
            // A pass of the draw before it is that draw's face, not a face of its own: the game draws one shape several
            // times at one place of its order (a blood pool's Subtract, Subtract, Add), handed over as one item a pass,
            // one after the other on the same corners (`Item`), so every pass takes the draw's one place among the
            // faces of its plane. Each pass a unit of its own would stack the passes a step apart, and a face lying
            // between those steps would hide some passes and not others: the pool's Subtracts seen without the Add that
            // gives back the fog's colour, black (docs/notes/blood-pool-black.md).
            if let (Some(&before), Some(&lift)) = (item_units.last(), lifts.last())
                && shape.corners == shapes[e - 1].corners
                && item.ordered_at == frame.items[e - 1].ordered_at
            {
                item_units.push(before);
                lifts.push(lift);
                continue;
            }
            let unit = units;
            units += 1;
            item_units.push(unit);
            // An item drawn at a fixed place of the order whatever its depth lies in no plane of its own.
            if item.ordered_at.is_some() {
                lifts.push([0.0; 3]);
                continue;
            }
            let lift = lying_on(&shape.corners, placed, &work.moving[..models_end]);
            lifts.push(lift);
            let c = &shape.corners.map(|p| add3(p, lift));
            for t in [[0, 1, 2], [2, 1, 3]] {
                if let Some((normal, offset)) = plane_through(c[t[0]], c[t[1]], c[t[2]]) {
                    let bounds = std::array::from_fn(|k| {
                        let v = t.iter().map(|&i| c[i][k % 3]);
                        if k < 3 { v.fold(f32::INFINITY, f32::min) } else { v.fold(f32::NEG_INFINITY, f32::max) }
                    });
                    // An effect is seen from both sides: it lies in its plane either way.
                    for (normal, offset) in [(normal, offset), (normal.map(|v| -v), -offset)] {
                        candidates.push((handed[3][e], unit, normal, offset, bounds));
                    }
                }
            }
        }
        let key = |(_, _, f): &(usize, usize, PlacedFlat)| resources::plane_key(f.normal, f.offset);
        fill_cells(&mut work.cells, work.moving[..work.count].iter().map(key));
        fill_cells(&mut work.by_items, candidates.iter().map(|c| resources::plane_key(c.2, c.3)));
        let not_items = work.count;
        for (i, &(rank, unit, normal, offset, bounds)) in candidates.iter().enumerate() {
            let other_item = |cell: &[i32; 4]| in_cell(&work.by_items, cell).iter().any(|&j| j != i && candidates[j].1 != unit);
            if cells_near(normal, offset).iter().any(|c| placed.cells.contains_key(c) || !in_cell(&work.cells, c).is_empty() || other_item(c)) {
                let patch = resources::Patch { sheet: 0, group: 0, behind: EFFECT_BEHIND, bounds, top: 0 };
                work.next(rank, unit).place_one(normal, offset, patch);
            }
        }
        work.candidates = candidates;
        // The items' planes put in their cells after the others' (the lists as one fill of all of them gives).
        for i in not_items..work.count {
            work.cells.entry(key(&work.moving[i])).or_default().push(i);
        }
        let moving = &work.moving[..work.count];
        // The order: the rooms' among themselves as kept, and each moving thing's against the rooms and one another.
        let over = &mut work.over;
        over.clear();
        over.extend_from_slice(&placed.over);
        let boxes = &mut work.boxes;
        for (i, (rank, first, f)) in moving.iter().enumerate() {
            let a = WorldFlat { handed: *rank, first: *first, flat: f };
            for cell in cells_near(f.normal, f.offset) {
                for &j in placed.cells.get(&cell).map_or(&[][..], |v| v.as_slice()) {
                    let (r, first, g) = &placed.flats[j];
                    meet(&a, &WorldFlat { handed: handed[0][*r], first: *first, flat: g }, boxes, over);
                }
                for &j in in_cell(&work.cells, &cell) {
                    let (rank, first, g) = &moving[j];
                    if j > i {
                        meet(&a, &WorldFlat { handed: *rank, first: *first, flat: g }, boxes, over);
                    }
                }
            }
        }
        let raised = raise(units, over);
        // Each mesh's sheets' moves, where any of them moves.
        let mut written = |(first, count): (usize, u32)| -> f32 {
            let moves = &raised[first..first + count as usize];
            if moves.iter().all(|&r| r == 0) {
                return 0.0;
            }
            let base = sheets.len() / 4;
            for &r in moves {
                sheets.extend_from_slice(&(r as f32 * STACK_STEP).to_le_bytes());
            }
            -((base + 1) as f32)
        };
        let owners = firsts.map(|list| list.into_iter().map(&mut written).collect());
        let items = item_units.iter().map(|&unit| raised[unit] as f32 * STACK_STEP).collect();
        InPlane { owners, character_meshes, items, lifts }
    }

    /// `Draw::extra.w` for room `n`, model `n` or character `n`'s mesh `m`.
    fn sheets_of(&self, kind: Handed, n: usize, m: usize) -> f32 {
        let at = if kind == Handed::Character { self.character_meshes.get(n).map_or(usize::MAX, |&c| c + m) } else { n };
        self.owners.get(kind_number(kind)).and_then(|o| o.get(at)).copied().unwrap_or(0.0)
    }
}

/// The game's unit of length (metres): the game places and draws in whole 256ths of a metre, a room's corners and an
/// effect's alike.
const GAME_UNIT: f32 = 1.0 / 256.0;

/// How far an effect of corners `corners` is moved onto the face of a room or a model (`rooms`' planes, `models`) it
/// lies on: none, or the way to the nearest such face's plane whose faces it lies over, where that plane runs as the
/// effect does and lies within the game's unit of it. The game draws by its order, not by depth: where it puts
/// something on the ground at the ground's height (a blood pool, at the height the ground's collision gives), the
/// floor it draws there may stand a unit away (map2_s00's second alley: the collision at 193 256ths of a metre, the
/// drawn floor at 192, so the pool lay 1/256 m under it), and it still draws the effect over that floor, at its place
/// in the order. Drawn in that face's plane, the effect takes its place among the plane's faces as the game orders it
/// (`meet`), and the card's depth never hides it under the face it lies on. Each corner moves by under a 256th of a
/// metre at most along the plane's way: on the screen, nowhere.
fn lying_on(corners: &[[f32; 3]; 4], placed: &Placed, models: &[(usize, usize, PlacedFlat)]) -> [f32; 3] {
    let Some((normal, offset)) = plane_through(corners[0], corners[1], corners[2]) else { return [0.0; 3] };
    let bounds: [f32; 6] = std::array::from_fn(|k| {
        let v = corners.iter().map(|c| c[k % 3]);
        if k < 3 { v.fold(f32::INFINITY, f32::min) } else { v.fold(f32::NEG_INFINITY, f32::max) }
    });
    let reach = GAME_UNIT + resources::IN_PLANE;
    let mut nearest: Option<([f32; 3], f32)> = None;
    let mut consider = |n: [f32; 3], o: f32, f: &PlacedFlat| {
        let way = n[0] * f.normal[0] + n[1] * f.normal[1] + n[2] * f.normal[2];
        let gap = f.offset - o;
        if way < resources::SAME_WAY || gap.abs() > reach || nearest.is_some_and(|(_, g)| g.abs() <= gap.abs()) {
            return;
        }
        let moved = std::array::from_fn(|k| bounds[k] + n[k % 3] * gap);
        if overlap(&moved, &f.bounds) && f.patches().iter().any(|(_, b)| overlap(&moved, &b.get())) {
            nearest = Some((n, gap));
        }
    };
    // An effect is seen from both sides: it lies on a face turned either way.
    for (n, o) in [(normal, offset), (normal.map(|v| -v), -offset)] {
        let key = resources::plane_key(n, o);
        let (low, high) = (((o - reach) / resources::PLANE_CELL).floor() as i32, ((o + reach) / resources::PLANE_CELL).floor() as i32);
        for at in low..=high {
            for &j in placed.cells.get(&[key[0], key[1], key[2], at]).map_or(&[][..], |v| v.as_slice()) {
                consider(n, o, &placed.flats[j].2);
            }
        }
        for (_, _, f) in models {
            consider(n, o, f);
        }
    }
    match nearest {
        Some((n, gap)) if gap.abs() > resources::IN_PLANE => n.map(|v| v * gap),
        _ => [0.0; 3],
    }
}

/// The order between two planes of two things (`a`, `b`): where they are one plane and their patches overlap, the
/// patch the game draws after the other over it, a stack's step over its highest stack (into `over`).
fn meet(wa: &WorldFlat, wb: &WorldFlat, boxes: &mut [Vec<(usize, [f32; 6])>; 2], over: &mut Vec<Order>) {
    let (a, b) = (wa.flat, wb.flat);
    if wa.handed == wb.handed {
        return;
    }
    let way = a.normal[0] * b.normal[0] + a.normal[1] * b.normal[1] + a.normal[2] * b.normal[2];
    if way < resources::SAME_WAY || (a.offset - b.offset).abs() > resources::IN_PLANE || !overlap(&a.bounds, &b.bounds) {
        return;
    }
    // The two planes' patches where the planes meet, swept along an axis the plane runs along.
    let x = if a.normal[0].abs() >= a.normal[1].abs() && a.normal[0].abs() >= a.normal[2].abs() { 2 } else { 0 };
    for (side, f, other) in [(0, a, b), (1, b, a)] {
        boxes[side].clear();
        boxes[side].extend(f.patches().iter().enumerate().map(|(n, p)| (n, p.1.get())).filter(|(_, b)| overlap(b, &other.bounds)));
        boxes[side].sort_by(|p, q| p.1[x].total_cmp(&q.1[x]));
    }
    let mut from = 0;
    for &(pa, ba) in &boxes[0] {
        while from < boxes[1].len() && boxes[1][from].1[x + 3] < ba[x] {
            from += 1;
        }
        for &(pb, bb) in &boxes[1][from..] {
            if bb[x] > ba[x + 3] {
                break;
            }
            if !overlap(&ba, &bb) {
                continue;
            }
            let (p, q) = (a.patches[pa].0, b.patches[pb].0);
            // The game's drawing order: the farther back first; of one place, the thing handed over last first.
            let (under, top) = if (q.behind, wb.handed) > (p.behind, wa.handed) { ((wb, q), (wa, p)) } else { ((wa, p), (wb, q)) };
            let layers = under.1.behind != top.1.behind;
            over.push((under.0.first + under.1.sheet as usize, top.0.first + top.1.sheet as usize, u32::from(under.1.top) + 1, layers));
            // Each patch moved takes its sheet's nearer patches with it (the mesh's own order among them).
            for (w, patch) in [under, top] {
                for &(_, far, near) in w.flat.layered.iter().filter(|l| l.0 == patch.group) {
                    over.push((w.first + far as usize, w.first + near as usize, 0, true));
                }
            }
        }
    }
}

/// How many stack steps each unit is drawn nearer: each over the faces of other things it lies on in one plane that
/// the game draws before it (`over`), a stack's step over their highest stack there. A sheet may lie over one thing's
/// faces and under another's that lie over the first (two layers of one mesh around another thing's face): one depth
/// a sheet cannot hold both, so of such a ring the order between two layers holds and the hand-over's between things
/// of one layer gives way (the order's own priority: a face's place is its depth plus its layer's steps first).
fn raise(units: usize, over: &mut Vec<Order>) -> Vec<u32> {
    // The layers' orders first, then the hand-over's; each kept unless it would close a ring.
    over.sort_unstable_by_key(|&(under, top, steps, layers)| (!layers, under, top, steps));
    over.dedup();
    let mut after: HashMap<usize, Vec<(usize, u32)>> = HashMap::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for &(under, top, steps, _) in over.iter() {
        // Whether `under` is already over `top`, through the orders kept so far.
        stack.clear();
        seen.clear();
        stack.push(top);
        let mut ring = false;
        while let Some(u) = stack.pop() {
            if u == under {
                ring = true;
                break;
            }
            for &(v, _) in after.get(&u).map_or(&[][..], |v| v.as_slice()) {
                if seen.insert(v) {
                    stack.push(v);
                }
            }
        }
        if !ring {
            after.entry(under).or_default().push((top, steps));
        }
    }
    // Each unit as high as the longest way up to it, in an order where every unit comes after those under it.
    let mut into: HashMap<usize, u32> = HashMap::new();
    for list in after.values() {
        for &(v, _) in list {
            *into.entry(v).or_default() += 1;
        }
    }
    let mut ready: Vec<usize> = after.keys().copied().filter(|u| !into.contains_key(u)).collect();
    ready.sort_unstable();
    let mut raised = vec![0u32; units];
    while let Some(u) = ready.pop() {
        for &(v, steps) in after.get(&u).map_or(&[][..], |v| v.as_slice()) {
            raised[v] = raised[v].max(raised[u] + steps);
            let left = into.get_mut(&v).map_or(0, |n| {
                *n -= 1;
                *n
            });
            if left == 0 {
                ready.push(v);
            }
        }
    }
    raised
}

/// Whether the boxes of two planes' faces overlap: along each way both reach, by more than a touch (faces meeting at
/// an edge do not overlap); along a way one of them is flat across, within `IN_PLANE`.
fn overlap(a: &[f32; 6], b: &[f32; 6]) -> bool {
    const TOUCH: f32 = STACK_STEP;
    (0..3).all(|k| {
        if (a[k + 3] - a[k]).min(b[k + 3] - b[k]) <= TOUCH {
            a[k] <= b[k + 3] + resources::IN_PLANE && b[k] <= a[k + 3] + resources::IN_PLANE
        } else {
            a[k] < b[k + 3] - TOUCH && b[k] < a[k + 3] - TOUCH
        }
    })
}

/// A mesh's plane (the way its faces face, and its offset) placed by `world`: the way its faces' corners turn in the
/// world (a mirroring transform turns them the other way).
fn world_plane(world: &Transform, normal: [f32; 3], offset: f32) -> ([f32; 3], f32) {
    // The way turns as the faces' corners' cross product does: by the rotation's cofactors (its columns' cross
    // products); a point of the plane moves with the transform.
    let r = &world.rotation;
    let column = |c: usize| [r[0][c], r[1][c], r[2][c]];
    let (c0, c1, c2) = (column(0), column(1), column(2));
    let (x, y, z) = (cross(c1, c2), cross(c2, c0), cross(c0, c1));
    let n = std::array::from_fn(|a| normal[0] * x[a] + normal[1] * y[a] + normal[2] * z[a]);
    let Some(n) = unit(n) else { return (normal, offset) };
    let point = world.apply(normal.map(|v| v * offset));
    (n, n[0] * point[0] + n[1] * point[1] + n[2] * point[2])
}

/// The plane through three points in the world (the way they turn, and its offset); none for a sliver.
fn plane_through(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<([f32; 3], f32)> {
    let n = unit(cross(sub(b, a), sub(c, a)))?;
    Some((n, n[0] * a[0] + n[1] * a[1] + n[2] * a[2]))
}

/// The view depth of the middle of a mesh's box (`bounds`) placed by `world` (`rows`: the camera's world to view).
fn centre_depth(rows: &[[f32; 4]; 3], world: &Transform, bounds: &[f32; 6]) -> f32 {
    let middle = [(bounds[0] + bounds[3]) / 2.0, (bounds[1] + bounds[4]) / 2.0, (bounds[2] + bounds[5]) / 2.0];
    camera::in_view(rows, world.apply(middle))[2]
}

/// A mesh's box (`bounds`) placed by a placing's rows (`rows_of`), as a box in the world.
fn rows_box(rows: &[[f32; 4]; 3], bounds: &[f32; 6]) -> [f32; 6] {
    let mut out = [f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for k in 0..8 {
        let p = [bounds[if k & 1 == 0 { 0 } else { 3 }], bounds[if k & 2 == 0 { 1 } else { 4 }], bounds[if k & 4 == 0 { 2 } else { 5 }]];
        let w = camera::in_view(rows, p);
        for a in 0..3 {
            out[a] = out[a].min(w[a]);
            out[a + 3] = out[a + 3].max(w[a]);
        }
    }
    out
}

/// One part's draws: its solid texels in the opaque pass, its see-through ones with their blend.
fn add_part(
    scratch: &mut Scratch,
    resources: &Resources,
    (mesh, part): (&GpuMesh, usize),
    geometry: Geometry,
    material: Option<&GpuMaterial>,
    how: How,
    record: impl Fn(&mut Scratch, [u32; 4], [f32; 4]) -> u32,
) {
    // A whole model made see-through blends every face by its look's blend; made solid, none (the game sets or clears
    // every primitive's see-through flag: V1's gfx/material.rs `set_transparent`).
    let (picture, layer, blend, see_through, dither) = match material {
        Some(m) => {
            let blend = if how.blend != Blend::Opaque { how.blend } else { m.blend };
            (m.picture, m.layer, blend, how.whole.unwrap_or(m.see_through), m.dither)
        }
        None => (None, 0, how.blend, how.whole.unwrap_or(false), false),
    };
    // Dithered where the material or the thing's look says the game dithers it.
    let mut how = how;
    // A part the game draws flat takes no light and no fog, whatever it belongs to.
    if material.is_some_and(|m| m.flat) {
        how.lit = FLAT;
    }
    // A part at a fixed place of the game's drawing order is drawn at that depth and lies in no plane of its own.
    if let Some(at) = material.map(|m| m.ordered_at).filter(|&at| at > 0.0) {
        how.extra[3] = at;
    }
    how.extra[2] = (how.extra[2] > 0.5 || dither) as u8 as f32;
    // A surface (a room, a map model): the game never adds a see-through primitive's texels. It draws the primitive
    // as one opaque quad, its fog's layer over it (V2's gfx/mesh.rs `draw_fogged_quad`, `draw_lit_quad`,
    // `link_with_overlay`), by the mark of each texel (scene.wgsl `written`). The characters' add and an effect's or a
    // flat mode's blend keep their own.
    let one_quad = how.lit == SURFACE && how.blend == Blend::Opaque && see_through && blend == Blend::Add;
    if let Some(w) = &mut scratch.watched
        && let Some(now) = &mut w.now
    {
        now.picture = picture;
    }
    let texels = match picture {
        Some(id) => {
            if resources.picture(id).is_none() {
                scratch.left_out += 1;
                scratch.left(if resources.no_picture(id) { Why::NoPicture } else { Why::PictureNotIn });
                return;
            }
            Texels::Picture(id)
        }
        None if see_through && blend != Blend::Opaque => Texels::WhiteSeeThrough,
        None => Texels::WhiteSolid,
    };
    // A picture the game chooses a layer of this step takes that layer.
    let layer = picture.and_then(|id| scratch.picture_layers.iter().find(|(p, _)| *p == id).map(|&(_, l)| l)).unwrap_or(layer);
    if scratch.watched.is_some()
        && let Some(id) = picture
        && resources.picture(id).is_some_and(|p| layer >= p.layers)
    {
        scratch.left(Why::NoLayer);
    }
    // Its opaque draw takes every texel not clear, or only the solid ones when the rest blend.
    let solid_only = see_through && blend != Blend::Opaque;
    let cuts = how.clipped || how.whole.is_some() || !resources.part_whole(mesh, part, picture, layer, solid_only && !one_quad);
    // A surface's plain face in fog where the game lays the fog as a layer of its own: that layer is drawn first, solid,
    // over the face's whole outline, the face over it (V1's gfx/mesh.rs `draw_fogged_quad`, `link_with_overlay`), so
    // where its texels are clear the fog's layer shows, not what is behind.
    let under = how.lit == SURFACE
        && !(see_through && blend != Blend::Opaque)
        && scratch.fog_layered
        && picture.is_some()
        && !resources.part_whole(mesh, part, picture, layer, false);
    // (The looks: a part the game draws flat, a lamp, casts no shadow.)
    let casting = scratch.looks.as_ref().map(|l| l.now[1]);
    if let Some(l) = &mut scratch.looks
        && how.lit == FLAT
    {
        l.now[1] &= !crate::looks::CASTS;
    }
    let (texels, layer) = with_finer(scratch.finer, resources, texels, layer);
    // A flat added part (the game's flat add mode: a lamp's light drawn as a model of its own) is the place's light of
    // that kind, HDR's alone (Version 1's light.rs `model`: such a model is a light layer, its kind by the map); a light
    // layer of the effects' area too where it takes the kind (`Scratch::added_taken`).
    let light = scratch.light;
    if let (Some(glow), Some(m)) = (scratch.added, material)
        && m.flat
        && m.blend == Blend::Add
        && blend == Blend::Add
    {
        scratch.light = [glow, if scratch.added_taken { 1.0 } else { light[1] }, light[2], 1.0];
    }
    // The game's flat added light models (Version 1's flat mode 2: gfx/mesh.rs `draw_flat_mesh`, a light plate laid on
    // what it lights) in Version 1's drawing order (`lights_in_order`), each face at its farthest corner's depth.
    let in_order = scratch.lights_in_order && !scratch.kept_now && material.is_some_and(|m| m.flat && m.blend == Blend::Add) && blend == Blend::Add;
    scratch.in_order_now = in_order;
    scratch.in_order_draws += u32::from(in_order);
    let order = scratch.order_now;
    if in_order {
        scratch.order_now[1] = FARTHEST;
    }
    let reach = (resources, mesh.part_places[part]);
    add_draw(scratch, geometry, texels, layer, How { blend, ..how }, see_through, cuts, (one_quad, under), reach, record);
    scratch.in_order_now = false;
    scratch.order_now = order;
    scratch.light = light;
    if let (Some(l), Some(c)) = (&mut scratch.looks, casting) {
        l.now[1] = c;
    }
}

/// Where the layer's number sits in a draw's record beside a finer picture's detail (scene.wgsl `layer_of`,
/// `detail_of`): the detail above it, none (0) for the game's own picture.
const DETAIL_SHIFT: u32 = 16;

/// The record's layer's top bit: an effect that takes its texels as Version 1's drawing takes them (`add_item`;
/// scene.wgsl `NEAREST_TEXELS`, `texel_at`).
const NEAREST_TEXELS: u32 = 1 << 31;

/// A part's colour row from the finer picture handed in for it (`Renderer::set_finer_picture`), where there is one and
/// they are shown (`finer`): that picture's only layer, the record's layer carrying its detail. Otherwise the texels
/// and the layer as they are: the record exactly the game's.
fn with_finer(finer: bool, resources: &Resources, texels: Texels, layer: u32) -> (Texels, u32) {
    match texels {
        Texels::Picture(id) if finer => match resources.finer_of(id, layer) {
            Some((number, detail)) => (Texels::Finer(number), detail << DETAIL_SHIFT),
            None => (texels, layer),
        },
        _ => (texels, layer),
    }
}

/// No texel that a draw of `texels` (its layer `layer`) whose corners' texel places lie in `places` can reach is solid
/// (`GpuPicture::any_solid`, each span of a picture looked at once): its draw of the solid texels alone cuts every pixel
/// out (scene.wgsl `picked_marked`), in every pass that draws it (the scene's, the marks', the looks' shadows and places,
/// the game's question), and writes nothing: no colour, no depth, no stencil. Never known for a light layer whose write
/// is worked at its game pixel's middle (Effects Large: `worked_from` cuts it by the texel there, which can lie past
/// its own places), nor for a finer picture handed in.
fn none_solid(scratch: &Scratch, (resources, places): (&Resources, Option<[f32; 4]>), texels: Texels, layer: u32) -> bool {
    if scratch.layers_moved && scratch.light[1] > 0.5 {
        return false;
    }
    // (An effect's nearest texel lies in the span `any_solid` looks at too: its layer without the mark.)
    let layer = layer & !NEAREST_TEXELS;
    match (texels, places) {
        (Texels::Picture(id), Some(places)) => resources.picture(id).is_some_and(|p| !p.any_solid(layer, places)),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn add_draw(
    scratch: &mut Scratch,
    geometry: Geometry,
    texels: Texels,
    layer: u32,
    how: How,
    see_through: bool,
    cuts: bool,
    (one_quad, under): (bool, bool),
    reach: (&Resources, Option<[f32; 4]>),
    record: impl Fn(&mut Scratch, [u32; 4], [f32; 4]) -> u32,
) {
    // Every subtract is held at black where it drew, and every add and quarter added at white, before anything is
    // drawn over it (the console held every write in its range; the scene's float target would keep what went past
    // black or white: what a subtract took past black would be taken from what is added after, and what an add put past
    // white would show through a subtract after it): a blend, then its hold, as the 2D canvas's runs (`draw_canvas`).
    // The hold is drawn over the blend's whole shape, marked or not: inside the range it changes nothing.
    let held = matches!(how.blend, Blend::Subtract | Blend::SubtractHeld);
    let blend = if held { Blend::Subtract } else { how.blend };
    let code = canvas::blend_code(blend);
    let one_sided = matches!(geometry, Geometry::Mesh { .. });
    let mark = how.mark;
    scratch.lists.marked |= mark != NO_MARK;
    let front = how.extra[1] >= engine::scene::IN_FRONT;
    let place = how.extra[3].max(0.0);
    let light = scratch.light[1] > 0.5;
    let light_layer = light || scratch.light[3] > 0.5;
    // (A light drawn in Version 1's order: its solid texels too, `lights_in_order`.)
    let in_order = scratch.in_order_now && one_sided;
    let opaque = Cmd { blend: Blend::Opaque, geometry, texels, record: 0, mark, cuts, one_sided, hold: 0, front, place, order: how.order, light, black: false, layer: light_layer, in_order, reach: scratch.box_now.0, latest: scratch.box_now.1, sides: scratch.sides_now };
    // A see-through shape in fog (a surface's see-through primitive where the game lays the fog as a layer of its own,
    // a lit item: a leaf quad), its fog's second write where its texels are clear (`fog_overlay`).
    let overlay = |scratch: &mut Scratch| {
        if cuts && ((one_quad && scratch.fog_layered) || (how.lit == LIT_ITEM && scratch.fog_on)) {
            let r = record(scratch, [layer, CLEAR_TEXELS, canvas::blend_code(Blend::Add), how.lit], how.extra);
            fog_overlay(scratch, Cmd { blend: Blend::Add, record: r, mark: ONCE, cuts: true, ..opaque });
        }
    };
    if one_quad {
        let r = record(scratch, [layer, ONE_QUAD, 0, how.lit], how.extra);
        scratch.lists.opaque.push(Cmd { record: r, ..opaque });
        overlay(scratch);
        return;
    }
    // A whole model made see-through or solid: every colour of its pictures marked see-through, or none (the game
    // sets or clears the mark of every colour of its palette: V1's gfx/chara_model.rs `set_transparent`), so made
    // see-through every texel blends, black too; made solid a black texel marked see-through is clear and the rest solid.
    if !see_through || blend == Blend::Opaque {
        let which = if how.whole == Some(false) { MADE_SOLID } else { ALL };
        let r = record(scratch, [layer, which, 0, how.lit], how.extra);
        scratch.lists.opaque.push(Cmd { record: r, ..opaque });
        overlay(scratch);
        // (The fog's layer under a plain face, where its texels are clear: `add_part`'s `under`.)
        if under {
            let r = record(scratch, [layer, CLEAR_TEXELS, 0, how.lit], how.extra);
            scratch.lists.opaque.push(Cmd { record: r, cuts: true, ..opaque });
        }
        return;
    }
    let every = how.whole == Some(true);
    if !every && !matches!(texels, Texels::WhiteSeeThrough | Texels::Untextured) {
        let r = record(scratch, [layer, SOLID, 0, how.lit], how.extra);
        // (Left out where it cuts and no texel it can reach is solid: it would write nothing. Its record stays, so
        // every other draw's record keeps its number.)
        if !(cuts && none_solid(scratch, reach, texels, layer)) {
            scratch.lists.opaque.push(Cmd { record: r, ..opaque });
        }
    }
    let r = record(scratch, [layer, if every { EVERY } else { SEE_THROUGH }, code, how.lit], how.extra);
    // (An effect the game links at a place of Version 1's order, `Frame::in_order`: its blend alone, its solid texels as
    // today's.)
    let in_order = scratch.in_order_now;
    let cmd = Cmd { blend, geometry, texels, record: r, mark, cuts: true, one_sided, hold: 0, front, place, order: how.order, light, black: false, layer: light_layer, in_order, reach: scratch.box_now.0, latest: scratch.box_now.1, sides: scratch.sides_now };
    scratch.lists.blends.push(cmd);
}

/// The hold a blend needs before a draw of another kind is laid over it (`hold_in_range`): at white after an add or a
/// quarter added, at black after a subtract, none after an average (its half never leaves the range).
fn hold_of(blend: Blend) -> u32 {
    match blend {
        Blend::Add | Blend::AddQuarter => HOLD_WHITE,
        Blend::Subtract | Blend::SubtractHeld => HOLD,
        _ => 0,
    }
}

/// Every write held in the console's range, as the console held each one, before anything of another kind is laid
/// over it: after each run of blends of one way (adds, or subtracts) in the far-to-near list, the run's shapes drawn
/// again as its hold. Within a run nothing is lost by holding once at its end (adding more to what is held at white
/// leaves it white; taking more from black leaves it black), and the run's draws and its holds each stay together, so
/// the card draws each run as few draws.
fn hold_in_range(blends: &mut Vec<Cmd>, scratch: &mut Vec<Cmd>) {
    scratch.clear();
    let mut start = 0;
    for i in 0..=blends.len() {
        let way = |k: usize| blends.get(k).map_or(0, |c: &Cmd| hold_of(c.blend));
        if i > start && (i == blends.len() || way(i) != way(start)) {
            let hold = way(start);
            if hold != 0 {
                scratch.extend(blends[start..i].iter().map(|c| Cmd { hold, mark: NO_MARK, ..*c }));
            }
            start = i;
        }
        if let Some(c) = blends.get(i) {
            scratch.push(*c);
        }
    }
    std::mem::swap(blends, scratch);
}

/// The hold at white after the frame's last run of adds left out (`hold_in_range` puts it last in `blends`): nothing is
/// laid over the scene after it, and what reads the scene then holds what it reads at the game's white, as the hold held
/// it (the hold keeps the lesser of white and what is there, and nothing else in the scene is past white): the grade
/// cuts at white (output.wgsl `graded_at`), and so the graded picture the motion blur holds; HDR's light past white takes
/// the scene there at white (hdr.wgsl, step 5); the step after's picture lit over itself holds its held picture at white
/// (relit.wgsl). The hold at black after a run of subtracts stays: it holds HDR's over picture too.
fn last_hold_left_out(blends: &mut Vec<Cmd>) {
    while blends.last().is_some_and(|c| c.hold == HOLD_WHITE) {
        blends.pop();
    }
}

/// A see-through shape's fog's second write where its texels are clear, `cmd`: Version 1 lays the fog's colour over the
/// shape's whole outline as a shape of its own, added only where the picture holds no mark and marking what it covers
/// (gfx/mesh.rs `link_with_overlay`, gfx/fx/billboard.rs `draw`), so what shows through a clear texel takes it where it
/// is unmarked (a character seen through a fence), and nothing marked (the sky, the town) does. On the shape's own
/// texels it is laid in its opaque write (scene.wgsl `written`). Added, and held at white as every add (`hold_in_range`).
/// Whether the game lays a surface's fog as a layer of its own (Version 1's gfx/mesh.rs `draw_shaded_mesh`: its
/// `LitFogColour` and `FogColour`, drawn by `draw_fogged_quad`): with the fog on (`on`), and a fog's colour not black
/// or no light (`lit`). Else (no fog, or a black fog with a light: `draw_lit_quad`) every primitive is one plain quad,
/// a see-through one too: no fog's second write, and its texels' own marks alone.
fn fog_layered(on: bool, colour: [f32; 3], lit: bool) -> bool {
    on && (!lit || colour.iter().any(|&c| c > 0.0))
}

fn fog_overlay(scratch: &mut Scratch, cmd: Cmd) {
    scratch.lists.marked = true;
    scratch.lists.blends.push(cmd);
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    (n > 1e-9).then(|| scale(a, 1.0 / n))
}

/// The camera's axis `c` in the world: 0 right and 1 down as one step along the screen (`camera::screen_way`, so a
/// thing drawn square to the screen stays so), 2 ahead one long.
fn camera_axis(camera: &engine::scene::Camera, c: usize) -> [f32; 3] {
    if c < 2 {
        return camera::screen_way(camera, c);
    }
    let r = camera.world.rotation;
    let mut fallback = [0.0; 3];
    fallback[c] = 1.0;
    unit([r[0][c], r[1][c], r[2][c]]).unwrap_or(fallback)
}

/// An effect's shape as it is drawn this picture (`item_shape`): its corners in the world, their texel places, its
/// normal and its corners' shades, and the picture its band of the game's depth rule names.
#[derive(Clone, Copy)]
struct ItemShape<'a> {
    corners: [[f32; 3]; 4],
    places: [[f32; 2]; 4],
    normal: [f32; 3],
    shades: [[u8; 4]; 4],
    picture: &'a str,
}

/// An effect as two triangles in the world (a first form: one draw each), facing the camera where it is a sprite or a
/// streak, lying on its corners where it is a decal. A sprite is centred on its place, or drawn from it down and right
/// where the game drew it so; a band of the game's depth rule gives its picture, its size and its texels.
fn item_shape<'a>(item: &'a Item, camera: &engine::scene::Camera, rows: &[[f32; 4]; 3], fire: Option<(FireLook, [f32; 3])>) -> ItemShape<'a> {
    // A flake of a fire drawn at another size than the game's: its place and side as that size draws them.
    let shape = match (item.shape, fire) {
        (Shape::Sprite { place, size, places, from_corner }, Some((look, foot))) => {
            let (place, size) = look.sized(place, size, foot);
            Shape::Sprite { place, size, places, from_corner }
        }
        (shape, _) => shape,
    };
    let centre = match shape {
        Shape::Sprite { place, .. } => place,
        Shape::Streak { from, to, .. } => scale(add3(from, to), 0.5),
        Shape::Decal { corners, .. } | Shape::Shaded { corners, .. } => scale(corners.iter().fold([0.0; 3], |s, c| add3(s, *c)), 0.25),
    };
    let depth = camera::in_view(rows, centre)[2];
    let band = item.bands.as_ref().and_then(|b| b.at(depth));
    let picture = band.map_or(item.picture.as_str(), |b| b.picture.as_str());
    // A band's size in lines of the logical screen, as metres at the item's depth.
    let banded = band.filter(|_| camera.distance > 0.0).map(|b| b.lines * depth.max(0.0) / camera.distance);
    let band_places = band.and_then(|b| b.places);
    let (right, down, ahead) = (camera_axis(camera, 0), camera_axis(camera, 1), camera_axis(camera, 2));
    let toward = scale(ahead, -1.0);
    let (corners, places, normal, shades) = match shape {
        Shape::Sprite { place, size: s, places, from_corner } => {
            let s = banded.map_or(s, |m| [m, m]);
            let (r, d) = (scale(right, s[0]), scale(down, s[1]));
            let top_left = if from_corner { place } else { sub(place, scale(add3(r, d), 0.5)) };
            let c = [top_left, add3(top_left, r), add3(top_left, d), add3(add3(top_left, r), d)];
            (c, band_places.unwrap_or(places), toward, [[128; 4]; 4])
        }
        Shape::Streak { from, to, width, places, colours } => {
            let width = banded.unwrap_or(width);
            let side = unit(cross(sub(to, from), ahead)).unwrap_or(right);
            let h = scale(side, width / 2.0);
            let [a, b] = colours.map(|c| [c[0], c[1], c[2], 128]);
            ([sub(from, h), add3(from, h), sub(to, h), add3(to, h)], band_places.unwrap_or(places), toward, [a, a, b, b])
        }
        Shape::Decal { corners, places } => {
            // Facing out: the game's corner order makes (1 - 0) x (2 - 0) point into the surface (as its normals do).
            let n = unit(cross(sub(corners[2], corners[0]), sub(corners[1], corners[0]))).unwrap_or(toward);
            (corners, band_places.unwrap_or(places), n, [[128; 4]; 4])
        }
        Shape::Shaded { corners, places, colours } => {
            let n = unit(cross(sub(corners[2], corners[0]), sub(corners[1], corners[0]))).unwrap_or(toward);
            (corners, band_places.unwrap_or(places), n, colours.map(|c| [c[0], c[1], c[2], 128]))
        }
    };
    ItemShape { corners, places, normal, shades, picture }
}

/// An effect's draw, of its shape (`item_shape`); `in_plane`: how much nearer the game's order among faces at one
/// depth draws it over what it lies on (`InPlane`), besides its own rule's (`Item::nearer`). Drawn for one of the
/// game's pixels (`only`), an effect that cannot reach it is left out.
fn add_item(
    scratch: &mut Scratch,
    resources: &mut Resources,
    item: &Item,
    shape: &ItemShape,
    in_plane: f32,
    rows: &[[f32; 4]; 3],
    only: Option<&camera::GamePixel>,
) {
    scratch.name(Thing::Effect, item.id.0, None, 0);
    let texels = if shape.picture.is_empty() {
        Texels::Untextured
    } else {
        let id = resources.picture_id(shape.picture, true);
        if let Some(w) = &mut scratch.watched
            && let Some(now) = &mut w.now
        {
            now.picture = Some(id);
        }
        match resources.picture(id) {
            Some(p) if item.layer < p.layers => Texels::Picture(id),
            _ => {
                scratch.left_out += 1;
                scratch.left(if resources.no_picture(id) { Why::NoPicture } else { Why::PictureNotIn });
                return;
            }
        }
    };
    if only.is_some_and(|pixel| !pixel.may_cover(rows, shape.corners)) {
        return;
    }
    let first = scratch.item_corners();
    for k in [0, 1, 2, 1, 3, 2] {
        let corner = Corner { position: shape.corners[k], normal: shape.normal, place: shape.places[k], shade: shape.shades[k], bone: 0, stack: 0 };
        corner.write(&mut scratch.item_shapes);
    }
    let geometry = Geometry::Items { first, count: 6 };
    // (Its texels as Version 1's drawing takes them, but a kind the game keeps on today's; the game's question always
    // takes today's drawing.)
    let kind = (item.id.0 >> 48) as u16;
    let nearest = only.is_none() && !scratch.today_texels.contains(&kind);
    let layer = if nearest { item.layer | NEAREST_TEXELS } else { item.layer };
    let colour = [item.colour[0], item.colour[1], item.colour[2], AVERAGE_SHARE];
    let identity = rows_of(&Transform::IDENTITY);
    let lit = if item.lit { LIT_ITEM } else { AS_HANDED };
    let dither = item.dither as u8 as f32;
    let at = item.ordered_at.unwrap_or(0.0);
    // (Laid in the game's order by its middle, as near as the game draws it.)
    let middle = shape.corners.iter().map(|&c| camera::in_view(rows, c)[2]).sum::<f32>() / 4.0;
    let how = How {
        blend: item.blend,
        lit,
        mark: mark_code(item.mark),
        clipped: false,
        extra: [0.0, item.nearer + in_plane, dither, at],
        whole: None,
        order: middle - item.ordered_nearer.unwrap_or(item.nearer),
    };
    // (Its texel places' box: each pixel's place lies between its triangle's corners'.)
    let p = shape.places;
    let places = [p[0][0].min(p[1][0]).min(p[2][0]).min(p[3][0]), p[0][1].min(p[1][1]).min(p[2][1]).min(p[3][1]), p[0][0].max(p[1][0]).max(p[2][0]).max(p[3][0]), p[0][1].max(p[1][1]).max(p[2][1]).max(p[3][1])];
    add_draw(scratch, geometry, texels, layer, how, true, true, (false, false), (resources, Some(places)), |s, texels, extra| s.record(identity, colour, [0; 4], texels, extra));
}

/// The scene's group: the view, the draws' records, the bones, the fog's ramp and the sheets' moves (`InPlane`), and
/// for the game's flat added light models in Version 1's order (`Cmd::in_order`) the draws' places in the order and the
/// order's picture (`order`; the stand-in while there is none, and in the order pass, which draws it).
fn scene_group(gpu: &Gpu, layout: &wgpu::BindGroupLayout, view: &wgpu::Buffer, [records, bones, ramp, sheets, orders]: [&Grow; 5], order: &wgpu::TextureView) -> wgpu::BindGroup {
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: records.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: bones.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: ramp.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: sheets.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(order) },
            wgpu::BindGroupEntry { binding: 6, resource: orders.buffer.as_entire_binding() },
        ],
    })
}

/// A depth (metres) in Version 1's drawing order's steps (scene.wgsl `order_steps`).
fn order_steps(z: f32) -> f32 {
    ((z * 256.0).max(32.0) / 8.0).floor()
}

/// An opaque part's box for the order's picture (`Cmd::reach`, `Cmd::latest`; `on`: `Scratch::boxing`, else anywhere
/// and any), its faces at their farthest corner's place (`FARTHEST`), `place` its thing's share less its layer's
/// steps (scene.wgsl `orders`' z less x): where on the screen it can be, and the latest place one of its faces can have,
/// by its box's nearest corner, and one step later for the card's rounding.
fn order_box(on: bool, rows: &[[f32; 4]; 3], world: &Transform, bounds: &[f32; 6], place: f32) -> (Reach, f32) {
    if !on {
        return ANY_BOX;
    }
    let latest = place - order_steps(lighting::nearest_depth(rows, world, bounds)) + 1.0;
    (Reach::None.with(rows, camera::box_corners(world, bounds)), if latest.is_finite() { latest } else { f32::INFINITY })
}

/// The earliest place in the order a light drawn in it can have, `place` its thing's share less its layer's steps, its
/// farthest corner at depth `far` (one step earlier for the card's rounding; minus infinity where unknown).
fn earliest(place: f32, far: f32) -> f32 {
    let e = place - order_steps(far) - 1.0;
    if e.is_finite() { e } else { f32::NEG_INFINITY }
}

/// The order's picture and its depth made for `size` where they are another size (`order_pass`): true when made anew
/// (the scene's groups name it).
fn make_order(gpu: &Gpu, order: &mut Option<OrderPictures>, size: [u32; 2]) -> bool {
    if order.as_ref().is_some_and(|o| o.size == size) {
        return false;
    }
    let texture = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
        gpu.device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let picture = texture("lights' order", ORDER_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
    let depth = texture("lights' order: depth", ORDER_DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT);
    *order = Some(OrderPictures { size, picture, depth });
    true
}

/// The order pass's pipelines (`order_pass`), by whether a draw cuts texels and whether it is one-sided (the rest of
/// the key as an opaque draw's): the frame's opaque draws' faces into the order's picture, its depth their time in the
/// order (scene.wgsl `fs_order`), so each pixel keeps the last.
fn order_pipelines(gpu: &Gpu, module: &wgpu::ShaderModule, layouts: &SceneLayouts) -> HashMap<Kind, wgpu::RenderPipeline> {
    let corners = [wgpu::VertexBufferLayout {
        array_stride: resources::CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &resources::CORNER_ATTRIBUTES,
    }];
    let targets = [target(ORDER_FORMAT, None, true)];
    let mut made = HashMap::new();
    for one_sided in [false, true] {
        for cuts in [false, true] {
            let parts = PipelineParts {
                module,
                layout: if one_sided { &layouts.mesh } else { &layouts.scene },
                vertex: if one_sided { "vs_mesh" } else { "vs_scene" },
                buffers: &corners,
                fragment: Some("fs_order"),
                targets: &targets,
                depth: Some(wgpu::DepthStencilState {
                    format: ORDER_DEPTH,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Greater,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                constants: if cuts { &[("IN_ORDER", 1.0)] } else { &[("IN_ORDER", 1.0), ("CUTS", 0.0)] },
                whole: true,
            };
            let kind = Kind { blend: canvas::blend_code(Blend::Opaque), mark: NO_MARK, cuts, one_sided, marks_picture: false, no_layer: false };
            made.insert(kind, pipeline(gpu, "lights' order", parts));
        }
    }
    // (The box's clear: a draw over the screen within the pass's scissor, no group read, its depth left at the clear.)
    let layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lights' order: clear"), bind_group_layouts: &[], push_constant_ranges: &[] });
    let clear = PipelineParts {
        module,
        layout: &layout,
        vertex: "vs_whole",
        buffers: &[],
        fragment: Some("fs_order_clear"),
        targets: &targets,
        depth: Some(wgpu::DepthStencilState {
            format: ORDER_DEPTH,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        constants: &[],
        whole: false,
    };
    made.insert(ORDER_CLEAR, pipeline(gpu, "lights' order: clear", clear));
    made
}

/// The order's set's clear of the box (`order_pass`), by a kind no draw has (no draw marks the picture there).
const ORDER_CLEAR: Kind = Kind { blend: 0, mark: NO_MARK, cuts: false, one_sided: false, marks_picture: true, no_layer: true };

// ---- Pipelines ----

pub(crate) const ADD: wgpu::BlendComponent =
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
pub(crate) const SUBTRACT: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::One,
    operation: wgpu::BlendOperation::ReverseSubtract,
};
/// The greater of what is drawn and what is behind (drawn black: what is behind held at black).
const GREATER: wgpu::BlendComponent =
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
/// The lesser of what is drawn and what is behind (drawn white: what is behind held at white).
const LESSER: wgpu::BlendComponent =
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Min };
/// A thing laid over by how much of the pixel it covers, its colour already weighted by it (premultiplied).
pub(crate) const COVER: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};
/// The alpha of what is behind kept by what the new one leaves of it (the fog's share the picture keeps, output.wgsl
/// `fs_final`: an averaged layer halves it, a covering one takes it by how much it covers).
const LEFT_BEHIND: wgpu::BlendComponent =
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
/// The alpha of what is behind kept as it is.
pub(crate) const KEEP: wgpu::BlendComponent =
    wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };

pub(crate) fn target(format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>, write: bool) -> Option<wgpu::ColorTargetState> {
    let write_mask = if write { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() };
    Some(wgpu::ColorTargetState { format, blend, write_mask })
}

pub(crate) fn blended(color: wgpu::BlendComponent) -> Option<wgpu::BlendState> {
    Some(wgpu::BlendState { color, alpha: KEEP })
}

/// The depth state: `format`, written or not, compared by `compare`, with the stencil for marking `mark` (where the
/// format keeps one): a marking draw marks every pixel it draws; a draw only where unmarked passes where no mark is,
/// and marks what it draws (Version 1's: the console both checks and sets the mark for it).
pub(crate) fn depth(format: wgpu::TextureFormat, write: bool, compare: wgpu::CompareFunction, mark: u8) -> Option<wgpu::DepthStencilState> {
    let face = |compare, pass_op| wgpu::StencilFaceState {
        compare,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op,
    };
    let stencil = match mark {
        _ if format != DEPTH_FORMAT => Default::default(),
        RAISE => {
            let f = face(wgpu::CompareFunction::Always, wgpu::StencilOperation::Replace);
            wgpu::StencilState { front: f, back: f, read_mask: BLOOD_MARK, write_mask: BLOOD_MARK }
        }
        ONCE => {
            let f = face(wgpu::CompareFunction::NotEqual, wgpu::StencilOperation::Replace);
            wgpu::StencilState { front: f, back: f, read_mask: BLOOD_MARK, write_mask: BLOOD_MARK }
        }
        _ => Default::default(),
    };
    Some(wgpu::DepthStencilState { format, depth_write_enabled: write, depth_compare: compare, stencil, bias: Default::default() })
}

pub(crate) struct PipelineParts<'a> {
    pub(crate) module: &'a wgpu::ShaderModule,
    pub(crate) layout: &'a wgpu::PipelineLayout,
    pub(crate) vertex: &'a str,
    pub(crate) buffers: &'a [wgpu::VertexBufferLayout<'a>],
    pub(crate) fragment: Option<&'a str>,
    pub(crate) targets: &'a [Option<wgpu::ColorTargetState>],
    pub(crate) depth: Option<wgpu::DepthStencilState>,
    /// The shader's settings made at the pipeline (`override` in the WGSL).
    pub(crate) constants: &'a [(&'a str, f64)],
    /// A face is drawn whole however near the camera it comes, its depth held at the nearest (the scene's draws:
    /// scene.wgsl `vs_scene`), where the card can.
    pub(crate) whole: bool,
}

thread_local! {
    /// While a set's pipelines are counted on this thread (`counted`): how many `pipeline` was asked for so far.
    static COUNTING: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The one pipeline that answers every `pipeline` asked for while counting (never drawn with): made once, with the
/// first sets asked up front (`Renderer::prepare`).
static COUNTED: std::sync::OnceLock<wgpu::RenderPipeline> = std::sync::OnceLock::new();

/// How many pipelines `make` makes, found by its own rules without making one: run on this thread while counting,
/// each `pipeline` it asks for counted and answered by `COUNTED`. 1 before `COUNTED` is made.
fn counted<V>(make: &impl Fn() -> V) -> u32 {
    if COUNTED.get().is_none() {
        return 1;
    }
    COUNTING.with(|c| c.set(Some(0)));
    drop(make());
    COUNTING.with(std::cell::Cell::take).unwrap_or(1).max(1)
}

/// `COUNTED`, made once: a program that draws nothing.
fn make_counted(gpu: &Gpu) {
    COUNTED.get_or_init(|| {
        let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("counted"),
            source: wgpu::ShaderSource::Wgsl(
                "@vertex fn vs() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }\n@fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }".into(),
            ),
        });
        gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("counted"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview: None,
            cache: None,
        })
    });
}

pub(crate) fn pipeline(gpu: &Gpu, label: &str, p: PipelineParts<'_>) -> wgpu::RenderPipeline {
    if let Some(n) = COUNTING.with(std::cell::Cell::get)
        && let Some(counted) = COUNTED.get()
    {
        COUNTING.with(|c| c.set(Some(n + 1)));
        // (The pack step, SH_PROGRAMS=dump: each pipeline a set is weighed by has its stages' texts listed, once, with
        // nothing compiled: gpu::programs `dry_here`. So every text a mix of settings asks is listed as its sets are
        // asked, before one is made.)
        if listing() && LISTED.with(|l| l.borrow_mut().insert(listed_as(&p))) {
            crate::programs::dry_here(true);
            drop(pipeline_made(gpu, label, p));
            crate::programs::dry_here(false);
        }
        return counted.clone();
    }
    pipeline_made(gpu, label, p)
}

thread_local! {
    /// The pipelines whose texts were listed on this thread (`listed_as`).
    static LISTED: std::cell::RefCell<std::collections::HashSet<u64>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Every program text is being listed (SH_PROGRAMS=dump:DIR, the pack step).
fn listing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SH_PROGRAMS").is_ok_and(|v| v.starts_with("dump:")))
}

/// What a pipeline's stage texts are made from, as one number: its module, layout, entries, constants and buffers.
fn listed_as(p: &PipelineParts<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (std::ptr::from_ref(p.module) as usize, std::ptr::from_ref(p.layout) as usize, p.vertex, p.fragment).hash(&mut h);
    for (name, value) in p.constants {
        (name, value.to_bits()).hash(&mut h);
    }
    format!("{:?}", p.buffers).hash(&mut h);
    h.finish()
}

fn pipeline_made(gpu: &Gpu, label: &str, p: PipelineParts<'_>) -> wgpu::RenderPipeline {
    gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(p.layout),
        vertex: wgpu::VertexState {
            module: p.module,
            entry_point: Some(p.vertex),
            compilation_options: wgpu::PipelineCompilationOptions { constants: p.constants, ..Default::default() },
            buffers: p.buffers,
        },
        // The card culls nothing: a mesh's faces are left out whole by the original's facing rule in its vertex shader
        // (facing.wgsl), never triangle by triangle.
        primitive: wgpu::PrimitiveState { unclipped_depth: p.whole && gpu.unclipped_depth, ..Default::default() },
        depth_stencil: p.depth,
        multisample: Default::default(),
        fragment: p.fragment.map(|entry| wgpu::FragmentState {
            module: p.module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions { constants: p.constants, ..Default::default() },
            targets: p.targets,
        }),
        multiview: None,
        cache: None,
    })
}

/// The scene's pipeline layouts: its draws' (an effect's) and a mesh's (its faces' group too: facing.wgsl), and the
/// same for the marks laid under a draw (`LAY`: the marks picture read in the place of the draw's picture).
#[derive(Clone)]
struct SceneLayouts {
    scene: wgpu::PipelineLayout,
    mesh: wgpu::PipelineLayout,
    lay: wgpu::PipelineLayout,
    lay_mesh: wgpu::PipelineLayout,
}

/// The scene's pipelines: its draws' (one per kind, `Kind`) and the sky's.
/// Made for the pictures that take `paths` (gpu::picture `Paths`: the looks' paths left out of the pixel programs; `ALL`
/// for any), the opaque draws' and the sky's with the marks picture, without it or both (`marking`); with it, the
/// layings of the marks under a draw only where unmarked too (`LAY`).
/// With `lit`, HDR's (gpu::hdr): each also writes the planes beside the scene (scene.wgsl "HDR"), carried by the same
/// blends: an opaque write sets them; an add adds to the over picture and the light layers' share (the brightest Glow
/// kept) and keeps the lit share; a subtract takes from the over picture; an average halves all three; the hold at
/// black holds the over picture too, the hold at white leaves it past white.
/// Made for a picture's own paths (not `ALL`), the opaque draws that are no light layer get pipelines of their own
/// (`Kind::no_layer`; scene.wgsl `NO_LAYER`); a set for any picture draws them by the opaque ones (`pipeline_of`).
#[allow(clippy::too_many_arguments)]
fn scene_pipelines(gpu: &Gpu, module: &wgpu::ShaderModule, layouts: &SceneLayouts, format: wgpu::TextureFormat, check: Check, lit: bool, paths: Paths, marking: Marking, ordered: Option<&[bool]>) -> ScenePipelines {
    let SceneLayouts { scene: layout, mesh: mesh_layout, lay: lay_layout, lay_mesh: lay_mesh_layout } = layouts;
    let fitted = paths.constants();
    // (`ordered`: the game's flat added light models in Version 1's order, `Cmd::in_order`: drawn with no depth test, the
    // depth there kept, by the programs made with scene.wgsl `IN_ORDER`; a mesh's opaque draws, adds and holds at white
    // alone, no sky, no layings. The sides given: a mesh's (one-sided), and an effect's (not: the items the game links
    // at a place of that order, `Frame::in_order`, the ending's spark glow), whose adds and holds alone are in it.)
    let (in_order, sides): (&[(&str, f64)], &[bool]) = match ordered {
        Some(sides) => (&[("IN_ORDER", 1.0)], sides),
        None => (&[], &[false, true]),
    };
    let ordered = ordered.is_some();
    // A check's settings (scene.wgsl `SHAKE`, `NAMES`); none for the picture's own pipelines.
    let checks: &[(&str, f64)] = match check {
        Check::Picture => &[],
        Check::Shaken => &[("SHAKE", SHAKE)],
        Check::Names => &[("NAMES", 1.0)],
    };
    let corners = [wgpu::VertexBufferLayout {
        array_stride: resources::CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &resources::CORNER_ATTRIBUTES,
    }];
    let greater = wgpu::CompareFunction::Greater;
    // Every scene pipeline draws into the scene pass's pictures (`scene_pass`): the scene, the marks on a frame that
    // reads them (an opaque write leaves its mark, the sky's too; the blends mark only in the stencil, by their own
    // marking, so a blend's pipeline never names the marks picture), and HDR's planes (their places kept).
    let marks_picture = |with: bool| if with { target(MARK_FORMAT, None, true) } else { None };
    let planes = |over: Option<Option<wgpu::BlendState>>, layer: Option<Option<wgpu::BlendState>>, lit_share: Option<Option<wgpu::BlendState>>| {
        if !lit {
            return Vec::new();
        }
        [over, layer, lit_share].map(|b| target(hdr::PLANE, b.flatten(), b.is_some())).to_vec()
    };
    let with = |mut first: Vec<Option<wgpu::ColorTargetState>>, more: Vec<Option<wgpu::ColorTargetState>>| {
        first.extend(more);
        first
    };
    let opaque_targets = |marks: bool| with(vec![target(SCENE_FORMAT, None, true), marks_picture(marks)], planes(Some(None), Some(None), Some(None)));
    // A blend's: the scene's alone.
    let blending = |blend: Option<wgpu::BlendState>| vec![target(SCENE_FORMAT, blend, true), None];
    // HDR's blends of the planes.
    let both = |color| Some(Some(wgpu::BlendState { color, alpha: KEEP }));
    let brightest = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
    let half = |src_factor| wgpu::BlendComponent { src_factor, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add };
    let fragment = |name: &'static str, hdr_name: &'static str| if lit { hdr_name } else { name };
    let opaque = |marks: bool| if marks { fragment("fs_opaque", "fs_opaque_hdr") } else { fragment("fs_opaque_unmarked", "fs_opaque_hdr_unmarked") };
    // The marks laid under a draw: nothing written into the pass's pictures, the stencil's mark raised.
    let laid_targets = with(vec![target(SCENE_FORMAT, None, false), None], planes(None, None, None));
    let kinds: &[bool] = if paths == Paths::ALL { &[false] } else { &[false, true] };
    let mut drawn = HashMap::new();
    for mark in [NO_MARK, RAISE, ONCE] {
        let made = |fragment: &str, targets: &[Option<wgpu::ColorTargetState>], write: bool, cuts: bool, one_sided: bool, no_layer: bool| {
            // A mesh's corners are drawn by the facing rule (scene.wgsl `vs_mesh`, with its faces' group).
            let parts = PipelineParts {
                module,
                layout: if one_sided { mesh_layout } else { layout },
                vertex: if one_sided { "vs_mesh" } else { "vs_scene" },
                buffers: &corners,
                fragment: Some(fragment),
                targets,
                depth: if ordered { depth(format, false, wgpu::CompareFunction::Always, mark) } else { depth(format, write, greater, mark) },
                constants: &[if cuts { &[][..] } else { &[("CUTS", 0.0)] }, if no_layer { &[("NO_LAYER", 1.0)][..] } else { &[] }, checks, &fitted, in_order].concat(),
                whole: true,
            };
            pipeline(gpu, "scene", parts)
        };
        let one = |fragment: &str, targets: &[Option<wgpu::ColorTargetState>], write: bool, cuts: bool, one_sided: bool| made(fragment, targets, write, cuts, one_sided, false);
        for &one_sided in sides {
            let kind = |blend: Blend, cuts, marks_picture| Kind { blend: canvas::blend_code(blend), mark, cuts, one_sided, marks_picture, no_layer: false };
            for &marks in marking.made().iter().filter(|_| !ordered || one_sided) {
                let targets = opaque_targets(marks);
                for cuts in [false, true] {
                    for &no_layer in kinds {
                        drawn.insert(Kind { no_layer, ..kind(Blend::Opaque, cuts, marks) }, made(opaque(marks), &targets, true, cuts, one_sided, no_layer));
                    }
                }
            }
            let over = with(
                blending(Some(wgpu::BlendState { color: COVER, alpha: LEFT_BEHIND })),
                planes(both(COVER), Some(Some(wgpu::BlendState { color: half(wgpu::BlendFactor::One), alpha: brightest })), both(half(wgpu::BlendFactor::Zero))),
            );
            let subtract = with(blending(blended(SUBTRACT)), planes(both(SUBTRACT), None, None));
            let add = with(blending(blended(ADD)), planes(both(ADD), Some(Some(wgpu::BlendState { color: ADD, alpha: brightest })), None));
            let hold = with(blending(blended(GREATER)), planes(both(GREATER), None, None));
            if !ordered {
                drawn.insert(kind(Blend::Average, true, false), one(fragment("fs_average", "fs_average_hdr"), &over, false, true, one_sided));
                drawn.insert(kind(Blend::Subtract, true, false), one(fragment("fs_blend", "fs_blend_hdr"), &subtract, false, true, one_sided));
                drawn.insert(Kind { blend: HOLD, mark, cuts: true, one_sided, marks_picture: false, no_layer: false }, one(fragment("fs_hold", "fs_hold_hdr"), &hold, false, true, one_sided));
            }
            drawn.insert(kind(Blend::Add, true, false), one(fragment("fs_blend", "fs_blend_hdr"), &add, false, true, one_sided));
            drawn.insert(kind(Blend::AddQuarter, true, false), one(fragment("fs_blend", "fs_blend_hdr"), &add, false, true, one_sided));
            let hold_white = with(blending(blended(LESSER)), planes(None, None, None));
            drawn.insert(Kind { blend: HOLD_WHITE, mark, cuts: true, one_sided, marks_picture: false, no_layer: false }, one("fs_hold_white", &hold_white, false, true, one_sided));
        }
    }
    // The marks laid under a draw only where unmarked (`blend_pass`): its corners as it draws them (the same program and
    // constants as its pipeline's, every one of them cutting: so the same pixels), each pixel the picture's mark holds
    // marked in the stencil (scene.wgsl `fs_lay`), the depth neither read nor written.
    if marking.with() && !ordered {
        for one_sided in [false, true] {
            let parts = PipelineParts {
                module,
                layout: if one_sided { lay_mesh_layout } else { lay_layout },
                vertex: if one_sided { "vs_mesh" } else { "vs_scene" },
                buffers: &corners,
                fragment: Some("fs_lay"),
                targets: &laid_targets,
                depth: depth(format, false, wgpu::CompareFunction::Always, RAISE),
                constants: &[checks, &fitted].concat(),
                whole: true,
            };
            drawn.insert(Kind { blend: LAY, mark: RAISE, cuts: true, one_sided, marks_picture: false, no_layer: false }, pipeline(gpu, "marks laid", parts));
        }
    }
    let sky_of = |marks: bool| {
        let parts = PipelineParts {
            module,
            layout,
            vertex: "vs_whole",
            buffers: &[],
            fragment: Some(if marks { "fs_sky" } else { "fs_sky_unmarked" }),
            targets: &with(vec![target(SCENE_FORMAT, None, true), marks_picture(marks)], planes(None, None, None)),
            depth: depth(format, false, wgpu::CompareFunction::Always, NO_MARK),
            constants: &fitted,
            whole: false,
        };
        (marking.made().contains(&marks) && !ordered).then(|| pipeline(gpu, "sky", parts))
    };
    ScenePipelines { drawn, sky: [sky_of(false), sky_of(true)] }
}

/// How many times more of the game's pixels go to a picture's pixel across than down (the jitter's numbers' last;
/// 0, not given: as many).
fn wide_of(jitter: &crate::picture::JitterNumbers) -> f32 {
    if jitter[7] > 0.0 { jitter[7] } else { 1.0 }
}

/// The effects' area's marking pipelines (gpu::area; scene.wgsl `fs_area_mark`): every kind of draw marks the light
/// layers' pixels alone, after the whole scene's depth (its own depth too: an opaque light layer is seen where it is),
/// into one picture of marks. Made for the pictures that take `paths` (gpu::picture `Paths`; `ALL` for any): a light
/// layer's colour worked by the same rules, only whether it is above black kept. Every kind's key, as `scene_pipelines`,
/// so the draws go through `draw_cmds`.
///
/// `beside`: those for the scene's own pass (`Renderer::layers_marks`), with HDR's planes in it or not: the same
/// program and test, none of the pass's pictures written, the mark raised in the stencil's own bit (`AREA_MARK`).
fn area_mark_pipelines(gpu: &Gpu, module: &wgpu::ShaderModule, layouts: &SceneLayouts, format: wgpu::TextureFormat, paths: Paths, beside: Option<bool>, ordered: bool) -> ScenePipelines {
    let fitted = paths.constants();
    // (`ordered`: the game's flat added light models in Version 1's order, and the effects the game links at a place
    // of it, `scene_pipelines`': no depth test.)
    let in_order: &[(&str, f64)] = if ordered { &[("IN_ORDER", 1.0)] } else { &[] };
    let corners = [wgpu::VertexBufferLayout {
        array_stride: resources::CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &resources::CORNER_ATTRIBUTES,
    }];
    let targets = match beside {
        // (The pass's pictures: the scene's, the picture's marks' place left empty, HDR's planes.)
        Some(lit) => {
            let planes = if lit { 3 } else { 0 };
            [target(SCENE_FORMAT, None, false), None].into_iter().chain(std::iter::repeat_n(target(hdr::PLANE, None, false), planes)).collect()
        }
        None => vec![target(MARK_FORMAT, None, true)],
    };
    let mut seen = depth(format, false, if ordered { wgpu::CompareFunction::Always } else { wgpu::CompareFunction::GreaterEqual }, NO_MARK);
    if beside.is_some()
        && let Some(state) = &mut seen
    {
        let raised = wgpu::StencilFaceState { compare: wgpu::CompareFunction::Always, pass_op: wgpu::StencilOperation::Replace, ..Default::default() };
        state.stencil = wgpu::StencilState { front: raised, back: raised, read_mask: AREA_MARK, write_mask: AREA_MARK };
    }
    let made = |one_sided: bool, cuts: bool, level: bool| {
        let mut depth = seen.clone();
        if level && let Some(state) = &mut depth {
            state.depth_compare = wgpu::CompareFunction::Equal;
        }
        let parts = PipelineParts {
            module,
            layout: if one_sided { &layouts.mesh } else { &layouts.scene },
            vertex: if one_sided { "vs_mesh" } else { "vs_scene" },
            buffers: &corners,
            fragment: Some(if beside.is_some() { "fs_area_mark_stencil" } else { "fs_area_mark" }),
            targets: &targets,
            depth,
            constants: &[if cuts { &[][..] } else { &[("CUTS", 0.0)] }, &fitted, in_order].concat(),
            whole: true,
        };
        pipeline(gpu, "effects' area: marks", parts)
    };
    let mut drawn = HashMap::new();
    let codes = [Blend::Opaque, Blend::Average, Blend::Subtract, Blend::Add, Blend::AddQuarter].map(canvas::blend_code);
    for one_sided in [false, true] {
        for cuts in [false, true] {
            let p = made(one_sided, cuts, false);
            // In the scene's own pass an effect's opaque draw marks where the depth is its own (level with it): the
            // scene's program drew it by the same corners and the same cut and wrote its depth wherever it drew a
            // texel, so it is seen at or nearer than the whole depth only there. The card makes that test before the
            // program, where for the other it works every pixel of the shape (most of an effect's opaque draw is
            // texels cut out, which its blend draws). Not a mesh (a look's own program draws it), nor a draw only
            // where unmarked (it wrote no depth where a mark lay).
            let level = (beside.is_some() && !one_sided && !ordered).then(|| made(one_sided, cuts, true));
            for mark in [NO_MARK, RAISE, ONCE] {
                for blend in codes.into_iter().chain([HOLD, HOLD_WHITE]) {
                    let p = level.as_ref().filter(|_| blend == codes[0] && mark != ONCE).unwrap_or(&p);
                    drawn.insert(Kind { blend, mark, cuts, one_sided, marks_picture: false, no_layer: false }, p.clone());
                }
            }
        }
    }
    ScenePipelines { drawn, sky: [None, None] }
}

/// The looks' mesh pipelines (gpu::looks), one per kind of a one-sided draw as `scene_pipelines` makes them, from the
/// looks' module with the looks of `flags` (each a constant of the pipeline) and, with `lit`, HDR's planes.
/// A mesh draw's box in the world (least corner, then most), from its part's box and its record's place; none: a bent
/// mesh, or a part with no box.
fn world_bounds(resources: &Resources, records: &[u8], cmd: &Cmd) -> Option<[f32; 6]> {
    let word = |at: usize| records.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let Geometry::Mesh { mesh, first, .. } = cmd.geometry else { return None };
    let r = cmd.record as usize * RECORD_BYTES;
    if word(r + 76) == 1 {
        return None;
    }
    let m = resources.mesh(mesh)?;
    let part = m.parts.iter().position(|p| p.first == first)?;
    let b = m.part_bounds.get(part).copied().flatten()?;
    let row = |i: usize| std::array::from_fn::<f32, 4, _>(|k| f32::from_bits(word(r + i * 16 + k * 4)));
    let rows = [row(0), row(1), row(2)];
    let mut out = [f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for k in 0..8 {
        let p = [b[if k & 1 == 0 { 0 } else { 3 }], b[if k & 2 == 0 { 1 } else { 4 }], b[if k & 4 == 0 { 2 } else { 5 }]];
        for i in 0..3 {
            let v = rows[i][0] * p[0] + rows[i][1] * p[1] + rows[i][2] * p[2] + rows[i][3];
            out[i] = out[i].min(v);
            out[i + 3] = out[i + 3].max(v);
        }
    }
    Some(out)
}

/// The game steps the beam's shadows take to ease in when the light comes on (about a quarter of a second).
const SHADOW_EASE: f32 = 8.0;
/// How much of the way the point behind the bearer moves each game step toward where it should be, and how far it may
/// be from there before it jumps (metres).
const EYE_EASE: f32 = 0.5;
const EYE_SNAP: f32 = 1.5;

/// Made for the pictures that take `paths` and the lighting's `ways` (gpu::looks `Ways`), the opaque draws' with the
/// marks picture, without it or both, and with it the layings of the marks under a draw only where unmarked
/// (`marking`; `scene_pipelines`), from `layout` (the layings' from `lay_layout`: the marks picture read in the place of
/// the draw's picture).
#[allow(clippy::too_many_arguments)]
fn looks_pipelines(
    gpu: &Gpu,
    module: &wgpu::ShaderModule,
    (layout, lay_layout): (&wgpu::PipelineLayout, &wgpu::PipelineLayout),
    format: wgpu::TextureFormat,
    flags: u8,
    lit: bool,
    paths: Paths,
    ways: Ways,
    marking: Marking,
    ordered: bool,
) -> HashMap<Kind, wgpu::RenderPipeline> {
    use crate::looks::{BEAM, GROUNDING, LIGHTING, REFERENCE, SHADOWS, SHOW_GROUND, SHOW_SHADOW};
    let on = |bit: u8| if flags & bit != 0 { 1.0 } else { 0.0 };
    let mut looks = vec![
        ("LIGHTING", on(LIGHTING)),
        ("SHADOWS", on(SHADOWS)),
        ("GROUNDING", on(GROUNDING)),
        ("REFERENCE", on(REFERENCE)),
        ("SHOW_GROUND", on(SHOW_GROUND)),
        ("SHOW_SHADOW", on(SHOW_SHADOW)),
        ("BEAM", on(BEAM)),
    ];
    looks.extend(paths.constants());
    looks.extend(ways.constants());
    // (`ordered`: the game's flat added light models in Version 1's order, `scene_pipelines`': no depth test, the
    // depth there kept; opaque draws, adds and holds at white alone, no layings.)
    if ordered {
        looks.push(("IN_ORDER", 1.0));
    }
    let depth = |format, write, compare, mark| if ordered { depth(format, false, wgpu::CompareFunction::Always, mark) } else { depth(format, write, compare, mark) };
    let marks_picture = |with: bool| if with { target(MARK_FORMAT, None, true) } else { None };
    let opaque = |marks: bool| match (marks, lit) {
        (true, false) => "fs_opaque_looks",
        (true, true) => "fs_opaque_hdr_looks",
        (false, false) => "fs_opaque_looks_unmarked",
        (false, true) => "fs_opaque_hdr_looks_unmarked",
    };
    let corners = [wgpu::VertexBufferLayout {
        array_stride: resources::CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &resources::CORNER_ATTRIBUTES,
    }];
    let greater = wgpu::CompareFunction::Greater;
    let planes = |over: Option<Option<wgpu::BlendState>>, layer: Option<Option<wgpu::BlendState>>, lit_share: Option<Option<wgpu::BlendState>>| {
        if !lit {
            return Vec::new();
        }
        [over, layer, lit_share].map(|b| target(hdr::PLANE, b.flatten(), b.is_some())).to_vec()
    };
    let with = |mut first: Vec<Option<wgpu::ColorTargetState>>, more: Vec<Option<wgpu::ColorTargetState>>| {
        first.extend(more);
        first
    };
    let opaque_targets = |marks: bool| with(vec![target(SCENE_FORMAT, None, true), marks_picture(marks)], planes(Some(None), Some(None), Some(None)));
    let blending = |blend: Option<wgpu::BlendState>| vec![target(SCENE_FORMAT, blend, true), None];
    let both = |color| Some(Some(wgpu::BlendState { color, alpha: KEEP }));
    let brightest = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
    let half = |src_factor| wgpu::BlendComponent { src_factor, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add };
    let fragment = |name: &'static str, hdr_name: &'static str| if lit { hdr_name } else { name };
    let made = |layout, fragment: &str, targets: &[Option<wgpu::ColorTargetState>], depth, cuts: bool, no_layer: bool| {
        let mut constants: Vec<(&str, f64)> = looks.clone();
        if !cuts {
            constants.push(("CUTS", 0.0));
        }
        if no_layer {
            constants.push(("NO_LAYER", 1.0));
        }
        let parts = PipelineParts { module, layout, vertex: "vs_mesh_looks", buffers: &corners, fragment: Some(fragment), targets, depth, constants: &constants, whole: true };
        pipeline(gpu, "scene looks", parts)
    };
    // (The opaque draws that are no light layer by pipelines of their own in a set made for a picture's own paths, as
    // `scene_pipelines`.)
    let kinds: &[bool] = if paths == Paths::ALL { &[false] } else { &[false, true] };
    let mut drawn = HashMap::new();
    for mark in [NO_MARK, RAISE, ONCE] {
        let one = |fragment: &str, targets: &[Option<wgpu::ColorTargetState>], write: bool, cuts: bool| made(layout, fragment, targets, depth(format, write, greater, mark), cuts, false);
        let kind = |blend: Blend, cuts, marks_picture| Kind { blend: canvas::blend_code(blend), mark, cuts, one_sided: true, marks_picture, no_layer: false };
        for &marks in marking.made() {
            let targets = opaque_targets(marks);
            for cuts in [false, true] {
                for &no_layer in kinds {
                    drawn.insert(Kind { no_layer, ..kind(Blend::Opaque, cuts, marks) }, made(layout, opaque(marks), &targets, depth(format, true, greater, mark), cuts, no_layer));
                }
            }
        }
        let over = with(
            blending(Some(wgpu::BlendState { color: COVER, alpha: LEFT_BEHIND })),
            planes(both(COVER), Some(Some(wgpu::BlendState { color: half(wgpu::BlendFactor::One), alpha: brightest })), both(half(wgpu::BlendFactor::Zero))),
        );
        let subtract = with(blending(blended(SUBTRACT)), planes(both(SUBTRACT), None, None));
        let add = with(blending(blended(ADD)), planes(both(ADD), Some(Some(wgpu::BlendState { color: ADD, alpha: brightest })), None));
        let hold = with(blending(blended(GREATER)), planes(both(GREATER), None, None));
        if !ordered {
            drawn.insert(kind(Blend::Average, true, false), one(fragment("fs_average_looks", "fs_average_hdr_looks"), &over, false, true));
            drawn.insert(kind(Blend::Subtract, true, false), one(fragment("fs_blend_looks", "fs_blend_hdr_looks"), &subtract, false, true));
            drawn.insert(Kind { blend: HOLD, mark, cuts: true, one_sided: true, marks_picture: false, no_layer: false }, one(fragment("fs_hold_looks", "fs_hold_hdr_looks"), &hold, false, true));
        }
        drawn.insert(kind(Blend::Add, true, false), one(fragment("fs_blend_looks", "fs_blend_hdr_looks"), &add, false, true));
        drawn.insert(kind(Blend::AddQuarter, true, false), one(fragment("fs_blend_looks", "fs_blend_hdr_looks"), &add, false, true));
        let hold_white = with(blending(blended(LESSER)), planes(None, None, None));
        drawn.insert(Kind { blend: HOLD_WHITE, mark, cuts: true, one_sided: true, marks_picture: false, no_layer: false }, one("fs_hold_white_looks", &hold_white, false, true));
    }
    // The marks laid under a mesh's draw only where unmarked, its corners as its looks' pipeline draws them
    // (`scene_pipelines`).
    if marking.with() && !ordered {
        let laid_targets = with(vec![target(SCENE_FORMAT, None, false), None], planes(None, None, None));
        let lay = made(lay_layout, "fs_lay", &laid_targets, depth(format, false, wgpu::CompareFunction::Always, RAISE), true, false);
        drawn.insert(Kind { blend: LAY, mark: RAISE, cuts: true, one_sided: true, marks_picture: false, no_layer: false }, lay);
    }
    drawn
}

/// The canvas's pipelines, one per blend, then the item view's (its picture laid over what is there by its cover),
/// drawing into the graded picture (its whole values). The average is worked out in the shader from what is under the
/// draw (output.wgsl `fs_canvas`) and written as it is.
///
/// With `lit`, HDR's (gpu::hdr): each also writes what it leaves of the 3D's light beside the picture (hdr.wgsl
/// `Painted2`): an opaque draw none (and whether it is text), an averaged one halves it, the item view takes it by its
/// cover; an added or subtracted one leaves the 3D's light but marks the pixel as no longer the 3D world's (whether it
/// is text, and no item view shown: Version 1's world bit, which every 2D write takes as its own); the holds leave it.
fn canvas_pipelines(gpu: &Gpu, module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, lit: bool) -> [wgpu::RenderPipeline; canvas::PIPELINES] {
    let corners = [wgpu::VertexBufferLayout {
        array_stride: canvas::CORNER_BYTES,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &canvas::CORNER_ATTRIBUTES,
    }];
    let blend_of = |code: usize| match code {
        0 | 3 => None,
        2 => blended(SUBTRACT),
        canvas::VIEW_PIPELINE => Some(wgpu::BlendState { color: COVER, alpha: LEFT_BEHIND }),
        canvas::HOLD_PIPELINE => blended(GREATER),
        canvas::HOLD_WHITE_PIPELINE => blended(LESSER),
        _ => blended(ADD),
    };
    let fragment_of = |code: usize| match code {
        canvas::VIEW_PIPELINE if lit => "fs_view_hdr",
        canvas::VIEW_PIPELINE => "fs_view",
        canvas::HOLD_PIPELINE => "fs_black",
        canvas::HOLD_WHITE_PIPELINE => "fs_white",
        _ if lit => "fs_canvas_hdr",
        _ => "fs_canvas",
    };
    let halved = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add };
    let left_of = |code: usize| match code {
        0 => target(hdr::LEFT, None, true),
        3 => target(hdr::LEFT, Some(wgpu::BlendState { color: halved, alpha: halved }), true),
        canvas::VIEW_PIPELINE => target(hdr::LEFT, Some(wgpu::BlendState { color: COVER, alpha: COVER }), true),
        canvas::HOLD_PIPELINE | canvas::HOLD_WHITE_PIPELINE => target(hdr::LEFT, None, false),
        // An added or subtracted draw's `left` laid by its alpha: 1, written as it is; 0 (a light's, hdr.wgsl
        // `LIGHT_2D`), what is there kept.
        _ => Some(wgpu::ColorTargetState {
            format: hdr::LEFT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
                alpha: COVER,
            }),
            write_mask: wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE | wgpu::ColorWrites::ALPHA,
        }),
    };
    std::array::from_fn(|code| {
        pipeline(
            gpu,
            "canvas",
            PipelineParts {
                module,
                layout,
                vertex: "vs_canvas",
                buffers: &corners,
                fragment: Some(fragment_of(code)),
                targets: &if lit { vec![target(SCENE_FORMAT, blend_of(code), true), left_of(code)] } else { vec![target(SCENE_FORMAT, blend_of(code), true)] },
                depth: None,
                constants: &[],
                whole: false,
            },
        )
    })
}

#[cfg(test)]
#[path = "same_plane_check.rs"]
mod same_plane_check;

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// (For the tests) Stages this thread made the old way, counted with the real ones (`old_way_here`).
        pub(super) static OLD_WAY_HERE: Cell<u64> = const { Cell::new(0) };
    }

    /// The mixes further than one switch away are handed over only from carried programs (`further_now`): never, and
    /// said, where no programs file is read or none of the stages of the pictures' own settings came from it; not
    /// before a stage has come from it; never again once they ended this run.
    #[test]
    fn further_mixes_are_handed_over_only_from_carried_programs() {
        // No file in the app, a file cut before its index, SH_PROGRAMS=off: ended, whatever else.
        assert_eq!(further_now(false, false, None, 0), Err(NoFurther::NoFile));
        assert_eq!(further_now(false, false, Some(false), 0), Err(NoFurther::NoFile));
        // A file read, nothing made yet: not yet, and nothing ended.
        assert_eq!(further_now(false, true, None, 0), Ok(false));
        // A Mac that refuses the libraries, or one with other keys (macOS 13, another build's file): the pictures' own
        // programs made, not one stage from the file.
        assert_eq!(further_now(false, true, Some(true), 0), Err(NoFurther::NoneLoaded));
        // The file used: from the first stage it gave.
        assert_eq!(further_now(false, true, None, 12), Ok(true));
        assert_eq!(further_now(false, true, Some(false), 7990), Ok(true));
        // Ended this run: never again, with no second reason.
        assert_eq!(further_now(true, true, Some(false), 7990), Ok(false));
        assert_eq!(further_now(true, false, None, 0), Ok(false));
        assert_eq!(NoFurther::OldWay(3).to_string(), "a batch of further mixes had to make 3 stages the old way");
    }

    /// Behind the title and the Options a batch is of one kind (`Behind::next`): the settings one switch away never
    /// share one with mixes further away. Ending the further mixes (`Behind::end_further`) lets those waiting go and
    /// keeps the settings one switch away; the first reason stands.
    #[test]
    fn a_batch_behind_is_of_one_kind_and_ending_the_further_mixes_keeps_those_one_switch_away() {
        let keys = |n: u8| SetKeys { looks: vec![(n, false)], scene: Vec::new(), area_marks: Vec::new(), ordered: Vec::new(), outputs: Vec::new(), format: wgpu::TextureFormat::Rgba16Float, hdr_on: false };
        let settings = |name: &str, further: bool, sets: &[u8]| BehindSettings { name: name.into(), hdr_on: false, sets: sets.iter().map(|&n| keys(n)).collect(), further };
        let names = |b: &Behind| b.settings.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let mut b = Behind::default();
        b.settings.extend([settings("Smooth", false, &[2, 1]), settings("2 away: a", true, &[4, 3]), settings("2 away: b", true, &[5])]);
        // The batch of the settings one switch away: its sets (the next one last), then none, the further mixes left.
        let batch: Vec<u8> = std::iter::from_fn(|| b.next(false)).map(|k| k.looks[0].0).collect();
        assert_eq!((batch, b.asked.clone(), names(&b)), (vec![1, 2], vec!["Smooth".to_string()], vec!["2 away: a".to_string(), "2 away: b".to_string()]));
        // A batch of further mixes takes none of the settings one switch away either.
        b.settings.push_back(settings("Look", false, &[6]));
        let batch: Vec<u8> = std::iter::from_fn(|| b.next(true)).map(|k| k.looks[0].0).collect();
        assert_eq!((batch, b.asked.len(), names(&b)), (vec![3, 4, 5], 3, vec!["Look".to_string()]));
        // Ended: the further mixes waiting go, those one switch away stay, said once.
        let mut b = Behind::default();
        b.settings.extend([settings("Smooth", false, &[1]), settings("Look", false, &[6]), settings("2 away: a", true, &[3]), settings("3 away: c", true, &[7])]);
        assert_eq!(b.end_further(NoFurther::OldWay(3)), Some(2));
        assert_eq!((names(&b), b.no_further), (vec!["Smooth".to_string(), "Look".to_string()], Some(NoFurther::OldWay(3))));
        assert_eq!((b.end_further(NoFurther::NoFile), b.no_further), (None, Some(NoFurther::OldWay(3))));
        assert_eq!(std::iter::from_fn(|| b.next(false)).count(), 2);
    }

    /// The stages a batch of further mixes makes the old way are counted as the batch's own (`watched`), on whichever
    /// up-front thread makes them; sets asked by anything else, before, beside or after it, are not.
    #[test]
    fn the_stages_a_batch_of_further_mixes_makes_the_old_way_are_counted_as_its_own() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        use std::time::{Duration, Instant};
        let made = |f: &mut Fitted<u8, u8>| {
            let t = Instant::now();
            while f.poll_all() > 0 {
                assert!(t.elapsed() < Duration::from_secs(10), "never made");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // A set whose making takes `n` stages the old way on its thread.
        let old_way = |n: u64| {
            move || {
                OLD_WAY_HERE.with(|o| o.set(o.get() + n));
                0u8
            }
        };
        let batch = std::sync::Arc::new(AtomicU64::new(0));
        let mut f: Fitted<u8, u8> = Fitted::new();
        // The pictures' own settings' set: not the batch's.
        f.ask(1, old_way(5));
        made(&mut f);
        assert_eq!(batch.load(Relaxed), 0);
        // A batch of further mixes, every stage from the file: nothing counted.
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = Some(batch.clone()));
        f.ask(2, old_way(0));
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = None);
        made(&mut f);
        assert_eq!(batch.load(Relaxed), 0);
        // A batch that takes 3 and 4 stages the old way, a set of the pictures' own asked while it is made: 7.
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = Some(batch.clone()));
        f.ask(3, old_way(3));
        f.ask(4, old_way(4));
        OLD_WAY_INTO.with(|w| *w.borrow_mut() = None);
        f.ask(5, old_way(9));
        made(&mut f);
        assert_eq!(batch.load(Relaxed), 7);
    }

    /// The shown pass's regions: the light layers' pixels inside the rectangle drawn, and the strips around them, which
    /// together are the rectangle, each pixel once.
    #[test]
    fn the_shown_pass_regions_cover_the_rectangle_once() {
        let whole = [221, 0, 2482, 1696];
        for layers in [[1281, 704, 1698, 1090], [0, 0, 300, 200], [2400, 1600, 2704, 1696], [0, 0, 2704, 1696], [500, 500, 500, 900], [0, 0, 100, 1696]] {
            let (layered, around) = regions_of(whole, layers);
            let rects: Vec<[u32; 4]> = layered.into_iter().chain(around.into_iter().flatten()).collect();
            let pixels: u64 = rects.iter().map(|r| u64::from(r[2]) * u64::from(r[3])).sum();
            assert_eq!(pixels, u64::from(whole[2] - whole[0]) * u64::from(whole[3] - whole[1]), "{layers:?}");
            for (k, a) in rects.iter().enumerate() {
                assert!(a[0] >= whole[0] && a[1] >= whole[1] && a[0] + a[2] <= whole[2] && a[1] + a[3] <= whole[3], "{layers:?}");
                for b in &rects[k + 1..] {
                    let apart = a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
                    assert!(apart, "{layers:?}: {a:?} and {b:?} overlap");
                }
            }
        }
        // (No light layer's pixel in the rectangle: the whole of it is the rest.)
        assert_eq!(regions_of(whole, [0, 0, 100, 1696]), (None, [Some([221, 0, 2261, 1696]), None, None, None]));
    }

    /// Where the light layers' draws can write: a box before the camera lands where its corners do (the scene's own
    /// sums: x right, y down the picture as the view's y rises), with the margin; one reaching the near plane, anywhere.
    #[test]
    fn the_light_layers_reach_on_the_picture() {
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let lens = camera::Lens { fx: 1.5, fy: 2.0, near: camera::NEAR };
        let area = Area { x: 221.0, y: 0.0, width: 2261.0, height: 1696.0 };
        let size = [2704, 1696];
        assert_eq!(Reach::None.on(Some(lens), [0.0; 2], area, 40.0, size), LayersAt::Nowhere);
        let reach = Reach::None.with(&rows, [[-0.1, -0.1, 2.0], [0.1, 0.1, 2.0], [0.1, -0.1, 4.0]]);
        assert_eq!(reach, Reach::Rays([-0.05, -0.05, 0.05, 0.05]));
        // clip x = 1.5 x / z = -0.075 .. 0.075: 221 + (1 +- 0.075) / 2 x 2261; clip y = -2 y / z = 0.1 .. -0.1.
        assert_eq!(reach.on(Some(lens), [0.0; 2], area, 10.0, size), LayersAt::Within([1256, 753, 1447, 943]));
        assert_eq!(reach.on(None, [0.0; 2], area, 10.0, size), LayersAt::Anywhere);
        assert_eq!(reach.on(Some(lens), [0.0; 2], area, f32::INFINITY, size), LayersAt::Anywhere);
        assert_eq!(reach.with(&rows, [[0.0, 0.0, camera::NEAR]]), Reach::All);
        assert_eq!(Reach::All.on(Some(lens), [0.0; 2], area, 10.0, size), LayersAt::Anywhere);
    }

    /// The sets behind the title and the Options (`prepare_behind`), on the card itself (ignored unless asked for:
    /// `cargo test --release -p engine-gpu behind -- --ignored --nocapture`): none asked until the game is on those
    /// screens (`set_quiet`); then a batch at a time, never more in flight than a batch; nothing of them holds play
    /// (`held`); leaving for play asks no more and the batch in flight is all that is left to wait for; back on the
    /// screens the rest is made, and each settings is named once its sets are (`made_besides`).
    #[test]
    #[ignore]
    fn sets_behind_are_made_a_batch_at_a_time_only_on_the_quiet_screens() {
        use std::time::{Duration, Instant};
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::METAL, ..Default::default() });
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, force_fallback_adapter: false, compatible_surface: None };
        let adapter = crate::device::block_on(instance.request_adapter(&options)).expect("the card answers").expect("an adapter");
        let mut r = Renderer::new(Gpu::open(&adapter).expect("the card opens"), None);
        let (out, format) = ([2704, 1696], wgpu::TextureFormat::Rgba16Float);
        // (The looks as the Lighting and Grounding rows give them: the Native look's, per-pixel lighting and grounding.)
        let settings = |label: &str, picture: engine::picture::Picture| Settings {
            label: label.into(),
            picture,
            black_level: BlackLevel::default(),
            hdr: None,
            looks: engine::looks::Looks::default().in_game(picture.lighting, picture.light_way, picture.grounding.then_some(picture.ground_way)),
        };
        let now = engine::picture::Picture::default();
        let other = engine::picture::Picture { resolution: engine::picture::Resolution::Times(2), ..now };
        let smooth = engine::picture::Picture { smooth_2d: !now.smooth_2d, ..now };
        let ground = engine::picture::Picture { grounding: !now.grounding, ..now };
        let made = |r: &mut Renderer| {
            let t = Instant::now();
            while r.up_front_making() > 0 {
                assert!(t.elapsed() < Duration::from_secs(600), "never made");
                std::thread::sleep(Duration::from_millis(4));
            }
            t.elapsed()
        };
        // The settings in force: asked whole, held.
        for p in r.prepared_of(&settings("in force", now), out, format) {
            r.prepare(p);
        }
        assert!(r.held());
        let own = made(&mut r);
        assert!(!r.held());
        let own_sets = r.asked_sets();
        // One switch away, behind: nothing asked while the game is not on the quiet screens.
        let every = [settings("in force", now), settings("Resolution x2", other), settings("Smooth", smooth), settings("Grounding", ground)];
        let waiting = r.prepare_behind(&every, out, format, |_| false);
        assert!(waiting >= 1, "{waiting} settings wait");
        let sets: usize = r.up.behind.settings.iter().map(|s| s.sets.len()).sum();
        for _ in 0..50 {
            assert_eq!((r.up_front_making(), r.asked_sets()), (0, own_sets));
        }
        // On them: a batch asked.
        r.set_quiet(true);
        let batch = up_front_threads() + 3;
        let started = Instant::now();
        let first = r.up_front_making();
        assert!(first > 0 && first <= batch, "{first} sets in flight, a batch is {batch} at the most");
        assert!(!r.held(), "the sets behind hold nothing");
        // Leaving for play at once: no more asked; the batch in flight is the whole wait.
        r.set_quiet(false);
        let waiting_sets = |r: &Renderer| r.up.behind.settings.iter().map(|s| s.sets.len()).sum::<usize>();
        let left = waiting_sets(&r);
        assert!(left > 0, "more waits behind the batch");
        let drain = made(&mut r);
        for _ in 0..50 {
            assert_eq!(r.up_front_making(), 0, "nothing asked off the quiet screens");
        }
        assert_eq!(waiting_sets(&r), left);
        // Back on them: the rest, a batch at a time, each settings named once made.
        r.set_quiet(true);
        let mut most = first;
        loop {
            let making = r.up_front_making();
            assert!(!r.held(), "the sets behind hold nothing");
            most = most.max(making);
            if making == 0 && r.up.behind.settings.is_empty() && !r.up.behind.batch {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(900), "never made");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(most <= batch, "{most} sets in flight, a batch is {batch} at the most");
        let behind = started.elapsed();
        let names = r.made_besides();
        assert_eq!(names.len(), waiting, "{names:?}");
        assert_eq!(r.asked_sets(), own_sets, "the sets behind let go, the settings in force's own kept");
        // The switch itself: its sets come back from the Mac's store.
        for p in r.prepared_of(&every[1], out, format) {
            r.prepare(p);
        }
        assert!(r.held());
        let switch = made(&mut r);
        eprintln!(
            "[behind] the settings in force {own_sets} sets in {:.2} s; behind {waiting} settings, {sets} sets, in {:.2} s; {most} in flight at the most (a batch: {batch}); leaving waited {:.3} s for the batch in flight with {left} sets left to ask; the switch then {:.2} s",
            own.as_secs_f64(),
            behind.as_secs_f64(),
            drain.as_secs_f64(),
            switch.as_secs_f64()
        );
    }

    /// While other settings' sets are marked to be let go (`mark`), a set the pictures' own settings name is kept by
    /// its name (`keep`): one the batch asked first, and one not asked yet; the batch's others go.
    #[test]
    fn a_set_named_as_the_pictures_own_is_kept_whoever_asked_it_first() {
        use std::time::{Duration, Instant};
        let made = |f: &mut Fitted<u8, u8>| {
            let t = Instant::now();
            while f.poll_all() > 0 {
                assert!(t.elapsed() < Duration::from_secs(10), "never made");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let mut f: Fitted<u8, u8> = Fitted::new();
        f.ask(1, || 1);
        made(&mut f);
        // The sets behind: those asked so far marked, then the batch's own asked (2 and 3).
        f.mark();
        f.ask(2, || 2);
        f.ask(3, || 3);
        // The pictures' own settings name 2 (the batch asked it first) and 4 (asked now).
        f.keep(2);
        f.keep(4);
        f.ask(4, || 4);
        made(&mut f);
        assert_eq!(f.drop_unmarked(), 1, "the batch's other set let go");
        assert!(f.asked(&1) && f.asked(&2) && !f.asked(&3) && f.asked(&4));
        // (Nothing marked any more: naming keeps nothing by itself.)
        f.keep(9);
        assert!(!f.asked(&9) && f.drop_unmarked() == 0);
    }

    /// What is counted of the sets (`weighed`: the programs made and asked) never moves without `changes` moving: a
    /// set asked, made, let go; so a count kept until `changes` moves is the count (`Renderer::preparing`). One made,
    /// one let go and one asked between two looks leave the numbers of sets as they were and the count not.
    #[test]
    fn the_count_of_programs_never_moves_without_its_changes() {
        use std::time::{Duration, Instant};
        let made = |f: &mut Fitted<u8, u8>| {
            let t = Instant::now();
            while f.poll_all() > 0 {
                assert!(t.elapsed() < Duration::from_secs(10), "never made");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let mut f: Fitted<u8, u8> = Fitted::new();
        let mut last = (f.weighed(), f.changes);
        let mut moved = |f: &Fitted<u8, u8>, what: &str| {
            let now = (f.weighed(), f.changes);
            assert!(now.1 != last.1, "{what}: the changes did not move");
            let counted = now.0 != last.0;
            last = now;
            counted
        };
        f.ask(1, || 1);
        assert!(moved(&f, "asked"));
        made(&mut f);
        assert!(moved(&f, "made"));
        // With weights of their own: one being made, one made and to be let go.
        f.mark();
        f.ask(2, || 2);
        made(&mut f);
        f.weights.insert(2, 5);
        f.ask(3, || 3);
        f.weights.insert(3, 7);
        let before = (f.made.len(), f.making.len(), f.weighed(), f.changes);
        // Between two looks: 3 made, 2 and 3 let go, 4 asked and made, 5 asked. As many sets made and being made as
        // before; other programs.
        made(&mut f);
        assert_eq!(f.drop_unmarked(), 2);
        f.ask(4, || 4);
        made(&mut f);
        f.ask(5, || 5);
        assert_eq!((f.made.len(), f.making.len()), (before.0, before.1), "the numbers of sets as they were");
        assert!(f.weighed() != before.2 && f.changes != before.3, "the count moved, and the changes with it");
        made(&mut f);
        // Nothing asked, made or let go: neither moves.
        let still = (f.weighed(), f.changes);
        f.poll_all();
        f.keep(9);
        assert_eq!(f.drop_unmarked(), 0);
        assert!((f.weighed(), f.changes) == still);
    }

    /// The pictures' own settings switched while sets behind are being made (third review, Dec 2), on the card itself
    /// (ignored unless asked for: `cargo test --release -p engine-gpu whoever_asked -- --ignored --nocapture`), the
    /// looks made aside as the window makes them: the switched settings' sets are theirs by name, so those the batch
    /// behind asked first, and the look's general set the picture's drawing asks before `prepare`, stay made when the
    /// batch is let go. (Kept only where `prepare` itself asked them first, they were let go with the batch and asked
    /// again from the store, the picture drawn without its look meanwhile.)
    #[test]
    #[ignore]
    fn the_switched_settings_sets_are_kept_whoever_asked_them_first() {
        use std::time::{Duration, Instant};
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::METAL, ..Default::default() });
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, force_fallback_adapter: false, compatible_surface: None };
        let adapter = crate::device::block_on(instance.request_adapter(&options)).expect("the card answers").expect("an adapter");
        let mut r = Renderer::new(Gpu::open(&adapter).expect("the card opens"), None);
        r.set_looks_aside(true);
        let (out, format) = ([2704, 1696], wgpu::TextureFormat::Rgba16Float);
        let settings = |label: &str, picture: engine::picture::Picture| Settings {
            label: label.into(),
            picture,
            black_level: BlackLevel::default(),
            hdr: None,
            looks: engine::looks::Looks::default().in_game(picture.lighting, picture.light_way, picture.grounding.then_some(picture.ground_way)),
        };
        let now = engine::picture::Picture::default();
        let ground = engine::picture::Picture { grounding: !now.grounding, ..now };
        // The settings in force, made.
        for p in r.prepared_of(&settings("in force", now), out, format) {
            r.prepare(p);
        }
        let t = Instant::now();
        while r.up_front_making() > 0 {
            assert!(t.elapsed() < Duration::from_secs(600), "never made");
            std::thread::sleep(Duration::from_millis(4));
        }
        // Grounding one switch on, behind: its first batch in flight (the look's general sets are the first asked).
        let every = [settings("in force", now), settings("Grounding", ground)];
        assert!(r.prepare_behind(&every, out, format, |_| false) >= 1);
        r.set_quiet(true);
        assert!(r.up_front_making() > 0 && r.up.behind.batch, "a batch in flight");
        // The switch to it, as a picture makes it: the look's general sets first (`draw_as`), then `prepare`.
        let switched = r.prepared_of(&every[1], out, format);
        let keys: Vec<SetKeys> = switched.iter().map(|p| r.set_keys(p)).collect();
        let looks: Vec<(u8, bool)> = keys.iter().flat_map(|k| k.looks.clone()).collect();
        let scenes: Vec<(Paths, bool, bool)> = keys.iter().flat_map(|k| k.scene.iter().map(|&(paths, lit, marking, _, _)| (paths, lit, marking))).collect();
        let in_force: Vec<(u8, bool)> = r.prepared_of(&every[0], out, format).iter().flat_map(|p| r.set_keys(p).looks).collect();
        assert!(looks.iter().any(|k| !in_force.contains(k)), "the switch gives a look's general set the settings in force have not: {looks:?}");
        for &(flags, lit) in &looks {
            r.make_looks(flags, lit);
        }
        for p in &switched {
            r.prepare(p.clone());
        }
        // Until every batch is made and let go: a set of the switched settings, once made, stays made.
        let (mut looks_seen, mut scenes_seen) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        let started = Instant::now();
        loop {
            let making = r.up_front_making();
            for k in &looks {
                let made = r.looks_gpu.as_ref().is_some_and(|g| g.sets.contains_key(k));
                assert!(made || !looks_seen.contains(k), "the look's general set {k:?} was let go with the sets behind");
                if made {
                    looks_seen.insert(*k);
                }
            }
            for k in &scenes {
                let made = r.fitted_scene.made.contains_key(k);
                assert!(made || !scenes_seen.contains(k), "the scene's set {k:?} was let go with the sets behind");
                if made {
                    scenes_seen.insert(*k);
                }
            }
            if making == 0 && r.up.behind.settings.is_empty() && !r.up.behind.batch {
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(900), "never made");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(looks.iter().all(|k| looks_seen.contains(k)) && scenes.iter().all(|k| scenes_seen.contains(k)), "every one made");
        // Nothing of theirs is left to ask.
        let asked = r.asked_sets();
        for k in &keys {
            r.ask_keys(k);
        }
        assert_eq!(r.asked_sets(), asked, "the switched settings' sets all kept");
        eprintln!("[kept] {} looks' general sets and {} scene sets of the switched settings stayed made through the batches behind ({:.2} s)", looks_seen.len(), scenes_seen.len(), started.elapsed().as_secs_f64());
    }
}
