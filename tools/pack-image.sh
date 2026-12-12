#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# Makes the download: the disk image a person opens to put the app on their Mac, laid out as people know it (the owner,
# Dec 11: "when I open it ... I will see something that drag it to application, like any other application ... the
# simplest way that works, that is intuitive"). Opened, it shows the usual small window: the game's icon on the left,
# an arrow, the Applications folder on the right, the guide's pages in a row below, on a plain dark picture in the
# game's tone (tools/image/). The person drags the game onto Applications. Nothing in the app changes: the image holds
# the app exactly as tools/pack-app.sh made it.
# usage: sh tools/pack-image.sh <the .app> <the image to make: a .dmg> [a guide page ...]   (at most three pages)
# The window's look is written into the image as a file (its .DS_Store, the picture beside it), by dmgbuild
# (pypi.org/project/dmgbuild, Alastair Houghton's, with its ds_store and mac_alias): Finder is never driven, no window
# opens while the image is made, and the image is only ever mounted hidden. It runs on the Python named by
# IMAGE_PYTHON (python3 when not named): one that has dmgbuild (python3 -m venv <folder>; <folder>/bin/pip install
# dmgbuild). Xcode's command line tools give the rest (SetFile, tiffutil, hdiutil, codesign).
# Checked before the image is given its name, each a reason not to make it: the image verifies; the app in it is the
# app given, file for file, its signature valid; Applications points at /Applications; the window's look is there;
# the look's files name neither this Mac's user nor their home folder; no file in the image holds this Mac's home
# folder's path (a program built without tools/pack-app.sh's renaming carries it in its messages). PACK_IMAGE_TRIAL=1
# makes the image all the same when only that last check fails, for a look at the window, never to share. Before
# sharing, the name scan over the whole image is still the lead's (docs/plan/packaging.md, "Nothing of his inside").
# Prints the image's path, its size and its sha256.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
here="$root/tools/image"
app=${1%/}
out=$2
[ -n "$app" ] && [ -n "$out" ] || { echo "usage: sh tools/pack-image.sh <the .app> <the image to make: a .dmg> [a guide page ...]" >&2; exit 1; }
shift 2
[ $# -le 3 ] || { echo "pack-image: at most three pages (the window has one row for them)" >&2; exit 1; }
case "$app" in *.app) ;; *) echo "pack-image: $app is not an app" >&2; exit 1;; esac
[ -d "$app/Contents/MacOS" ] && [ -f "$app/Contents/Resources/AppIcon.icns" ] || { echo "pack-image: $app is not an app made by tools/pack-app.sh" >&2; exit 1; }
case "$out" in *.dmg) ;; *) echo "pack-image: the image's name ends in .dmg: $out" >&2; exit 1;; esac
case "$out" in /Applications*) echo "pack-image: never into /Applications" >&2; exit 1;; esac
for page in "$@"; do [ -f "$page" ] || { echo "pack-image: no such page: $page" >&2; exit 1; }; done
[ -f "$here/background.png" ] && [ -f "$here/background@2x.png" ] || { echo "pack-image: the window's picture is missing (python3 tools/image/background.py draws it)" >&2; exit 1; }
py=${IMAGE_PYTHON:-python3}
"$py" -c 'import dmgbuild' 2>/dev/null || { echo "pack-image: $py has no dmgbuild. Make a Python of its own for it (python3 -m venv <folder>; <folder>/bin/pip install dmgbuild) and name it: IMAGE_PYTHON=<folder>/bin/python3" >&2; exit 1; }
codesign --verify --deep --strict "$app" || { echo "pack-image: $app has no valid signature: not an app to share" >&2; exit 1; }
name=$(basename "$app" .app)
mkdir -p "$(dirname "$out")"
making="$out.making.dmg"
mount=$(mktemp -d)
ended() { hdiutil detach "$mount" -quiet 2>/dev/null || true; rmdir "$mount" 2>/dev/null || true; rm -f "$making"; }
trap ended EXIT
rm -f "$making"
set -- -D "app=$app" -D "here=$here" ${1:+-D "page1=$1"} ${2:+-D "page2=$2"} ${3:+-D "page3=$3"}
"$py" -m dmgbuild -s "$here/settings.py" "$@" "$name" "$making" >&2
hdiutil verify -quiet "$making" || { echo "pack-image: the image does not verify" >&2; exit 1; }
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$making"
no() { echo "pack-image: $1: no image made" >&2; exit 1; }
codesign --verify --deep --strict "$mount/$name.app" || no "the app in the image has no valid signature"
diff -rq "$app" "$mount/$name.app" >&2 || no "the app in the image is not the app given"
[ "$(readlink "$mount/Applications")" = /Applications ] || no "the image's Applications does not point at /Applications"
[ -s "$mount/.DS_Store" ] && [ -s "$mount/.background.tiff" ] || no "the window's look is not in the image"
# The picture's place is the old alias only: a bookmark in .DS_Store ("pBBk") is ignored wrongly by Finder on macOS 15.
! LC_ALL=C grep -a -q pBBk "$mount/.DS_Store" || no "the window's look holds a bookmark for the picture (macOS 15 shows no picture then)"
# The look's files name nobody: neither this Mac's user nor their home folder, as plain text or as two-byte text.
"$py" - "$(id -un)" "$HOME" "$mount/.DS_Store" "$mount/.background.tiff" <<'END' || no "the window's look names this Mac's user"
import sys
user, home, files = sys.argv[1], sys.argv[2], sys.argv[3:]
found = 0
for path in files:
    data = open(path, "rb").read().lower()
    for word in (user, home):
        for form in (word.lower().encode(), word.lower().encode("utf-16-le"), word.lower().encode("utf-16-be")):
            if form in data:
                print("pack-image: %s holds %r" % (path, word), file=sys.stderr)
                found += 1
sys.exit(1 if found else 0)
END
named=$(LC_ALL=C grep -r -a -l -F "$HOME/" "$mount" 2>/dev/null | head -5 || true)
if [ -n "$named" ]; then
  echo "pack-image: these files in the image hold this Mac's home folder's path ($HOME/):" >&2
  echo "$named" | sed "s|^$mount/|  |" >&2
  [ "$PACK_IMAGE_TRIAL" = 1 ] || no "the app names this Mac's user (tools/pack-app.sh builds one that does not)"
  echo "pack-image: PACK_IMAGE_TRIAL=1: MADE ALL THE SAME, FOR A LOOK ONLY. NEVER SHARE THIS IMAGE." >&2
fi
echo "pack-image: in the image: $(ls -A "$mount" | tr '\n' ';')" >&2
hdiutil detach "$mount" -quiet
mv -f "$making" "$out"
echo "$out"
echo "$(stat -f %z "$out") bytes"
echo "sha256 $(shasum -a 256 "$out" | cut -d' ' -f1)"
