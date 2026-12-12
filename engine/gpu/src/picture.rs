// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The picture's resolution, its scaling to the screen and the jitter (engine::picture; docs/notes/picture.md).
//!
//! - Drawn at native (the default), everything is as before: the picture is the output's own size and the final pass
//!   reads it pixel for pixel.
//! - Drawn below the screen's pixels (Resolution n: the game's screen on square pixels times n, 320 x 224 in play,
//!   640 x 448 on its menus and maps of 320 x 448: engine::picture `square_screen`), the scene, the 2D and the item
//!   view are drawn into a picture of that size, the game's screen filling it (its pixels a little taller than wide, as
//!   the console's; the disc's pictures on their own pixels, each a whole number of the picture's across); the final
//!   pass lays it into its 4:3 rectangle by the Screen Scale (output.wgsl `drawn_at`): nearest, or sharp bilinear (each
//!   pixel's edge mixed by the area it covers), black around it.
//! - The jitter: each write the game dithers (scene.wgsl, item.wgsl, output.wgsl `jittered`) takes a share of the
//!   console's own dot (its 4x4 pattern on the 5-bit step) over Full Color's value; its dots on the pixels of the
//!   screen the game set (320 x 224 in play, 320 x 448 on its menus and maps) across the 4:3, the 3D's on that screen's
//!   square pixels (640 x 448 on those menus; in play the same) (at Resolution n each dot n x n of the picture's
//!   pixels; at native the 4:3's width over 320 by its height over 224 in play, half as tall on a 448-line screen),
//!   times the grain.
//! - Fine Jitter (the jitter's `Kind::Fine`; docs/notes/fine-jitter.md): the same dots on the same writes, of the value as
//!   the base carries it (smooth with the Smooth row on), cut to a finer step (`Jitter::fine_step`), so they are weaker
//!   and sit where the finer steps fall; its brightness and colour Full Color's.
//! - The original's dither (Color Look Original Dither; docs/notes/original-look.md): the picture as the original shows
//!   it, every write the game dithers the console's own value on the same grid, the blends and the picture on whole
//!   5-bit steps (`ORIGINAL`); never the jitter.
//! - The effects (the Effects row; gpu::area): on the effects' area (Version 1's: the game's pixels a light layer
//!   changes, grown 3 of them) the picture is drawn again without the jitter, every write the game dithers in Full
//!   Color or, with Original Dither, as the console's own value (scene.wgsl `laid`, the view's `jitter.w`).
//!   `Effects::Fine` and `Effects::Large` reach the original's values with no second drawing: each light layer is
//!   written as the original writes it in the Color Look's own picture (`EFFECTS_FINE`, `EFFECTS_ORIGINAL`; scene.wgsl
//!   `original_write`), and the area is only marked there, for the grade to give it the original's dots (`effects_dots`;
//!   gpu::area `mark`, output.wgsl `fs_grade`).
//! - Steady 3D (Version 1's rows; docs/notes/steady-3d.md): drawn at Resolution Original, what the console did to the
//!   3D that the rows leave on it (`steady_numbers`; scene.wgsl and item.wgsl `steady`): corners on whole pixels of the
//!   game's screen on square pixels (`square_screen`), textures flat on the screen.

use crate::camera::Area;
pub use engine::picture::{ColorLook, Console, Dots, Effects, GAME_COLUMNS, GAME_LINES, Jitter, Kind, Picture, Placing, Resolution, Scale, square_screen};

/// The game's screens, each in its own pixels (docs/notes/original-resolution.md): play's, its menus' and maps', the
/// Konami logo's, the staff roll's.
pub const GAME_SCREENS: [[u32; 2]; 4] = [[GAME_COLUMNS, GAME_LINES], [GAME_COLUMNS, 2 * GAME_LINES], [640, 2 * GAME_LINES], [512, 2 * GAME_LINES]];

/// The side bars a window holds beside its picture (the app's readout stands in one): its output's size in pixels with
/// them, and the width it has without them.
pub type SideBars = ([u32; 2], u32);

/// Where the picture goes on an output of `out` pixels for the game's screen `screen`: the 4:3 middle the game's
/// screen is fitted in (`camera::fitted`), and the placing (engine::picture `placing`). `bars`: on the output that is
/// a window's with its side bars the picture is laid exactly as on that window's output without them, in the middle of
/// the wider one (the owner, Dec 2: switching the readout may not move or resize the game's picture; a picture laid
/// wider than the 4:3, Screen Scale Sharpest below Native, would else grow with the window). None, or an output of
/// another size: as ever.
pub fn placed(picture: &Picture, out: [u32; 2], bars: Option<SideBars>, screen: [u32; 2]) -> (Area, Placing) {
    let own = own_width(out, bars);
    let each = (out[0] - own) / 2;
    let mut area = crate::camera::fitted(own, out[1]);
    let mut placing = picture.placing(own, out[1], [area.x, area.y, area.width, area.height].map(|v| v as u32), screen);
    area.x += each as f32;
    // Widescreen below native: the drawn picture wider by whole columns of the game's each side, laid as much wider at
    // the same scale (engine::picture `wide_extra`); the game's screen its middle (`laid_screen`).
    if picture.widescreen.on()
        && let Some(laid) = &mut placing.laid
    {
        let extra = engine::picture::wide_extra(own, out[1], laid[2]);
        if extra > 0 {
            let per_column = placing.drawn[0] / GAME_COLUMNS;
            let width = ((laid[2] as u64 * (GAME_COLUMNS + 2 * extra) as u64 + GAME_COLUMNS as u64 / 2) / GAME_COLUMNS as u64) as u32;
            let width = width.min(own);
            laid[0] = (own - width) / 2;
            laid[2] = width;
            placing.drawn[0] += 2 * extra * per_column;
        }
    }
    match &mut placing.laid {
        Some(laid) => laid[0] += each,
        // (Native: drawn at the output's own pixels, the game's screen in `area`.)
        None => placing.drawn = out,
    }
    (area, placing)
}

/// The game's screen in a picture drawn below native of `size` (the whole picture, `whole`) for the game's screen on
/// square pixels `square`: the whole picture, or with Widescreen its middle `square`'s shape at its height. `game`:
/// the picture as drawn at the game's own pixels (`placed`'s `drawn`), `size` itself but for a finer picture
/// (`Placing::finer`: drawn at the pixels it is laid on), whose game's screen is the same share of its width, the laid
/// 4:3 (the square screen's shape at the finer picture's height would be wider than the 4:3, by 7% at Screen Scale
/// Original, a finer map then running into the side bars).
pub fn laid_screen(whole: Area, size: [u32; 2], game: [u32; 2], square: [u32; 2]) -> Area {
    let width = (square[0] as u64 * game[1] as u64 / square[1].max(1) as u64) as u32;
    if width >= game[0] {
        return whole;
    }
    let width = (width as u64 * size[0] as u64 / game[0] as u64) as u32;
    Area { x: ((size[0] - width) / 2) as f32, y: 0.0, width: width as f32, height: size[1] as f32 }
}

/// The width the picture is laid by on an output of `out` pixels: the window's own where `out` is its output with its
/// side bars (`placed`), else the output's.
pub fn own_width(out: [u32; 2], bars: Option<SideBars>) -> u32 {
    bars.filter(|b| b.0 == out && b.1 < out[0]).map_or(out[0], |b| b.1.max(1))
}

/// The columns of an output of `out` pixels the game's picture is ever laid on with the settings `picture` (`bars`
/// as `placed`): from the leftmost to past the rightmost of every screen of the game's (`GAME_SCREENS`). What is left
/// of the first and from the second on is the bar beside the picture, whatever the game shows.
pub fn columns(picture: &Picture, out: [u32; 2], bars: Option<SideBars>) -> [u32; 2] {
    GAME_SCREENS.iter().fold([out[0], 0], |[left, right], &screen| {
        let (area, placing) = placed(picture, out, bars, screen);
        let [x, w] = placing.laid.map_or([area.x as u32, area.width as u32], |l| [l[0], l[2]]);
        [left.min(x), right.max(x + w)]
    })
}

/// The bytes of the final pass's and the 2D's numbers (output.wgsl `Look`).
pub(crate) const LOOK_BYTES: usize = 144;

/// The jitter's numbers (`jitter_numbers`): the first eight as the shaders' `jitter` and `jitter_from`, the last four
/// where its dots sit (`Dots`: the shaders' `jitter_dots`), the third of them the base carried smooth (`SMOOTH`), the
/// fourth Fine Jitter's step (`Jitter::fine_step`; 0: today's jitter).
pub(crate) type JitterNumbers = [f32; 12];

/// The looks' paths a 3D picture may take (scene.wgsl `STEADY_3D`, `JITTER` ... `SMOOTH`): each the one test of the
/// view's numbers the shader makes for it, so a scene pipeline made for a picture's paths leaves the others out of its
/// pixel program, and the tests of those it takes, and draws that picture exactly as one made with every path
/// (`Paths::ALL`, the shader's defaults: each by the view's numbers; checked on the card, scene.wgsl). Then HDR's planes
/// its final pass reads (`with_hdr`; scene.wgsl `HDR_OVER`, `HDR_LIT`), which have no test: on (the default) or off.
/// Then the frame's own: the game's fog on (scene.wgsl `FOG`), its light a point light (`POINT_LIGHT`). Last the effects'
/// dots fine (`EFFECTS_FINE`), a test of the view's numbers as the first seven.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Paths(u16);

impl Paths {
    /// Every path (the shader's defaults): a pipeline that draws any view.
    pub(crate) const ALL: Paths = Paths(0xfff);
    /// The pipeline constants' names, one bit each.
    const NAMES: [&'static str; 12] = ["STEADY_3D", "JITTER", "FINE_JITTER", "DOTS_PIXEL", "EFFECTS_ORIGINAL", "OWN_PICTURE", "SMOOTH", "HDR_OVER", "HDR_LIT", "FOG", "POINT_LIGHT", "EFFECTS_FINE"];
    /// HDR's two (`with_hdr`).
    const HDR_OVER: u16 = 1 << 7;
    const HDR_LIT: u16 = 1 << 8;
    /// The game's fog on (`of`'s `fog`), the frame's light a point light (`point`).
    const FOG: u16 = 1 << 9;
    const POINT_LIGHT: u16 = 1 << 10;
    /// The effects' dots fine (`of`: the jitter's numbers' fourth `EFFECTS_FINE`).
    const EFFECTS_FINE: u16 = 1 << 11;
    /// The paths a picture's own pipelines take without their test where the picture takes them: all but the smooth
    /// base, which keeps it (taken without it, the card's compiler works the base's values in another order and rounds
    /// some differently: his picture at the infirmary changed, Nov 24; checked on the card, as each path left out), and
    /// the fog, whose picture's programs stay today's (left out where the fog is off). (A picture whose light is no
    /// point light keeps the view's kind: scene.wgsl `light_kind`.)
    const UNTESTED: u16 = 0b1101_1011_1111;

    /// The paths a view with the jitter's numbers `jitter` and Steady 3D's `steady` takes (scene.wgsl's tests of
    /// `view.jitter`, `view.jitter_dots` and `view.steady`, in the order of `NAMES`), in a frame whose game's fog is on
    /// (`fog`: gpu::lighting `fog_on`, the view's `fog_colour.w`) and whose light is a point light (`point`: the view's
    /// `game_light.w` 1).
    pub(crate) fn of(jitter: &JitterNumbers, steady: &[f32; 4], fog: bool, point: bool) -> Paths {
        let tests = [
            steady[0] > 0.0,
            jitter[0] > 0.0,
            jitter[11] > 0.0,
            jitter[8] > 1.5,
            jitter[3] < -0.5,
            jitter[3] > 0.5,
            jitter[10] > 0.5,
        ];
        let frame = Paths::HDR_OVER | Paths::HDR_LIT | if fog { Paths::FOG } else { 0 } | if point { Paths::POINT_LIGHT } else { 0 };
        let fine = if jitter[3] < -1.5 { Paths::EFFECTS_FINE } else { 0 };
        Paths(tests.iter().enumerate().fold(frame | fine, |bits, (i, &on)| bits | (u16::from(on) << i)))
    }

    /// These paths for a picture with HDR in use, whose final pass reads the over picture's light (`over`: the game's
    /// light past white shown, the game laying its grey: hdr.wgsl step 5) and the lit area's share (`lit`: the frame's
    /// light source has a lit area, gpu::hdr `lit_area`); neither where its scene is drawn without HDR's planes
    /// (gpu::hdr `planes_read`). A plane's value the final pass never reads is left out of the pixel programs, and an
    /// opaque draw's program without the lit share works the grounded light as HDR's with it does (looks.wgsl
    /// `looked_opaque`: today's programs too, drawing a picture HDR's drew). A picture without HDR keeps both (its
    /// programs never write them, and work the light as today's always did).
    pub(crate) fn with_hdr(self, over: bool, lit: bool) -> Paths {
        let off = if over { 0 } else { Paths::HDR_OVER } | if lit { 0 } else { Paths::HDR_LIT };
        Paths(self.0 & !off)
    }

    /// fit-cost (measuring only): these paths with the frame's own (HDR's two, the fog, the point light) left to the
    /// view's numbers, as the general programs take them: a program fitted to the settings alone.
    pub(crate) fn settings_only(self) -> Paths {
        Paths(self.0 | Paths::HDR_OVER | Paths::HDR_LIT | Paths::FOG | Paths::POINT_LIGHT)
    }

    /// Up front (renderer `prepare`): these paths without the frame's own (HDR's two, the fog, the point light): the
    /// settings' part.
    pub(crate) fn settings_part(self) -> Paths {
        Paths(self.0 & !(Paths::HDR_OVER | Paths::HDR_LIT | Paths::FOG | Paths::POINT_LIGHT))
    }

    /// Up front: every scene key (HDR's planes drawn, the paths, a point light) a picture whose settings' part is these
    /// paths can take: the fog on or off, a point light or not, and with HDR in use (`hdr`) its planes drawn or not and,
    /// drawn, the values its final pass reads (`with_hdr`): the game's light past white only with the game's light on
    /// (`game_light`) and then wherever the game lays its grey, the lit area only where it lays its grey (gpu::hdr
    /// `lit_area`); without HDR both kept (`of`).
    pub(crate) fn frame_variants(self, hdr: bool, game_light: bool) -> Vec<(bool, Paths, bool)> {
        let mut keys = Vec::new();
        let read: &[u16] = if game_light { &[0, Paths::HDR_OVER, Paths::HDR_OVER | Paths::HDR_LIT] } else { &[0, Paths::HDR_LIT] };
        for fog in [0, Paths::FOG] {
            for point in [false, true] {
                let base = self.0 | fog | if point { Paths::POINT_LIGHT } else { 0 };
                if hdr {
                    keys.push((false, Paths(base), point));
                    keys.extend(read.iter().map(|&r| (true, Paths(base | r), point)));
                } else {
                    keys.push((false, Paths(base | Paths::HDR_OVER | Paths::HDR_LIT), point));
                }
            }
        }
        keys
    }

    /// Up front: every light layers' marks' paths (`of`: HDR's two kept) a picture whose settings' part is these can take.
    pub(crate) fn marks_variants(self) -> Vec<Paths> {
        [0, Paths::FOG].iter().flat_map(|&fog| [0, Paths::POINT_LIGHT].map(|point| Paths(self.0 | Paths::HDR_OVER | Paths::HDR_LIT | fog | point))).collect()
    }

    /// The pipeline constants for these paths: each path never taken (0, scene.wgsl `PATH_NEVER`), always (1,
    /// `PATH_ALWAYS`), or, one that keeps its test (not `UNTESTED`), by the view's numbers (2, `PATH_BY_VIEW`); none for
    /// `ALL`, which takes each by the view's numbers. (`ALL` is no picture's own: the light layers written as the
    /// original writes them and the original's own picture never go together.)
    pub(crate) fn constants(self) -> Vec<(&'static str, f64)> {
        if self == Paths::ALL {
            return Vec::new();
        }
        let path = |i: usize| match ((self.0 >> i) & 1, (Paths::UNTESTED >> i) & 1) {
            (0, _) => 0.0,
            (_, 1) => 1.0,
            _ => 2.0,
        };
        let mut list: Vec<(&'static str, f64)> = Paths::NAMES.iter().enumerate().map(|(i, &name)| (name, path(i))).collect();
        // (fit-cost, measuring only: fitted to the settings alone, the frame's own left to the shader's defaults.)
        if crate::renderer::fit_mode() == 1 {
            list.retain(|(n, _)| !matches!(*n, "HDR_OVER" | "HDR_LIT" | "FOG" | "POINT_LIGHT"));
        }
        list
    }
}

/// The paths the grade's and the final pass's pictures may take (output.wgsl `SCALED` ... `FINE_2D`, `LARGE`,
/// `TWO_LEVELS`): each the one test of the look's numbers (`look_bytes`) or Black Level's (gpu::black_level `numbers`)
/// the shader makes for it, so a pipeline made for a picture's paths leaves the others out of its program, and the tests
/// of those it takes, and draws that picture exactly as the general one (the shader's defaults: each by the numbers;
/// checked on the card). Then HDR's final pass's steps the picture takes (`with_steps`; hdr.wgsl `HDR_LIFT` ...
/// `HDR_LIT_AREA`), its pipeline's alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct OutputPaths(u16);

impl OutputPaths {
    /// The pipeline constants' names, one bit each: the final pass's two, then the grade's (the smooth base the final
    /// pass's too), then HDR's final pass's steps; last the grade's Effects Large and the final pass's two levels.
    const NAMES: [&'static str; 16] = [
        "SCALED",
        "BLACK_LEVEL",
        "SMOOTH_BASE",
        "ORIGINAL",
        "EFFECTS_DOTS",
        "GREY",
        "JITTER_2D",
        "DOTS_PIXEL_2D",
        "FINE_2D",
        "HDR_LIFT",
        "HDR_GREY",
        "HDR_PAST_WHITE",
        "HDR_LAYERS",
        "HDR_LIT_AREA",
        "LARGE",
        "TWO_LEVELS",
    ];
    /// The final pass's paths (`fs_final`, `fs_final_hdr`).
    const FINAL: u16 = 0b1000_0000_0000_0111;
    /// The grade's (`fs_grade`).
    const GRADE: u16 = 0b0100_0001_1111_1100;
    /// HDR's final pass's steps (`fs_final_hdr` alone).
    const STEPS: u16 = 0b11_1110_0000_0000;

    /// The paths a picture with these numbers takes (output.wgsl's tests of `look` and `black.how`, in the order of
    /// `NAMES`), read from the bytes the shaders get. The grade's one write it dithers is the grey's (`look.grey.w` 2):
    /// its jitter is taken only with that grey (a grey handed as its step, gpu::canvas `once_a_frame`, takes none).
    /// Effects Large's dots (`look.two_d.z`) are taken only inside the effects' dots, and Black Level's two levels
    /// (`black.how.w`, the fog's share left as drawn, kept between 0 and 1: mixed only strictly between) only with Black
    /// Level on: a picture without them never takes either.
    pub(crate) fn of(look: &[u8; LOOK_BYTES], black: &[u8]) -> OutputPaths {
        let number = |bytes: &[u8], i: usize| f32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]);
        let n = |i: usize| number(look, i);
        let tests = [n(2) > 0.0, number(black, 0) >= 0.5, n(18) > 0.5, n(15) > 2.5, n(21) > 0.0, n(31) > 0.5, n(9) > 0.0 && n(31) > 1.5, n(16) > 1.5, n(19) > 0.0];
        let kept = number(black, 3);
        let large = tests[4] && n(22) > 0.5;
        let two_levels = tests[1] && kept > 0.0 && kept < 1.0;
        let bits = tests.iter().enumerate().fold(0, |bits, (i, &on)| bits | (u16::from(on) << i));
        OutputPaths(bits | u16::from(large) << 14 | u16::from(two_levels) << 15)
    }

    /// Whether the picture's base is carried smooth (`SMOOTH_BASE`): the grade marks each pixel it takes on as it is
    /// (output.wgsl `SMOOTH_MARK`).
    pub(crate) fn smooth_base(self) -> bool {
        self.0 & 0b100 != 0
    }

    /// These paths without those only a light layer's pixels take: the effects' dots (`EFFECTS_DOTS`, `LARGE`: read
    /// where the light layers' marks were grown) and HDR's light layers' step (`HDR_LAYERS`: taken where one wrote its
    /// share). The plain program of a picture's pixels no light layer can reach (renderer `shown_pass`).
    pub(crate) fn without_layers(self) -> OutputPaths {
        OutputPaths(self.0 & !(1 << 4 | 1 << 12 | 1 << 14))
    }

    /// fit-cost (measuring only): the paths a picture's content decides (the grey, the 2D's jitter of it, Black Level's
    /// two levels, HDR's steps) left out: a program fitted to the settings alone (those left to the numbers: `settings_constants`).
    const CONTENT: u16 = 1 << 5 | 1 << 6 | OutputPaths::STEPS | 1 << 15;
    pub(crate) fn settings_only(self) -> OutputPaths {
        OutputPaths(self.0 & !OutputPaths::CONTENT)
    }

    /// Up front (renderer `prepare`): every one of these paths (the settings' part, `settings_only`) a picture can take:
    /// the grey laid or not, dithered by the 2D's jitter (`jitter`) or not, Black Level's two levels (with Black Level
    /// on) or one, and with HDR's planes (`hdr`) each of its final pass's steps but the game's light past white, which is
    /// the game's light's (`game_light`: gpu::hdr `steps`).
    pub(crate) fn content_variants(self, hdr: bool, jitter: bool, game_light: bool) -> Vec<OutputPaths> {
        let greys: &[u16] = if jitter { &[0, 1 << 5, 1 << 5 | 1 << 6] } else { &[0, 1 << 5] };
        let levels: &[u16] = if (self.0 & (1 << 1)) != 0 { &[0, 1 << 15] } else { &[0] };
        let past_white = if game_light { 1 << 11 } else { 0 };
        let steps: Vec<u16> = if hdr { (0..32u16).map(|s| s << 9).filter(|s| s & (1 << 11) == past_white).collect() } else { vec![0] };
        let mut all = Vec::new();
        for &grey in greys {
            for &level in levels {
                for &step in &steps {
                    all.push(OutputPaths(self.0 | grey | level | step));
                }
            }
        }
        all
    }

    /// The final pass's paths, with HDR's steps where it is HDR's (`hdr`): its pipeline's key (`with_steps`).
    pub(crate) fn final_of(self, hdr: bool) -> OutputPaths {
        OutputPaths(self.of_final().0 | if hdr { self.0 & OutputPaths::STEPS } else { 0 })
    }

    /// The final pass's paths alone.
    pub(crate) fn of_final(self) -> OutputPaths {
        OutputPaths(self.0 & OutputPaths::FINAL)
    }

    /// These paths with the steps HDR's final pass takes on the picture (gpu::hdr `steps`: the 2D's lift, the grey laid,
    /// the game's light past white, a light layer, the lit area), for its pipeline (`fs_final_hdr`).
    pub(crate) fn with_steps(self, steps: [bool; 5]) -> OutputPaths {
        OutputPaths(steps.iter().enumerate().fold(self.0 & !OutputPaths::STEPS, |bits, (i, &on)| bits | (u16::from(on) << (9 + i))))
    }

    /// The grade's paths alone.
    pub(crate) fn of_grade(self) -> OutputPaths {
        OutputPaths(self.0 & OutputPaths::GRADE)
    }

    /// The pipeline constants for the final pass's paths (`of_final`; HDR's, `hdr`, with its steps: `with_steps`) or the
    /// grade's (`of_grade`): each path of its own never taken (0, output.wgsl `PATH_NEVER`) or always (1, `PATH_ALWAYS`).
    pub(crate) fn constants(self, grade: bool, hdr: bool) -> Vec<(&'static str, f64)> {
        self.constants_of(match (grade, hdr) {
            (true, _) => OutputPaths::GRADE,
            (false, false) => OutputPaths::FINAL,
            (false, true) => OutputPaths::FINAL | OutputPaths::STEPS,
        })
    }

    /// The pipeline constants for the grade and the final pass as one (renderer `shown_pass`, output.wgsl `fs_shown`):
    /// both passes' paths, and with HDR (`hdr`) its steps.
    pub(crate) fn constants_shown(self, hdr: bool) -> Vec<(&'static str, f64)> {
        self.constants_of(OutputPaths::GRADE | OutputPaths::FINAL | if hdr { OutputPaths::STEPS } else { 0 })
    }

    fn constants_of(self, own: u16) -> Vec<(&'static str, f64)> {
        // (fit-cost, measuring only: fitted to the settings alone, the content's paths left to the numbers.)
        let own = if crate::renderer::fit_mode() == 1 { own & !OutputPaths::CONTENT } else { own };
        OutputPaths::NAMES.iter().enumerate().filter(|(i, _)| own & (1 << i) != 0).map(|(i, &name)| (name, f64::from(self.0 >> i & 1))).collect()
    }
}

/// The 3D's jobs (scene.wgsl `STEADY_SNAPPED`, `STEADY_FLAT`) as the shaders read them.
fn jobs(c: Console) -> f32 {
    (c.snapped as u8 | (c.flat as u8) << 1) as f32
}

/// Steady 3D's numbers for a picture placed by `placing` (before Clear Maps' finer picture) of the 3D's screen
/// `screen` (the game's on square pixels, `square_screen`): its pixels across half the view (x, y; 0: Steady 3D does
/// not act, the 3D steady as at every resolution but Original), the still things' jobs and a character's drawing's
/// (`Picture::steady_jobs`).
pub(crate) fn steady_numbers(picture: &Picture, placing: &Placing, screen: [u32; 2]) -> [f32; 4] {
    let original = placing.laid.is_some() && picture.resolution == Resolution::Times(1);
    if !original {
        return [0.0; 4];
    }
    let [stills, moving] = picture.steady_jobs(true);
    [screen[0].max(1) as f32 / 2.0, screen[1].max(1) as f32 / 2.0, jobs(stills), jobs(moving)]
}

/// The jitter's numbers for a picture whose game screen is `area`, the game's screen `screen` in its own pixels (320 x
/// 224 in play, 320 x 448 on its menus and maps): the share of the console's dot, its colour (0 to 1), how many of its
/// dots to a pixel down, which picture is drawn (0: the Color Look's; `EFFECTS_ORIGINAL`, `EFFECTS_FINE`, `ORIGINAL`, `area_numbers`), where the dots start (the area's
/// top left), the console's own dots to a pixel down (one to each of the screen's lines), and how many times more dots
/// go to a pixel across than down (the screen's columns over the area's width against its lines over the height: 1 on
/// a picture drawn at the game's own grid, 15/14 in play on a 4:3 of square pixels); then where the dots sit (`Dots`): 0
/// on the game's pixels, each pixel of a dot cut by its own value (today's), 1 the same dots each whole, the value at
/// the game's pixel's middle, 2 a dot on each of the drawn picture's pixels (times the grain), and its dots to a pixel;
/// then whether the base is carried smooth (`SMOOTH`: Full Color and the jitter's base with `Picture::smooth`, never
/// the original's dither); last Fine Jitter's step in the game's values (8 the console's own, 1 the finest; 0: today's
/// jitter, and never with the original's dither).
pub(crate) fn jitter_numbers(picture: &Picture, area: Area, screen: [u32; 2]) -> JitterNumbers {
    let jitter = &picture.jitter;
    let [columns, lines] = screen.map(|v| v.max(1) as f32);
    let per_of = |grain: f32| {
        let cell = area.height / lines * grain / 100.0;
        if cell > 0.0 { 1.0 / cell } else { 0.0 }
    };
    let wide = if area.width > 0.0 { (columns / area.width) / (lines / area.height) } else { 1.0 };
    if picture.color_look() == ColorLook::OriginalDither {
        // The original's own picture: the whole of the console's dot, its own colours, on the game's own pixels.
        return [1.0, 1.0, per_of(100.0), ORIGINAL, area.x, area.y, per_of(100.0), wide, 0.0, 0.0, 0.0, 0.0];
    }
    let (kind, own) = match jitter.dots {
        Dots::Grid => (0.0, 0.0),
        Dots::Whole => (1.0, 0.0),
        Dots::Pixel => (2.0, 100.0 / f32::from(jitter.grain.max(1))),
    };
    let smooth = if picture.smooth { SMOOTH } else { 0.0 };
    let which = match picture.effects {
        Effects::Fine => EFFECTS_FINE,
        Effects::Large => EFFECTS_ORIGINAL,
        Effects::Full | Effects::Dither => 0.0,
    };
    [jitter.share(), f32::from(jitter.colour.min(100)) / 100.0, per_of(f32::from(jitter.grain)), which, area.x, area.y, per_of(100.0), wide, kind, own, smooth, jitter.fine_step()]
}

/// The base carried smooth (the jitter's numbers' eleventh; scene.wgsl `smooth_base`, output.wgsl `smooth_base`): every
/// value of the 3D taken on as it is, not cut to the game's whole values (the pixel's light, its colour, the fog's
/// colour by its amount, the grade), shown on Version 1's line as it is and Black Level worked on it unrounded; a whole
/// value, and so all of the 2D, shown as before. The jitter's dots are the console's cut of the same value, so they are
/// the same over the smooth base. Each of the game's cuts to a whole value is taken at the middle of its step (scene.wgsl
/// `cut`).
pub(crate) const SMOOTH: f32 = 1.0;

/// The mark the grade adds to the graded picture's fourth value where it took the scene's value as it is (output.wgsl
/// `SMOOTH_MARK`).
pub(crate) const SMOOTH_MARK: f64 = 4.0;

/// Which picture is drawn (the jitter's numbers' fourth; scene.wgsl `View::jitter.w`): the Color Look's in the
/// original's own colours and dither (Color Look Original Dither). Every write the game dithers is the console's own
/// value, every blend on whole 5-bit steps with nothing taken for what its half or quarter loses, and the grade cuts
/// the scene's picture to the 5-bit step (output.wgsl `fs_grade`), which drops what the console's whole-number blends
/// dropped; the 2D's blends take the console's whole-number half and quarter (`canvas_pixel`).
pub(crate) const ORIGINAL: f32 = 3.0;

/// Which picture is drawn (the jitter's numbers' fourth; under 0, so every shader's other reading of it is the Color
/// Look's): the Color Look's with each of the game's light layers written as the original writes it, its dots the game
/// pixel's size (`Effects::Large`; the owner, Nov 21: "For every other effect that is in the game that has this dither
/// pattern, it should look like the original... figure out a way to integrate them with full color"). A light layer's
/// write is worked once for each of the game's pixels, at its middle, takes the console's dot there and its 5-bit cut,
/// and is laid by the game's own blend over the Color Look's picture (scene.wgsl `original_write`): every dot whole and
/// where the original's is, at any size of picture, and under HDR the layer's share is that same dotted write. What
/// lies under and round the effect is not drawn again (`effects_dots`). The 2D and the item view have no light layers:
/// theirs is the Color Look's.
pub(crate) const EFFECTS_ORIGINAL: f32 = -1.0;

/// Which picture is drawn: as `EFFECTS_ORIGINAL` with the dots fine (`Effects::Fine`): a light layer's write is worked
/// at each of the picture's own pixels, with the console's dot of the game pixel it lies in and the 5-bit cut
/// (scene.wgsl `fine_effects`).
pub(crate) const EFFECTS_FINE: f32 = -2.0;

/// Whether the effects' area takes the original's dots where it is drawn, with no second drawing (gpu::area `mark`,
/// output.wgsl `fs_grade`): `Effects::Fine` or `Effects::Large` over a Color Look of full colour (the owner, Nov 22:
/// "change the colors underneath it in order to match the original, it's like a trick... the original flare looked
/// alive, and I want to get something similar to it with the least amount of cost"; "the same crispness as the
/// original, but with finer things like earlier today"). In the original's own picture (Color Look Original Dither)
/// every pixel is the console's already.
pub(crate) fn effects_dots(picture: &Picture) -> bool {
    matches!(picture.effects, Effects::Fine | Effects::Large) && picture.color_look() != ColorLook::OriginalDither
}

/// The jitter's numbers of the effects' area's picture (scene.wgsl `laid`): 1 in Full Color, 2 in the console's own
/// dither. None: the area's picture is the Color Look's own (Full Color, no jitter, Effects Full Color; the original's
/// dither with Effects Original Dither), or the area is not drawn again (`Effects::Fine`, `Effects::Large`): nothing
/// to draw again.
pub(crate) fn area_numbers(picture: &Picture, jitter: JitterNumbers) -> Option<JitterNumbers> {
    let original = picture.color_look() == ColorLook::OriginalDither;
    let mode = match picture.effects {
        // (With the Color Look the original's dither the area looks as the rest.)
        Effects::Dither if original => return None,
        Effects::Fine | Effects::Large => return None,
        Effects::Dither => 2.0,
        Effects::Full if picture.jitter.share() > 0.0 || original => 1.0,
        Effects::Full => return None,
    };
    let mut j = jitter;
    j[3] = mode;
    Some(j)
}

/// How a 2D light the effects' area takes is written (output.wgsl `dithered_write`, `Look::area`; canvas.rs
/// `AREA_LIGHT`): every pixel it writes to is in the effects' area, so as the area looks: Full Color with Effects Full
/// Color, else the console's own write (Original Dither, Fine and Large: the original's whole pixel; Version 1's
/// "+ Effects").
pub(crate) fn area_write(picture: &Picture) -> f32 {
    match picture.effects {
        Effects::Full => AREA_FULL,
        Effects::Dither | Effects::Fine | Effects::Large => AREA_ORIGINAL,
    }
}

/// `area_write`: Full Color.
pub(crate) const AREA_FULL: f32 = 1.0;
/// `area_write`: the console's own write.
pub(crate) const AREA_ORIGINAL: f32 = 2.0;

/// The final pass's and the 2D's numbers: where the drawn picture is laid on the output (none: pixel for pixel), the
/// drawn picture's game screen, the Screen Scale, the 2D's jitter numbers `jitter` (which picture: `ORIGINAL`; where
/// its dots sit last), then the 2D pictures without their dither (`smooth_2d`: 1, never in the original's own colours),
/// then the effects' dots (`effects_dots`, known by the picture drawn: `EFFECTS_ORIGINAL`, `EFFECTS_FINE`): the
/// console's own dots to a pixel down (0: none), 1 where each is one of the game's pixels (`Effects::Large`), and how
/// many more go to a pixel across than down: the 3D's (`jitter_3d`, on the 3D's square pixels; in play the 2D's); last
/// the Brightness Level's grey the grade lays (gpu::canvas `Grey`): the pixels it covers, its colour and how it is
/// written (1 as it is, 2 dithered; 0: none); last how a 2D light the effects' area takes is written (`area_write`) and
/// the console's own dots to a pixel down on the 2D's screen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn look_bytes(placing: &Placing, scale: Scale, drawn_area: Area, jitter: JitterNumbers, jitter_3d: JitterNumbers, smooth_2d: bool, grey: Option<crate::canvas::Grey>, area_write: f32) -> [u8; LOOK_BYTES] {
    let laid = placing.laid.map_or([0.0; 4], |r| r.map(|v| v as f32));
    let sharp = (scale == Scale::Fill) as u8 as f32;
    let smooth_2d = (smooth_2d && jitter[3] != ORIGINAL) as u8 as f32;
    let effects = jitter[3] == EFFECTS_ORIGINAL || jitter[3] == EFFECTS_FINE;
    let (grey_area, grey) = match grey {
        Some(g) => (g.area, [g.rgb[0] as f32, g.rgb[1] as f32, g.rgb[2] as f32, if g.dithered { 2.0 } else { 1.0 }]),
        None => ([0.0; 4], [0.0; 4]),
    };
    let numbers: [f32; 36] = [
        laid[0],
        laid[1],
        laid[2],
        laid[3],
        drawn_area.x,
        drawn_area.y,
        drawn_area.width,
        drawn_area.height,
        sharp,
        jitter[0],
        jitter[1],
        jitter[2],
        jitter[4],
        jitter[5],
        jitter[7],
        jitter[3],
        jitter[8],
        jitter[9],
        jitter[10],
        jitter[11],
        smooth_2d,
        if effects { jitter_3d[6] } else { 0.0 },
        (jitter[3] == EFFECTS_ORIGINAL) as u8 as f32,
        jitter_3d[7],
        grey_area[0],
        grey_area[1],
        grey_area[2],
        grey_area[3],
        grey[0],
        grey[1],
        grey[2],
        grey[3],
        area_write,
        jitter[6],
        0.0,
        0.0,
    ];
    let mut bytes = [0u8; LOOK_BYTES];
    for (b, x) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        b.copy_from_slice(&x.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    /// A window's side bars never move or resize the picture: at every Resolution, Screen Scale and Size, for every
    /// screen of the game's, in windows of many shapes, the picture on the window's output with its bars is the one on
    /// its output without them, half the bars further right (centred as it was); with none said, and on an output of
    /// another size (the full screen), exactly `placing` and `fitted` as ever.
    #[test]
    fn side_bars_leave_the_picture_as_it_is() {
        use engine::picture::Resolution;
        let mut checked = 0;
        let (mut wider, mut grew) = (0, 0);
        for own in [[1792u32, 1344u32], [1280, 960], [896, 672], [1992, 1344], [1200, 1800], [640, 480], [2560, 1440], [1532, 960]] {
            for add in [0u32, 118, 176, 352, 350] {
                let out = [own[0] + add, own[1]];
                let bars = (add > 0).then_some((out, own[0]));
                for resolution in std::iter::once(Resolution::Native).chain((1..=8).map(Resolution::Times)) {
                    for scale in [Scale::Original, Scale::Sharpest, Scale::Fill, Scale::FillHard] {
                        for size in 0..=8u8 {
                            let picture = Picture { resolution, scale, size, ..Picture::PLAIN };
                            for screen in GAME_SCREENS {
                                let area = crate::camera::fitted(own[0], own[1]);
                                let alone = picture.placing(own[0], own[1], [area.x, area.y, area.width, area.height].map(|v| v as u32), screen);
                                assert_eq!(placed(&picture, own, None, screen), (area, alone), "no bars: as ever");
                                let (with_area, with) = placed(&picture, out, bars, screen);
                                assert_eq!((with_area.x, with_area.y, with_area.width, with_area.height), (area.x + (add / 2) as f32, area.y, area.width, area.height), "{own:?} + {add}");
                                match (alone.laid, with.laid) {
                                    (Some(a), Some(w)) => assert_eq!((w, with.drawn), ([a[0] + add / 2, a[1], a[2], a[3]], alone.drawn), "{picture:?} {screen:?} {own:?} + {add}"),
                                    (None, None) => assert_eq!(with.drawn, out, "native: the output's own pixels"),
                                    other => panic!("native on one, laid on the other: {other:?}"),
                                }
                                // The bar beside it: outside every screen's picture.
                                let [left, right] = columns(&picture, out, bars);
                                let [x, w] = with.laid.map_or([with_area.x as u32, with_area.width as u32], |l| [l[0], l[2]]);
                                assert!(left <= x && x + w <= right && right <= out[0], "{left}..{right} holds {x}..{}", x + w);
                                // (What the fix is for, counted: laid by the wider output itself the picture is another.)
                                if add > 0 {
                                    let wide_area = crate::camera::fitted(out[0], out[1]);
                                    let wide = picture.placing(out[0], out[1], [wide_area.x, wide_area.y, wide_area.width, wide_area.height].map(|v| v as u32), screen);
                                    grew += u32::from(wide.laid.map(|l| [l[2], l[3]]) != alone.laid.map(|l| [l[2], l[3]]) || wide_area.width != area.width);
                                    wider += u32::from(wide.laid.is_some_and(|l| l[2] > wide_area.width as u32));
                                }
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        println!("{checked} placings checked; laid by the wider output itself {grew} would be another size, {wider} wider than the 4:3");
        // The bars said for another output (the window's, while the picture goes to the full screen): as with none.
        let p = Picture { resolution: Resolution::Times(2), scale: Scale::Sharpest, ..Picture::PLAIN };
        assert_eq!(placed(&p, [2704, 1696], Some(([2144, 1344], 1792)), GAME_SCREENS[0]), placed(&p, [2704, 1696], None, GAME_SCREENS[0]));
        // His window (896 x 672 points, 2 pixels a point) with its bars (176 points), Sharpest at 2x: 1600 x 1120 as
        // without them, not the 1920 x 1344 the wider window alone would lay.
        assert_eq!(placed(&p, [2144, 1344], Some(([2144, 1344], 1792)), GAME_SCREENS[0]).1.laid, Some([176 + 96, 112, 1600, 1120]));
        assert_eq!(placed(&p, [2144, 1344], None, GAME_SCREENS[0]).1.laid, Some([112, 0, 1920, 1344]));
        assert_eq!(columns(&p, [2144, 1344], Some(([2144, 1344], 1792))), [272, 1872]);
        assert_eq!(columns(&Picture::PLAIN, [2704, 1696], None), [221, 2482], "native on his full screen: the 4:3");
    }

    /// Widescreen on below native, a finer picture (Clear Maps' maps, drawn at the pixels it is laid on): the game's
    /// screen in it lands on the output where the picture drawn at the game's own pixels puts it, the laid 4:3, never
    /// wider (it was the square screen's shape at the finer picture's height: 7% too wide at Screen Scale Original, the
    /// map running into the side bars). Without Widescreen, and drawn at the game's pixels, as ever.
    #[test]
    fn a_finer_picture_keeps_the_game_screen_on_its_4_3() {
        use engine::picture::{Resolution, Widescreen};
        let whole = |s: [u32; 2]| Area { x: 0.0, y: 0.0, width: s[0] as f32, height: s[1] as f32 };
        let mut checked = 0;
        for out in [[640u32, 360u32], [640, 400], [854, 480], [1280, 720], [3456, 2234], [3024, 1964], [2560, 1440], [1600, 1000]] {
            for n in 1..=4 {
                for scale in [Scale::Original, Scale::Sharpest, Scale::Fill, Scale::FillHard] {
                    for widescreen in [Widescreen::Off, Widescreen::On] {
                        let picture = Picture { resolution: Resolution::Times(n), scale, widescreen, clear_maps: true, ..Picture::PLAIN };
                        for screen in &GAME_SCREENS[..2] {
                            let (_, placing) = placed(&picture, out, None, *screen);
                            let Some(laid) = placing.laid else { continue };
                            let square = square_screen(*screen);
                            let at_game = laid_screen(whole(placing.drawn), placing.drawn, placing.drawn, square);
                            let finer = placing.finer();
                            let fine = laid_screen(whole(finer.drawn), finer.drawn, placing.drawn, square);
                            // Each laid on the output: the final pass lays the whole drawn picture on `laid`.
                            let on_out = |a: Area, w: u32| {
                                let k = laid[2] as f32 / w as f32;
                                (laid[0] as f32 + a.x * k, a.width * k)
                            };
                            let (want, got) = (on_out(at_game, placing.drawn[0]), on_out(fine, finer.drawn[0]));
                            assert!((want.0 - got.0).abs() <= 1.0 && (want.1 - got.1).abs() <= 1.0, "{picture:?} {screen:?} {out:?}: {got:?}, the game's {want:?}");
                            if widescreen == Widescreen::Off {
                                assert_eq!(fine, whole(finer.drawn), "no Widescreen: the whole picture");
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 200, "{checked}");
        // The review's case: his full screen, 2x, Screen Scale Original, Widescreen on: the map's 4:3 laid at 2688 of the
        // 3108 drawn (it was 2880); at 854 x 480 at 1x, 597 of 795 (it was 640). (At 640 x 360 the map's 448 lines are
        // drawn at native: nothing finer.)
        for (out, n, want) in [([3456, 2234], 2, (3108, 2688)), ([854, 480], 1, (795, 597))] {
            let picture = Picture { resolution: Resolution::Times(n), widescreen: Widescreen::On, clear_maps: true, ..Picture::PLAIN };
            let (_, placing) = placed(&picture, out, None, GAME_SCREENS[1]);
            let finer = placing.finer();
            let fine = laid_screen(whole(finer.drawn), finer.drawn, placing.drawn, square_screen(GAME_SCREENS[1]));
            assert_eq!((finer.drawn[0], fine.width as u32), want, "{out:?} at {n}x");
        }
    }

    /// The columns the game counts its picture as showing across on a screen of its (engine::picture `shown_columns`,
    /// the paper map's widescreen drawing) are those `placed` lays: at native the output's own width over the 4:3, below
    /// it the drawn picture's columns, at every Resolution, Screen Scale and shape (his 16:10 screens, 16:9, a window).
    #[test]
    fn the_columns_shown_are_those_placed() {
        use engine::picture::{Resolution, Widescreen, shown_columns};
        let mut checked = 0;
        for out in [[3456u32, 2234u32], [2704, 1696], [1728, 1117], [1920, 1080], [2560, 1440], [1280, 800], [1024, 768], [3440, 1440], [854, 480]] {
            for resolution in [Resolution::Native, Resolution::Times(1), Resolution::Times(2), Resolution::Times(3), Resolution::Times(4), Resolution::Times(6)] {
                for scale in [Scale::Original, Scale::Sharpest, Scale::Fill, Scale::FillHard] {
                    for widescreen in [Widescreen::Off, Widescreen::On] {
                        let picture = Picture { resolution, scale, widescreen, clear_maps: true, ..Picture::PLAIN };
                        for screen in &GAME_SCREENS[..2] {
                            let got = shown_columns(&picture, out[0], out[1], *screen);
                            let (area, placing) = placed(&picture, out, None, *screen);
                            let want = match placing.laid {
                                _ if widescreen == Widescreen::Off => GAME_COLUMNS as f32,
                                Some(_) => GAME_COLUMNS as f32 * placing.drawn[0] as f32 / (square_screen(*screen)[0] * placing.drawn[1] / screen[1]) as f32,
                                None => GAME_COLUMNS as f32 * out[0] as f32 / area.width,
                            };
                            assert!((got - want).abs() < 1e-3, "{picture:?} {screen:?} {out:?}: {got}, placed {want}");
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 800, "{checked}");
    }

    use super::*;

    fn bytes<const N: usize>(numbers: &[(usize, f32)]) -> [u8; N] {
        let mut b = [0u8; N];
        for &(i, v) in numbers {
            b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    fn constant(c: &[(&'static str, f64)], name: &str) -> Option<f64> {
        c.iter().find(|(n, _)| *n == name).map(|&(_, v)| v)
    }

    /// Effects Large's dots are the grade's path, taken only inside the effects' dots; Black Level's two levels the final
    /// pass's, taken only with Black Level on and its fog's share strictly between 0 and 1.
    #[test]
    fn the_grades_large_dots_and_black_levels_two_levels() {
        let large: [u8; LOOK_BYTES] = bytes(&[(21, 1.25), (22, 1.0)]);
        let fine: [u8; LOOK_BYTES] = bytes(&[(21, 1.25)]);
        let none: [u8; 32] = bytes(&[]);
        let grade = |look: &[u8; LOOK_BYTES], black: &[u8]| OutputPaths::of(look, black).of_grade().constants(true, false);
        assert_eq!(constant(&grade(&large, &none), "LARGE"), Some(1.0));
        assert_eq!(constant(&grade(&fine, &none), "LARGE"), Some(0.0));
        assert_eq!(constant(&grade(&bytes(&[(22, 1.0)]), &none), "LARGE"), Some(0.0), "no effects' dots: never");
        assert_eq!(constant(&grade(&large, &none), "TWO_LEVELS"), None, "the final pass's alone");
        let last = |black: [u8; 32]| constant(&OutputPaths::of(&fine, &black).of_final().constants(false, false), "TWO_LEVELS");
        assert_eq!(last(bytes(&[(0, 1.0), (3, 0.5)])), Some(1.0));
        assert_eq!(last(bytes(&[(0, 1.0), (3, 1.0)])), Some(0.0), "all of the fog kept: one level");
        assert_eq!(last(bytes(&[(0, 1.0)])), Some(0.0), "none kept: one level");
        assert_eq!(last(bytes(&[(3, 0.5)])), Some(0.0), "Black Level off: never");
        let shown = OutputPaths::of(&large, &bytes::<32>(&[(0, 1.0), (3, 0.5)])).constants_shown(true);
        assert_eq!((constant(&shown, "LARGE"), constant(&shown, "TWO_LEVELS")), (Some(1.0), Some(1.0)));
    }

    /// COLOR's value (the Brightness screen's slider) reaches the final pass as a number alone: no path of the output's
    /// programs reads it, at any Brightness Level, with HDR in use or not. (So the window reads no settings again at
    /// a tick of it: app window.rs `programs_settings`.)
    #[test]
    fn color_picks_no_program() {
        use crate::black_level::{OnPicture, Shown};
        let look: [u8; LOOK_BYTES] = bytes(&[]);
        let base = crate::BlackLevel::default();
        for level in 0..8u8 {
            for hdr in [false, true] {
                let paths = |b: crate::BlackLevel| OutputPaths::of(&look, &b.numbers(Shown::default(), level, hdr));
                for value in [-50, 0, 37, 100] {
                    let mut colours = [None; 8];
                    colours[level as usize] = Some(value);
                    assert!(paths(crate::BlackLevel { colours, ..base }) == paths(base), "Level {level}, COLOR {value}");
                }
            }
        }
    }

    /// The effects' dots fine are the 3D's path of their own: always with Effects Fine, never with Effects Large (the
    /// write at the game pixel's middle is then the only way) or without the light layers' own writes.
    #[test]
    fn the_effects_dots_fine_are_a_path() {
        let of = |which: f32| {
            let mut jitter: JitterNumbers = [0.0; 12];
            jitter[3] = which;
            Paths::of(&jitter, &[0.0; 4], false, false).constants()
        };
        let paths = |which: f32| (constant(&of(which), "EFFECTS_ORIGINAL"), constant(&of(which), "EFFECTS_FINE"));
        assert_eq!(paths(EFFECTS_FINE), (Some(1.0), Some(1.0)));
        assert_eq!(paths(EFFECTS_ORIGINAL), (Some(1.0), Some(0.0)));
        assert_eq!(paths(0.0), (Some(0.0), Some(0.0)));
        assert_eq!(paths(ORIGINAL), (Some(0.0), Some(0.0)));
    }
}
