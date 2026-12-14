# Engineering Postmortem: Porting Silent Hill Rust Remaster to iOS & iPadOS

## Executive Summary
Porting **Silent Hill Rust Remaster (`v1.5`)** from macOS to iOS/iPadOS (tested on **iPad A16**, 4 GB RAM, iPadOS 27) required solving a series of strict mobile OS constraints that do not exist on desktop macOS—most notably the **20-second `0x8BADF00D` launch watchdog**, **iOS Jetsam ~2.1 GB memory ceiling**, **UIKit `UIScene` window attachment**, and **Metal layer compositing**.

---

## Key Challenges & Root-Cause Resolutions

### 1. The 20-Second `process-launch` Watchdog (`0x8BADF00D`)
* **Symptom**: Running disc conversion synchronously inside `main()` before `UIApplicationMain` caused iOS to terminate the app at exactly `20.00 s` with `0x8BADF00D` (`exhausted real (wall clock) time allowance of 20.00 seconds`).
* **Resolution**: `UIApplicationMain` must initialize and present a `UIWindow` within the first fraction of a second. Heavy disc conversion was offloaded either to a background thread after `UIWindow` presentation or pre-baked on macOS via `prepare-disc-on-mac.sh`.

### 2. iOS Jetsam Memory Termination During Asset Baking (`4 GB RAM` Devices)
* **Symptom**: On iPad A16 (4 GB total system RAM, ~2.1 GB app Jetsam limit), disc conversion terminated abruptly at step 15 (`meshes::stacks`).
* **Root Cause**: `convert::chunks::chunks()` loaded and parsed all ~160 `.IPD` map files into a single `Vec` in RAM simultaneously alongside 79 model libraries and `zstd` level-19 compression buffers.
* **Resolution**: Refactored `chunks::chunks()` into a lazy streaming `Iterator` and lowered `zstd` compression to level `3` with `RAYON_NUM_THREADS=2`. Peak RSS dropped from **>2.1 GB** to **113.3 MB**.

### 3. `winit` Exit Code `26999` & `UIScene` Lifecycle on iPadOS
* **Symptom**: Calling `winit::event_loop::EventLoop::new()` exited immediately with status `26999` on iPadOS without logs.
* **Resolution**: Replaced `winit` on iOS with a native `ClassBuilder` Objective-C runtime layer (`SHCustomAppDelegate` + `SHCustomSceneDelegate`) that explicitly binds the `UIWindow` to the active `UIWindowScene` (`setWindowScene:`) and drives the game loop via a 60 Hz `NSTimer` on `NSRunLoopCommonModes`.

### 4. `UIVisualEffectView` Invisibility Over `CAMetalLayer`
* **Symptom**: Standard `UIVisualEffectView` blur views added over a `UIView` backed by `CAMetalLayer` rendered completely transparent on iOS.
* **Resolution**: Built custom Liquid Glass controls using `UIView` + `CAGradientLayer` specular sheen + translucent dark tint (`rgba(18, 23, 33, 0.50)`) + crisp `1pt` specular borders and `UILabel` glyphs, paired with `UIImpactFeedbackGenerator` haptics.

### 5. Analog Stick 8-Way Locking
* **Symptom**: Emitting both `left_stick` analog coordinates and `Buttons::UP/DOWN/LEFT/RIGHT` simultaneously caused the game's input merger to snap movement to 8 digital directions.
* **Resolution**: Isolated `snap.left_stick` in **Floating Analog** mode so the game receives pure 360-degree analog input, while preserving 8-way digital input in **Classic D-Pad** mode.
