# Splash hero render: the splash board's copper exploded into a floating stackup (or a macro shot of it),
# rendered with numpy + Pillow. Usage: python3 stackup.py <board.kicad_pcb> <out.png> [variant]
# Variants: molten (default), rift, macro. Output is 1920x1080, the splash card's 2x size.
import math, sys, time
import numpy as np
from PIL import Image
from board import Board, Raster, arr
import fx

W, H, SS, PPM = 1920, 1080, 2, 40
T0 = time.time()
def log(*a): print(f"[{time.time() - T0:6.1f}s]", *a, file=sys.stderr, flush=True)

def masks(b):
    R = Raster(b, PPM)
    out = {}
    mount = [v for v in b.vias if v[1] > 2]; vias = [v for v in b.vias if v[1] <= 2]
    stitch = [v for v in vias if v[1] < 0.55]
    def draw(fn, fill=0):
        im, d = R.new(fill); fn(d); return arr(im)
    def holes(d):
        for c, s, h in vias: R.disc(d, c, h, 0)
        for c, s, h in mount: R.disc(d, c, h, 0)
        for p in b.pads:
            if p["tht"] and p["drill"]: R.disc(d, p["at"], p["drill"], 0)
    def fcu(d):
        for a, c, w, l in b.segs:
            if l == "F.Cu": R.stroke(d, [a, c], w)
        for p in b.pads:
            if p["top"]: R.pad(d, p)
        for c, s, h in b.vias: R.disc(d, c, s)
        holes(d)
    out["F.Cu"] = draw(fcu)
    def bcu(d):
        R.outline(d, 0.5)
        for a, c, w, l in b.segs:
            if l == "B.Cu": R.stroke(d, [a, c], w + 0.6, 0)
        for p in b.pads:
            if p["tht"]: R.pad(d, p, 0.35, 0)
        for c, s, h in vias:
            if (c, s, h) not in stitch: R.disc(d, c, s + 0.6, 0)
        for c, s, h in mount: R.disc(d, c, s + 0.8, 0)
        for a, c, w, l in b.segs:
            if l == "B.Cu": R.stroke(d, [a, c], w)
        for p in b.pads:
            if p["tht"]: R.pad(d, p)
        for c, s, h in b.vias: R.disc(d, c, s)
        holes(d)
    out["B.Cu"] = draw(bcu)
    def plane(splits):
        def fn(d):
            R.outline(d, 0.6)
            for pts in splits: R.stroke(d, pts, 0.5, 0)
            for c, s, h in vias:
                if (c, s, h) not in stitch: R.disc(d, c, s + 0.7, 0)
            for p in b.pads:
                if p["tht"]: R.disc(d, p["at"], max(p["size"]) + 0.6, 0)
            for c, s, h in mount: R.disc(d, c, s + 1.0, 0)
            holes(d)
        return fn
    out["In1"] = draw(plane([]))
    out["In2"] = draw(plane([[(0, 23.5), (18, 23.5), (20.5, 21), (20.5, 0)], [(20.5, 21), (37, 21), (37, 34)], [(37, 12.5), (56, 12.5)]]))
    def mask(d):
        R.outline(d)
        for p in b.pads:
            if p["top"]: R.pad(d, p, 0.06, 0)
        for c, s, h in mount: R.disc(d, c, s + 0.2, 0)
        for c, s, h in vias: R.disc(d, c, h, 0)
    out["mask"] = draw(mask)
    def silk(d):
        for pts, w in b.silk: R.stroke(d, pts, max(w, 0.15))
    out["silk"] = draw(silk)
    def slab(d):
        R.outline(d); holes(d)
    out["slab"] = draw(slab)
    def outline_edge(d):
        R.outline(d); R.outline(d, 0.35, 0)
    out["edge"] = draw(outline_edge)
    out["vias"], out["mount"] = vias, mount
    out["tht"] = [p for p in b.pads if p["tht"]]
    return out, R

def grid(R):
    ys, xs = np.mgrid[0:R.h, 0:R.w].astype(np.float32)
    return R.b.x0 + (xs + 0.5) / PPM, R.b.y1 - (ys + 0.5) / PPM

def inner_rim(m, s):
    """Bright band just inside every edge of mask `m` (s in texels)."""
    return np.clip(m - fx.blur(m, s), 0, 1) * 2.2

def copper_tex(m, X, Y, heat, glow, sweep, metal=1.0, rim=1.0):
    """Premultiplied RGBA for a copper layer: brushed metal lit by a raking band, plus molten emission."""
    ang, c, wid = sweep
    band = np.exp(-(((X * math.cos(ang) + Y * math.sin(ang)) - c) / wid)**2)
    lit = 0.05 + 1.2 * band
    e = inner_rim(m, 2.5)
    rgb = m[..., None] * (np.array([0.95, 0.42, 0.18], np.float32) * lit[..., None] * metal)
    rgb += (m * heat * 0.55 + e * rim)[..., None] * np.array(glow, np.float32)
    return np.dstack([rgb, m]).astype(np.float32)

def glass_tex(m, X, Y, tint, alpha, edge):
    weave = 0.75 + 0.25 * (np.sin(X * 2 * math.pi / 0.6) * np.sin(Y * 2 * math.pi / 0.6))**2
    a = m * alpha * weave
    rim = inner_rim(m, 6) * edge
    rgb = (a + rim * 0.5)[..., None] * np.array(tint, np.float32)
    return np.dstack([rgb, np.clip(a + rim * 0.15, 0, 1)]).astype(np.float32)

def render_plane(cam, rays, tex, z, R):
    x, y, t = cam.plane(rays, z)
    col = (x - R.b.x0) * PPM - 0.5; row = (R.b.y1 - y) * PPM - 0.5
    img = fx.sample(tex, col, row)
    img[~np.isfinite(t)] = 0
    return fx.down(img, SS), fx.down(np.where(np.isfinite(t), t, 1e6), SS)

def outline_pts(b, n=10):
    r = b.radius; pts = []
    for cx, cy, a0 in ((b.x1 - r, b.y1 - r, 0), (b.x0 + r, b.y1 - r, 90), (b.x0 + r, b.y0 + r, 180), (b.x1 - r, b.y0 + r, 270)):
        for k in range(n + 1):
            t = math.radians(a0 + 90 * k / n); pts.append((cx + r * math.cos(t), cy + r * math.sin(t)))
    return pts

def slab_sides(cam, b, z0, z1, tint, light):
    """Side faces of a glass slab, as premultiplied RGBA at the output size."""
    from PIL import ImageDraw
    pts = outline_pts(b)
    rgb = Image.new("RGB", (W * SS, H * SS)); al = Image.new("L", (W * SS, H * SS))
    dr, da = ImageDraw.Draw(rgb), ImageDraw.Draw(al)
    quads = []
    for i in range(len(pts)):
        a, c = pts[i], pts[(i + 1) % len(pts)]
        q = np.array([[a[0], a[1], z0], [c[0], c[1], z0], [c[0], c[1], z1], [a[0], a[1], z1]])
        s, z = cam.project(q)
        nrm = np.array([c[1] - a[1], -(c[0] - a[0]), 0]); nrm /= np.linalg.norm(nrm) + 1e-9
        facing = -(nrm @ cam.f)
        quads.append((z.mean(), s, facing, nrm))
    for z, s, facing, nrm in sorted(quads, key=lambda q: -q[0]):
        k = max(0.0, float(nrm @ fx.norm(light))) * 0.8 + 0.25
        a = 0.16 if facing > 0 else 0.06
        col = tuple(int(min(255, 255 * v * k * (1.0 if facing > 0 else 0.4))) for v in tint)
        poly = [tuple(p) for p in s]
        dr.polygon(poly, fill=col); da.polygon(poly, fill=int(255 * a))
    a = np.asarray(al, np.float32) / 255; c = np.asarray(rgb, np.float32) / 255 * 1.4
    return fx.down(np.dstack([c * a[..., None], a]), SS)

def pillars(cam, pts, z0, z1, color, fade_top=0.0, wmm=0.1):
    """Vertical light shafts `wmm` wide through the stack at board points `pts` ((x, y), brightness);
    additive RGB at the output size."""
    from PIL import ImageDraw
    im = Image.new("F", (W * SS, H * SS)); d = ImageDraw.Draw(im)
    n = 24
    for (x, y), inten0 in pts:
        for k in range(n):
            za = z0 + (z1 - z0) * k / n; zb = z0 + (z1 - z0) * (k + 1) / n
            s, depth = cam.project(np.array([[x, y, za], [x, y, zb]]))
            f = k / (n - 1)
            inten = 1.0 if f < 1 - fade_top else max(0.0, (1 - f) / max(fade_top, 1e-3))
            px = max(1, int(cam.fl * wmm / depth.mean()))
            d.line([tuple(s[0]), tuple(s[1])], fill=float(inten * inten0), width=px)
    core = fx.down(np.asarray(im, np.float32), SS)
    out = core[..., None] * np.array([1.0, 0.9, 0.75], np.float32) * 1.6 + fx.blur(core, 4)[..., None] * np.array(color, np.float32) * 1.5
    return out + fx.up(fx.blur(fx.down(core[..., None], 4), 10), (H, W)) * np.array(color, np.float32) * 2.5

def background(cam, center_px, warm, cool, seed=3):
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    cx, cy = center_px
    r = np.sqrt(((xx - cx) / W)**2 + ((yy - cy) / H * 0.6)**2)
    n = fx.noise(H, W, seed, 5, 3)
    haze = np.exp(-(r / 0.38)**2)[..., None] * np.array(warm, np.float32) * (0.5 + 0.9 * n[..., None])
    tl = np.exp(-(((xx - W * 0.15) / W)**2 + ((yy - H * 0.05) / H)**2) / 0.18)[..., None] * np.array(cool, np.float32)
    base = np.array([0.002, 0.005, 0.008], np.float32) * (1.4 - xx / W)[..., None]
    return base + haze + tl * (0.6 + 0.6 * n[..., None])

# Variants: where the camera sits and how the stack is spread.
VARIANTS = {
    "molten": dict(gap=6.0, el=27, az=-68, dist=225, fov=28, shift=(0.15, -0.01), roll=0, focus="F.Cu", aperture=55,
                   heat=1.0, warm=(0.05, 0.016, 0.005), cool=(0.0, 0.006, 0.01), rays=0.5, exposure=1.1),
    "rift": dict(gap=8.5, el=18, az=-40, dist=170, fov=34, shift=(0.17, 0.0), roll=-5, focus="F.Cu", aperture=38,
                 heat=1.3, warm=(0.06, 0.02, 0.006), cool=(0.0, 0.01, 0.02), rays=0.6, exposure=1.0),
}

def stack(b, out, v):
    M, R = masks(b); log("masks")
    X, Y = grid(R)
    g = v["gap"]
    Z = {"B.Cu": 0, "In2": g, "slab0": 1.75 * g - 1.4, "slab1": 1.75 * g + 1.4, "In1": 2.5 * g, "F.Cu": 3.5 * g, "mask": 4.5 * g}
    zc = Z["mask"] / 2
    c = np.array([28.0, 17.0, zc]); el, az = math.radians(v["el"]), math.radians(v["az"])
    eye = c + v["dist"] * np.array([math.cos(el) * math.cos(az), math.cos(el) * math.sin(az), math.sin(el)])
    cam = fx.Camera(eye, c, v["fov"], W * SS, H * SS, v["shift"], v["roll"])
    cam1 = fx.Camera(eye, c, v["fov"], W, H, v["shift"], v["roll"])
    rays = cam.rays()
    heat = 0.6 + 0.8 * fx.noise(R.h, R.w, 11, 4, 4); heat *= v["heat"]
    molten = (1.0, 0.36, 0.08); ember = (1.0, 0.28, 0.05)
    noh = M["slab"] > 0.5
    T = {
        "B.Cu": copper_tex(M["B.Cu"], X, Y, heat * 0.08, ember, (0.5, 30, 6), 0.3, 0.8),
        "In2": copper_tex(M["In2"], X, Y, heat * 0.06, ember, (0.8, 40, 6), 0.35, 1.2),
        "In1": copper_tex(M["In1"], X, Y, heat * 0.06, ember, (0.7, 22, 6), 0.4, 1.4),
        "F.Cu": copper_tex(M["F.Cu"], X, Y, heat, molten, (0.6, 34, 8), 1.0, 1.5),
        "slab0": glass_tex(M["slab"], X, Y, (1.0, 0.45, 0.12), 0.06, 0.6),
        "slab1": glass_tex(M["slab"], X, Y, (1.0, 0.5, 0.16), 0.07, 0.9),
    }
    sm = M["mask"] * 0.22
    mrim = inner_rim(1 - M["mask"], 2.0) * noh
    silk = M["silk"] * M["mask"]
    rgb = sm[..., None] * np.array([0.01, 0.03, 0.035], np.float32) + (mrim * 0.6)[..., None] * np.array([0.3, 0.75, 1.0], np.float32) \
        + silk[..., None] * np.array([0.9, 0.95, 1.0], np.float32) * 0.5 + inner_rim(M["slab"], 5)[..., None] * np.array([0.25, 0.6, 0.8], np.float32) * 0.6
    T["mask"] = np.dstack([rgb, np.clip(sm + silk * 0.6 + mrim * 0.3, 0, 1)]).astype(np.float32)
    log("textures")
    img = np.zeros((H, W, 4), np.float32)
    fd = cam1.project(np.array([28.0, 17.0, Z[v["focus"]] if v["focus"] in Z else Z["slab1"]]))[1]
    def coc(t): return np.clip(v["aperture"] * np.abs(t - fd) / t, 0, 26)
    order = ["B.Cu", "In2", "slab0", "slab1", "In1", "F.Cu", "mask"]
    for name in order:
        layer, t = render_plane(cam, rays, T[name], Z[name], R)
        if name == "slab1":
            sides = slab_sides(cam, b, Z["slab0"], Z["slab1"], (1.0, 0.5, 0.18), (-0.4, -0.7, 0.6))
            fx.over(img, fx.defocus(sides, coc(t)))
        fx.over(img, fx.defocus(layer, coc(t)))
        log(name)
    rng = np.random.default_rng(5)
    vias = [(c_, h * 2.5 * rng.uniform(0.35, 1.0)) for c_, s, h in M["vias"] if s > 0.55] + [(p["at"], rng.uniform(0.3, 1.0)) for p in M["tht"]]
    beams = pillars(cam, vias, Z["B.Cu"] - 2, Z["mask"] + 0.4 * g, (1.0, 0.45, 0.12), 0.35)
    tmid = render_plane(cam, rays, T["In1"][..., :1] * 0, Z["In1"], R)[1]
    beams = fx.defocus(np.dstack([beams, np.zeros((H, W), np.float32)]), coc(tmid))[..., :3]
    log("pillars")
    centre, _ = cam1.project(c)
    bg = background(cam1, centre, v["warm"], v["cool"])
    rgb = bg * (1 - img[..., 3:4]) + img[..., :3] + beams
    lum = np.clip(rgb.mean(-1, keepdims=True) - 0.6, 0, None)
    rays_ = fx.godrays(fx.down(rgb * (lum > 0), 2), (centre[0] / 2, (centre[1] - H * 0.45) / 2), 40, 0.97, 0.4)
    rgb = rgb + fx.up(rays_, (H, W)) * v["rays"]
    rgb = fx.bloom(rgb, 0.8)
    log("post")
    fx.finish(rgb, v["exposure"]).save(out)
    log("saved", out)

def macro(b, out):
    """Low macro across the top copper: black matte mask, ENIG gold pads, traces lit like a city at night
    with comets of light running along the nets, deep bokeh behind."""
    M, R = masks(b); X, Y = grid(R); log("masks")
    rng = np.random.default_rng(9)
    im, d = R.new()
    for a, c, w, l in b.segs:
        L = math.hypot(c[0] - a[0], c[1] - a[1])
        if l != "F.Cu" or L < 1.5 or rng.random() > 0.8: continue
        head = rng.uniform(0.3, 1.0); n = 30
        for k in range(n):
            f0, f1 = k / n, (k + 1) / n
            if f1 > head: break
            p = lambda f: (a[0] + (c[0] - a[0]) * f, a[1] + (c[1] - a[1]) * f)
            R.stroke(d, [p(f0), p(f1)], w, int(255 * ((f1 / head) ** 3)))
    comet = arr(im)
    trace = M["F.Cu"]
    pads = np.clip(M["F.Cu"] * (1 - M["mask"]), 0, 1)
    board = M["slab"]
    sweep = np.exp(-(((X * 0.8 + Y * 0.6) - 30) / 7)**2)
    mask_rgb = board[..., None] * np.array([0.012, 0.014, 0.016], np.float32) * (0.6 + 2.5 * sweep[..., None])
    under = trace * M["mask"]
    heat = 0.5 + 0.8 * fx.noise(R.h, R.w, 21, 4, 5)
    city = under[..., None] * (np.array([1.0, 0.42, 0.12], np.float32) * 1.1 * heat[..., None]) + inner_rim(under, 2)[..., None] * np.array([1.0, 0.55, 0.25], np.float32) * 0.5
    gold = pads[..., None] * np.array([1.0, 0.72, 0.28], np.float32) * (0.25 + 2.2 * sweep[..., None]) + inner_rim(pads, 2)[..., None] * np.array([1.0, 0.8, 0.5], np.float32) * 0.8
    streak = comet[..., None] * np.array([1.0, 0.85, 0.6], np.float32) * 12.0
    silk = (M["silk"] * M["mask"])[..., None] * np.array([0.5, 0.55, 0.6], np.float32) * (0.2 + sweep[..., None])
    tex = np.dstack([mask_rgb + city + gold + streak + silk, board]).astype(np.float32)
    log("textures")
    eye = np.array([2.0, -9.0, 4.2]); target = np.array([34.0, 20.0, 0.0])
    cam = fx.Camera(eye, target, 50, W * SS, H * SS, (0.1, -0.06), -3)
    cam1 = fx.Camera(eye, target, 50, W, H, (0.1, -0.06), -3)
    rays = cam.rays()
    layer, t = render_plane(cam, rays, tex, 0.0, R)
    fd = cam1.project(np.array([28.0, 17.0, 0.0]))[1]
    coc = np.clip(40 * np.abs(t - fd) / t, 0, 26)
    layer = fx.defocus(layer, coc); log("dof")
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    n = fx.noise(H, W, 4, 5, 3)
    sky = np.array([0.002, 0.005, 0.008], np.float32) + np.exp(-(((xx - W * 0.75) / W)**2 + ((yy - H * 0.25) / H)**2) / 0.05)[..., None] * np.array([0.06, 0.02, 0.006], np.float32) * (0.5 + n[..., None])
    rgb = sky * (1 - layer[..., 3:4]) + layer[..., :3]
    rgb = fx.bloom(rgb, 0.7); log("post")
    fx.finish(rgb, 1.15).save(out); log("saved", out)

if __name__ == "__main__":
    b = Board(sys.argv[1]); name = sys.argv[3] if len(sys.argv) > 3 else "molten"
    macro(b, sys.argv[2]) if name == "macro" else stack(b, sys.argv[2], VARIANTS[name])
