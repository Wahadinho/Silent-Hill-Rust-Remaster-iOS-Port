// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The world objects a place shows, as data (facts: Version 1's world/objects.rs and each place's `init_world_objects`
//! and `update_world_objects`): one rule, each place's table of what it shows, where and under which flags kept in its
//! own module. The hand-over half is `map::add_object`'s and `map::objects::hand_over`'s, apart from this rule half.
//!
//! An object's models are named once as the place is entered, then added each frame it shows. What decides that is the
//! 40 m cell Harry stands in, or the chunk he stands in, and a pair of story flags. The drawing goes farther (decision
//! FARTHER, `drawn_from`): outdoors an object is drawn from the cells beside its own too, while the ground it lies on is
//! drawn; the places' rules keep their own cells.

use crate::maths::Vector;
use crate::{World, events, map};

/// The size of a map chunk, 40 metres (4096ths).
const CHUNK: i32 = 40 * 4096;

/// Whether Harry's coordinate `harry` (x or z) is in a chunk (the game's rule of a pair of chunk numbers): its 40 m count
/// plus the offset of its side equals that side's chunk (the positive side from `positive_offset`, the negative, 0
/// included, from `negative_offset`).
pub fn in_chunk(harry: i32, positive_offset: i32, positive_chunk: i32, negative_offset: i32, negative_chunk: i32) -> bool {
    let n = harry / CHUNK;
    (harry > 0 && n + positive_offset == positive_chunk) || (harry <= 0 && n + negative_offset == negative_chunk)
}

/// The 40 m grid cell Harry is in, as the game numbers them: x + z * 256, each counted from 16 or so.
pub fn harry_cell(w: &World) -> i32 {
    let [x, _, z] = w.harry.position;
    let cx = x / CHUNK + if x > 0 { 17 } else { 15 };
    let cz = z / CHUNK + if z > 0 { 17 } else { 15 };
    cx + (cz << 8)
}

/// Whether a thing at `at` that a place's code draws while Harry stands where `gate` says (`gate(x, z)`, of Harry's x
/// and z: the 40 m cells or chunks it is drawn from) is drawn this frame (decision FARTHER): where Harry stands now (the
/// game's rule), or, outdoors, while Harry stands in a cell beside one of those (his place 40 m over on either axis or
/// both) and the thing is within the farther drawing's reach, the ground it lies on drawn (map `within_farther_reach`).
/// Only the drawing asks it: the place's rules (flags, sounds, collision, light) keep the game's own cells.
pub fn drawn_from(w: &World, at: Vector, gate: impl Fn(i32, i32) -> bool) -> bool {
    let [x, _, z] = w.harry.position;
    if gate(x, z) {
        return true;
    }
    if !w.map.chunks.within_farther_reach(at[0], at[2], w.light.seen()) {
        return false;
    }
    (-1..=1).any(|dz: i32| (-1..=1).any(|dx: i32| gate(x.wrapping_add(dx.wrapping_mul(CHUNK)), z.wrapping_add(dz.wrapping_mul(CHUNK)))))
}

/// A place's rule for `drawn_from`: Harry in the chunks given for x and z (each the game's four numbers, `in_chunk`).
pub fn in_chunks_at(x: (i32, i32, i32, i32), z: (i32, i32, i32, i32)) -> impl Fn(i32, i32) -> bool {
    move |hx, hz| in_chunk(hx, x.0, x.1, x.2, x.3) && in_chunk(hz, z.0, z.1, z.2, z.3)
}

/// A place's rule for `drawn_from`: Harry in one of `cells`.
pub fn in_cells(cells: &[i32]) -> impl Fn(i32, i32) -> bool + '_ {
    move |x, z| cells.contains(&cell_at(x, z))
}

/// The 40 m grid cell of the place (`x`, `z`), as `harry_cell` numbers Harry's.
pub fn cell_at(x: i32, z: i32) -> i32 {
    let cx = x / CHUNK + if x > 0 { 17 } else { 15 };
    let cz = z / CHUNK + if z > 0 { 17 } else { 15 };
    cx + (cz << 8)
}

/// Cell (`x`, `z`), as `harry_cell` numbers it.
pub const fn cell(x: i32, z: i32) -> i32 {
    x + (z << 8)
}

/// One object a place shows by flags and where Harry stands: its model's name, where it stands and how it is turned, the
/// cells it is added from (empty: every cell), the flag it needs set (0: none) and the flag that hides it (0: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByFlag {
    pub name: &'static str,
    pub at: Vector,
    pub turn: [i16; 3],
    pub cells: &'static [i32],
    pub needs: i32,
    pub hidden_by: i32,
}

/// The models of `table` named, as the place is entered: their numbers among the world objects' models, in the table's
/// order (`show_by_flag` reads them).
pub fn name_models(w: &mut World, table: &[ByFlag]) -> Vec<usize> {
    table.iter().map(|o| map::set_model_name(w, o.name)).collect()
}

/// The rows of `table` shown from Harry's cell (`drawn_from`: outdoors from the cells beside too), their flags allowing
/// them, by number in the table.
pub fn shown_by_flag(w: &World, table: &[ByFlag]) -> Vec<usize> {
    let shows = |o: &ByFlag| {
        (o.cells.is_empty() || drawn_from(w, o.at, |x, z| o.cells.contains(&cell_at(x, z))))
            && (o.needs == 0 || events::story_flag(w, o.needs))
            && (o.hidden_by == 0 || !events::story_flag(w, o.hidden_by))
    };
    table.iter().enumerate().filter(|(_, o)| shows(o)).map(|(i, _)| i).collect()
}

/// Each object of `table` (models `models` from `name_models`) shown from Harry's cell, its flags allowing it, added
/// this frame.
pub fn show_by_flag(w: &mut World, models: &[usize], table: &[ByFlag]) {
    for i in shown_by_flag(w, table) {
        if let Some(&model) = models.get(i) {
            map::add_object(w, model, table[i].at, table[i].turn);
        }
    }
}

/// A pick-up lying in a chunk (`x` and `z`: the pair of chunk numbers `in_chunk` takes, offsets first), its flag, which
/// common model it is and its place and turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyingPickup {
    pub x: (i32, i32, i32, i32),
    pub z: (i32, i32, i32, i32),
    pub taken: i32,
    pub model: usize,
    pub at: Vector,
    pub turn: [i16; 3],
}

/// Each pick-up of `table` shown from Harry's chunk (`drawn_from`: outdoors from the chunks beside too), not taken,
/// added this frame (`common` the numbers of the common models).
pub fn show_pickups(w: &mut World, common: &[usize], table: &[LyingPickup]) {
    for (row, p) in table.iter().enumerate() {
        let gate = |x: i32, z: i32| in_chunk(x, p.x.0, p.x.1, p.x.2, p.x.3) && in_chunk(z, p.z.0, p.z.1, p.z.2, p.z.3);
        if drawn_from(w, p.at, gate) && !events::story_flag(w, p.taken) {
            map::add_one_of(w, common[p.model], row, p.at, p.turn);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::{map0_s00, world};

    /// The cell's numbering: x and z each counted 40 m a step, the negative side from 15, the positive from 17.
    #[test]
    fn cells() {
        let mut w = world(map0_s00());
        w.harry.position = [-45 * 4096, 0, 45 * 4096];
        assert_eq!(harry_cell(&w), cell(14, 18));
        w.harry.position = [0, 0, -1];
        assert_eq!(harry_cell(&w), cell(15, 15));
    }

    /// A chunk by the game's rule of offsets: 0 counts as the negative side; a value on the side named `-1` matches none.
    #[test]
    fn chunks() {
        assert!(in_chunk(5 * 4096, 0, 0, -1, 1) && !in_chunk(45 * 4096, 0, 0, -1, 1));
        assert!(in_chunk(-5 * 4096, 1, -1, -1, -1) && !in_chunk(0, 1, 7, -1, 7));
    }

    /// An object is added only in its cell while its needed flag is set and its hiding flag clear.
    #[test]
    fn flags_and_cells() {
        const TABLE: [ByFlag; 2] = [
            ByFlag { name: "A", at: [0, 0, 0], turn: [0; 3], cells: &[cell(15, 15)], needs: 0, hidden_by: 50 },
            ByFlag { name: "B", at: [0, 0, 4096], turn: [0; 3], cells: &[], needs: 51, hidden_by: 0 },
        ];
        let mut w = world(map0_s00());
        w.harry.position = [0, 0, -1];
        assert_eq!(name_models(&mut w, &TABLE).len(), 2);
        assert_eq!(shown_by_flag(&w, &TABLE), [0]);
        events::set_story_flag(&mut w, 50);
        assert_eq!(shown_by_flag(&w, &TABLE), Vec::<usize>::new());
        events::set_story_flag(&mut w, 51);
        assert_eq!(shown_by_flag(&w, &TABLE), [1]);
        w.harry.position = [45 * 4096, 0, 45 * 4096];
        assert_eq!(shown_by_flag(&w, &TABLE), [1]);
    }
}
