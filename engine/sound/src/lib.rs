// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The sound: plays what the mixer's face (engine::mixer) asks for, in floating point, at the device's own rate.
//!
//! How it fits together:
//! - After each game step the engine's loop takes the step's commands (`Mixer::end_step`). `Prepare` makes them ready
//!   off the sound's thread: each command placed on its output sample of one timeline (`Timeline`: the game frame's
//!   start plus its `When`), the samples and streams it names taken from the stores, the reverb's settings made once
//!   at the output rate.
//! - `Renderer` plays them: a plain function of the steps it is given, in blocks of any size, the same sound every
//!   run and for any block sizes. Voices play their samples at their rate through our own filter (`Kernel`, a
//!   swappable part), loop, change rate and volume on their sample, follow their envelope (the face's
//!   `Envelope::level`, the same curves) and let go on key off. Streams play at their own rate from their start
//!   frame. Mono mixes their two sides into one. The reverb runs the game's reverberator on what is sent to it, at its
//!   own rate (`reverb`). Then the master volume. `render_offline` renders steps to a buffer, for checks and WAV files (`wav`).
//! - `device::Device` plays the renderer on the system's output (nothing in the tests opens it). While the Mac does
//!   not show the game's window and its steps have stopped, the sound stands still with the game (`hold`). The Mac
//!   moves the stream to whatever output becomes the default by itself; a device that stops playing for good is
//!   opened again by the keeper, which plays the steps on unheard meanwhile.
//! - `exact` is Sound: Original made exactly: the console's own sound rules in whole numbers at 44,100, driven by
//!   commands stamped with the sample each takes effect at; Version 1's kept traces through it give Version 1's sound
//!   bit for bit (its test `trace`). Its own crate (engine/sound-exact), without the device, so the game can own one.
//! - `compare` holds the checks against Version 1's recordings, both on the clock of the request's game frame: sound
//!   starts, levels, the ear's bands, left-right likeness, each against a pass mark set from hearing.
//!
//! The fixed numbers in it, and who decided them:
//!
//! | Number | Who decided it | What it is here |
//! |---|---|---|
//! | Output rate | The device | Its nominal rate (any rate works); nothing is converted by the system |
//! | The timeline: a game frame's length, `When` at 44,100 a second | The engine's pace (`pace::GAME_FRAME`, Version 1's frame) and the face | Each command on output sample `round((frame x length + When / 44,100) x rate)`, in whole numbers |
//! | The resampler: a windowed sinc, 16 taps, Kaiser 7, 256 read points a sample | Ours | Kept; swappable (`Kernel::from_fn`). Never fitted to Version 1's response, which is the console's 4-point interpolation (a console limit, listed in the differences) |
//! | Envelope points every 16 output samples, straight between | Ours, for cost | The level stays far inside the 2% it is checked to |
//! | The reverb: the game's reverberator (memory, distances, gains, its order of reads and writes) at 22,050 steps a second, the game's depths | The game (its type's settings, read from the disc, and its depths) | Kept exactly, each stage held to full scale (the game's sounds reach it in play: kept as part of its sound), floating point between (the console's 16-bit cut is its number size: removed); our windowed sinc to and from the output rate, under a millisecond late (the console's own filter was as late) |
//! | Sound levels | The game's volumes | Floating point: nothing held to 16 bits at any stage, no clipping inside |
//! | Voices and streams at once | No limit of the game's | No cap (the console's 24 is not copied) |
//! | The mix: (voices + streams, their sides mixed to one in mono) + reverb x depth, all x master volume | Version 1's output path (its mono mixes the notes and the streams; the reverb keeps its two sides) | Kept |
//! | Steps the device's ring holds (1,024) | Ours | A full ring waits on the caller's side. While no device plays, the keeper plays the steps unheard, so it never fills; past as many again waiting (nothing took them for half a minute), the oldest are let go |
//! | The keeper: a look every 250 ms; a device that asks for no block for 2 s while the game steps (30 steps or more) has stopped; the Mac's output asked for again every second | Ours | `device`: the Mac moves the sound to another output in under a quarter second (measured), so only a device that stops for good is opened again |
//! | The hold off the screen: 30 game frames without a step, a 10 ms fade | Ours | `hold`: only while the Mac does not show the window; on the screen nothing of it acts |

pub mod compare;
pub mod device;
pub mod fft;
pub mod hold;
pub mod kernel;
pub mod rate_match;
pub mod render;
pub mod reverb;
pub mod ring;
pub mod steps;
pub mod wav;

pub use engine_sound_exact as exact;
pub use kernel::Kernel;
pub use render::{Counts, Renderer, Trash, render_offline, render_offline_traced};
pub use reverb::{Ready, Reverb};
pub use steps::{Prepare, Step, Timeline};
pub use wav::Wav;

#[cfg(test)]
mod tests;
