#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# Builds the shareable app: one bundle that carries inside itself everything the game uses that is not the player's own
# disc or saves (app/inside/, read by app/src/inside.rs: the owner's looks, effects and feel, Harry's flashlight and
# radio, Clear Maps' pictures, the X note's place), named by APP_NAME in app/src/main.rs, with the icon
# (app/macos/AppIcon.icns). Nothing of this Mac goes in: no disc path, none of the owner's settings files or saves.
# Apple Silicon, signed ad hoc (another Mac's Gatekeeper asks before opening it).
# usage: sh tools/pack-app.sh [folder] [records] [programs]   (folder: default work/pack-inside; never /Applications)
# records: a prepared records folder (an app folder's data/, only read) whose finished grounding the bundle carries
# (its grounding/ and grounding-objects/, stamps included, and its converted.txt, in inside/records/; grounding.rs), so a
# new player's preparation puts it in instead of tracing it. It must be prepared by this build (the converter's and the
# bake's versions here); none given, the bundle carries none and a new player's preparation traces it, as before. Large,
# so never in the tree.
# programs: the programs file made from this very build by tools/pack-programs/pack.sh (each drawing program's first
# compile stage, made ahead; engine/gpu/src/programs.rs), carried as Contents/Resources/programs.pack, so a player's Mac
# makes only the second stage: a first start of seconds, a Graphics switch at once. A file made from a build whose
# shaders differ serves only the programs that did not change (the rest are made as before: slower, never wrong).
# None given, the bundle carries none and every program is made on the player's Mac as before. Large (about 140 MB),
# so never in the tree.
# The bundle goes in <folder>/app.noindex/, a folder Spotlight does not search, so the owner's Spotlight shows only his
# installed games. Prints the bundle's path. The download's disk image is made of it by tools/pack-image.sh.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
name=$(sed -n 's/^const APP_NAME: &str = "\(.*\)";$/\1/p' "$root/app/src/main.rs")
[ -n "$name" ] || { echo "pack-app: no APP_NAME in app/src/main.rs" >&2; exit 1; }
out=${1:-$root/work/pack-inside}
case "$out" in /Applications*) echo "pack-app: never into /Applications" >&2; exit 1;; esac
records=$2
programs=$3
if [ -n "$programs" ]; then
  [ "$(head -c 8 "$programs" 2>/dev/null)" = SHPROGS2 ] || { echo "pack-app: $programs is not a programs file (tools/pack-programs/pack.sh makes one)" >&2; exit 1; }
  # (Only its first bytes here, before the build; read back whole by the build's own program once it is built, below.)
fi
if [ -n "$records" ]; then
  # This build's stamps, from its own source: the converter's version, the bake's two and the bus's roof's.
  stamp() { sed -n "s/^\(pub(crate) \)\{0,1\}const $2: &str = \"\(.*\)\";$/\2/p" "$root/$1"; }
  converter=$(stamp convert/src/disc.rs CONVERTER_VERSION)
  rooms=$(stamp app/src/grounding.rs VERSION)
  objects=$(stamp app/src/grounding.rs OBJECTS_VERSION)
  fades=$(stamp app/src/grounding.rs FADES_VERSION)
  [ -n "$converter" ] && [ -n "$rooms" ] && [ -n "$objects" ] && [ -n "$fades" ] || { echo "pack-app: this build's stamps not found in its source" >&2; exit 1; }
  unprepared() { echo "pack-app: $records is not prepared by this build: $1. Prepare it with this build, or give no records (the bundle then traces)." >&2; exit 1; }
  grep -qx "converter=$converter" "$records/converted.txt" 2>/dev/null && grep -q '^disc=' "$records/converted.txt" || unprepared "its records are not this converter's ($converter)"
  [ "$(cat "$records/grounding/baked" 2>/dev/null)" = "$rooms" ] || unprepared "its rooms' grounding is not this bake's version"
  [ "$(cat "$records/grounding-objects/baked" 2>/dev/null)" = "$objects" ] || unprepared "its still objects' grounding is not this bake's version"
  [ "$(cat "$records/grounding/bus-roof" 2>/dev/null)" = "$fades" ] && [ "$(cat "$records/grounding-objects/bus-roof" 2>/dev/null)" = "$fades" ] || unprepared "its grounding has not the bus's roof's step"
fi
# The builder's home folder (their user name) is kept out of the program: the paths the compiler writes into it (in
# its error messages) are renamed, so a shared app names nobody.
# The build runs at background priority, so the Mac stays free for other work; PACK_FULL_SPEED=1 (a machine that does
# nothing else, the release workflow's) builds at normal priority. The program is the same either way.
priority="taskpolicy -b"; [ "$PACK_FULL_SPEED" = 1 ] && priority=
RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/builder" \
  $priority cargo build --release -p app --manifest-path "$root/Cargo.toml" >&2
if [ -n "$programs" ]; then
  # The programs file read back by this build's own program (--check-programs: every library whole and stamped macOS
  # 14.0), as tools/dev-app.sh and tools/install-app.sh do: its first 8 bytes alone let a file cut short (every program
  # past the cut made on the player's Mac, "Mixed compilation" at every start) or one stamped for a newer macOS (refused
  # whole on macOS 14 and 15) into the shared app unnoticed.
  "$root/target/release/silent-hill-remaster" --check-programs "$programs" >&2 \
    || { echo "pack-app: $programs is not a whole programs file this build can carry (tools/pack-programs/pack.sh makes one): no app made" >&2; exit 1; }
fi
app="$out/app.noindex/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$root/target/release/silent-hill-remaster" "$app/Contents/MacOS/"
cp -R "$root/app/inside" "$app/Contents/Resources/inside"
if [ -n "$records" ]; then
  mkdir "$app/Contents/Resources/inside/records"
  cp "$records/converted.txt" "$app/Contents/Resources/inside/records/"
  cp -R "$records/grounding" "$records/grounding-objects" "$app/Contents/Resources/inside/records/"
  echo "pack-app: carrying the finished grounding of $records ($(du -sh "$app/Contents/Resources/inside/records" | cut -f1)): a new player's preparation puts it in" >&2
else
  echo "pack-app: no prepared records given: the bundle carries no grounding, so a new player's preparation traces it on the graphics card (minutes)" >&2
fi
if [ -n "$programs" ]; then
  cp "$programs" "$app/Contents/Resources/programs.pack"
  echo "pack-app: carrying the programs file $programs ($(du -h "$app/Contents/Resources/programs.pack" | cut -f1)): a player's Mac makes only the second stage" >&2
else
  echo "pack-app: no programs file given: every drawing program is made on the player's Mac, as before (a first start of minutes)" >&2
fi
cp "$root/app/macos/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# The notices of what the app is built from: the hand-written ones (app/macos/licences; macmon's licence asks for its
# own in every copy) and, made now from this build's own list of libraries, every library's own (libraries.txt, by
# tools/licences/notices.py: a library without its notice stops the pack here).
cp -R "$root/app/macos/licences" "$app/Contents/Resources/licences"
python3 "$root/tools/licences/notices.py" "$app/Contents/Resources/licences" >&2
# The app's own licence (the GNU General Public License, version 3: the file LICENSE at the root of the public source
# tree) goes with every copy of the app; a tree without the file (the working project's) packs without it.
if [ -f "$root/LICENSE" ]; then cp "$root/LICENSE" "$app/Contents/Resources/licences/LICENSE.txt"; fi
plist="$app/Contents/Info.plist"
cp "$root/app/macos/Info.plist" "$plist"
id="local.$(echo "$name" | tr 'A-Z ' 'a-z-')"
/usr/libexec/PlistBuddy -c "Delete :CFBundleDisplayName" "$plist" >/dev/null 2>&1 || true
/usr/libexec/PlistBuddy -c "Set :CFBundleName $name" -c "Add :CFBundleDisplayName string $name" \
  -c "Set :CFBundleIdentifier $id" "$plist"
# Apple's Metal overlay there from the first open, on any Mac, with no Terminal (the owner, Dec 3: "I just need it to be
# there by default ... No need to complicate things"): on his own Mac his games have it by a setting written once
# (MetalForceHudEnabled in each app's own settings); a fresh Mac has none. Here the app's Info.plist gives the game
# Apple's own switch for it in its environment (LSEnvironment: MTL_HUD_ENABLED=1), which the Mac sets for an app opened
# from Finder, Spotlight or the Dock. (Apple's Info.plist key MetalHudEnabled was tried first, Dec 3, in a window run
# under a fresh bundle id on macOS 26.6: no overlay came up.) The packaged app only; the program is not changed.
# It starts HIDDEN and comes up on the key (the owner, Dec 3, 11:59 pm: "when we ship the game, I want it to be hidden
# by default, but I invoke it with ... function shift F9"): MTL_HUD_HIDDEN=1 beside the switch (the overlay library's
# own name for it; Apple's pages do not list it). Seen in a window run under a fresh bundle id on macOS 26.6.2, Dec 4:
# no overlay at the start, the menu "Metal HUD" in the menu bar with "Show HUD"; Shift F9 shows it (fn Shift F9 on a
# keyboard whose top row is the media keys), Shift F9 again hides it; Command Shift F9 does nothing.
/usr/libexec/PlistBuddy -c "Add :LSEnvironment dict" -c "Add :LSEnvironment:MTL_HUD_ENABLED string 1" \
  -c "Add :LSEnvironment:MTL_HUD_HIDDEN string 1" "$plist"
# The app's version: app/macos/VERSION (a number, e.g. 1.0) and the day it is made, written once with the Info.plist in place and before signing
# (tools/stamp-version.sh), then read back: a bundle without it is not made. The title shows it.
version=$(sh "$root/tools/stamp-version.sh" "$app") && sh "$root/tools/stamp-version.sh" --check "$app" >/dev/null \
  || { rm -rf "$app"; echo "pack-app: the bundle carries no version: not made" >&2; exit 1; }
echo "pack-app: version $version" >&2
codesign -s - --force "$app" >/dev/null 2>&1
echo "$app"
