// Silent Hill Rust Remaster - Native iOS UIKit Layer (ClassBuilder + Metal + CADisplayLink)
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::error::Error;
use std::ffi::{c_char, c_int, c_void};
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use engine::controller::PadFrame;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, ProtocolObject, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLPixelFormat};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use crate::asks::WindowAsks;
use crate::controllers::Reader;
use crate::controllers::touch::{TouchPad, apply_touch};
use crate::runner::{Callback, Controllers, Draw, Game, Runner};
use crate::timer::Beat;

#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {
    fn UIApplicationMain(
        argc: c_int,
        argv: *mut *mut c_char,
        principal_class_name: *const AnyObject,
        delegate_class_name: *const AnyObject,
    ) -> c_int;
}

pub type Drawable = Retained<ProtocolObject<dyn CAMetalDrawable>>;

pub trait LayerDraw: Draw {
    fn drawable(&mut self, _drawable: Drawable) {}
}

pub struct Parts {
    pub controllers: Box<dyn Controllers>,
    pub game: Box<dyn Game>,
    pub draw: Box<dyn LayerDraw>,
}

#[derive(Clone, Debug)]
pub struct WindowOptions {
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub fullscreen: bool,
    pub frame_latency: f32,
    pub most_pictures: Option<u32>,
    pub side_bars: bool,
    pub deadline: Option<Duration>,
}

#[derive(Clone, Copy, Debug)]
pub struct MonitorSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct IosMonitor {
    pub width: u32,
    pub height: u32,
}

impl IosMonitor {
    pub fn size(&self) -> MonitorSize {
        MonitorSize { width: self.width, height: self.height }
    }
}

#[derive(Clone, Debug)]
pub struct IosWindow {
    pub ui_view: *mut c_void,
    pub scale: f64,
    pub width_px: u32,
    pub height_px: u32,
}

impl IosWindow {
    pub fn scale_factor(&self) -> f64 {
        self.scale
    }
    pub fn current_monitor(&self) -> Option<IosMonitor> {
        Some(IosMonitor { width: self.width_px, height: self.height_px })
    }
}

pub type Make = Box<dyn FnOnce(&IosWindow, &CAMetalLayer, Rc<WindowAsks>) -> Parts>;
type Prepare = Box<dyn FnOnce() -> Result<(), String> + Send>;
type OpenGame = Box<dyn FnOnce() -> Result<Option<(WindowOptions, Make)>, String>>;

pub fn make(make: impl FnOnce(&IosWindow, &CAMetalLayer, Rc<WindowAsks>) -> Parts + 'static) -> Make {
    Box::new(make)
}

pub fn view_of(window: &IosWindow) -> *mut c_void {
    window.ui_view
}

pub fn headroom(_view: *mut c_void) -> (f32, f32) {
    (1.0, 1.0)
}

pub fn set_extended_range(layer: *mut c_void, on: bool) {
    if layer.is_null() { return; }
    let layer = unsafe { &*layer.cast::<CAMetalLayer>() };
    layer.setWantsExtendedDynamicRangeContent(on);
}

struct HybridControllers {
    inner: Box<dyn Controllers>,
    touch: TouchPad,
    reader: Reader,
}

impl Controllers for HybridControllers {
    fn read(&mut self, pads: &mut Vec<PadFrame>) {
        self.inner.read(pads);
        let tr = self.touch.read(&mut self.reader);
        let mut dummy = Vec::new();
        apply_touch(&tr, pads, &mut dummy);
    }
    fn front(&mut self, in_front: bool) {
        self.inner.front(in_front);
    }
}

struct BootConfig {
    options: WindowOptions,
    make: Option<Make>,
    prepare: Option<Prepare>,
    open_game: Option<OpenGame>,
}

struct RuntimeState {
    _ui_window: Retained<AnyObject>,
    ui_view: Retained<AnyObject>,
    layer: Retained<CAMetalLayer>,
    left_thumb: Option<Retained<AnyObject>>,
    btn_views: [Option<Retained<AnyObject>>; 11],
    prev_mask: u32,
    hud_size: (f64, f64),
    asks: Rc<WindowAsks>,
    touch: TouchPad,
    prepare_handle: Option<JoinHandle<Result<(), String>>>,
    open_game: Option<OpenGame>,
    make: Option<Make>,
    options: WindowOptions,
    runner: Option<(Runner, Parts, Beat, Instant)>,
}

thread_local! {
    static BOOT_CONFIG: RefCell<Option<BootConfig>> = const { RefCell::new(None) };
    static RUNTIME: RefCell<Option<RuntimeState>> = const { RefCell::new(None) };
}

#[repr(C)]
struct CGColorSpace { _private: [u8; 0] }
unsafe impl objc2::encode::RefEncode for CGColorSpace {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGColorSpace", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceLinearSRGB: *const AnyObject;
    fn CGColorSpaceCreateWithName(name: *const AnyObject) -> *mut CGColorSpace;
    fn CGColorSpaceRelease(space: *mut CGColorSpace);
}

fn setup_metal_layer(view: &AnyObject, width_px: u32, height_px: u32, scale: f64) -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    if let Some(device) = MTLCreateSystemDefaultDevice() {
        layer.setDevice(Some(&device));
    }
    layer.setPixelFormat(MTLPixelFormat::RGBA16Float);
    layer.setOpaque(true);
    layer.setPresentsWithTransaction(false);
    unsafe {
        let space = CGColorSpaceCreateWithName(kCGColorSpaceLinearSRGB);
        if !space.is_null() {
            let _: () = msg_send![&*layer, setColorspace: space];
            CGColorSpaceRelease(space);
        }
    }
    layer.setDrawableSize(CGSize::new(f64::from(width_px.max(1)), f64::from(height_px.max(1))));
    unsafe {
        let _: () = msg_send![&*layer, setContentsScale: scale];
        let bounds: CGRect = msg_send![view, bounds];
        let _: () = msg_send![&*layer, setFrame: bounds];
        let host_layer: Retained<AnyObject> = msg_send![view, layer];
        let _: () = msg_send![&*host_layer, addSublayer: &*layer];
    }
    layer
}

fn trigger_ios_haptic() {
    unsafe {
        if let Some(cls) = AnyClass::get(c"UIImpactFeedbackGenerator") {
            let alloc: Allocated<AnyObject> = msg_send![cls, alloc];
            // UIImpactFeedbackStyleLight = 0
            let haptic: Retained<AnyObject> = msg_send![alloc, initWithStyle: 0isize];
            let _: () = msg_send![&*haptic, prepare];
            let _: () = msg_send![&*haptic, impactOccurred];
        }
    }
}

fn make_glass_pill(
    parent: &AnyObject,
    rect: CGRect,
    radius: f64,
    label: &str,
    font_size: f64,
    alpha_bg: f64,
    highlight_border: bool,
) -> Option<Retained<AnyObject>> {
    unsafe {
        let view_cls = AnyClass::get(c"UIView")?;
        let alloc: Allocated<AnyObject> = msg_send![view_cls, alloc];
        let pill: Retained<AnyObject> = msg_send![alloc, initWithFrame: rect];
        let _: () = msg_send![&*pill, setUserInteractionEnabled: false];

        let color_cls = AnyClass::get(c"UIColor")?;
        let bg_ui: Retained<AnyObject> = msg_send![
            color_cls,
            colorWithRed: 0.07f64,
            green: 0.09f64,
            blue: 0.13f64,
            alpha: alpha_bg
        ];
        let _: () = msg_send![&*pill, setBackgroundColor: &*bg_ui];

        let glayer: Retained<AnyObject> = msg_send![&*pill, layer];
        let _: () = msg_send![&*glayer, setCornerRadius: radius];
        let _: () = msg_send![&*glayer, setMasksToBounds: true];

        let b_alpha = if highlight_border { 0.92f64 } else { 0.44f64 };
        let border_ui: Retained<AnyObject> = msg_send![color_cls, colorWithWhite: 1.0f64, alpha: b_alpha];
        let border_cg: *const AnyObject = msg_send![&*border_ui, CGColor];
        let _: () = msg_send![&*glayer, setBorderWidth: if highlight_border { 2.0f64 } else { 1.0f64 }];
        let _: () = msg_send![&*glayer, setBorderColor: border_cg];

        if let Some(grad_cls) = AnyClass::get(c"CAGradientLayer") {
            let grad: Retained<AnyObject> = msg_send![grad_cls, layer];
            let local_rect = CGRect::new(CGPoint::new(0.0, 0.0), rect.size);
            let _: () = msg_send![&*grad, setFrame: local_rect];
            let top_c: Retained<AnyObject> = msg_send![color_cls, colorWithWhite: 1.0f64, alpha: 0.25f64];
            let bot_c: Retained<AnyObject> = msg_send![color_cls, colorWithWhite: 1.0f64, alpha: 0.02f64];
            let top_cg: *const AnyObject = msg_send![&*top_c, CGColor];
            let bot_cg: *const AnyObject = msg_send![&*bot_c, CGColor];
            let arr_cls = AnyClass::get(c"NSArray").expect("NSArray");
            let pair = [top_cg, bot_cg];
            let colors: Retained<AnyObject> = msg_send![arr_cls, arrayWithObjects: pair.as_ptr(), count: 2usize];
            let _: () = msg_send![&*grad, setColors: &*colors];
            let _: () = msg_send![&*glayer, addSublayer: &*grad];
        }

        if !label.is_empty() {
            if let Some(lbl_cls) = AnyClass::get(c"UILabel") {
                let l_alloc: Allocated<AnyObject> = msg_send![lbl_cls, alloc];
                let local_rect = CGRect::new(CGPoint::new(0.0, 0.0), rect.size);
                let lbl: Retained<AnyObject> = msg_send![l_alloc, initWithFrame: local_rect];
                let ns_str = NSString::from_str(label);
                let _: () = msg_send![&*lbl, setText: &*ns_str];
                let _: () = msg_send![&*lbl, setTextAlignment: 1isize];
                let fg_ui: Retained<AnyObject> = msg_send![color_cls, colorWithWhite: 1.0f64, alpha: 0.95f64];
                let _: () = msg_send![&*lbl, setTextColor: &*fg_ui];
                if let Some(font_cls) = AnyClass::get(c"UIFont") {
                    let font: Retained<AnyObject> = msg_send![font_cls, boldSystemFontOfSize: font_size];
                    let _: () = msg_send![&*lbl, setFont: &*font];
                }
                let _: () = msg_send![&*pill, addSubview: &*lbl];
            }
        }

        let _: () = msg_send![parent, addSubview: &*pill];
        Some(pill)
    }
}

fn add_touch_hud(
    view: &AnyObject,
    cfg: crate::controllers::touch::TouchConfig,
) -> (Option<Retained<AnyObject>>, [Option<Retained<AnyObject>>; 11]) {
    use crate::controllers::touch::{BTN_COUNT, ControlId};
    let mut views: [Option<Retained<AnyObject>>; BTN_COUNT] = std::array::from_fn(|_| None);
    let mut thumb: Option<Retained<AnyObject>> = None;

    unsafe {
        let bounds: CGRect = msg_send![view, bounds];
        let (w, h) = (bounds.size.width, bounds.size.height);
        if w <= 1.0 || h <= 1.0 {
            return (None, views);
        }

        for id in ControlId::ALL {
            let idx = id as usize;
            let pl = cfg.items[idx];
            let (bw, bh) = id.base_size();
            let sc = f64::from(pl.scale);
            let rw = bw * sc;
            let rh = bh * sc;
            let cx = f64::from(pl.x) * w;
            let cy = f64::from(pl.y) * h;
            let is_sel = cfg.edit_mode && cfg.selected == id;
            let fs = match id {
                ControlId::Cross | ControlId::Square | ControlId::Circle | ControlId::Triangle => 21.0 * sc,
                ControlId::LeftStick => 15.0 * sc,
                _ => 11.5 * sc.clamp(0.85, 1.25),
            };
            let bg_alpha = if id == ControlId::LeftStick { 0.36 } else { 0.50 };
            let lbl = if id == ControlId::LeftStick {
                if cfg.edit_mode {
                    "MOVE"
                } else if cfg.use_dpad {
                    "▲\n◄  ►\n▼"
                } else {
                    ""
                }
            } else {
                id.label()
            };

            views[idx] = make_glass_pill(
                view,
                CGRect::new(CGPoint::new(cx - rw * 0.5, cy - rh * 0.5), CGSize::new(rw, rh)),
                if id == ControlId::LeftStick && cfg.use_dpad { 28.0 * sc } else { rh * 0.5 },
                lbl,
                fs,
                bg_alpha,
                is_sel,
            );

            if id == ControlId::LeftStick {
                if let Some(v) = &views[idx] {
                    let subviews: Retained<AnyObject> = msg_send![&**v, subviews];
                    let cnt: usize = msg_send![&*subviews, count];
                    if cnt > 0 {
                        let first_sub: Retained<AnyObject> = msg_send![&*subviews, objectAtIndex: 0usize];
                        let _: () = msg_send![&*first_sub, setNumberOfLines: 3isize];
                    }
                }
                if !cfg.use_dpad {
                    let td = 54.0 * sc;
                    thumb = make_glass_pill(
                        view,
                        CGRect::new(CGPoint::new(cx - td * 0.5, cy - td * 0.5), CGSize::new(td, td)),
                        td * 0.5,
                        "",
                        12.0,
                        0.58,
                        true,
                    );
                }
            }
        }

        // Dugme HUD / DONE uz gornju ivicu (x=0.62, y=0.065)
        let hud_w = 64.0;
        let hud_h = 30.0;
        let hud_cx = 0.62 * w;
        let hud_cy = 0.065 * h;
        let _ = make_glass_pill(
            view,
            CGRect::new(CGPoint::new(hud_cx - hud_w * 0.5, hud_cy - hud_h * 0.5), CGSize::new(hud_w, hud_h)),
            hud_h * 0.5,
            if cfg.edit_mode { "DONE" } else { "HUD" },
            12.0,
            0.52,
            cfg.edit_mode,
        );

        // Lebdeci Liquid Glass Editor (izbor dugmeta, velicina, Floating Analog / D-Pad swap)
        if cfg.edit_mode {
            let pw = 350.0;
            let ph = 240.0;
            let px = (w - pw) * 0.5;
            let py = 0.14 * h;
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px, py), CGSize::new(pw, ph)), 22.0, "", 12.0, 0.80, true);

            let sel_pl = cfg.items[cfg.selected as usize];
            let title_lbl = format!("SELECTED: {}  (DRAG TO MOVE)", cfg.selected.display_name());
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 12.0, py + 12.0), CGSize::new(pw - 24.0, 28.0)), 14.0, &title_lbl, 11.0, 0.30, false);

            let size_lbl = format!("BUTTON SIZE: {}%", (sel_pl.scale * 100.0).round() as i32);
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 16.0, py + 50.0), CGSize::new(48.0, 36.0)), 18.0, "−", 19.0, 0.56, false);
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 72.0, py + 50.0), CGSize::new(206.0, 36.0)), 18.0, &size_lbl, 13.0, 0.30, false);
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 286.0, py + 50.0), CGSize::new(48.0, 36.0)), 18.0, "+", 19.0, 0.56, false);

            let mode_lbl = if cfg.use_dpad { "MOVE MODE: CLASSIC D-PAD  ⇄" } else { "MOVE MODE: FLOATING ANALOG  ⇄" };
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 16.0, py + 96.0), CGSize::new(pw - 32.0, 36.0)), 18.0, mode_lbl, 12.0, 0.52, true);

            let hide_lbl = if cfg.auto_hide { "VISIBILITY: AUTO-HIDE (4s)  ⇄" } else { "VISIBILITY: ALWAYS ON  ⇄" };
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 16.0, py + 142.0), CGSize::new(pw - 32.0, 36.0)), 18.0, hide_lbl, 12.0, 0.52, true);

            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 16.0, py + 190.0), CGSize::new(152.0, 36.0)), 18.0, "RESET ALL", 12.0, 0.52, false);
            let _ = make_glass_pill(view, CGRect::new(CGPoint::new(px + 182.0, py + 190.0), CGSize::new(152.0, 36.0)), 18.0, "SAVE & DONE", 12.0, 0.68, true);
        }
    }

    (thumb, views)
}

unsafe extern "C" fn handle_touch_event(view: *mut AnyObject, _sel: Sel, touches: *mut AnyObject, _event: *mut AnyObject, phase: u8) {
    if view.is_null() || touches.is_null() { return; }
    RUNTIME.with(|cell| {
        let borrow = cell.borrow();
        let Some(rt) = borrow.as_ref() else { return };
        unsafe {
            let v = &*view;
            let bounds: CGRect = msg_send![v, bounds];
            let w = bounds.size.width.max(1.0);
            let h = bounds.size.height.max(1.0);
            let all: Retained<AnyObject> = msg_send![&*touches, allObjects];
            let count: usize = msg_send![&*all, count];
            for i in 0..count {
                let t: Retained<AnyObject> = msg_send![&*all, objectAtIndex: i];
                let id = Retained::as_ptr(&t) as usize as u64;
                let pt: CGPoint = msg_send![&*t, locationInView: v];
                let nx = (pt.x / w).clamp(0.0, 1.0) as f32;
                let ny = (pt.y / h).clamp(0.0, 1.0) as f32;
                match phase {
                    0 => {
                        let cfg = rt.touch.config();
                        // Klik na HUD / DONE dugme uz gornju ivicu (x: 0.57..0.67, y < 0.12)
                        if ny < 0.12 && nx >= 0.57 && nx <= 0.67 {
                            trigger_ios_haptic();
                            rt.touch.update_config(|c| c.edit_mode = !c.edit_mode);
                            continue;
                        }
                        if cfg.edit_mode {
                            let px_x = f64::from(nx) * w;
                            let px_y = f64::from(ny) * h;
                            let panel_x = (w - 350.0) * 0.5;
                            let panel_y = 0.14 * h;
                            if px_x >= panel_x && px_x <= panel_x + 350.0 && px_y >= panel_y && px_y <= panel_y + 240.0 {
                                let rx = px_x - panel_x;
                                let ry = px_y - panel_y;
                                trigger_ios_haptic();
                                if ry >= 48.0 && ry <= 88.0 {
                                    if rx <= 70.0 {
                                        rt.touch.update_config(|c| {
                                            let idx = c.selected as usize;
                                            c.items[idx].scale = (c.items[idx].scale - 0.05).max(0.65);
                                        });
                                    } else if rx >= 280.0 {
                                        rt.touch.update_config(|c| {
                                            let idx = c.selected as usize;
                                            c.items[idx].scale = (c.items[idx].scale + 0.05).min(1.50);
                                        });
                                    }
                                } else if ry >= 94.0 && ry <= 134.0 {
                                    rt.touch.update_config(|c| c.use_dpad = !c.use_dpad);
                                } else if ry >= 140.0 && ry <= 180.0 {
                                    rt.touch.update_config(|c| c.auto_hide = !c.auto_hide);
                                } else if ry >= 188.0 && ry <= 230.0 {
                                    if rx <= 172.0 {
                                        rt.touch.update_config(|c| {
                                            let em = c.edit_mode;
                                            let sel = c.selected;
                                            let dp = c.use_dpad;
                                            let ah = c.auto_hide;
                                            *c = crate::controllers::touch::TouchConfig::default();
                                            c.edit_mode = em;
                                            c.selected = sel;
                                            c.use_dpad = dp;
                                            c.auto_hide = ah;
                                        });
                                    } else {
                                        rt.touch.update_config(|c| c.edit_mode = false);
                                    }
                                }
                                continue;
                            }
                        }
                        rt.touch.touch_down(id, nx, ny, w as f32, h as f32);
                        if rt.touch.take_newly_pressed() {
                            trigger_ios_haptic();
                        }
                    }
                    1 => rt.touch.touch_move(id, nx, ny),
                    _ => rt.touch.touch_up(id),
                }            }
        }
    });
}

unsafe extern "C" fn touches_began(view: *mut AnyObject, sel: Sel, touches: *mut AnyObject, event: *mut AnyObject) {
    unsafe { handle_touch_event(view, sel, touches, event, 0); }
}
unsafe extern "C" fn touches_moved(view: *mut AnyObject, sel: Sel, touches: *mut AnyObject, event: *mut AnyObject) {
    unsafe { handle_touch_event(view, sel, touches, event, 1); }
}
unsafe extern "C" fn touches_ended(view: *mut AnyObject, sel: Sel, touches: *mut AnyObject, event: *mut AnyObject) {
    unsafe { handle_touch_event(view, sel, touches, event, 2); }
}

unsafe extern "C" fn did_finish_launching(this: *mut AnyObject, _sel: Sel, _app: *mut AnyObject, _opts: *mut AnyObject) -> Bool {
    if let Ok(home) = std::env::var("HOME") {
        let _ = std::fs::write(std::path::PathBuf::from(home).join("Documents/did_launch.txt"), "POZVAN!\n");
    }
    eprintln!("[ios] ClassBuilder didFinishLaunchingWithOptions POZVAN!");
    let Some(cfg) = BOOT_CONFIG.with(|c| c.borrow_mut().take()) else {
        return Bool::YES;
    };
    unsafe {
        let screen_cls = AnyClass::get(c"UIScreen").expect("UIScreen");
        let screen: Retained<AnyObject> = msg_send![screen_cls, mainScreen];
        let bounds: CGRect = msg_send![&*screen, bounds];
        let scale: f64 = msg_send![&*screen, scale];
        let max_fps: isize = msg_send![&*screen, maximumFramesPerSecond];
        let hz = if max_fps > 0 { max_fps as f64 } else { 60.0 };

        let win_cls = AnyClass::get(c"UIWindow").expect("UIWindow");
        let win_alloc: Allocated<AnyObject> = msg_send![win_cls, alloc];
        let ui_window: Retained<AnyObject> = msg_send![win_alloc, initWithFrame: bounds];

        let view_cls = AnyClass::get(c"SHCustomGameView").expect("SHCustomGameView");
        let view_alloc: Allocated<AnyObject> = msg_send![view_cls, alloc];
        let ui_view: Retained<AnyObject> = msg_send![view_alloc, initWithFrame: bounds];
        let _: () = msg_send![&*ui_view, setMultipleTouchEnabled: true];
        let _: () = msg_send![&*ui_view, setContentScaleFactor: scale];

        let color_cls = AnyClass::get(c"UIColor").expect("UIColor");
        let black: Retained<AnyObject> = msg_send![color_cls, blackColor];
        let _: () = msg_send![&*ui_view, setBackgroundColor: &*black];

        let vc_cls = AnyClass::get(c"SHCustomViewController").expect("SHCustomViewController");
        let vc_alloc: Allocated<AnyObject> = msg_send![vc_cls, alloc];
        let vc: Retained<AnyObject> = msg_send![vc_alloc, init];
        let _: () = msg_send![&*vc, setView: &*ui_view];
        let _: () = msg_send![&*ui_window, setRootViewController: &*vc];
        let _: () = msg_send![&*ui_window, makeKeyAndVisible];

        let width_px = (bounds.size.width * scale).round().max(1.0) as u32;
        let height_px = (bounds.size.height * scale).round().max(1.0) as u32;
        let layer = setup_metal_layer(&ui_view, width_px, height_px, scale);
        // HUD se crta u tick-u cim prozor dobije punu landscape velicinu

        let asks = Rc::<WindowAsks>::default();
        asks.set_scale(scale);
        asks.set_in_fullscreen(true);
        asks.set_screen_rate(hz.round() as u32);
        asks.set_most_pictures(cfg.options.most_pictures);
        asks.take_most_pictures();
        asks.set_side_bars(cfg.options.side_bars);

        let prepare_handle = cfg.prepare.map(|prep| {
            eprintln!("[ios] Pokrecem pozadinsku konverziju diska...");
            std::thread::Builder::new()
                .name("ios-prepare".into())
                .stack_size(16 * 1024 * 1024)
                .spawn(prep)
                .expect("spawn ios-prepare")
        });

        RUNTIME.with(|cell| {
            *cell.borrow_mut() = Some(RuntimeState {
                _ui_window: ui_window,
                ui_view,
                layer,
                left_thumb: None,
                btn_views: std::array::from_fn(|_| None),
                prev_mask: 0,
                hud_size: (0.0, 0.0),
                asks,
                touch: TouchPad::new(),
                prepare_handle,
                open_game: cfg.open_game,
                make: cfg.make,
                options: cfg.options,
                runner: None,
            });
        });


        eprintln!("[ios] UIWindow i CADisplayLink aktivni ({width_px}x{height_px} @ {hz}Hz)!");
    }
    Bool::YES
}


fn init_game_if_needed() {
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else { return };
        if rt.runner.is_some() { return; }
        if let Some(open_game) = rt.open_game.take() {
            match open_game() {
                Ok(Some((opts, make))) => {
                    rt.options = opts;
                    rt.make = Some(make);
                    rt.asks.set_most_pictures(rt.options.most_pictures);
                    rt.asks.take_most_pictures();
                    rt.asks.set_side_bars(rt.options.side_bars);
                }
                Ok(None) => return,
                Err(e) => {
                    eprintln!("[ios] Greska u open_game: {e}");
                    return;
                }
            }
        }
        if let Some(make) = rt.make.take() {
            eprintln!("[ios] Inicijalizujem igru (make)...");
            let scale = rt.asks.scale();
            let size = rt.layer.drawableSize();
            let win = IosWindow {
                ui_view: Retained::as_ptr(&rt.ui_view).cast_mut().cast::<c_void>(),
                scale,
                width_px: size.width.round().max(1.0) as u32,
                height_px: size.height.round().max(1.0) as u32,
            };
            let mut parts = make(&win, &rt.layer, rt.asks.clone());
            let existing = std::mem::replace(&mut parts.controllers, Box::new(crate::runner::NoControllers));
            parts.controllers = Box::new(HybridControllers {
                inner: existing,
                touch: rt.touch.clone(),
                reader: Reader::default(),
            });
            let hz = rt.options.most_pictures.map(f64::from).unwrap_or(60.0);
            rt.runner = Some((Runner::new(), parts, Beat::at_rate(Some(hz)), Instant::now()));
            eprintln!("[ios] Igra pokrenuta na ekranu! Pokrecem 60Hz NSTimer...");
            unsafe {
                let app_cls = AnyClass::get(c"UIApplication").expect("UIApplication");
                let shared_app: Retained<AnyObject> = msg_send![app_cls, sharedApplication];
                let delegate: Retained<AnyObject> = msg_send![&*shared_app, delegate];
                let timer_cls = AnyClass::get(c"NSTimer").expect("NSTimer");
                let timer: Retained<AnyObject> = msg_send![
                    timer_cls,
                    scheduledTimerWithTimeInterval: 1.0f64 / 60.0f64,
                    target: &*delegate,
                    selector: sel!(tick:),
                    userInfo: std::ptr::null::<AnyObject>(),
                    repeats: true
                ];
                let rl_cls = AnyClass::get(c"NSRunLoop").expect("NSRunLoop");
                let main_rl: Retained<AnyObject> = msg_send![rl_cls, mainRunLoop];
                let mode = NSString::from_str("NSRunLoopCommonModes");
                let _: () = msg_send![&*main_rl, addTimer: &*timer, forMode: &*mode];
                let _ = Retained::into_raw(timer);
            }
        }
    });
}

unsafe extern "C" fn on_tick(_this: *mut AnyObject, _sel: Sel, _sender: *mut AnyObject) {
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else { return };

        if rt.runner.is_none() {
            if let Some(handle) = &rt.prepare_handle {
                if !handle.is_finished() {
                    return;
                }
                let handle = rt.prepare_handle.take().unwrap();
                match handle.join() {
                    Ok(Ok(())) => eprintln!("[ios] Pozadinska konverzija zavrsena!"),
                    Ok(Err(e)) => {
                        eprintln!("[ios] Greska pri konverziji: {e}");
                        return;
                    }
                    Err(_) => {
                        eprintln!("[ios] Konverzija panicked!");
                        return;
                    }
                }
            }
            if let Some(open_game) = rt.open_game.take() {
                match open_game() {
                    Ok(Some((opts, make))) => {
                        rt.options = opts;
                        rt.make = Some(make);
                        rt.asks.set_most_pictures(rt.options.most_pictures);
                        rt.asks.take_most_pictures();
                        rt.asks.set_side_bars(rt.options.side_bars);
                    }
                    Ok(None) => return,
                    Err(e) => {
                        eprintln!("[ios] Greska u open_game: {e}");
                        return;
                    }
                }
            }
            if let Some(make) = rt.make.take() {
                eprintln!("[ios] Inicijalizujem igru (make)...");
                let scale = rt.asks.scale();
                let size = rt.layer.drawableSize();
                let win = IosWindow {
                    ui_view: Retained::as_ptr(&rt.ui_view).cast_mut().cast::<c_void>(),
                    scale,
                    width_px: size.width.round().max(1.0) as u32,
                    height_px: size.height.round().max(1.0) as u32,
                };
                let mut parts = make(&win, &rt.layer, rt.asks.clone());
                let existing = std::mem::replace(&mut parts.controllers, Box::new(crate::runner::NoControllers));
                parts.controllers = Box::new(HybridControllers {
                    inner: existing,
                    touch: rt.touch.clone(),
                    reader: Reader::default(),
                });
                let hz = rt.options.most_pictures.map(f64::from).unwrap_or(60.0);
                rt.runner = Some((Runner::new(), parts, Beat::at_rate(Some(hz)), Instant::now()));
                eprintln!("[ios] Igra pokrenuta na ekranu!");
            }
        }

        unsafe {
            let bounds: CGRect = msg_send![&*rt.ui_view, bounds];
            let scale: f64 = msg_send![&*rt.ui_view, contentScaleFactor];
            let _: () = msg_send![&*rt.layer, setFrame: bounds];
            let w = (bounds.size.width * scale).round().max(1.0);
            let h = (bounds.size.height * scale).round().max(1.0);
            let cur = rt.layer.drawableSize();
            if (cur.width - w).abs() > 1.0 || (cur.height - h).abs() > 1.0 {
                rt.layer.setDrawableSize(CGSize::new(w, h));
                rt.asks.set_scale(scale);
            }
            let (bw, bh) = (bounds.size.width, bounds.size.height);
            let dirty = rt.touch.take_layout_dirty();
            if bw > bh && (dirty || (rt.hud_size.0 - bw).abs() > 1.0 || (rt.hud_size.1 - bh).abs() > 1.0) {
                let subs: Retained<AnyObject> = msg_send![&*rt.ui_view, subviews];
                let count: usize = msg_send![&*subs, count];
                for i in (0..count).rev() {
                    let sub: Retained<AnyObject> = msg_send![&*subs, objectAtIndex: i];
                    let _: () = msg_send![&*sub, removeFromSuperview];
                }
                let cfg = rt.touch.config();
                let (thumb, views) = add_touch_hud(&rt.ui_view, cfg);
                rt.left_thumb = thumb;
                rt.btn_views = views;
                rt.hud_size = (bw, bh);
                rt.prev_mask = 0;
            }

            let cfg = rt.touch.config();
            let hud_alpha = rt.touch.hud_visibility_alpha();
            let subs: Retained<AnyObject> = msg_send![&*rt.ui_view, subviews];
            let sub_cnt: usize = msg_send![&*subs, count];
            for i in 0..sub_cnt {
                let sub: Retained<AnyObject> = msg_send![&*subs, objectAtIndex: i];
                let _: () = msg_send![&*sub, setAlpha: hud_alpha];
            }
            let mask = rt.touch.pressed_mask();
            if mask != rt.prev_mask {
                for idx in 1..crate::controllers::touch::BTN_COUNT {
                    let bit = 1u32 << (idx as u32);
                    let was = (rt.prev_mask & bit) != 0;
                    let now = (mask & bit) != 0;
                    if was != now {
                        if let Some(v) = &rt.btn_views[idx] {
                            let pl = cfg.items[idx];
                            let id = crate::controllers::touch::ControlId::ALL[idx];
                            let (base_w, base_h) = id.base_size();
                            let mult = if now { 0.88 } else { 1.0 };
                            let sc = f64::from(pl.scale) * mult;
                            let rw = base_w * sc;
                            let rh = base_h * sc;
                            let cx = f64::from(pl.x) * bw;
                            let cy = f64::from(pl.y) * bh;
                            let rect = CGRect::new(CGPoint::new(cx - rw * 0.5, cy - rh * 0.5), CGSize::new(rw, rh));
                            let _: () = msg_send![&**v, setFrame: rect];
                            let glayer: Retained<AnyObject> = msg_send![&**v, layer];
                            let _: () = msg_send![&*glayer, setCornerRadius: rh * 0.5];
                            let _: () = msg_send![&**v, setAlpha: if now { 1.0f64 } else { 0.88f64 }];
                        }
                    }
                }
                rt.prev_mask = mask;
            }

            let ([base_x, base_y], [ox, oy]) = rt.touch.left_stick_visual();
            let pl0 = cfg.items[0];
            let sc0 = f64::from(pl0.scale);
            let anchor_cx = f64::from(base_x) * bw;
            let anchor_cy = f64::from(base_y) * bh;
            if !cfg.use_dpad {
                if let Some(base_v) = &rt.btn_views[0] {
                    let (base_w, base_h) = crate::controllers::touch::ControlId::LeftStick.base_size();
                    let rw = base_w * sc0;
                    let rh = base_h * sc0;
                    let rect = CGRect::new(
                        CGPoint::new(anchor_cx - rw * 0.5, anchor_cy - rh * 0.5),
                        CGSize::new(rw, rh),
                    );
                    let _: () = msg_send![&**base_v, setFrame: rect];
                }
            }
            if let Some(thumb) = &rt.left_thumb {
                let stick_cx = anchor_cx + f64::from(ox) * 36.0 * sc0;
                let stick_cy = anchor_cy + f64::from(oy) * 36.0 * sc0;
                let thumb_d = 54.0 * sc0;
                let rect = CGRect::new(
                    CGPoint::new(stick_cx - thumb_d * 0.5, stick_cy - thumb_d * 0.5),
                    CGSize::new(thumb_d, thumb_d),
                );
                let _: () = msg_send![&**thumb, setFrame: rect];
            }
        }
        if let Some((runner, parts, beat, started)) = &mut rt.runner {
            if let Some(most) = rt.asks.take_most_pictures() {
                *beat = Beat::at_rate(Some(most.map(f64::from).unwrap_or(60.0)));
            }
            let elapsed = Instant::now().saturating_duration_since(*started);
            if let Some(cb) = beat.due(elapsed) {
                static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("[ios] on_tick pokrece runner.frame!");
                }
                let Parts { controllers, game, draw } = parts;
                runner.frame(cb, controllers.as_mut(), game.as_mut(), draw.as_mut());
            }
        }
    });
}


unsafe extern "C" fn scene_will_connect(_this: *mut AnyObject, _sel: Sel, scene: *mut AnyObject, _session: *mut AnyObject, _opts: *mut AnyObject) {
    eprintln!("[ios] UISceneDelegate scene:willConnectToSession:options: POZVAN!");
    if scene.is_null() { return; }
    let Some(cfg) = BOOT_CONFIG.with(|c| c.borrow_mut().take()) else {
        RUNTIME.with(|cell| {
            if let Some(rt) = cell.borrow().as_ref() {
                unsafe {
                    let _: () = msg_send![&*rt._ui_window, setWindowScene: &*scene];
                    let _: () = msg_send![&*rt._ui_window, makeKeyAndVisible];
                    eprintln!("[ios] Povezan postojeci UIWindow na UIWindowScene!");
                }
            }
        });
        init_game_if_needed();
        return;
    };
    unsafe {
        let win_cls = AnyClass::get(c"UIWindow").expect("UIWindow");
        let win_alloc: objc2::rc::Allocated<AnyObject> = msg_send![win_cls, alloc];
        let ui_window: Retained<AnyObject> = msg_send![win_alloc, initWithWindowScene: &*scene];
        let bounds: CGRect = msg_send![&*ui_window, bounds];
        let screen: Retained<AnyObject> = msg_send![&*scene, screen];
        let scale: f64 = msg_send![&*screen, scale];
        let max_fps: isize = msg_send![&*screen, maximumFramesPerSecond];
        let hz = if max_fps > 0 { max_fps as f64 } else { 60.0 };

        let view_cls = AnyClass::get(c"SHCustomGameView").expect("SHCustomGameView");
        let view_alloc: objc2::rc::Allocated<AnyObject> = msg_send![view_cls, alloc];
        let ui_view: Retained<AnyObject> = msg_send![view_alloc, initWithFrame: bounds];
        let _: () = msg_send![&*ui_view, setMultipleTouchEnabled: true];
        let _: () = msg_send![&*ui_view, setContentScaleFactor: scale];

        let color_cls = AnyClass::get(c"UIColor").expect("UIColor");
        let black: Retained<AnyObject> = msg_send![color_cls, blackColor];
        let _: () = msg_send![&*ui_view, setBackgroundColor: &*black];

        let vc_cls = AnyClass::get(c"SHCustomViewController").expect("SHCustomViewController");
        let vc_alloc: objc2::rc::Allocated<AnyObject> = msg_send![vc_cls, alloc];
        let vc: Retained<AnyObject> = msg_send![vc_alloc, init];
        let _: () = msg_send![&*vc, setView: &*ui_view];
        let _: () = msg_send![&*ui_window, setRootViewController: &*vc];
        let _: () = msg_send![&*ui_window, makeKeyAndVisible];

        let width_px = (bounds.size.width * scale).round().max(1.0) as u32;
        let height_px = (bounds.size.height * scale).round().max(1.0) as u32;
        let layer = setup_metal_layer(&ui_view, width_px, height_px, scale);
        // HUD se crta u tick-u cim prozor dobije punu landscape velicinu

        let asks = Rc::<WindowAsks>::default();
        asks.set_scale(scale);
        asks.set_in_fullscreen(true);
        asks.set_screen_rate(hz.round() as u32);
        asks.set_most_pictures(cfg.options.most_pictures);
        asks.take_most_pictures();
        asks.set_side_bars(cfg.options.side_bars);

        RUNTIME.with(|cell| {
            *cell.borrow_mut() = Some(RuntimeState {
                _ui_window: ui_window,
                ui_view,
                layer,
                left_thumb: None,
                btn_views: std::array::from_fn(|_| None),
                prev_mask: 0,
                hud_size: (0.0, 0.0),
                asks,
                touch: TouchPad::new(),
                prepare_handle: None,
                open_game: cfg.open_game,
                make: cfg.make,
                options: cfg.options,
                runner: None,
            });
        });

        let app_cls = AnyClass::get(c"UIApplication").expect("UIApplication");
        let shared_app: Retained<AnyObject> = msg_send![app_cls, sharedApplication];
        let delegate: Retained<AnyObject> = msg_send![&*shared_app, delegate];
        let dl_cls = AnyClass::get(c"CADisplayLink").expect("CADisplayLink");
        let dl: Retained<AnyObject> = msg_send![dl_cls, displayLinkWithTarget: &*delegate, selector: sel!(tick:)];
        let rl_cls = AnyClass::get(c"NSRunLoop").expect("NSRunLoop");
        let main_rl: Retained<AnyObject> = msg_send![rl_cls, mainRunLoop];
        let mode = NSString::from_str("NSRunLoopCommonModes");
        let _: () = msg_send![&*dl, addToRunLoop: &*main_rl, forMode: &*mode];
        std::mem::forget(dl);
        eprintln!("[ios] UIScene UIWindow i CADisplayLink aktivni ({width_px}x{height_px} @ {hz}Hz)!");
    }
}

unsafe extern "C" fn config_for_scene(_this: *mut AnyObject, _sel: Sel, _app: *mut AnyObject, session: *mut AnyObject, _opts: *mut AnyObject) -> *mut AnyObject {
    eprintln!("[ios] configurationForConnectingSceneSession POZVAN!");
    unsafe {
        let cfg_cls = AnyClass::get(c"UISceneConfiguration").expect("UISceneConfiguration");
        let name = NSString::from_str("Default Configuration");
        let role: Retained<AnyObject> = msg_send![&*session, role];
        let alloc: objc2::rc::Allocated<AnyObject> = msg_send![cfg_cls, alloc];
        let sc: Retained<AnyObject> = msg_send![alloc, initWithName: &*name, sessionRole: &*role];
        let del_cls = AnyClass::get(c"SHCustomSceneDelegate").expect("SHCustomSceneDelegate");
        let _: () = msg_send![&*sc, setDelegateClass: del_cls];
        Retained::into_raw(sc)
    }
}


unsafe extern "C" fn layout_subviews(view: *mut AnyObject, _sel: Sel) {
    if view.is_null() { return; }
    RUNTIME.with(|cell| {
        let borrow = cell.borrow();
        let Some(rt) = borrow.as_ref() else { return };
        unsafe {
            let v = &*view;
            let bounds: CGRect = msg_send![v, bounds];
            let scale: f64 = msg_send![v, contentScaleFactor];
            let _: () = msg_send![&*rt.layer, setFrame: bounds];
            let w = (bounds.size.width * scale).round().max(1.0);
            let h = (bounds.size.height * scale).round().max(1.0);
            rt.layer.setDrawableSize(CGSize::new(w, h));
            rt.asks.set_scale(scale);
        }
    });
}


unsafe extern "C" fn prefers_status_bar_hidden(_this: *mut AnyObject, _sel: Sel) -> Bool {
    Bool::YES
}

unsafe extern "C" fn prefers_home_indicator_hidden(_this: *mut AnyObject, _sel: Sel) -> Bool {
    Bool::YES
}

fn register_objc_classes() {
    if AnyClass::get(c"SHCustomViewController").is_none() {
        let vc_super = AnyClass::get(c"UIViewController").expect("UIViewController");
        let mut vcb = ClassBuilder::new(c"SHCustomViewController", vc_super).expect("SHCustomViewController builder");
        unsafe {
            vcb.add_method(sel!(prefersStatusBarHidden), prefers_status_bar_hidden as unsafe extern "C" fn(_, _) -> Bool);
            vcb.add_method(sel!(prefersHomeIndicatorAutoHidden), prefers_home_indicator_hidden as unsafe extern "C" fn(_, _) -> Bool);
        }
        vcb.register();
    }
    if AnyClass::get(c"SHCustomGameView").is_none() {
        let view_super = AnyClass::get(c"UIView").expect("UIView");
        let mut vb = ClassBuilder::new(c"SHCustomGameView", view_super).expect("SHCustomGameView builder");
        unsafe {
            vb.add_method(sel!(touchesBegan:withEvent:), touches_began as unsafe extern "C" fn(_, _, _, _));
            vb.add_method(sel!(touchesMoved:withEvent:), touches_moved as unsafe extern "C" fn(_, _, _, _));
            vb.add_method(sel!(touchesEnded:withEvent:), touches_ended as unsafe extern "C" fn(_, _, _, _));
            vb.add_method(sel!(touchesCancelled:withEvent:), touches_ended as unsafe extern "C" fn(_, _, _, _));
            vb.add_method(sel!(layoutSubviews), layout_subviews as unsafe extern "C" fn(_, _));
        }
        vb.register();
    }
    if AnyClass::get(c"SHCustomAppDelegate").is_none() {
        let resp_super = AnyClass::get(c"UIResponder").expect("UIResponder");
        let mut db = ClassBuilder::new(c"SHCustomAppDelegate", resp_super).expect("SHCustomAppDelegate builder");
        if let Some(proto) = AnyProtocol::get(c"UIApplicationDelegate") {
            db.add_protocol(proto);
        }
        unsafe {
            db.add_method(
                sel!(application:willFinishLaunchingWithOptions:),
                did_finish_launching as unsafe extern "C" fn(_, _, _, _) -> Bool,
            );
            db.add_method(
                sel!(application:didFinishLaunchingWithOptions:),
                did_finish_launching as unsafe extern "C" fn(_, _, _, _) -> Bool,
            );
            db.add_method(sel!(tick:), on_tick as unsafe extern "C" fn(_, _, _));
        }
        unsafe {
            db.add_method(
                sel!(application:configurationForConnectingSceneSession:options:),
                config_for_scene as unsafe extern "C" fn(_, _, _, _, _) -> *mut AnyObject,
            );
        }
        db.register();
    }
    if AnyClass::get(c"SHCustomSceneDelegate").is_none() {
        let resp_super = AnyClass::get(c"UIResponder").expect("UIResponder");
        let mut sb = ClassBuilder::new(c"SHCustomSceneDelegate", resp_super).expect("SHCustomSceneDelegate builder");
        if let Some(proto) = AnyProtocol::get(c"UIWindowSceneDelegate") {
            sb.add_protocol(proto);
        }
        unsafe {
            sb.add_method(
                sel!(scene:willConnectToSession:options:),
                scene_will_connect as unsafe extern "C" fn(_, _, _, _, _),
            );
        }
        sb.register();
    }
}

pub fn run_window(
    options: WindowOptions,
    make: impl FnOnce(&IosWindow, &CAMetalLayer, Rc<WindowAsks>) -> Parts + 'static,
) -> Result<(), Box<dyn Error>> {
    start_ui_app(BootConfig { options, make: Some(Box::new(make)), prepare: None, open_game: None })
}

pub fn run_window_after(
    prepare: impl FnOnce() -> Result<(), String> + Send + 'static,
    open_game: impl FnOnce() -> Result<Option<(WindowOptions, Make)>, String> + 'static,
) -> Result<(), Box<dyn Error>> {
    let unset = WindowOptions {
        title: String::new(), width: 0.0, height: 0.0, fullscreen: true,
        frame_latency: 1.0, most_pictures: None, side_bars: false, deadline: None,
    };
    start_ui_app(BootConfig { options: unset, make: None, prepare: Some(Box::new(prepare)), open_game: Some(Box::new(open_game)) })
}


unsafe extern "C" fn uncaught_objc_exception(exc: *mut AnyObject) {
    if !exc.is_null() {
        unsafe {
            let name: Retained<NSString> = msg_send![&*exc, name];
            let reason: Option<Retained<NSString>> = msg_send![&*exc, reason];
            let stack: Retained<AnyObject> = msg_send![&*exc, callStackSymbols];
            let desc: Retained<NSString> = msg_send![&*stack, description];
            eprintln!("[OBJC EXCEPTION] {}: {:?}\n{}", name, reason, desc);
        }
    }
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    fn NSSetUncaughtExceptionHandler(handler: unsafe extern "C" fn(*mut AnyObject));
}

fn start_ui_app(cfg: BootConfig) -> Result<(), Box<dyn Error>> {
    unsafe { NSSetUncaughtExceptionHandler(uncaught_objc_exception); }
    let _mtm = MainThreadMarker::new().ok_or("main thread")?;
    BOOT_CONFIG.with(|c| *c.borrow_mut() = Some(cfg));
    register_objc_classes();
    let delegate_name = NSString::from_str("SHCustomAppDelegate");
    let c_args: Vec<std::ffi::CString> = std::env::args()
        .map(|a| std::ffi::CString::new(a).unwrap_or_default())
        .collect();
    let mut ptrs: Vec<*mut c_char> = c_args.iter().map(|s| s.as_ptr().cast_mut()).collect();
    ptrs.push(std::ptr::null_mut());
    eprintln!("[ios] Pozivam UIApplicationMain sa SHCustomAppDelegate...");
    unsafe {
        UIApplicationMain(
            c_args.len() as c_int,
            ptrs.as_mut_ptr(),
            std::ptr::null(),
            Retained::as_ptr(&delegate_name).cast(),
        );
    }
    Ok(())
}
