#!/usr/bin/env python3
"""The CopperCraft brand files, all made from the mark and colours of the website.

    python3 apps/coppercraft/assets/brand/brand.py               (macOS: needs swiftc, iconutil and Pillow)
    python3 apps/coppercraft/assets/brand/brand.py --font F.ttf  draw the name again (also needs fontTools)

Written here: logo.svg (the tile), logo-mono.svg (black, for paper), wordmark.svg (mark and name),
png/logo-<size>.png (window, splash, Home, Linux and Windows icons), png/name.png (splash and
Home; white, so the app can tint it) and Coppercraft.icns. For sheets:
templates/sheets/logo-mono-256.png. For the README: docs/images/header.svg. The document icons are made by scripts/doctype_icons.py
and splash.jpg by render/splash.py.

The name is Archivo 800 at 112% width, as in the website's header, kept as outlines in wordmark.svg.
Archivo is under the SIL Open Font License: see Archivo-OFL.txt. F.ttf is Archivo[wdth,wght].ttf.
"""
import os, re, shutil, subprocess, sys, tempfile

from PIL import Image

BRAND = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(BRAND, "../../../.."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
from doctype_icons import BODY, COPPER, CUTS, Renderer  # noqa: E402

BLACK, SILK = "#14110f", "#f4f1e8"
SIZES = (16, 24, 32, 48, 64, 128, 168, 256)  # 168 is the splash's, at 2x
WIDTH, HEIGHT = 74, 64  # the mark's own box


def svg(w, h, body, note):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><!-- {note} Made by brand.py. -->{body}</svg>\n'


def mark(body=BLACK, cuts=SILK):
    return f'<path fill="{body}" d="{BODY}"/><path fill="{cuts}" d="{CUTS}"/>'


def tile(size=96, margin=0.0, radius=20 / 96, scale=1.0):
    """The mark on its copper tile. `margin` is on each side and `radius` of the tile, both as a part of the
    whole; `scale` makes the mark larger on the tile than the website's."""
    side = size * (1 - 2 * margin)
    k = side / 96 * scale
    x, y = (size - WIDTH * k) / 2, (size - HEIGHT * k) / 2
    m = size * margin
    return (f'<rect x="{m:g}" y="{m:g}" width="{side:g}" height="{side:g}" rx="{side * radius:g}" fill="{COPPER}"/>'
            f'<g transform="translate({x:g} {y:g}) scale({k:g})">{mark()}</g>')


def name_path(ttf):
    """"CopperCraft" as one path, 1000 units to the em, with the baseline at y = 0."""
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    font = instantiateVariableFont(TTFont(ttf), {"wght": 800, "wdth": 112})
    glyphs, cmap, k = font.getGlyphSet(), font.getBestCmap(), 1000 / font["head"].unitsPerEm
    pen, x = SVGPathPen(glyphs, ntos=lambda v: f"{v:.0f}"), 0.0
    for c in "CopperCraft":
        g = glyphs[cmap[ord(c)]]
        g.draw(TransformPen(pen, (k, 0, 0, -k, x, 0)))
        x += g.width * k - (34 if c == "f" else 20)  # letter-spacing: -0.02em; the bars of f and t just meet
    return pen.getCommands()


def main():
    if len(sys.argv) not in (1, 3) or (len(sys.argv) == 3 and sys.argv[1] != "--font"):
        sys.exit(__doc__)
    path = lambda *p: os.path.join(BRAND, *p)
    if len(sys.argv) == 3:
        name = name_path(sys.argv[2])
    else:
        name = re.search(r'id="name" d="([^"]+)"', open(path("wordmark.svg")).read()).group(1)
    xs, ys = [], []
    for cmd, nums in re.findall(r"([A-Z])([^A-Z]*)", name):
        v = [float(n) for n in re.findall(r"-?\d+", nums)]
        xs += v if cmd == "H" else [] if cmd == "V" else v[::2]
        ys += v if cmd == "V" else [] if cmd == "H" else v[1::2]
    x0, y0, w, h = min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)

    # As in the website's header: 20 px type and a 36 px mark, 12 px apart, both centred.
    k, em = HEIGHT / 36, 20 * HEIGHT / 36 / 1000
    cap = 686 * em  # Archivo's capitals
    word = f'{mark()}<path fill="{BLACK}" id="name" d="{name}" transform="translate({WIDTH + 12 * k - x0 * em:.2f} {(HEIGHT + cap) / 2:.2f}) scale({em:.5f})"/>'
    files = {
        "logo.svg": svg(96, 96, tile(), "The CopperCraft mark on its tile."),
        "logo-mono.svg": svg(WIDTH, HEIGHT, mark("#000", "#000"), "The mark in one colour, for paper."),
        "wordmark.svg": svg(f"{WIDTH + 12 * k + w * em:.1f}", HEIGHT, word, "The mark and the name (Archivo, see Archivo-OFL.txt)."),
    }
    for f, text in files.items():
        with open(path(f), "w") as out:
            out.write(text)

    # The README's header: the mark over the name on copper, 72 from every edge.
    k = 1456 / w
    head = (f'<rect width="1600" height="{72 + 200 + 56 + h * k + 72:.0f}" fill="{COPPER}"/><g transform="translate(66 60) scale(3.5)">{mark()}</g>'
            f'<path fill="{BLACK}" d="{name}" transform="translate({72 - x0 * k:.2f} {328 - y0 * k:.2f}) scale({k:.5f})"/>')
    with open(os.path.join(ROOT, "docs/images/header.svg"), "w") as out:
        out.write(svg(1600, f"{400 + h * k:.0f}", head, "The README's header."))

    os.makedirs(path("png"), exist_ok=True)
    with Renderer() as r:
        def png(text, out, w, h=None):
            r.png(text, out, w, h or w)
            with Image.open(out) as im:
                # One colour and an alpha channel is enough for the white name.
                (im.convert("LA") if out.endswith("name.png") else im.copy()).save(out, optimize=True)

        for s in SIZES:
            # Small icons: a larger mark, so the cuts stay open.
            scale = 1.14 if s <= 32 else 1.0
            png(svg(96, 96, tile(scale=scale), ""), path("png", f"logo-{s}.png"), s)
        # The splash's size at 2x: the app has no mipmaps, so a larger one would get jagged edges.
        png(svg(f"{w:g}", f"{h:g}", f'<path fill="#fff" d="{name}" transform="translate({-x0:g} {-y0:g})"/>', ""), path("png", "name.png"), 660, round(h * 660 / w))
        png(files["logo-mono.svg"], os.path.join(ROOT, "templates/sheets/logo-mono-256.png"), 296, 256)

        # Apple's icon grid: a tile of 824 on 1024 with 185.4 corners, so it sits level with other Dock icons.
        iconset = os.path.join(tempfile.mkdtemp(), "Coppercraft.iconset")
        os.makedirs(iconset)
        for s in (16, 32, 128, 256, 512):
            for k in (1, 2):
                px = s * k
                small = px <= 32
                text = svg(96, 96, tile(margin=1 / 16 if small else 100 / 1024, radius=185.4 / 824, scale=1.14 if small else 1.0), "")
                png(text, os.path.join(iconset, f"icon_{s}x{s}{'@2x' if k == 2 else ''}.png"), px)
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", path("Coppercraft.icns")], check=True)
        shutil.rmtree(os.path.dirname(iconset))


if __name__ == "__main__":
    main()
