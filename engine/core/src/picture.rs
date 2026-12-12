// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The picture's settings (the owner's word, Nov 15, 10:45 pm; docs/notes/picture.md): the resolution the picture is
//! drawn at and how it is scaled to the screen (Version 1's Screen Scale, Size and Resolution rows), and the jitter
//! (the game's own dither, laid over Full Color by a strength). One value, read from the app's settings file, changed
//! by the game's Graphics page (Resolution, Screen Scale, Size) and SH Studio's Jitter page, drawn by the renderer.
//!
//! The settings file's keys:
//! - `picture.resolution=native|<n>`: native (the screen's own pixels, the default) or the game's 224 lines times n.
//!   A level the screen shows at its own pixels or finer is drawn native.
//! - `picture.scale=original|sharpest|fill|fillhard` (original): how a picture drawn below the screen's pixels is
//!   scaled to it. Only below native.
//! - `picture.size=auto|<k>` (auto): the picture k times the game's 224 lines tall. Only below native.
//! - `jitter=on|off` (on, Version 1's default look "+ Jitter"), `jitter.strength=<0-100>` (36), `jitter.colour=<0-100>`
//!   (39): the owner's own values on Version 1 (SH Studio hdr settings.json `shading.jitter`); `jitter.grain=<%>` (100:
//!   one dot for each of the game's own pixels). The Graphics page's Color Look row: Full Color (off) or Jitter (on),
//!   or with `original_dither=on|off` (off) the original's dither (`ColorLook`; the jitter wins when both are on, as SH
//!   Studio's Jitter page turns the jitter on).
//!   `jitter.dots=grid|whole|pixel` (grid): where the dots sit and what each takes, above Resolution Original (`Dots`;
//!   docs/notes/jitter-movement.md). At Original the three are the same picture.
//!   `jitter.kind=jitter|fine` (jitter), `jitter.steps=32|64|128|256` (256): which jitter (`Kind`; the owner, Nov 21;
//!   docs/notes/fine-jitter.md): today's, or Fine Jitter, the same dots on the base as it is carried, cut to finer steps
//!   (`steps` from black to white: 32 is the console's own, 256 the finest).
//! - `effects=full|dither` (full): the Graphics page's Effects row. The game's light layers (the lights it draws as
//!   their own layer: the flashlight's flare, the lighter's flame, fire, gunfire...; `scene::Item::light`,
//!   `scene::Look::light`) decide their area (Version 1's: the game's pixels a light layer
//!   changed, grown 3 of them; gpu::area): Full Color draws it in full colour with no
//!   jitter, whatever the Color Look (the owner, Nov 16: the Color Look is the game itself, Effects the effects alone),
//!   Original Dither as the original's whole pixel, the console's own dither, its 4x4 dots at their 5-bit step.
//!   `effects=fine|large` (the Graphics page's Effects row sets fine, its third value; large a settings file only; the owner, Nov 22: "change the colors underneath
//!   it in order to match the original, it's like a trick... with the least amount of cost"): the original's values
//!   on the same area with no second drawing, the light layers written as the original writes them in the Color
//!   Look's own picture: fine, each of the picture's pixels the original's value of what is drawn there (the look of
//!   Original Dither); large, each dot one of the game's pixels, whole (`Effects::Fine`, `Effects::Large`).
//!
//! - `steady=off|on|moving` (off), `steady_corners=on|off` (on), `steady_textures=on|off` (on): Version 1's Steady 3D
//!   rows and keys (docs/notes/steady-3d.md), at Resolution Original only: Off the console's 3D (corners on whole
//!   pixels of the game's screen, textures flat on the screen), On the game's models by the two rows (exact corners,
//!   textures by depth), Moving Only the characters with what they hold by them and the rest as Off (`steady_jobs`).
//!
//! - `full_color.smooth=on|off` (the Native look's: on): the Graphics page's Smooth row under Color Look, the base
//!   picture, Full Color, carried smooth (the owner, Nov 21: "Amazing, this actually fixed the banding"; "Yes, add
//!   it"; docs/notes/smooth-base.md): the 3D's values (its light, the fog's colour by its amount, Black Level's stretch
//!   and COLOR) taken on as they are instead of in the game's whole values, so a slow slope shows no steps. The Color
//!   Look Jitter is the same base with the jitter on top as it is; Original Dither is the original's own picture
//!   whatever this says. Off: the game's whole values, the picture as before. On takes each of the game's cuts at the
//!   middle of its step, so where a light falls off its colours keep the original's balance, the red edge (the owner,
//!   Nov 21, on the third picture: "Yes, this is what I want in the game"); `middle`, its name while SH Studio only
//!   showed it, reads as on.
//!
//! - `pictures.smooth=on|off` (off; no row, SH Studio's HDR page shows it): the game's 2D pictures without their dither
//!   (`Picture::smooth_2d`; docs/notes/smooth-2d.md).
//!
//! - `looks.grounding=on|off` (off): the Graphics page's Grounding row (the owner, Nov 22: "the grounding effects in the
//!   game... a switch on and off inside the game"), the key SH Studio's Light & Shadows page writes, so its Save and the
//!   row are one value (`Picture::grounding`; engine::looks `Looks::in_game`). The look Original sets it Off, Native On
//!   (the owner, Nov 26: "original grounding"); on, the Original way, when the file has no line for it.
//!
//! A game started with no settings has the Native look (the owner, Nov 21, 1:25 am: "Yes, this is what I want"):
//! `Picture::default` sets `NATIVE_LOOK`'s rows, so a key missing from the file is Native's; `LOOK_JITTER_DEFAULT` and
//! `EFFECTS_DEFAULT` are Native's values of the two rows.

use crate::looks::{GroundWay, LightWay};
use crate::settings::Settings;

/// The game's own lines: the picture at Resolution 1x, and what Size counts in.
pub const GAME_LINES: u32 = 224;
/// The game's own columns: its picture is 320 x 224, laid on the 4:3 (Version 1's frontend `picture_rect_sized`: the
/// console's 320-wide mode filling the TV's width), so each of its pixels is a little taller than wide. A picture of
/// play drawn at Resolution n is 320n x 224n, and the console's dots (the jitter) sit on this grid at every resolution.
pub const GAME_COLUMNS: u32 = 320;
/// The most a Resolution or a Size goes to.
pub const MOST: u8 = 20;

/// The game's screen `screen` (its own pixels) as the picture draws it at Resolution Original: its lines, and its
/// columns times the fewest whole number that makes its pixels as square as play's (320 to 224 lines): 320 x 224 in
/// play, 640 x 448 on a screen of the console's 480-line mode with 320 columns (the title, the item screen, the paper
/// maps, the results: 480p's 640 at the game's 448 lines), 640 x 448 the Konami logo, 1024 x 448 the staff roll's 512.
/// The disc's pictures and text keep their own pixels, each a whole number of the picture's across (the same pixels on
/// the screen); what can be finer than them, the 3D laid into the screen and the shapes the game draws (the map's
/// arrows), is drawn on the picture's square pixels (the owner, Nov 22: "anything that is running at 480i and rendered
/// at 480i should be in 480p"; docs/notes/original-resolution.md). Resolution n draws n times it.
pub fn square_screen(screen: [u32; 2]) -> [u32; 2] {
    let [columns, lines] = screen.map(|v| v.max(1));
    let square = lines * GAME_COLUMNS / GAME_LINES;
    [columns * square.div_ceil(columns).max(1), lines]
}

/// How a picture drawn below the screen's pixels is laid onto it (Version 1's Screen Scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scale {
    /// The 4:3 as large as fits, its height in whole steps of the game's 224 lines, hard pixels (nearest).
    #[default]
    Original,
    /// Each of the picture's pixels an exact square block, as large as fits.
    Sharpest,
    /// The 4:3 as large as fits, every pixel the same size, only its edges mixed by area (sharp bilinear).
    Fill,
    /// The 4:3 as large as fits, hard pixels (nearest): rows and columns within one screen pixel of each other.
    FillHard,
}

impl Scale {
    /// In the menu's order (Version 1's: Original, Sharpest, Fill, Fill Hard).
    pub const ALL: [Scale; 4] = [Scale::Original, Scale::Sharpest, Scale::Fill, Scale::FillHard];

    pub fn name(self) -> &'static str {
        match self {
            Scale::Original => "original",
            Scale::Sharpest => "sharpest",
            Scale::Fill => "fill",
            Scale::FillHard => "fillhard",
        }
    }

    pub fn from_name(name: &str) -> Option<Scale> {
        Scale::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The menu's value.
    pub fn label(self) -> &'static str {
        match self {
            Scale::Original => "Original",
            Scale::Sharpest => "Sharpest",
            Scale::Fill => "Fill",
            Scale::FillHard => "Fill Hard",
        }
    }

    /// The scaling's method, for the menu's help line.
    pub fn method(self) -> &'static str {
        match self {
            Scale::Fill => "Sharp Bilinear",
            Scale::Sharpest => "Pixel Perfect",
            _ => "Nearest Neighbor",
        }
    }

    /// Next or previous (wrapping).
    pub fn stepped(self, step: i32) -> Scale {
        let at = Scale::ALL.iter().position(|&s| s == self).unwrap_or(0) as i32;
        Scale::ALL[(at + step).rem_euclid(Scale::ALL.len() as i32) as usize]
    }
}

/// The jitter: where the game dithers a shape (a shaded or tinted one, a line, with its dither on), the console's own
/// dither (its 4x4 pattern on the 5-bit step) laid over Full Color by `strength`, each dot's colour moved toward its
/// grey by `colour`; its dots the game's own pixels times `grain`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jitter {
    pub on: bool,
    /// 0 to 100 %: 0 is Full Color, 100 the console's own dither.
    pub strength: u8,
    /// 0 to 100 %: 0 the dots grey, 100 their own colours.
    pub colour: u8,
    /// A dot's size in % of the game's own pixel (`GRAIN_RANGE`).
    pub grain: u16,
    /// Where the dots sit and what each takes (the owner's pick, Nov 20).
    pub dots: Dots,
    /// Which jitter: today's, or Fine Jitter (the owner, Nov 21).
    pub kind: Kind,
    /// Fine Jitter's steps from black to white (`FINE_STEPS`): what its dots are cut to.
    pub steps: u16,
}

/// Which jitter (the owner, Nov 21: "let's keep this and we call it jitter original or something like this... And we
/// should create like a new jitter, that has rules to follow the smaller bandings that are left in the image right now";
/// on its dots: "it will act as the original game, because the original game doesn't put jitter all over the place").
/// Both lay their dots on the same writes (the ones the game dithers), on the same 4x4 grid, by the same strength,
/// colour, grain and dots; docs/notes/fine-jitter.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// Today's: the console's own dither of the game's whole value, on its 32 steps (5 bits).
    #[default]
    Jitter,
    /// The same dither of the value as the base carries it (smooth with the Smooth row on), on `Jitter::steps`: finer
    /// steps, so its dots are weaker and sit where the finer steps fall.
    Fine,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Jitter, Kind::Fine];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Jitter => "jitter",
            Kind::Fine => "fine",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Fine Jitter's steps from black to white: 32 the console's own (its 5 bits, today's jitter's step) to 256 the finest
/// (the screen's own 8 bits).
pub const FINE_STEPS: [u16; 4] = [32, 64, 128, 256];

/// Where the jitter's dots sit and what each dot takes, on a picture drawn finer than the game's own pixels (Resolution
/// above Original, or Native). At Original one pixel is one dot and the three are the same picture: Version 1's, where
/// the picture moves in whole pixels of the game under dots fixed to the screen (docs/notes/jitter-movement.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dots {
    /// Today's: a dot on each of the game's pixels, each of its finer pixels cut by its own value (the finer picture
    /// slides under the dots, so a dot's lit part changes shape as it moves).
    #[default]
    Grid,
    /// Version 1's at Original: a dot on each of the game's pixels, the whole dot one value, the one at the game's pixel's
    /// middle (a dot changes only whole, as the picture moves on).
    Whole,
    /// A dot on each of the drawn picture's pixels: as many more as the resolution is finer (each drawn pixel is one
    /// value, as each of the game's is at Original).
    Pixel,
}

impl Dots {
    pub const ALL: [Dots; 3] = [Dots::Grid, Dots::Whole, Dots::Pixel];

    pub fn name(self) -> &'static str {
        match self {
            Dots::Grid => "grid",
            Dots::Whole => "whole",
            Dots::Pixel => "pixel",
        }
    }

    pub fn from_name(name: &str) -> Option<Dots> {
        Dots::ALL.into_iter().find(|d| d.name() == name)
    }
}

/// The Color Look row's default: Jitter (true) or Full Color (false).
pub const LOOK_JITTER_DEFAULT: bool = true;
/// The Effects row's default.
pub const EFFECTS_DEFAULT: Effects = Effects::Fine;

/// The jitter's values: Version 1's look "+ Jitter" with the owner's own Strength and Colour.
pub const JITTER: Jitter = Jitter { on: LOOK_JITTER_DEFAULT, strength: 36, colour: 39, grain: 100, dots: Dots::Grid, kind: Kind::Jitter, steps: 256 };

/// How the game's light layers that it dithers are drawn (the Effects row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effects {
    /// Full colour, never the jitter, whatever the Color Look.
    Full,
    /// The console's own dither (the original game's dots): the effects' area drawn a second time, each of the
    /// picture's pixels the console's own value.
    Dither,
    /// The original's dither with no second drawing, its dots fine: each light layer written as the original writes
    /// it at each of the picture's pixels (the console's dot of the game pixel it lies in, the 5-bit cut), and each
    /// pixel of the area under and round it given the console's own value of what is drawn there. The look of
    /// `Dither`; under HDR the layers' own dots are lifted, as in the original's picture.
    Fine,
    /// The same with each dot one of the game's pixels, whole: a light layer's write worked once at the game pixel's
    /// middle, and the area under and round it moved by one offset a game pixel (how far the console's dot and cut
    /// move the picture there), keeping its own pixels and its smooth values.
    Large,
}

impl Effects {
    pub fn name(self) -> &'static str {
        match self {
            Effects::Full => "full",
            Effects::Dither => "dither",
            Effects::Fine => "fine",
            Effects::Large => "large",
        }
    }

    pub fn from_name(name: &str) -> Option<Effects> {
        [Effects::Full, Effects::Dither, Effects::Fine, Effects::Large].into_iter().find(|e| e.name() == name)
    }

    /// The Graphics page's row, round: Full Color, Original Dither (the area drawn again), Original Fine (the
    /// original's dots with no second drawing; the owner, Nov 22: "put it like a third option"). Large, which only
    /// a settings file names, stands at Fine's place and is left by any step.
    pub const ROW: [Effects; 3] = [Effects::Full, Effects::Dither, Effects::Fine];

    pub fn stepped(self, step: i32) -> Effects {
        let here = if self == Effects::Large { Effects::Fine } else { self };
        let at = Effects::ROW.iter().position(|e| *e == here).unwrap_or(0) as i32;
        Effects::ROW[(at + step).rem_euclid(Effects::ROW.len() as i32) as usize]
    }
}
/// The grain's range, in % of the game's pixel.
pub const GRAIN_RANGE: (u16, u16) = (25, 800);

/// Steady 3D (Version 1's row; docs/notes/steady-3d.md): which of the game's 3D models leave the console's whole-pixel
/// corners and flat textures at Resolution Original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Steady {
    /// The console's 3D.
    #[default]
    Off,
    /// Every model by the Corners and Textures rows.
    On,
    /// The characters with what they hold by the two rows; the rest as Off.
    Moving,
}

impl Steady {
    /// In the menu's order (Version 1's: Off, On, Moving Only).
    pub const ALL: [Steady; 3] = [Steady::Off, Steady::On, Steady::Moving];

    pub fn name(self) -> &'static str {
        match self {
            Steady::Off => "off",
            Steady::On => "on",
            Steady::Moving => "moving",
        }
    }

    pub fn from_name(name: &str) -> Option<Steady> {
        Steady::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The menu's value.
    pub fn label(self) -> &'static str {
        match self {
            Steady::Off => "Off",
            Steady::On => "On",
            Steady::Moving => "Moving Only",
        }
    }

    /// Next or previous (wrapping).
    pub fn stepped(self, step: i32) -> Steady {
        let at = Steady::ALL.iter().position(|&s| s == self).unwrap_or(0) as i32;
        Steady::ALL[(at + step).rem_euclid(Steady::ALL.len() as i32) as usize]
    }
}

/// What the console did to a 3D draw that Steady 3D leaves on it: its corners on whole pixels of the game's screen
/// (`snapped`), its texture spread flat on the screen across each triangle (`flat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Console {
    pub snapped: bool,
    pub flat: bool,
}

impl Console {
    /// All of the console's.
    pub const ALL: Console = Console { snapped: true, flat: true };
}

/// The Color Look (the Graphics page's row): the game's own picture in Full Color, with the owner's jitter, or as the
/// original shows it (the owner, Nov 20: "We'll switch the game to the original dither").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorLook {
    Full,
    Jitter,
    /// Version 1's Color Look "Original", the console's own picture (docs/notes/original-look.md): every write the game
    /// dithers takes the 4x4 dot at the game's own pixel and is cut to the 5-bit step, every other write and every
    /// blend is in whole 5-bit steps (the 15-bit colour); the dots on the game's own pixels at every Resolution (n x n
    /// of the picture's at Resolution n). Never the jitter with it.
    OriginalDither,
}

impl ColorLook {
    /// In the row's order.
    pub const ALL: [ColorLook; 3] = [ColorLook::Full, ColorLook::Jitter, ColorLook::OriginalDither];

    /// Its word.
    pub fn name(self) -> &'static str {
        match self {
            ColorLook::Full => "full",
            ColorLook::Jitter => "jitter",
            ColorLook::OriginalDither => "dither",
        }
    }

    pub fn from_name(name: &str) -> Option<ColorLook> {
        ColorLook::ALL.into_iter().find(|l| l.name() == name)
    }

    /// Next or previous (wrapping).
    pub fn stepped(self, step: i32) -> ColorLook {
        let at = ColorLook::ALL.iter().position(|&l| l == self).unwrap_or(0) as i32;
        ColorLook::ALL[(at + step).rem_euclid(ColorLook::ALL.len() as i32) as usize]
    }
}

/// The Graphics page's first row, the look (the owner, Nov 21, 1 am: "the option itself should be like a look. Is it
/// original or native?"): each look sets the rows it names and leaves the rest as they are; any row can be changed
/// afterwards, and the row then reads Custom. Which one the picture has is read from the rows (`Picture::look`), never
/// kept apart, so a settings file reads as whichever is true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Original,
    Native,
}

impl Look {
    /// In the row's order.
    pub const ALL: [Look; 2] = [Look::Original, Look::Native];

    /// The rows it sets.
    pub fn rows(self) -> LookRows {
        match self {
            Look::Original => ORIGINAL_LOOK,
            Look::Native => NATIVE_LOOK,
        }
    }
}

/// The rows a look sets, each to its value (none: left as it is). A row the owner adds to a look is one field here, in
/// `set` and in `has`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookRows {
    pub resolution: Option<Resolution>,
    pub scale: Option<Scale>,
    pub color: Option<ColorLook>,
    pub effects: Option<Effects>,
    pub steady: Option<Steady>,
    /// Lighting: Per-pixel (true) or the original's (false).
    pub lighting: Option<bool>,
    /// Smooth: the base carried smooth (true) or in the game's whole values (false).
    pub smooth: Option<bool>,
    /// Grounding: on or off.
    pub grounding: Option<bool>,
}

impl LookRows {
    /// None of the rows.
    pub const NONE: LookRows = LookRows { resolution: None, scale: None, color: None, effects: None, steady: None, lighting: None, smooth: None, grounding: None };

    /// Its rows set in `p`.
    pub fn set(&self, p: &mut Picture) {
        if let Some(v) = self.resolution {
            p.resolution = v;
        }
        if let Some(v) = self.scale {
            p.scale = v;
        }
        if let Some(v) = self.color {
            p.set_color_look(v);
        }
        if let Some(v) = self.effects {
            p.effects = v;
        }
        if let Some(v) = self.steady {
            p.steady = v;
        }
        if let Some(v) = self.lighting {
            p.lighting = v;
        }
        if let Some(v) = self.smooth {
            p.smooth = v;
        }
        if let Some(v) = self.grounding {
            p.grounding = v;
        }
    }

    /// Every one of its rows is as it sets them in `p`.
    pub fn has(&self, p: &Picture) -> bool {
        fn same<T: PartialEq>(want: Option<T>, now: T) -> bool {
            want.is_none_or(|w| w == now)
        }
        same(self.resolution, p.resolution)
            && same(self.scale, p.scale)
            && same(self.color, p.color_look())
            && same(self.effects, p.effects)
            && same(self.steady, p.steady)
            && same(self.lighting, p.lighting)
            && same(self.smooth, p.smooth)
            && same(self.grounding, p.grounding)
    }
}

/// Original (the owner, Nov 21: "they should just make it original... with a smooth frame rate, and also keep the
/// original scaling... that makes it look authentic"; "we'll set it to original lighting if it doesn't cost anything"):
/// Resolution Original, the original's colours and dither, the light layers in the original's dots, the console's 3D
/// (Steady 3D Off), Screen Scale Original, the original's light, no grounding (the original has none). The frame rate
/// is not a row: the game's pace as it is.
pub const ORIGINAL_LOOK: LookRows = LookRows {
    resolution: Some(Resolution::Times(1)),
    scale: Some(Scale::Original),
    color: Some(ColorLook::OriginalDither),
    effects: Some(Effects::Dither),
    steady: Some(Steady::Off),
    lighting: Some(false),
    smooth: Some(false),
    grounding: Some(false),
};

/// Native: the owner's own preferences ("Native will set things to my preferences. I think they will be defined later
/// ... for example, jitter plus the original effects"), his to redefine here: the screen's own pixels, his jitter, the
/// light layers in the original's dots, the light worked at every pixel; every other row as it is. His defaults, said
/// Nov 26 for both games: "native resolution or native look, native frame rate, jitter, original fine, lamp, and
/// original grounding ... and the clear maps on": Effects Original Fine and the Grounding on are Native's since then
/// (the grounding in either way, as the lighting; a game started with no settings has the Original way and the lamp).
pub const NATIVE_LOOK: LookRows = LookRows {
    resolution: Some(Resolution::Native),
    color: Some(ColorLook::Jitter),
    effects: Some(EFFECTS_DEFAULT),
    // The base smooth (the owner, Nov 21: "yes").
    smooth: Some(true),
    // Per-pixel (the owner, Nov 21, 4:20 pm: "when I on a native, the lightning should be per pixel").
    lighting: Some(true),
    grounding: Some(true),
    ..LookRows::NONE
};

impl Jitter {
    /// What the drawing lays: the share of the console's dot (0: none, Full Color as it is).
    pub fn share(&self) -> f32 {
        if self.on { f32::from(self.strength.min(100)) / 100.0 } else { 0.0 }
    }

    /// The step Fine Jitter cuts to, in the game's values (0 .. 256 from black to white: 8 the console's own, 1 the
    /// finest); 0 for today's jitter.
    pub fn fine_step(&self) -> f32 {
        match self.kind {
            Kind::Jitter => 0.0,
            Kind::Fine => 256.0 / f32::from(self.steps.clamp(FINE_STEPS[0], FINE_STEPS[3])),
        }
    }
}

/// The resolution the picture is drawn at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Resolution {
    /// The screen's own pixels.
    #[default]
    Native,
    /// The game's lines times n (1 to `MOST`).
    Times(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    pub resolution: Resolution,
    pub scale: Scale,
    /// 0: Auto; else the game's lines times k.
    pub size: u8,
    pub jitter: Jitter,
    /// The Color Look is the original's dither (`color_look`).
    pub original_dither: bool,
    pub effects: Effects,
    /// Clear Maps (Version 1's row): the paper maps drawn from the finer pictures of SH Studio's Maps page, where there
    /// are some. The settings file's `clearmaps=on|off`, Version 1's key; on when the file has no line for it.
    pub clear_maps: bool,
    /// Steady 3D and its Corners and Textures rows (Version 1's; `steady_jobs`).
    pub steady: Steady,
    pub steady_corners: bool,
    pub steady_textures: bool,
    /// Per-pixel lighting (the Graphics page's last row, Lighting: Original or Per-pixel; the owner, Nov 20): the game's
    /// own light worked at every pixel (engine::looks `lighting`). The settings file's `looks.lighting=on|off`, the key
    /// SH Studio's Light & Shadows page writes; Native's, on, when the file has no line for it. The look Original sets the
    /// original's light, Native per-pixel (the owner, Nov 21).
    pub lighting: bool,
    /// How Per-pixel throws the flashlight's light (the Lighting row's Soft edges or Real lamp; the owner, Nov 21:
    /// "It's off, soft edges, and real lamp"; "Let's keep it at real lamp as the default"). The settings file's
    /// `looks.lighting.way`, the key SH Studio's Light & Shadows page writes; the lamp when the file has no line. The old hard line (`today`) comes only
    /// from SH Studio's save.
    pub light_way: LightWay,
    /// The base picture carried smooth (`full_color.smooth`, the Graphics page's Smooth row): Full Color, and the
    /// jitter's base, without the game's whole values' steps; never the original's dither. Native's: on.
    pub smooth: bool,
    /// The game's 2D pictures without their dither (`pictures.smooth`; the owner, Nov 21: "what about the 2D scenes?
    /// Can we smooth them over, smooth the banding there?"; docs/notes/smooth-2d.md): each texel of the console's 5-bit
    /// colours shown as the mean of itself and its neighbours within one 5-bit step. SH Studio's HDR page shows it; no
    /// row, off unless the file says on.
    pub smooth_2d: bool,
    /// The grounding (the Graphics page's Grounding row, Off or On; the owner, Nov 22): darkening where things meet,
    /// the rooms' baked at the disc's conversion and a soft patch round characters' feet (engine::looks `grounding`,
    /// drawn with the settings file's grounding numbers; nothing traced while playing). The settings file's
    /// `looks.grounding=on|off`, the key SH Studio's Light & Shadows page writes; off when the file has no line for it.
    pub grounding: bool,
    /// What the grounding's strengths take when it is on (the row's Original or Contact; the owner, Nov 23: "when I
    /// open it, it's off, original, and this"): engine::looks `GroundWay`, the file's `looks.grounding.way`; Original
    /// when the file has no line for it.
    pub ground_way: GroundWay,
    /// Widescreen (`Widescreen`): the 3D across the whole picture, the flat screens 4:3; the movies whole or zoomed.
    pub widescreen: Widescreen,
}

impl Default for Picture {
    /// A game started with no settings: the Native look (`NATIVE_LOOK`), every other row the game's own start.
    fn default() -> Picture {
        let mut p = Picture {
            resolution: Resolution::Native,
            scale: Scale::Original,
            size: 0,
            jitter: JITTER,
            original_dither: false,
            effects: EFFECTS_DEFAULT,
            clear_maps: true,
            lighting: false,
            light_way: LightWay::Lamp,
            smooth: false,
            smooth_2d: false,
            grounding: false,
            ground_way: GroundWay::Original,
            steady: Steady::Off,
            steady_corners: true,
            steady_textures: true,
            widescreen: Widescreen::Off,
        };
        NATIVE_LOOK.set(&mut p);
        p
    }
}

/// Widescreen (the Graphics page's Widescreen row; the owner, Dec 10: "not stretching the pictures, but ... the black
/// bars on the left and the right will be filled with natural picture"; work/widescreen-study): the game's 3D drawn
/// across the whole picture at the same height of view, so a screen wider than 4:3 shows more of the world at its sides,
/// never stretched; every flat screen (title, menus, map, inventory, close-ups, movies) stays 4:3 with black beside it.
/// Off: the 4:3 picture as before. The movies, the game's own films, stay whole with black sides under On; under
/// Zoom Movies they fill the width, their top and bottom cut (the owner's idea, Dec 11, to compare). The settings
/// file's `picture.widescreen=off|on|zoom_movies`; Off when the file has no line for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Widescreen {
    #[default]
    Off,
    On,
    ZoomMovies,
}

impl Widescreen {
    pub const ALL: [Widescreen; 3] = [Widescreen::Off, Widescreen::On, Widescreen::ZoomMovies];

    pub fn name(self) -> &'static str {
        match self {
            Widescreen::Off => "off",
            Widescreen::On => "on",
            Widescreen::ZoomMovies => "zoom_movies",
        }
    }

    pub fn from_name(name: &str) -> Option<Widescreen> {
        Widescreen::ALL.into_iter().find(|w| w.name() == name)
    }

    /// The 3D drawn across the whole picture.
    pub fn on(self) -> bool {
        self != Widescreen::Off
    }

    /// One step on, round.
    pub fn stepped(self, step: i32) -> Widescreen {
        let at = Widescreen::ALL.iter().position(|&w| w == self).unwrap_or(0) as i32;
        Widescreen::ALL[(at + step).rem_euclid(Widescreen::ALL.len() as i32) as usize]
    }
}

/// The game's columns a picture `width` x `height` shows across with Widescreen on: the 4:3's 320 times its width
/// over the 4:3's (at least 320: a window no wider than 4:3 shows the 4:3).
pub fn wide_columns(width: u32, height: u32) -> f32 {
    let four_three = (height as f32 * 4.0 / 3.0).min(width as f32);
    if four_three <= 0.0 {
        return GAME_COLUMNS as f32;
    }
    (GAME_COLUMNS as f32 * width as f32 / four_three).max(GAME_COLUMNS as f32)
}

/// The game's columns added each side of a picture drawn below native with Widescreen on, on a picture `width` x
/// `height` whose 4:3 is laid `laid` pixels wide: the picture's own extra columns (`wide_columns`), halved and whole,
/// as many as still fit beside the 4:3 at its scale.
pub fn wide_extra(width: u32, height: u32, laid: u32) -> u32 {
    let wanted = ((wide_columns(width, height) - GAME_COLUMNS as f32) / 2.0).floor().max(0.0) as u32;
    let fits = if laid == 0 { 0 } else { (width as u64 * GAME_COLUMNS as u64 / laid as u64) as u32 };
    wanted.min(fits.saturating_sub(GAME_COLUMNS) / 2)
}

/// The game's columns a picture `width` x `height` (the window's own, beside any side bars) shows across for the
/// game's screen `screen` (its own pixels) with the settings `picture`: the game's 320, or with Widescreen on as
/// gpu::picture `placed` lays it: at native the picture's whole width over the 4:3 it fits (`wide_columns`, on the
/// 4:3's whole pixels); drawn below native the whole columns added each side (`wide_extra`, by the width the Screen
/// Scale lays the 4:3 at for that screen).
pub fn shown_columns(picture: &Picture, width: u32, height: u32, screen: [u32; 2]) -> f32 {
    if !picture.widescreen.on() || width == 0 || height == 0 {
        return GAME_COLUMNS as f32;
    }
    let (w, h) = (u64::from(width), u64::from(height));
    let down = h.min(w * 3 / 4);
    let across = (down * 4 / 3).min(w).max(1);
    let area = [((w - across) / 2) as u32, ((h - down) / 2) as u32, across as u32, down as u32];
    match picture.placing(width, height, area, screen).laid {
        Some(laid) => (GAME_COLUMNS + 2 * wide_extra(width, height, laid[2])) as f32,
        None => (GAME_COLUMNS as f32 * width as f32 / across as f32).max(GAME_COLUMNS as f32),
    }
}

/// Where a picture goes on the screen: its drawn size and the rectangle it is laid into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placing {
    /// The size the picture is drawn at (the whole output at native).
    pub drawn: [u32; 2],
    /// Where it is laid on the output: x, y, width, height (none: drawn at the output's own pixels).
    pub laid: Option<[u32; 4]>,
}

impl Placing {
    /// Drawn for a picture finer than the game's (Clear Maps' maps; Version 1's rule: its copy raised to the picture's
    /// detail, up to what the screen shows in real pixels): a picture drawn below the screen's pixels drawn at the
    /// pixels it is laid on, in the same place; at native as it is.
    pub fn finer(self) -> Placing {
        match self.laid {
            Some([_, _, w, h]) => Placing { drawn: [w, h], ..self },
            None => self,
        }
    }
}

impl Picture {
    /// Native, no jitter: the picture exactly as the game draws it (the renderer's start, and a check's).
    pub const PLAIN: Picture =
        Picture {
            resolution: Resolution::Native,
            scale: Scale::Original,
            size: 0,
            jitter: Jitter { on: false, ..JITTER },
            original_dither: false,
            effects: Effects::Full,
            clear_maps: false,
            lighting: false,
            light_way: LightWay::Lamp,
            smooth: false,
            smooth_2d: false,
            grounding: false,
            ground_way: GroundWay::Original,
            steady: Steady::Off,
            steady_corners: true,
            steady_textures: true,
            widescreen: Widescreen::Off,
        };

    /// What the console did to the 3D that is left on it now (Version 1's Steady 3D), for a picture drawn at the game's
    /// own pixels (`original`: Resolution Original, `level_for` 1), for the still things and for a character's drawing
    /// (with what it holds): none at any other resolution (the 3D steady, as the renderer draws it); at Original Off
    /// all of it, On each row's half that is off, Moving Only that for the characters and all of it for the rest.
    /// (Both rows off is Off.) The effects (the game's own sprites and shapes) are the console's at Original whatever
    /// the rows: Version 1's Steady 3D is its mesh drawing's.
    pub fn steady_jobs(&self, original: bool) -> [Console; 2] {
        if !original {
            return [Console::default(); 2];
        }
        let rows = Console { snapped: !self.steady_corners, flat: !self.steady_textures };
        match self.steady {
            Steady::Off => [Console::ALL; 2],
            Steady::On => [rows; 2],
            Steady::Moving => [Console::ALL, rows],
        }
    }

    /// The Color Look: the jitter when it is on, else the original's dither or Full Color.
    pub fn color_look(&self) -> ColorLook {
        match (self.jitter.on, self.original_dither) {
            (true, _) => ColorLook::Jitter,
            (false, true) => ColorLook::OriginalDither,
            (false, false) => ColorLook::Full,
        }
    }

    pub fn set_color_look(&mut self, look: ColorLook) {
        self.jitter.on = look == ColorLook::Jitter;
        self.original_dither = look == ColorLook::OriginalDither;
    }

    /// The look the rows make (Original or Native; none: Custom). The first in the row's order whose rows all match.
    pub fn look(&self) -> Option<Look> {
        Look::ALL.into_iter().find(|l| l.rows().has(self))
    }

    /// The rows of look `look` set, the rest as they are.
    pub fn set_look(&mut self, look: Look) {
        look.rows().set(self);
    }

    /// The settings as the file gives them; a key missing or not readable keeps its default (and says so).
    pub fn from_settings(settings: &Settings) -> Picture {
        let mut p = Picture::default();
        let number = |key: &str, (low, high): (i64, i64)| -> Option<i64> {
            let text = settings.get(key)?;
            match text.parse::<i64>() {
                Ok(v) => Some(v.clamp(low, high)),
                Err(_) => {
                    eprintln!("[settings] {key}={text}: a whole number {low} to {high}: the default kept");
                    None
                }
            }
        };
        match settings.get("picture.resolution") {
            None | Some("native") => {}
            Some(_) => {
                if let Some(n) = number("picture.resolution", (1, MOST as i64)) {
                    p.resolution = Resolution::Times(n as u8);
                }
            }
        }
        if let Some(name) = settings.get("picture.scale") {
            match Scale::from_name(name) {
                Some(s) => p.scale = s,
                None => eprintln!("[settings] picture.scale={name}: original, sharpest, fill or fillhard: original kept"),
            }
        }
        match settings.get("picture.size") {
            None | Some("auto") => {}
            Some(_) => {
                if let Some(k) = number("picture.size", (1, MOST as i64)) {
                    p.size = k as u8;
                }
            }
        }
        match settings.get("jitter") {
            None => {}
            Some("on") => p.jitter.on = true,
            Some("off") => p.jitter.on = false,
            Some(text) => eprintln!("[settings] jitter={text}: on or off: on kept"),
        }
        if let Some(v) = number("jitter.strength", (0, 100)) {
            p.jitter.strength = v as u8;
        }
        if let Some(v) = number("jitter.colour", (0, 100)) {
            p.jitter.colour = v as u8;
        }
        if let Some(v) = number("jitter.grain", (GRAIN_RANGE.0 as i64, GRAIN_RANGE.1 as i64)) {
            p.jitter.grain = v as u16;
        }
        match settings.get("original_dither") {
            None | Some("off") => {}
            Some("on") => p.original_dither = true,
            Some(text) => eprintln!("[settings] original_dither={text}: on or off: off kept"),
        }
        if let Some(name) = settings.get("jitter.dots") {
            match Dots::from_name(name) {
                Some(d) => p.jitter.dots = d,
                None => eprintln!("[settings] jitter.dots={name}: grid, whole or pixel: {} kept", p.jitter.dots.name()),
            }
        }
        if let Some(name) = settings.get("jitter.kind") {
            match Kind::from_name(name) {
                Some(k) => p.jitter.kind = k,
                None => eprintln!("[settings] jitter.kind={name}: jitter or fine: {} kept", p.jitter.kind.name()),
            }
        }
        if let Some(text) = settings.get("jitter.steps") {
            match text.parse::<u16>().ok().filter(|n| FINE_STEPS.contains(n)) {
                Some(n) => p.jitter.steps = n,
                None => eprintln!("[settings] jitter.steps={text}: 32, 64, 128 or 256: {} kept", p.jitter.steps),
            }
        }
        if let Some(name) = settings.get("effects") {
            match Effects::from_name(name) {
                Some(e) => p.effects = e,
                None => eprintln!("[settings] effects={name}: full, dither, fine or large: {} kept", p.effects.name()),
            }
        }
        match settings.get("clearmaps") {
            None | Some("on") => {}
            Some("off") => p.clear_maps = false,
            Some(text) => eprintln!("[settings] clearmaps={text}: on or off: on kept"),
        }
        if let Some(name) = settings.get("steady") {
            match Steady::from_name(name) {
                Some(s) => p.steady = s,
                None => eprintln!("[settings] steady={name}: off, on or moving: off kept"),
            }
        }
        for (key, row) in [("steady_corners", &mut p.steady_corners), ("steady_textures", &mut p.steady_textures)] {
            match settings.get(key) {
                None | Some("on") => {}
                Some("off") => *row = false,
                Some(text) => eprintln!("[settings] {key}={text}: on or off: on kept"),
            }
        }
        match settings.get("looks.lighting") {
            None => {}
            Some("on") => p.lighting = true,
            Some("off") => p.lighting = false,
            Some(text) => eprintln!("[settings] looks.lighting={text}: on or off: {} kept", if p.lighting { "on" } else { "off" }),
        }
        if let Some(text) = settings.get("looks.lighting.way") {
            match LightWay::named(text) {
                Ok(way) => p.light_way = way,
                Err(wants) => eprintln!("[settings] looks.lighting.way={text}: {wants}: {} kept", p.light_way.name()),
            }
        }
        match settings.get("full_color.smooth") {
            None => {}
            Some("on" | "middle") => p.smooth = true,
            Some("off") => p.smooth = false,
            Some(text) => eprintln!("[settings] full_color.smooth={text}: on or off: {} kept", if p.smooth { "on" } else { "off" }),
        }
        match settings.get("pictures.smooth") {
            None | Some("off") => {}
            Some("on") => p.smooth_2d = true,
            Some(text) => eprintln!("[settings] pictures.smooth={text}: on or off: off kept"),
        }
        match settings.get("looks.grounding") {
            None => {}
            Some("on") => p.grounding = true,
            Some("off") => p.grounding = false,
            Some(text) => eprintln!("[settings] looks.grounding={text}: on or off: {} kept", if p.grounding { "on" } else { "off" }),
        }
        if let Some(text) = settings.get("looks.grounding.way") {
            match GroundWay::named(text) {
                Ok(way) => p.ground_way = way,
                Err(wants) => eprintln!("[settings] looks.grounding.way={text}: {wants}: {} kept", p.ground_way.name()),
            }
        }
        if let Some(text) = settings.get("picture.widescreen") {
            match Widescreen::from_name(text) {
                Some(w) => p.widescreen = w,
                None => eprintln!("[settings] picture.widescreen={text}: off, on or zoom_movies: off kept"),
            }
        }
        p
    }

    /// Every setting as the settings file's keys and values (what `from_settings` reads back).
    pub fn keys(&self) -> Vec<(String, String)> {
        let n = |v: u8| if v == 0 { "auto".to_string() } else { v.to_string() };
        let resolution = match self.resolution {
            Resolution::Native => "native".to_string(),
            Resolution::Times(k) => k.to_string(),
        };
        vec![
            ("picture.resolution".into(), resolution),
            ("picture.scale".into(), self.scale.name().into()),
            ("picture.size".into(), n(self.size)),
            ("jitter".into(), if self.jitter.on { "on" } else { "off" }.into()),
            ("jitter.strength".into(), self.jitter.strength.to_string()),
            ("jitter.colour".into(), self.jitter.colour.to_string()),
            ("jitter.grain".into(), self.jitter.grain.to_string()),
            ("jitter.dots".into(), self.jitter.dots.name().into()),
            ("jitter.kind".into(), self.jitter.kind.name().into()),
            ("jitter.steps".into(), self.jitter.steps.to_string()),
            ("original_dither".into(), if self.original_dither { "on" } else { "off" }.into()),
            ("effects".into(), self.effects.name().into()),
            ("clearmaps".into(), if self.clear_maps { "on" } else { "off" }.into()),
            ("steady".into(), self.steady.name().into()),
            ("steady_corners".into(), if self.steady_corners { "on" } else { "off" }.into()),
            ("steady_textures".into(), if self.steady_textures { "on" } else { "off" }.into()),
            ("looks.lighting".into(), if self.lighting { "on" } else { "off" }.into()),
            ("looks.lighting.way".into(), self.light_way.name().into()),
            ("full_color.smooth".into(), if self.smooth { "on" } else { "off" }.into()),
            ("pictures.smooth".into(), if self.smooth_2d { "on" } else { "off" }.into()),
            ("looks.grounding".into(), if self.grounding { "on" } else { "off" }.into()),
            ("looks.grounding.way".into(), self.ground_way.name().into()),
            ("picture.widescreen".into(), self.widescreen.name().into()),
        ]
    }

    /// The keys of the settings that differ from `before`, with their values.
    pub fn changed_keys(&self, before: &Picture) -> Vec<(String, String)> {
        self.keys().into_iter().zip(before.keys()).filter(|(new, old)| new.1 != old.1).map(|(new, _)| new).collect()
    }

    /// The Resolution's level drawn on a screen whose 4:3 is `lines` tall, for play's screen of the game's 224 lines
    /// (none: native). A level at the screen's lines or above is native: the picture is never drawn finer than the
    /// screen shows.
    pub fn level_on(&self, lines: u32) -> Option<u8> {
        self.level_for(lines, GAME_LINES)
    }

    /// The Resolution's level drawn on a screen whose 4:3 is `lines` tall, for a game's screen of `game_lines` (the
    /// lines the game set its screen to: 224 in play, 448 on its menus and maps): none, native, when n times them is
    /// at the screen's lines or above.
    pub fn level_for(&self, lines: u32, game_lines: u32) -> Option<u8> {
        match self.resolution {
            Resolution::Times(n) if (n as u32) * game_lines.max(1) < lines => Some(n),
            _ => None,
        }
    }

    /// The highest level below a screen whose 4:3 is `lines` tall (0: none; the screen unknown, 0 lines: 8).
    pub fn levels_below(lines: u32) -> u8 {
        if lines == 0 {
            return 8;
        }
        (lines.saturating_sub(1) / GAME_LINES).min(MOST as u32) as u8
    }

    /// The largest Size on a screen whose 4:3 is `lines` tall (the screen unknown: 8).
    pub fn sizes_on(lines: u32) -> u8 {
        if lines == 0 {
            return 8;
        }
        (lines / GAME_LINES).clamp(1, MOST as u32) as u8
    }

    /// Where the picture goes on an output of `width` x `height` (its 4:3 middle `area`: x, y, width, height), for the
    /// game's screen `screen` (its own pixels, as the game set it for this picture: 320 x 224 in play, 320 x 448 on the
    /// title, the item screen, the paper maps, the results, 640 x 448 the Konami logo, 512 x 448 the staff roll;
    /// docs/notes/original-resolution.md).
    ///
    /// The game's rule: each screen has its own pixels, and the picture is drawn at n times its lines, the game's
    /// screen filling it; across, n times the screen on square pixels (`square_screen`: 640 on a 448-line screen of 320
    /// columns), so the disc's pictures keep their own pixels and the 3D in the screen has square ones. Where it goes
    /// on the screen never depends on them (Version 1's: a 448-line screen's lines are half as tall, so it fills the
    /// same rectangle as play's 224).
    pub fn placing(&self, width: u32, height: u32, area: [u32; 4], screen: [u32; 2]) -> Placing {
        let [ax, ay, aw, ah] = area;
        let [sw, sh] = screen.map(|v| v.max(1));
        let Some(n) = self.level_for(ah, sh) else {
            return Placing { drawn: [width, height], laid: None };
        };
        // The game's screen on square pixels times n, laid on the 4:3 as Version 1 lays its picture.
        let drawn = square_screen(screen).map(|v| n as u32 * v);
        // The height wanted: as large as fits (Auto), or the Size's (never more than fits).
        let wanted = if self.size == 0 { ah } else { (self.size as u32 * GAME_LINES).min(ah) };
        let (w, h) = match self.scale {
            Scale::Original => {
                // Whole steps of the game's own lines, whatever the Resolution (Version 1's: the resolution never
                // changes where the picture goes).
                let h = (wanted / GAME_LINES).max(1) * GAME_LINES;
                ((h * 4 / 3).min(aw), h.min(ah))
            }
            Scale::Sharpest => {
                // Version 1's (frontend `picture_rect_sized`, `screen_shape`): the screen's shape in pixels of the
                // 320-wide mode and progressive lines (320 x 224 for every screen of the game's) times the largest k
                // that fits the output, with Auto the largest whose blocks are whole pixels of the game's screen; the
                // picture's own shape, wider than the 4:3.
                let clocks = match sw {
                    w if w >= 576 => 4,
                    w if w >= 448 => 5,
                    w if w >= 352 => 7,
                    w if w >= 288 => 8,
                    _ => 10,
                };
                let shape = [(sw * clocks / 8).max(1), if sh > 256 { sh / 2 } else { sh }.max(1)];
                let fits = (width / shape[0]).min(ah / shape[1]).max(1);
                let k = if self.size == 0 {
                    (1..=fits).rev().find(|&k| shape[0] * k % sw == 0 && shape[1] * k % sh == 0).unwrap_or(fits)
                } else {
                    (self.size as u32).min(fits).max(1)
                };
                let (w, h) = ((shape[0] * k).min(width), (shape[1] * k).min(ah));
                return Placing { drawn, laid: Some([(width - w) / 2, ay + (ah - h) / 2, w, h]) };
            }
            Scale::Fill | Scale::FillHard => ((wanted * 4 / 3).min(aw), wanted),
        };
        Placing { drawn, laid: Some([ax + (aw - w) / 2, ay + (ah - h) / 2, w, h]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_their_defaults() {
        let path = std::env::temp_dir().join(format!("picture-{}.txt", std::process::id()));
        assert_eq!(Picture::from_settings(&Settings::open(&path)), Picture::default());
        std::fs::write(&path, "picture.resolution=3\npicture.scale=fillhard\npicture.size=2\njitter=off\njitter.strength=999\njitter.grain=x\njitter.dots=whole\neffects=dither\nclearmaps=off\nlooks.lighting=off\nfull_color.smooth=off\nlooks.grounding=off\n").unwrap();
        let p = Picture::from_settings(&Settings::open(&path));
        assert_eq!((p.resolution, p.scale, p.size, p.effects), (Resolution::Times(3), Scale::FillHard, 2, Effects::Dither));
        assert!(!p.clear_maps, "clearmaps=off");
        assert!(Picture::default().clear_maps, "Clear Maps on when the file has no line for it");
        assert!(!p.lighting && Picture::default().lighting, "Per-pixel lighting: off as the file says; Native's, on, when it has no line");
        assert!(!p.smooth && Picture::default().smooth, "the smooth base: off as the file says; Native's, on, when it has no line");
        assert!(!Picture::default().smooth_2d && !p.smooth_2d, "the 2D pictures as they are unless the file says so");
        assert!(!p.grounding && Picture::default().grounding, "the grounding: off as the file says; Native's, on, when it has no line");
        assert_eq!((Picture::default().ground_way, Picture::default().light_way, Picture::default().effects), (GroundWay::Original, LightWay::Lamp, Effects::Fine), "his defaults (Nov 26): the Original grounding, the lamp, Original Fine");
        assert!(p.keys().contains(&("looks.grounding".into(), "off".into())), "SH Studio's key");
        assert_eq!(p.jitter, Jitter { on: false, strength: 100, dots: Dots::Whole, ..JITTER });
        assert_eq!((JITTER.kind, JITTER.fine_step()), (Kind::Jitter, 0.0), "today's jitter unless the file says fine");
        std::fs::write(&path, "jitter.kind=fine\njitter.steps=64\nfull_color.smooth=middle\npictures.smooth=on\n").unwrap();
        let middle = Picture::from_settings(&Settings::open(&path));
        assert!(middle.smooth && middle.keys().contains(&("full_color.smooth".into(), "on".into())), "its earlier name reads as on");
        assert!(middle.smooth_2d && middle.keys().contains(&("pictures.smooth".into(), "on".into())));
        let fine = middle.jitter;
        assert_eq!((fine.kind, fine.steps, fine.fine_step()), (Kind::Fine, 64, 4.0));
        std::fs::write(&path, "jitter.kind=finest\njitter.steps=100\n").unwrap();
        assert_eq!(Picture::from_settings(&Settings::open(&path)).jitter, JITTER, "values it does not know: the defaults kept");
        assert_eq!(Jitter { kind: Kind::Fine, steps: 32, ..JITTER }.fine_step(), 8.0, "32 steps: the console's own step");
        let text: String = p.keys().iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(&path, text).unwrap();
        assert_eq!(Picture::from_settings(&Settings::open(&path)), p, "the keys read back");
        let _ = std::fs::remove_file(&path);
        let before = Picture::default();
        let after = Picture { scale: Scale::Fill, ..before };
        assert_eq!(after.changed_keys(&before), vec![("picture.scale".to_string(), "fill".to_string())]);
    }

    /// Version 1's Steady 3D keys (`steady`, `steady_corners`, `steady_textures`; Off, On, On when missing) read back, and
    /// what each mode leaves of the console at Resolution Original (none elsewhere).
    #[test]
    fn steady_3d() {
        let path = std::env::temp_dir().join(format!("picture-steady-{}.txt", std::process::id()));
        std::fs::write(&path, "steady=moving\nsteady_corners=off\n").unwrap();
        let p = Picture::from_settings(&Settings::open(&path));
        assert_eq!((p.steady, p.steady_corners, p.steady_textures), (Steady::Moving, false, true));
        let back: String = p.keys().iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(&path, back).unwrap();
        assert_eq!(Picture::from_settings(&Settings::open(&path)), p, "the keys read back");
        let _ = std::fs::remove_file(&path);
        let rows = Console { snapped: true, flat: false };
        assert_eq!(p.steady_jobs(true), [Console::ALL, rows], "Moving Only: the characters by the rows, the rest the console's");
        assert_eq!(Picture { steady: Steady::On, ..p }.steady_jobs(true), [rows; 2]);
        assert_eq!(Picture::default().steady_jobs(true), [Console::ALL; 2], "Off (the default): the console's 3D");
        assert_eq!(Picture { steady: Steady::On, steady_corners: false, steady_textures: false, ..p }.steady_jobs(true), [Console::ALL; 2]);
        assert_eq!(p.steady_jobs(false), [Console::default(); 2], "not at Original: steady, as today");
        assert_eq!(Steady::Off.stepped(-1), Steady::Moving);
    }

    /// The Color Look's three values from their keys (the jitter wins over the original's dither, as SH Studio's Jitter
    /// page turns it on). The looks: Original sets its eight rows, Native its five, every other row as it was; a row of
    /// the look changed afterwards reads Custom, one outside it leaves the look; the look is read from the rows, so the
    /// owner's settings file of today reads Native and nothing in it changes.
    #[test]
    fn the_looks() {
        let mut p = Picture::default();
        assert_eq!(p.color_look(), ColorLook::Jitter);
        p.set_color_look(ColorLook::OriginalDither);
        assert_eq!((p.jitter.on, p.original_dither, p.color_look()), (false, true, ColorLook::OriginalDither));
        p.jitter.on = true;
        assert_eq!(p.color_look(), ColorLook::Jitter, "never the dither with the jitter on top");
        assert_eq!([ColorLook::Full.stepped(1), ColorLook::Full.stepped(-1)], [ColorLook::Jitter, ColorLook::OriginalDither]);
        // Original: its eight rows; Size, Clear Maps, the Corners and Textures rows and the jitter's values as they were.
        let mut p = Picture { size: 2, scale: Scale::Fill, steady: Steady::On, steady_corners: false, lighting: true, clear_maps: false, effects: Effects::Full, ..Picture::default() };
        assert_eq!(p.look(), None, "Custom");
        p.set_look(Look::Original);
        assert_eq!(p.look(), Some(Look::Original));
        assert_eq!(
            (p.resolution, p.scale, p.color_look(), p.effects, p.steady, p.lighting),
            (Resolution::Times(1), Scale::Original, ColorLook::OriginalDither, Effects::Dither, Steady::Off, false)
        );
        assert!(!p.smooth, "Original: the game's whole values");
        assert!(!p.grounding, "Original: no grounding");
        assert_eq!((p.size, p.clear_maps, p.steady_corners, p.jitter.strength), (2, false, false, 36));
        p.size = 3;
        assert_eq!(p.look(), Some(Look::Original), "a row Original does not set: still Original");
        p.lighting = true;
        assert_eq!(p.look(), None, "one of its rows changed: Custom");
        // Native: the screen's pixels, the jitter, the effects in the original's fine dots, the light per pixel, the
        // grounding; the rest as they were.
        p.lighting = false;
        p.set_look(Look::Native);
        assert_eq!(p.look(), Some(Look::Native));
        assert_eq!((p.resolution, p.color_look(), p.effects, p.lighting, p.steady, p.scale), (Resolution::Native, ColorLook::Jitter, Effects::Fine, true, Steady::Off, Scale::Original));
        assert!(p.smooth, "Native: the base smooth");
        p.smooth = false;
        assert_eq!(p.look(), None, "Smooth changed: Custom");
        p.smooth = true;
        // The grounding: Native's is on (the owner, Nov 26), in either way; Original's off. Each reads Custom with the
        // other's.
        assert!(p.grounding, "Native: the grounding on");
        p.grounding = false;
        assert_eq!(p.look(), None, "Native with the grounding off: Custom");
        p.set_look(Look::Original);
        assert!(!p.grounding);
        p.grounding = true;
        assert_eq!(p.look(), None, "Original with the grounding on: Custom");
        p.set_look(Look::Native);
        assert!(p.grounding && p.look() == Some(Look::Native));
        p.ground_way = GroundWay::Contact;
        assert_eq!(p.look(), Some(Look::Native), "the grounding's other way: Native still, as the lighting's");
        p.effects = Effects::Dither;
        assert_eq!(p.look(), None, "Original Dither is no longer Native's");
        // The owner's settings file as it is (Nov 26): Native, and read back unchanged.
        let path = std::env::temp_dir().join(format!("picture-looks-{}.txt", std::process::id()));
        let his = "effects=fine\npicture.resolution=native\njitter=on\npicture.scale=original\npicture.size=auto\nsteady=off\nlooks.grounding=on\nlooks.grounding.way=original\nlooks.lighting=on\nlooks.lighting.way=lamp\n";
        std::fs::write(&path, his).unwrap();
        let p = Picture::from_settings(&Settings::open(&path));
        assert_eq!(p.look(), Some(Look::Native));
        assert!(p.changed_keys(&Picture::from_settings(&Settings::open(&path))).is_empty());
        assert_eq!(Picture::default().look(), Some(Look::Native), "a game started with no settings: Native");
        let _ = std::fs::remove_file(&path);
    }

    /// Native draws at the output's own pixels; a level below the screen draws the game's 320 x 224 times n and is laid
    /// by the Screen Scale; a level at the screen's lines or above is native.
    #[test]
    fn where_the_picture_goes() {
        let area = [0, 0, 960, 720];
        let native = Picture::default();
        let play = [GAME_COLUMNS, GAME_LINES];
        assert_eq!(native.placing(960, 720, area, play), Placing { drawn: [960, 720], laid: None });
        let p = |n, scale, size| Picture { resolution: Resolution::Times(n), scale, size, ..native };
        assert_eq!(p(4, Scale::Original, 0).placing(960, 720, area, play).laid, None, "896 lines is above 720: native");
        // 1x on 720 lines: 320 x 224 drawn; Original 3 whole steps (672), Fill all of it; Sharpest 3 x 3 blocks.
        let one = p(1, Scale::Original, 0).placing(960, 720, area, play);
        assert_eq!(one.drawn, [320, 224]);
        assert_eq!(one.laid, Some([32, 24, 896, 672]));
        assert_eq!(p(1, Scale::Sharpest, 0).placing(960, 720, area, play).laid, Some([0, 24, 960, 672]));
        assert_eq!(p(2, Scale::Sharpest, 0).placing(3024, 1964, [203, 0, 2618, 1964], play).laid, Some([232, 86, 2560, 1792]));
        assert_eq!(p(3, Scale::Fill, 0).placing(3024, 1964, [203, 0, 2618, 1964], play).drawn, [960, 672]);
        assert_eq!(p(1, Scale::Fill, 0).placing(960, 720, area, play).laid, Some([0, 0, 960, 720]));
        assert_eq!(p(1, Scale::FillHard, 2).placing(960, 720, area, play).laid, Some([181, 136, 597, 448]));
        // On the owner's full screen (3024x1964: the 4:3 from column 203, 2618 wide): 2x Original, 4 steps of 448.
        let wide = [203, 0, 2618, 1964];
        assert_eq!(p(2, Scale::Original, 0).placing(3024, 1964, wide, play).laid, Some([317, 86, 2389, 1792]));
        assert_eq!(p(2, Scale::Original, 0).placing(960, 720, area, play).laid, Some([32, 24, 896, 672]), "2x on 720: 3 steps of 224");
        // A screen the game set to 448 lines (its menus, maps, item screen): drawn at n x 448 on square pixels (480p's
        // 640 x 448 at 1x, its 320 columns two of the picture's each), laid where play's is.
        let menu = p(1, Scale::Original, 0).placing(960, 720, area, [320, 448]);
        assert_eq!((menu.drawn, menu.laid), ([640, 448], Some([32, 24, 896, 672])), "the item screen at Original: 640 x 448");
        assert_eq!(p(1, Scale::Original, 0).placing(3024, 1964, wide, [320, 448]).laid, p(1, Scale::Original, 0).placing(3024, 1964, wide, play).laid);
        assert_eq!(p(2, Scale::Original, 0).placing(960, 720, area, [320, 448]).laid, None, "896 lines is above 720: native");
        assert_eq!(p(2, Scale::Original, 0).placing(3024, 1964, wide, [320, 448]).drawn, [1280, 896], "2x: the same times 2");
        assert_eq!(p(1, Scale::Original, 0).placing(3024, 1964, wide, [640, 448]).drawn, [640, 448], "the Konami logo's 640 x 448");
        assert_eq!(p(1, Scale::Original, 0).placing(3024, 1964, wide, [512, 448]).drawn, [1024, 448], "the staff roll's 512, two each");
        assert_eq!(p(3, Scale::Original, 0).placing(3024, 1964, wide, play).drawn, [960, 672], "play: the game's 320 x 224 times n");
        // Sharpest (Version 1's): 320 x 224 times the largest k whose blocks are whole pixels of the 448-line screen
        // (k even: each of its pixels k x k/2).
        assert_eq!(p(1, Scale::Sharpest, 0).placing(960, 720, area, [320, 448]).laid, Some([160, 136, 640, 448]));
        assert_eq!(p(1, Scale::Sharpest, 0).placing(3024, 1964, wide, [320, 448]).laid, Some([232, 86, 2560, 1792]));
        assert_eq!(Picture::levels_below(1964), 8);
        assert_eq!(Picture::levels_below(720), 3);
        assert_eq!(Picture::levels_below(224), 0);
    }
}
