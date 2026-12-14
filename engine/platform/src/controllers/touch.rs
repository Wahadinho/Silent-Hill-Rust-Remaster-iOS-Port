// Silent Hill Rust Remaster - Mobile Liquid Glass Controls (Aim Toggle, Floating Analog / D-Pad)
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use engine::controller::{Buttons, PadFrame, Stick};
use objc2_quartz_core::CACurrentMediaTime;

use super::{Reader, Reading, Snapshot};

pub const BTN_COUNT: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum ControlId {
    LeftStick = 0,
    Cross = 1,    // ✕ Action / Fire
    Square = 2,   // □ Run / Reload
    Circle = 3,   // ○ Flashlight / Back
    Triangle = 4, // △ Map
    R2 = 5,       // R2 Aim (Toggle)
    L2 = 6,       // L2 Center Camera
    L1 = 7,       // L1 Step Left
    R1 = 8,       // R1 Step Right
    Item = 9,     // SELECT (Inventory)
    Start = 10,   // START (Pause)
}

impl ControlId {
    pub const ALL: [ControlId; BTN_COUNT] = [
        ControlId::LeftStick,
        ControlId::Cross,
        ControlId::Square,
        ControlId::Circle,
        ControlId::Triangle,
        ControlId::R2,
        ControlId::L2,
        ControlId::L1,
        ControlId::R1,
        ControlId::Item,
        ControlId::Start,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ControlId::LeftStick => "",
            ControlId::Cross => "✕",
            ControlId::Square => "□",
            ControlId::Circle => "○",
            ControlId::Triangle => "△",
            ControlId::R2 => "AIM",
            ControlId::L2 => "CAM",
            ControlId::L1 => "◀ STEP",
            ControlId::R1 => "STEP ▶",
            ControlId::Item => "ITEM",
            ControlId::Start => "START",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ControlId::LeftStick => "MOVE PAD / STICK",
            ControlId::Cross => "✕  ACT / FIRE",
            ControlId::Square => "□  RUN / RELOAD",
            ControlId::Circle => "○  FLASHLIGHT",
            ControlId::Triangle => "△  MAP",
            ControlId::R2 => "AIM TOGGLE (R2)",
            ControlId::L2 => "CAMERA (L2)",
            ControlId::L1 => "STEP LEFT (L1)",
            ControlId::R1 => "STEP RIGHT (R1)",
            ControlId::Item => "INVENTORY",
            ControlId::Start => "PAUSE / START",
        }
    }

    pub fn base_size(self) -> (f64, f64) {
        match self {
            ControlId::LeftStick => (136.0, 136.0),
            ControlId::Cross => (68.0, 68.0),
            ControlId::Square => (56.0, 56.0),
            ControlId::Circle => (54.0, 54.0),
            ControlId::Triangle => (52.0, 52.0),
            ControlId::R2 => (66.0, 44.0),
            ControlId::L2 => (58.0, 38.0),
            ControlId::L1 | ControlId::R1 => (64.0, 34.0),
            ControlId::Item | ControlId::Start => (64.0, 30.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ButtonPlacement {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TouchConfig {
    pub items: [ButtonPlacement; BTN_COUNT],
    pub selected: ControlId,
    pub edit_mode: bool,
    pub use_dpad: bool, // false = Floating Analog, true = Classic D-Pad
    pub auto_hide: bool,
}

impl Default for TouchConfig {
    fn default() -> Self {
        let mut items = [ButtonPlacement { x: 0.5, y: 0.5, scale: 1.0 }; BTN_COUNT];
        items[ControlId::LeftStick as usize] = ButtonPlacement { x: 0.14, y: 0.74, scale: 1.0 };
        // Step Left / Right blizu levog analoga (odmah iznad njega)
        items[ControlId::L1 as usize]        = ButtonPlacement { x: 0.08, y: 0.53, scale: 1.0 };
        items[ControlId::R1 as usize]        = ButtonPlacement { x: 0.19, y: 0.53, scale: 1.0 };
        // Desni luk za palac + AIM toggle
        items[ControlId::Cross as usize]     = ButtonPlacement { x: 0.87, y: 0.76, scale: 1.05 };
        items[ControlId::Square as usize]    = ButtonPlacement { x: 0.77, y: 0.80, scale: 1.0 };
        items[ControlId::R2 as usize]        = ButtonPlacement { x: 0.78, y: 0.65, scale: 1.0 };
        items[ControlId::Circle as usize]    = ButtonPlacement { x: 0.86, y: 0.58, scale: 1.0 };
        items[ControlId::Triangle as usize]  = ButtonPlacement { x: 0.93, y: 0.48, scale: 0.95 };
        // Gornja traka: CAM, ITEM, START
        items[ControlId::L2 as usize]        = ButtonPlacement { x: 0.08, y: 0.065, scale: 1.0 };
        items[ControlId::Item as usize]      = ButtonPlacement { x: 0.39, y: 0.065, scale: 1.0 };
        items[ControlId::Start as usize]     = ButtonPlacement { x: 0.50, y: 0.065, scale: 1.0 };

        Self {
            items,
            selected: ControlId::Cross,
            edit_mode: false,
            use_dpad: false,
            auto_hide: true,
        }
    }
}

impl TouchConfig {
    fn file_path() -> Option<PathBuf> {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join("Documents/touch_layout_v3.txt"))
    }

    pub fn load() -> Self {
        let mut cfg = Self::default();
        let Some(path) = Self::file_path() else { return cfg };
        let Ok(text) = std::fs::read_to_string(path) else { return cfg };
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("dpad=") {
                cfg.use_dpad = v.trim() == "1";
                continue;
            }
            if let Some(v) = line.strip_prefix("autohide=") {
                cfg.auto_hide = v.trim() != "0";
                continue;
            }
            let parts: Vec<&str> = line.split(',').collect();
            if parts.len() == 4 {
                if let (Ok(idx), Ok(x), Ok(y), Ok(sc)) = (
                    parts[0].trim().parse::<usize>(),
                    parts[1].trim().parse::<f32>(),
                    parts[2].trim().parse::<f32>(),
                    parts[3].trim().parse::<f32>(),
                ) {
                    if idx < BTN_COUNT {
                        cfg.items[idx] = ButtonPlacement {
                            x: x.clamp(0.04, 0.96),
                            y: y.clamp(0.05, 0.94),
                            scale: sc.clamp(0.65, 1.50),
                        };
                    }
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::file_path() else { return };
        let mut out = format!("dpad={}\nautohide={}\n", if self.use_dpad { 1 } else { 0 }, if self.auto_hide { 1 } else { 0 });
        for (i, p) in self.items.iter().enumerate() {
            out.push_str(&format!("{i},{:.4},{:.4},{:.3}\n", p.x, p.y, p.scale));
        }
        let _ = std::fs::write(path, out);
    }
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    target: Option<ControlId>,
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
}

struct State {
    fingers: HashMap<u64, Finger>,
    last_event: Option<f64>,
    left_offset: [f32; 2],
    floating_anchor: Option<[f32; 2]>, // Aktivna pozicija floaty analoga dok je prst dole
    aim_toggled: bool,                  // Toggle stanje za R2 (AIM)
    pressed_mask: u32,
    newly_pressed: bool,
    cfg: TouchConfig,
    layout_dirty: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            fingers: HashMap::new(),
            last_event: None,
            left_offset: [0.0, 0.0],
            floating_anchor: None,
            aim_toggled: false,
            pressed_mask: 0,
            newly_pressed: false,
            cfg: TouchConfig::load(),
            layout_dirty: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct TouchPad {
    state: Arc<Mutex<State>>,
}

fn hit_test_control(nx: f32, ny: f32, screen_w: f32, screen_h: f32, cfg: &TouchConfig) -> Option<ControlId> {
    let px = nx * screen_w;
    let py = ny * screen_h;
    let mut best: Option<(ControlId, f32)> = None;

    // 1. Prvo proveravamo sva konkretna dugmad (i D-Pad ako je uključen)
    for id in ControlId::ALL {
        if id == ControlId::LeftStick && !cfg.use_dpad && !cfg.edit_mode {
            continue; // Floating analog hvata celu slobodnu levu zonu ispod
        }
        let pl = cfg.items[id as usize];
        let (bw, bh) = id.base_size();
        let rw = (bw as f32 * pl.scale * 0.5) + 12.0;
        let rh = (bh as f32 * pl.scale * 0.5) + 12.0;
        let cx = pl.x * screen_w;
        let cy = pl.y * screen_h;
        let dx = (px - cx) / rw;
        let dy = (py - cy) / rh;
        let dist = dx * dx + dy * dy;
        if dist <= 1.0 && best.map_or(true, |(_, d)| dist < d) {
            best = Some((id, dist));
        }
    }
    if best.is_some() {
        return best.map(|(id, _)| id);
    }

    // 2. Ako je izabran Floating Analog (use_dpad == false), bilo gde na levoj strani ekrana aktivira LeftStick!
    if !cfg.use_dpad && !cfg.edit_mode && nx < 0.46 && ny > 0.14 {
        return Some(ControlId::LeftStick);
    }

    None
}

impl TouchPad {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn config(&self) -> TouchConfig {
        self.state.lock().map(|s| s.cfg).unwrap_or_default()
    }

    pub fn update_config<F: FnOnce(&mut TouchConfig)>(&self, f: F) {
        if let Ok(mut s) = self.state.lock() {
            f(&mut s.cfg);
            if s.cfg.edit_mode {
                s.aim_toggled = false;
                s.floating_anchor = None;
            }
            s.cfg.save();
            s.layout_dirty = true;
        }
    }

    pub fn take_layout_dirty(&self) -> bool {
        if let Ok(mut s) = self.state.lock() {
            let d = s.layout_dirty;
            s.layout_dirty = false;
            return d;
        }
        false
    }

    pub fn take_newly_pressed(&self) -> bool {
        if let Ok(mut s) = self.state.lock() {
            let p = s.newly_pressed;
            s.newly_pressed = false;
            return p;
        }
        false
    }

    pub fn pressed_mask(&self) -> u32 {
        self.state.lock().map(|s| s.pressed_mask).unwrap_or(0)
    }

    /// Glatki fade-out faktor (0.0 .. 1.0) nakon 3.5s neaktivnosti (sinematici / pauze).
    pub fn hud_visibility_alpha(&self) -> f64 {
        let Ok(s) = self.state.lock() else { return 1.0 };
        if s.cfg.edit_mode || !s.cfg.auto_hide || !s.fingers.is_empty() || s.aim_toggled {
            return 1.0;
        }
        let Some(last) = s.last_event else { return 0.0 };
        let idle = (CACurrentMediaTime() - last).max(0.0);
        if idle <= 3.5 {
            1.0
        } else if idle >= 4.2 {
            0.0
        } else {
            1.0 - (idle - 3.5) / 0.7
        }
    }

    pub fn left_stick_visual(&self) -> ([f32; 2], [f32; 2]) {
        self.state
            .lock()
            .map(|s| {
                let base = s.floating_anchor.unwrap_or([
                    s.cfg.items[ControlId::LeftStick as usize].x,
                    s.cfg.items[ControlId::LeftStick as usize].y,
                ]);
                (base, s.left_offset)
            })
            .unwrap_or(([0.14, 0.74], [0.0, 0.0]))
    }

    pub fn touch_down(&self, id: u64, nx: f32, ny: f32, screen_w: f32, screen_h: f32) {
        if let Ok(mut s) = self.state.lock() {
            let target = hit_test_control(nx, ny, screen_w, screen_h, &s.cfg);
            if let Some(cid) = target {
                if s.cfg.edit_mode {
                    s.cfg.selected = cid;
                    s.layout_dirty = true;
                } else {
                    s.newly_pressed = true;
                    if cid == ControlId::R2 {
                        s.aim_toggled = !s.aim_toggled;
                    } else if cid == ControlId::LeftStick && !s.cfg.use_dpad {
                        s.floating_anchor = Some([nx, ny]);
                    }
                }
            }
            s.fingers.insert(id, Finger { target, start_x: nx, start_y: ny, x: nx, y: ny });
            s.last_event = Some(CACurrentMediaTime());
        }
    }

    pub fn touch_move(&self, id: u64, nx: f32, ny: f32) {
        if let Ok(mut s) = self.state.lock() {
            let edit = s.cfg.edit_mode;
            let mut drag_target = None;
            if let Some(f) = s.fingers.get_mut(&id) {
                f.x = nx;
                f.y = ny;
                if edit {
                    drag_target = f.target;
                }
                s.last_event = Some(CACurrentMediaTime());
            }
            if let Some(cid) = drag_target {
                s.cfg.items[cid as usize].x = nx.clamp(0.04, 0.96);
                s.cfg.items[cid as usize].y = ny.clamp(0.05, 0.94);
                s.layout_dirty = true;
            }
        }
    }

    pub fn touch_up(&self, id: u64) {
        if let Ok(mut s) = self.state.lock() {
            if let Some(f) = s.fingers.remove(&id) {
                if f.target == Some(ControlId::LeftStick) {
                    s.left_offset = [0.0, 0.0];
                    s.floating_anchor = None;
                }
                if s.cfg.edit_mode && f.target.is_some() {
                    s.cfg.save();
                }
            }
            s.last_event = Some(CACurrentMediaTime());
        }
    }

    pub fn read(&self, reader: &mut Reader) -> Reading {
        let read_at = CACurrentMediaTime();
        let mut snap = Snapshot::default();
        let mut event_at = None;

        if let Ok(mut s) = self.state.lock() {
            event_at = s.last_event;
            let cfg = s.cfg;
            if cfg.edit_mode {
                s.pressed_mask = 0;
                return Reading { frame: reader.frame(&snap), event_at, read_at };
            }

            let mut mask = if s.aim_toggled { 1u32 << (ControlId::R2 as u32) } else { 0u32 };
            if s.aim_toggled {
                snap.right_trigger = 1.0;
            }

            let mut new_left = [0.0f32, 0.0f32];
            let mut clear_aim = false;
            let stick_pl = cfg.items[ControlId::LeftStick as usize];

            for f in s.fingers.values() {
                let Some(cid) = f.target else { continue };
                mask |= 1u32 << (cid as u32);
                match cid {
                    ControlId::LeftStick => {
                        let (cx, cy) = if cfg.use_dpad {
                            (stick_pl.x, stick_pl.y)
                        } else {
                            (f.start_x, f.start_y)
                        };
                        let span_x = 0.085 * stick_pl.scale;
                        let span_y = 0.125 * stick_pl.scale;
                        let dx = ((f.x - cx) / span_x).clamp(-1.0, 1.0);
                        let dy = ((f.y - cy) / span_y).clamp(-1.0, 1.0);
                        new_left = [dx, dy];
                        if cfg.use_dpad {
                            if dy < -0.30 { snap.up = true; }
                            if dy > 0.30 { snap.down = true; }
                            if dx < -0.30 { snap.left = true; }
                            if dx > 0.30 { snap.right = true; }
                        } else {
                            // Cist 360° pravi analog (bez D-Pad strelica koje ga zakljucavaju u 8 pravaca)
                            snap.left_stick = [dx, -dy];
                        }
                    }
                    ControlId::Cross => snap.south = true,
                    ControlId::Square => snap.west = true,
                    ControlId::Circle => snap.east = true,
                    ControlId::Triangle => snap.north = true,
                    ControlId::R2 => {} // Upravlja se preko aim_toggled
                    ControlId::L2 => snap.left_trigger = 1.0,
                    ControlId::L1 => snap.left_shoulder = true,
                    ControlId::R1 => snap.right_shoulder = true,
                    ControlId::Item => {
                        snap.options = true;
                        clear_aim = true;
                    }
                    ControlId::Start => {
                        snap.menu = true;
                        clear_aim = true;
                    }
                }
            }
            if clear_aim { s.aim_toggled = false; }
            s.pressed_mask = mask;
            s.left_offset = new_left;
        }

        Reading {
            frame: reader.frame(&snap),
            event_at,
            read_at,
        }
    }
}

pub fn apply_touch(touch_reading: &Reading, pads: &mut Vec<PadFrame>, readings: &mut Vec<Reading>) {
    let f = &touch_reading.frame;
    let has_left = f.left.x.abs() > 0.01 || f.left.y.abs() > 0.01;

    if pads.is_empty() {
        pads.push(PadFrame {
            buttons: Buttons::NONE,
            analog: true,
            left: Stick::default(),
            right: Stick::default(),
        });
    }

    if let Some(first_pad) = pads.first_mut() {
        first_pad.analog = true;
        if !f.buttons.is_empty() {
            first_pad.buttons |= f.buttons;
        }
        if has_left {
            first_pad.left = f.left;
        }
    }

    if let Some(first) = readings.first_mut() {
        first.frame.analog = true;
        first.frame.buttons |= f.buttons;
        if has_left {
            first.frame.left = f.left;
        }
        if let Some(t) = touch_reading.event_at {
            first.event_at = Some(first.event_at.map_or(t, |old| old.max(t)));
        }
    }
}
