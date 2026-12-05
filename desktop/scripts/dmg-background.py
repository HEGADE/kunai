#!/usr/bin/env python3
"""Draws the installer window's background, at 1x and 2x.

The output is checked in (assets/dmg/background.png and background@2x.png), so
building the disk image on a Mac needs nothing but what macOS ships: this runs
once, wherever Pillow is available, when the art or the layout changes.

Everything is placed from assets/dmg/layout.json, the same file the Mac side
reads to put the icons where this art expects them, so the two cannot drift.
The canvas is drawn a little taller than the window's content area: the title
bar's height is not quite the same on every macOS release, and a background
that ends short shows a hard edge, while one that runs long is simply cropped.

Usage: scripts/dmg-background.py [out-dir]    (from desktop/)
"""
import json
import os
import sys

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
LAYOUT = os.path.join(ROOT, "assets", "dmg", "layout.json")
FONT = os.path.join(ROOT, "assets", "fonts", "Inter-500.ttf")

GROUND = (250, 248, 245)        # #faf8f5, the Calm canvas
CLAY = (201, 100, 63)           # #c9643f, the one accent, on the arrow only
INK_MUTED = (138, 129, 120)     # warm gray for the caption, 3.6:1 on GROUND
SLACK = 40                      # extra canvas below the content area
SUPERSAMPLE = 4                 # strokes are drawn large and scaled down


def render(layout, scale):
    win = layout["window"]
    w, h = win["width"], win["height"] + SLACK
    ss = scale * SUPERSAMPLE

    # Strokes: drawn on a large transparent layer, then reduced, which is the
    # cheapest way to get even antialiasing out of Pillow's line drawing.
    big = Image.new("RGBA", (w * ss, h * ss), (0, 0, 0, 0))
    draw = ImageDraw.Draw(big)

    (ax, ay), (bx, by) = (layout["icons"][k] for k in ("kunai.app", "Applications"))
    half = layout["icon_size"] / 2
    gap = 30                       # clear space between an icon and the arrow
    x0, x1 = ax + half + gap, bx - half - gap
    y = (ay + by) / 2
    stroke = 1.5 * ss

    # The shaft fades in from the app's side, so it reads as motion toward
    # the folder rather than as a rule drawn between two things.
    steps = 120
    fade = 0.45
    for i in range(steps):
        t0, t1 = i / steps, (i + 1) / steps
        alpha = min(1.0, t1 / fade)
        xa = (x0 + (x1 - x0) * t0) * ss
        xb = (x0 + (x1 - x0) * t1) * ss
        draw.line([(xa, y * ss), (xb, y * ss)], fill=CLAY + (round(255 * alpha),),
                  width=round(stroke))

    # An open chevron for the head, with round joins and caps.
    head = 8
    tip = (x1 * ss, y * ss)
    for dy in (-head, head):
        end = ((x1 - head) * ss, (y + dy) * ss)
        draw.line([end, tip], fill=CLAY + (255,), width=round(stroke))
    r = stroke / 2
    for px, py in [tip, ((x1 - head) * ss, (y - head) * ss),
                   ((x1 - head) * ss, (y + head) * ss)]:
        draw.ellipse([px - r, py - r, px + r, py + r], fill=CLAY + (255,))

    strokes = big.resize((w * scale, h * scale), Image.LANCZOS)
    img = Image.new("RGBA", (w * scale, h * scale), GROUND + (255,))
    img.alpha_composite(strokes)

    # The caption, set at its real size so the font's own hinting keeps it
    # crisp, centred under the pair of icons.
    text = ImageDraw.Draw(img)
    font = ImageFont.truetype(FONT, round(13 * scale))
    caption = layout["caption"]
    cx = (ax + bx) / 2 * scale
    cy = (y + half + 90) * scale
    text.text((cx, cy), caption, font=font, fill=INK_MUTED, anchor="mm")

    return img.convert("RGB")


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(LAYOUT)
    with open(LAYOUT) as f:
        layout = json.load(f)
    for scale, name in ((1, "background.png"), (2, "background@2x.png")):
        img = render(layout, scale)
        # 72 and 144 dpi are what tell the HiDPI combiner which is which.
        img.save(os.path.join(out, name), dpi=(72 * scale, 72 * scale), optimize=True)
        print(f"wrote {name} {img.size[0]}x{img.size[1]}")


if __name__ == "__main__":
    main()
