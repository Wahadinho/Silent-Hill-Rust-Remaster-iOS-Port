# Technical Changelog & iOS Fixes (`FIXES.md`)

This document details every engineering modification required to port **Silent Hill Rust Remaster (`v1.5`)** from macOS (`AppKit` / `winit`) to native **iOS & iPadOS (`UIKit` / `Metal` / `CoreAudio`)**.

---

## 1. Platform Windowing & Lifecycle (`engine/platform/src/ios.rs`)
* **Replaced `winit` with Native `UIApplicationMain` + `ClassBuilder`**: On modern iPadOS (`17+` / `27`), `winit 0.30` fails during `EventLoop::new()` with exit code `26999` due to scene lifecycle assumptions. We registered `SHCustomAppDelegate`, `SHCustomSceneDelegate`, `SHCustomViewController`, and `SHCustomGameView` directly via `objc2::runtime::ClassBuilder`.
* **Dual `UIWindow` & `UIWindowScene` Attachment**: Implemented both `application:didFinishLaunchingWithOptions:` and `scene:willConnectToSession:options:` so the `UIWindow` attaches cleanly to the active `UIWindowScene` on iPads with or without Stage Manager.
* **60 Hz `NSTimer` on `NSRunLoopCommonModes`**: Scheduled the frame loop on the main run loop after scene attachment to guarantee steady 60 FPS frame delivery (`Beat::at_rate`) without missed ticks during orientation transitions.
* **Exclusive Fullscreen**: Implemented `prefersStatusBarHidden` and `prefersHomeIndicatorAutoHidden` on `SHCustomViewController` alongside `UIViewControllerBasedStatusBarAppearance = false` in `Info.plist`.

---

## 2. Memory & Watchdog Optimizations (`convert/`, `app/src/main.rs`, `app/src/window.rs`)
* **Streaming Chunk Iterator (`convert/src/chunks.rs`, `meshes.rs`, `pictures3d.rs`)**: Converted `chunks::chunks(disc)` from collecting all ~160 `.IPD` map chunks into a single `Vec` (>2.1 GB peak RSS, triggering iOS Jetsam termination on 4 GB RAM devices like iPad A16) into a lazy `impl Iterator` that processes and frees one room at a time (~113 MB peak RSS).
* **Zstd Compression & Thread Cap (`convert/src/lib.rs`, `app/src/main.rs`)**: Lowered `zstd` compression level from `19` to `3` on iOS and capped `RAYON_NUM_THREADS=2` to prevent high-memory dictionary allocations during asset baking.
* **Automatic Sandbox Cleanup (`app/src/main.rs`)**: Added `cleanup_ios_temp` to remove abandoned `data.converting-*` / `data.grounding-*` directories on startup and `cleanup_ios_disc` to delete consumed `.bin`/`.cue` images after successful conversion.
* **v1.5 Existing `data/` Compatibility (`app/src/main.rs`)**: Checked `convert::is_current(&data)` so existing pre-built `data/` folders work immediately without requiring the optional `sound-exact` sub-folder when playing in Clear audio mode.
* **On-Demand Metal Shader Compilation (`app/src/window.rs`)**: Bypassed blocking upfront `make_ahead` compilation of all 6,905 shader permutations on iOS (`8 MB` stack size on the `"the drawing"` thread) so the first frame renders in `< 0.5 s` while pipelines compile lazily.

---

## 3. Ergonomic Liquid Glass Controls (`engine/platform/src/controllers/touch.rs`)
* **Pure 360° Floating Analog vs. Classic D-Pad**: Separated analog stick output (`snap.left_stick`) from digital D-Pad flags (`snap.up/down/left/right`) so **Floating Analog** mode provides true, unrestricted 360-degree movement without snapping to 8 directions.
* **Aim (`R2`) Toggle**: Made `AIM` (`R2`) a latching toggle button that highlights when active, allowing one-thumb aiming while pressing `✕` to fire.
* **Ergonomic Mobile Thumb-Arc & Step Placement**: Positioned `✕`, `□`, `○`, `△`, and `AIM` along a natural right-thumb arc, and placed `◀ STEP` (`L1`) and `STEP ▶` (`R1`) directly above the left analog stick.
* **Per-Button Live Customization & Persistence**: Every control (`11` total) has independent `(x, y)` coordinates and scale (`65%`–`150%`), editable in real time via the `HUD` button and saved to `Documents/touch_layout_v3.txt`.
* **Cinematic Auto-Hide HUD**: Smoothly fades controls to `0%` opacity after 3.5 seconds of touch inactivity (such as during FMVs and in-engine cutscenes) and restores them instantaneously upon touch, configurable via `VISIBILITY: AUTO-HIDE (4s)` / `ALWAYS ON`.
* **Tactile & Visual Feedback**: Added `UIImpactFeedbackGenerator` haptics and visual scale/alpha compression (`0.88x`) on every button press.
