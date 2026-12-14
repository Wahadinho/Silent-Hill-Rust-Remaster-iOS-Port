# Silent Hill: RR — Native iOS & iPadOS Metal Port (`v1.5`)

A native **iOS and iPadOS** port of **Silent Hill Rust Remaster (`v1.5`)** — bringing the original 1999 PlayStation survival-horror classic natively to Apple A-series and M-series mobile devices via **Metal**, **UIKit**, and **CoreAudio**. This is not an emulator: no PlayStation BIOS or CPU/GPU emulation layer is used.

---

## Credits & Acknowledgments

* **Original Rust Remaster & Engine (`majbal87`)**: Full credit and deep gratitude to **[majbal87](https://github.com/majbal87/silent-hill-rust-remaster)** for creating *Silent Hill Rust Remaster* — rewriting the entire game engine, Metal renderer, per-pixel flashlight lighting, baked contact shadows, true widescreen projection, and native audio synthesizers from scratch in Rust. This iOS/iPadOS port builds directly upon `majbal87`'s `v1.5` release.
* **Decompilation Community (`silent-hill-decomp`)**: Special thanks to the `silent-hill-decomp` contributors whose reverse-engineering work made native ports possible.
* **AI Engineering Disclosure**: Porting the windowing and lifecycle layer from `winit`/macOS to native iOS `UIApplicationMain` / `UISceneDelegate`, designing the Liquid Glass touch HUD, diagnosing iOS Watchdog and Jetsam memory limits, and authoring the build scripts and documentation were developed with **AI engineering assistance**.

---

## Key Features on iOS & iPadOS

* **Native Metal Graphics (`wgpu` + `CAMetalLayer`)**: Renders at locked **60 FPS** (up to **120 Hz** ProMotion) with a true depth buffer, perspective-correct textures, sub-pixel vertex precision, per-pixel flashlight illumination, and pre-baked contact grounding.
* **True Widescreen Support (`v1.5`)**: Rooms, environments, and zoomed-in paper maps expand naturally across full iPad and iPhone widescreen displays without stretching.
* **Ergonomic Liquid Glass Touch HUD**:
  * **Cinematic Auto-Hide (`VISIBILITY: AUTO-HIDE (4s)` / `ALWAYS ON`)**: Controls smoothly fade to `0%` opacity after 3.5 seconds of touch inactivity—leaving FMVs, in-engine cutscenes, and exploration completely unobstructed—and reappear instantaneously upon touch.
  * **Floating 360° Analog / Classic D-Pad Toggle**: Pure 360-degree floating analog stick that spawns directly beneath your left thumb anywhere on the left side of the screen, or switchable to an 8-way classic D-Pad.
  * **Mobile Thumb-Arc & Aim Toggle**: `AIM` (`R2` Toggle for effortless one-thumb aiming and shooting with `✕`), `CAM` (`L2`), and `◀ STEP` / `STEP ▶` (`L1` / `R1`) positioned within natural thumb reach.
  * **Per-Button Live HUD Editor (`HUD` button)**: Tap and drag any individual control anywhere on screen, resize each button independently (`65%`–`150%`), toggle Auto-Hide or Analog/D-Pad mode, and save layouts automatically to `Documents/touch_layout_v3.txt`.
  * **Tactile & Visual Feedback**: Real-time button press compression and native iOS `UIImpactFeedbackGenerator` haptics.
* **Apple Game Mode & Exclusive Fullscreen**: Configured with `GCSupportsGameMode`, `LSSupportsGameMode`, `UIViewControllerBasedStatusBarAppearance = false`, hidden status bar, and auto-hiding Home indicator.
* **Physical Gamepad Support**: Works seamlessly with wireless DualSense, DualShock 4, and Xbox controllers alongside touch input.

---

## Touch Controls Reference

* **`Move Stick / D-Pad` (Left)**: 360° floating analog movement or classic 8-way tank/2D directional pad.
* **`◀ STEP` / `STEP ▶` (`L1` / `R1`)**: Quick sidestep left and right, positioned directly above the left stick.
* **`✕` (`Cross`)**: Action, investigate, fire weapon (while `AIM` is active), and menu confirm.
* **`□` (`Square`)**: Hold to run, reload weapon, or go back in menus.
* **`○` (`Circle`)**: Toggle flashlight on/off or cancel in menus.
* **`△` (`Triangle`)**: Open town/building paper map or cancel.
* **`AIM` (`R2` Toggle)**: Latching aim toggle—tap once to ready weapon and highlight, tap again to lower.
* **`CAM` (`L2`)**: Center camera behind Harry.
* **`ITEM` (`Select`)**: Open Inventory screen (also provides access to in-game Options).
* **`START` (`Start`)**: Pause gameplay or start from the title screen.
* **`HUD` (Top Bar)**: Open the live Liquid Glass HUD customizer (`SIZE`, `MOVE MODE`, `VISIBILITY`, `RESET ALL`, `SAVE & DONE`).

---

## Quick Start & Build Guide

> **Legal Notice**: No copyrighted Konami assets, PlayStation BIOS files, or disc images are included in this repository. You must supply your own legal US Redump disc image of *Silent Hill* (`SLUS-00707`, Rev 1 / v1.1, `.bin` + `.cue`).

1. **Clone This Repository**:
   ```bash
   git clone https://github.com/Wahadinho/Silent-Hill-Rust-Remaster-iOS-Port.git
   cd Silent-Hill-Rust-Remaster-iOS-Port
   ```

2. **Prepare Game Data on macOS**:
   Convert your `.cue`/`.bin` image on an Apple Silicon Mac to generate the pre-baked `data/` folder (~1.9 GB):
   ```bash
   ./tools/ios/prepare-disc-on-mac.sh "/path/to/Silent Hill (USA).cue" "\$HOME/Desktop/SilentHill-iOS-Data"
   ```

3. **Build `Silent_Hill_RR_Lite.ipa`**:
   Compile the ARM64 iOS release binary and package the `.ipa` bundle:
   ```bash
   ./tools/ios/build-ipa.sh
   ```

4. **Sideload & Transfer `data/`**:
   * Install `Silent_Hill_RR_Lite.ipa` onto your iPad or iPhone (iOS/iPadOS 16.0+, 4 GB RAM or higher recommended) via **FlareStore**, **AltStore**, **SideStore**, or **Sideloadly**.
   * Open the **Files** app on your device and copy the `data` folder into **On My iPad → Silent Hill: RR** (`Silent Hill: RR/data`).

For full step-by-step instructions, see **[docs/BUILD.md](docs/BUILD.md)**.

---

## Architecture & iOS Engineering Highlights

* **Native `UIApplicationMain` & `UISceneDelegate` (`engine/platform/src/ios.rs`)**: Bypasses `winit` iPadOS scene exit issues (`26999`) using custom Objective-C classes registered via `objc2::runtime::ClassBuilder` and driven by a 60 Hz `NSTimer` on `NSRunLoopCommonModes`.
* **Low-Memory Streaming Asset Pipeline (`convert/src/chunks.rs`)**: Refactored `.IPD` room parsing into a lazy streaming iterator with `zstd` level-3 compression, reducing peak RAM from `>2.1 GB` to `~113 MB` so 4 GB iPads never hit iOS Jetsam limits.
* **Watchdog-Safe Startup (`app/src/window.rs`)**: Defers heavy Metal shader permutation pre-compilation (`make_ahead`) in favor of on-demand pipeline compilation so the first frame presents well within iOS's 20-second `0x8BADF00D` launch limit.

Read the full technical details in **[docs/FIXES.md](docs/FIXES.md)** and **[docs/POSTMORTEM.md](docs/POSTMORTEM.md)**.

---

## Repository Layout

* `README.md` — Project overview, controls reference, credits, and AI disclosure
* `docs/BUILD.md` — Complete macOS build, disc preparation, and sideloading guide
* `docs/FIXES.md` — Detailed changelog of all iOS platform and memory fixes
* `docs/POSTMORTEM.md` — Engineering postmortem covering Watchdog, Jetsam, `UIScene`, and Metal HUD solutions
* `tools/ios/build-ipa.sh` — Automated icon generator, `Info.plist` builder, and `.ipa` packager
* `tools/ios/prepare-disc-on-mac.sh` — macOS disc conversion and contact-shadow baking helper
* `tools/ios/silent-hill-ios.patch` — Unified patch against upstream `v1.5`
* `assets/icon.png` — Source 1024×1024 app icon
* `LICENSE` & `COPYRIGHT.md` — GNU General Public License v3.0 (GPL-3.0)

---

## License

Licensed under the **GNU General Public License v3.0 (GPL-3.0)**. See [LICENSE](LICENSE) and [COPYRIGHT.md](COPYRIGHT.md) for full copyright and license terms.
