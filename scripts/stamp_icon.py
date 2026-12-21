#!/usr/bin/env python3
"""Stamp the build version onto the app icon for a dev bundle.

    stamp_icon.py PNG_DIR VERSION OUT.iconset [--beta]

PNG_DIR holds logo-<size>.png (16 to 1024 px, apps/coppercraft/assets/brand/png); VERSION is the
dev version, 2026.12.20.1430. Icons at 64 px and up use two lines for the build date and time.
Small icons use a corner band in the same colour. The result is
an .iconset folder for iconutil. The committed icons are never changed.
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFont

PILL = (245, 166, 35, 255)
INK = (24, 20, 16, 255)
EDGE = (255, 255, 255, 235)
FONTS = ["/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"]

# iconutil's names: (file name, pixel size).
ICONSET = [(f"icon_{s}x{s}{'@2x' if k == 2 else ''}.png", s * k) for s in (16, 32, 128, 256, 512) for k in (1, 2)]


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
    if size < 64:
        w = size * 0.22
        a, b = size * 0.52, size * 1.0
        d.polygon([(a, size), (size, a), (size, a + w), (a + w, size)], fill=PILL)
        return img

    rows = []
    for text, scale in label_rows(version, size, beta):
        face, bounds = fit_text(d, text, int(size * scale), size * 0.76)
        rows.append((text, face, bounds))
    cx = size / 2
    pad_x, pad_y, gap = size * 0.045, size * 0.027, size * 0.024
    width = max(r - l for _, _, (l, _, r, _) in rows) + 2 * pad_x
    height = sum(b - t for _, _, (_, t, _, b) in rows) + gap * (len(rows) - 1) + 2 * pad_y
    bottom = size * 0.95
    box = (cx - width / 2, bottom - height, cx + width / 2, bottom)
    d.rounded_rectangle(box, radius=size * 0.09, fill=PILL, outline=EDGE, width=max(1, size // 256))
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
    os.makedirs(out, exist_ok=True)
    best = {}
    for name, px in ICONSET:
        path = os.path.join(src, f"logo-{px}.png")
        if not os.path.exists(path):
            # Scale the 1024 px art when a size is missing.
            path = os.path.join(src, "logo-1024.png")
        if px not in best:
            img = Image.open(path)
            if img.width != px:
                img = img.resize((px, px), Image.LANCZOS)
            best[px] = stamp(img, version, beta)
        best[px].save(os.path.join(out, name))


if __name__ == "__main__":
    main()
