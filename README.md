# Silent Hill Rust Remaster (Rust Port)

<p align="center"><img src="app/macos/AppIcon.png" width="360" alt="Silent Hill Rust Remaster"></p>

This is the original Silent Hill (PlayStation, 1999) as a native Mac app, rewritten in Rust. It isn't an emulator. The
game runs natively, and its 3D is drawn by a new engine written for this app.

## Download and play

### [Download the app: Silent Hill Rust Remaster 1.5 (.dmg)](https://github.com/majbal87/silent-hill-rust-remaster/releases/download/v1.5/Silent-Hill-Rust-Remaster-1.5.dmg)

If you only want to play, this download is all you need; you don't need the source code. The app is built by GitHub
Actions from the source in this repository, and GitHub signs a record of that build, so anyone can check where a
download came from ([how to check](#sharing-it)).

You can also go to the [Version 1.5 release page](https://github.com/majbal87/silent-hill-rust-remaster/releases/tag/v1.5), which has the app and the two guides in one place.

1. Download the app above, open the download and drag Silent Hill Rust Remaster onto Applications.
2. Open the app. The first time, the Mac will stop it from opening.
   [Guide 1: how to install and play](https://github.com/majbal87/silent-hill-rust-remaster/releases/download/v1.5/1-How-to-install-and-play.html) shows what to do.
3. Point it at your own copy of the game. You only do this once: it builds everything it needs from that, and then
   you play.

You'll need a Mac with Apple Silicon and macOS 14 or later, plus your own copy of the game: the US release,
SLUS-00707, version 1.1, as a Redump image (the `.bin` and the `.cue`). The game isn't included in the app.

[Guide 2: what is new in the Remaster](https://github.com/majbal87/silent-hill-rust-remaster/releases/download/v1.5/2-What-is-new-in-the-Remaster.html) goes through every addition, with pictures. Both
guides are web pages, so download them and open them in your browser. From 1.4 on, every version's download stays on
the [Releases page](https://github.com/majbal87/silent-hill-rust-remaster/releases).

## Watch it

If you'd like to see it before downloading, you can [watch the Remaster on YouTube](https://www.youtube.com/watch?v=xMH4Nec44WY).

**Version 1.5: the new features**

[![Silent Hill Rust Remaster 1.5 on video](https://img.youtube.com/vi/xMH4Nec44WY/maxresdefault.jpg)](https://www.youtube.com/watch?v=xMH4Nec44WY)

**The earlier video, from before 1.5**

[![Silent Hill Rust Remaster on video, the earlier video](https://img.youtube.com/vi/WkL1p0RmMbk/maxresdefault.jpg)](https://www.youtube.com/watch?v=WkL1p0RmMbk)

## What you get

I tried to keep it the game you remember. It still runs at its original 30 steps a second, so enemies, puzzles and
cutscenes behave the way they did on the PlayStation. Only the picture is drawn at your screen's own rate (60, 120, up
to 240).

- Native resolution, up to 4K. The 3D is drawn with sub-pixel positions, perspective-correct textures and a real depth
  buffer, so it doesn't wobble, the textures don't warp, and nothing like PGXP is needed. The textures are the original
  ones, not filtered.
- HDR that adjusts to your screen by itself.
- The flashlight is lit per pixel, and there are baked contact shadows where things meet the floor and the walls.
- Full colour without banding, with a fine grain of the original dither kept on top (Jitter in the settings).
- Effects like fire, flares, lightning and smoke are still dithered the original way, only finer (Original Fine in
  the settings). In plain full colour they didn't look right, and the dither gives them more depth and texture.
- The paper maps are redrawn so you can read the street and room names.
- PS5 controller support: vibration, trigger resistance on the guns, and sounds from the controller's own speaker
  (when it's connected with its cable).
- Loading is instant, and about twenty of the original's bugs are fixed.
- Almost every addition to the look, and every one on the controller, can be switched off in the menus. Setting Look
  to Original draws the same 3D the PlayStation's way: the original resolution, snapped vertices, warped textures, and
  the 15-bit colour with the dither. HDR, Black Level and Clear Maps have their own rows and are switched off
  separately. It gets close, but it isn't pixel for pixel the PS1: it's the PlayStation's rules on a modern engine, and
  it still sorts with the depth buffer.

## The story

This started in October. I just wanted to play Silent Hill again, as good as I remembered it. The first versions
turned the decompilation's C into Rust and added a few features on top, but underneath, the game still ran on a
modelled PlayStation. In the end it was a fancy emulation, and I wasn't satisfied with that.

So it grew from playing a game into remastering one and fine-tuning it. The heavy work was in November. I started over
to make it fully native and tried different ways of porting it until one really worked. That gave it a real 3D engine
with a true depth buffer, one you can add features to. Once the game ran, the features went in. Then came two weeks of
optimizing and fixing bugs, which got it to where it is now.

I tried to bring it to the level of an official release, the kind of polish you'd expect if a company had put it out.
In my humble opinion it gets close. I'm sure some bugs are still in there, so if you find one, please tell me on the
[Issues page](https://github.com/majbal87/silent-hill-rust-remaster/issues) and I'll fix it. The goal hasn't changed:
the game as good as people remember it.

## Credit

This is built on [silent-hill-decomp](https://github.com/shdecompilations/silent-hill-decomp), the community
decompilation, and it would not exist without it. The game's rules here are its C code, translated into Rust (2026)
and joined to a new engine written for this app (drawing, sound, window and controller). The silent-hill-decomp
authors are not involved in this project and don't endorse it.

## Sharing it

You're welcome to share it, fork it and build on it; that is what the source is here for. If you do, please keep my
name on it and link back to this page. [COPYRIGHT.md](COPYRIGHT.md) says who made what.

The app I release comes only from the [Releases page](https://github.com/majbal87/silent-hill-rust-remaster/releases)
here. A build from anywhere else isn't mine.

From 1.5 on, GitHub Actions builds the app from the tagged source, and each release's files carry GitHub's signed
record of the build that made them. With the GitHub CLI you can check a download, for example:

```sh
gh attestation verify Silent-Hill-Rust-Remaster-1.5.dmg -R majbal87/silent-hill-rust-remaster
```

# The source

Everything from here down is for anyone who wants to read the code, build it or change it. The tag `v1.5` is the
exact source the Version 1.5 app was built from: GitHub Actions built it from that tag
(`.github/workflows/release.yml`), and the run's log on the Actions page shows every step. The tag `v1.4` is the
source of Version 1.4; the notices at the top of the files and `COPYRIGHT.md` were added after it, with no code
changed.

It isn't an emulator. No PlayStation processor, BIOS or program runs in it, and none ships with it. Where the game's
look and sound depend on how the console's chips behaved (the sound chip's reverb and envelopes, the graphics chip's
blends and colour steps, its fixed-point maths, its frame rate), that behaviour is written again, natively.

## The work

silent-hill-decomp has its own goal: to recover the original program exactly as it ran on the PlayStation, written for
that console's own libraries and chips. It does exactly that. Making a native app is a different job. Building one on
top of it meant:

- translating the game's rules into Rust (about 180,000 lines, including their tests and notes), and keeping them
  faithful on purpose so enemies, puzzles and cutscenes behave the way they do on the console;
- replacing everything under them with a new engine (about 50,000 lines): drawing on Metal, the sound, the window, the
  clock and the controller;
- a disc reader (about 19,000 lines) that turns the player's own disc into the app's files: models, animations,
  pictures, sounds, voices, music and movies;
- drawing the picture at the screen's own resolution and refresh rate (up to 4K, 60 to 240 a second) while the game
  keeps running at its original 30 steps a second, which is what normally breaks this game;
- and at the end, two weeks of optimizing and fixing bugs, about 1,800 automated tests in this tree, and the whole game
  replayed and compared before each release.

There are other ports of the game too. [SH1PC](https://github.com/SlickAmogus/sh1pc) was made for Windows first, with
Linux and macOS builds in progress, and it runs the decompilation's C code on a layer that re-creates the PlayStation's
libraries. This one goes a different way: there's no PlayStation layer underneath, the rules are in Rust, and it runs
on an engine written for the Mac.

I never wanted only a port that plays. I wanted a polished one, so the look, the sound and the feel of the controller
were tuned scene by scene, and every addition was checked against the original so the game itself stays the game.

## What's in here

| Folder | What it is |
| --- | --- |
| `game/` | The game's rules: Harry, the enemies, the rooms' events, the menus and screens. |
| `engine/core/` | The engine's plain interfaces: what the game asks to be drawn and played, the settings, the saves. |
| `engine/gpu/` | The renderer: the real 3D scene and the 2D screens on the graphics card (wgpu on Metal), HDR, the flashlight per pixel, the baked grounding. |
| `engine/sound/` | The sound, Clear (as the game starts): the game's voices and music rendered in floating point at any output rate. |
| `engine/sound-exact/` | The sound, Original: the PlayStation's own sound rules, written again natively, in whole numbers at 44,100 a second. |
| `engine/platform/` | The loop, the window, the screen's clock and the controllers. |
| `convert/` | The disc reader: reads the player's own disc image once into the app's files. |
| `app/` | The Mac app: the first open, the window, and `app/inside/`, what the app carries (its start settings, the redrawn paper maps, the flashlight and the radio Harry wears). |
| `vendor/wgpu-hal-25.0.2/` | wgpu-hal 25.0.2 as published, with three changes, listed in `vendor/wgpu-hal-25.0.2.md`. |
| `tools/` | The scripts that make the app from a build. |

The comments in the code are the working notes from the build, left as they were. They talk about "the owner" (who the
app was made for) and "the lead" (who ran the work), and about "the translation", "Version 1" and "Version 2" (this
project's earlier builds, which the rules were checked against). "SH Studio" is the tool the looks were tuned in; it isn't part of
this tree, but it will be shared at a later date. "The Efficient game" is the build this app was made from. The
comments also point at notes and reference folders (`docs/`, `reference/`, `work/`) that aren't part of this tree.

## Building

You need:

- a Mac with Apple Silicon, macOS 14 or later;
- Apple's Command Line Tools (`xcode-select --install`): the C compiler, the linker and `python3`;
- Rust 1.88 or later (built with 1.98.1);
- a network connection for the first build, which downloads the libraries from crates.io.

```sh
sh tools/pack-app.sh out              # builds, then makes out/app.noindex/Silent Hill Rust Remaster.app (about 7 minutes)
cargo build --release -p app          # or only the program: target/release/silent-hill-remaster (about 3 minutes)
```

The release image itself is made by `tools/release/build.sh`, the same script GitHub Actions runs.

It's Mac only, because it draws with Metal.

The released app also carries two things that are made from the build. They aren't source, so they're not in this
tree. One is the drawing programs, compiled ahead of time (`tools/pack-programs/pack.sh`; it needs the full Xcode's
Metal toolchain and a game the app has already prepared from your disc). The other is the grounding, baked from that
prepared game. The app works the same without them; its first start and its preparation just take longer. The top of
`tools/pack-app.sh` says how to supply them. The release build on GitHub can make neither (both need a prepared disc
and the Mac's graphics card, and a runner has neither), so it takes the two from Version 1.4's released image, byte for
byte, each file checked against its sha256 (`tools/release/fetch-carried.sh`, `tools/release/carried.sha256`), and
its log says so. Version 1.5 carries the same two as 1.4.

## Versions

From 1.4 on, every version gets a Release with its `.dmg`, and a tag on the source it was built from. Versions 1.0 to
1.3 weren't published here.

- **1.5** (Dec 13, 2026): Widescreen, with the room carried on where a set used to end at the side; things drawn from
  twice as far, so nothing pops in near you; a Sound row: Clear, as the game starts, or Original, new, the
  PlayStation's own sound made natively; the Options list laid out like the Graphics page; the paper map zoomed in
  fills a wide screen; Uninstall in two ways; the app built by GitHub Actions from the tagged source.
- **1.4** (Dec 5, 2026): at the Twinfeeler's pit the fallen grating no longer flickers with the sand.
- **1.3** (Dec 5, 2026): the fixes of a complete review of the game; the Brightness screen shows HDR with two real
  pictures side by side; a Square press made while the gun comes down is kept.
- **1.2** (Dec 4, 2026): HDR fits every screen by itself; HDR PEAK reads in per cent, with AUTO ADJUST under it.
- **1.1** (Dec 4, 2026): Apple's performance overlay starts hidden; Shift F9 shows it.
- **1.0** (Dec 3, 2026): the first shared version: graphics settings switch at once, the performance readout, the
  reload by hand on Square, the version on the title screen.

## Licence

GNU General Public License, version 3 (the file `LICENSE`), the licence of silent-hill-decomp, whose notice is kept:

    Copyright (C) 2026 shdecompilations
    This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
    License as published by the Free Software Foundation, version 3.

The translation into Rust and everything else here: Copyright (C) 2026 Majbal87, under the
same licence, with no warranty. `COPYRIGHT.md` says who holds what.

The libraries the app is built from keep their own licences; the app carries every one's notice
(`tools/licences/`, `app/macos/licences/`). `vendor/wgpu-hal-25.0.2/` is under its own (MIT or Apache 2.0).

Silent Hill is a trademark of Konami Digital Entertainment. This project is not made, supported or endorsed by Konami.
The game is Konami's. This tree holds none of the disc's files (pictures, models, sounds, movies) except: the paper maps in `app/inside/`, redrawn from the
game's own so their names can be read; the flashlight and the radio from the game's item screen, also there; and the
app's icon, made from the game's title picture.
