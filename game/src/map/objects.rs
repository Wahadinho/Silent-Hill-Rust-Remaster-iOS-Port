// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! The world's objects drawn each frame, as many as the map has (decisions NOCAP, MOVE, ITEMMODELS): models the map's
//! code places in the world (the wheelchair's wheels). The map's code names an object's model once
//! (`set_model_name`), then adds the object each frame it is drawn, with where it is and how it is turned
//! (`add_object`). The first time, its model is looked for in the global library, the active chunks around Harry,
//! then the items' models; an object already added this frame at the same place and turn is drawn once. The maths,
//! branches, order and values are the translation's (port/v2/native/src/world/objects.rs); the state is ours.

use engine::scene::{Id, MeshName};

use super::meshes;
use crate::World;
use crate::maths::{self, Order, Transform};

/// Where an object's model is: not found yet, among the items' models, in the global library, in active chunk `n`'s
/// own library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Location {
    #[default]
    NotFound,
    Items,
    Global,
    Chunk(usize),
}

/// An object's model: its name, where it was found and its number there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectModel {
    pub name: String,
    pub location: Location,
    pub model: usize,
}

/// An object to draw this frame: its model's number, its place (1/256 metre: x and z 18 bits, y 14 bits, as the game
/// keeps them) and its turn (its pitch and roll a quarter of the angle in 10 bits, its heading in 12 bits); and which
/// object it is (ours, the drawing's: the game never reads it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldObject {
    pub model: usize,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub pitch: i32,
    pub heading: i32,
    pub roll: i32,
    pub which: Which,
}

/// Which object an added one is, so the same object keeps its id from step to step whatever else the map's code draws
/// or leaves out (engine::scene `Id`; the drawing blends an id with the one it had the step before): the call in the
/// map's code that added it (its number, `Objects::calls`) and, for one of several objects of its model that the code
/// draws or skips one by one (the merry-go-round's horses out of sight), the code's own number for it (`add_one_of`).
/// Without that number, the objects one call adds of a model are told apart by their order, which holds while the call
/// adds them all or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Which {
    pub call: u16,
    pub number: Option<u16>,
}

/// The objects' models the map's code names (a model is known by its name), the frame's objects to draw, and the items'
/// model library (decision ITEMMODELS).
#[derive(Clone, Debug, Default)]
pub struct Objects {
    pub models: Vec<ObjectModel>,
    pub frame: Vec<WorldObject>,
    pub items: super::chunks::ItemModels,
    /// The objects shown, and the tick they were shown in (the hand-over hands them in that tick only).
    pub shown: (Option<u32>, Vec<ShownObject>),
    /// The objects of the last frame drawn, as they were added (the game's list keeps them after drawing too): what
    /// the check against Version 1 reads (tools/dark-check/route.py, `map.objects`).
    pub drawn: Vec<WorldObject>,
    /// The calls in the map's code that added objects, numbered as first seen (`Which::call`).
    pub calls: Vec<(&'static str, u32, u32)>,
}

/// `v` kept in `bits` bits, signed.
fn bits(v: i32, bits: u32) -> i32 {
    (v << (32 - bits)) >> (32 - bits)
}

/// Names an object's model; it is looked for when the object is first added. Its number, for `add_object`. Each call
/// is an object's own model, as each object the game names keeps its own (two objects of one name each find theirs
/// where Harry is when it is first added: the antique shop's cabinet and axe, both `MOV1_HID`, in their two rooms);
/// a map's models are dropped as its objects are set up (`forget_models`).
pub fn set_model_name(w: &mut World, name: &str) -> usize {
    let models = &mut w.map.objects.models;
    models.push(ObjectModel { name: name.to_string(), location: Location::NotFound, model: 0 });
    models.len() - 1
}

/// The models the map named before dropped (a map's objects set up anew name their own).
pub fn forget_models(w: &mut World) {
    w.map.objects.models.clear();
}

/// For a test: every model named taken as found, so each object the map's code adds is kept.
#[cfg(test)]
pub(crate) fn take_all_as_found(w: &mut World) {
    for m in &mut w.map.objects.models {
        m.location = Location::Global;
    }
}

/// Adds an object of model `model` to draw this frame at `position` (1/4096 metre), turned by `angles` (pitch,
/// heading, roll; 4096 to a turn): its model looked for first if it has not been found (nothing is drawn while
/// neither the global library, a chunk near Harry nor the items' models, once their record is taken, have it). An object already added this frame at the same place
/// and turn is left as it is. The object is known by the call that adds it (`Which`).
#[track_caller]
pub fn add_object(w: &mut World, model: usize, position: [i32; 3], angles: [i16; 3]) {
    add(w, model, None, std::panic::Location::caller(), position, angles);
}

/// `add_object` for one of several objects of `model` that the map's code draws or skips one by one: `number` is the
/// code's own for it (its row, its place in the ring), so it keeps its id while others come into sight or leave it.
#[track_caller]
pub fn add_one_of(w: &mut World, model: usize, number: usize, position: [i32; 3], angles: [i16; 3]) {
    add(w, model, Some(number as u16), std::panic::Location::caller(), position, angles);
}

fn add(w: &mut World, model: usize, number: Option<u16>, at: &'static std::panic::Location<'static>, position: [i32; 3], angles: [i16; 3]) {
    let Some(m) = w.map.objects.models.get(model) else { return };
    if m.location == Location::NotFound {
        let [hx, _, hz] = w.harry.position;
        // Looked for from where Harry stands (the game's rule), the chunks nearest him first. Outdoors an object outside
        // his 40 m chunk (drawn from the chunks beside its own, decision FARTHER) is looked for from where it stands, so
        // it finds the model a Harry beside it would, not another chunk's of the same name.
        let chunk = |v: i32| v.div_euclid(40 * 4096);
        let beside = w.map.chunks.exterior() && (chunk(position[0]) != chunk(hx) || chunk(position[2]) != chunk(hz));
        let (lx, lz) = if beside { (position[0], position[2]) } else { (hx, hz) };
        match w.map.chunks.object_model(&w.map.objects.items, &w.files, &m.name, lx, lz) {
            Some((location, number)) => {
                let m = &mut w.map.objects.models[model];
                m.location = location;
                m.model = number;
            }
            None => return,
        }
    }
    // The new values in full are compared with the kept ones (cut to their widths), as the game compares them.
    let (x, y, z) = (position[0] >> 4, position[1] >> 4, position[2] >> 4);
    let (pitch, heading, roll) = (angles[0] as i32 >> 2, angles[1] as i32, angles[2] as i32 >> 2);
    let added = w.map.objects.frame.iter().any(|o| {
        o.model == model && o.x == x && o.z == z && o.y == y && o.pitch == pitch && o.heading == heading && o.roll == roll
    });
    if added {
        return;
    }
    let site = (at.file(), at.line(), at.column());
    let calls = &mut w.map.objects.calls;
    let call = calls.iter().position(|c| *c == site).unwrap_or_else(|| {
        calls.push(site);
        calls.len() - 1
    }) as u16;
    w.map.objects.frame.push(WorldObject {
        model,
        x: bits(x, 18),
        y: bits(y, 14),
        z: bits(z, 18),
        pitch: bits(pitch, 10),
        heading: bits(heading, 12),
        roll: bits(roll, 10),
        which: Which { call, number },
    });
}

/// The model object model `model` draws, where it was found (none while not found): what the check against Version 1
/// compares, beside its name.
pub fn found_model(w: &World, model: usize) -> Option<&crate::records::models::Model> {
    let m = w.map.objects.models.get(model)?;
    let lib = w.map.chunks.library_at(&w.map.objects.items, m.location)?;
    lib.models.models.get(m.model)
}

/// An object shown this step: its id, its mesh and its world system (rotation 4.12, place 1/256 metre).
#[derive(Clone, Debug, PartialEq)]
pub struct ShownObject {
    pub id: Id,
    pub mesh: MeshName,
    pub world: Transform,
}

/// The frame's objects shown, then the list emptied: each with its world system and its model's mesh, while its model
/// is where it was found (`show`). The shown list is the step's, stamped with its tick.
pub(super) fn draw_all(w: &mut World) {
    let objects = std::mem::take(&mut w.map.objects.frame);
    w.map.objects.drawn.clone_from(&objects);
    let mut shown = Vec::new();
    for object in objects {
        if let Some((mesh, world)) = show(w, object) {
            // Its id: its model, the call that added it and its number there, else how many of that model's objects
            // the call added were shown before it this step.
            let key = (object.model, object.which);
            let number = match object.which.number {
                Some(n) => n as usize,
                None => shown.iter().filter(|(k, _)| *k == key).count(),
            };
            let id = meshes::object_id(object.model, object.which.call as usize, number);
            shown.push((key, ShownObject { id, mesh, world }));
        }
    }
    w.map.objects.shown = (Some(w.clock.ticks), shown.into_iter().map(|(_, o)| o).collect());
}

/// An object's world matrix, from its turn and place (`show`'s; the grounding's listing reads it too, map/placements.rs).
pub(super) fn object_world(w: &World, object: &WorldObject) -> Transform {
    let angles = [object.pitch << 2, object.heading, object.roll << 2];
    Transform { rotation: maths::rotation(&w.data, angles, Order::ZxyInverse), translation: [object.x, object.y, object.z] }
}

/// An object shown: its world matrix from its turn and place, and its model's mesh, if its model is still where it
/// was found (a chunk no longer ready makes it looked for again next time; one that holds another model now, at once)
/// and its library's meshes are made.
fn show(w: &mut World, object: WorldObject) -> Option<(MeshName, Transform)> {
    let world = object_world(w, &object);
    let m = w.map.objects.models.get_mut(object.model)?;
    let location = m.location;
    if location == Location::NotFound {
        return None;
    }
    if let Location::Chunk(i) = location
        && !w.map.chunks.is_ready(&w.files, i)
    {
        m.location = Location::NotFound;
    }
    let found = w.map.chunks.library_at(&w.map.objects.items, location).filter(|lib| lib.models.models.get(m.model).is_some_and(|x| x.name == m.name));
    let Some(lib) = found else {
        m.location = Location::NotFound;
        return None;
    };
    let (mesh, name) = (meshes::model_mesh(&lib.name, m.model, 0), m.name.clone());
    if !lib.made {
        return None;
    }
    // Harry's flashlight in the pocket the owner gave it, wherever it lies (a feature: chars/on_harry.rs).
    Some((crate::chars::on_harry::lying_mesh(w, &name, &mesh).unwrap_or(mesh), world))
}

/// The objects shown this step handed over: each its mesh in its world place, as it is (opaque, whole).
pub(super) fn hand_over(w: &World, scene: &mut engine::scene::Frame) {
    let (tick, list) = &w.map.objects.shown;
    if *tick != Some(w.clock.ticks) {
        return;
    }
    for o in list {
        scene.hand_model(engine::scene::Model {
            id: o.id,
            mesh: o.mesh.clone(),
            world: engine::scene::Transform::from_256ths(o.world.rotation, o.world.translation),
            look: engine::scene::Look::default(),
            cut: false,
        });
    }
}
