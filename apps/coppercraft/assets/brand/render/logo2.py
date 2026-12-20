# Gold-on-black logo concepts: each mark is drawn as a mask, then shaded as polished ENIG gold on a black tile.
#   python3 logo2.py <out-dir>          -> one PNG per concept and size, plus sheet.png
import math, os, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

def P(u, pts): return [(x * u, y * u) for x, y in pts]

def octagon(cx, cy, r, c):
    """Square of half-size r with 45-degree chamfers of c."""
    return [(cx - r + c, cy - r), (cx + r - c, cy - r), (cx + r, cy - r + c), (cx + r, cy + r - c),
            (cx + r - c, cy + r), (cx - r + c, cy + r), (cx - r, cy + r - c), (cx - r, cy - r + c)]

def thick(d, u, pts, w, fill=255):
    """A trace: a polyline of width w with round joints."""
    for a, b in zip(pts, pts[1:]): d.line(P(u, [a, b]), fill=fill, width=int(w * u))
    for x, y in pts: d.ellipse(P(u, [(x - w / 2, y - w / 2), (x + w / 2, y + w / 2)]), fill=fill)

# Each concept draws into (gold, hole, tone) L images, 100 units across. hole = drilled (dark, recessed);
# tone multiplies the gold (for faces that should sit in shadow).
def lettermark(g, h, t, u, small):
    k = 1.25 if small else 1.0
    g.polygon(P(u, octagon(50, 50, 40, 17)), fill=255)
    ri = 15 if small else 19
    g.polygon(P(u, octagon(50, 50, ri, ri * 0.42)), fill=0)
    o = 9 if small else 7  # the opening, cut at 45 degrees like a routed slot
    g.polygon(P(u, [(50, 50 - o), (92, 50 - o - 20), (92, 50 + o + 20), (50, 50 + o)]), fill=0)
    g.polygon(P(u, octagon(50, 50, ri, ri * 0.42)), fill=0)
    if not small:  # a single pad in the counter, the "craft" mark
        g.rectangle(P(u, [(45, 45), (55, 55)]), fill=255)

def bga(g, h, t, u, small):
    r = 11.5 if small else 10.5; p = 27 if small else 26
    for i in range(3):
        for j in range(3):
            x, y = 50 + (i - 1) * p, 50 + (j - 1) * p
            if (i, j) == (0, 0) and not small:  # A1 marked by a smaller ball
                g.ellipse(P(u, [(x - r * 0.62, y - r * 0.62), (x + r * 0.62, y + r * 0.62)]), fill=255)
            else:
                g.ellipse(P(u, [(x - r, y - r), (x + r, y + r)]), fill=255)

def thermal(g, h, t, u, small):
    if small:
        g.ellipse(P(u, [(10, 10), (90, 90)]), fill=255); g.ellipse(P(u, [(32, 32), (68, 68)]), fill=0)
        h.ellipse(P(u, [(32, 32), (68, 68)]), fill=255); return
    g.ellipse(P(u, [(8, 8), (92, 92)]), fill=255)       # the pour
    g.ellipse(P(u, [(20, 20), (80, 80)]), fill=0)       # clearance
    for a in (45, 135, 225, 315):                       # thermal spokes
        ca, sa = math.cos(math.radians(a)), math.sin(math.radians(a))
        thick(g, u, [(50 + ca * 18, 50 + sa * 18), (50 + ca * 34, 50 + sa * 34)], 9)
    g.ellipse(P(u, [(26, 26), (74, 74)]), fill=255)     # annular ring
    g.ellipse(P(u, [(38, 38), (62, 62)]), fill=0)       # drill
    h.ellipse(P(u, [(38, 38), (62, 62)]), fill=255)

def spark(g, h, t, u, small):
    def star(r, w):
        return [(50, 50 - r), (50 + w, 50 - w), (50 + r, 50), (50 + w, 50 + w), (50, 50 + r), (50 - w, 50 + w), (50 - r, 50), (50 - w, 50 - w)]
    if small:
        g.polygon(P(u, star(46, 12)), fill=255); return
    g.polygon(P(u, star(46, 9)), fill=255)
    for a in (45, 135, 225, 315):
        ca, sa = math.cos(math.radians(a)), math.sin(math.radians(a))
        x, y = 50 + ca * 30, 50 + sa * 30
        g.ellipse(P(u, [(x - 3.2, y - 3.2), (x + 3.2, y + 3.2)]), fill=255)

def cube(g, h, t, u, small):
    """An ingot of copper seen isometrically: three faces split by fine gaps, each its own tone."""
    c, r = (50, 52), 44
    pts = [(c[0] + r * math.cos(math.radians(a)), c[1] + r * math.sin(math.radians(a))) for a in range(-90, 270, 60)]
    top = [pts[0], pts[1], c, pts[5]]; right = [pts[1], pts[2], pts[3], c]; left = [pts[5], c, pts[3], pts[4]]
    gap = 4.0 if small else 2.6
    for face, tone in ((top, 255), (right, 120), (left, 190)):
        cx = sum(p[0] for p in face) / 4; cy = sum(p[1] for p in face) / 4
        sh = [(cx + (x - cx) * (1 - gap / 22), cy + (y - cy) * (1 - gap / 22)) for x, y in face]
        g.polygon(P(u, sh), fill=255); t.polygon(P(u, sh), fill=tone)

def trace45(g, h, t, u, small):
    w = 17 if small else 11
    pts = [(20, 78), (44, 78), (80, 42), (80, 24)]
    thick(g, u, pts, w)
    if small:
        g.rectangle(P(u, [(8, 66), (30, 90)]), fill=255); g.ellipse(P(u, [(66, 8), (94, 36)]), fill=255); return
    g.rectangle(P(u, [(9, 67), (29, 89)]), fill=255)    # SMD pad
    g.ellipse(P(u, [(67, 11), (93, 37)]), fill=255)     # via
    g.ellipse(P(u, [(74.5, 18.5), (85.5, 29.5)]), fill=0); h.ellipse(P(u, [(74.5, 18.5), (85.5, 29.5)]), fill=255)

CONCEPTS = [("lettermark", lettermark, "Octagonal C cut like a routed slot, pad in the counter"),
            ("bga", bga, "Solder balls: a 3x3 BGA corner, A1 marked"),
            ("thermal", thermal, "Plated via in a thermal relief"),
            ("spark", spark, "Forge spark: four-point star with sparks"),
            ("ingot", cube, "Copper ingot: an isometric block in three tones"),
            ("trace45", trace45, "One 45-degree trace from pad to via")]

def lin(a): return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)
def srgb(a): a = np.clip(a, 0, 1); return np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)

def render(fn, size, tile=True):
    small = size <= 32
    N = size * (8 if small else 2); u = N / 100
    ins = 0.16 if tile else 0.0  # the mark sits inside the tile
    mu = N * (1 - 2 * ins) / 100
    G, Hh, T = (Image.new("L", (N, N), 0) for _ in range(3)); T.paste(255, (0, 0, N, N))
    off = int(N * ins)
    gi, hi, ti = (Image.new("L", (int(100 * mu) + 1,) * 2, v) for v in (0, 0, 255))
    fn(ImageDraw.Draw(gi), ImageDraw.Draw(hi), ImageDraw.Draw(ti), mu, small)
    G.paste(gi, (off, off)); Hh.paste(hi, (off, off)); T.paste(ti, (off, off))
    g = np.asarray(G, np.float32) / 255; hole = np.asarray(Hh, np.float32) / 255; tone = np.asarray(T, np.float32) / 255
    yy, xx = np.mgrid[0:N, 0:N].astype(np.float32) / N
    # bevel: height from a blurred mask, normals from its slope
    b = max(1.0, N * (0.022 if small else 0.010))
    hgt = np.asarray(G.filter(ImageFilter.GaussianBlur(b)), np.float32) / 255
    hgt = np.minimum(hgt, g) if not small else hgt * g
    gy, gx = np.gradient(hgt)
    k = b * (1.6 if small else 2.2)
    n = np.stack([-gx * k, -gy * k, np.ones_like(gx)], -1); n /= np.linalg.norm(n, axis=-1, keepdims=True)
    L = np.array([-0.45, -0.6, 0.66]); L /= np.linalg.norm(L)
    Hv = L + np.array([0, 0, 1.0]); Hv /= np.linalg.norm(Hv)
    lam = np.clip(n @ L, 0, 1); spec = np.clip(n @ Hv, 0, 1) ** 70
    # polished gold: a studio environment reflected across the flat top (bright top-left, deep bottom-right)
    hi_c, lo_c = lin(np.array([1.0, 0.86, 0.48])), lin(np.array([0.46, 0.25, 0.04]))
    tt = np.clip(0.55 * xx + 0.6 * yy - 0.05, 0, 1)[..., None] ** 1.1
    col = hi_c * (1 - tt) + lo_c * tt
    band = np.exp(-(((xx * 0.8 - yy * 0.55) - 0.12) / 0.09) ** 2)[..., None] * 0.35  # a softbox streak
    col = col * (1 + band) * (0.38 + 0.78 * lam[..., None] / L[2]) * (0.4 + 0.6 * tone[..., None])
    col = col + spec[..., None] * lin(np.array([1.0, 0.95, 0.82])) * 1.4
    # black tile: true black with a faint top sheen and a hairline edge
    if tile:
        bgc = np.zeros((N, N, 3), np.float32) + 0.0012 + 0.006 * np.clip(1 - yy * 1.6, 0, 1)[..., None]
        tm = Image.new("L", (N, N), 0); rr = int(N * 0.225)
        ImageDraw.Draw(tm).rounded_rectangle((0, 0, N - 1, N - 1), rr, fill=255)
        edge = Image.new("L", (N, N), 0)
        if not small: ImageDraw.Draw(edge).rounded_rectangle((0, 0, N - 1, N - 1), rr, outline=255, width=max(1, N // 256))
        e = np.asarray(edge, np.float32)[..., None] / 255 * (0.05 * np.clip(1 - yy, 0.2, 1))[..., None]
        bgc = bgc + e
        alpha = np.asarray(tm, np.float32) / 255
    else:
        bgc = np.zeros((N, N, 3), np.float32); alpha = g.copy()
    # drilled holes: dark barrel, lit on the far wall
    hcol = lin(np.array([0.05, 0.035, 0.02])) * (0.3 + 1.6 * np.clip(yy - 0.45, 0, 1))[..., None]
    out = bgc * (1 - g[..., None]) + col * g[..., None]
    out = out * (1 - hole[..., None]) + (hcol + bgc * 0.2) * hole[..., None]
    if not tile: alpha = np.maximum(g, hole)
    rgba = np.concatenate([srgb(out), alpha[..., None]], -1)
    im = Image.fromarray((np.clip(rgba, 0, 1) * 255 + 0.5).astype(np.uint8))
    im = im.resize((size, size), Image.LANCZOS)
    if small: im = im.filter(ImageFilter.UnsharpMask(1, 60, 1))
    return im

def sheet(outdir, concepts=None, title="CopperCraft logo concepts: gold on black"):
    concepts = concepts or CONCEPTS
    F = lambda s, b=False: ImageFont.truetype("/System/Library/Fonts/HelveticaNeue.ttc", s, index=1 if b else 0)
    W, RH = 1500, 560
    sh = Image.new("RGB", (W, 80 + RH * len(concepts)), (40, 40, 42)); d = ImageDraw.Draw(sh)
    d.text((24, 22), title + "  (512 / 128 / 32 / 16, and 16 px zoomed 8x)", fill=(230, 230, 230), font=F(28, True))
    for i, (name, fn, desc) in enumerate(concepts):
        y0 = 80 + i * RH
        ims = {s: render(fn, s) for s in (512, 128, 32, 16)}
        for s, im in ims.items(): im.save(os.path.join(outdir, f"{name}-{s}.png"))
        sh.paste(ims[512], (24, y0), ims[512])
        d.text((560, y0 + 4), f"{i + 1}. {name}", fill=(240, 240, 240), font=F(30, True))
        d.text((560, y0 + 44), desc, fill=(190, 190, 190), font=F(22))
        sh.paste(ims[128], (560, y0 + 100), ims[128])
        # small sizes on dark and on light
        d.rectangle((720, y0 + 100, 880, y0 + 228), fill=(232, 232, 232))
        sh.paste(ims[32], (740, y0 + 120), ims[32]); sh.paste(ims[16], (800, y0 + 128), ims[16])
        sh.paste(ims[32], (560, y0 + 260), ims[32]); sh.paste(ims[16], (612, y0 + 268), ims[16])
        z = ims[16].resize((128, 128), Image.NEAREST); sh.paste(z, (900, y0 + 100), z)
        z2 = ims[32].resize((128, 128), Image.NEAREST); sh.paste(z2, (1050, y0 + 100), z2)
        d.text((900, y0 + 236), "16 px x8", fill=(160, 160, 160), font=F(18)); d.text((1050, y0 + 236), "32 px x4", fill=(160, 160, 160), font=F(18))
        # a mock title bar / dock row at real size
        d.rectangle((560, y0 + 330, 1470, y0 + 372), fill=(28, 28, 30))
        sh.paste(ims[16], (572, y0 + 343), ims[16])
        d.text((596, y0 + 340), "CopperCraft  -  hero.ccprj", fill=(210, 210, 210), font=F(18))
        d.rectangle((560, y0 + 392, 1470, y0 + 434), fill=(236, 236, 238))
        sh.paste(ims[16], (572, y0 + 405), ims[16])
        d.text((596, y0 + 402), "CopperCraft  -  hero.ccprj", fill=(40, 40, 40), font=F(18))
    sh.save(os.path.join(outdir, "sheet.png"))
    return os.path.join(outdir, "sheet.png")

if __name__ == "__main__":
    out = sys.argv[1]; os.makedirs(out, exist_ok=True)
    print(sheet(out))
