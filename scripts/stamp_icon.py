#!/usr/bin/env python3
"""Stamp the build version onto the app icon for a dev bundle.

    stamp_icon.py PNG_DIR VERSION OUT.iconset [--beta]

PNG_DIR holds logo-<size>.png (16 to 1024 px, apps/coppercraft/assets/brand/png); VERSION is the
dev version, 2026.12.20.1430. Every size gets a solid amber pill near the bottom with the stamp in
bold: "2026.12.20 14:30" at 512 px and up, "12.20 14:30" at 256, "14:30" at 64 and 128. Below 64 px
there is no room for text, so a corner band in the same colour marks the icon as dev. The result is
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


def label(version, size):
    parts = version.split(".")
    if len(parts) == 4 and len(parts[3]) == 4:
        date, time = ".".join(parts[:3]), f"{parts[3][:2]}:{parts[3][2:]}"
    else:
        date, time = version, ""
    if size >= 512:
        return f"{date} {time}".strip()
    if size >= 256:
        return f"{'.'.join(date.split('.')[1:])} {time}".strip()
    return time or date


def stamp(img, version, beta=False):
    size = img.width
    img = img.convert("RGBA")
    d = ImageDraw.Draw(img)
    if size < 64:
        # A diagonal band across the bottom-right corner.
        w = size * 0.22
        a, b = size * 0.52, size * 1.0
        d.polygon([(a, size), (size, a), (size, a + w), (a + w, size)], fill=PILL)
        return img
    text = label(version, size)
    if beta and size >= 256:
        text = f"BETA {text}"
    max_w, max_h = size * 0.84, size * (0.15 if size >= 256 else 0.2)
    px = int(max_h * 0.78)
    while px > 6:
        f = font(px)
        l, t, r, bt = d.textbbox((0, 0), text, font=f)
        if r - l <= max_w - max_h * 0.7:
            break
        px -= 1
    f = font(px)
    l, t, r, bt = d.textbbox((0, 0), text, font=f)
    tw, th = r - l, bt - t
    pad_x, pad_y = max(3, th * 0.45), max(2, th * 0.32)
    cx, cy = size / 2, size * 0.83
    box = (cx - tw / 2 - pad_x, cy - th / 2 - pad_y, cx + tw / 2 + pad_x, cy + th / 2 + pad_y)
    radius = (box[3] - box[1]) / 2
    d.rounded_rectangle(box, radius=radius, fill=PILL, outline=EDGE, width=max(1, size // 256))
    d.text((cx - tw / 2 - l, cy - th / 2 - t), text, font=f, fill=INK)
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
