# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

# The download's window, as dmgbuild reads it (tools/pack-image.sh gives the names): what the disk image holds and how
# Finder shows it when a person opens it. The usual small window: the game's icon on the left, the arrow (in the
# picture behind, tools/image/background.py), the Applications folder on the right; the guide's pages in a row below.
# Nothing here is taken from the Mac that makes the image.
#
# Fixed numbers (ours), in points from the window's top left: the window's inside 660 x 430 (the title bar on top of
# it), the icons 104 with their names at 13, the app at (165, 140), Applications at (495, 140), the pages' row at 325.
# The picture's arrow and line are drawn for these places: change them together.
import os

# No bookmark for the picture. dmgbuild writes the picture's place into .DS_Store twice: as the old alias and as a
# bookmark (the "pBBk" record). Opened on a Mac that has never seen the image, Finder on macOS 15 trusts the bookmark
# and fails to resolve it, so the dark picture and the arrow never show (the window's size and the icons' places
# still do); macOS 27 shows the look with either. With the old alias alone, both show it (proved on clean GitHub
# runners, macOS 15.8.3 and 27.0.1, Dec 12). dmgbuild reads this file as Python, so the bookmark is switched off here.
import mac_alias
mac_alias.Bookmark.for_file = classmethod(lambda cls, path: None)

app = defines["app"]
pages = [defines[key] for key in ("page1", "page2", "page3") if defines.get(key)]
name = os.path.basename(app.rstrip("/"))

format = "UDZO"
files = [app] + pages
symlinks = {"Applications": "/Applications"}
# The disk's own icon on the desktop and in Finder's side bar: the game's.
icon = os.path.join(app, "Contents", "Resources", "AppIcon.icns")
background = os.path.join(defines["here"], "background.png")

TITLE_BAR = 28
window_rect = ((200, 120), (660, 430 + TITLE_BAR))
default_view = "icon-view"
include_icon_view_settings = True
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
arrange_by = None
show_icon_preview = False
label_pos = "bottom"
icon_size = 104
text_size = 13

icon_locations = {name: (165, 140), "Applications": (495, 140)}
# The pages in a row, centred, 160 apart.
for place, page in enumerate(pages):
    icon_locations[os.path.basename(page)] = (330 + int(160 * (place - (len(pages) - 1) / 2)), 325)
# A page's name without ".html" under its icon. The app is left exactly as it was made (Finder hides ".app" itself).
hide_extensions = [os.path.basename(page) for page in pages]
