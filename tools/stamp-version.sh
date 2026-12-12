#!/bin/sh
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# The app's version, set in one place: app/macos/VERSION, a number the lead raises at each install (the owner, Dec 3,
# 7:20 pm: "Just call it version, not December. Version, this, 1 point whatever. So we can keep track of those."):
# major.minor, e.g. 1.0. Written into the made app's Info.plist as CFBundleShortVersionString (the Mac's own place for an
# app's version; Finder's Get Info shows it), with the day the app is made as CFBundleVersion (year.month.day, e.g.
# 2026.12.3), so two builds of one version can still be told apart. Run it after the app's Info.plist is in place (a later
# copy of the source Info.plist over it drops both) and before the app is signed. The game reads the version there and
# shows it small in the title's bottom-left corner ("Version 1.0": app/src/window.rs `app_version`,
# game/src/screens/title.rs `draw_corner`); an app without it shows no version.
# usage: sh tools/stamp-version.sh <the .app>           writes both, reads them back, prints "1.0 (2026.12.3)" (fails if not there)
#        sh tools/stamp-version.sh --check <the .app>   prints what the app carries, the same way; fails if it carries none
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
number() { echo "$1" | grep -Eq '^(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)$'; }
check() {
  v=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$1/Contents/Info.plist" 2>/dev/null) || v=""
  b=$(/usr/libexec/PlistBuddy -c "Print :CFBundleVersion" "$1/Contents/Info.plist" 2>/dev/null) || b=""
  if number "$v" && echo "$b" | grep -Eq '^[0-9]{4}[.][0-9]{1,2}[.][0-9]{1,2}$'; then echo "$v ($b)"; else
    echo "stamp-version: $1 carries no version (CFBundleShortVersionString, a number like 1.0, and CFBundleVersion, the day): stamp it after its Info.plist is in place and before signing" >&2; exit 1
  fi
}
if [ "$1" = --check ]; then
  check "$2"
  exit 0
fi
plist="$1/Contents/Info.plist"
[ -f "$plist" ] || { echo "stamp-version: no Info.plist in $1" >&2; exit 1; }
version=$(tr -d ' \n' < "$root/app/macos/VERSION" 2>/dev/null) || version=""
number "$version" || { echo "stamp-version: app/macos/VERSION holds no version (a number like 1.0): \"$version\"" >&2; exit 1; }
# The day: today's, or, when SOURCE_DATE_EPOCH is set (the reproducible-builds convention: seconds since 1970), that
# moment's day in UTC. tools/release/build.sh sets it to the built commit's time, so the release's stamp is the commit's
# day wherever and whenever it is built, and two builds of one commit carry the same bytes.
if [ -n "$SOURCE_DATE_EPOCH" ]; then
  build=$(TZ=UTC date -r "$SOURCE_DATE_EPOCH" +%Y.%-m.%-d) || { echo "stamp-version: SOURCE_DATE_EPOCH is not a time: $SOURCE_DATE_EPOCH" >&2; exit 1; }
else
  build=$(date +%Y.%-m.%-d)
fi
for key in CFBundleShortVersionString CFBundleVersion; do /usr/libexec/PlistBuddy -c "Delete :$key" "$plist" >/dev/null 2>&1 || true; done
/usr/libexec/PlistBuddy -c "Add :CFBundleShortVersionString string $version" -c "Add :CFBundleVersion string $build" "$plist"
[ "$(check "$1")" = "$version ($build)" ] || { echo "stamp-version: $1 does not carry the version just written" >&2; exit 1; }
echo "$version ($build)"
