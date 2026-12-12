// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// SPDX-License-Identifier: GPL-3.0-only

//! The DualSense's own sound device on the cable: 4 channels at 48 kHz, 1-2 its speaker, 3-4 the grips' actuators,
//! played by `feel::CablePlay` on the device's own thread. Opened by the rumble thread while the feel plays on a
//! DualSense over the cable, and kept there (the system's stream object stays on the thread that made it).
//!
//! The device is opened as it is (4 channels at 48 kHz, else 2: the speaker alone): macOS answers the question for its
//! formats with an error, so it is found by name among all the devices, not among the outputs (Version 1's finding).
//!
//! Let go, it stops at once (`Drop`): the sound library (cpal 0.15.3) never ends a stream on a device found by name,
//! since its unplug watcher keeps the stream, so a dropped one played on beside the next opened, one more at every
//! return to the game; past some number of them the game's sound went to the wrong one in pieces (measured Dec 10:
//! footsteps cut, late or doubled). Stopped, it plays nothing; the library keeps its memory (about 40 kB).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::feel::{CABLE_RATE, CablePlay, Sound};

/// The DualSense's sound device, playing.
pub struct Cable {
    stream: cpal::Stream,
    broken: Arc<AtomicBool>,
    /// Opened with its 4 channels (the grips'); with 2 only the speaker plays.
    grips: bool,
}

impl Cable {
    /// Opens the DualSense's sound device, if there is one.
    pub fn open(sound: &Arc<Sound>) -> Option<Cable> {
        let devices = cpal::default_host().devices().ok()?;
        for device in devices.filter(|d| d.name().is_ok_and(|n| n.contains("DualSense"))) {
            for channels in [4u16, 2] {
                let config = cpal::StreamConfig { channels, sample_rate: cpal::SampleRate(CABLE_RATE), buffer_size: cpal::BufferSize::Default };
                let broken = Arc::new(AtomicBool::new(false));
                let b = broken.clone();
                let mut play = CablePlay::new(sound.clone(), usize::from(channels));
                let made = device.build_output_stream(
                    &config,
                    move |out: &mut [f32], _: &cpal::OutputCallbackInfo| play.fill(out),
                    move |e| {
                        eprintln!("[feel] the DualSense's sound: {e}");
                        b.store(true, Relaxed);
                    },
                    None,
                );
                if let Ok(stream) = made
                    && stream.play().is_ok()
                {
                    eprintln!("[feel] the DualSense's sound: {channels} channels at 48 kHz (1-2 the speaker, 3-4 the grips)");
                    return Some(Cable { stream, broken, grips: channels == 4 });
                }
            }
        }
        None
    }

    /// The device went away (unplugged).
    pub fn broken(&self) -> bool {
        self.broken.load(Relaxed)
    }

    /// It plays the grips (its 4 channels).
    pub fn grips(&self) -> bool {
        self.grips
    }
}

impl Drop for Cable {
    /// The stream stopped before it goes: dropped alone it would play on (the module's note).
    fn drop(&mut self) {
        let _ = self.stream.pause();
    }
}
