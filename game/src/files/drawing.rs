// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! What the drawing reads when the game reads a file (Version 1: a file is read whole, with the place, the room, the
//! character or the effect that needs it, and only then is anything in it named). Every load the game asks is told to
//! the drawing (engine::loads `Drawing`), and the drawing reads each mesh, skeleton and 3D picture the disc reader made
//! from the same file (`files/sources`, the disc reader's own list): a chunk brings its room and its models, a model
//! library its models in every palette, a character's animation its skeleton, a picture file every picture cut from
//! it. They are on the card at the step boundary that shows the game's load done, before anything in it is drawn.

use std::collections::HashMap;
use std::sync::Arc;

use engine::assets::{Mesh, Picture, Skeleton};
use engine::loads::Drawing;
use engine::named::Record;

use crate::GameData;

/// The kinds the drawing draws.
const DRAWN: [&str; 3] = [<Mesh as Record>::KIND, <Picture as Record>::KIND, <Skeleton as Record>::KIND];

struct WithTheirFiles {
    drawing: Box<dyn Drawing>,
    data: Arc<GameData>,
    /// The records the drawing draws, by the file each is made from.
    drawn_of_file: HashMap<u32, Vec<String>>,
}

impl Drawing for WithTheirFiles {
    fn ask(&self, name: &str) {
        match self.data.sources.get(name).and_then(|file| self.drawn_of_file.get(file)) {
            Some(drawn) => drawn.iter().for_each(|record| self.drawing.ask(record)),
            // Made from no file of the disc (our own), or nothing of its file is drawn: itself, if drawn.
            None => self.drawing.ask(name),
        }
    }

    fn made(&self, name: &str, bytes: Vec<u8>) {
        self.drawing.made(name, bytes);
    }

    fn settle(&self, deadline: std::time::Duration) -> usize {
        self.drawing.settle(deadline)
    }

    /// A record read for the drawing alone (the farther drawing's chunks): every record of its file the drawing draws,
    /// asked for the drawing alone too.
    fn ask_drawn(&self, name: &str) {
        match self.data.sources.get(name).and_then(|file| self.drawn_of_file.get(file)) {
            Some(drawn) => drawn.iter().for_each(|record| self.drawing.ask_drawn(record)),
            None => self.drawing.ask_drawn(name),
        }
    }
}

/// `drawing` told of each load as the whole file it is made from: every record of that file it draws.
pub fn drawn_with_their_files(data: Arc<GameData>, drawing: Box<dyn Drawing>) -> Box<dyn Drawing> {
    let mut drawn_of_file: HashMap<u32, Vec<String>> = HashMap::new();
    for (record, &file) in &data.sources {
        if record.split_once('/').is_some_and(|(kind, _)| DRAWN.contains(&kind)) {
            drawn_of_file.entry(file).or_default().push(record.clone());
        }
    }
    Box::new(WithTheirFiles { drawing, data, drawn_of_file })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    struct Told(Rc<RefCell<Vec<String>>>);

    impl Drawing for Told {
        fn ask(&self, name: &str) {
            self.0.borrow_mut().push(name.to_string());
        }
        fn made(&self, name: &str, _: Vec<u8>) {
            self.0.borrow_mut().push(format!("made {name}"));
        }
        fn settle(&self, _: std::time::Duration) -> usize {
            0
        }
    }

    /// A load brings every drawn record of its file and nothing of another; a record of no file is itself.
    #[test]
    fn a_load_brings_what_is_drawn_of_its_file() {
        let sources = [("chunks/THR0101", 7), ("meshes/THR0101", 7), ("meshes/THR0101.0", 7), ("pictures3d/BG_ETC", 9), ("pictures3d/snow_near", 9), ("pictures/BG_ETC", 9), ("models/BG-THR_GLB", 3)];
        let data = GameData { sources: sources.iter().map(|&(r, f)| (r.to_string(), f)).collect(), ..GameData::default() };
        let told = Rc::new(RefCell::new(Vec::new()));
        let drawing = drawn_with_their_files(Arc::new(data), Box::new(Told(told.clone())));
        let asked = |name: &str| {
            told.borrow_mut().clear();
            drawing.ask(name);
            let mut t = told.borrow().clone();
            t.sort();
            t
        };
        assert_eq!(asked("chunks/THR0101"), ["meshes/THR0101", "meshes/THR0101.0"]);
        assert_eq!(asked("pictures/BG_ETC"), ["pictures3d/BG_ETC", "pictures3d/snow_near"]);
        assert_eq!(asked("pictures3d/flame"), ["pictures3d/flame"]);
        assert_eq!(asked("models/BG-THR_GLB"), ["models/BG-THR_GLB"]);
    }
}
