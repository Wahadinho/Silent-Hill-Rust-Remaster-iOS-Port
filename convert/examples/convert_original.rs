// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! Converts the player's disc into the data set for "Sound: Original" (convert::convert_original), beside the records
//! and apart from them: `convert_original <disc .cue or .bin> <set folder>`. Prints the time it took.

use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, disc, out] = args.as_slice() else {
        eprintln!("usage: convert_original <disc .cue or .bin> <set folder>");
        std::process::exit(2);
    };
    let start = Instant::now();
    if let Err(e) = convert::convert_original(&PathBuf::from(disc), &PathBuf::from(out)) {
        eprintln!("refused: {e}");
        std::process::exit(1);
    }
    println!("converted in {:.1} s", start.elapsed().as_secs_f64());
}
