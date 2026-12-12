#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# The two files the release app carries that are not made from the source, taken from Version 1.4's released image
# (the public release's own download) and checked file by file against tools/release/carried.sha256:
# - programs.pack: every drawing program of the game (our own shaders) compiled ahead to its first stage, so a player's
#   Mac makes only the second (tools/pack-programs). Made from a build that is run with a prepared disc, on the
#   graphics card: a GitHub runner has neither.
# - inside/records: the finished grounding of every room and still object (grounding/, grounding-objects/, their
#   version stamps) and converted.txt (the converter's version and the disc's size and checksum: no path, no name),
#   traced once from the player's own disc by the app on the graphics card. A runner has no disc, and the game's data is
#   never put on one.
# Both are Version 1.4's, byte for byte (Version 1.5 carries the same files), so nothing is published here that the
# 1.4 image does not already hold. When a later version changes either, its release states where the new files are
# and this list is made anew.
# usage: sh tools/release/fetch-carried.sh <folder>    makes <folder>/programs.pack and <folder>/records/
#        CARRIED_IMAGE=<a copy of the 1.4 image> takes that copy instead of downloading it (checked the same way).
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:?usage: sh tools/release/fetch-carried.sh <folder>}
url=https://github.com/majbal87/silent-hill-rust-remaster/releases/download/v1.4/Silent-Hill-Rust-Remaster-1.4.dmg
image_sha=c9176dc0ff24428099e656570e20dda4f1ed83bd8109fdde9550ed7d69dd0b86
mkdir -p "$out"
image=${CARRIED_IMAGE:-$out/Silent-Hill-Rust-Remaster-1.4.dmg}
if [ -z "$CARRIED_IMAGE" ]; then
  echo "fetch-carried: downloading $url" >&2
  curl -fsSL --retry 3 -o "$image" "$url"
fi
echo "$image_sha  $image" | shasum -a 256 -c - >/dev/null || { echo "fetch-carried: $image is not Version 1.4's released image (sha256 $image_sha)" >&2; exit 1; }
echo "fetch-carried: Version 1.4's image, sha256 $image_sha" >&2
mount=$(mktemp -d)
ended() { hdiutil detach "$mount" -quiet 2>/dev/null || true; rmdir "$mount" 2>/dev/null || true; }
trap ended EXIT
hdiutil attach -quiet -nobrowse -readonly -noverify -mountpoint "$mount" "$image"
from="$mount/Silent Hill Rust Remaster.app/Contents/Resources"
rm -rf "$out/records" "$out/programs.pack"
cp "$from/programs.pack" "$out/programs.pack"
cp -R "$from/inside/records" "$out/records"
ended; trap - EXIT
[ -z "$CARRIED_IMAGE" ] && rm -f "$image"
# Every file listed, each its own sha256, and no file more.
( cd "$out" && sed 's#  inside/records/#  records/#' "$root/tools/release/carried.sha256" | shasum -a 256 -c --quiet - ) \
  || { echo "fetch-carried: a carried file is not the pinned one" >&2; exit 1; }
listed=$(wc -l < "$root/tools/release/carried.sha256" | tr -d ' ')
found=$(( $(find "$out/records" -type f | wc -l) + 1 ))
[ "$found" = "$listed" ] || { echo "fetch-carried: $found files carried, $listed listed" >&2; exit 1; }
echo "fetch-carried: $listed files, each its pinned sha256 (tools/release/carried.sha256): programs.pack $(shasum -a 256 "$out/programs.pack" | cut -c1-16)…, records $(du -sh "$out/records" | cut -f1)" >&2
echo "fetch-carried: NOT BUILT HERE, CARRIED: the precompiled drawing programs (programs.pack) and the grounding traced from the disc (records/), Version 1.4's files, byte for byte" >&2
