// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Converts the map chunks (decisions SCENE, NOCAP): every IPD file of the file table (a map chunk) into the record
//! `chunks/<NAME>` (game::records::chunks::Chunk), and the list of them in the table's order into `chunks/chunks`.
//!
//! An IPD file, as the translation reads it (world/ipd.rs:44-133, physics/mod.rs:425-650): the kind byte 20 first; at
//! 2 and 3 the chunk place (signed bytes); at 8, 9 and 10 the counts of its models, model groups and drawn-order
//! entries; at 4 where its own model library is (a model file as convert-models reads it, its places from its own
//! start, translation world/ipd.rs:356, :570); at 20, 24 and 80 where its models (16 bytes each: in the global
//! library at 0, the name's 8 characters at 4), groups (24 bytes each: counts of instances, glows and areas at 0-2, the box's min x, max x, min z, max z at 4,
//! where its instances, glows and areas are at 12, 16 and 20) and drawn-order entries (one byte each: a group) are;
//! at 28 each of the 5 x 5 cells' run of the drawn order (its first entry and its count, cell (x, z) at z * 10 + x * 2).
//! An instance is 36 bytes: its model number, its rotation (9 halfwords, row by row, then 2 unused bytes) and its
//! position (3 words). A glow or an area is 4 halfwords (a glow: x, y, z, its kind the low byte of the fourth).
//!
//! The collision block at 84 (its places from its own start): its place at 0 and 4; counts of split corners, surfaces,
//! edges and posts at 8-11; where they are at 12, 16, 20 and 24; the cell size at 28, the cells across and deep at 30
//! and 31; where the cells' runs are at 32 (two halfwords each: the first element and the first surface, one more run
//! than cells, the next run's first its end); the element and surface entries' counts at 36 and 38 and where they are
//! at 40 and 44 (one byte each). A corner is 3 halfwords (x, y, z). A surface is 12 bytes: x, its height, z, a
//! halfword of bits (ground kind 0-4, no height 5-7, contact slot 8-10, flag bit 11-14), its tilts along x and z. An
//! edge is 10 bytes: two halfwords each a 14-bit signed direction (x, then z) whose top 2 bits make the flag bit
//! (x's times 4 plus z's), its length, its two corners and its two surfaces (0xFF: none). A post is 10 bytes: a halfword of bits
//! (ground kind 0-4, no height 5-7, flag bit 8-11), x, y, z and its radius.
//!
//! The conversion keeps the game's values and orders exactly; a number pointing past its list is refused, and a model
//! the chunk's own library should hold and does not is refused, so every reference in a record names an entry of it.

use std::path::Path;

use engine::named::{Record, write_record};
use game::records::chunks::{
    Area, Cell, Chunk, ChunkFile, Chunks, Collision, CollisionCell, Corner, Edge, Entry, Glow, Group, Instance, LIST,
    ModelUse, Numbers, Post, Surface,
};

use crate::Disc;

/// The IPD files' first byte.
const KIND: u8 = 20;
/// The cells a chunk's drawn order is split into, along each side.
const CELLS: usize = 5;
/// Where the collision block starts.
const COLLISION: usize = 84;

/// The bytes of one file, read by place, every read checked.
struct Bytes<'a> {
    name: &'a str,
    bytes: &'a [u8],
}

impl Bytes<'_> {
    fn get<const N: usize>(&self, at: usize) -> Result<[u8; N], String> {
        self.bytes
            .get(at..at + N)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| format!("chunk {}: {N} bytes at {at} past its {} bytes", self.name, self.bytes.len()))
    }
    fn u8(&self, at: usize) -> Result<u8, String> {
        Ok(self.get::<1>(at)?[0])
    }
    fn i8(&self, at: usize) -> Result<i8, String> {
        Ok(self.u8(at)? as i8)
    }
    fn u16(&self, at: usize) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.get(at)?))
    }
    fn i16(&self, at: usize) -> Result<i16, String> {
        Ok(self.u16(at)? as i16)
    }
    fn u32(&self, at: usize) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.get(at)?))
    }
    fn i32(&self, at: usize) -> Result<i32, String> {
        Ok(self.u32(at)? as i32)
    }
    fn slice(&self, at: usize, n: usize) -> Result<Vec<u8>, String> {
        self.bytes
            .get(at..at + n)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| format!("chunk {}: {n} bytes at {at} past its {} bytes", self.name, self.bytes.len()))
    }
    /// `count` entries of `size` bytes from `at`, each read by `read` from its start.
    fn list<T>(&self, at: usize, count: usize, size: usize, read: impl Fn(usize) -> Result<T, String>) -> Result<Vec<T>, String> {
        (0..count).map(|i| read(at + i * size)).collect()
    }
    fn refuse(&self, what: String) -> String {
        format!("chunk {}: {what}", self.name)
    }
}

/// A 14-bit signed number from a halfword's low bits.
fn signed14(v: u16) -> i16 {
    ((v << 2) as i16) >> 2
}

/// The chunk `name` from its file's bytes.
pub(crate) fn chunk(name: &str, bytes: &[u8]) -> Result<Chunk, String> {
    let b = Bytes { name, bytes };
    if b.u8(0)? != KIND {
        return Err(b.refuse(format!("first byte {}, not an IPD file", b.u8(0)?)));
    }
    let (model_count, group_count, order_count) = (b.u8(8)? as usize, b.u8(9)? as usize, b.u8(10)? as usize);
    let (models_at, groups_at, order_at) = (b.u32(20)? as usize, b.u32(24)? as usize, b.u32(80)? as usize);

    let models = b.list(models_at, model_count, 16, |at| {
        let raw = b.get::<8>(at + 4)?;
        let end = raw.iter().position(|&c| c == 0).unwrap_or(8);
        if raw[end..].iter().any(|&c| c != 0) || !raw[..end].is_ascii() {
            return Err(b.refuse(format!("a model name {raw:?} that is no text")));
        }
        Ok(ModelUse { name: String::from_utf8_lossy(&raw[..end]).into_owned(), global: b.u8(at)? != 0 })
    })?;

    // Its own model library, read by convert-models' reader on the bytes from its place (decision CHUNKLIB).
    let library_at = b.u32(4)? as usize;
    let library = bytes
        .get(library_at..)
        .ok_or_else(|| b.refuse(format!("its model library at {library_at} past its {} bytes", bytes.len())))
        .and_then(|lib| crate::models::library(lib).map_err(|e| b.refuse(format!("its model library: {e}"))))?;
    if let Some(m) = models.iter().find(|m| !m.global && library.model(&m.name).is_none()) {
        return Err(b.refuse(format!("model {} not in its own library", m.name)));
    }

    let groups = b.list(groups_at, group_count, 24, |at| {
        let (instances_at, glows_at, areas_at) = (b.u32(at + 12)? as usize, b.u32(at + 16)? as usize, b.u32(at + 20)? as usize);
        let instances = b.list(instances_at, b.u8(at)? as usize, 36, |at| {
            let model = b.u32(at)?;
            if model as usize >= model_count {
                return Err(b.refuse(format!("an instance of model {model} of {model_count}")));
            }
            let mut rotation = [0i16; 9];
            for (i, r) in rotation.iter_mut().enumerate() {
                *r = b.i16(at + 4 + i * 2)?;
            }
            let position = [b.i32(at + 24)?, b.i32(at + 28)?, b.i32(at + 32)?];
            Ok(Instance { model, rotation, position })
        })?;
        let glows = b.list(glows_at, b.u8(at + 1)? as usize, 8, |at| {
            Ok(Glow { x: b.i16(at)?, y: b.i16(at + 2)?, z: b.i16(at + 4)?, kind: b.i8(at + 6)? })
        })?;
        let areas = b.list(areas_at, b.u8(at + 2)? as usize, 8, |at| {
            Ok(Area { min_x: b.i16(at)?, max_x: b.i16(at + 2)?, min_z: b.i16(at + 4)?, max_z: b.i16(at + 6)? })
        })?;
        Ok(Group {
            instances,
            glows,
            areas,
            min_x: b.i16(at + 4)?,
            max_x: b.i16(at + 6)?,
            min_z: b.i16(at + 8)?,
            max_z: b.i16(at + 10)?,
        })
    })?;

    let order = b.slice(order_at, order_count)?;
    let mut cells = Vec::with_capacity(CELLS * CELLS);
    for i in 0..CELLS * CELLS {
        let (first, count) = (b.u8(28 + i * 2)? as usize, b.u8(29 + i * 2)? as usize);
        let run = order
            .get(first..first + count)
            .ok_or_else(|| b.refuse(format!("cell {i}'s run {first}+{count} past its {order_count} drawn-order entries")))?;
        if let Some(&g) = run.iter().find(|&&g| g as usize >= group_count) {
            return Err(b.refuse(format!("cell {i} draws group {g} of {group_count}")));
        }
        cells.push(Cell { groups: Numbers(run.iter().map(|&g| u32::from(g)).collect()) });
    }

    Ok(Chunk { file_x: b.i8(2)?, file_z: b.i8(3)?, models, library, groups, cells, collision: collision(&b)? })
}

/// The chunk's collision block.
fn collision(b: &Bytes) -> Result<Collision, String> {
    let c = COLLISION;
    let at = |field: usize| -> Result<usize, String> { Ok(c + b.u32(c + field)? as usize) };
    let [corner_count, surface_count, edge_count, post_count] = b.get::<4>(c + 8)?.map(|n| n as usize);
    let corners = b.list(at(12)?, corner_count, 6, |at| Ok(Corner { x: b.i16(at)?, y: b.i16(at + 2)?, z: b.i16(at + 4)? }))?;
    let surfaces = b.list(at(16)?, surface_count, 12, |at| {
        let bits = b.u16(at + 6)?;
        Ok(Surface {
            x: b.i16(at)?,
            height: b.i16(at + 2)?,
            z: b.i16(at + 4)?,
            tilt_x: b.i16(at + 8)?,
            tilt_z: b.i16(at + 10)?,
            ground: (bits & 0x1F) as u8,
            no_height: (bits >> 5 & 7) as u8,
            slot: (bits >> 8 & 7) as u8,
            flag_bit: (bits >> 11 & 0xF) as u8,
        })
    })?;
    // A side's surface in the file: its number, or the file's 0xFF for no surface.
    let side = |at: usize| -> Result<Entry, String> {
        match b.u8(at)? {
            0xFF => Ok(Entry(None)),
            s if (s as usize) < surface_count => Ok(Entry(Some(u32::from(s)))),
            s => Err(b.refuse(format!("an edge beside surface {s} of {surface_count}"))),
        }
    };
    let edges = b.list(at(20)?, edge_count, 10, |at| {
        let (x, z) = (b.u16(at)?, b.u16(at + 2)?);
        let (corner0, corner1) = (b.u8(at + 6)? as usize, b.u8(at + 7)? as usize);
        if corner0 >= corner_count || corner1 >= corner_count {
            return Err(b.refuse(format!("an edge from corner {corner0} to {corner1} of {corner_count}")));
        }
        // The game divides by an edge's length (where along it a mover is).
        let length = b.i16(at + 4)?;
        if length <= 0 {
            return Err(b.refuse(format!("an edge of length {length}")));
        }
        Ok(Edge {
            dir_x: signed14(x),
            dir_z: signed14(z),
            length,
            flag_bit: ((x >> 14) * 4 + (z >> 14)) as u8,
            corner0: corner0 as u32,
            corner1: corner1 as u32,
            surface0: side(at + 8)?,
            surface1: side(at + 9)?,
        })
    })?;
    let posts = b.list(at(24)?, post_count, 10, |at| {
        let bits = b.u16(at)?;
        Ok(Post {
            ground: (bits & 0x1F) as u8,
            no_height: (bits >> 5 & 7) as u8,
            flag_bit: (bits >> 8 & 0xF) as u8,
            x: b.i16(at + 2)?,
            y: b.i16(at + 4)?,
            z: b.i16(at + 6)?,
            radius: b.i16(at + 8)?,
        })
    })?;

    let (cells_x, cells_z) = (u32::from(b.u8(c + 30)?), u32::from(b.u8(c + 31)?));
    let cell_count = cells_x as usize * cells_z as usize;
    // The game divides places by the cell size (which cell they are in); a chunk without a grid has none.
    let cell_size = b.i16(c + 28)?;
    if cell_count > 0 && cell_size <= 0 {
        return Err(b.refuse(format!("a grid of {cells_x} x {cells_z} cells {cell_size} a side")));
    }
    let mut cells = Vec::with_capacity(cell_count);
    if cell_count > 0 {
        let element_list = b.slice(at(40)?, b.u16(c + 36)? as usize)?;
        let surface_list = b.slice(at(44)?, b.u16(c + 38)? as usize)?;
        let runs = b.list(at(32)?, cell_count + 1, 4, |at| Ok((b.i16(at)? as i32, b.i16(at + 2)? as i32)))?;
        // A run from its first entry to the next run's (none when that is not past it).
        let run = |list: &[u8], first: i32, end: i32, what: &str| -> Result<Vec<u8>, String> {
            if end <= first {
                return Ok(Vec::new());
            }
            list.get(first as usize..end as usize)
                .filter(|_| first >= 0)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| b.refuse(format!("a collision cell's {what} {first}..{end} past its {}", list.len())))
        };
        for w in runs.windows(2) {
            let elements = run(&element_list, w[0].0, w[1].0, "elements")?;
            let surfaces = run(&surface_list, w[0].1, w[1].1, "surfaces")?;
            if let Some(&e) = elements.iter().find(|&&e| e as usize >= edge_count + post_count) {
                return Err(b.refuse(format!("a collision cell with element {e} of {}", edge_count + post_count)));
            }
            if let Some(&s) = surfaces.iter().find(|&&s| s as usize >= surface_count) {
                return Err(b.refuse(format!("a collision cell with surface {s} of {surface_count}")));
            }
            let numbers = |list: Vec<u8>| Numbers(list.into_iter().map(u32::from).collect());
            cells.push(CollisionCell { elements: numbers(elements), surfaces: numbers(surfaces) });
        }
    }

    Ok(Collision {
        x: b.i32(c)?,
        z: b.i32(c + 4)?,
        corners,
        surfaces,
        edges,
        posts,
        cell_size,
        cells_x,
        cells_z,
        cells,
    })
}

/// Every chunk of the file table, in its order: (its file, its name, the chunk).
pub(crate) fn chunks(disc: &Disc) -> impl Iterator<Item = Result<(ChunkFile, Chunk), String>> + '_ {
    disc.state.table.iter().enumerate().filter_map(|(n, e)| {
        let path = e.path();
        if !path.ends_with(".IPD") {
            return None;
        }
        Some((|| {
            let bytes = disc.file(&path)?;
            Ok((ChunkFile { name: e.name.clone(), file: n as u32 }, chunk(&e.name, &bytes)?))
        })())
    })
}

pub(crate) fn convert(disc: &Disc, data: &Path) -> Result<(), String> {
    let mut list = Chunks::default();
    for item in chunks(disc) {
        let (file, mut chunk) = item?;
        disc.source(format!("{}/{}", Chunk::KIND, file.name), &disc.state.table[file.file as usize].path());
        write_record(data, &file.name, &mut chunk).map_err(|e| format!("chunk {}'s record: {e}", file.name))?;
        list.chunks.push(file);
    }
    write_record(data, LIST, &mut list).map_err(|e| format!("the chunks' list record: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::test_disc;
    use engine::named::read_record;

    /// Every chunk of the player's disc converts; map0_s00's chunk at its start (THRFF03, the town's grid place
    /// (-1, 3), Harry's start at x -40 m, z 127 m) has its counts; a record reads back as written.
    #[test]
    fn chunks_of_the_disc() {
        let all = chunks(test_disc()).unwrap();
        assert!(all.len() > 400, "{} chunks", all.len());
        let names: std::collections::HashSet<_> = all.iter().map(|(f, _)| f.name.as_str()).collect();
        assert_eq!(names.len(), all.len(), "chunk names are unique");
        let (file, c) = all.iter().find(|(f, _)| f.name == "THRFF03").unwrap();
        assert_eq!((c.file_x, c.file_z), (-1, 3));
        assert_eq!(game::records::chunks::grid_place(&file.name, "THR"), Some((-1, 3)));
        assert_eq!((c.models.len(), c.groups.len()), (18, 16));
        assert_eq!(c.groups.iter().map(|g| g.instances.len()).sum::<usize>(), 28);
        assert_eq!(c.groups.iter().map(|g| g.glows.len()).sum::<usize>(), 3);
        assert_eq!(c.cells.len(), 25);
        let runs: Vec<usize> = c.cells.iter().map(|cell| cell.groups.len()).collect();
        assert_eq!(runs, [4, 6, 6, 6, 4, 4, 6, 7, 8, 6, 2, 3, 5, 7, 6, 0, 0, 3, 6, 6, 0, 0, 2, 4, 4]);
        // Its own library (decision CHUNKLIB): 5 materials by name, 9 models drawn in their order; the models its
        // uses not global, THR5907 and 5906_5_N among them, each in it with its meshes' counts.
        let lib = &c.library;
        let materials: Vec<&str> = lib.materials.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(materials, ["THR0001F", "THR5901F", "THR0003F", "THR0004F", "THR0002F"]);
        assert_eq!((lib.models.len(), &lib.draw_order[..]), (9, &[0u32, 1, 2, 3, 4, 5, 6, 7, 8][..]));
        let counts = |name: &str| -> Vec<(usize, usize)> {
            lib.model(name).unwrap().meshes.iter().map(|m| (m.primitives.len(), m.corners.len())).collect()
        };
        assert_eq!(counts("THR5907"), [(52, 65), (48, 50), (40, 54)]);
        assert_eq!(counts("5906_5_N"), [(3, 8)]);
        let own: Vec<&str> = c.models.iter().filter(|m| !m.global).map(|m| m.name.as_str()).collect();
        assert_eq!(own.len(), 9);
        assert!(own.iter().all(|n| lib.model(n).is_some()));
        // Every chunk's library has the counts its own bytes give it (at the place at 4).
        for (f, chunk) in &all {
            let b = test_disc().file(&test_disc().state.table[f.file as usize].path()).unwrap();
            let at = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
            let counts = (chunk.library.materials.len(), chunk.library.models.len());
            assert_eq!(counts, (b[at + 3] as usize, b[at + 8] as usize), "{}", f.name);
        }
        let k = &c.collision;
        assert_eq!((k.x, k.z), (-10240, 30720));
        assert_eq!((k.corners.len(), k.surfaces.len(), k.edges.len(), k.posts.len()), (83, 21, 86, 11));
        assert_eq!((k.cell_size, k.cells_x, k.cells_z, k.cells.len()), (512, 20, 20, 400));
        assert_eq!(k.cells.iter().map(|x| x.elements.len()).sum::<usize>(), 314);
        assert_eq!(k.cells.iter().map(|x| x.surfaces.len()).sum::<usize>(), 245);

        let dir = std::env::temp_dir().join(format!("sh-chunks-{}", std::process::id()));
        let mut written = c.clone();
        write_record(&dir, "THRFF03", &mut written).unwrap();
        let back: Chunk = read_record(&dir, "THRFF03").unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(&back, c);
    }

    /// The highest ground of the player's disc, over every chunk: each surface's height at the corners of the cells
    /// that list it (by its tilts), and each post's top. It is 12.6 metres up (THR05FD, THR05FE), so the automatic
    /// camera, which keeps near Harry's top, is never near the 30.9 metres up where the look-up limit would be straight
    /// down (game camera/look.rs `no_limit_straight_down`).
    #[test]
    fn highest_ground() {
        let mut highest = (i32::MAX, String::new());
        for item in chunks(test_disc()) {
            let (file, c) = item.unwrap();
            let k = &c.collision;
            let size = k.cell_size as i32;
            let mut top = k.posts.iter().map(|p| p.y as i32).min().unwrap_or(i32::MAX);
            for (n, cell) in k.cells.iter().enumerate() {
                let (cx, cz) = (n as i32 % k.cells_x as i32, n as i32 / k.cells_x as i32);
                for s in cell.surfaces.iter().map(|&s| &k.surfaces[s as usize]).filter(|s| s.no_height != 1) {
                    for (x, z) in [(cx, cz), (cx + 1, cz), (cx, cz + 1), (cx + 1, cz + 1)] {
                        let along_x = (s.tilt_x as i32 * (x * size - s.x as i32)) >> 12;
                        let along_z = (s.tilt_z as i32 * (z * size - s.z as i32)) >> 12;
                        top = top.min(s.height as i32 + along_x + along_z);
                    }
                }
            }
            if top < highest.0 {
                highest = (top, file.name);
            }
        }
        assert_eq!(highest, (-3226, "THR05FD".to_string()), "1/256 metre, Y down");
    }
}

