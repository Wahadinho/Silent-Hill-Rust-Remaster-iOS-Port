# Building & Installing Silent Hill: RR for iOS / iPadOS

This guide walks through building **`Silent_Hill_RR_Lite.ipa`** from source on an Apple Silicon Mac and installing it on an iPad or iPhone (iOS / iPadOS 16.0 or later).

---

## 1. Prerequisites

### Hardware & Software
* **Mac with Apple Silicon** (`M1` / `M2` / `M3` / `M4`) running **macOS 14.0+**
* **Xcode Command Line Tools** (`xcode-select --install`)
* **Rust Toolchain (`1.88+`)** with the iOS ARM64 target installed:
  ```bash
  rustup target add aarch64-apple-ios
  ```
* **Target Device**: iPhone or iPad running **iOS / iPadOS 16.0+** (4 GB RAM or higher recommended; tested on iPad A16)
* **Sideloading Tool**: FlareStore, AltStore, SideStore, or Sideloadly
* **Your Own Game Disc**: Redump image of *Silent Hill* (USA, `SLUS-00707`, Rev 1 / v1.1) consisting of `.bin` and `.cue` files

---

## 2. Clone Upstream `v1.5` & Apply the iOS Patch

1. Clone the upstream repository and check out the `v1.5` commit (`605a444`):
   ```bash
   git clone https://github.com
   cd Silent-Hill-Rust-Remaster-iOS-Port
   git checkout 605a444
   ```

2. Apply the iOS port patch from this repository:
   ```bash
   # (iOS port is already applied on main branch!)
   ```

---

## 3. Convert Your Disc Image on macOS (Recommended)

While the iOS app includes the disc converter, pre-converting the disc on macOS takes ~15 seconds (and ~10 minutes for full per-room contact shadow baking) versus significantly longer on mobile hardware, and avoids temporary storage spikes on your device:

```bash
./tools/ios/prepare-disc-on-mac.sh \
  "/path/to/Silent Hill (USA).cue" \
  "\$HOME/Desktop/SilentHill-iOS-Data"
```

When complete, you will have a self-contained **`data/`** folder (~1.9 GB) at `~/Desktop/SilentHill-iOS-Data/data`.

---

## 4. Build `Silent_Hill_RR_Lite.ipa`

Run the automated packaging script from inside the `silent-hill-rust-remaster` directory:

```bash
./tools/ios/build-ipa.sh
```

### What `build-ipa.sh` Does:
1. Generates all required iOS and iPadOS `AppIcon` PNG assets from `assets/icon.png` via `sips`.
2. Writes a validated `Info.plist` configured for:
   * Display Name: **`Silent Hill: RR`**
   * Category: **`public.app-category.games`**
   * Apple **Game Mode** (`GCSupportsGameMode`, `LSSupportsGameMode`, `GCSupportsControllerUserInteraction`)
   * Exclusive Fullscreen Landscape orientation (`UIRequiresFullScreen`, `UIStatusBarHidden`, `UIViewControllerBasedStatusBarAppearance = false`)
   * iOS Files app access (`UIFileSharingEnabled`, `LSSupportsOpeningDocumentsInPlace`)
3. Compiles the `app` crate in `--release` mode targeting `aarch64-apple-ios` with `IPHONEOS_DEPLOYMENT_TARGET=16.0`.
4. Packages the signed-ready bundle into **`Silent_Hill_RR_Lite.ipa`**.

---

## 5. Sideloading & First Launch on iPad / iPhone

1. **Install the `.ipa`**: Sideload `Silent_Hill_RR_Lite.ipa` onto your iPad/iPhone using **FlareStore**, **AltStore**, **SideStore**, or **Sideloadly**.
2. **Copy `data/` into the App Sandbox**:
   * Open the **Files** app on your iPad/iPhone (or connect via Finder on macOS).
   * Navigate to **On My iPad → Silent Hill: RR**.
   * Copy the pre-built **`data`** folder directly into **Silent Hill: RR** (so the path is `Silent Hill: RR/data`).
3. **Launch & Configure**:
   * Open **Silent Hill: RR**. Apple **Game Mode** will engage automatically.
   * Controls automatically fade out during cutscenes or after 3.5 seconds of inactivity and reappear on touch. Tap **`HUD`** along the top edge at any time to customize individual button positions, button sizes, or switch between **Auto-Hide / Always On** and **Floating 360° Analog / Classic D-Pad**.
   * Access **OPTION** on the title screen to configure widescreen graphics settings (*Resolution, Screen Scale, Lighting, Grounding, Sound: Clear/Original, Brightness*).
