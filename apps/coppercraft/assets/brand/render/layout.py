# Invented board for the splash: writes textures and layout.json. Every part is our own simple geometry.
import json, random, sys, os
from PIL import Image, ImageDraw, ImageFont
PNG, FONT, OUT = sys.argv[1:4]
random.seed(11)
W, H, K = 100, 62, 80  # mm, mm, px/mm
cu, silk, pad = (Image.new("L", (W * K, H * K), 0) for _ in range(3))
dc, ds, dp = (ImageDraw.Draw(i) for i in (cu, silk, pad))
P = lambda x, y: ((x + W / 2) * K, (H / 2 - y) * K)
used, parts = [], []
def free(x, y, w, h, m=0.35):
    return all(abs(x - a) >= (w + c) / 2 + m or abs(y - b) >= (h + d) / 2 + m for a, b, c, d in used) and abs(x) + w / 2 < W / 2 - 1 and abs(y) + h / 2 < H / 2 - 1
def rect(d, x, y, w, h, **k): d.rectangle((*P(x - w / 2, y + h / 2), *P(x + w / 2, y - h / 2)), **k)
def line(d, pts, w):
    q = [P(*p) for p in pts]; d.line(q, fill=255, width=int(w * K), joint="curve")
def via(x, y):
    X, Y = P(x, y); r = .28 * K; dp.ellipse((X - r, Y - r, X + r, Y + r), fill=255); r = .13 * K; dp.ellipse((X - r, Y - r, X + r, Y + r), fill=0)
    dc.ellipse((X - .34 * K, Y - .34 * K, X + .34 * K, Y + .34 * K), fill=255)
font = lambda s: ImageFont.truetype(FONT, int(s * K))
def chip(kind, ref, x, y, w, h, t, **k):
    parts.append(dict(kind=kind, x=x, y=y, w=w, h=h, t=t, **k)); g = k.get("lead", 0) * 2 + 1.0
    used.append((x, y, w + g + .6, h + g + .6))
    a, b, L = w / 2 + g / 2, h / 2 + g / 2, 2.2
    for sx in (-1, 1):
        for sy in (-1, 1):
            line(ds, [(x + sx * (a - L), y + sy * b), (x + sx * a, y + sy * b), (x + sx * a, y + sy * (b - L))], .16)
    X, Y = P(x - a - .7, y + b); ds.polygon([(X - .5 * K, Y - .5 * K), (X + .3 * K, Y), (X - .5 * K, Y + .5 * K)], fill=255)
    ds.text(P(x + a + .3, y + b + .2), ref, font=font(1.3), fill=255)
    if "lead" in k:
        for n, pitch, vert in k["rows"]:
            for i in range(n):
                o = (i - (n - 1) / 2) * pitch
                for s in (-1, 1):
                    if vert: rect(dp, x + o, y + s * (h / 2 + k["lead"] * .75), pitch * .55, k["lead"] * .9, fill=255)
                    else: rect(dp, x + s * (w / 2 + k["lead"] * .75), y + o, k["lead"] * .9, pitch * .55, fill=255)
def bus(x0, y0, x1, y1, n, p0, p1, w=.13, snake=False):
    """n traces, 45 degree jog between two columns of ends."""
    for i in range(n):
        a, b = y0 + (i - (n - 1) / 2) * p0, y1 + (i - (n - 1) / 2) * p1
        dy = b - a; mid = (x0 + x1) / 2 + (i - (n - 1) / 2) * p0 * (.41 if dy < 0 else -.41)
        h = abs(dy) / 2; pts = [(x0, a), (mid - h, a), (mid + h, b), (x1, b)]
        if snake and i % 2:
            xs = x1 - 5; pts = pts[:-1] + [(xs, b)]
            for k in range(4): pts += [(xs + .3 + k * 1.0, b), (xs + .45 + k, b + .22), (xs + .75 + k, b + .22), (xs + .9 + k, b)]
            pts += [(x1, b)]
        line(dc, pts, w)
        if i % 3 == 0: via(x0 + .2, a)

chip("bga", "U1", 6, 1, 23, 23, 1.5, mark=True)
chip("bga", "U2", 37, 13.5, 11, 13, 1.0, words=["CCD4", "16G-3200"])
chip("bga", "U3", 37, -10.5, 11, 13, 1.0, words=["CCD4", "16G-3200"])
chip("qfp", "U4", -22, -15, 14, 14, 1.4, lead=1.0, rows=[(25, .5, 1), (25, .5, 0)], words=["CC-IO", "100 PIN"])
chip("qfn", "U5", -17, 5, 7, 7, .85, lead=.25, rows=[(12, .5, 1), (12, .5, 0)], words=["CC-PHY", "1G"])
chip("can", "FL1", -35, 13.5, 20, 11, 2.6)
chip("qfp", "U6", 4, -20, 5, 4, 1.45, lead=1.0, rows=[(4, 1.27, 1)])
chip("xtal", "Y1", -10, 13.5, 3.2, 2.5, .8)
for i, x in enumerate((-41, -34)): chip("coil", f"L{i+1}", x, -2, 5, 5, 2.8)
for i, x in enumerate((-44, -37)): chip("elko", f"C{i+1}", x, -21, 6.3, 6.3, 6.5)
parts.append(dict(kind="header", x=12, y=27.5, n=14)); used.append((12, 27.5, 37, 5.5))
for i in range(14):
    for j in (-1, 1): X, Y = P(12 + (i - 6.5) * 2.54, 27.5 + j * 1.27); dp.ellipse((X - .85 * K, Y - .85 * K, X + .85 * K, Y + .85 * K), fill=255)
for x, y in ((-46.5, 27.5), (46.5, 27.5), (46.5, -27.5), (-46.5, -27.5)):
    X, Y = P(x, y); r = 3 * K; dp.ellipse((X - r, Y - r, X + r, Y + r), fill=255); r = 1.6 * K; dp.ellipse((X - r, Y - r, X + r, Y + r), fill=0)
    parts.append(dict(kind="hole", x=x, y=y)); used.append((x, y, 6.6, 6.6))
# buses
bus(17.5, 8, 31.5, 14, 16, .42, .62, snake=True); used.append((24.5, 11, 13, 12))
bus(17.5, -5, 31.5, -10, 16, .42, .62, snake=True); used.append((24.5, -8, 13, 12))
bus(-13.2, 5, -5.5, 5, 10, .5, .5); used.append((-9.5, 5, 7, 6))
bus(-14, -13, -5.5, -5, 14, .5, .42); used.append((-10, -9.5, 7, 13))
for i in range(12):
    x = -2 + i * 1.0; line(dc, [(x, 12.5), (x, 18 + i * .3), (x + 2, 20 + i * .3), (x + 2, 26)], .15)
used.append((5, 18, 15, 8))
used.append((33, -27.6, 28, 3))
# passives in rows round the chips, then loose ones
def passive(x, y, rot, kind):
    w, h = (1.7, .9) if rot == 0 else (.9, 1.7)
    if not free(x, y, w, h, .2): return
    used.append((x, y, w, h)); parts.append(dict(kind=kind, x=x, y=y, r=rot))
    for s in (-1, 1): rect(dp, x + (s * .55 if rot == 0 else 0), y + (s * .55 if rot else 0), .55, .6 if rot == 0 else .55, fill=255)
    if random.random() < .8:
        s = random.choice((-1, 1)); a = (x + s * .55, y) if rot == 0 else (x, y + s * .55); b = (a[0] + s * .9 * (rot == 0), a[1] + s * .9 * (rot != 0)); line(dc, [a, b], .2); via(*b)
    if random.random() < .5: ds.text(P(x + .7, y + 1.4), f"{'R' if kind == 'res' else 'C'}{random.randint(10, 199)}", font=font(.75), fill=255)
for gx, gy, nx, ny, sx, sy, rot in ((-34, 5, 6, 2, 1.6, 2.4, 90), (6, -14.2, 13, 1, 1.7, 0, 90), (6, -16.8, 5, 1, 1.7, 0, 90), (37, 1.5, 7, 2, 1.6, 2.2, 90), (37, -20, 7, 2, 1.6, 2.2, 90), (-17, -1.5, 4, 1, 1.8, 0, 90), (16, -22, 6, 3, 2.4, 1.6, 0), (-9, -22, 4, 4, 2.4, 1.6, 0), (-22, 13.5, 3, 4, 2.4, 1.6, 0), (22, 21, 4, 2, 2.4, 1.6, 0)):
    for i in range(nx):
        for j in range(ny): passive(gx + (i - (nx - 1) / 2) * sx, gy + (j - (ny - 1) / 2) * sy, rot, "cap" if j % 2 == 0 else "res")
for _ in range(900):
    if sum(p["kind"] in ("cap", "res") for p in parts) > 210: break
    passive(round(random.uniform(-48, 48) / 1.0), round(random.uniform(-29, 29) / 1.0), random.choice((0, 90)), random.choice(("cap", "cap", "res")))
for _ in range(500):
    x, y = random.uniform(-48, 48), random.uniform(-29, 29)
    if free(x, y, .7, .7, .1): used.append((x, y, .7, .7)); via(x, y)
ds.text(P(20, -26.5), "CopperCraft   DEMO BOARD   REV A", font=font(1.6), fill=255)
for n, i in (("cu", cu), ("silk", silk), ("pad", pad)): i.save(f"{OUT}/{n}.png")
# laser marking for U1, 1024 px for 23 mm, brightness = depth of the mark
m = Image.new("L", (2048, 2048), 0); d = ImageDraw.Draw(m)
s = 11.5
off = lambda pts: [(330 + x * s, 380 + y * s) for x, y in pts]
d.polygon(off([(22, 0), (50, 0), (40, 16), (29, 16), (20, 28), (29, 40), (40, 40), (50, 56), (22, 56), (2, 28)]), fill=120)
for c in ([(54, 0), (72, 0), (62, 16), (44, 16)], [(44, 40), (62, 40), (72, 56), (54, 56)]): d.polygon(off(c), fill=255)
nm = Image.open(f"{PNG}/name.png").convert("RGBA").getchannel("A"); nm = nm.resize((1390, int(1390 * nm.height / nm.width))); m.paste(nm.point(lambda v: v * 210 // 255), (345, 1190), nm)
f = ImageFont.truetype(FONT, 120); d.text((345, 1470), "CX7-H256  2652", font=f, fill=170)
d.ellipse((110, 110, 250, 250), fill=150); m.save(f"{OUT}/mark.png")
for p in parts:
    if "words" in p:
        w = Image.new("L", (700, int(700 * p["h"] / p["w"])), 0); d = ImageDraw.Draw(w)
        for i, t in enumerate(p["words"]): d.text((110, 170 + i * 120), t, font=ImageFont.truetype(FONT, 105 if i == 0 else 80), fill=170)
        d.ellipse((40, 40, 100, 100), fill=150); p["png"] = f"words-{len(p['words'][0])}-{p['x']}.png"; w.save(f"{OUT}/{p['png']}")
json.dump(parts, open(f"{OUT}/layout.json", "w"))
print(len(parts))
