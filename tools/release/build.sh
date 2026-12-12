#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# The release image, made from this commit: the app (tools/pack-app.sh: cargo build --release, the notices, the
# version, the ad hoc signature) carrying the two files tools/release/fetch-carried.sh gives, and the image around it
# (tools/pack-image.sh, with the guide's pages in tools/image/pages). The same script on a GitHub runner (the release
# workflow, .github/workflows/release.yml) and on a Mac. The version's day is the commit's (SOURCE_DATE_EPOCH, set
# here from the commit unless given), so every build of one commit stamps the same day.
# usage: sh tools/release/build.sh <out folder> <carried folder>
#   IMAGE_PYTHON: a Python with dmgbuild (tools/release/image-python.txt), as tools/pack-image.sh asks.
# Makes <out>/Silent-Hill-Rust-Remaster-<version>.dmg and <out>/contents.sha256: the sha256 of every file the image
# holds (the app's files one by one), sorted, for comparing two builds file by file.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:?usage: sh tools/release/build.sh <out folder> <carried folder>}
carried=${2:?usage: sh tools/release/build.sh <out folder> <carried folder>}
case "$out" in /*) ;; *) out=$(pwd)/$out;; esac
case "$carried" in /*) ;; *) carried=$(pwd)/$carried;; esac
cd "$root"
commit=$(git rev-parse HEAD)
[ -z "$(git status --porcelain --untracked-files=no)" ] || echo "build.sh: NOTE: the tree has changes not committed: this is not a build of $commit alone" >&2
if [ -z "$SOURCE_DATE_EPOCH" ]; then SOURCE_DATE_EPOCH=$(git log -1 --format=%ct); fi
export SOURCE_DATE_EPOCH
version=$(tr -d ' \n' < app/macos/VERSION)
echo "build.sh: version $version from commit $commit ($(TZ=UTC date -r "$SOURCE_DATE_EPOCH" '+%Y-%m-%d %H:%M UTC'))" >&2
echo "build.sh: $(rustc --version); $(cargo --version); Xcode $(xcodebuild -version 2>/dev/null | tr '\n' ' '); $(ld -v 2>&1 | head -1)" >&2
mkdir -p "$out"
app=$(sh tools/pack-app.sh "$out" "$carried/records" "$carried/programs.pack")
pages="$root/tools/image/pages"
image="$out/Silent-Hill-Rust-Remaster-$version.dmg"
rm -f "$image"
sh tools/pack-image.sh "$app" "$image" "$pages/1 · How to install and play.html" "$pages/2 · What is new in the Remaster.html" \
  "$pages/Allow the game.inetloc" > "$out/pack-image.txt"
# What the image holds, file by file (read back from the image itself, mounted hidden and read only).
mount=$(mktemp -d)
ended() { hdiutil detach "$mount" -quiet 2>/dev/null || true; rmdir "$mount" 2>/dev/null || true; }
trap ended EXIT
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$image"
( cd "$mount" && find . -type f -print | LC_ALL=C sort | while IFS= read -r f; do shasum -a 256 "$f"; done
  find . -type l -print | LC_ALL=C sort | while IFS= read -r f; do echo "link $f -> $(readlink "$f")"; done ) > "$out/contents.sha256"
ended; trap - EXIT
echo "build.sh: the program  $(grep ' ./Silent Hill Rust Remaster.app/Contents/MacOS/' "$out/contents.sha256" | cut -d' ' -f1)" >&2
echo "build.sh: the app's files: $(grep -c ' ./Silent Hill Rust Remaster.app/' "$out/contents.sha256"), all of them in contents.sha256 (sha256 $(shasum -a 256 "$out/contents.sha256" | cut -c1-64))" >&2
echo "build.sh: the image  $(stat -f %z "$image") bytes, sha256 $(shasum -a 256 "$image" | cut -d' ' -f1)" >&2
echo "$image"
