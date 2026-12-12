#!/usr/bin/env python3
# Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
# SPDX-License-Identifier: GPL-3.0-only

"""Draws the picture behind the download's window (tools/pack-image.sh): the game's dark fog tone, plain, and the red
arrow from the app's place to the Applications folder's, as the guide's first step shows it. Two files beside this one,
kept in the tree so making an image needs no drawing: background.png (one pixel a point) and background@2x.png (a
Retina screen's). Run it again only to change the picture: python3 tools/image/background.py (needs Pillow and numpy).

The places are tools/image/settings.py's, in points from the window's top left: the app at (165, 140), Applications at
(495, 140), the pages in a row at 325. The picture is a little larger than the window's inside (660 x 430), so a title
bar of another height on another macOS never shows a bare strip.

Fixed numbers (ours): the colours (the guide's own: its page, its glow, its red), the arrow's size, the grain (one
step of 255, so the soft glow shows no bands).
"""
import os
import numpy as np
from PIL import Image, ImageDraw

W, H = 720, 500                      # points: the window's inside (660 x 430) and a margin
GLOW = (330, 120)                    # the glow's middle, between the two icons
EDGE, MID = (0x10, 0x13, 0x15), (0x2a, 0x32, 0x38)
RED = (0xff, 0x45, 0x3a)
ARROW_Y, SHAFT = 140, (250, 398)     # the arrow's height, its shaft from and to
HEAD, HEAD_HALF, THICK = 418, 13, 5  # its tip, half its head's height, the shaft's thickness
LINE_Y, LINE = 238, (70, 590)        # a hairline between the install row and the pages


def draw(scale):
    w, h = W * scale, H * scale
    y, x = np.mgrid[0:h, 0:w].astype(np.float64)
    # A soft glow, wider than tall, fading to the edge tone.
    d = np.sqrt(((x / scale - GLOW[0]) / 430.0) ** 2 + ((y / scale - GLOW[1]) / 330.0) ** 2)
    t = np.clip(1.0 - d, 0.0, 1.0) ** 2
    picture = np.empty((h, w, 3))
    for c in range(3):
        picture[..., c] = EDGE[c] + (MID[c] - EDGE[c]) * t
    # The arrow and the line, drawn four times as large and brought down, so their edges are smooth.
    big = 4 * scale
    mask = Image.new("L", (W * big, H * big), 0)
    pen = ImageDraw.Draw(mask)
    pen.rectangle([SHAFT[0] * big, (ARROW_Y - THICK / 2) * big, SHAFT[1] * big, (ARROW_Y + THICK / 2) * big], fill=255)
    pen.polygon([(SHAFT[1] * big - big, (ARROW_Y - HEAD_HALF) * big), (HEAD * big, ARROW_Y * big), (SHAFT[1] * big - big, (ARROW_Y + HEAD_HALF) * big)], fill=255)
    arrow = np.asarray(mask.resize((w, h), Image.LANCZOS), dtype=np.float64) / 255.0
    hair = Image.new("L", (W * big, H * big), 0)
    ImageDraw.Draw(hair).rectangle([LINE[0] * big, LINE_Y * big, LINE[1] * big, LINE_Y * big + big - 1], fill=255)
    line = np.asarray(hair.resize((w, h), Image.LANCZOS), dtype=np.float64) / 255.0 * 0.10
    for c in range(3):
        picture[..., c] = picture[..., c] * (1 - line) + 255.0 * line
        picture[..., c] = picture[..., c] * (1 - arrow) + RED[c] * arrow
    # One step of grain, the same every run.
    grain = np.random.default_rng(1999).uniform(-0.5, 0.5, (h, w, 1))
    return Image.fromarray(np.clip(np.rint(picture + grain), 0, 255).astype(np.uint8))


if __name__ == "__main__":
    here = os.path.dirname(os.path.abspath(__file__))
    draw(1).save(os.path.join(here, "background.png"), dpi=(72, 72))
    draw(2).save(os.path.join(here, "background@2x.png"), dpi=(144, 144))
    print("drawn: background.png", (W, H), "and background@2x.png", (2 * W, 2 * H))
