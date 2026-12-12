// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The map map4_s03's own code: the fence that gives way, the Twinfeeler's pit below it, the hunting rifle and the room of
//! screens.
//!
//! A fence gives way under Harry and falls with him; he lands, dirt spurts and the Twinfeeler rises; the fight. Leaving
//! during the fight sends it back underground; beaten, it bursts through a wall. The room of screens: ten screens show
//! pictures cut from three textures; stepping in, the screens come on with a hum, the camera moves in while the picture
//! trails, then a movie, then "Cheryl!" in her voice; the screens run on at random.
//!
//! Facts: Version 2's maps/map4_s03.rs and Version 1's (their maths, branches, order, values and random draws); the place's
//! file on the player's disc (voice commands, poses, the screens' corners, the pictures' table, the delays).
//!
//! Who decided what: the game's: every step, flag, message, sound, the reels' shots and lengths, the screens' own random
//! numbers (their draws moved on only as the game's are, the draws for the drawing's shake included, since they feed the
//! reels), a texel's place kept in 8 bits (the noise's and the static's offsets run past the picture's 256 texels and
//! come back round: what the screens show). The console's, removed: the textures' screen-memory places and loads for
//! the screens, the blood and the Twinfeeler's textures, the seek ahead of the movie, the picture's mask bits, a
//! screen left out past the console's depth list.
//! The hand-over (`hand_over`, Version 1's `draw_screen`, maps/map4_s03.rs:1207): each screen its picture on its four
//! corners, added over the wall in the screens' grey; the big screen in four quads.
//! Hook-up (the bosses' branch, P41): the Twinfeeler's calls, one block (`boss`).

use engine::Services;
use engine::scene::{self, Blend, Id, Shape};

use crate::chars;
use crate::effects::ids;
use crate::effects::map_fx::item;
use crate::events::{self, AnimCommand, BORDERS_SHOWN, CommonPickup, FADE_AUTO, FADE_START, FADE_WAIT, Walker};
use crate::maps::doors;
use crate::maps::objects;
use crate::maps::pickups::{self, Pickup};
use crate::maps::places::{Hook, NONE, Place};
use crate::maps::script::{self, animate, back_to_play, clear_flag, deg, flag, next_step, q12, set_flag, step};
use crate::environment::Attachment;
use crate::maps::{MapState, harry_in_chunk};
use crate::maths::{self, Vector};
use crate::records::pictures3d::SCREENS;
use crate::sound::requests;
use crate::{World, environment, harry, input, map};

const FENCE_GIVES_WAY: i32 = 320;
const FENCE_FALL_OVER: i32 = 321;
const FELL_ON_BACK: i32 = 322;
const IN_THE_PIT: i32 = 323;
const FIGHT_STARTED: i32 = 324;
const TWINFEELER_AWAKE: i32 = 325;
const TWINFEELER_GONE: i32 = 327;
const TWINFEELER_RISING: i32 = 329;
const BACK_UNDERGROUND: i32 = 335;
const SCREENS_SEEN: i32 = 330;
const CHERYL_HEARD: i32 = 332;
const SCREENS_ON: i32 = 333;
const HUNTING_RIFLE_TAKEN: i32 = 328;
const FIRST_AID_KIT_TAKEN: i32 = 696;
const RIFLE_SHELLS_1_TAKEN: i32 = 697;
const RIFLE_SHELLS_2_TAKEN: i32 = 698;

const HUNTING_RIFLE: u8 = 161;
const LAST_ENEMY: i32 = 24;

const WALL_BREAKS: i32 = 1554;
const FENCE_SOUND: i32 = 1555;
const LANDING: i32 = 1556;
const HUM_1: i32 = 1563;
const HUM_2: i32 = 1564;

const CHERYL_VOICES: [u16; 1] = [4469];

const LANDING_PLACE: Vector = [489472, 0, 579584];
const WALL_SOUND_PLACE: Vector = [540672, -3072, 573440];
const FENCE_SOUND_PLACE: Vector = [534528, 0, -380928];
const HUM_1_PLACE: Vector = [665600, -4608, 210739];
const HUM_2_PLACE: Vector = [681660, -8192, 215359];

/// The Twinfeeler's calls (chars/twinfeeler): the first character is the Twinfeeler in this place.
mod boss {
    use super::*;
    use crate::chars::twinfeeler;
    use crate::maps::first_character;
    pub fn start_first_rise(w: &mut World) {
        twinfeeler::start_first_rise(first_character(w));
    }
    pub fn start_break_out(w: &mut World) {
        twinfeeler::start_break_out(first_character(w));
    }
    pub fn send_underground(w: &mut World) {
        twinfeeler::send_underground(first_character(w));
    }
    pub fn stop_sounds(w: &mut World, s: &mut Services<'_>) {
        twinfeeler::stop_sounds(w, s, 0);
    }
    pub fn start_still_cloud(w: &mut World, at: Vector) {
        twinfeeler::dirt::start_still_cloud(w, at);
    }
    pub fn wake(w: &mut World) {
        twinfeeler::wake(w);
    }
}

// ---- The screens ------------------------------------------------------------------------------------------------------

/// A screen's corners: top left, top right, bottom left, bottom right; its reel's state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub corners: [[i16; 3]; 4],
    pub split: bool,
    done: bool,
    shot: u8,
    noise: u8,
    time: i32,
    length: i32,
    next_noise: i32,
    pub picture: i32,
    pub u: i16,
    pub v: i16,
    /// The drawing's shake this step: the left edge's, the right edge's and the top's texels.
    shake: [i32; 3],
}

/// What the screens show: nothing; the cutscene's reel; the next reel, of random lengths; random shots for ever.
const OFF: i32 = 0;
const FIRST_REEL: i32 = 1;
const SECOND_REEL: i32 = 2;
const RANDOM_LOOP: i32 = 3;

const BIG_SCREEN: usize = 9;
const BIG_SCREEN_CORNERS: ([i16; 3], [i16; 3]) = ([1847, -728, 3423], [1440, -295, 3016]);
/// The wall's nine screens: top left and bottom right of each.
const WALL_CORNERS: [([i16; 3], [i16; 3]); 9] = [
    ([1009, -565, 3018], [782, -394, 3018]),
    ([754, -565, 3018], [526, -394, 3018]),
    ([498, -565, 3018], [269, -394, 3018]),
    ([1009, -373, 3018], [782, -202, 3018]),
    ([754, -373, 3018], [526, -202, 3018]),
    ([498, -373, 3018], [269, -202, 3018]),
    ([1009, -181, 3018], [782, -10, 3018]),
    ([754, -181, 3018], [526, -10, 3018]),
    ([498, -181, 3018], [269, -10, 3018]),
];

/// How long each screen stays blank before its first reel starts, less 0.5 s (4.12).
const START_DELAYS: [i32; 10] = [2867, 7782, 6553, 6963, 9011, 3686, 7782, 6144, 7372, 1228];

/// A picture the screens show: which of the three picture files it is in and the colour row of it, its top-left texel
/// in the file, size, and how far it shakes across and down.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub file: u8,
    pub row: u8,
    pub u: u8,
    pub v: u8,
    pub width: u8,
    pub height: u8,
    pub shake_u: u8,
    pub shake_v: u8,
}

const fn pic(file: u8, row: u8, u: u8, v: u8, width: u8, height: u8, shake_u: u8, shake_v: u8) -> Picture {
    Picture { file, row, u, v, width, height, shake_u, shake_v }
}

/// The pictures: 0 blank (one texel), 1 noise, 2 and 3 the flickering picture's two frames, 4 the static band, 5 the
/// rolling picture, 6-14 the nine stills, 15 a still that shakes more.
///
/// From the place's table (Version 1's `PICTURES`, maps/map4_s03.rs:612) and where the game reads the three files to
/// (`load_screen_textures`, :659): the first file whole, its colour rows from the first on; the second 128 texels in,
/// its rows the sixth and seventh; the third 128 texel rows down, its rows the eleventh and twelfth. So the table's
/// texel less its file's corner is the texel in the file, and its colour row less the file's first is the row.
pub const PICTURES: [Picture; 16] = [
    pic(0, 1, 8, 212, 1, 1, 0, 0),
    pic(0, 0, 0, 0, 40, 55, 68, 60),
    pic(0, 1, 0, 128, 124, 62, 4, 1),
    pic(0, 1, 0, 192, 124, 62, 2, 0),
    pic(0, 0, 128, 128, 96, 56, 32, 8),
    pic(1, 0, 0, 0, 120, 62, 2, 0),
    pic(1, 1, 0, 128, 125, 62, 3, 0),
    pic(1, 1, 0, 192, 125, 62, 3, 0),
    pic(1, 1, 128, 0, 125, 62, 3, 0),
    pic(1, 1, 128, 64, 125, 62, 3, 0),
    pic(1, 1, 128, 128, 125, 62, 3, 0),
    pic(1, 1, 128, 192, 125, 62, 3, 0),
    pic(2, 0, 0, 0, 125, 62, 3, 0),
    pic(2, 0, 0, 64, 125, 62, 3, 0),
    pic(2, 1, 128, 0, 125, 62, 3, 0),
    pic(2, 0, 128, 64, 122, 62, 6, 0),
];

const NOISE: i32 = 1;
const FLICKER_FIRST: i32 = 2;
const FLICKER_SECOND: i32 = 3;
const STATIC: i32 = 4;
const ROLLING: i32 = 5;
const FIRST_STILL: i32 = 6;
const SHAKING_STILL: i32 = 15;

/// The screens' own random numbers' start.
const RANDOM_A_START: i32 = 0;
const RANDOM_B_START: i32 = 500000;

/// A shot: what it shows, with its argument.
#[derive(Clone, Copy)]
enum Shot {
    Static(i32),
    Noise(i32),
    Flicker(i32),
    Rolling(i32),
    Still(i32),
    Shaking,
}

const SECOND_REEL_SHOTS: [(Shot, i32); 29] = {
    use Shot::*;
    [
        (Rolling(0), 0x1199),
        (Static(4), 0x555),
        (Noise(1), 0x1800),
        (Static(3), 0x555),
        (Still(0), 0x2AA),
        (Static(3), 0x555),
        (Still(1), 0xAAA),
        (Static(4), 0x555),
        (Still(2), 0x1000),
        (Static(3), 0x555),
        (Still(3), 0xAAA),
        (Static(4), 0x555),
        (Still(4), 0x2AA),
        (Still(5), 0xAAA),
        (Static(3), 0x555),
        (Still(6), 0x2AA),
        (Static(4), 0x555),
        (Still(7), 0xD55),
        (Static(3), 0x555),
        (Still(6), 0xAAA),
        (Static(4), 0x555),
        (Still(8), 0x1555),
        (Static(4), 0x444),
        (Static(3), 0x2AA),
        (Noise(2), 0x1800),
        (Shaking, 0x199),
        (Static(4), 0x444),
        (Static(3), 0x2AA),
        (Noise(0), 0x1800),
    ]
};

/// The screens: what they show, the ten screens, the reflection's model and the screens' random numbers, and the frame
/// counter the flicker reads.
#[derive(Clone, Debug)]
pub struct Screens {
    pub mode: i32,
    pub screens: [Screen; 10],
    reflection_model: usize,
    random_a: i32,
    random_b: i32,
    frames: i16,
    pub brightness: u8,
    /// The step the screens were last run and drawn in.
    shown: Option<u32>,
}

impl Default for Screens {
    fn default() -> Screens {
        Screens {
            mode: OFF,
            screens: [Screen::default(); 10],
            reflection_model: 0,
            random_a: RANDOM_A_START,
            random_b: RANDOM_B_START,
            frames: 0,
            brightness: 188,
            shown: None,
        }
    }
}

impl Screens {
    /// The screens' random number: two words mixed; moved on only while time passes.
    fn random(&mut self, dt: i32) -> i32 {
        if dt != 0 {
            self.random_a = (self.random_b.wrapping_mul(0x7169_AC35) >> 3) ^ (0xA547_B39Eu32 as i32);
            self.random_b = ((self.random_a as u32).wrapping_mul(0x892D_719C) >> 3 ^ 0xC65A_4B97) as i32;
        }
        self.random_a & 0x7FFF
    }

    /// Every screen at the start of its reel: the big one in four parts, the wall of nine whole.
    fn reset(&mut self) {
        self.screens[BIG_SCREEN] = screen_at(BIG_SCREEN_CORNERS, true);
        for (i, corners) in WALL_CORNERS.iter().enumerate() {
            self.screens[i] = screen_at(*corners, false);
        }
    }

    fn set_mode(&mut self, mode: i32) {
        self.mode = mode;
        self.reset();
    }

    /// Every screen's first reel is over.
    fn done(&self) -> bool {
        self.screens.iter().all(|s| s.done)
    }

    /// Runs the screens one step, in their order: the brightness and flicker; each screen's reel, then the drawing's shake.
    fn run(&mut self, dt: i32) {
        self.brightness = 188;
        if self.mode != OFF && dt != 0 {
            self.frames = self.frames.wrapping_add(1);
            if self.frames & 0xB == 0 {
                self.brightness = 164;
            }
        }
        for i in 0..10 {
            self.run_screen(i, dt);
            self.shake(i, dt);
        }
    }

    fn run_screen(&mut self, i: usize, dt: i32) {
        if dt == 0 {
            return;
        }
        match self.mode {
            OFF => {
                self.show_blank(i, 0);
            }
            FIRST_REEL => {
                if self.first_reel(i, dt) {
                    self.screens[i].done = true;
                }
            }
            SECOND_REEL => {
                if self.second_reel(i, dt) {
                    self.set_mode(RANDOM_LOOP);
                }
            }
            RANDOM_LOOP => self.random_loop(i, dt),
            _ => {}
        }
    }

    /// The shake of the drawing: its three random draws, in the drawing's order (the left edge, the right edge, the top).
    fn shake(&mut self, i: usize, dt: i32) {
        let picture = PICTURES[self.screens[i].picture as usize];
        self.screens[i].shake = [picture.shake_u, picture.shake_u, picture.shake_v].map(|range| self.random(dt) % (range as i32 + 1));
    }

    fn show(&mut self, i: usize, shot: Shot, length: i32, dt: i32) -> bool {
        match shot {
            Shot::Static(how) => self.show_static(i, how, length),
            Shot::Noise(kind) => self.show_noise(i, kind, length, dt),
            Shot::Flicker(steady) => self.show_flicker(i, steady, length, dt),
            Shot::Rolling(how) => self.show_rolling(i, how, length, dt),
            Shot::Still(n) => self.show_still(i, n, length),
            Shot::Shaking => self.show_shaking(i, length),
        }
    }

    fn first_reel(&mut self, i: usize, dt: i32) -> bool {
        use Shot::*;
        let mut done = false;
        let next = match self.screens[i].shot {
            1 => self.show(i, Static(0), 409, dt),
            2 => self.show(i, Static(1), 409, dt),
            3 => self.show(i, Static(3), 955, dt),
            4 => self.show(i, Static(4), 546, dt),
            5 => self.show(i, Noise(0), 6144, dt),
            6 => self.show(i, Static(2), 682, dt),
            7 => self.show(i, Flicker(1), 8192, dt),
            8 => self.show(i, Static(3), 1365, dt),
            9 => self.show(i, Rolling(0), 9011, dt),
            10 => self.show(i, Static(4), 1365, dt),
            11 => self.show(i, Shaking, 409, dt),
            12 => self.show(i, Static(3), 1365, dt),
            13 => {
                done = self.show_rolling(i, 1, 2048, dt);
                false
            }
            _ => self.show_blank(i, START_DELAYS[i].wrapping_add(2048)),
        };
        self.screens[i].time = self.screens[i].time.wrapping_add(dt);
        if next {
            self.screens[i].shot = self.screens[i].shot.wrapping_add(1);
            self.screens[i].time = 0;
        }
        done
    }

    fn second_reel(&mut self, i: usize, dt: i32) -> bool {
        let (mut next, mut done) = (false, false);
        let n = self.screens[i].shot as usize;
        if n < SECOND_REEL_SHOTS.len() {
            let (shot, shortest) = SECOND_REEL_SHOTS[n];
            let length = (self.random(dt) >> 5) + shortest;
            let ended = self.show(i, shot, length, dt);
            if n == SECOND_REEL_SHOTS.len() - 1 {
                done = ended;
            } else {
                next = ended;
            }
        }
        self.screens[i].time = self.screens[i].time.wrapping_add(dt);
        if next {
            self.screens[i].time = 0;
            self.screens[i].shot = self.screens[i].shot.wrapping_add(1);
        }
        done
    }

    fn random_loop(&mut self, i: usize, dt: i32) {
        use Shot::*;
        const NEXT: bool = false;
        const JUMP: bool = true;
        let (shot, length, then) = match self.screens[i].shot {
            20 => (Noise(-1), 0xD55, JUMP),
            30 => (Noise(-1), 0x1000, JUMP),
            40 => (Noise(-1), 0x12AA, JUMP),
            50 => (Noise(-1), 0x1555, JUMP),
            60 | 70 => (Flicker(0), 0x1AAA, JUMP),
            80 => (Static(4), 0x3BB, NEXT),
            81 => (Still(0), 0x2AA, JUMP),
            90 => (Static(3), 0x444, NEXT),
            91 => (Still(1), 0xAAA, JUMP),
            100 => (Static(4), 0x444, NEXT),
            101 => (Still(2), 0x1000, JUMP),
            110 => (Static(3), 0x444, NEXT),
            111 => (Still(3), 0xAAA, JUMP),
            120 => (Static(4), 0x444, NEXT),
            121 => (Still(4), 0x2AA, NEXT),
            122 => (Still(5), 0xAAA, JUMP),
            130 => (Static(3), 0x555, NEXT),
            131 => (Still(6), 0x2AA, JUMP),
            140 | 160 => (Static(4), 0x555, NEXT),
            141 => (Still(7), 0xD55, JUMP),
            150 => (Static(3), 0x555, NEXT),
            151 => (Still(6), 0xAAA, JUMP),
            161 => (Still(8), 0x1000, JUMP),
            _ => (Noise(-1), 0xAAA, JUMP),
        };
        let ended = self.show(i, shot, length, dt);
        self.screens[i].time = self.screens[i].time.wrapping_add(dt);
        if ended && then == NEXT {
            self.screens[i].shot = self.screens[i].shot.wrapping_add(1);
            self.screens[i].time = 0;
        }
        if ended && then == JUMP {
            self.screens[i].shot = ((self.random(dt) % 17) * 10) as u8;
            self.screens[i].time = 0;
        }
    }

    fn start_shot(&mut self, i: usize, length: i32) {
        if self.screens[i].time == 0 {
            self.screens[i].length = length;
        }
    }

    fn shot_over(&self, i: usize) -> bool {
        self.screens[i].time >= self.screens[i].length
    }

    fn show_blank(&mut self, i: usize, length: i32) -> bool {
        self.start_shot(i, length);
        let s = &mut self.screens[i];
        s.picture = 0;
        s.u = 0;
        s.v = 0;
        self.shot_over(i)
    }

    fn show_still(&mut self, i: usize, n: i32, length: i32) -> bool {
        self.start_shot(i, length);
        let s = &mut self.screens[i];
        s.picture = n + FIRST_STILL;
        s.v = 0;
        s.u = 0;
        self.shot_over(i)
    }

    fn show_static(&mut self, i: usize, how: i32, length: i32) -> bool {
        self.start_shot(i, length);
        let time = self.screens[i].time;
        let s = &mut self.screens[i];
        s.picture = STATIC;
        s.u = 0;
        let part = || ((length.min(time)) << 12) / length;
        let v = match how {
            1 => 64,
            2 => 32,
            4 => ((part() as u32) >> 6) as i32,
            3 => 64 - ((part() << 6) >> 12),
            _ => 0,
        };
        s.v = v as i16;
        self.shot_over(i)
    }

    fn show_flicker(&mut self, i: usize, steady: i32, length: i32, dt: i32) -> bool {
        let blips = steady != 0 || (self.random(dt) & 0xFFF) < 0x199;
        self.start_shot(i, length);
        self.screens[i].v = 0;
        self.screens[i].u = 0;
        let slide_end = (length - 0x555).clamp(0, 0x111);
        let first_end = ((length.wrapping_mul(0x4CC) >> 12).min(0x5DD)) + slide_end;
        let (blip_start, blip_end) = (first_end + 0x3BB, first_end + 0x45E);
        let time = self.screens[i].time;
        if slide_end >= time {
            self.screens[i].picture = FLICKER_FIRST;
            let part = (time.min(slide_end) << 12) / slide_end;
            self.screens[i].v = ((part.wrapping_mul(25) >> 12) - 32) as i16;
        } else if time < first_end {
            self.screens[i].picture = FLICKER_FIRST;
        } else if time < blip_start || !blips || time >= blip_end {
            self.screens[i].picture = FLICKER_SECOND;
        } else {
            self.screens[i].picture = FLICKER_FIRST;
        }
        time >= length
    }

    fn show_rolling(&mut self, i: usize, how: i32, length: i32, dt: i32) -> bool {
        self.start_shot(i, length);
        self.screens[i].u = 0;
        self.screens[i].picture = ROLLING;
        if how == 1 {
            self.screens[i].u = (self.random(dt) % 6) as i16;
            self.screens[i].v = 32;
        } else {
            let v = ((((self.screens[i].time % 2730) << 12) / 2730) >> 6) as i16;
            self.screens[i].v = if v > 24 && v < 29 { 32 } else { v };
        }
        self.shot_over(i)
    }

    fn show_shaking(&mut self, i: usize, length: i32) -> bool {
        self.start_shot(i, length);
        let s = &mut self.screens[i];
        s.picture = SHAKING_STILL;
        s.v = 0;
        s.u = 0;
        self.shot_over(i)
    }

    fn show_noise(&mut self, i: usize, kind: i32, length: i32, dt: i32) -> bool {
        self.start_shot(i, length);
        let kind = if kind == -1 { self.pick_noise(i, dt) } else { kind };
        match kind {
            1 => {
                self.screens[i].picture = NOISE;
                self.screens[i].u = 50;
                self.screens[i].v = 24;
            }
            2 => {
                self.screens[i].picture = NOISE;
                self.screens[i].u = 128;
                self.screens[i].v = 0;
            }
            3 => {
                self.screens[i].u = 0;
                self.screens[i].picture = STATIC;
                let part = ((self.screens[i].time % q12(1.5)) << 12) / q12(1.5);
                self.screens[i].v = ((part.wrapping_mul(80).wrapping_neg() >> 12) - 108) as i16;
            }
            4 => {
                self.screens[i].picture = NOISE;
                self.screens[i].u = 0;
                self.screens[i].v = (self.random(dt) % 320) as i16;
            }
            _ => {
                self.screens[i].picture = NOISE;
                self.screens[i].u = 0;
                self.screens[i].v = 0;
            }
        }
        self.shot_over(i)
    }

    fn pick_noise(&mut self, i: usize, dt: i32) -> i32 {
        let mut pick = false;
        if self.screens[i].time == 0 {
            pick = true;
            self.screens[i].next_noise = self.noise_time(dt);
        } else if self.screens[i].time >= self.screens[i].next_noise {
            pick = true;
            let more = self.noise_time(dt);
            self.screens[i].next_noise = self.screens[i].next_noise.wrapping_add(more);
        }
        if pick {
            let r = self.random(dt) & 0xFFF;
            self.screens[i].noise = if r < q12(0.3) {
                0
            } else if r < q12(0.5) {
                1
            } else if r < q12(0.77) {
                2
            } else if r < q12(0.83) {
                3
            } else {
                4
            };
        }
        self.screens[i].noise as i32
    }

    fn noise_time(&mut self, dt: i32) -> i32 {
        let r = self.random(dt) & 0xFFF;
        maths::mul_fixed(q12(0.5), r) + q12(1.0)
    }
}

/// A screen at the start of its reel, its corners from the top left and bottom right ones.
fn screen_at(corners: ([i16; 3], [i16; 3]), split: bool) -> Screen {
    let (top_left, bottom_right) = corners;
    Screen {
        corners: [
            top_left,
            [bottom_right[0], top_left[1], bottom_right[2]],
            [top_left[0], bottom_right[1], top_left[2]],
            bottom_right,
        ],
        split,
        ..Screen::default()
    }
}

// ---- The place's state ------------------------------------------------------------------------------------------------

/// The place's own values from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// How long the dirt has spurted (4.12 seconds).
    dirt_time: u16,
    /// The fence's fall: its time, how fast it tips and falls, its height and tilt.
    fence_time: i32,
    fence_tipping: i16,
    fence_falling: u16,
    fence_y: i32,
    fence_x_tilt: i16,
    /// The room of screens entered, its hum started; the fence's room's lighting switched.
    screens_entered: bool,
    hum_started: bool,
    fence_room_lit: bool,
    pub screens: Screens,
    fence_model: usize,
    rifle_model: usize,
    save_point_model: usize,
    wall_whole_model: usize,
    wall_broken_model: usize,
    common_models: [usize; 6],
}

pub const NAME: &str = "map4_s03";

pub const PLACE: Place = Place {
    name: NAME,
    start_state: Some(start_map_state),
    init_world_objects: Some(init_world_objects as Hook),
    update_world_objects: Some(update_world_objects as Hook),
    after_camera: Some(update_rooms as Hook),
    hand_over: Some(hand_over),
    spawn: Some(wake_twinfeeler as Hook),
    event: Some(event),
    characters: CHARACTERS,
    ..NONE
};

const CHARACTERS: &[(i32, chars::Update)] = &[(20, chars::Update::Twinfeeler)];

fn start_map_state() -> MapState {
    MapState::Map4S03(Box::default())
}

fn st(w: &mut World) -> &mut State {
    if !matches!(w.maps, MapState::Map4S03(_)) {
        w.maps = MapState::Map4S03(Box::default());
    }
    match &mut w.maps {
        MapState::Map4S03(state) => state,
        _ => unreachable!(),
    }
}

fn fade(w: &mut World, command: u32, out: bool, kind: i32, speed: i32) {
    events::screen_fade(w, command, out, kind, speed, false);
}

fn place_harry(w: &mut World, x: i32, z: i32, heading: i16) {
    w.harry.position[0] = x;
    w.harry.position[2] = z;
    w.harry.rotation[1] = heading;
}

fn cut_to(w: &mut World, eye: Vector, target: Vector) {
    events::move_camera(w, None, eye[0], eye[1], eye[2], 0, 0, 0, 0, true);
    events::look_camera(w, None, target[0], target[1], target[2], 0, 0, 0, 0, true);
}

// ---- The event functions ----------------------------------------------------------------------------------------------

/// The place's event function `index` (its place in the file's list).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    match index {
        0 => doors::jammed(w, s),
        1 => doors::locked(w, s),
        2 => pickups::take_pickup(w, s, &PICKUPS),
        3 => take_hunting_rifle(w, s),
        4 => twinfeeler_rises(w, s),
        5 => twinfeeler_breaks_out(w, s),
        6 => screens_light_up(w, s),
        7 => cheryl_on_screens(w, s),
        8 => twinfeeler_back_underground(w, s),
        _ => {}
    }
}

/// The pick-ups by the save point (by map point): the first aid kit, the two boxes of rifle shells.
const PICKUPS: [Pickup; 3] = [
    Pickup { point: 27, kind: CommonPickup::FirstAidKit, flag: FIRST_AID_KIT_TAKEN },
    Pickup { point: 28, kind: CommonPickup::RifleShells, flag: RIFLE_SHELLS_1_TAKEN },
    Pickup { point: 29, kind: CommonPickup::RifleShells, flag: RIFLE_SHELLS_2_TAKEN },
];

/// The hunting rifle (with 6 shells): while any enemy is in the place's character list (dead or alive), time stands still.
pub fn take_hunting_rifle(w: &mut World, s: &mut Services<'_>) {
    if w.chars.list.iter().any(|c| (1..=LAST_ENEMY).contains(&c.kind)) {
        w.clock.delta_time = 0;
    }
    events::take_item(w, s, HUNTING_RIFLE, 6, HUNTING_RIFLE_TAKEN, 17);
}

// ---- The Twinfeeler ---------------------------------------------------------------------------------------------------

/// After the fall: Harry lies in the pit, dirt spurts for 1.8 s, the Twinfeeler rises; Harry gets up, steps back; the fight.
/// See Version 2's `twinfeeler_rises`.
pub fn twinfeeler_rises(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 0 && step(w) < 11 && script::skip_pressed(w) {
        script::set_step(w, 12);
    }
    // The camera.
    match step(w) {
        0 => {
            events::move_camera(w, None, q12(120.5), q12(-9.5), q12(137.0), 0, 0, 0, 0, true);
            let [x, y, z] = w.harry.position;
            events::look_camera(w, None, x, y, z, 0, 0, 0, 0, true);
            st(w).dirt_time = 0;
        }
        1 | 2 => {
            let auto = w.camera.auto_params().0;
            let (max_xz, max_y) = (auto.max_speed_xz >> 3, auto.max_speed_y >> 1);
            events::move_camera(w, None, q12(120.5), q12(-5.5), q12(138.0), 0, 0, max_xz, max_y, false);
            let dt = w.clock.delta_time;
            st(w).dirt_time = st(w).dirt_time.wrapping_add(dt as u16);
            let dirt = st(w).dirt_time as i32;
            if dirt < q12(1.8) {
                let spurts = w.random.next_15_bits() % ((q12(2.5) - dirt) / q12(0.5) + 1);
                for _ in 0..spurts {
                    let x = w.random.next_15_bits() % 20480 + q12(118.0);
                    let z = w.random.next_15_bits() % 12288 + q12(140.0);
                    boss::start_still_cloud(w, [x, 0, z]);
                }
            }
        }
        3 => cut_to(w, [q12(119.48), q12(-0.5), q12(143.35)], [q12(118.16), q12(-0.86), q12(139.59)]),
        9 | 10 => cut_to(w, [q12(119.87), q12(-3.4), q12(138.71)], [q12(119.13), q12(-1.49), q12(142.15)]),
        _ => {}
    }
    let at_step = step(w);
    match at_step {
        0 => {
            harry::freeze(w, s);
            w.environment.flare_off = false;
            w.environment.attachment = Attachment::on_chest();
            w.environment.attachment.strength = q12(1.0) as i16;
            w.environment.flashlight_on(&mut w.save.item_toggles);
            environment::set_presets(w, 6, 3);
            let state = if flag(w, FELL_ON_BACK) { 129 } else { 128 };
            animate(w, Walker::Harry, state);
            let [x, _, z] = w.harry.position;
            let height = chars::with_space(w, |physics, space, _| physics.ground_at(space, x, z).height);
            w.events.borders.step = BORDERS_SHOWN;
            crate::fade::fade_in_default_speed(w);
            w.harry.position[1] = height;
            requests::play_at(w, s, LANDING, LANDING_PLACE, 128, 0);
            input::land_jolt(w);
            next_step(w);
        }
        1 => {
            fade(w, FADE_AUTO, false, 0, 0);
            events::animate(w, AnimCommand::Lock, Walker::Harry, 0, false);
        }
        2 => events::wait(w, q12(4.5), false),
        3 | 4 => {
            if at_step == 3 {
                boss::start_first_rise(w);
                set_flag(w, TWINFEELER_RISING);
                next_step(w);
            }
            events::wait(w, q12(0.7), false);
        }
        5 | 6 => {
            if at_step == 5 {
                events::animate(w, AnimCommand::Unlock, Walker::Harry, 0, false);
                next_step(w);
            }
            events::animate(w, AnimCommand::AwaitEnd, Walker::Harry, 0, false);
        }
        7 | 8 => {
            if at_step == 7 {
                animate(w, Walker::Harry, 123);
                next_step(w);
            }
            events::wait(w, q12(2.4), false);
        }
        9 | 10 => {
            if at_step == 9 {
                harry::unfreeze(w, s, 1);
                harry::freeze(w, s);
                animate(w, Walker::Harry, 52);
                w.harry.position[0] = w.harry.position[0].wrapping_add(q12(0.5));
                w.harry.rotation[1] = w.harry.rotation[1].wrapping_add(deg(45.0));
                next_step(w);
            }
            events::wait(w, q12(3.5), false);
        }
        11 => {
            script::back_to_auto(w, false);
            crate::end_play_steps(w);
        }
        12 => {
            fade(w, FADE_AUTO, true, 0, 0);
            if step(w) != 12 {
                cut_to(w, [q12(119.87), q12(-3.4), q12(138.71)], [q12(119.13), q12(-1.49), q12(142.15)]);
                boss::stop_sounds(w, s);
                boss::send_underground(w);
            }
        }
        _ => {
            if at_step == 13 {
                place_harry(w, q12(120.0), q12(141.5), deg(-45.0));
                set_flag(w, TWINFEELER_RISING);
                harry::unfreeze(w, s, 1);
                crate::set_play_state(w, crate::PlayState::Gameplay);
                script::back_to_auto(w, true);
                fade(w, FADE_START, false, 0, 0);
                next_step(w);
            }
            back_to_play(w, s, 0);
            fade(w, FADE_START, false, 2, 0);
            boss::send_underground(w);
            set_flag(w, FIGHT_STARTED);
            crate::saves::autosave(w);
        }
    }
}

/// The Twinfeeler beaten: a fade, it bursts through the wall, gone; Harry steps up to the hole. Version 2's `twinfeeler_breaks_out`.
pub fn twinfeeler_breaks_out(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 0 && step(w) < 9 && script::skip_pressed(w) {
        script::set_step(w, 9);
    }
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                harry::freeze(w, s);
                fade(w, FADE_START, true, 2, 0);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => fade(w, FADE_WAIT, true, 2, 0),
        3 => {
            place_harry(w, q12(124.4), q12(140.9), deg(90.0));
            cut_to(w, [q12(122.1), q12(-4.34), q12(141.87)], [q12(125.65), q12(-2.74), q12(140.95)]);
            events::wait(w, q12(2.5), false);
        }
        4 | 5 => {
            if at_step == 4 {
                boss::start_break_out(w);
                next_step(w);
            }
            events::wait(w, q12(2.0), false);
        }
        6 | 7 => {
            if at_step == 6 {
                chars::despawn(w, 0);
                set_flag(w, TWINFEELER_GONE);
                cut_to(w, [q12(128.82), q12(-0.26), q12(139.1)], [q12(125.24), q12(-0.8), q12(140.79)]);
                requests::play_at(w, s, WALL_BREAKS, WALL_SOUND_PLACE, 128, 0);
                next_step(w);
            }
            events::wait(w, q12(2.0), false);
        }
        8 => {
            w.harry.position[0] = q12(126.86);
            w.harry.position[2] = q12(140.36);
            cut_to(w, [q12(122.55), q12(-2.1), q12(138.5)], [q12(126.39), q12(-1.73), q12(139.56)]);
            events::wait(w, q12(3.5), false);
            if step(w) != 8 {
                crate::end_play_steps(w);
            }
        }
        9 => fade(w, FADE_AUTO, true, 0, 0),
        10 => {
            place_harry(w, q12(126.86), q12(140.36), deg(90.0));
            chars::despawn(w, 0);
            set_flag(w, TWINFEELER_GONE);
            script::back_to_auto(w, true);
            fade(w, FADE_START, false, 0, 0);
            next_step(w);
        }
        _ => {
            back_to_play(w, s, 0);
            script::back_to_auto(w, false);
            fade(w, FADE_START, false, 2, 0);
            crate::saves::autosave(w);
        }
    }
}

/// Harry back in the pit during the fight: the Twinfeeler goes underground again.
pub fn twinfeeler_back_underground(w: &mut World, s: &mut Services<'_>) {
    match step(w) {
        0 => {
            harry::freeze(w, s);
            crate::fade::fade_in_default_speed(w);
            next_step(w);
        }
        1 => {
            boss::send_underground(w);
            next_step(w);
        }
        _ => {
            clear_flag(w, BACK_UNDERGROUND);
            back_to_play(w, s, 0);
            fade(w, FADE_START, false, 0, 0);
        }
    }
}

/// In the pit before the fight's end, once: the Twinfeeler's update becomes its own.
pub fn wake_twinfeeler(w: &mut World, _s: &mut Services<'_>) {
    if flag(w, IN_THE_PIT) && !flag(w, TWINFEELER_AWAKE) {
        boss::wake(w);
        set_flag(w, TWINFEELER_AWAKE);
    }
}

// ---- The screens' events ----------------------------------------------------------------------------------------------

/// Stepping into the room of screens: the screens come on, the camera looks at them while the picture trails (2.2 s); Harry
/// put before them, the camera moving in for 6.5 s until every reel is over; a fade (then the movie).
pub fn screens_light_up(w: &mut World, s: &mut Services<'_>) {
    if step(w) > 0 && step(w) < 5 && script::skip_pressed(w) {
        script::set_step(w, 5);
    }
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                harry::freeze(w, s);
                for timer in 0..6 {
                    events::reset_tween(w, timer);
                }
                fade(w, FADE_START, true, 2, 0);
                set_flag(w, SCREENS_ON);
                st(w).screens.set_mode(FIRST_REEL);
                w.environment.flashlight_on(&mut w.save.item_toggles);
                next_step(w);
            }
            events::wait_until_harry_stops(w);
        }
        2 => {
            events::wait(w, q12(2.2), false);
            // The picture trails (Version 1's map4_s03 draw_trail, maps/map4_s03.rs:1328): the game's one trail.
            crate::effects::draw_trail(w, 0);
            events::look_camera(w, None, q12(162.5), q12(-1.15), q12(50.5), q12(0.375), q12(0.475), q12(0.0374), q12(0.0875), false);
        }
        3 => {
            place_harry(w, q12(162.77), q12(55.43), deg(180.0));
            w.harry.anim.visible = false;
            w.environment.flare_off = true;
            cut_to(w, [q12(163.78), q12(-2.31), q12(58.91)], [q12(162.5), q12(-1.15), q12(50.5)]);
            next_step(w);
        }
        4 => {
            if st(w).screens.done() {
                next_step(w);
            }
            let x = events::tween_linear(w, q12(-1.28), q12(6.5), 0) + q12(163.78);
            let y = events::tween_linear(w, q12(1.16), q12(6.5), 1) - q12(2.31);
            let z = events::tween_linear(w, q12(-4.41), q12(6.5), 2) + q12(58.91);
            events::move_camera(w, None, x, y, z, 0, 0, 0, 0, false);
            if step(w) != 4 {
                crate::end_play_steps(w);
            }
        }
        5 => fade(w, FADE_AUTO, true, 0, 0),
        _ => {
            crate::set_play_state(w, crate::PlayState::Gameplay);
            set_flag(w, SCREENS_SEEN);
            place_harry(w, q12(162.77), q12(55.43), deg(180.0));
        }
    }
}

/// After the movie: the screens on their second reel, "Cheryl!" in her voice, then back to play.
pub fn cheryl_on_screens(w: &mut World, s: &mut Services<'_>) {
    if step(w) >= 2 && step(w) < 4 && script::skip_pressed(w) {
        crate::end_play_steps(w);
    }
    let at_step = step(w);
    match at_step {
        0 | 1 => {
            if at_step == 0 {
                cut_to(w, [q12(159.59), q12(-1.25), q12(59.49)], [q12(161.69), q12(-1.53), q12(56.1)]);
                st(w).screens.set_mode(SECOND_REEL);
                w.track.voice_line = 0;
                w.harry.anim.visible = true;
                w.environment.flare_off = false;
                next_step(w);
            }
            fade(w, FADE_AUTO, false, 0, 0);
        }
        2 => script::say_spoken(w, s, 16, &CHERYL_VOICES),
        3 => events::wait(w, q12(0.5), false),
        _ => {
            set_flag(w, CHERYL_HEARD);
            fade(w, FADE_START, false, 2, 0);
            script::back_to_auto(w, false);
            back_to_play(w, s, 0);
        }
    }
}

// ---- World objects and rooms ------------------------------------------------------------------------------------------

const FENCE_AT: [i32; 3] = [0x8_2800, 0, -0x5_D000];
const RIFLE_AT: (Vector, [i16; 3]) = ([0x7_53F1, -2805, 0x9_1E56], [-409, 2764, 685]);
const WALL_AT: (Vector, [i16; 3]) = ([q12(132.0), q12(-0.75), q12(140.0)], [0x400, 0x400, 0]);
const SAVE_POINT_AT: (Vector, [i16; 3]) = ([0xD_9266, -5120, -0x1_6E66], [0, -1968, 0]);
const REFLECTION_AT: Vector = [671744, 0, 212992];
const COMMON_MODELS: [&str; 6] = ["AIDKIT_N", "DRINK_NE", "AMPULE_N", "BULLET_N", "SHELL_NE", "SHOT_NEA"];
/// The pick-ups by the save point: taken flag, which common model, place and turn.
const COMMON_POSES: [(i32, usize, Vector, [i16; 3]); 3] = [
    (FIRST_AID_KIT_TAKEN, 0, [891904, -2048, -70860], [0, 1160, 0]),
    (RIFLE_SHELLS_1_TAKEN, 4, [901324, -2048, -86016], [0, 841, 0]),
    (RIFLE_SHELLS_2_TAKEN, 4, [900505, -2048, -85811], [0, 250, 0]),
];

/// The map's objects: the fence, the rifle, the wall, the save point, the pick-ups' models; before the fight the screens set
/// up; back during the fight the Twinfeeler sent underground.
pub fn init_world_objects(w: &mut World, _s: &mut Services<'_>) {
    let fence_model = map::set_model_name(w, "FENCE_HI");
    let rifle_model = map::set_model_name(w, "MAL5_21_");
    let wall_whole_model = map::set_model_name(w, "MAL6_27_");
    let wall_broken_model = map::set_model_name(w, "MAL6_28_");
    let save_point_model = map::set_model_name(w, "PAD_NEAR");
    let common_models = COMMON_MODELS.map(|name| map::set_model_name(w, name));
    let reflection_model = map::set_model_name(w, "REF_NEAR");
    let fight_started = flag(w, FIGHT_STARTED);
    let gone = flag(w, TWINFEELER_GONE);
    {
        let state = st(w);
        state.fence_room_lit = false;
        state.screens_entered = false;
        state.hum_started = false;
        state.fence_time = 0;
        state.fence_tipping = 0;
        state.fence_falling = 0;
        state.fence_y = FENCE_AT[1];
        state.fence_x_tilt = 0;
        state.fence_model = fence_model;
        state.rifle_model = rifle_model;
        state.wall_whole_model = wall_whole_model;
        state.wall_broken_model = wall_broken_model;
        state.save_point_model = save_point_model;
        state.common_models = common_models;
        state.screens.mode = OFF;
        state.screens.reset();
        state.screens.reflection_model = reflection_model;
    }
    if fight_started && !gone {
        set_flag(w, BACK_UNDERGROUND);
        clear_flag(w, TWINFEELER_AWAKE);
    }
    if fight_started {
        boss::wake(w);
    }
}

/// The fence giving way: its sound and a push down at once; then it tips forward and falls; after a second the fall is over.
fn fence_falls(w: &mut World, s: &mut Services<'_>) {
    if st(w).fence_time == 0 {
        requests::play_at(w, s, FENCE_SOUND, FENCE_SOUND_PLACE, 128, 0);
        w.harry.fall_speed = w.harry.fall_speed.wrapping_add(q12(1.0));
        st(w).fence_falling = st(w).fence_falling.wrapping_add(q12(1.0) as u16);
    }
    w.map.physics.clear_flag_bits(crate::physics::FLAG_OBJECTS as i32);
    let dt = w.clock.delta_time;
    let gravity = w.clock.gravity;
    st(w).fence_time = st(w).fence_time.wrapping_add(dt);
    let tilt = st(w).fence_x_tilt;
    let pull = maths::atan2(4096, gravity.wrapping_mul(maths::cos(&w.data, tilt as i32)) >> 12);
    let time = st(w).fence_time;
    let slowing = (q12(1.0) - time.wrapping_mul(2)).max(0);
    {
        let state = st(w);
        state.fence_tipping = maths::mul_fixed(slowing, state.fence_tipping as i32 + pull) as i16;
        state.fence_x_tilt = state.fence_x_tilt.wrapping_add(maths::mul_fixed(dt, state.fence_tipping as i32) as i16);
        let falling = (state.fence_falling as i32 + gravity + (gravity >> 4)).min(q12(15.0));
        state.fence_falling = falling as u16;
        state.fence_y = state.fence_y.wrapping_add(maths::mul_fixed(dt, state.fence_falling as i32));
        if state.fence_x_tilt > deg(90.0) {
            state.fence_x_tilt = deg(90.0);
        }
    }
    if st(w).fence_time > q12(1.0) {
        if w.harry.fell_backward {
            set_flag(w, FELL_ON_BACK);
        }
        set_flag(w, FENCE_FALL_OVER);
    }
}

/// Draws the objects near Harry: the save point and the pick-ups by it; the fence; the rifle until taken, the wall.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    let [x, _, z] = w.harry.position;
    // Each thing drawn from its chunks, and from the chunks beside them too while the ground under it is drawn
    // (decision FARTHER); the fence's fall, the collision and the rest keep Harry's own chunk.
    let by_save_point = |x, z| harry_in_chunk(x, 6) && objects::in_chunk(z, 1, -1, 0, 0);
    let by_fence = |x, z| (harry_in_chunk(x, 4) || harry_in_chunk(x, 5)) && harry_in_chunk(z, -3);
    let in_pit = |x, z| (harry_in_chunk(x, 3) || harry_in_chunk(x, 4)) && harry_in_chunk(z, 4);
    if objects::drawn_from(w, SAVE_POINT_AT.0, by_save_point) {
        let m = st(w).save_point_model;
        map::add_object(w, m, SAVE_POINT_AT.0, SAVE_POINT_AT.1);
    }
    if by_fence(x, z) {
        if flag(w, FENCE_GIVES_WAY) {
            fence_falls(w, s);
        } else {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
        }
    }
    let (m, y, tilt) = {
        let state = st(w);
        (state.fence_model, state.fence_y, state.fence_x_tilt)
    };
    if objects::drawn_from(w, [FENCE_AT[0], y, FENCE_AT[2]], by_fence) {
        map::add_object(w, m, [FENCE_AT[0], y, FENCE_AT[2]], [tilt, 0, 0]);
    }
    if !flag(w, HUNTING_RIFLE_TAKEN) && objects::drawn_from(w, RIFLE_AT.0, in_pit) {
        let m = st(w).rifle_model;
        map::add_object(w, m, RIFLE_AT.0, RIFLE_AT.1);
    }
    if in_pit(x, z) {
        if !flag(w, TWINFEELER_GONE) {
            w.map.physics.set_flag_bits(crate::physics::FLAG_OBJECTS);
        } else {
            w.map.physics.clear_flag_bits(crate::physics::FLAG_OBJECTS as i32);
        }
    }
    if objects::drawn_from(w, WALL_AT.0, in_pit) {
        let m = if !flag(w, TWINFEELER_GONE) { st(w).wall_whole_model } else { st(w).wall_broken_model };
        map::add_object(w, m, WALL_AT.0, WALL_AT.1);
    }
    for (row, (taken, model, at, turn)) in COMMON_POSES.into_iter().enumerate() {
        if objects::drawn_from(w, at, by_save_point) && !flag(w, taken) {
            let m = st(w).common_models[model];
            map::add_one_of(w, m, row, at, turn);
        }
    }
}

/// Each frame after the camera: in the room of screens, the screens, and once on their two hums; leaving it, the hums stop.
/// By the fence, the lighting switches whenever the camera cuts with Harry past x 125.8 m (or back).
pub fn update_rooms(w: &mut World, s: &mut Services<'_>) {
    let [x, _, z] = w.harry.position;
    let screens_x = harry_in_chunk(x, 4) || harry_in_chunk(x, 5);
    if screens_x && harry_in_chunk(z, 2) {
        let dt = w.clock.delta_time;
        let on = st(w).screens.mode != OFF;
        if on {
            let m = st(w).screens.reflection_model;
            map::add_object(w, m, REFLECTION_AT, [0, 0, 0]);
        }
        st(w).screens.run(dt);
        st(w).screens.shown = Some(w.clock.ticks);
        if !st(w).screens_entered {
            st(w).screens_entered = true;
            if flag(w, CHERYL_HEARD) {
                st(w).screens.set_mode(RANDOM_LOOP);
            }
        }
        if flag(w, SCREENS_ON) {
            if !st(w).hum_started {
                requests::request(w, s, HUM_1);
                requests::request(w, s, HUM_2);
                st(w).hum_started = true;
            }
            requests::update_with_falloff(w, s, HUM_1, HUM_1_PLACE, 128, q12(48.0), 0);
            requests::update_with_falloff(w, s, HUM_2, HUM_2_PLACE, 128, q12(48.0), 0);
        }
    } else {
        st(w).screens_entered = false;
        if st(w).hum_started {
            requests::stop(w, s, HUM_1);
            requests::stop(w, s, HUM_2);
        }
        st(w).hum_started = false;
    }
    if screens_x && harry_in_chunk(z, -3) && w.camera.moved_smoothly() == 0 {
        let past = x > q12(125.8);
        let lit = st(w).fence_room_lit;
        if past || lit {
            if lit {
                environment::set_presets(w, 6, 3);
            } else {
                environment::set_presets(w, 6, 20);
            }
            st(w).fence_room_lit = !lit;
        }
    }
}

// ---- The hand-over ----------------------------------------------------------------------------------------------------

/// The point the screens' corners are measured from (256ths of a metre).
const SCREENS_ORIGIN: [i32; 3] = [160 * 256, 0, 40 * 256];

/// A corner of a screen's quad: its place in the world (256ths) and its texel in the picture's file.
type Corner = ([i32; 3], [i32; 2]);

/// A screen's four texel places in its picture's file, in its corners' order: the picture at the screen's offset, the
/// left edge, the right edge and the top each shaken.
fn texels(screen: &Screen) -> [[i32; 2]; 4] {
    let picture = PICTURES[screen.picture as usize];
    let base_u = screen.u as i32 + picture.u as i32;
    let left = base_u + screen.shake[0];
    let right = base_u + screen.shake[1] + picture.width as i32 - 1;
    let top = screen.v as i32 + picture.v as i32 + screen.shake[2];
    let bottom = top + picture.height as i32 - 1;
    [[left, top], [right, top], [left, bottom], [right, bottom]]
}

/// Halfway between two corners: their places and their texels.
fn between(a: Corner, b: Corner) -> Corner {
    (std::array::from_fn(|k| (a.0[k] + b.0[k]) >> 1), std::array::from_fn(|k| (a.1[k] + b.1[k]) >> 1))
}

/// The screens handed over, on the step that ran them: each one's picture on its corners, drawn over what is behind it
/// in the screens' grey, solid (Version 1's maps/map4_s03.rs `add_screen_quad`: a plain textured quad, never made
/// see-through, whatever its function's comment says); the big screen as its four quads, their inner corners halfway between the outer ones
/// (Version 1 halves them where they land on the picture; here in the world, the same four quads). A texel's place is
/// kept in 8 bits last, as the game keeps it.
fn hand_over(w: &World, frame: &mut scene::Frame) {
    let MapState::Map4S03(state) = &w.maps else { return };
    let screens = &state.screens;
    if screens.shown != Some(w.clock.ticks) {
        return;
    }
    let colour = [screens.brightness; 3];
    for (i, screen) in screens.screens.iter().enumerate() {
        let picture = PICTURES[screen.picture as usize];
        let places = texels(screen);
        let corner = |n: usize| -> Corner { (std::array::from_fn(|k| SCREENS_ORIGIN[k] + screen.corners[n][k] as i32), places[n]) };
        let mut quad = |n: usize, corners: [Corner; 4]| {
            let shape = Shape::Decal { corners: corners.map(|c| scene::place_from_256ths(c.0)), places: corners.map(|c| c.1.map(|t| (t & 0xFF) as f32)) };
            let mut it = item(Id::of(ids::SCREENS, (i * 4 + n) as u64), shape, SCREENS[picture.file as usize], colour, Blend::Opaque);
            it.layer = picture.row as u32;
            // The screens' light (HDR's kind of light).
            it.light = Some("tv-screens");
            frame.hand_item(it);
        };
        let (top_left, top_right, bottom_left, bottom_right) = (corner(0), corner(1), corner(2), corner(3));
        if !screen.split {
            quad(0, [top_left, top_right, bottom_left, bottom_right]);
            continue;
        }
        let mut grid = [[top_left; 3]; 3];
        grid[0][2] = top_right;
        grid[2][0] = bottom_left;
        grid[2][2] = bottom_right;
        grid[0][1] = between(grid[0][0], grid[0][2]);
        grid[1][0] = between(grid[0][0], grid[2][0]);
        grid[1][2] = between(grid[0][2], grid[2][2]);
        grid[2][1] = between(grid[2][0], grid[2][2]);
        grid[1][1] = between(grid[1][0], grid[1][2]);
        for j in 0..2 {
            for k in 0..2 {
                quad(j * 2 + k, [grid[j][k], grid[j][k + 1], grid[j + 1][k], grid[j + 1][k + 1]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::chars::testing::with_services;
    use crate::events::testing::{map0_s00, world};
    use crate::records::maps::Map;

    fn pit_world() -> World {
        let mut w = world(Map { name: NAME.into(), ..map0_s00() });
        w.map.name = NAME.into();
        crate::maps::start_state(&mut w);
        w
    }

    /// The screens' random numbers: seeded the game's way, moved on only while time passes.
    #[test]
    fn the_screens_random() {
        let mut screens = Screens::default();
        let first = screens.random(136);
        assert_eq!(first, screens.random_a & 0x7FFF);
        let held = screens.random(0);
        assert_eq!(first, held);
        let next = screens.random(136);
        assert_ne!(first, next);
    }

    /// A screen's reel starts blank for its delay plus 0.5 s, with its corners worked from the top left and bottom right.
    #[test]
    fn a_screens_reel() {
        let mut screens = Screens::default();
        screens.reset();
        assert_eq!(screens.screens[0].corners[1], [782, -565, 3018]);
        assert_eq!(screens.screens[0].corners[2], [1009, -394, 3018]);
        assert!(screens.screens[BIG_SCREEN].split);
        screens.set_mode(FIRST_REEL);
        screens.screens[0].time = 0;
        assert!(!screens.show_blank(0, START_DELAYS[0] + 2048));
        assert_eq!(screens.screens[0].picture, 0);
    }

    /// The screens handed over on the step that ran them: the wall's nine a quad each, the big screen four; each from
    /// its picture's file and colour row, its edges shaken by the three draws kept, a texel's place kept in 8 bits.
    #[test]
    fn the_screens_are_handed_over() {
        let mut w = pit_world();
        let mut frame = scene::Frame::default();
        hand_over(&w, &mut frame);
        assert!(frame.items.is_empty(), "not run this step: nothing handed");
        w.clock.ticks = 7;
        {
            let screens = &mut st(&mut w).screens;
            screens.set_mode(RANDOM_LOOP);
            screens.run(136);
            screens.shown = Some(7);
            screens.screens[0].picture = NOISE;
            screens.screens[0].u = 0;
            screens.screens[0].v = 300;
            screens.screens[0].shake = [5, 7, 9];
        }
        hand_over(&w, &mut frame);
        assert_eq!(frame.items.len(), 9 + 4);
        let first = &frame.items[0];
        assert_eq!((first.picture.as_str(), first.layer, first.blend), ("pictures3d/screens_1", 0, Blend::Opaque));
        let Shape::Decal { corners, places } = first.shape else { panic!("a quad on its corners") };
        assert_eq!(corners[0], scene::place_from_256ths([160 * 256 + 1009, -565, 40 * 256 + 3018]));
        // Left 0 + 5, right 0 + 7 + 39, top 300 + 9 = 309 (53 in 8 bits), bottom 309 + 54 = 363 (107).
        assert_eq!(places, [[5.0, 53.0], [46.0, 53.0], [5.0, 107.0], [46.0, 107.0]]);
    }

    /// Taking the rifle stands time still while an enemy is listed.
    #[test]
    fn the_rifle_stops_time() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = pit_world();
            w.chars.list.push(chars::Character::default());
            w.chars.list[0].kind = 20;
            w.clock.delta_time = 136;
            take_hunting_rifle(&mut w, s);
            assert_eq!(w.clock.delta_time, 0);
        });
    }

    /// The fence falls: flagged, it drops and tilts; after a second the fall is over.
    #[test]
    fn the_fence_falls() {
        with_services(Path::new("/nonexistent"), |s| {
            let mut w = pit_world();
            w.clock.delta_time = 2048;
            w.clock.gravity = 1024;
            fence_falls(&mut w, s);
            assert!(st(&mut w).fence_y > 0);
            fence_falls(&mut w, s);
            fence_falls(&mut w, s);
            assert!(flag(&w, FENCE_FALL_OVER));
        });
    }
}
