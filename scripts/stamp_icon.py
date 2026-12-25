#!/usr/bin/env python3
"""Stamp the build version onto the app icon for a dev bundle.

    stamp_icon.py ICON.icns VERSION OUT.iconset [--beta]      (macOS: needs iconutil)

ICON.icns is apps/coppercraft/assets/brand/Coppercraft.icns; VERSION is the dev version,
2026.12.20.1430. Icons at 64 px and up use two lines for the build date and time.
Small icons use a corner band in the same colour. The result is
an .iconset folder for iconutil. The committed icons are never changed.
"""
import os
import subprocess
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFont

PILL = (12, 68, 52, 255)
INK = (244, 241, 232, 255)
FONTS = ["/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"]


def font(px):
    for f in FONTS:
        if os.path.exists(f):
            return ImageFont.truetype(f, px)
    return ImageFont.load_default(px)


def label_rows(version, size, beta):
    parts = version.split(".")
    if len(parts) in (4, 5) and [len(part) for part in parts[:4]] == [4, 2, 2, 4] and all(
        part.isascii() and part.isdigit() for part in parts
    ):
        date = ".".join(parts[:3] if size >= 256 else parts[1:3])
        time = f"{parts[3][:2]}:{parts[3][2:]}"
        if beta and size >= 256:
            date = f"BETA {date}"
        return [(date, 0.18), (time, 0.24)]
    return [(version, 0.20)]


def fit_text(draw, text, pixels, width):
    for px in range(pixels, 5, -1):
        face = font(px)
        bounds = draw.textbbox((0, 0), text, font=face)
        if bounds[2] - bounds[0] <= width or px == 6:
            return face, bounds


def stamp(img, version, beta=False):
    size = img.width
    img = img.convert("RGBA")
    d = ImageDraw.Draw(img)
    left, top, right, _ = img.getbbox()
    tile = right - left
    if size < 64:
        # A band across the bottom right corner, inside the tile.
        band = Image.new("RGBA", img.size, PILL)
        shape = Image.new("L", img.size, 0)
        a, w = left + tile * 0.5, tile * 0.25
        ImageDraw.Draw(shape).polygon([(a, right), (right, a), (right, a + w), (a + w, right)], fill=255)
        return Image.composite(band, img, ImageChops.multiply(shape, img.getchannel("A")))

    rows = []
    for text, scale in label_rows(version, size, beta):
        face, bounds = fit_text(d, text, int(tile * scale), tile * 0.76)
        rows.append((text, face, bounds))
    cx = size / 2
    pad_x, pad_y, gap = tile * 0.045, tile * 0.035, tile * 0.03
    width = max(r - l for _, _, (l, _, r, _) in rows) + 2 * pad_x
    height = sum(b - t for _, _, (_, t, _, b) in rows) + gap * (len(rows) - 1) + 2 * pad_y
    bottom = top + tile * 0.95
    box = (cx - width / 2, bottom - height, cx + width / 2, bottom)
    d.rounded_rectangle(box, radius=tile * 0.09, fill=PILL)
    y = box[1] + pad_y
    for text, face, (l, t, r, b) in rows:
        d.text((cx - (r - l) / 2 - l, y - t), text, font=face, fill=INK)
        y += b - t + gap
    return img


def main():
    beta = len(sys.argv) == 5 and sys.argv[-1] == "--beta"
    if not beta and len(sys.argv) != 4:
        sys.exit(__doc__)
    src, version, out = sys.argv[1:4]
    subprocess.run(["iconutil", "-c", "iconset", src, "-o", out], check=True)
    for name in os.listdir(out):
        path = os.path.join(out, name)
        with Image.open(path) as img:
            stamp(img, version, beta).save(path)


if __name__ == "__main__":
    main()
