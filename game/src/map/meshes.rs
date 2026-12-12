// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The names the world's and the characters' meshes and pictures are asked for by (engine::scene's `MeshName` and
//! `PictureName`), and the ids of what the map and the characters hand over. The engine loads each named record once,
//! off the game's thread; the game never sends a mesh or a picture to the graphics card. The disc reader writes the
//! records under these names, so they stay as they are.
//!
//! The names (`<kind>/<name>`):
//! - `meshes/<library>.<model>`: model number `model` of a model library, `library` the record's name without its
//!   kind (`models/BG-THR_GLB` gives `BG-THR_GLB`; a chunk's own library is named by its chunk, `THRFF03`; an item
//!   model file of the items' folder by its file the same way, `ITEM-IT_001` a map's item set, model n its loadable
//!   item n, `ITEM-UNQ20` a picked-up item's, model 0). Its see-through primitives blend as the game loads the
//!   library: a map's (the global, a chunk's own, the items') add (1); a character kind's its table's blend
//!   (`blend & 3`); an item model file's as each shape names (average on the disc).
//! - `meshes/<library>.<model>.p<palette>`: a character's part drawn in its palette `palette` (not 0).
//! - `meshes/<chunk>`: a chunk whole (a room): every group's instances in the chunk's own space, each model from the
//!   chunk's own library or, marked global, the map kind's global library by name (an instance whose model neither
//!   has is left out), kept apart by the chunk's group numbers.
//! - `pictures3d/<name>`: a picture of the 3D scene, whole, in a palette (records/pictures3d.rs `in_palette`: `<name>`,
//!   `<name>.p<palette>` past palette 0), the glow's `pictures3d/glow`. A part's colour row is its material's layer
//!   in the mesh, never part of a name.
//!
//! The ids (`scene::Id::of(kind, number)`): a room by its chunk's place on the map's grid; a map object by its model's
//! number and its place among that model's objects this step; a glow quad by its chunk's place, its group, its glow
//! and its quad; Harry by himself, the item in his hand by itself; a character by the game's own id for it (a new one
//! at each spawn); the world light by itself.

use engine::scene::{Id, MeshName, PictureName};

use crate::records::models::{Material, Models, Primitive};
use crate::records::pictures3d::{self, Pictures3d};

/// The kinds of the ids the map and the characters hand over.
pub(crate) const ROOM: u16 = 0x101;
pub(crate) const OBJECT: u16 = 0x102;
pub(crate) const GLOW: u16 = 0x103;
/// A room's surface carried on past its end (map/carried.rs), by its room's place on the grid.
pub(crate) const CARRIED: u16 = 0x104;
/// A hole of a room's set mended (map/carried.rs), by its room's place on the grid.
pub(crate) const MENDED: u16 = 0x105;
pub(crate) const HARRY: u16 = 0x110;
pub(crate) const CHARACTER: u16 = 0x111;
pub(crate) const HELD: u16 = 0x112;
/// The parasite drawn in possessed Cybil's back (a feature: chars/on_back.rs), by her id.
pub(crate) const ON_BACK: u16 = 0x113;
pub(crate) const WORLD_LIGHT: u16 = 0x120;

/// A room's id: its chunk's place on the grid.
pub(crate) fn room_id(x: i32, z: i32) -> Id {
    Id::of(ROOM, (x as u16 as u64) << 16 | z as u16 as u64)
}

/// The id of a room's piece carried on past its end (map/carried.rs): its chunk's place on the grid.
pub(crate) fn carried_id(x: i32, z: i32) -> Id {
    Id::of(CARRIED, (x as u16 as u64) << 16 | z as u16 as u64)
}

/// The id of a room's piece that mends a hole in its set (map/carried.rs): its chunk's place on the grid.
pub(crate) fn mended_id(x: i32, z: i32) -> Id {
    Id::of(MENDED, (x as u16 as u64) << 16 | z as u16 as u64)
}

/// A map object's id: its model's number, the call that added it and which of that call's objects of the model it is
/// (objects::Which).
pub(crate) fn object_id(model: usize, call: usize, number: usize) -> Id {
    Id::of(OBJECT, (model as u64 & 0xFFFF) << 32 | (call as u64 & 0xFFFF) << 16 | number as u64 & 0xFFFF)
}

/// A glow quad's id: its chunk's place, its group, its glow in the group and its quad of the glow's kind.
pub(crate) fn glow_id(x: i32, z: i32, group: usize, glow: usize, quad: usize) -> Id {
    let place = (x as u8 as u64) << 8 | z as u8 as u64;
    Id::of(GLOW, place << 32 | (group as u64 & 0xFFF) << 20 | (glow as u64 & 0xFF) << 12 | quad as u64 & 0xFFF)
}

/// The library name of a model library's record (`models/BG-THR_GLB`: `BG-THR_GLB`).
pub(crate) fn library_name(record: &str) -> String {
    record.strip_prefix("models/").unwrap_or(record).to_string()
}

/// Model `model` of library `library`, in palette `palette` (0: the mesh as the library holds it).
pub(crate) fn model_mesh(library: &str, model: usize, palette: i32) -> MeshName {
    if palette == 0 {
        MeshName::new(&format!("meshes/{library}.{model}"))
    } else {
        MeshName::new(&format!("meshes/{library}.{model}.p{palette}"))
    }
}

/// A chunk whole (a room).
pub(crate) fn room_mesh(chunk: &str) -> MeshName {
    MeshName::new(&format!("meshes/{chunk}"))
}

/// A picture of the 3D scene by its name.
pub(crate) fn picture(name: &str) -> PictureName {
    PictureName::new(&format!("pictures3d/{name}"))
}

/// The picture material `material` is drawn with in palette `palette`: its picture in the index, whole (none for a
/// material with no picture).
pub(crate) fn material_picture(material: &Material, index: &Pictures3d, palette: u32) -> Option<String> {
    let entry = index.of_material(&material.name)?;
    Some(pictures3d::in_palette(&entry.name, palette))
}

/// The picture a primitive of `models` is drawn with in palette `palette`: its material's (the primitive's colour row
/// is a layer of it; none without a material, or a material with no picture).
pub(crate) fn picture_name(models: &Models, prim: &Primitive, index: &Pictures3d, palette: u32) -> Option<String> {
    material_picture(models.materials.get(prim.material? as usize)?, index, palette)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::pictures3d::Entry;

    /// The names as documented; ids apart by kind and place.
    #[test]
    fn names_and_ids() {
        assert_eq!(library_name("models/BG-THR_GLB"), "BG-THR_GLB");
        assert_eq!(model_mesh("BG-THR_GLB", 12, 0).as_str(), "meshes/BG-THR_GLB.12");
        assert_eq!(model_mesh("CHARA-HERO", 3, 2).as_str(), "meshes/CHARA-HERO.3.p2");
        assert_eq!(room_mesh("THRFF03").as_str(), "meshes/THRFF03");
        assert_eq!(picture("glow").as_str(), "pictures3d/glow");
        assert_ne!(room_id(-1, 3), room_id(3, -1));
        assert_ne!(object_id(1, 0, 0), object_id(0, 0, 1));
        assert_ne!(object_id(0, 1, 0), object_id(0, 0, 1));
        assert_ne!(glow_id(0, 0, 1, 0, 0), glow_id(0, 0, 0, 1, 0));
    }

    /// A primitive's picture: its material's in the index, whole, in its palette; its colour row is not in the name.
    #[test]
    fn a_primitives_picture() {
        let models = Models { materials: vec![Material { name: "M".into() }], ..Models::default() };
        let index = Pictures3d { pictures: vec![Entry { name: "m".into(), material: "M".into(), rows: 16, palettes: 2 }] };
        let prim = Primitive { material: Some(0), colours: 2, ..Primitive::default() };
        assert_eq!(picture_name(&models, &prim, &index, 0).as_deref(), Some("m"));
        assert_eq!(picture_name(&models, &prim, &index, 1).as_deref(), Some("m.p1"));
        let other_row = Primitive { colours: 9, ..prim };
        assert_eq!(picture_name(&models, &other_row, &index, 1), picture_name(&models, &prim, &index, 1));
        assert_eq!(picture_name(&models, &Primitive::default(), &index, 0), None);
        assert_eq!(material_picture(&Material { name: "N".into() }, &index, 0), None);
    }
}
