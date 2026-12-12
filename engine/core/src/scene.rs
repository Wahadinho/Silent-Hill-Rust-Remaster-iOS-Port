// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! What exists this step: the game hands the engine one `Frame` per game step, plain data in real 3D, never draw
//! commands. The camera, the rooms, the models, the characters' bones, the lights, the environment (ambient, tint,
//! fog) and the effects (`Item`s: sprites, streaks, decals) are all in world space, so a renderer keeps depth, facing
//! and places to the end. No depth keys, no layers and no screen pixels live here: the depth buffer decides what is in
//! front.
//!
//! Units: world places in metres as `f32`, on the game's own axes (the renderer converts axes once). Each is converted
//! exactly from the game's integers at the hand-over, one function each: `metres_from_256ths` (chunk, view and model
//! places), `metres_from_4096ths` (world places), `rotation_from_q12` (4096 = 1), `fraction_from_q12`,
//! `radians_from_angle` (4096 = a full turn), `colour_from_bytes` (255 = full) and `tint_from_bytes` (128 = the
//! picture as it is).
//!
//! `Frames` keeps the previous and the current frame and blends between them at the screen's rate: things are matched
//! by their stable `Id`; where they are and how they turn is filled in (places lerped, rotations by normalized
//! quaternion lerp, bones per bone); how they look is the current step's. A camera `cut` snaps everything; the view
//! (camera, light, fog) is filled in only from a step that handed one.
//!
//! Fixed numbers here, who decided them: none of the game's. 256, 4096 and the full turn of 4096 are the game's own
//! units, read back exactly; nothing here holds a size, count or cap.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

// ---- Units: the game's integers to metres ----

/// A length in the game's 1/256 m (chunk, view and model places) as metres.
pub fn metres_from_256ths(v: i32) -> f32 {
    (v as f64 / 256.0) as f32
}

/// A length in the game's 1/4096 m (world places) as metres.
pub fn metres_from_4096ths(v: i32) -> f32 {
    (v as f64 / 4096.0) as f32
}

/// A place in the game's 1/256 m as metres.
pub fn place_from_256ths(p: [i32; 3]) -> [f32; 3] {
    p.map(metres_from_256ths)
}

/// A place in the game's 1/4096 m as metres.
pub fn place_from_4096ths(p: [i32; 3]) -> [f32; 3] {
    p.map(metres_from_4096ths)
}

/// A number in the game's 4.12 fixed point (4096 = 1) as a fraction: a fade, a strength, a matrix entry.
pub fn fraction_from_q12(v: i32) -> f32 {
    (v as f64 / 4096.0) as f32
}

/// The game's rotation matrix (4.12, 4096 = 1, rows as the game keeps them) as ours.
pub fn rotation_from_q12(m: [[i32; 3]; 3]) -> [[f32; 3]; 3] {
    m.map(|row| row.map(fraction_from_q12))
}

/// The game's angle (4096 = a full turn) in radians.
pub fn radians_from_angle(a: i32) -> f32 {
    (a as f64 / 4096.0 * std::f64::consts::TAU) as f32
}

/// The game's colour bytes as a colour (255 = full).
pub fn colour_from_bytes(c: [u8; 3]) -> [f32; 3] {
    c.map(|b| b as f32 / 255.0)
}

/// The game's colour bytes as a multiplier of a picture (128 = the picture as it is, up to almost 2), as
/// `draw2d::Tint` reads them.
pub fn tint_from_bytes(c: [u8; 3]) -> [f32; 3] {
    c.map(|b| b as f32 / 128.0)
}

// ---- Places and names ----

/// A place and a turn: `rotation` rows times a point, then `translation` (metres). Rows are kept as the game keeps
/// its matrices, so `apply` is the game's own "turn, then move".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub rotation: [[f32; 3]; 3],
    pub translation: [f32; 3],
}

impl Transform {
    /// No turn, at the origin.
    pub const IDENTITY: Transform =
        Transform { rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], translation: [0.0; 3] };

    /// The game's transform: rotation in 4.12, translation in 1/256 m (chunks, views, bones).
    pub fn from_256ths(rotation: [[i32; 3]; 3], translation: [i32; 3]) -> Transform {
        Transform { rotation: rotation_from_q12(rotation), translation: place_from_256ths(translation) }
    }

    /// The game's transform: rotation in 4.12, translation in 1/4096 m (world places).
    pub fn from_4096ths(rotation: [[i32; 3]; 3], translation: [i32; 3]) -> Transform {
        Transform { rotation: rotation_from_q12(rotation), translation: place_from_4096ths(translation) }
    }

    /// The point `p` in this transform's parent: turned, then moved.
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| {
            self.rotation[r][0] * p[0] + self.rotation[r][1] * p[1] + self.rotation[r][2] * p[2] + self.translation[r]
        })
    }
}

impl Default for Transform {
    fn default() -> Transform {
        Transform::IDENTITY
    }
}

/// A thing's stable name across steps, from the game (its kind and its slot, or a chunk and an instance), never
/// guessed. The same thing keeps its id from step to step, so the drawing can blend it; an id appears once per list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    /// The id of thing `number` of `kind`: the kind in the top 16 bits, the number in the 48 below.
    pub fn of(kind: u16, number: u64) -> Id {
        debug_assert!(number < 1 << 48, "number {number} past 48 bits");
        Id((kind as u64) << 48 | (number & ((1 << 48) - 1)))
    }
}

/// A mesh by our record name (`<kind>/<name>`), loaded once by the engine off the game's thread. Cheap to clone, so
/// the game keeps its names and hands a copy each step.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshName(pub Arc<str>);

/// A picture by our record name (`<kind>/<name>`), loaded once by the engine off the game's thread. Cheap to clone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PictureName(pub Arc<str>);

macro_rules! record_name {
    ($name:ident) => {
        impl $name {
            pub fn new(name: &str) -> $name {
                $name(Arc::from(name))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(name: &str) -> $name {
                $name::new(name)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}
record_name!(MeshName);
record_name!(PictureName);

// ---- Materials ----

/// How a surface or a 2D draw meets what is behind it: the game's own blends, chosen per material by its data
/// (shared with `draw2d`). Average: half behind plus half new; Add: behind plus new; Subtract: behind minus new;
/// AddQuarter: behind plus a quarter of new. Every subtract is held at black before anything later is laid over it, as
/// the console held every write, so what was taken past black never darkens what is added after (the acid's light over
/// what it took away, the lens flare's spot under its light). SubtractHeld: the same as Subtract (the name its first
/// users were written with).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    #[default]
    Opaque,
    Add,
    Subtract,
    Average,
    AddQuarter,
    SubtractHeld,
}

/// How a model or character looks this step, the game's own values: its blend, its fade (0 none .. 1 whole, the
/// game's 4096ths), whether the game dithers it (the renderer lays a dithered write by it), and whether the rules made
/// its whole model see-through or solid (`whole`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub blend: Blend,
    pub fade: f32,
    pub dither: bool,
    /// The whole model made see-through (`Some(true)`: every face blended by `blend`, every texel of its pictures
    /// blended, black included, as the game marks every colour of its palette) or solid (`Some(false)`: no face
    /// blends, every colour's mark taken away, so a black one marked see-through becomes clear) by the rules; `None`:
    /// as loaded, each face and texel as its model holds them.
    pub whole: Option<bool>,
    /// A light the game draws as its own layer (a lamp's added model), by HDR's name for that kind of light
    /// (engine::hdr `KINDS`); none: not a light.
    pub light: Option<&'static str>,
    /// A model drawn as part of a character's drawing (what one holds): Steady 3D's Moving Only takes it as the
    /// character's (engine::picture `steady_jobs`). Every character is.
    pub with_character: bool,
}

impl Default for Look {
    /// Opaque, whole, no dither.
    fn default() -> Look {
        Look { blend: Blend::Opaque, fade: 1.0, dither: false, whole: None, light: None, with_character: false }
    }
}

/// The marking (a material setting of the game's): `Raise` draws and marks the spot; `Once` draws only where nothing
/// is marked yet and marks where it draws, so a blood drop's first light is added once and of the gun smoke's puffs
/// laid over one another only the first lays its fog there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Raise,
    Once,
}

// ---- What exists ----

/// The camera: where it is and how it turns in the world (camera to world), the game's projection distance (in lines
/// of the logical screen: 224 unless the borders or an event narrow it, the game's numbers) and the logical screen
/// (the game's, 320x224 unless a state says otherwise). `cut`: this step jumped, so nothing is blended into it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub world: Transform,
    pub distance: f32,
    pub screen: [f32; 2],
    pub cut: bool,
}

impl Camera {
    /// The vertical angle of view in radians: the logical screen's height seen from the projection distance.
    pub fn vertical_view_angle(&self) -> f32 {
        2.0 * (self.screen[1] / 2.0).atan2(self.distance)
    }
}

/// A room: a chunk instance, whole, its mesh placed in the world, with the groups of the mesh shown this step (the
/// game's group numbers).
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: Id,
    pub mesh: MeshName,
    pub world: Transform,
    pub groups: Vec<u16>,
}

/// A single model (a map object, a held item): its mesh placed in the world, and its look.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: Id,
    pub mesh: MeshName,
    pub world: Transform,
    pub look: Look,
    /// It jumped this step (the game moved it, not walked it): drawn where it is, never blended from where it was.
    pub cut: bool,
}

/// One mesh of a character, bent by bone `bone` (an index into the character's `bones`).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub mesh: MeshName,
    pub bone: u16,
}

/// A character: its meshes, each on a bone, the bones' places in the world this step (the game's pose), and its look.
/// The bending is the renderer's (in a shader); the game hands over only the pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    pub id: Id,
    pub meshes: Vec<Part>,
    pub bones: Vec<Transform>,
    pub look: Look,
    /// It jumped this step (a warp, a new animation that starts elsewhere): drawn as it is, never blended.
    pub cut: bool,
}

/// A light's kind as the game has it: a point light (lighting a place by its offset from the light: the flashlight,
/// the lighter, a scene's lamp) or a light from one way (lighting a surface by its facing along the light's direction
/// alone, wherever it is: the game's second kind).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LightKind {
    #[default]
    Point,
    Spot,
}

/// A light as data, the game's own values converted: its kind, place (metres), direction (a unit vector), colour (the
/// game's colour rows a lit thing is coloured by, 1 = as it is) and strength (as the game set it: its 4096ths as a
/// fraction, 1 = full). A surface is lit by the game's own formula with these, corner by corner; the formula decides
/// how far the light reaches. Its `id` finds it in the step before, so its values are blended between steps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub id: Id,
    pub kind: LightKind,
    pub place: [f32; 3],
    pub direction: [f32; 3],
    pub colour: [f32; 3],
    pub strength: f32,
    /// What the light is, by HDR's name for that source of the world's light (engine::hdr `SOURCES`: the flashlight,
    /// the lighter, the place's own light...; empty: not said).
    pub source: &'static str,
    /// The character who carries the light on his body, and which of his bones may shadow it (the looks' shadows,
    /// engine::looks: a chest light is never shadowed by the chest it sits in, but by the arms and what they hold);
    /// none: a light placed in the world.
    pub carried: Option<Carried>,
}

/// Who carries a light (`Light::carried`): the character, and his bones that may shadow it, a bit each (bone 0 the
/// lowest bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub by: Id,
    pub casting_bones: u64,
    /// The model he holds (the gun, the knife...): it casts as his arms do.
    pub held: Id,
    /// His bone the light sits on (the flashlight: his torso).
    pub bone: u32,
}

/// The fog, the game's own values per area: on or off, its near and far distances (metres of view depth, as the
/// rules keep them), its colour, its ramp (how much fog, 0 none .. 1 all, at each `step` metres of view depth from the
/// eye, read between its entries; all fog past the last), its intensity (fog laid over everything before depth adds
/// its own, 0 .. 1) and the place the characters' fog is taken toward (the player's middle: a character just behind
/// the player is fogged as the player is; none: each character by its own depth).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fog {
    pub on: bool,
    pub near: f32,
    pub far: f32,
    pub colour: [f32; 3],
    pub ramp: Vec<f32>,
    pub step: f32,
    pub intensity: f32,
    pub focus: Option<[f32; 3]>,
}

impl Fog {
    /// How much fog at view depth `depth` metres (0 .. 1): the ramp read between its entries, all fog past its last,
    /// with the intensity added; none with the fog off.
    pub fn at(&self, depth: f32) -> f32 {
        if !self.on {
            return 0.0;
        }
        (self.ramp_at(depth) + self.intensity).min(1.0)
    }

    /// The ramp alone at view depth `depth` metres (0 .. 1), without the intensity: read between its entries, all
    /// fog past its last; none with the fog off or no ramp.
    pub fn ramp_at(&self, depth: f32) -> f32 {
        if !self.on || self.ramp.is_empty() || self.step <= 0.0 {
            return 0.0;
        }
        let at = depth.max(0.0) / self.step;
        let i = at.floor() as usize;
        if i >= self.ramp.len() {
            return 1.0;
        }
        let next = self.ramp.get(i + 1).copied().unwrap_or(1.0);
        self.ramp[i] + (next - self.ramp[i]) * (at - i as f32)
    }

    /// How far the game draws with this fog on (view depth, metres): it draws nothing past the fog's far distance
    /// (V2's gfx/mesh.rs `visible_quad`, a quad by its farthest corner).
    /// None with the fog off.
    pub fn drawn_to(&self) -> Option<f32> {
        (self.on && self.far > 0.0).then_some(self.far)
    }

    /// The view depth (metres) from which everything is all fog: the ramp's end (none with the fog off).
    pub fn whole(&self) -> Option<f32> {
        (self.on && self.step > 0.0).then_some(self.ramp.len() as f32 * self.step)
    }
}

/// The light everywhere: the ambient level (1 = the picture as it is), the tint (a colour multiplying all light), the
/// brightest any light makes a thing (1 = the picture as it is; the game's darkness) and the fog.
///
/// `brightness`: the game's Brightness Level as it shows on the world this step: the grey the game lays over the world
/// (0 .. 1 of the colour range: the game's 0-255 grey, its Brightness Level times 8 plus 4 where the place's light
/// allows it, 0 where it does not). The game lays it as one of its 2D draws; the relit pass takes it into account.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub ambient: f32,
    pub tint: [f32; 3],
    pub brightest: f32,
    pub fog: Fog,
    pub brightness: f32,
}

impl Default for Environment {
    /// The pictures as they are: full ambient light, no tint, no cap, no fog, no grey laid over.
    fn default() -> Environment {
        Environment { ambient: 1.0, tint: [1.0; 3], brightest: f32::INFINITY, fog: Fog::default(), brightness: 0.0 }
    }
}

/// One band of a depth rule: from `from` metres of view depth (up to the next band's), the item takes `picture` and
/// is `lines` big, in lines of the logical screen (the game's own sizes; at depth d that is `lines * d / distance`
/// metres), showing the texels at `places` (same order as a sprite's; none: the item's own).
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub from: f32,
    pub picture: PictureName,
    pub lines: f32,
    pub places: Option<[[f32; 2]; 4]>,
}

/// Where the game picks an item's picture or size by how far it is (snow, rain, flies), the rule travels as data and
/// the renderer applies it at the depth it draws: the band whose `from` is the deepest not past the depth. Before the
/// first band, the first band. A band's `lines` replace the shape's size (a sprite's both sides, a streak's width).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepthBands {
    pub bands: Vec<Band>,
}

impl DepthBands {
    /// The band at view depth `depth` metres (none when there are no bands).
    pub fn at(&self, depth: f32) -> Option<&Band> {
        self.bands.iter().take_while(|b| b.from <= depth).last().or(self.bands.first())
    }
}

/// An effect's shape, in real 3D (world metres). A sprite faces the camera at `place` (its middle, or its top left
/// corner where the game drew it from its point down and right: `from_corner`), `size` wide and high, showing the
/// picture area at `places` (texels of the picture; top left, top right, bottom left, bottom right). A streak runs
/// from `from` to `to`, `width` wide, showing the picture area at `places` (the `from` end's two corners first), in
/// the colour `colours` gives each end (the game's bytes, 128 the picture as it is; the `from` end's first), spread
/// along it. A
/// decal lies on its four `corners` (same order) showing the picture at `places`. A shaded decal is a decal with a
/// colour at each corner (the game's bytes, 128 the picture as it is), spread across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Sprite { place: [f32; 3], size: [f32; 2], places: [[f32; 2]; 4], from_corner: bool },
    Streak { from: [f32; 3], to: [f32; 3], width: f32, places: [[f32; 2]; 4], colours: [[u8; 3]; 2] },
    Decal { corners: [[f32; 3]; 4], places: [[f32; 2]; 4] },
    Shaded { corners: [[f32; 3]; 4], places: [[f32; 2]; 4], colours: [[u8; 3]; 4] },
}

/// An effect (blood, snow, rain, splashes, flies, glows, a flame): its shape, its picture, its colour (a multiplier of
/// the picture, 1 = as it is: `tint_from_bytes`), its blend, whether the game dithers it, the blood's
/// marking, and the game's depth rule when it has one. Items keep the game's order; a thing drawn in several passes
/// (a blood drop's Add, Subtract, Subtract, Add) is one item per pass, each with its own id.
///
/// `lit` (a glow's quad): its colour is its colour under the ambient light, faded by the fog as the game fades its
/// whole group; the renderer adds the lights and lays the fog's colour over it by the fog at its own depth, as over a
/// see-through shape, and draws none of it past the fog's far distance. Otherwise its colour already holds the game's
/// light and fog for it (snow, rain, blood, the flame) and is drawn as it is. `nearer`: metres it is drawn nearer the
/// camera in depth only (the game's own bias: a blood drop over the ground it lies on), never moved on the screen;
/// `IN_FRONT`: in front of everything in the scene. `layer`: the layer of its picture it is drawn from (the game's
/// colour row of it; 0 the first).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub shape: Shape,
    pub picture: PictureName,
    pub colour: [f32; 3],
    pub blend: Blend,
    pub dither: bool,
    pub mark: Option<Mark>,
    pub bands: Option<DepthBands>,
    pub lit: bool,
    pub nearer: f32,
    /// Where the game draws it among the faces around it whatever its own depth, as a view depth in metres: it is
    /// seen where nothing stands nearer than that (the light's reflection and ring on the water, linked at a fixed
    /// place of the game's drawing order). None: at its own depth, `nearer` nearer.
    pub ordered_at: Option<f32>,
    /// How much nearer than its own depth the game lays it in its drawing order, in metres, where its own rule moves
    /// it there and only there (the bias of the table entry the game links it at: negative farther): where it is laid
    /// among the see-through draws, never its depth. None: `nearer`.
    pub ordered_nearer: Option<f32>,
    pub layer: u32,
    /// It started again elsewhere this step (a snowflake or raindrop spawned anew): drawn as it is, never blended.
    pub cut: bool,
    /// A flake of the fire (`Frame::fire` says which fire): drawn over what stands a little in front of it, and at the
    /// fire's size, as far as the renderer's flames say (the owner's look, gpu `Flames`; none: at its own depth, the
    /// game's size).
    pub flame: bool,
    /// A light the game draws as its own layer (the flashlight's flare, a flame, a muzzle flash...), by the name HDR's
    /// settings give that kind of light (engine::hdr `KINDS`); none: not a light.
    pub light: Option<&'static str>,
}

/// The fire burning this step, whose flakes are the step's `Item::flame` items: which of the game's fires it is, by
/// the name the game gives it (the owner's look is set for each: gpu `Flames`), and the foot of its column (world
/// metres: the middle of its base), round which the renderer takes the fire's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burning {
    pub name: &'static str,
    pub foot: [f32; 3],
}

/// An item's `nearer` for one the game draws in front of everything in the scene (the last of its drawing order, as
/// the lens flare's pieces): whatever stands at its place, it is seen. Farther than anything is from the camera.
pub const IN_FRONT: f32 = 1.0e6;

/// A trail on the picture (the game's own frame operation, `Frame::feedback`): the last step's whole picture drawn back
/// at half over this step's 3D picture, as `Frame::relit` lays it, and then the picture left at a floor (the game's
/// subtract and add rectangles of one grey). Values of the game's colours, 8 bits, 0 none: what the last step's fade took
/// off the picture it left (`darkened`, the part of the game's read-back the 3D picture does not hold), and the floor.
/// `level`: the game's colour the laid picture is drawn in, of 128 (128: as it is). `own`: the game lays this step's
/// own picture over itself, not the last step's (its camera jumped: the last picture is of another view).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feedback {
    pub darkened: u8,
    pub floor: u8,
    pub level: u8,
    pub own: bool,
}

impl Default for Feedback {
    /// The last step's picture as it is, no floor.
    fn default() -> Feedback {
        Feedback { darkened: 0, floor: 0, level: 128, own: false }
    }
}

/// A picture kept and laid back as it dissolves (the game's own frame operation, `Frame::kept`): a step's 3D picture
/// kept, then laid over later steps' 3D pictures at the game's own level of 128 (the level's share of the kept
/// picture, the rest of the step's own; 128: the kept picture alone). Over the 3D, under the 2D, before the trail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// This step's 3D picture is kept.
    Keep,
    /// The kept picture is laid over this step's 3D picture.
    Lay { level: u8 },
}

/// The motion blur (the game's own frame operation, `Frame::blur`): the whole picture last shown drawn again behind
/// everything this step draws, tinted by the game's own colour `level` of 128 (128: as it is; the game's 127 on a
/// darkening frame). Asked once per game step, never per displayed frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blur {
    pub level: u8,
}

/// The game's clock this step: its step (the rules' tick), which the drawing knows a new step by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub step: u64,
}

/// A light from one way in the item view: the way it travels (a unit vector in the view's space; it lights a surface
/// by how squarely the surface faces back along it) and its colour, as strong as the game set it (1 = the picture as
/// it is).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemLight {
    pub direction: [f32; 3],
    pub colour: [f32; 3],
}

/// A model shown in the item view: its mesh placed in the view's own space (metres, turned and sized as the game
/// sets it), lit by its own lights and the view's ambient light, and whether its see-through texels blend (the game's
/// choice per thing shown: otherwise they are drawn solid; a part whose own shapes blend always blends).
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub id: Id,
    pub mesh: MeshName,
    pub world: Transform,
    pub lights: Vec<ItemLight>,
    pub see_through: bool,
}

/// A second 3D view (rules-track E3: the item picked up turning before the camera, the inventory's ring and the
/// equipped weapon, the results' special items): its own camera (its place and turn in the view's own space, the
/// game's projection distance and logical screen), its own ambient light (1 = the picture as it is) and its own depth,
/// with nothing of the world's light or fog. It is drawn between the 2D layers: over the canvas's draws on
/// `layer` and the layers behind it, under the layers in front of it. `drawn_as`: a part whose material names the first
/// picture of a pair is drawn from the second (the game read the second where the first is drawn from).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemView {
    pub camera: Camera,
    pub ambient: f32,
    pub shown: Vec<Shown>,
    pub layer: u16,
    pub drawn_as: Vec<(PictureName, PictureName)>,
}

/// Everything that exists this step, handed from the game to the engine once per game step (`Services::scene`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub camera: Camera,
    pub rooms: Vec<Room>,
    pub models: Vec<Model>,
    pub characters: Vec<Character>,
    pub lights: Vec<Light>,
    pub environment: Environment,
    /// The world drawn this step, and with it the game's screen effects (Version 1 lays them only in the world's
    /// drawing, after its rooms): the sky (the fog's colour behind everything) and the Brightness Level's grey over
    /// the world. A step that draws characters but no world (the loading screen's Harry running) lays neither.
    pub screen_effects: bool,
    /// The world drawn is one of the town's streets, whose fog is the day's own: the display's Black Level leaves it
    /// as drawn there (gpu::black_level).
    pub streets: bool,
    /// The world stands paused behind this step's screen and comes back as it was left: the status screen (with its
    /// loading) and the paper map, whose steps run in place of play's and return to it; the steps entering and leaving
    /// them too. The renderer's stores keep what they hold of the world through such a step (gpu::ground).
    pub world_paused: bool,
    pub items: Vec<Item>,
    /// The fire whose flakes are among `items` (none: no flake of a fire this step).
    pub fire: Option<Burning>,
    pub blur: Option<Blur>,
    pub clock: Clock,
    /// The item view, on the steps it shows.
    pub item_view: Option<ItemView>,
    /// The pictures drawn from a layer the game chooses this step (a picture baked step by step, by its name): every
    /// part drawn from such a picture takes that layer, whatever its material says.
    pub picture_layers: Vec<(PictureName, u32)>,
    /// The picture of the game step before drawn at half over this step's 3D picture, once a step: over the 3D, under
    /// the 2D; where the step before drew nothing, this step's picture stays as it is (the game's own
    /// picture-lit-over-itself, asked step by step).
    pub relit: bool,
    /// The trail the game leaves on the picture (`Feedback`), asked step by step like `relit`.
    pub feedback: Option<Feedback>,
    /// The picture kept this step, or the kept picture laid over this step's (`Kept`), asked step by step.
    pub kept: Option<Kept>,
    /// The 3D picture softened: it is laid back over itself a screen pixel each way, four equal parts of it, once a
    /// step: over the 3D, under the 2D (the game's own blurred picture of a vision, asked step by step).
    pub softened: bool,
    /// A place the game asks this step's picture about (`Probe`): is it still in sight once everything the step draws
    /// is drawn? The drawing answers for the step's own scene when it is handed over; the game reads the answer at its
    /// next step. None: nothing asked.
    pub sight: Option<Probe>,
    /// The rooms, models, characters and items in the one order the game handed them over (`hand_room` and the
    /// others): the k-th `Handed::Item` here is `items[k]`. Where faces of two things lie in one plane, the game's
    /// drawing shows the one handed over first (Version 1 links each thing's faces in front of those linked before).
    pub handed: Vec<Handed>,
    /// The place the world drawn is in, by the game's name of its map (`map6_s04`; empty: none): HDR's settings of a
    /// place of its own.
    pub place: String,
    /// The light the place's flat added models are (a lamp's light the game draws as a model of its own, every texel
    /// added in its own colours with no light or fog: the carousel's lights, the boiler room's lamps), by HDR's name
    /// for that kind of light (engine::hdr `KINDS`); none: the place has no such light. HDR's alone: the effects'
    /// area (engine::picture `Effects`) does not take it.
    pub added_light: Option<&'static str>,
    /// The items that are a light of HDR's alone (`hand_light`): each one's place in `items` and HDR's name for its
    /// kind of light, in the order handed over.
    pub lights_alone: Vec<(usize, &'static str)>,
    /// The kinds of effect (an item's `Id` kind) that keep today's texels, the one below the place: every other effect
    /// takes its texels as Version 1's drawing takes them, the nearest (gpu scene.wgsl `texel_at`). The game's list.
    pub today_texels: &'static [u16],
    /// The kinds of light (engine::hdr `KINDS`) the effects' area keeps out as it does today, the one below the place:
    /// every other kind the game hands to HDR alone (`added_light`, `lights_alone`) or draws as a 2D light
    /// (draw2d `Canvas::add_light`, `add_plain_light`) is in the area as Version 1's light layers are (its marks, and in
    /// the 2D the area's write: gpu canvas.rs `AREA_LIGHT`). The game's list.
    pub dots_kept_today: &'static [&'static str],
    /// The meshes whose flat added light models keep today's drawing (the card's depth), by their names, the one below
    /// the place: every other flat added light model is drawn in Version 1's drawing order over what it lights (gpu
    /// renderer.rs `Cmd::in_order`; docs/notes/hdr-study.md, cause 3). The game's list.
    pub lights_kept_today: &'static [&'static str],
    /// The items drawn by Version 1's drawing order alone (`hand_item_in_order`), by their places in `items`, in the
    /// order handed over.
    pub in_order: Vec<usize>,
    /// The rooms shown only in the picture's sides, beside the game's own screen (`hand_room_beside`), by their ids:
    /// with Widescreen a piece of the set carried on past its end; where the picture has no sides, not drawn at all.
    pub beside: Vec<Id>,
    /// The rooms that mend a hole in the set (`hand_room_mended`), by their ids: drawn as any room, everywhere; ours,
    /// not the game's, so they cast nothing and are no part of the game's question about a pixel.
    pub mended: Vec<Id>,
}

/// Which list of a frame a thing handed over went to (`Frame::handed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handed {
    Room,
    Model,
    Character,
    Item,
}

/// The game's question to a step's picture (the console's white pixel read back): a white pixel of the game's own
/// screen (one of its `camera.screen` pixels, whatever the size of the picture drawn) at `place`, with everything the
/// step draws in the world drawn over it in its order but what the game draws in front of everything (`IN_FRONT`); is
/// the pixel still white? `place` is the pixel's own: its world place on the line from the camera through the game's
/// screen place it is drawn at, at its depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    /// World metres.
    pub place: [f32; 3],
}

impl Frame {
    /// The step handed its view (the camera with the game's logical screen, and with it the light and fog): it drew
    /// something of the world. A step that drew none hands no view, so its camera is still the cleared one.
    pub fn has_view(&self) -> bool {
        self.camera.screen[0] > 0.0 && self.camera.screen[1] > 0.0
    }

    /// The step asks for a picture of its own: its 3D picture kept (`Kept::Keep`), or its own picture laid over itself
    /// (`Feedback::own`, its camera having cut). Only a picture of this step can answer it, so it is drawn before the
    /// next step runs (platform `Runner::frame`).
    pub fn asks_its_own_picture(&self) -> bool {
        self.kept == Some(Kept::Keep) || self.feedback.is_some_and(|f| f.own)
    }

    /// The start of a step: nothing exists until the step hands it over (the lists keep their room).
    pub fn clear(&mut self) {
        self.camera = Camera::default();
        self.rooms.clear();
        self.models.clear();
        self.characters.clear();
        self.lights.clear();
        self.environment = Environment::default();
        self.screen_effects = false;
        self.streets = false;
        self.world_paused = false;
        self.items.clear();
        self.fire = None;
        self.blur = None;
        self.clock = Clock::default();
        self.item_view = None;
        self.picture_layers.clear();
        self.relit = false;
        self.feedback = None;
        self.kept = None;
        self.softened = false;
        self.sight = None;
        self.handed.clear();
        self.place.clear();
        self.added_light = None;
        self.lights_alone.clear();
        self.today_texels = &[];
        self.dots_kept_today = &[];
        self.lights_kept_today = &[];
        self.in_order.clear();
        self.beside.clear();
        self.mended.clear();
    }

    /// A room handed over, after everything handed before it.
    pub fn hand_room(&mut self, room: Room) {
        self.handed.push(Handed::Room);
        self.rooms.push(room);
    }

    /// A room handed over that is drawn only in the picture's sides, beside the game's own screen (`Frame::beside`):
    /// the renderer cuts it at the screen's sides, pixel for pixel, so nothing of it reaches the picture's middle.
    pub fn hand_room_beside(&mut self, room: Room) {
        self.beside.push(room.id);
        self.hand_room(room);
    }

    /// A room handed over that mends a hole in the set (`Frame::mended`): drawn as any room, in every picture.
    pub fn hand_room_mended(&mut self, room: Room) {
        self.mended.push(room.id);
        self.hand_room(room);
    }

    /// A model handed over, after everything handed before it.
    pub fn hand_model(&mut self, model: Model) {
        self.handed.push(Handed::Model);
        self.models.push(model);
    }

    /// A character handed over, after everything handed before it.
    pub fn hand_character(&mut self, character: Character) {
        self.handed.push(Handed::Character);
        self.characters.push(character);
    }

    /// An item handed over, after everything handed before it.
    pub fn hand_item(&mut self, item: Item) {
        self.handed.push(Handed::Item);
        self.items.push(item);
    }

    /// An item handed over that is a light the game draws as its own layer, of HDR's alone: `kind` is HDR's name for
    /// its kind of light as `Item::light` is, but the effects' area (engine::picture `Effects`) does not take it (the
    /// light's shine on water, the Flauros' beam: lights the area was made without).
    pub fn hand_light(&mut self, item: Item, kind: &'static str) {
        self.lights_alone.push((self.items.len(), kind));
        self.hand_item(item);
    }

    /// An item handed over that the game links at a place of its drawing order and draws by that order alone, as it
    /// draws everything, with no depth: over whatever it draws before it there, however near, and under each opaque face
    /// it draws after it, however far, each face whole. Its place: `Item::ordered_at` (the ending's spark glow, linked
    /// row by row among the floor's faces), else its own depth less `Item::nearer`, linked after everything else the
    /// frame draws (the flashlight's flare's hidden halo and core). The renderer keeps each pixel's last opaque face in
    /// that order (gpu renderer.rs `order_pass`).
    pub fn hand_item_in_order(&mut self, item: Item) {
        self.in_order.push(self.items.len());
        self.hand_item(item);
    }
}

// ---- The previous and the current frame, and the blend between them ----

/// For each thing of the current frame, where the same id was in the previous one.
#[derive(Clone, Debug, Default)]
struct Matches {
    rooms: Vec<Option<usize>>,
    models: Vec<Option<usize>>,
    characters: Vec<Option<usize>>,
    lights: Vec<Option<usize>>,
    items: Vec<Option<usize>>,
    shown: Vec<Option<usize>>,
}

/// Where each current id was before (the first with that id), worked out once per step.
fn matches_of<T>(previous: &[T], current: &[T], id: impl Fn(&T) -> Id, out: &mut Vec<Option<usize>>) {
    let mut was: HashMap<Id, usize> = HashMap::with_capacity(previous.len());
    for (i, t) in previous.iter().enumerate() {
        was.entry(id(t)).or_insert(i);
    }
    out.clear();
    out.extend(current.iter().map(|t| was.get(&id(t)).copied()));
}

/// What a frame's item view shows (nothing without one).
fn shown_of(f: &Frame) -> &[Shown] {
    f.item_view.as_ref().map_or(&[], |v| v.shown.as_slice())
}

/// The last two frames the game handed over, kept for the drawing to blend between at the screen's rate.
#[derive(Clone, Debug, Default)]
pub struct Frames {
    previous: Frame,
    current: Frame,
    /// Frames handed over so far, up to 2: blending needs two.
    handed: u8,
    matches: Matches,
}

impl Frames {
    pub fn new() -> Frames {
        Frames::default()
    }

    /// The step's frame handed over: the current becomes the previous, `frame` the current, and `frame` is given
    /// back cleared (the old previous's room reused) for the next step.
    pub fn hand_over(&mut self, frame: &mut Frame) {
        std::mem::swap(&mut self.previous, &mut self.current);
        std::mem::swap(&mut self.current, frame);
        frame.clear();
        self.handed = (self.handed + 1).min(2);
        let (p, c, m) = (&self.previous, &self.current, &mut self.matches);
        matches_of(&p.rooms, &c.rooms, |t| t.id, &mut m.rooms);
        matches_of(&p.models, &c.models, |t| t.id, &mut m.models);
        matches_of(&p.characters, &c.characters, |t| t.id, &mut m.characters);
        matches_of(&p.lights, &c.lights, |t| t.id, &mut m.lights);
        matches_of(&p.items, &c.items, |t| t.id, &mut m.items);
        matches_of(shown_of(p), shown_of(c), |t| t.id, &mut m.shown);
    }

    pub fn previous(&self) -> &Frame {
        &self.previous
    }

    pub fn current(&self) -> &Frame {
        &self.current
    }

    /// The frame at `t` of the way from the previous step to the current one (0 ..= 1), written into `out` (its room
    /// reused). Before two frames are handed over, or on a camera cut, it is the current frame as it is. The view (the
    /// camera, the light and fog) is filled in only from a step that handed one: after a step that showed no world (a
    /// still picture, the item screen, a paper map, a menu, a movie) the view is the current step's as it is, never
    /// blended from the nothing before it (that put the camera nowhere and the light at full: a picture of the fog's
    /// colour alone, or the world too bright, as the game came back from a 2D screen).
    pub fn blend_into(&self, t: f32, out: &mut Frame) {
        let (p, c) = (&self.previous, &self.current);
        out.clone_from(c);
        let t = t.clamp(0.0, 1.0);
        if self.handed < 2 || c.camera.cut || t >= 1.0 {
            return;
        }
        let view_before = p.has_view();
        if view_before {
            out.camera.world = blend_transform(&p.camera.world, &c.camera.world, t);
            out.camera.distance = lerp(p.camera.distance, c.camera.distance, t);
        }
        for (i, j) in pairs(&self.matches.rooms) {
            out.rooms[i].world = blend_transform(&p.rooms[j].world, &c.rooms[i].world, t);
        }
        for (i, j) in pairs(&self.matches.models) {
            if !c.models[i].cut {
                out.models[i].world = blend_transform(&p.models[j].world, &c.models[i].world, t);
            }
        }
        for (i, j) in pairs(&self.matches.characters) {
            let (was, now) = (&p.characters[j].bones, &c.characters[i].bones);
            if was.len() == now.len() && !c.characters[i].cut {
                for (k, bone) in out.characters[i].bones.iter_mut().enumerate() {
                    *bone = blend_transform(&was[k], &now[k], t);
                }
            }
        }
        if view_before {
            blend_environment(&p.environment, &c.environment, t, &mut out.environment);
        }
        for (i, j) in pairs(&self.matches.lights) {
            let (was, now) = (&p.lights[j], &c.lights[i]);
            if was.kind == now.kind {
                out.lights[i].place = lerp3(was.place, now.place, t);
                out.lights[i].direction = normalized_or(lerp3(was.direction, now.direction, t), now.direction);
                out.lights[i].colour = lerp3(was.colour, now.colour, t);
                out.lights[i].strength = lerp(was.strength, now.strength, t);
            }
        }
        for (i, j) in pairs(&self.matches.items) {
            if c.items[i].cut {
                continue;
            }
            if let Some(shape) = blend_shape(&p.items[j].shape, &c.items[i].shape, t) {
                out.items[i].shape = shape;
            }
        }
        // The item view: its camera and what it shows, where the step before showed it too (its own cut snaps it).
        if let (Some(was), Some(now), Some(view)) = (&p.item_view, &c.item_view, &mut out.item_view)
            && !now.camera.cut
        {
            view.camera.world = blend_transform(&was.camera.world, &now.camera.world, t);
            view.camera.distance = lerp(was.camera.distance, now.camera.distance, t);
            for (i, j) in pairs(&self.matches.shown) {
                view.shown[i].world = blend_transform(&was.shown[j].world, &now.shown[i].world, t);
            }
        }
    }

    /// `blend_into` a new frame.
    pub fn blended(&self, t: f32) -> Frame {
        let mut out = Frame::default();
        self.blend_into(t, &mut out);
        out
    }
}

/// The (current, previous) index pairs of the things seen in both frames.
fn pairs(matches: &[Option<usize>]) -> impl Iterator<Item = (usize, usize)> + '_ {
    matches.iter().enumerate().filter_map(|(i, m)| m.map(|j| (i, j)))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The light everywhere `t` of the way from `a` to `b` (the light's values never jump at the game's steps): the ambient light, the tint, the brightest (where both are finite), the brightness, and the fog's
/// colour, intensity and ramp when its shape is the same in both (on, as many entries, as long a step); the rest is
/// `b`'s.
fn blend_environment(a: &Environment, b: &Environment, t: f32, out: &mut Environment) {
    out.ambient = lerp(a.ambient, b.ambient, t);
    out.tint = lerp3(a.tint, b.tint, t);
    if a.brightest.is_finite() && b.brightest.is_finite() {
        out.brightest = lerp(a.brightest, b.brightest, t);
    }
    out.brightness = lerp(a.brightness, b.brightness, t);
    let (fa, fb) = (&a.fog, &b.fog);
    if fa.on == fb.on && fa.step == fb.step && fa.ramp.len() == fb.ramp.len() {
        out.fog.colour = lerp3(fa.colour, fb.colour, t);
        out.fog.intensity = lerp(fa.intensity, fb.intensity, t);
        for (k, v) in out.fog.ramp.iter_mut().enumerate() {
            *v = lerp(fa.ramp[k], fb.ramp[k], t);
        }
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| lerp(a[k], b[k], t))
}

fn length3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `v` made one long, or `or` when it has no length to speak of.
fn normalized_or(v: [f32; 3], or: [f32; 3]) -> [f32; 3] {
    let n = length3(v);
    if n > 1e-6 { v.map(|x| x / n) } else { or }
}

/// A shape `t` of the way from `a` to `b`: places and sizes lerped, the picture areas `b`'s. None when the shapes are
/// of different kinds (then `b` as it is).
fn blend_shape(a: &Shape, b: &Shape, t: f32) -> Option<Shape> {
    Some(match (*a, *b) {
        (Shape::Sprite { place: p0, size: s0, .. }, Shape::Sprite { place: p1, size: s1, places, from_corner }) => {
            let size = [lerp(s0[0], s1[0], t), lerp(s0[1], s1[1], t)];
            Shape::Sprite { place: lerp3(p0, p1, t), size, places, from_corner }
        }
        (Shape::Streak { from: f0, to: t0, width: w0, .. }, Shape::Streak { from: f1, to: t1, width: w1, places, colours }) => {
            Shape::Streak { from: lerp3(f0, f1, t), to: lerp3(t0, t1, t), width: lerp(w0, w1, t), places, colours }
        }
        (Shape::Decal { corners: c0, .. }, Shape::Decal { corners: c1, places }) => {
            Shape::Decal { corners: std::array::from_fn(|k| lerp3(c0[k], c1[k], t)), places }
        }
        (Shape::Shaded { corners: c0, .. }, Shape::Shaded { corners: c1, places, colours }) => {
            Shape::Shaded { corners: std::array::from_fn(|k| lerp3(c0[k], c1[k], t)), places, colours }
        }
        _ => return None,
    })
}

/// A transform `t` of the way from `a` to `b` (0 is `a`, 1 is `b`): the place lerped; the turn by normalized
/// quaternion lerp, the shortest way, with each axis's scale lerped apart (the game's matrices may scale). A turn
/// that mirrors cannot be a quaternion, so a mirrored pair is lerped entry by entry.
pub fn blend_transform(a: &Transform, b: &Transform, t: f32) -> Transform {
    if t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    let translation = lerp3(a.translation, b.translation, t);
    let (ra, sa) = turn_and_scale(&a.rotation);
    let (rb, sb) = turn_and_scale(&b.rotation);
    if determinant(&ra) <= 0.0 || determinant(&rb) <= 0.0 {
        let rotation = std::array::from_fn(|r| lerp3(a.rotation[r], b.rotation[r], t));
        return Transform { rotation, translation };
    }
    let turn = matrix_of(nlerp(quaternion_of(&ra), quaternion_of(&rb), t));
    let scale = lerp3(sa, sb, t);
    let rotation = std::array::from_fn(|r| std::array::from_fn(|c| turn[r][c] * scale[c]));
    Transform { rotation, translation }
}

/// A matrix split into its turn (each column one long) and each column's length (its scale). A column of no length
/// keeps scale 0 and a unit axis.
fn turn_and_scale(m: &[[f32; 3]; 3]) -> ([[f32; 3]; 3], [f32; 3]) {
    let scale: [f32; 3] = std::array::from_fn(|c| length3([m[0][c], m[1][c], m[2][c]]));
    let turn = std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            if scale[c] > 1e-6 {
                m[r][c] / scale[c]
            } else {
                (r == c) as u8 as f32
            }
        })
    });
    (turn, scale)
}

fn determinant(m: &[[f32; 3]; 3]) -> f32 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// A turn's quaternion [x, y, z, w], one long.
fn quaternion_of(m: &[[f32; 3]; 3]) -> [f32; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, 0.25 * s]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [0.25 * s, (m[0][1] + m[1][0]) / s, (m[0][2] + m[2][0]) / s, (m[2][1] - m[1][2]) / s]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [(m[0][1] + m[1][0]) / s, 0.25 * s, (m[1][2] + m[2][1]) / s, (m[0][2] - m[2][0]) / s]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [(m[0][2] + m[2][0]) / s, (m[1][2] + m[2][1]) / s, 0.25 * s, (m[1][0] - m[0][1]) / s]
    };
    normalized4(q).unwrap_or([0.0, 0.0, 0.0, 1.0])
}

/// A quaternion's turn as a matrix (rows times a point, as `Transform`).
fn matrix_of(q: [f32; 4]) -> [[f32; 3]; 3] {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

fn normalized4(q: [f32; 4]) -> Option<[f32; 4]> {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    (n > 1e-6).then(|| q.map(|x| x / n))
}

/// `t` of the way from turn `a` to turn `b`, the shortest way, one long. Two opposite turns (no shortest way) give `b`.
fn nlerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let b = if dot < 0.0 { b.map(|x| -x) } else { b };
    normalized4(std::array::from_fn(|k| lerp(a[k], b[k], t))).unwrap_or(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn close_m(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> bool {
        (0..3).all(|r| (0..3).all(|c| close(a[r][c], b[r][c])))
    }

    /// A turn of `angle` radians about the up axis (y).
    fn about_y(angle: f32) -> [[f32; 3]; 3] {
        let (s, c) = angle.sin_cos();
        [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
    }

    fn model(id: u64, world: Transform) -> Model {
        Model { id: Id(id), mesh: MeshName::new("models/box"), world, look: Look::default(), cut: false }
    }

    fn at(x: f32) -> Transform {
        Transform { translation: [x, 0.0, 0.0], ..Transform::IDENTITY }
    }

    /// Frames with `a` then `b` handed over.
    fn two(a: Frame, b: Frame) -> Frames {
        let mut frames = Frames::new();
        let (mut a, mut b) = (a, b);
        frames.hand_over(&mut a);
        frames.hand_over(&mut b);
        frames
    }

    /// The item view's things are blended by their ids between steps (the item picked up turns smoothly at the
    /// screen's rate); one shown only now is drawn where it is; a cut item view snaps.
    #[test]
    fn the_item_view_blends_by_id() {
        let view = |shown: Vec<(u64, f32)>, cut: bool| {
            let shown = shown
                .into_iter()
                .map(|(id, x)| Shown { id: Id(id), mesh: MeshName::new("meshes/item"), world: at(x), lights: Vec::new(), see_through: false })
                .collect();
            let camera = Camera { cut, ..Camera::default() };
            Frame { item_view: Some(ItemView { camera, ambient: 0.5, shown, layer: 16, drawn_as: Vec::new() }), ..Frame::default() }
        };
        let frames = two(view(vec![(1, 0.0)], false), view(vec![(2, 5.0), (1, 2.0)], false));
        let mid = frames.blended(0.5);
        let shown = &mid.item_view.as_ref().unwrap().shown;
        assert!(close(shown[1].world.translation[0], 1.0) && close(shown[0].world.translation[0], 5.0));
        let frames = two(view(vec![(1, 0.0)], false), view(vec![(1, 2.0)], true));
        assert!(close(frames.blended(0.5).item_view.unwrap().shown[0].world.translation[0], 2.0));
        let mut cleared = view(vec![(1, 0.0)], false);
        cleared.clear();
        assert!(cleared.item_view.is_none());
    }

    #[test]
    fn units_are_the_games_read_back_exactly() {
        assert_eq!(metres_from_256ths(256), 1.0);
        assert_eq!(metres_from_256ths(-128), -0.5);
        assert_eq!(metres_from_256ths(10240), 40.0);
        assert_eq!(metres_from_4096ths(4096), 1.0);
        assert_eq!(metres_from_4096ths(-2048), -0.5);
        assert_eq!(place_from_4096ths([4096, 8192, -1024]), [1.0, 2.0, -0.25]);
        assert_eq!(fraction_from_q12(4096), 1.0);
        assert_eq!(rotation_from_q12([[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]]), Transform::IDENTITY.rotation);
        assert!(close(radians_from_angle(1024), std::f32::consts::FRAC_PI_2));
        assert_eq!(colour_from_bytes([255, 0, 51]), [1.0, 0.0, 0.2]);
        assert_eq!(tint_from_bytes([128, 64, 255]), [1.0, 0.5, 255.0 / 128.0]);
        // A chunk's place: the game's whole units as metres, the translation a world place in 1/4096 m.
        let t = Transform::from_4096ths([[0, 0, 4096], [0, 4096, 0], [-4096, 0, 0]], [4096, 0, 0]);
        assert_eq!(t.apply([1.0, 2.0, 3.0]), [4.0, 2.0, -1.0]);
    }

    #[test]
    fn ids_keep_kind_and_number_apart() {
        assert_eq!(Id::of(3, 7), Id(3 << 48 | 7));
        assert_ne!(Id::of(1, 2), Id::of(2, 1));
    }

    #[test]
    fn the_view_angle_comes_from_the_logical_screen_and_distance() {
        let camera = Camera { distance: 224.0, screen: [320.0, 224.0], ..Camera::default() };
        assert!(close(camera.vertical_view_angle(), 2.0 * 0.5f32.atan()));
    }

    #[test]
    fn depth_bands_pick_the_deepest_band_not_past_the_depth() {
        let band = |from: f32, n: &str, lines: f32| Band { from, picture: PictureName::new(n), lines, places: None };
        let bands = DepthBands { bands: vec![band(0.0, "near", 4.0), band(2.0, "mid", 3.0), band(8.0, "far", 1.0)] };
        assert_eq!(bands.at(-1.0).unwrap().picture.as_str(), "near");
        assert_eq!(bands.at(1.0).unwrap().lines, 4.0);
        assert_eq!(bands.at(2.0).unwrap().lines, 3.0);
        assert_eq!(bands.at(100.0).unwrap().picture.as_str(), "far");
        assert!(DepthBands::default().at(1.0).is_none());
    }

    #[test]
    fn clear_empties_the_step_and_keeps_the_room() {
        let mut f = Frame { models: vec![model(1, at(0.0)); 10], blur: Some(Blur { level: 127 }), ..Frame::default() };
        f.camera.cut = true;
        let room = f.models.capacity();
        f.clear();
        assert_eq!(f, Frame::default());
        assert_eq!(f.models.capacity(), room);
    }

    #[test]
    fn hand_over_keeps_the_last_two_and_gives_back_a_cleared_frame() {
        let mut frames = Frames::new();
        let mut f = Frame { models: vec![model(1, at(1.0))], ..Frame::default() };
        frames.hand_over(&mut f);
        assert_eq!(f, Frame::default());
        f.models.push(model(1, at(2.0)));
        frames.hand_over(&mut f);
        assert_eq!(frames.previous().models[0].world.translation[0], 1.0);
        assert_eq!(frames.current().models[0].world.translation[0], 2.0);
        assert_eq!(f, Frame::default());
    }

    #[test]
    fn places_lerp_and_turns_take_the_short_way() {
        let a = Transform { rotation: about_y(0.0), translation: [0.0, 0.0, 0.0] };
        let b = Transform { rotation: about_y(std::f32::consts::FRAC_PI_2), translation: [2.0, 4.0, -6.0] };
        let half = blend_transform(&a, &b, 0.5);
        assert_eq!(half.translation, [1.0, 2.0, -3.0]);
        assert!(close_m(&half.rotation, &about_y(std::f32::consts::FRAC_PI_4)));
        // From 170 to -170 degrees: through 180, not back through 0.
        let (p, q) = (170f32.to_radians(), (-170f32).to_radians());
        let mid = blend_transform(&Transform { rotation: about_y(p), ..a }, &Transform { rotation: about_y(q), ..a }, 0.5);
        assert!(close_m(&mid.rotation, &about_y(std::f32::consts::PI)));
        // The ends are the frames exactly.
        assert_eq!(blend_transform(&a, &b, 0.0), a);
        assert_eq!(blend_transform(&a, &b, 1.0), b);
    }

    #[test]
    fn a_scaled_turn_keeps_its_scale_and_a_mirror_is_lerped() {
        let scaled = |m: [[f32; 3]; 3], s: f32| m.map(|r| r.map(|x| x * s));
        let a = Transform { rotation: scaled(about_y(0.0), 2.0), ..Transform::IDENTITY };
        let b = Transform { rotation: scaled(about_y(std::f32::consts::FRAC_PI_2), 2.0), ..Transform::IDENTITY };
        let half = blend_transform(&a, &b, 0.5);
        assert!(close_m(&half.rotation, &scaled(about_y(std::f32::consts::FRAC_PI_4), 2.0)));
        let mirror = Transform { rotation: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], ..Transform::IDENTITY };
        let half = blend_transform(&Transform::IDENTITY, &mirror, 0.5);
        assert!(close_m(&half.rotation, &[[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]));
    }

    #[test]
    fn things_are_matched_by_id_not_by_order() {
        let a = Frame { models: vec![model(1, at(0.0)), model(2, at(10.0))], ..Frame::default() };
        let b = Frame { models: vec![model(2, at(20.0)), model(3, at(5.0)), model(1, at(2.0))], ..Frame::default() };
        let half = two(a, b).blended(0.5);
        let x: Vec<f32> = half.models.iter().map(|m| m.world.translation[0]).collect();
        // 2 halfway from 10 to 20; 3 is new, so as it is now; 1 halfway from 0 to 2.
        assert_eq!(x, [15.0, 5.0, 1.0]);
    }

    #[test]
    fn a_thing_gone_is_gone_and_the_look_is_the_current_steps() {
        let mut look = Look::default();
        let a = Frame { models: vec![model(1, at(0.0)), model(9, at(0.0))], ..Frame::default() };
        look.fade = 0.25;
        let b = Frame { models: vec![Model { look, ..model(1, at(4.0)) }], ..Frame::default() };
        let half = two(a, b).blended(0.5);
        assert_eq!(half.models.len(), 1);
        assert_eq!(half.models[0].look.fade, 0.25);
        assert_eq!(half.models[0].world.translation[0], 2.0);
    }

    #[test]
    fn a_camera_cut_snaps_everything() {
        let a = Frame { models: vec![model(1, at(0.0))], ..Frame::default() };
        let mut b = Frame { models: vec![model(1, at(4.0))], ..Frame::default() };
        b.camera = Camera { world: at(9.0), distance: 224.0, screen: [320.0, 224.0], cut: true };
        let frames = two(a, b.clone());
        assert_eq!(frames.blended(0.25), b);
        // Without the cut, the camera and the model are filled in.
        b.camera.cut = false;
        let before = Camera { world: at(0.0), distance: 112.0, screen: [320.0, 224.0], cut: false };
        let frames = two(Frame { models: vec![model(1, at(0.0))], camera: before, ..Frame::default() }, b);
        let quarter = frames.blended(0.25);
        assert_eq!(quarter.models[0].world.translation[0], 1.0);
        assert_eq!(quarter.camera.world.translation[0], 2.25);
        assert_eq!(quarter.camera.distance, 140.0);
    }

    /// The game back from a 2D screen (a still picture, the item screen, a paper map, a menu): the step before drew
    /// no world and handed no view, so every picture shown before the next step (from its very first, where the step
    /// before's view would be) has the current step's camera, light and fog as they are. Blended from the nothing
    /// before, the camera stood nowhere (the picture only the fog's colour: the white flash after the sketchbook's
    /// cover) and the light at full.
    #[test]
    fn the_view_is_never_blended_from_a_step_that_showed_no_world() {
        let fog = Fog { on: true, colour: [0.4, 0.4, 0.5], ramp: vec![0.0, 1.0], step: 1.0, ..Fog::default() };
        let mut street = Frame {
            rooms: vec![Room { id: Id(3), mesh: MeshName::new("chunks/street"), world: Transform::IDENTITY, groups: vec![] }],
            environment: Environment { ambient: 0.3, brightest: 0.9, brightness: 0.1, fog, ..Environment::default() },
            screen_effects: true,
            ..Frame::default()
        };
        street.camera = Camera { world: at(-187.0), distance: 224.0, screen: [320.0, 224.0], cut: false };
        // The still picture's step: nothing of the world drawn, nothing of it handed.
        let picture = Frame::default();
        assert!(!picture.has_view() && street.has_view());
        let frames = two(picture, street.clone());
        for t in [0.0, 0.25, 0.5, 0.75] {
            let shown = frames.blended(t);
            assert_eq!((shown.camera, &shown.environment), (street.camera, &street.environment), "t {t}");
            assert_eq!(shown, street, "t {t}");
        }
        // Between two steps that both showed the world, the view is filled in as before.
        let mut on = street.clone();
        on.camera.world = at(-185.0);
        on.environment.ambient = 0.5;
        let half = two(street, on).blended(0.5);
        assert_eq!(half.camera.world.translation[0], -186.0);
        assert!(close(half.environment.ambient, 0.4));
    }

    #[test]
    fn the_first_frame_is_shown_as_it_is() {
        let mut frames = Frames::new();
        let mut f = Frame { models: vec![model(1, at(4.0))], ..Frame::default() };
        f.camera.world = at(3.0);
        let first = f.clone();
        frames.hand_over(&mut f);
        assert_eq!(frames.blended(0.5), first);
    }

    /// Between steps the game's step is the current one's; a cleared frame has none.
    #[test]
    fn the_games_step_is_the_current_ones_between_steps() {
        let a = Frame { clock: Clock { step: 7 }, ..Frame::default() };
        let b = Frame { clock: Clock { step: 8 }, ..Frame::default() };
        let frames = two(a, b);
        assert_eq!(frames.blended(0.25).clock, Clock { step: 8 });
        let mut f = frames.blended(1.0);
        f.clear();
        assert_eq!(f.clock, Clock::default());
    }

    #[test]
    fn bones_blend_per_bone_and_a_new_skeleton_snaps() {
        let character = |bones: Vec<Transform>| Character {
            id: Id(7),
            meshes: vec![Part { mesh: MeshName::new("characters/harry"), bone: 0 }],
            bones,
            look: Look::default(),
            cut: false,
        };
        let a = Frame { characters: vec![character(vec![at(0.0), at(2.0)])], ..Frame::default() };
        let b = Frame { characters: vec![character(vec![at(2.0), at(6.0)])], ..Frame::default() };
        let half = two(a, b).blended(0.5);
        let x: Vec<f32> = half.characters[0].bones.iter().map(|b| b.translation[0]).collect();
        assert_eq!(x, [1.0, 4.0]);
        let a = Frame { characters: vec![character(vec![at(0.0)])], ..Frame::default() };
        let b = Frame { characters: vec![character(vec![at(2.0), at(6.0)])], ..Frame::default() };
        let half = two(a, b.clone()).blended(0.5);
        assert_eq!(half.characters, b.characters);
    }

    /// The light's values never jump at the game's steps: the ambient light, the brightest, the brightness, the fog's
    /// colour and ramp, and the light's strength and colour are filled in between; a fog of another shape is the
    /// newer step's.
    #[test]
    fn the_lights_values_are_filled_in_between_steps() {
        let fog = |c: f32, entry: f32| Fog { on: true, colour: [c; 3], ramp: vec![0.0, entry], step: 1.0, ..Fog::default() };
        let light = |s: f32| Light { id: Id(1), strength: s, colour: [s; 3], ..Light::default() };
        let env = |a: f32, f: Fog| Environment { ambient: a, brightest: 2.0 * a, brightness: a / 10.0, fog: f, ..Environment::default() };
        let camera = Camera { world: Transform::IDENTITY, distance: 224.0, screen: [320.0, 224.0], cut: false };
        let a = Frame { environment: env(0.2, fog(0.0, 0.5)), lights: vec![light(0.5)], camera, ..Frame::default() };
        let b = Frame { environment: env(0.6, fog(1.0, 1.0)), lights: vec![light(1.5)], camera, ..Frame::default() };
        let half = two(a.clone(), b.clone()).blended(0.5);
        let e = &half.environment;
        assert!(close(e.ambient, 0.4) && close(e.brightest, 0.8) && close(e.brightness, 0.04), "{e:?}");
        assert!(close(e.fog.colour[0], 0.5) && close(e.fog.ramp[1], 0.75), "{:?}", e.fog);
        assert!(close(half.lights[0].strength, 1.0) && close(half.lights[0].colour[0], 1.0));
        let other = Frame { environment: env(0.6, Fog { step: 2.0, ..fog(1.0, 1.0) }), ..b };
        assert_eq!(two(a, other.clone()).blended(0.5).environment.fog, other.environment.fog, "another shape: the newer step's");
    }

    #[test]
    fn lights_and_items_move_smoothly() {
        let light = |x: f32, d: [f32; 3]| Light {
            id: Id(1),
            kind: LightKind::Spot,
            place: [x, 0.0, 0.0],
            direction: d,
            colour: [1.0; 3],
            strength: 1.0,
            source: "",
            carried: None,
        };
        let item = |shape: Shape| Item {
            id: Id(2),
            shape,
            picture: PictureName::new("pictures/snow"),
            colour: [1.0; 3],
            blend: Blend::Add,
            dither: true,
            mark: None,
            cut: false,
            flame: false,
            light: None,
            bands: None,
            lit: false,
            nearer: 0.0,
            ordered_at: None,
            ordered_nearer: None,
            layer: 0,
        };
        let places = [[0.0; 2]; 4];
        let a = Frame {
            lights: vec![light(0.0, [1.0, 0.0, 0.0])],
            items: vec![item(Shape::Sprite { place: [0.0; 3], size: [1.0, 1.0], places, from_corner: false })],
            ..Frame::default()
        };
        let b = Frame {
            lights: vec![light(2.0, [0.0, 0.0, 1.0])],
            items: vec![item(Shape::Sprite { place: [4.0, 0.0, 0.0], size: [3.0, 3.0], places, from_corner: false })],
            ..Frame::default()
        };
        let half = two(a.clone(), b.clone()).blended(0.5);
        assert_eq!(half.lights[0].place, [1.0, 0.0, 0.0]);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(half.lights[0].direction[0], h) && close(half.lights[0].direction[2], h));
        assert_eq!(half.items[0].shape, Shape::Sprite { place: [2.0, 0.0, 0.0], size: [2.0, 2.0], places, from_corner: false });
        // A shape of another kind is not blended.
        let a = Frame { items: vec![item(Shape::Sprite { place: [0.0; 3], size: [1.0, 1.0], places, from_corner: false })], ..Frame::default() };
        let streak = Shape::Streak { from: [0.0; 3], to: [1.0; 3], width: 0.1, places, colours: [[128; 3]; 2] };
        let b = Frame { items: vec![item(streak)], ..Frame::default() };
        assert_eq!(two(a, b).blended(0.5).items[0].shape, streak);
    }

    /// A model or character that jumped this step is drawn where it is; the rest still blend.
    #[test]
    fn a_thing_that_jumped_snaps_alone() {
        let a = Frame { models: vec![model(1, at(0.0)), model(2, at(0.0))], ..Frame::default() };
        let mut jumped = model(2, at(8.0));
        jumped.cut = true;
        let b = Frame { models: vec![model(1, at(2.0)), jumped], ..Frame::default() };
        let half = two(a, b).blended(0.5);
        assert_eq!(half.models[0].world.translation[0], 1.0);
        assert_eq!(half.models[1].world.translation[0], 8.0);
    }
}
