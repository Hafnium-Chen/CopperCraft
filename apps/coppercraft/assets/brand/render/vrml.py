"""Our own VRML models for the hero board: the RF can (KiCad VRML units are 0.1 inch)."""
import os, sys

U = 1 / 2.54

def box(x0, y0, z0, x1, y1, z1, mat):
    v = [(x, y, z) for z in (z0, z1) for y in (y0, y1) for x in (x0, x1)]
    f = [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
    pts = ", ".join(f"{x * U:.4f} {y * U:.4f} {z * U:.4f}" for x, y, z in v)
    idx = ", ".join(" ".join(str(i) for i in face) + " -1" for face in f)
    return (f"Shape {{ appearance Appearance {{ material {mat} }}\n"
            f"  geometry IndexedFaceSet {{ coord Coordinate {{ point [ {pts} ] }} coordIndex [ {idx} ] }} }}\n")

TIN = "Material { diffuseColor 0.62 0.63 0.64 specularColor 0.85 0.86 0.88 ambientIntensity 0.3 shininess 0.55 }"
DARK = "Material { diffuseColor 0.02 0.02 0.025 specularColor 0.05 0.05 0.05 ambientIntensity 0.1 shininess 0.1 }"

def rf_can(w=16.0, h=10.0, t=2.0, wall=0.18):
    s = "#VRML V2.0 utf8\n"
    hw, hh = w / 2, h / 2
    s += box(-hw, -hh, 0, hw, -hh + wall, t, TIN) + box(-hw, hh - wall, 0, hw, hh, t, TIN)
    s += box(-hw, -hh, 0, -hw + wall, hh, t, TIN) + box(hw - wall, -hh, 0, hw, hh, t, TIN)
    s += box(-hw, -hh, t - wall, hw, hh, t, TIN)
    # vent holes in the lid: a grid of dark squares
    for i in range(9):
        for j in range(5):
            x = -hw + 1.6 + i * (w - 3.2) / 8; y = -hh + 1.6 + j * (h - 3.2) / 4
            s += box(x - 0.3, y - 0.3, t, x + 0.3, y + 0.3, t + 0.005, DARK)
    return s

if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "models")
    os.makedirs(out, exist_ok=True)
    open(os.path.join(out, "rf_can.wrl"), "w").write(rf_can())

ETCH = "Material { diffuseColor 0.40 0.41 0.42 specularColor 0.08 0.08 0.08 ambientIntensity 0.4 shininess 0.05 }"

def quads(mask, x0, y0, px, z, mat=ETCH):
    """One flat IndexedFaceSet of run-length quads for a boolean image (row 0 at the top), px mm per pixel."""
    pts, idx = [], []
    for r, row in enumerate(mask):
        c = 0; n = len(row)
        while c < n:
            if not row[c]: c += 1; continue
            e = c
            while e < n and row[e]: e += 1
            xa, xb = x0 + c * px, x0 + e * px; ya, yb = y0 - r * px, y0 - (r + 1) * px
            k = len(pts)
            pts += [(xa, ya), (xb, ya), (xb, yb), (xa, yb)]
            idx.append(f"{k} {k + 3} {k + 2} {k + 1} -1")
            c = e
    p = ", ".join(f"{x * U:.4f} {y * U:.4f} {z * U:.4f}" for x, y in pts)
    return (f"Shape {{ appearance Appearance {{ material {mat} }}\n  geometry IndexedFaceSet {{ solid FALSE coord Coordinate {{ point [ {p} ] }} coordIndex [ {', '.join(idx)} ] }} }}\n")

def marking(w, h, z, lines, logo=None, ppm=24):
    """Laser marking for a package top w x h mm at height z: lines of (text, cap height mm, bold); logo is an L image."""
    im = marking_image(w, h, lines, logo, ppm); W_, H_ = im.size
    m = [[v > 110 for v in im.crop((0, r, W_, r + 1)).getdata()] for r in range(H_)]
    return "#VRML V2.0 utf8\n" + quads(m, -w / 2, h / 2, 1 / ppm, z)

def marking_image(w, h, lines, logo=None, ppm=24):
    """The marking as an L image, ppm pixels per mm (also the Blender decal texture)."""
    from PIL import Image, ImageDraw, ImageFont
    W_, H_ = int(w * ppm), int(h * ppm)
    im = Image.new("L", (W_, H_), 0); d = ImageDraw.Draw(im)
    x = int(0.12 * W_) if logo is None else int(0.12 * W_)
    if logo is not None:
        s = int(min(W_, H_) * 0.34); lg = logo.resize((s, s), Image.LANCZOS)
        im.paste(255, (x, int(0.16 * H_)), lg); y = int(0.16 * H_) + s + int(0.06 * H_)
    else:
        y = int(0.5 * H_ - sum(l[1] for l in lines) * ppm * 0.75)
    for text, ch, bold in lines:
        f = ImageFont.truetype("/System/Library/Fonts/Helvetica.ttc", int(ch * ppm * 1.38), index=1 if bold else 0)
        d.text((x, y), text, fill=255, font=f); y += int(ch * ppm * 1.55)
    return im
