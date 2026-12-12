// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The blood (decisions BLOOD, BLOODDRAW, BLOODLINK): when a character is hit, `spill` puts drops in the air and pools
//! on the ground in a colour by what bled and the blood colour option.
//!
//! Its drops and pools take slots in the effects' shared list (`effects::slots`); the pools on the ground are listed
//! in the map's pool list. The bleeding character gets one of the 24 holders, whose point follows it so its drops and falling pools move
//! with it; with every holder in use, the blood follows no one and stays where it was spilled. A drop grows and fades
//! for about 1.3 seconds. A pool falls to the ground, spreads for 0.8 seconds, then stays among the map's pools; when
//! the list is full the farthest from the camera gives way and fades. Pools form only on ground of a kind that takes
//! them, level around them.
//!
//! Each step the effects' frame (`slots::begin`) moves the holders (`move_holders`); the slots' step runs each drop
//! (`step_drop`) and pool (`step_pool`) by its kind (the rules: aging, ending, moving with the holder, falling,
//! landing, spreading, the rain's opacity), noting what each looks like this step, then frees the pools whose slot
//! ended (`free_ended_pools`). The hand-over (`hand_over_drop`, `hand_over_pool`, called in the list's order) only
//! reads: a drop is a sprite facing the camera, a pool a decal on the ground, one item per pass. In the light a normal
//! drop draws four times (its first Add only where no blood lies yet, `Mark::Once`), a green drop twice, a pool three
//! times, from the blood's shape (`blood_shape`, in the fogged colour) and its colours (`blood_<p>`, in the lit
//! colour); in the dark each draws once (decision BLOODDRAW).
//!
//! A dying character's own pools (`pools_under`, the game's kind 3 of effect) wait, then spread on the ground under it over
//! five seconds, one per spot of the animation it dies in (the tables of the game's `Tables3d::blood_pools`): each stops
//! growing where the ground no longer takes it, and it goes when the character goes.
//!
//! Facts: the translation's gfx/fx/blood.rs:55-90 (the palette by kind), :94-98 (ground that takes no pool), :104-300
//! (the spill), :369-534 (a drop), :535-715 (a pool), :760-827 (the pools under a body), :870-1041 (a spreading pool);
//! gfx/fx/effects.rs:402-412 (reset), :423-439 (clear), :468-478 (the step's clamp), :519-543 (the holders moved), :598-606
//! (the pools freed); actor/combat.rs:1196-1229 (Harry's spill).

use engine::Services;
use engine::scene::{self, Blend, Id, Item, Mark, Shape, metres_from_256ths, place_from_4096ths, tint_from_bytes};

use crate::World;
use crate::files::Asked;
use crate::maths::{Vector, depth as held_depth};
use crate::physics::{GROUND_DEFAULT, GROUND_NONE};
use crate::records::pictures3d::{self, BLOOD, BLOOD_SHAPE};

use super::slots::{Frame, Ground, ground};
/// The slot a drop or a pool lives in (the effects' shared list).
pub use super::slots::Slot;

/// The holders: a rule of the game the player sees (with all in use, new blood follows no one).
pub const HOLDERS: usize = 24;
/// The blood colour option's green (its drops last a quarter as long and make no pools).
const GREEN: u8 = 14;

/// The character kinds whose blood differs: the Split Head's follows no holder, the Floatstinger's drops are drawn
/// further back.
const SPLIT_HEAD: i32 = 14;
const FLOATSTINGER: i32 = 15;

/// A drop ends at this age.
const DROP_END: i32 = 5233;
/// The depth bias of amount 9's single drop, which also ages twice as fast.
const SINGLE_BIAS: i32 = 33;
/// A pool spreads and fades over this long (0.8 seconds).
const SPREAD: u32 = 0xCC0;

/// A dying character's pool waits up to this long (2.5 s), grows over this long (5 s), and lasts this long in the rain
/// (45 s), each 4096ths of a second; its state's waiting bit.
const SPREADING_WAIT: u32 = 10_240;
const SPREADING_TIME: u32 = 5 * 4096;
const SPREADING_RAIN: u32 = 45 * 4096;
const WAITING: u8 = 4;

/// One metre, in 4096ths.
const METRE: i32 = 4096;

/// A drop in the air: where it is (4096ths of a metre), its texture cell (bits 0-2 its column, 3-5 its row of
/// mirrorings), its size, its palette, how much nearer than its depth it is drawn (its bias), its age, and the holder
/// it moves with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drop {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub cell: i32,
    pub size: i32,
    pub palette: i32,
    pub bias: i32,
    pub age: i32,
    pub holder: Option<usize>,
}

/// A pool: where it is (4096ths of a metre), its texture cell, its size, its palette, its opacity once settled, and
/// where it is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pool {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub cell: i32,
    pub size: i32,
    pub palette: i32,
    pub opacity: i32,
    pub phase: Phase,
}

/// A pool spreading where it was put, under a dying character (the game's kind 3): where it is (4096ths of a metre), how
/// large it grows (256ths of a metre), its palette, the character it lies under (its place in the list; when it goes the
/// pool goes), its state (bits 0 and 1 the texture's row, bit 2 waiting), how long it has waited or spread (4096ths of a second)
/// and how large it was drawn this step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spreading {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub size: i32,
    pub palette: i32,
    pub owner: usize,
    pub state: u8,
    pub timer: u32,
    pub drawn: i32,
}

/// Where a pool is in its life: falling at its speed toward the ground's height, moving with its holder; then
/// spreading, settled and fading away, each with how long it has been at it (settled: 0.8 seconds on, counting on
/// only while it rains).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Falling { speed: i32, ground: i32, holder: Option<usize> },
    Spreading { time: u32 },
    Settled { time: u32 },
    Fading { time: u32 },
}

impl Default for Phase {
    fn default() -> Phase {
        Phase::Falling { speed: 0, ground: 0, holder: None }
    }
}

/// Who bleeds: Harry, or the character at a place of `w.chars.list`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Who {
    #[default]
    Harry,
    Character(usize),
}

/// A holder: bit 0 while its drops live, bit 1 while its pools fall; who it follows; its point (4096ths of a metre),
/// which follows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holder {
    pub flags: u8,
    pub who: Who,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// The blood's pictures: asked once through the game's file queue, each in once read (the engine loads its own copy
/// by name; a pass whose picture is not in is not drawn, as the game's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures {
    asked_once: bool,
    asked: Vec<(&'static str, Asked)>,
    taken: Vec<&'static str>,
}

impl Pictures {
    /// Whether the picture named `name` is in.
    pub fn is_in(&self, name: &str) -> bool {
        self.taken.contains(&name)
    }

    /// Picture `name` in.
    pub fn set(&mut self, name: &'static str) {
        if !self.is_in(name) {
            self.taken.push(name);
        }
    }
}

/// The blood: the map's pool list (each a slot, -1 none, as many as its record names), the holders and the pictures;
/// for the hand-over, each slot's look this step (a drop's age before it aged, a pool's time spread; none: not drawn
/// this step).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blood {
    pub pools: Vec<i16>,
    pub holders: [Holder; HOLDERS],
    pub pictures: Pictures,
    pub looks: Vec<Option<i32>>,
}

impl Blood {
    /// Every pool of `pools` none.
    pub fn reset_pools(&mut self, pools: usize) {
        self.pools.clear();
        self.pools.resize(pools, -1);
    }

}

/// On entering a map: every effect slot freed and the slots made as many as the running map's record names, every
/// pool none, the next slot the first (effects.rs:402-412).
pub fn reset(w: &mut World) {
    let (slots, pools) = w.data.maps.map(&w.map.name).map_or((0, 0), |m| (m.effect_slots as usize, m.pool_slots as usize));
    w.effects.reset_to(slots, pools);
}

/// On entering a room: the blood's and the gunfire's slots freed, every pool none (effects.rs:423-439).
pub fn clear(w: &mut World) {
    w.effects.slots.clear();
    w.effects.blood.pools.iter_mut().for_each(|p| *p = -1);
    w.effects.map_fx.systems = 0;
}

/// The palette for blood of `kind` (what bled) under blood colour `option`: 0 red, 4-9 the others (blood.rs:55-90).
pub fn palette_for(kind: i32, option: u8) -> i32 {
    if kind == 15 {
        return 0;
    }
    match option {
        3 => return 6,
        6 => return 7,
        9 => return 5,
        12 => return 4,
        13 => return 0,
        _ => {}
    }
    match kind {
        4 => return 9,
        1 | 14 => {
            return match option {
                5 => 7,
                2 => 6,
                8 => 5,
                11 => 4,
                _ => 0,
            };
        }
        5 | 8 | 12 => return 6,
        10 => return 7,
        _ => {}
    }
    match option {
        1 | 2 => 6,
        4 | 5 => 7,
        7 | 8 => 5,
        10 | 11 => 4,
        _ => 0,
    }
}

/// Whether ground of kind `kind` takes no pool: the default kind, none (a drop) and kind 7 (blood.rs:94-98).
pub fn takes_no_pool(kind: i8) -> bool {
    let kind = kind as i32;
    kind == GROUND_DEFAULT || kind == GROUND_NONE || kind == 7
}

/// Who's kind and the point their holder follows (their position with their box's offset across, their eyes' height
/// up); none for a place with no character.
fn bleeder(w: &World, who: Who) -> Option<(i32, Vector)> {
    let (kind, position, shape) = match who {
        Who::Harry => (crate::chars::HARRY, w.harry.position, &w.harry.shape),
        Who::Character(k) => {
            let c = w.chars.list.get(k)?;
            (c.kind, c.position, &c.shape)
        }
    };
    let point = [
        position[0].wrapping_add(shape.box_x as i32),
        position[1].wrapping_add(shape.eyes as i32),
        position[2].wrapping_add(shape.box_z as i32),
    ];
    Some((kind, point))
}

#[cfg_attr(feature = "compare", track_caller)]
fn random(w: &mut World) -> i32 {
    w.random.next_15_bits()
}

/// Blood from `who` hit at `at` (4096ths of a metre): `amount` 1-7 more drops and pools (8: drops on no holder, 9: one
/// drop exactly there, bigger and shorter-lived), in the colour of blood kind `kind` (blood.rs:104-300).
pub fn spill(w: &mut World, who: Who, at: [i32; 3], amount: i32, kind: i32) {
    spill_on(w, who, at, amount, kind, &mut ground)
}

/// `spill` on the ground `ground` gives.
pub fn spill_on(w: &mut World, who: Who, at: [i32; 3], amount: i32, kind: i32, ground: Ground<'_>) {
    let option = w.options.blood_colour;
    let palette = if option == GREEN { 5 } else { palette_for(kind, option) };
    let (drops, mut pools, size) = match amount {
        1 => (1, 0, 6),
        2 => (2, 1, 12),
        3 => (3, random(w) % 2 + 1, 18),
        4 => (3, random(w) % 4 + 1, 24),
        5 => (4, random(w) % 4 + 2, 30),
        6 => (4, random(w) % 8 + 1, 36),
        7 => (5, random(w) % 8 + 2, 42),
        8 => (3, 0, 16),
        9 => (1, 0, 16),
        _ => (0, 0, 0),
    };
    if option == GREEN {
        pools = 0;
    }
    let found = bleeder(w, who);
    let bled = found.map_or(crate::chars::NONE, |(k, _)| k);

    // A holder whose point follows who bleeds (none for the Split Head, or when all 24 are taken).
    let mut holder = None;
    if amount != 8 {
        let b = &mut w.effects.blood;
        holder = b.holders.iter().position(|h| h.flags == 0);
        if bled == SPLIT_HEAD {
            holder = None;
        }
        if let Some(h) = holder {
            match found {
                Some((_, [x, y, z])) => b.holders[h] = Holder { flags: 1, who, x, y, z },
                None => holder = None,
            }
        }
    }

    // The drops, within 1/16 m of the point (exactly there for amount 9).
    for _ in 0..drops {
        let idx = w.effects.slots.take(Slot::Drop(Drop::default()));
        let (x, y, z) = if amount != 9 {
            let x = at[0].wrapping_add(random(w) % 512 - 255);
            let y = at[1].wrapping_add(random(w) % 512 - 255);
            let z = at[2].wrapping_add(random(w) % 512 - 255);
            (x, y, z)
        } else {
            (at[0], at[1], at[2])
        };
        // The texture cell: one of the first three of the eight rows, or the fourth and fifth of the first two.
        let cell = if random(w) % 2 != 0 {
            let column = random(w) % 3;
            column + random(w) % 8 * 8
        } else {
            let column = random(w) % 2 + 3;
            column + random(w) % 2 * 8
        };
        let age = random(w) % 256;
        let bias = if amount == 9 {
            SINGLE_BIAS
        } else if bled == FLOATSTINGER {
            96
        } else {
            32
        };
        w.effects.slots.list[idx] = Slot::Drop(Drop { x, y, z, cell, size, palette, bias, age, holder });
    }
    if pools == 0 {
        return;
    }

    // How far each listed pool is from a point 2 m ahead of the camera: settled pools by distance (with up to 4 m at
    // random; beyond 80 m they end), others 0 (they stay), free entries the most.
    let view = &w.view.camera_world;
    let mut camera = view.translation.map(|c| c.wrapping_mul(16));
    camera[0] = camera[0].wrapping_add(view.rotation[0][2] * 2);
    camera[2] = camera[2].wrapping_add(view.rotation[2][2] * 2);
    let count = w.effects.blood.pools.len();
    let mut distances = vec![0u32; count];
    for j in 0..count {
        let slot = w.effects.blood.pools[j] as i32;
        if slot == -1 {
            distances[j] = i32::MAX as u32;
            continue;
        }
        let Slot::Pool(Pool { x, z, phase: Phase::Settled { .. }, .. }) = w.effects.slots.list[slot as usize] else {
            distances[j] = 0;
            continue;
        };
        let dx = camera[0].wrapping_sub(x).wrapping_abs();
        let dz = camera[2].wrapping_sub(z).wrapping_abs();
        distances[j] = dx.max(dz).wrapping_add(dx.min(dz) >> 1) as u32;
        if distances[j] > 80 * METRE as u32 {
            w.effects.slots.list[slot as usize] = Slot::Free;
            w.effects.blood.pools[j] = -1;
            distances[j] = i32::MAX as u32;
        } else {
            let more = (random(w) % 16384) as u32;
            distances[j] = distances[j].wrapping_add(more);
        }
    }

    // The first `pools` entries take the farthest (a partial sort, high to low); a pool that must stay ends the list.
    // (The list holds no more entries than it has.)
    let mut pools = (pools as usize).min(count);
    let list = &mut w.effects.blood.pools;
    let mut j = 0;
    while j < pools {
        if distances[j] != i32::MAX as u32 {
            let mut k = j + 1;
            while k < count {
                let current = distances[j];
                if distances[k] <= current {
                    k += 1;
                    continue;
                }
                distances[j] = distances[k];
                distances[k] = current;
                list.swap(j, k);
                if distances[j] == i32::MAX as u32 {
                    break;
                }
                k += 1;
            }
            if distances[j] == 0 {
                pools = j;
                break;
            }
        }
        j += 1;
    }

    // The new pools in those entries (the old ones there fade), within 1/4 m around and 1/2 m up and down, on ground
    // that takes them no more than 0.2 m below the point.
    let mut made = 0;
    for j in 0..pools {
        let old = w.effects.blood.pools[j] as i32;
        if old != -1 {
            if let Slot::Pool(p) = &mut w.effects.slots.list[old as usize] {
                p.phase = Phase::Fading { time: 0 };
            }
            w.effects.blood.pools[j] = -1;
        }
        let idx = w.effects.slots.take(Slot::Pool(Pool::default()));
        let x = at[0].wrapping_add(random(w) % 2048 - 1023);
        let y = at[1].wrapping_add(random(w) % 4096 - 2047);
        let z = at[2].wrapping_add(random(w) % 2048 - 1023);
        let surface = ground(w, x, z);
        if takes_no_pool(surface.kind) || surface.height < at[1].wrapping_sub(819) {
            w.effects.slots.list[idx] = Slot::Free;
            continue;
        }
        // Falling speed: 0 or -0.5 (a pool thrown up a little), toward where the ground is; never below it.
        let speed = (random(w) & 0x800).wrapping_neg();
        let cell = random(w) % 16;
        let size = random(w) % 16 + 6;
        let phase = Phase::Falling { speed, ground: surface.height, holder };
        let y = y.min(surface.height);
        w.effects.slots.list[idx] = Slot::Pool(Pool { x, y, z, cell, size, palette, opacity: 0, phase });
        w.effects.blood.pools[j] = idx as i16;
        made += 1;
    }
    if made != 0
        && let Some(holder) = holder
    {
        let h = &mut w.effects.blood.holders[holder];
        h.flags = h.flags.wrapping_add(2);
    }
}

/// The game's two-sided clamp of a step `a` within `min`..`max`, as its two comparisons give it (effects.rs:468-478).
fn clamp_step(a: i32, min: i32, max: i32) -> i32 {
    if (if a >= max { max } else { a }) < min {
        min
    } else if a >= max {
        max
    } else {
        a
    }
}

/// Each holder's point moved toward who it follows, at most 1.25 m a second (up at most a sixteenth of that) in a
/// frame of `dt` (effects.rs:519-543): how far each moved (none for a holder not in use or following no one).
pub fn move_holders(w: &mut World, dt: i32) -> [[i32; 3]; HOLDERS] {
    let step = ((dt as i64 * 5120) >> 12) as i32;
    let mut moved = [[0; 3]; HOLDERS];
    for i in 0..HOLDERS {
        let h = w.effects.blood.holders[i];
        if h.flags == 0 {
            continue;
        }
        let Some((_, [x, y, z])) = bleeder(w, h.who) else { continue };
        let m = [
            clamp_step(x.wrapping_sub(h.x), -step, step),
            clamp_step(y.wrapping_sub(h.y), -step >> 4, step),
            clamp_step(z.wrapping_sub(h.z), -step, step),
        ];
        moved[i] = m;
        let h = &mut w.effects.blood.holders[i];
        h.x = h.x.wrapping_add(m[0]);
        h.y = h.y.wrapping_add(m[1]);
        h.z = h.z.wrapping_add(m[2]);
    }
    moved
}

/// The step's looks started: none for every slot until its drop or pool is run.
pub fn start_looks(w: &mut World) {
    let count = w.effects.slots.list.len();
    let looks = &mut w.effects.blood.looks;
    looks.clear();
    looks.resize(count, None);
}

/// The pools whose slot ended taken off the pool list (effects.rs:598-606).
pub fn free_ended_pools(w: &mut World) {
    let list = &w.effects.slots.list;
    for p in &mut w.effects.blood.pools {
        if *p != -1 && list[*p as usize] == Slot::Free {
            *p = -1;
        }
    }
}

/// The pictures asked through the game's file queue where the game reads the blood's picture file, for the whole game
/// (the Konami logo's start): the first reads the file, the rest are cut from it.
pub fn ask_pictures(w: &mut World, s: &mut Services<'_>) {
    let p = &mut w.effects.blood.pictures;
    if p.asked_once {
        return;
    }
    p.asked_once = true;
    for name in BLOOD.into_iter().chain([BLOOD_SHAPE]) {
        p.asked.push((name, w.files.request_record::<engine::assets::Picture>(s.loads, &format!("pictures3d/{name}"))));
    }
}

/// The pictures asked, each taken once in.
pub fn take_pictures(w: &mut World, s: &mut Services<'_>) {
    let p = &mut w.effects.blood.pictures;
    let mut i = 0;
    while i < p.asked.len() {
        let (name, asked) = p.asked[i];
        if !w.files.is_done(asked.number) {
            i += 1;
            continue;
        }
        p.asked.remove(i);
        if s.loads.take::<engine::assets::Picture>(asked.load).is_some_and(|p| pictures3d::is_in(&p)) {
            p.set(name);
        }
    }
}

/// A point relative to the frame's reference point, in 256ths of a metre as the game keeps it (16 bits a coordinate).
fn relative(origin: Vector, x: i32, y: i32, z: i32) -> Vector {
    let p = [x, y, z];
    std::array::from_fn(|i| (p[i] >> 4).wrapping_sub(origin[i]) as i16 as i32)
}

/// The texel edges of the eight cells of a row (bits 0, 1 and 2 of `cell`): each corner is 0 or 31 within the cell, as
/// the game's chains of tests give them.
struct Mirror {
    both: bool,
    first: bool,
    second: bool,
    high: bool,
}

impl Mirror {
    fn new(cell: i32) -> Mirror {
        let a = (cell ^ 1) & 1;
        let b = ((cell as u32 >> 1) ^ 1) as i32 & 1;
        let flipped = cell & 4 != 0;
        Mirror { both: ((a ^ b) != 0) == flipped, first: (a != 0) == flipped, second: (b != 0) == flipped, high: cell >= 4 }
    }

    /// The edges the game reads for each corner: the first set (`!both`, `!first`, `first`, `both`) and the second
    /// (`high`, `second`, `!second`, `!high`).
    fn sets(&self) -> ([i32; 4], [i32; 4]) {
        let e = |set: bool| if set { 0x1F } else { 0 };
        ([e(!self.both), e(!self.first), e(self.first), e(self.both)], [e(self.high), e(self.second), e(!self.second), e(!self.high)])
    }
}

/// Drop `i` this step (blood.rs:369-534): it ages (twice as fast for amount 9, four times for green blood) and ends
/// after about 1.3 seconds; it moves with its holder. Its look is drawn at its age before this step's (`looks`).
/// Returns whether it lives on.
pub fn step_drop(w: &mut World, f: &Frame, i: usize) -> bool {
    let green = w.options.blood_colour == GREEN;
    let Slot::Drop(mut d) = w.effects.slots.list[i] else { return false };
    let age = d.age;
    let dt = f.delta_time;
    let step = if green {
        dt * 4
    } else if d.bias == SINGLE_BIAS {
        dt * 2
    } else {
        dt
    };
    d.age = d.age.wrapping_add(step);
    if d.age >= DROP_END {
        w.effects.slots.list[i] = Slot::Free;
        let b = &mut w.effects.blood;
        if let Some(h) = d.holder
            && b.holders[h].flags & 1 != 0
        {
            b.holders[h].flags -= 1;
        }
        return false;
    }
    if let Some(h) = d.holder {
        let [mx, my, mz] = f.moved[h];
        d.x = d.x.wrapping_add(mx);
        d.y = d.y.wrapping_add(my);
        d.z = d.z.wrapping_add(mz);
    }
    w.effects.slots.list[i] = Slot::Drop(d);
    set_look(&mut w.effects.blood, i, age);
    true
}

/// Slot `i`'s look this step at time `time`.
fn set_look(b: &mut Blood, i: usize, time: i32) {
    if b.looks.len() <= i {
        b.looks.resize(i + 1, None);
    }
    b.looks[i] = Some(time);
}

/// The game's far limit of what its blood draws: a depth of 2048 eighths (64 m).
const FAR_EIGHTHS: i32 = 2048;

/// Pool `i` this step (blood.rs:535-715). Falling, it moves with its holder and falls to the ground; landing, it stays
/// only where the ground around it takes blood and is level. Then it spreads, stays (fading while it rains) or fades
/// away; beyond 20 m of the camera it is not drawn (and a fading one ends). A settled pool in the rain takes its
/// fading opacity only where the game's screen test sees it (the opacity it keeps is the start of its later fade).
/// Returns whether it falls or is drawn.
pub fn step_pool(w: &mut World, f: &Frame, i: usize, ground: Ground<'_>) -> bool {
    let Slot::Pool(mut p) = w.effects.slots.list[i] else { return false };
    if let Phase::Falling { speed, ground: floor, holder } = p.phase {
        let b = &mut w.effects.blood;
        if let Some(h) = holder {
            let [mx, my, mz] = f.moved[h];
            p.x = p.x.wrapping_add(mx);
            p.y = p.y.wrapping_add(my);
            p.z = p.z.wrapping_add(mz);
        }
        let speed = speed.wrapping_add(f.gravity >> 2).min(0x2000);
        p.phase = Phase::Falling { speed, ground: floor, holder };
        p.y = p.y.wrapping_add(speed);
        if p.y > floor {
            if let Some(h) = holder
                && b.holders[h].flags & 2 != 0
            {
                b.holders[h].flags -= 2;
            }
            p.y = floor;
            let (x, y, z) = (p.x, p.y, p.z);
            let reach = p.size << 5;
            let around = [(x.wrapping_add(reach), z), (x.wrapping_sub(reach), z), (x, z.wrapping_add(reach)), (x, z.wrapping_sub(reach))];
            let surfaces = around.map(|(x, z)| ground(w, x, z));
            let off = surfaces.iter().any(|s| takes_no_pool(s.kind)) || surfaces.iter().any(|s| y.wrapping_sub(s.height) < -819);
            if off {
                w.effects.slots.list[i] = Slot::Free;
                return true;
            }
            p.phase = Phase::Spreading { time: (random(w) % 256) as u32 };
        }
        w.effects.slots.list[i] = Slot::Pool(p);
        return true;
    }

    // How long it has spread (settled: as long as it spread, or its time while it rains), then its time on.
    let dt = f.delta_time as u32;
    let spread = match &mut p.phase {
        Phase::Falling { .. } => unreachable!("handled above"),
        Phase::Settled { time } => {
            let spread = *time as i32;
            if f.raining {
                *time = time.wrapping_add(dt).min(50 * METRE as u32);
                SPREAD as i32
            } else {
                spread
            }
        }
        Phase::Spreading { time } | Phase::Fading { time } => {
            let spread = *time as i32;
            *time = time.wrapping_add(dt);
            spread
        }
    };
    match p.phase {
        Phase::Spreading { time } if time > SPREAD => {
            p.phase = Phase::Settled { time: SPREAD };
            p.opacity = 0x80;
        }
        Phase::Fading { time } if time > SPREAD => {
            w.effects.slots.list[i] = Slot::Free;
            return false;
        }
        _ => {}
    }
    let fading = matches!(p.phase, Phase::Fading { .. });
    w.effects.slots.list[i] = Slot::Pool(p);
    let far = f.camera[0].wrapping_sub(p.x).wrapping_abs().wrapping_add(f.camera[2].wrapping_sub(p.z).wrapping_abs());
    if far > 20 * METRE {
        if fading {
            w.effects.slots.list[i] = Slot::Free;
        }
        return false;
    }
    set_look(&mut w.effects.blood, i, spread);
    let Phase::Settled { time } = p.phase else { return true };
    if !f.raining {
        return true;
    }
    // The game's screen test (its view depth and where the last corner lands), then the opacity it keeps.
    let corners = pool_corners(&p, reach(&p, spread, fading)).map(|[x, y, z]| f.view.apply(relative(f.origin, x, y, z)));
    let depth = corners.iter().map(|v| held_depth(v[2])).sum::<i32>() >> 2;
    if depth - 8 <= 0 || (depth - 8) >> 3 >= FAR_EIGHTHS {
        return true;
    }
    let last = w.view.see_view(corners[3]);
    // (The game's own screen, whatever the picture's shape: the opacity it keeps is the game's state.)
    if last.x.unsigned_abs() > 200 || last.y.unsigned_abs() > 160 {
        return true;
    }
    let left = 0x80u32.wrapping_sub((time.wrapping_sub(SPREAD) << 7) / 204800);
    let left = if left < 0x20 { 0x20 } else { left };
    p.opacity = (left & 0xFF) as i32;
    w.effects.slots.list[i] = Slot::Pool(p);
    true
}

/// How far a pool reaches round its place (4096ths of a metre): whole once fading, else as far as it has spread.
fn reach(p: &Pool, spread: i32, fading: bool) -> i32 {
    let size = p.size;
    if fading {
        size << 5
    } else {
        let grown = spread.wrapping_mul(size * 16).wrapping_div(816);
        if grown < size << 5 { grown } else { size << 5 }
    }
}

/// A pool's four corners (4096ths of a metre) at `reach` round it: left far, right far, left near, right near.
fn pool_corners(p: &Pool, reach: i32) -> [Vector; 4] {
    let (x, y, z) = (p.x, p.y, p.z);
    [
        (x.wrapping_sub(reach), z.wrapping_add(reach)),
        (x.wrapping_add(reach), z.wrapping_add(reach)),
        (x.wrapping_sub(reach), z.wrapping_sub(reach)),
        (x.wrapping_add(reach), z.wrapping_sub(reach)),
    ]
    .map(|(x, z)| [x, y, z])
}

// ---- The hand-over: what the blood looks like this step, read from the World ----

/// Slot `i`'s look this step: none when its drop or pool was not run or is not drawn this step.
fn look(w: &World, i: usize) -> Option<i32> {
    w.effects.blood.looks.get(i).copied().flatten()
}

/// Pass `pass` of slot `slot`: its id, stable from step to step.
fn pass_id(slot: usize, pass: u64) -> Id {
    Id::of(super::ids::BLOOD, slot as u64 * 4 + pass)
}

/// A pool lies where it is, on the ground: the game never draws a pool nearer than it is (blood.rs `draw_pool`: at its
/// corners' mean depth; `draw_spreading_pool`: farther back in its order, which on the ground is where it lies). The
/// ground under it lies in its plane, and the order among faces in one plane draws it over the ground (the effects are
/// handed over before the rooms); a thing lying on it, as the thrown blood pack, is seen over it by its depth.
const ON_THE_GROUND: f32 = 0.0;

/// One pass of a blood draw, in the game's colour (bytes, 128 the picture as it is), `nearer` than its depth (metres),
/// when its picture is in.
#[allow(clippy::too_many_arguments)]
fn pass(w: &World, scene: &mut scene::Frame, id: Id, name: Option<&str>, blend: Blend, mark: Mark, shape: Shape, nearer: f32, colour: [u8; 3]) {
    pass_ordered(w, scene, id, name, blend, mark, shape, nearer, None, colour);
}

/// `pass`, laid `ordered_nearer` metres nearer than its depth in the game's order alone (`Item::ordered_nearer`).
#[allow(clippy::too_many_arguments)]
fn pass_ordered(
    w: &World, scene: &mut scene::Frame, id: Id, name: Option<&str>, blend: Blend, mark: Mark, shape: Shape, nearer: f32,
    ordered_nearer: Option<f32>, colour: [u8; 3],
) {
    let Some(name) = name.filter(|n| w.effects.blood.pictures.is_in(n)) else { return };
    let picture = crate::map::meshes::picture(name);
    scene.hand_item(Item { id, shape, picture, colour: tint_from_bytes(colour), blend, dither: true, mark: Some(mark), bands: None, lit: false, nearer, ordered_at: None, ordered_nearer, layer: 0, cut: false, flame: false, light: None });
}

/// How far back in the game's order a spreading pool is laid (its order alone, metres: Version 1's gfx/fx/blood.rs:796-804,
/// 12 and 256 256ths farther): one under a character, one a map put.
const UNDER_A_BODY_BEHIND: f32 = 12.0 / 256.0;
const PUT_BEHIND: f32 = 1.0;

/// The view depth (256ths of a metre) of a view-space point, none behind the eye.
fn view_depth(v: Vector) -> i32 {
    v[2].max(0)
}

/// Drop `i` handed over (blood.rs:369-534's drawing), at its age before this step (its look; none: not drawn): a
/// sprite facing the camera, a square growing with age round its place (the game's size in pixels is its growth in
/// 256ths of a metre seen at its depth), its texels from its cell mirrored and its age's row, one item per pass in the
/// order the game draws them (the reverse of the order it links them in). In the light a normal drop takes four passes
/// (its first Add only where no blood lies yet, `Mark::Once`), a green drop two, from the blood's shape
/// (`blood_shape`, in the fogged colour) and its colours (`blood_<p>`, in the lit colour); in the dark one. The
/// colours are the game's own fog and light maths at the drop's view depth; a pass whose picture is not in is not
/// drawn.
pub fn hand_over_drop(w: &World, f: &Frame, i: usize, d: &Drop, scene: &mut scene::Frame) {
    let Some(age) = look(w, i) else { return };
    let green = w.options.blood_colour == GREEN;
    let sz = view_depth(f.view.apply(relative(f.origin, d.x, d.y, d.z)));
    let grown = d.size * 3 + age * 2 / 327 + if d.cell < 3 { d.size } else { 0 };
    let side = metres_from_256ths(grown * 2);
    let (first, second) = Mirror::new(d.cell >> 3).sets();
    let column = ((d.cell & 7) + 2) << 5;
    let row = (age / 327).clamp(0, 7) << 5;
    // The first corner's two edges are read the other way round in the light.
    let mut places = [0, 1, 2, 3].map(|k| [(column + first[k]) as f32, (row + second[k]) as f32]);
    if f.light {
        places[0] = [(column + second[0]) as f32, (row + first[0]) as f32];
    }
    let shape = Shape::Sprite { place: place_from_4096ths([d.x, d.y, d.z]), size: [side, side], places, from_corner: false };
    let colours = pictures3d::blood(d.palette);
    let id = |k| pass_id(i, k);
    // Drawn nearer than its depth by its own bias (256ths of a metre): 1/8 m, the Floatstinger's 3/8 m, the single drop's
    // 33/256 m (blood.rs:371, :407).
    let nearer = metres_from_256ths(d.bias);
    let light = &w.light;
    if f.light {
        if green {
            let (fogged, lit) = light.fog.colours(0x40, sz * 16, light.tint);
            let packed = [lit[0], lit[1] >> 4, lit[2] >> 4];
            pass(w, scene, id(0), colours, Blend::Opaque, Mark::Raise, shape, nearer, packed);
            pass(w, scene, id(1), Some(BLOOD_SHAPE), Blend::Add, Mark::Raise, shape, nearer, fogged);
        } else {
            let shade = (0xFF - age * 16 / 327).max(0);
            let (fogged, lit) = light.fog.colours(shade as u8, sz * 16, light.tint);
            pass(w, scene, id(0), Some(BLOOD_SHAPE), Blend::Add, Mark::Once, shape, nearer, fogged);
            pass(w, scene, id(1), Some(BLOOD_SHAPE), Blend::Subtract, Mark::Raise, shape, nearer, fogged);
            pass(w, scene, id(2), colours, Blend::Subtract, Mark::Raise, shape, nearer, lit);
            pass(w, scene, id(3), Some(BLOOD_SHAPE), Blend::Add, Mark::Raise, shape, nearer, fogged);
        }
        return;
    }
    // In the dark: one pass, in the light's shade there (green) or fading with age.
    let (grey, blend) = if green {
        (light.shade_at(d.x, d.y, d.z), Blend::Add)
    } else {
        ((0xFF - age * 16 / 327).max(0) as u8, Blend::Subtract)
    };
    pass(w, scene, id(0), colours, blend, Mark::Raise, shape, nearer, [grey; 3]);
}

/// Pool `i` handed over (blood.rs:535-715's drawing), at the time it had spread (its look; none: not drawn): a decal
/// on the ground as far as it has spread, its texels from its cell mirrored and its spread's row (the last row once
/// fading), its opacity by its phase; in the light three passes, in the dark one.
pub fn hand_over_pool(w: &World, f: &Frame, i: usize, p: &Pool, scene: &mut scene::Frame) {
    let Some(spread) = look(w, i) else { return };
    let fading = matches!(p.phase, Phase::Fading { .. });
    let corners = pool_corners(p, reach(p, spread, fading));
    let depth = corners.iter().map(|&[x, y, z]| view_depth(f.view.apply(relative(f.origin, x, y, z)))).sum::<i32>() >> 2;
    let column = ((p.cell & 8 == 0) as i32) << 5;
    let row = if fading { 224 } else { (spread / 408).min(7) << 5 };
    let (first, second) = Mirror::new(p.cell & 7).sets();
    let places = [0, 1, 2, 3].map(|k| [(column + first[k]) as f32, (row + second[k]) as f32]);
    // Opacity: spreading, from full to half; settled, as it is (fading to an eighth while it rains); fading away, to
    // nothing.
    let shade = match p.phase {
        Phase::Spreading { .. } => (0xFF - spread.wrapping_mul(0x10) / 204).max(0x80),
        Phase::Settled { .. } => p.opacity,
        _ => (p.opacity - spread.wrapping_mul(8) / 204).max(0),
    };
    let shape = Shape::Decal { corners: corners.map(place_from_4096ths), places };
    let colours = pictures3d::blood(p.palette);
    let id = |k| pass_id(i, k);
    if f.light {
        let light = &w.light;
        let (fogged, lit) = light.fog.colours(shade as u8, depth * 16, light.tint);
        pass(w, scene, id(0), Some(BLOOD_SHAPE), Blend::Subtract, Mark::Raise, shape, ON_THE_GROUND, fogged);
        pass(w, scene, id(1), colours, Blend::Subtract, Mark::Raise, shape, ON_THE_GROUND, lit);
        pass(w, scene, id(2), Some(BLOOD_SHAPE), Blend::Add, Mark::Raise, shape, ON_THE_GROUND, fogged);
    } else {
        pass(w, scene, id(0), colours, Blend::Subtract, Mark::Raise, shape, ON_THE_GROUND, [shade as u8; 3]);
    }
}

// ---- The pools under a dying body ------------------------------------------------------------------------------------------

/// Blood pools under the character at `who` as it falls in animation `anim`, one per spot of the animation (from the last), in
/// the colour of blood kind `kind`: each waits up to 2.5 s, then spreads. A spot whose ground is more than 0.15 m from the
/// character's feet gets none, and green blood makes none (blood.rs:778-827; the game's numbers, its draws in its order).
pub fn pools_under(w: &mut World, who: usize, anim: i32, kind: i32) {
    pools_under_on(w, who, anim, kind, &mut ground)
}

/// `pools_under` on the ground `ground` gives.
fn pools_under_on(w: &mut World, who: usize, anim: i32, kind: i32, ground: Ground<'_>) {
    if w.options.blood_colour == GREEN {
        return;
    }
    let palette = palette_for(kind, w.options.blood_colour);
    let pools = std::sync::Arc::clone(&w.data);
    let t = &pools.tables3d.blood_pools;
    let start = |a: i32| usize::try_from(a).ok().and_then(|a| t.starts.get(a)).copied().unwrap_or(0) as i32;
    let first = start(anim);
    let mut i = start(anim.wrapping_add(1)).wrapping_sub(first);
    while i > 0 {
        let at = usize::try_from(first.wrapping_add(i).wrapping_sub(1)).ok().and_then(|at| t.spots.get(at)).copied().unwrap_or_default();
        let idx = w.effects.slots.take(Slot::Spreading(Spreading::default()));
        let ahead = (random(w) % at[0] as i32).wrapping_add(at[1] as i32);
        let side = (random(w) % at[2] as i32).wrapping_add(at[3] as i32);
        let c = &w.chars.list[who];
        let heading = c.rotation[1] as i32;
        let (sin, cos) = (crate::maths::sin(&w.data, heading), crate::maths::cos(&w.data, heading));
        let [px, py, pz] = c.position;
        let x = px.wrapping_add(ahead.wrapping_mul(sin) >> 12).wrapping_sub(side.wrapping_mul(cos) >> 12);
        let z = pz.wrapping_add(ahead.wrapping_mul(cos) >> 12).wrapping_add(side.wrapping_mul(sin) >> 12);
        let surface = ground(w, x, z);
        if surface.height.wrapping_sub(py).wrapping_abs() > 614 {
            w.effects.slots.list[idx] = Slot::Free;
        } else {
            let size = usize::try_from(anim).ok().and_then(|a| t.sizes.get(a)).copied().unwrap_or(0) as i32;
            let grown = size.wrapping_add(random(w) % (size >> 2).max(1));
            let state = (random(w) as u32 % 4) as u8 + WAITING;
            let timer = random(w) as u32 % 8192;
            w.effects.slots.list[idx] =
                Slot::Spreading(Spreading { x, y: py, z, size: grown, palette, owner: who, state, timer, drawn: 0 });
        }
        i -= 1;
    }
}

/// The owner of a pool that belongs to no character (the game's kind 4, set down by a scene).
pub const NO_OWNER: usize = usize::MAX;

/// A blood pool at `at` of size `size` in the colour of blood kind `kind` (a scene's own pool: the game's kind 4, its
/// random state drawn, no wait, `spread` of the five seconds it takes to spread already gone).
pub fn pool_at(w: &mut World, at: [i32; 3], size: i32, kind: i32, spread: u32) {
    let palette = palette_for(kind, w.options.blood_colour);
    let idx = w.effects.slots.take(Slot::Spreading(Spreading::default()));
    let state = (random(w) as u32 % 4) as u8;
    w.effects.slots.list[idx] = Slot::Spreading(Spreading {
        x: at[0],
        y: at[1],
        z: at[2],
        size,
        palette,
        owner: NO_OWNER,
        state,
        timer: spread.wrapping_mul(SPREADING_TIME),
        drawn: 0,
    });
}

/// A pool spreading under a dying character, for the step (blood.rs:870-1041's rules): it goes when the character goes; first it
/// waits; then it grows to its size over 5 s, checking the ground a step around it (in a cross or diagonally, at random)
/// and stopping where the ground doesn't take blood or isn't level; in the rain it fades over 40 s more. Beyond 20 m of the
/// camera it isn't drawn. Whether it runs on.
pub fn step_spreading(w: &mut World, f: &Frame, i: usize, ground: Ground<'_>) -> bool {
    let Slot::Spreading(mut p) = w.effects.slots.list[i] else { return false };
    if p.owner != NO_OWNER && w.chars.list.get(p.owner).is_none_or(|c| c.kind == crate::chars::NONE) {
        w.effects.slots.list[i] = Slot::Free;
        return false;
    }
    let dt = f.delta_time as u32;
    if p.state & WAITING != 0 {
        p.timer = p.timer.wrapping_add(dt);
        if p.timer > SPREADING_WAIT {
            p.state -= WAITING;
            p.timer = 0;
        }
        w.effects.slots.list[i] = Slot::Spreading(p);
        return false;
    }
    let age = p.timer;
    if f.raining {
        p.timer = p.timer.wrapping_add(dt).min(SPREADING_RAIN);
    } else if p.timer < SPREADING_TIME {
        p.timer = p.timer.wrapping_add(dt);
    }
    let far = f.camera[0].wrapping_sub(p.x).wrapping_abs().wrapping_add(f.camera[2].wrapping_sub(p.z).wrapping_abs());
    if far > 20 * METRE {
        w.effects.slots.list[i] = Slot::Spreading(p);
        return false;
    }
    if age >= SPREADING_TIME {
        p.drawn = p.size;
    } else {
        let size = (age.wrapping_mul(p.size as u32) / SPREADING_TIME) as i32;
        p.drawn = size;
        let reach = (size >> 1).wrapping_mul(16);
        let (x, z) = (p.x, p.z);
        let around = if random(w) as u32 % 2 != 0 {
            [(x.wrapping_sub(reach), z), (x.wrapping_add(reach), z), (x, z.wrapping_sub(reach)), (x, z.wrapping_add(reach))]
        } else {
            [
                (x.wrapping_sub(reach), z.wrapping_sub(reach)),
                (x.wrapping_add(reach), z.wrapping_sub(reach)),
                (x.wrapping_sub(reach), z.wrapping_add(reach)),
                (x.wrapping_add(reach), z.wrapping_add(reach)),
            ]
        };
        let y = p.y;
        let surfaces = around.map(|(x, z)| ground(w, x, z));
        if surfaces.iter().any(|s| takes_no_pool(s.kind)) || surfaces.iter().any(|s| s.height.wrapping_sub(y).wrapping_abs() > 614) {
            p.size = size;
            p.timer = SPREADING_TIME;
        }
    }
    w.effects.slots.list[i] = Slot::Spreading(p);
    set_look(&mut w.effects.blood, i, age as i32);
    true
}

/// A spreading pool handed over (blood.rs:946-1041's drawing), at its age this step (its look; none: not drawn): a decal on
/// the ground, its texels the last column of the row its state names; its shade full, fading after the 5 s in the rain to a fifth;
/// in the light three passes, in the dark one.
pub fn hand_over_spreading(w: &World, f: &Frame, i: usize, p: &Spreading, scene: &mut scene::Frame) {
    let Some(age) = look(w, i) else { return };
    let reach = p.drawn << 4;
    let (x, y, z) = (p.x, p.y, p.z);
    let corners = [
        [x.wrapping_sub(reach), y, z.wrapping_add(reach)],
        [x.wrapping_add(reach), y, z.wrapping_add(reach)],
        [x.wrapping_sub(reach), y, z.wrapping_sub(reach)],
        [x.wrapping_add(reach), y, z.wrapping_sub(reach)],
    ];
    let depth = corners.iter().map(|&[x, y, z]| view_depth(f.view.apply(relative(f.origin, x, y, z)))).sum::<i32>() >> 2;
    let row = ((p.state & 3) as i32) << 5;
    let places = [[224.0, (row + 31) as f32], [255.0, (row + 31) as f32], [224.0, row as f32], [255.0, row as f32]];
    let age = age as u32;
    let shade = if age > SPREADING_TIME {
        let left = 160u32.wrapping_sub((age - SPREADING_TIME) >> 10);
        if left >= 32 { left } else { 32 }
    } else {
        160
    };
    let shape = Shape::Decal { corners: corners.map(place_from_4096ths), places };
    let colours = pictures3d::blood(p.palette);
    let id = |k| pass_id(i, k);
    let order = Some(-if p.owner != NO_OWNER { UNDER_A_BODY_BEHIND } else { PUT_BEHIND });
    let mut pass = |k: u64, name: Option<&str>, blend: Blend, colour: [u8; 3]| {
        pass_ordered(w, scene, id(k), name, blend, Mark::Raise, shape, ON_THE_GROUND, order, colour);
    };
    if f.light {
        let light = &w.light;
        let (fogged, lit) = light.fog.colours(shade as u8, depth * 16, light.tint);
        pass(0, Some(BLOOD_SHAPE), Blend::Subtract, fogged);
        pass(1, colours, Blend::Subtract, lit);
        pass(2, Some(BLOOD_SHAPE), Blend::Add, fogged);
    } else {
        pass(0, colours, Blend::Subtract, [shade as u8; 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::slots::{begin, hand_over, step_on};
    use crate::environment::DARK;
    use crate::maths::{Random, Transform};
    use crate::physics::Surface;
    use engine::draw2d::Canvas;

    const ONE: [[i32; 3]; 3] = [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]];

    /// A world with map 0_s00's counts (200 slots, 150 pools), its pictures in, Harry and the camera at the origin
    /// looking along z (a point's view place its own in 256ths), a fog of colour (200, 100, 40) growing 16 a step
    /// from the eye (all fog from 1024 deep) and the light's tint (128, 128, 128), in the light.
    fn world() -> World {
        let mut w = World::default();
        w.effects.reset_to(200, 150);
        for name in BLOOD.into_iter().chain([BLOOD_SHAPE]) {
            w.effects.blood.pictures.set(name);
        }
        w.view.set_camera(Transform { rotation: ONE, translation: [0; 3] });
        let fog = &mut w.light.fog;
        fog.colour = [200, 100, 40];
        fog.shift = 10;
        fog.intensity = 0;
        fog.ramp = std::array::from_fn(|i| i as u8);
        w.light.tint = [128; 3];
        w.random = Random { seed: 0x1234_5678 };
        w
    }

    /// Under a dying character at the origin: one pool for each of the animation's spots whose ground is within 0.15 of its feet; it
    /// waits, then spreads to its size in 5 seconds; it goes when the character goes.
    #[test]
    fn pools_under_a_body() {
        let mut w = world();
        let mut d = (*w.data).clone();
        d.tables3d.blood_pools.starts = vec![0; 18];
        d.tables3d.blood_pools.starts[5] = 0;
        d.tables3d.blood_pools.starts[6] = 2;
        d.tables3d.blood_pools.starts[7] = 2;
        d.tables3d.blood_pools.spots = vec![[1024, 0, 1024, 0]; 2];
        d.tables3d.blood_pools.sizes = vec![16; 16];
        d.sine = crate::chars::testing::sine();
        w.data = std::sync::Arc::new(d);
        w.chars.list = vec![crate::chars::Character { kind: 4, used: true, position: [0, 4096, 0], ..Default::default() }];
        pools_under_on(&mut w, 0, 5, 6, &mut level_at);
        let spreading: Vec<Spreading> = w.effects.slots.list.iter().filter_map(|s| if let Slot::Spreading(p) = s { Some(*p) } else { None }).collect();
        assert_eq!(spreading.len(), 2, "two spots");
        assert!(spreading.iter().all(|p| p.state & 4 != 0 && (16..20).contains(&p.size) && p.y == 4096 && p.palette == 0));
        let f = begin(&mut w);
        let mut f = f;
        f.delta_time = 8192;
        f.raining = false;
        let i = w.effects.slots.list.iter().position(|s| matches!(s, Slot::Spreading(_))).unwrap();
        // Waited out in two steps, then a step takes the age on.
        step_spreading(&mut w, &f, i, &mut level_at);
        step_spreading(&mut w, &f, i, &mut level_at);
        let Slot::Spreading(p) = w.effects.slots.list[i] else { panic!() };
        assert_eq!((p.state & 4, p.timer), (0, 0));
        assert!(step_spreading(&mut w, &f, i, &mut level_at), "it spreads and is drawn");
        let Slot::Spreading(p) = w.effects.slots.list[i] else { panic!() };
        assert_eq!(p.timer, 8192);
        w.chars.list[0].kind = crate::chars::NONE;
        assert!(!step_spreading(&mut w, &f, i, &mut level_at));
        assert_eq!(w.effects.slots.list[i], Slot::Free, "gone with the character");
    }

    /// Ground that takes pools, at the character's feet (4096 deep).
    fn level_at(_: &mut World, _: i32, _: i32) -> Surface {
        Surface { height: 4096, kind: 1, ..Surface::default() }
    }

    fn set_dark(w: &mut World) {
        w.environment.current.preset.flags = DARK;
    }

    /// Ground that takes pools, 0.25 m below the point spilled at (4096 deep).
    fn level(_: &mut World, _: i32, _: i32) -> Surface {
        Surface { height: 4096 + 1024, kind: 1, ..Surface::default() }
    }

    fn drops(w: &World) -> Vec<Drop> {
        w.effects.slots.list.iter().filter_map(|s| if let Slot::Drop(d) = s { Some(*d) } else { None }).collect()
    }

    fn pools(w: &World) -> Vec<Pool> {
        w.effects.slots.list.iter().filter_map(|s| if let Slot::Pool(p) = s { Some(*p) } else { None }).collect()
    }

    fn drop_of(w: &mut World, i: usize) -> &mut Drop {
        let Slot::Drop(d) = &mut w.effects.slots.list[i] else { panic!("slot {i} is no drop") };
        d
    }

    fn pool_of(w: &mut World, i: usize) -> &mut Pool {
        let Slot::Pool(p) = &mut w.effects.slots.list[i] else { panic!("slot {i} is no pool") };
        p
    }

    /// The step's items, as the hand-over gives them.
    fn items(w: &World) -> Vec<Item> {
        let mut frame = scene::Frame::default();
        hand_over(w, &mut frame);
        frame.items
    }

    /// A pass as the tests read it: (picture, blend, colour, mark).
    type Pass = (String, Blend, [f32; 3], Option<Mark>);

    /// The step's passes, each dithered, never cut, with no depth rule.
    fn passes(w: &World) -> Vec<Pass> {
        items(w)
            .into_iter()
            .map(|i| {
                assert!(i.dither && !i.cut && i.bands.is_none());
                (i.picture.as_str().trim_start_matches("pictures3d/").to_string(), i.blend, i.colour, i.mark)
            })
            .collect()
    }

    /// A pass of picture `name` in colour `colour` (bytes, 128 as it is).
    fn pass_of(name: &str, blend: Blend, colour: [u8; 3], mark: Mark) -> Pass {
        (name.to_string(), blend, tint_from_bytes(colour), Some(mark))
    }

    fn rgb3(r: u8, g: u8, b: u8) -> [u8; 3] {
        [r, g, b]
    }

    /// The first item's shape.
    fn shape(w: &World) -> Shape {
        items(w)[0].shape
    }

    /// A drop of `cell` and age `age` at depth `z` (256ths) straight ahead, palette 0, held by no one.
    fn drop_at(w: &mut World, z: i32, cell: i32, age: i32) -> usize {
        let d = Drop { x: 0, y: 0, z: z << 4, cell, size: 6, palette: 0, bias: 32, age, holder: None };
        w.effects.slots.take(Slot::Drop(d))
    }

    /// The spill's drops and pools by the translation's order of random draws (blood.rs:104-300), on `level` ground
    /// with no pool listed before: (x, y, z, cell, size, palette, bias, age) of each drop, (x, y, z, cell, size,
    /// palette, speed, ground) of each pool.
    fn spilled(seed: u32, at: [i32; 3], amount: i32, palette: i32) -> (Vec<[i32; 8]>, Vec<[i32; 8]>) {
        let mut r = Random { seed };
        let mut n = || r.next_15_bits();
        let (drops, pools, size) = match amount {
            1 => (1, 0, 6),
            4 => (3, n() % 4 + 1, 24),
            7 => (5, n() % 8 + 2, 42),
            _ => unreachable!(),
        };
        let mut d = Vec::new();
        for _ in 0..drops {
            let x = at[0] + n() % 512 - 255;
            let y = at[1] + n() % 512 - 255;
            let z = at[2] + n() % 512 - 255;
            let cell = if n() % 2 != 0 {
                let c = n() % 3;
                c + n() % 8 * 8
            } else {
                let c = n() % 2 + 3;
                c + n() % 2 * 8
            };
            let age = n() % 256;
            d.push([x, y, z, cell, size, palette, 32, age]);
        }
        let mut p = Vec::new();
        for _ in 0..pools {
            let x = at[0] + n() % 2048 - 1023;
            let y = (at[1] + n() % 4096 - 2047).min(4096 + 1024);
            let z = at[2] + n() % 2048 - 1023;
            let speed = (n() & 0x800).wrapping_neg();
            let cell = n() % 16;
            let size = n() % 16 + 6;
            p.push([x, y, z, cell, size, palette, speed, 4096 + 1024]);
        }
        (d, p)
    }

    /// Amounts 1, 4 and 7 make the translation's drops and pools from the seeded random numbers, Harry's holder
    /// taken (bit 0 for the drops, bit 1 once pools were made) and the pools listed.
    #[test]
    fn spill_by_amount() {
        let at = [4096 * 3, 4096, 4096 * 5];
        for amount in [1, 4, 7] {
            let mut w = world();
            let seed = w.random.seed;
            spill_on(&mut w, Who::Harry, at, amount, 1, &mut level);
            let (want_drops, want_pools) = spilled(seed, at, amount, 0);
            let got: Vec<_> = drops(&w).iter().map(|d| [d.x, d.y, d.z, d.cell, d.size, d.palette, d.bias, d.age]).collect();
            assert_eq!(got, want_drops, "amount {amount}");
            assert!(drops(&w).iter().all(|d| d.holder == Some(0)), "holder 0");
            let got: Vec<_> = pools(&w)
                .iter()
                .map(|p| {
                    let Phase::Falling { speed, ground, holder } = p.phase else { panic!("not falling") };
                    assert_eq!(holder, Some(0), "holder 0");
                    [p.x, p.y, p.z, p.cell, p.size, p.palette, speed, ground]
                })
                .collect();
            assert_eq!(got, want_pools, "amount {amount}");
            let listed: Vec<i16> = w.effects.blood.pools.iter().copied().filter(|&p| p != -1).collect();
            assert_eq!(listed.len(), want_pools.len());
            let holder = w.effects.blood.holders[0];
            assert_eq!((holder.flags, holder.who), (if want_pools.is_empty() { 1 } else { 3 }, Who::Harry));
            assert_eq!(w.effects.blood.holders[1].flags, 0);
        }
    }

    /// The colour by kind and option (palette_for's table); the green option's palette 5, its drops and no pools.
    #[test]
    fn colour_by_kind_and_option() {
        assert_eq!([0, 1, 4, 5, 8, 10, 12, 14, 15].map(|k| palette_for(k, 0)), [0, 0, 9, 6, 6, 7, 6, 0, 0]);
        assert_eq!([1, 2, 5, 8, 11].map(|o| palette_for(1, o)), [0, 6, 7, 5, 4]);
        assert_eq!([3, 6, 9, 12, 13].map(|o| palette_for(4, o)), [6, 7, 5, 4, 0]);
        assert_eq!([1, 4, 7, 10].map(|o| palette_for(3, o)), [6, 7, 5, 4]);
        assert_eq!(palette_for(15, 3), 0);
        let mut w = world();
        w.options.blood_colour = GREEN;
        spill_on(&mut w, Who::Harry, [0, 4096, 0], 7, 4, &mut level);
        let drops = drops(&w);
        assert_eq!(drops.len(), 5);
        assert!(drops.iter().all(|d| d.palette == 5));
        assert!(pools(&w).is_empty());
        assert_eq!(w.effects.blood.holders[0].flags, 1);
    }

    /// A pool on ground that takes none, or on ground more than 0.2 m above the point, is not made.
    #[test]
    fn no_pool_where_the_ground_takes_none() {
        for (kind, height) in [(GROUND_DEFAULT as i8, 5000), (GROUND_NONE as i8, 5000), (7, 5000), (1, 4096 - 820)] {
            let mut w = world();
            spill_on(&mut w, Who::Harry, [0, 4096, 0], 2, 1, &mut |_, _, _| Surface { height, kind, ..Surface::default() });
            assert_eq!(drops(&w).len(), 2);
            assert!(pools(&w).is_empty(), "ground {kind} at {height}");
            assert!(w.effects.blood.pools.iter().all(|&p| p == -1));
            assert_eq!(w.effects.blood.holders[0].flags, 1, "no pool made: no falling pool held");
        }
        // 0.2 m above takes it.
        let mut w = world();
        spill_on(&mut w, Who::Harry, [0, 4096, 0], 2, 1, &mut |_, _, _| Surface { height: 4096 - 819, kind: 1, ..Surface::default() });
        assert_eq!(pools(&w).len(), 1);
    }

    /// With the list full, the new pool takes the place of the settled pool farthest from a point 2 m ahead of the
    /// camera, which fades away; a pool still spreading stays.
    #[test]
    fn a_full_list_gives_way_farthest() {
        let mut w = world();
        w.effects.reset_to(200, 3);
        let settled = Phase::Settled { time: SPREAD };
        for (j, (x, phase)) in [(10, settled), (30, settled), (60, Phase::Spreading { time: SPREAD })].into_iter().enumerate() {
            let i = w.effects.slots.take(Slot::Pool(Pool { x: x * 4096, z: 2 * 4096, phase, ..Pool::default() }));
            w.effects.blood.pools[j] = i as i16;
        }
        spill_on(&mut w, Who::Harry, [0, 4096, 0], 2, 1, &mut level);
        let phase = |w: &mut World, i: usize| pool_of(w, i).phase;
        assert_eq!(phase(&mut w, 1), Phase::Fading { time: 0 }, "the farthest fades away");
        assert_eq!((phase(&mut w, 0), phase(&mut w, 2)), (settled, Phase::Spreading { time: SPREAD }));
        let b = &w.effects.blood;
        let new = w.effects.slots.list.iter().position(|s| matches!(s, Slot::Pool(Pool { phase: Phase::Falling { .. }, .. }))).unwrap();
        assert!(b.pools.contains(&(new as i16)) && b.pools.contains(&0) && b.pools.contains(&2));
        assert!(!b.pools.contains(&1));

        // Beyond 80 m a settled pool ends, its entry free for the new one.
        let mut w = world();
        w.effects.reset_to(200, 1);
        let far = Pool { x: 81 * 4096, phase: Phase::Settled { time: 0 }, ..Pool::default() };
        let i = w.effects.slots.take(Slot::Pool(far));
        w.effects.blood.pools[0] = i as i16;
        spill_on(&mut w, Who::Harry, [0, 4096, 0], 2, 1, &mut level);
        assert_eq!(w.effects.slots.list[i], Slot::Free);
        assert_ne!(w.effects.blood.pools[0], i as i16);
    }

    /// A drop grows and fades with its age and ends at age 5233 (frames of 136: from age 0, 38 frames drawn, gone on
    /// the 39th); green blood ages four times as fast.
    #[test]
    fn a_drop_grows_and_fades() {
        let mut w = world();
        set_dark(&mut w);
        w.clock.delta_time = 136;
        let i = drop_at(&mut w, 512, 0, 0);
        let mut frames = 0;
        loop {
            let f = begin(&mut w);
            let age = drop_of(&mut w, i).age;
            step_on(&mut w, &f, &mut level);
            if w.effects.slots.list[i] == Slot::Free {
                assert!(items(&w).is_empty());
                break;
            }
            frames += 1;
            let shade = (255 - age * 16 / 327).max(0) as u8;
            assert_eq!(passes(&w), [pass_of("blood_0", Blend::Subtract, [shade; 3], Mark::Raise)]);
            let Shape::Sprite { place, size, places, .. } = shape(&w) else { panic!() };
            // Size 6: 6 x 3 + age x 2 / 327, + 6 for the first three cells, each way round its place (256ths): the
            // game's square of that many pixels at its depth.
            let side = metres_from_256ths(2 * (18 + age * 2 / 327 + 6));
            assert_eq!((place, size), ([0.0, 0.0, 2.0], [side, side]));
            assert_eq!(places[0][1] as i32, (age / 327).min(7) << 5);
        }
        assert_eq!(frames, 38);
        assert_eq!(w.effects.slots.list[i], Slot::Free);

        let mut w = world();
        w.options.blood_colour = GREEN;
        w.clock.delta_time = 136;
        let i = drop_at(&mut w, 512, 0, 0);
        let f = begin(&mut w);
        step_drop(&mut w, &f, i);
        assert_eq!(drop_of(&mut w, i).age, 544);
    }

    /// A holder follows Harry by the game's steps: at most 170 a frame of 136 across, up at most 11, and its drops
    /// move with it.
    #[test]
    fn a_holder_follows_harry() {
        let mut w = world();
        w.harry.shape.box_x = 100;
        w.harry.shape.eyes = -6000;
        spill_on(&mut w, Who::Harry, [0, 0, 8192], 1, 1, &mut level);
        let h = w.effects.blood.holders[0];
        assert_eq!((h.flags, h.x, h.y, h.z), (1, 100, -6000, 0));
        let i = w.effects.slots.list.iter().position(|s| matches!(s, Slot::Drop(_))).unwrap();
        let (x0, y0) = (drop_of(&mut w, i).x, drop_of(&mut w, i).y);
        w.harry.position = [4096, -4096, 50];
        w.clock.delta_time = 136;
        for frame in 1..=3 {
            let f = begin(&mut w);
            assert_eq!(f.moved[0], [170, -11, 50 - if frame == 1 { 0 } else { 50 }]);
            step_drop(&mut w, &f, i);
            let h = w.effects.blood.holders[0];
            assert_eq!((h.x, h.y, h.z), (100 + 170 * frame, -6000 - 11 * frame, 50));
            let d = *drop_of(&mut w, i);
            assert_eq!((d.x, d.y), (x0 + 170 * frame, y0 - 11 * frame));
        }
        // Harry back in reach: the last step is the rest of the way.
        w.harry.position = [0, 0, 50];
        let f = begin(&mut w);
        assert_eq!(f.moved[0][0], -170);
    }

    /// Clear frees the blood's and the short effects' slots and every pool; reset frees every slot, makes the slots as
    /// many as the map's record names and every pool none.
    #[test]
    fn clear_and_reset() {
        let mut w = world();
        let kinds = [1, 2, 3, 5, 15, 17, 20, 22, 31];
        for k in kinds {
            let slot = match k {
                1 => Slot::Drop(Drop::default()),
                2 => Slot::Pool(Pool::default()),
                k => Slot::Other(k),
            };
            let i = w.effects.slots.take(slot);
            w.effects.blood.pools[0] = i as i16;
        }
        clear(&mut w);
        let left: Vec<u8> = w.effects.slots.list.iter().map(Slot::kind).filter(|&k| k != 0).collect();
        assert_eq!(left, [5, 31]);
        assert!(w.effects.blood.pools.iter().all(|&p| p == -1));

        let mut data = crate::GameData::default();
        data.maps.maps.push(crate::records::maps::Map { name: "map0_s00".into(), effect_slots: 200, pool_slots: 150, ..Default::default() });
        w.data = std::sync::Arc::new(data);
        w.map.name = "map0_s00".into();
        w.effects.blood.pools[3] = 7;
        w.effects.reset_to(5, 2);
        w.effects.slots.list[2] = Slot::Drop(Drop::default());
        w.effects.slots.next = 3;
        reset(&mut w);
        let (slots, b) = (&w.effects.slots, &w.effects.blood);
        assert_eq!((slots.list.len(), b.pools.len(), slots.next), (200, 150, 0));
        assert!(slots.list.iter().all(|s| *s == Slot::Free) && b.pools.iter().all(|&p| p == -1));
    }

    fn with_services<R>(f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = engine::loads::Loads::new(std::path::Path::new("/nonexistent"));
        let mut canvas = Canvas::new(crate::FIRST_SCREEN);
        let mut textures = engine::draw2d::Textures::new();
        let mut settings = engine::settings::Settings::open(std::path::Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = scene::Frame::default();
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

    /// The effects' frame turns the flashlight off in gameplay where it can't be used, and only there.
    #[test]
    fn the_frame_turns_the_flashlight_off() {
        with_services(|s| {
            let mut w = world();
            w.environment.flashlight_on = true;
            w.environment.no_flashlight = true;
            w.states.play_state = crate::PlayState::StatusMenu;
            super::super::update(&mut w, s);
            assert!(w.environment.flashlight_on);
            w.states.play_state = crate::PlayState::Gameplay;
            super::super::update(&mut w, s);
            assert!(!w.environment.flashlight_on);
            assert_eq!(w.save.item_toggles, crate::environment::FLASHLIGHT_OFF);
            w.environment.flashlight_on = true;
            w.environment.no_flashlight = false;
            super::super::update(&mut w, s);
            assert!(w.environment.flashlight_on);
        });
    }

    /// In the light a normal drop is four passes, in the order the game draws them: blood_shape fogged Add marked
    /// Once, blood_shape fogged Subtract, blood_0 lit Subtract, blood_shape fogged Add, the last three Raise; their
    /// colours the translation's fog colours at the drop's depth and shade, at two depths and ages.
    #[test]
    fn a_drop_in_the_light() {
        // Depth 512 (fog 64 << 4), age 0 (shade 255): fogged 3/4 toward black, lit 255 then 1024 toward black.
        // Depth 256 (fog 32 << 4), age 1308 (shade 191): fogged 7/8 toward black, lit 191 then 512 toward black.
        for (z, age, fogged, lit) in [(512, 0, rgb3(50, 25, 10), 191), (256, 1308, rgb3(25, 12, 5), 167)] {
            let mut w = world();
            let i = drop_at(&mut w, z, 0, age);
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            assert!(matches!(w.effects.slots.list[i], Slot::Drop(_)));
            assert_eq!(
                passes(&w),
                [
                    pass_of(BLOOD_SHAPE, Blend::Add, fogged, Mark::Once),
                    pass_of(BLOOD_SHAPE, Blend::Subtract, fogged, Mark::Raise),
                    pass_of("blood_0", Blend::Subtract, [lit; 3], Mark::Raise),
                    pass_of(BLOOD_SHAPE, Blend::Add, fogged, Mark::Raise),
                ]
            );
        }
        // The green option: blood_5 in the lit colour packed (green and blue down 4) opaque, then blood_shape fogged
        // Add; shade 64: lit 64, then 1024 toward black: 48.
        let mut w = world();
        w.options.blood_colour = GREEN;
        let i = drop_at(&mut w, 512, 0, 0);
        drop_of(&mut w, i).palette = 5;
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        assert_eq!(
            passes(&w),
            [pass_of("blood_5", Blend::Opaque, rgb3(48, 3, 3), Mark::Raise), pass_of(BLOOD_SHAPE, Blend::Add, rgb3(50, 25, 10), Mark::Raise)]
        );
    }

    /// A drop's texture places: its cell's column from u 64, its age's row; mirrored by the cell's row (cell 8: across);
    /// in the light the first corner's two edges read the other way round.
    #[test]
    fn a_drops_places() {
        let places = |light: bool| {
            let mut w = world();
            if !light {
                set_dark(&mut w);
            }
            drop_at(&mut w, 512, 8, 0);
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            let Shape::Sprite { places, .. } = shape(&w) else { panic!() };
            places
        };
        assert_eq!(places(false), [[95.0, 0.0], [64.0, 0.0], [95.0, 31.0], [64.0, 31.0]]);
        assert_eq!(places(true), [[64.0, 31.0], [64.0, 0.0], [95.0, 31.0], [64.0, 31.0]]);
    }

    /// In the dark a drop is one draw, blood_<p> in its shade, Subtract; green blood in the light's shade there, Add.
    #[test]
    fn a_drop_in_the_dark() {
        let mut w = world();
        set_dark(&mut w);
        let i = drop_at(&mut w, 512, 0, 1308);
        drop_of(&mut w, i).palette = 6;
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        assert_eq!(passes(&w), [pass_of("blood_6", Blend::Subtract, [191; 3], Mark::Raise)]);

        let mut w = world();
        set_dark(&mut w);
        w.options.blood_colour = GREEN;
        w.light.ambient = 40 << 5;
        w.light.max_shade = 128;
        let i = drop_at(&mut w, 512, 0, 0);
        drop_of(&mut w, i).palette = 5;
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        let shade = w.light.shade_at(0, 0, 512 << 4);
        assert_eq!(passes(&w), [pass_of("blood_5", Blend::Add, [shade; 3], Mark::Raise)]);
    }

    /// A settled pool at depth 512 (opacity 128) in the light: blood_shape fogged Subtract, blood_0 lit Subtract,
    /// blood_shape fogged Add, all Raise, a decal on its four corners on the ground; in the dark one pass, blood_0 in
    /// its opacity.
    #[test]
    fn a_pool_in_the_light_and_the_dark() {
        let pool = |w: &mut World| {
            let p = Pool { z: 512 << 4, size: 6, opacity: 0x80, phase: Phase::Settled { time: SPREAD }, ..Pool::default() };
            w.effects.slots.take(Slot::Pool(p))
        };
        let mut w = world();
        pool(&mut w);
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        let fogged = rgb3(50, 25, 10);
        assert_eq!(
            passes(&w),
            [
                pass_of(BLOOD_SHAPE, Blend::Subtract, fogged, Mark::Raise),
                pass_of("blood_0", Blend::Subtract, [96; 3], Mark::Raise),
                pass_of(BLOOD_SHAPE, Blend::Add, fogged, Mark::Raise),
            ]
        );
        let Shape::Decal { corners, places } = shape(&w) else { panic!() };
        // Reach 6 << 5 = 192 (4096ths) round its place 2 m ahead, in the order left far, right far, left near, right
        // near.
        let m = |c: i32| c as f32 / 4096.0;
        assert_eq!(corners, [[m(-192), 0.0, m(8384)], [m(192), 0.0, m(8384)], [m(-192), 0.0, m(8000)], [m(192), 0.0, m(8000)]]);
        assert_eq!(places, [[32.0, 224.0], [63.0, 224.0], [32.0, 255.0], [63.0, 255.0]]);

        let mut w = world();
        set_dark(&mut w);
        pool(&mut w);
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        assert_eq!(passes(&w), [pass_of("blood_0", Blend::Subtract, [128; 3], Mark::Raise)]);
    }

    /// A settled pool in the rain fades to an eighth (opacity 32) over 50 seconds and keeps that once the rain stops; a
    /// fading pool loses 8/204 of its opacity per time unit gone, then ends after 0.8 seconds.
    #[test]
    fn a_pool_in_the_rain_and_fading_away() {
        let shade = |w: &World| passes(w).last().map(|l| (l.2[0] * 128.0).round() as u8);
        let mut w = world();
        set_dark(&mut w);
        w.clock.delta_time = 136;
        w.weather.raining = true;
        let p = Pool { z: 512 << 4, size: 6, opacity: 0x80, phase: Phase::Settled { time: SPREAD }, ..Pool::default() };
        let i = w.effects.slots.take(Slot::Pool(p));
        for _ in 0..1500 {
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            assert_eq!(w.effects.blood.looks[i], Some(SPREAD as i32));
        }
        assert_eq!(pool_of(&mut w, i).phase, Phase::Settled { time: 50 * 4096 });
        assert_eq!((pool_of(&mut w, i).opacity, shade(&w)), (32, Some(32)));
        w.weather.raining = false;
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        assert_eq!(shade(&w), Some(32));

        let mut w = world();
        set_dark(&mut w);
        w.clock.delta_time = 136;
        let p = Pool { z: 512 << 4, size: 6, opacity: 0x80, phase: Phase::Fading { time: 0 }, ..Pool::default() };
        let i = w.effects.slots.take(Slot::Pool(p));
        let mut frames = 0;
        loop {
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            if w.effects.slots.list[i] == Slot::Free {
                assert_eq!(shade(&w), None);
                break;
            }
            assert_eq!(shade(&w), Some((128 - 136 * frames * 8 / 204).max(0) as u8));
            frames += 1;
        }
        assert_eq!((frames, w.effects.slots.list[i]), (24, Slot::Free));
    }

    /// A pool falls to the ground and lands where the ground around takes it, then spreads for 0.8 seconds and settles;
    /// a fading pool ends; the frame frees the list's entry of an ended pool.
    #[test]
    fn a_pool_lands_spreads_and_settles() {
        let mut w = world();
        w.clock.gravity = 4096;
        w.clock.delta_time = 136;
        spill_on(&mut w, Who::Harry, [0, 4096, 2048], 2, 1, &mut level);
        let i = w.effects.slots.list.iter().position(|s| matches!(s, Slot::Pool(_))).unwrap();
        let mut frames = 0;
        while matches!(pool_of(&mut w, i).phase, Phase::Falling { .. }) {
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            frames += 1;
            assert!(frames < 100);
        }
        assert_eq!(pool_of(&mut w, i).y, 4096 + 1024);
        assert_eq!(w.effects.blood.holders[0].flags & 2, 0, "landed: no falling pool held");
        let mut spreading = 0;
        while matches!(pool_of(&mut w, i).phase, Phase::Spreading { .. }) {
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
            spreading += 1;
        }
        assert!((23..=25).contains(&spreading), "{spreading} frames spreading");
        let p = *pool_of(&mut w, i);
        assert_eq!((p.phase, p.opacity), (Phase::Settled { time: SPREAD }, 0x80));
        pool_of(&mut w, i).phase = Phase::Fading { time: 0 };
        for _ in 0..25 {
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut level);
        }
        assert_eq!(w.effects.slots.list[i], Slot::Free);
        assert!(w.effects.blood.pools.iter().all(|&p| p == -1));
    }

    /// A drop's passes keep their ids from step to step (the slot and the pass), each pass its own; a pool's the same
    /// way; a step whose rules did not run the blood hands none over.
    #[test]
    fn passes_keep_their_ids() {
        let mut w = world();
        let i = drop_at(&mut w, 512, 0, 0);
        let p = Pool { z: 512 << 4, size: 6, opacity: 0x80, phase: Phase::Settled { time: SPREAD }, ..Pool::default() };
        let j = w.effects.slots.take(Slot::Pool(p));
        let ids = |w: &World| items(w).iter().map(|i| i.id).collect::<Vec<_>>();
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        let first = ids(&w);
        let want: Vec<Id> = (0..4).map(|k| pass_id(i, k)).chain((0..3).map(|k| pass_id(j, k))).collect();
        assert_eq!(first, want);
        let f = begin(&mut w);
        step_on(&mut w, &f, &mut level);
        assert_eq!(ids(&w), first);
        // The next step's tick, its rules not run: nothing.
        w.clock.ticks += 1;
        assert!(items(&w).is_empty());
    }

    /// The trace: 1,500 steps of spills of every amount and blood kind (Harry; characters, the Split Head and the
    /// Floatstinger among them; a place with no character), the green option on and off, holders running out, ground
    /// that takes no pool and ground too far below, pools landing, spreading, settling, giving way and fading, rain
    /// and the dark on and off, Harry and the camera moving. It takes all 24 holders and fills the pool list's 150.
    /// Each step `see` reads the World after the blood's rules.
    fn trace(mut see: impl FnMut(&World, &Frame)) {
        let mut w = world();
        w.clock.gravity = 4096;
        w.clock.delta_time = 136;
        for (k, kind) in [3, 14, 15, 5, 7, 0, 9, 11].into_iter().enumerate() {
            let mut c = crate::chars::Character::default();
            c.kind = kind;
            c.position = [k as i32 * 3000 - 9000, -2048 * k as i32, 6000 + k as i32 * 1500];
            c.shape.box_x = 40 * k as i16;
            c.shape.eyes = -5000;
            w.chars.list.push(c);
        }
        // Ground: below the spills, kinds that take no pool in bands, ground above the point in one band, far below in
        // another.
        let mut ground = |_: &mut World, x: i32, z: i32| {
            let band = ((x >> 11) ^ (z >> 12)) & 7;
            let kind = match band {
                0 => GROUND_DEFAULT as i8,
                1 => 7,
                2 => GROUND_NONE as i8,
                _ => 1,
            };
            let height = match band {
                3 => -6000,
                4 => 9000,
                _ => 1024 + (x & 0x3FF),
            };
            Surface { height, kind, ..Surface::default() }
        };
        for frame in 0..1500i32 {
            w.options.blood_colour = if (frame / 300) % 3 == 2 { GREEN } else { (frame / 450) as u8 % 3 };
            w.weather.raining = (frame / 200) % 2 == 1;
            w.environment.current.preset.flags = if (frame / 350) % 2 == 1 { DARK } else { 0 };
            w.harry.position = [(frame * 37) % 8192 - 4096, -((frame * 13) % 3000), (frame * 23) % 6000 - 3000];
            let cam = [(frame % 64) - 32, (frame % 16) - 8, (frame % 32) - 16];
            w.view.set_camera(Transform { rotation: ONE, translation: cam });
            w.clock.delta_time = if frame % 5 == 0 { 272 } else { 136 };
            if frame % 3 == 0 {
                let n = frame / 3;
                let amount = n % 11;
                let kind = n % 17;
                let who = match n % 13 {
                    0..=4 => Who::Harry,
                    k => Who::Character(k as usize - 5),
                };
                let at = [(n * 911) % 4000 - 2000, -((n * 97) % 2048), 3000 + (n * 577) % 9000];
                spill_on(&mut w, who, at, amount, kind, &mut ground);
            }
            w.clock.ticks = w.clock.ticks.wrapping_add(1);
            let f = begin(&mut w);
            step_on(&mut w, &f, &mut ground);
            see(&w, &f);
        }
    }

    /// The rule half of the trace, every outcome as before the drawing was taken out of the rules: each step's holder
    /// moves, the holders, the slots, the pool list and the random seed go into one fingerprint (taken on the code
    /// that drew as it ran, its draws left out).
    #[test]
    fn a_long_trace_as_before() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        trace(|w, f| {
            format!("{:?}", f.moved).hash(&mut hasher);
            format!("{:?}", w.effects.blood.holders).hash(&mut hasher);
            format!("{:?}", w.effects.slots.list).hash(&mut hasher);
            w.effects.blood.pools.hash(&mut hasher);
            w.random.seed.hash(&mut hasher);
        });
        assert_eq!(hasher.finish(), RULE_TRACE);
    }

    /// The hand-over half of the trace: each step's items (ids, shapes, pictures, colours, blends, marks) into one
    /// fingerprint, and how many there were.
    #[test]
    fn a_long_trace_handed_over() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        let mut count = 0usize;
        trace(|w, _| {
            let items = items(w);
            count += items.len();
            format!("{items:?}").hash(&mut hasher);
        });
        assert_eq!((count, hasher.finish()), HANDED_TRACE);
    }

    /// The rule half's fingerprint: the same from the code that drew as it ran (its draws left out) and from the rules
    /// split from the drawing.
    const RULE_TRACE: u64 = 0xee1d_647d_b0f3_01dc;
    /// The hand-over half's (pictures by their record names, `pictures3d/<name>`; drops nearer by their own bias, pools
    /// where they lie; each with no fixed place in the order, `Item::ordered_at`): 363,344 items over the 1,500 steps
    /// (the original linked 354,196 draws; the hand-over also hands over what the console's screen guard and the drop's
    /// nearest test left out, the renderer clipping it). (Nov 11: an item names its picture's layer; with that field left
    /// out of the print the fingerprint is the one before, 0x159f_1c35_7a3a_c96e. Nov 14: the pools no longer drawn
    /// 1/8 m nearer, 0xbd76_394e_d267_8504 before; then each drop nearer by its own bias, not 1/8 m for all,
    /// 0xb461_fc63_f16d_99d6 before. Nov 15: an item says whether it is a flame; with that field left out of the print
    /// the fingerprint is the one before, 0x1f06_eea2_9d6f_a30b. Nov 15: an item says whether it is a light (HDR's);
    /// with that field left out of the print the fingerprint is the one before, 0x9d25_a387_692f_0f44. Nov 16: an item
    /// may carry its own place in the order (`ordered_nearer`); with that field left out of the print the fingerprint is
    /// the one before, 0xd4bc_c0cd_079b_510a.)
    const HANDED_TRACE: (usize, u64) = (363_344, 0x00fd_6315_4926_ed0b);
}
