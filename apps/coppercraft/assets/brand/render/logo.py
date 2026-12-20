# The Coppercraft mark: a differential pair with a length-tuning meander and 45 degree bends, ending in vias.
# One geometry feeds the SVGs and the PNGs (Pillow, 8x supersampled), so they always match.
# Usage: python3 logo.py <concept> <out-dir> [sizes...]   (writes <concept>-<size>.png and <concept>.svg)
import math, sys
from PIL import Image, ImageDraw

TILE_A, TILE_B = "#252b35", "#11141a"
CU = ["#c0622f", "#e88d55", "#ffc08a"]  # copper gradient, bottom left to top right

def offset(pts, d):
    """Polyline `pts` offset sideways by `d` (left of travel positive), with mitred joins."""
    def nrm(a, b):
        dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); return (-dy / L, dx / L)
    out = []
    for i, p in enumerate(pts):
        if i == 0: n = nrm(pts[0], pts[1]); out.append((p[0] + n[0] * d, p[1] + n[1] * d)); continue
        if i == len(pts) - 1: n = nrm(pts[-2], pts[-1]); out.append((p[0] + n[0] * d, p[1] + n[1] * d)); continue
        n1, n2 = nrm(pts[i - 1], p), nrm(p, pts[i + 1])
        mx, my = n1[0] + n2[0], n1[1] + n2[1]; k = d / max(1e-6, (mx * n1[0] + my * n1[1]))
        out.append((p[0] + mx * k, p[1] + my * k))
    return out

def chamfer(pts, c):
    """Cut every corner of `pts` by `c` (45 degree corners become two 22.5 degree ones; 90 become 45)."""
    out = [pts[0]]
    for i in range(1, len(pts) - 1):
        a, p, b = pts[i - 1], pts[i], pts[i + 1]
        def towards(q, L): dx, dy = q[0] - p[0], q[1] - p[1]; n = math.hypot(dx, dy); L = min(L, n / 2); return (p[0] + dx / n * L, p[1] + dy / n * L)
        out += [towards(a, c), towards(b, c)]
    out += [pts[-1]]
    return [p for i, p in enumerate(out) if i == 0 or math.hypot(p[0] - out[i - 1][0], p[1] - out[i - 1][1]) > 1e-6]

# Concepts. Each is a centreline in a 64 unit tile (y down), pair half-spacing, trace width, chamfer,
# and what sits at the two ends ("vias" fans the pair out 45 degrees into two vias). `small` is the
# simplified drawing used at 32 px and below, where a meander would blur.
def concept(name, small=False):
    if name == "monogram":
        # The pair draws a C; its top arm is length tuned with one accordion bump.
        if small: return dict(line=[(50, 14), (22, 14), (12, 24), (12, 40), (22, 50), (50, 50)], half=6.0, w=5.4, cham=3, fan=3.4, ends=("vias", "vias"))
        line = [(51, 17), (46, 17), (46, 31), (32, 31), (32, 17), (22, 17), (12, 27), (12, 39), (22, 49), (51, 49)]
        return dict(line=line, half=3.6, w=3.4, cham=2.8, fan=3.4, ends=("vias", "vias"))
    if name == "serpentine":
        # Rises from the bottom left at 45 degrees, tunes with a trombone, climbs out to vias.
        if small: return dict(line=[(4, 50), (18, 36), (30, 36), (44, 22)], half=6.0, w=5.6, cham=0, fan=3.4, ends=("vias", "vias"))
        line = [(0, 58), (8, 50), (16, 50), (16, 28), (30, 28), (30, 50), (38, 50), (49, 39), (49, 31)]
        return dict(line=line, half=3.6, w=3.4, cham=2.8, fan=3.4, ends=("vias", "vias"))
    if name == "skew":
        # A pair turning 45 degrees; the inner trace carries bumps that match its length to the outer.
        if small: return dict(line=[(6, 44), (24, 44), (44, 24)], half=6.0, w=5.6, cham=0, fan=3.4, ends=("vias", "vias"))
        line = [(2, 46), (37, 46), (52, 31)]
        return dict(line=line, half=4.6, w=3.4, cham=0, fan=3.4, ends=("vias", "vias"), bumps=(1, 1, 5, 2, 3.2, 3.2, 4.4))
    raise SystemExit(f"unknown concept {name}")

def sawtooth(p, seg, x0, n, h, top, gap):
    """Insert `n` trapezoid bumps of height `h` (to the left of travel on screen) on segment `seg` of trace `p`."""
    a, b = p[seg], p[seg + 1]
    dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); dx, dy = dx / L, dy / L; nx, ny = dy, -dx
    pts = []
    for i in range(n):
        s0 = x0 + i * (2 * h + top + gap)
        for s_, o in ((s0, 0), (s0 + h, h), (s0 + h + top, h), (s0 + 2 * h + top, 0)):
            pts.append((a[0] + dx * s_ + nx * o, a[1] + dy * s_ + ny * o))
    p[seg + 1:seg + 1] = pts

def geometry(name, small):
    c = concept(name, small)
    line = chamfer(c["line"], c["cham"]) if c["cham"] else c["line"]
    pair = [offset(line, c["half"]), offset(line, -c["half"])]
    for p in pair:  # a too-short segment inverts on the inside of a bend
        for i in range(len(p) - 1):
            u, v = (p[i + 1][0] - p[i][0], p[i + 1][1] - p[i][1]), (line[i + 1][0] - line[i][0], line[i + 1][1] - line[i][1])
            assert u[0] * v[0] + u[1] * v[1] > 0, f"{name}: segment {i} inverts; lengthen it or reduce the chamfer"
    if "bumps" in c and not small:
        seg, k, x0, n, h, top, gap = c["bumps"]; sawtooth(pair[k], seg - 1, x0, n, h, top, gap)
    vias = []
    for end, idx in zip(c["ends"], (0, -1)):
        if end != "vias": continue
        for p, sgn in zip(pair, (1, -1)):
            a, b = (p[1], p[0]) if idx == 0 else (p[-2], p[-1])
            dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); dx, dy = dx / L, dy / L
            s_ = sgn if idx else -sgn
            nx, ny = -dy * s_, dx * s_
            f = c["fan"]; q = (b[0] + (dx + nx) * f, b[1] + (dy + ny) * f); e = (q[0] + dx * f * 0.9, q[1] + dy * f * 0.9)
            if idx == 0: p[:0] = [e, q]
            else: p += [q, e]
            vias.append(e)
    # Fit the drawing (traces and via pads) centred in the tile with an even margin.
    w, r = c["w"], c["w"] * 1.2
    xs = [x for p in pair for x, _ in p]; ys = [y for p in pair for _, y in p]
    x0 = min(min(xs) - w / 2, *(x - r for x, _ in vias)); x1 = max(max(xs) + w / 2, *(x + r for x, _ in vias))
    y0 = min(min(ys) - w / 2, *(y - r for _, y in vias)); y1 = max(max(ys) + w / 2, *(y + r for _, y in vias))
    m = 5 if small else 8
    k = min((64 - 2 * m) / (x1 - x0), (64 - 2 * m) / (y1 - y0)); cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    T = lambda q: (32 + (q[0] - cx) * k, 32 + (q[1] - cy) * k)
    return [[T(q) for q in p] for p in pair], w * k, [T(v) for v in vias]

def svg(name, tile=True, mono=False, small=False, text=None):
    pair, w, vias = geometry(name, small)
    r = w * 1.2; hole = w * 0.45
    ink = "#000000" if mono else "url(#copper)"
    s = []
    width = 64 if text is None else 360
    s.append(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 64" width="{width}" height="64">')
    s.append(f'  <!-- Coppercraft mark: a differential pair with a length-tuning meander and 45 degree bends ({name}). Generated by render/logo.py. -->')
    if not mono:
        s.append('  <defs>')
        s.append(f'    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{TILE_A}"/><stop offset="1" stop-color="{TILE_B}"/></linearGradient>')
        s.append(f'    <linearGradient id="copper" gradientUnits="userSpaceOnUse" x1="6" y1="58" x2="58" y2="6"><stop offset="0" stop-color="{CU[0]}"/><stop offset="0.55" stop-color="{CU[1]}"/><stop offset="1" stop-color="{CU[2]}"/></linearGradient>')
        s.append('    <clipPath id="clip"><rect x="2" y="2" width="60" height="60" rx="14"/></clipPath>')
        s.append('  </defs>')
    if tile:
        s.append('  <rect x="2" y="2" width="60" height="60" rx="14" fill="url(#tile)"/>')
        s.append('  <rect x="2.5" y="2.5" width="59" height="59" rx="13.5" fill="none" stroke="#ffffff" stroke-opacity="0.08"/>')
    clip = ' clip-path="url(#clip)"' if tile else ""
    s.append(f'  <g{clip} fill="none" stroke="{ink}" stroke-width="{w:.2f}" stroke-linecap="round" stroke-linejoin="round">')
    for p in pair:
        s.append('    <polyline points="' + " ".join(f"{x:.2f},{y:.2f}" for x, y in p) + '"/>')
    s.append('  </g>')
    for x, y in vias:
        if mono:
            s.append(f'  <circle cx="{x:.2f}" cy="{y:.2f}" r="{(r + hole) / 2:.2f}" fill="none" stroke="#000000" stroke-width="{r - hole:.2f}"/>')
        else:
            s.append(f'  <circle cx="{x:.2f}" cy="{y:.2f}" r="{r:.2f}" fill="{ink}"/>')
            s.append(f'  <circle cx="{x:.2f}" cy="{y:.2f}" r="{hole:.2f}" fill="{TILE_B}"/>')
    if text:
        s.append(f'  <text x="78" y="44" font-family="Helvetica Neue, Inter, Arial, sans-serif" font-size="34" font-weight="500" letter-spacing="0.5" fill="#e9ecf1">Copper<tspan fill="{CU[1]}">craft</tspan></text>')
    s.append('</svg>')
    return "\n".join(s) + "\n"

def hexrgb(h): return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))

def png(name, size, tile=True, mono=False):
    """Rasterise the mark at `size` px (8x supersampled). Sizes up to 32 use the simplified drawing."""
    small = size <= 32
    pair, w, vias = geometry(name, small)
    S = 8 * size; k = S / 64
    def P(p): return (p[0] * k, p[1] * k)
    ink = Image.new("L", (S, S), 0); d = ImageDraw.Draw(ink)
    for p in pair:
        q = [P(x) for x in p]; d.line(q, fill=255, width=int(round(w * k)), joint="curve")
        for x, y in (q[0], q[-1]): rr = w * k / 2; d.ellipse((x - rr, y - rr, x + rr, y + rr), fill=255)
    holes = Image.new("L", (S, S), 0); dh = ImageDraw.Draw(holes)
    # At 16 px a drill hole is sub-pixel noise, so vias become solid dots.
    r = w * 1.2; hole = w * 0.45 if size > 16 else 0
    for v in vias:
        x, y = P(v); d.ellipse((x - r * k, y - r * k, x + r * k, y + r * k), fill=255)
        if hole: dh.ellipse((x - hole * k, y - hole * k, x + hole * k, y + hole * k), fill=255)
    out = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    clip = Image.new("L", (S, S), 0); ImageDraw.Draw(clip).rounded_rectangle((2 * k, 2 * k, 62 * k, 62 * k), radius=14 * k, fill=255)
    if tile:
        g = Image.linear_gradient("L").resize((S, S))
        a, b = hexrgb(TILE_A), hexrgb(TILE_B)
        tile_rgb = Image.merge("RGB", [g.point(lambda t, i=i: int(a[i] + (b[i] - a[i]) * t / 255)) for i in range(3)])
        out.paste(tile_rgb, (0, 0), clip)
        ImageDraw.Draw(out).rounded_rectangle((2.5 * k, 2.5 * k, 61.5 * k, 61.5 * k), radius=13.5 * k, outline=(255, 255, 255, 20), width=max(1, int(k)))
        ink = Image.composite(ink, Image.new("L", (S, S), 0), clip)
    if mono:
        col = Image.new("RGBA", (S, S), (0, 0, 0, 255))
        m = Image.composite(Image.new("L", (S, S), 0), ink, holes)
        out.paste(col, (0, 0), m)
    else:
        # Diagonal copper gradient, bottom left to top right.
        import numpy as np
        yy, xx = np.mgrid[0:S, 0:S].astype(np.float32)
        t = np.clip((xx + (S - yy)) / (2 * S) * 1.25 - 0.12, 0, 1)
        stops = [np.array(hexrgb(c_), np.float32) for c_ in CU]
        lo = stops[0] + (stops[1] - stops[0]) * np.clip(t / 0.55, 0, 1)[..., None]
        rgb = np.where((t < 0.55)[..., None], lo, stops[1] + (stops[2] - stops[1]) * np.clip((t - 0.55) / 0.45, 0, 1)[..., None])
        cu = Image.fromarray(rgb.astype(np.uint8))
        out.paste(cu, (0, 0), ink)
        out.paste(hexrgb(TILE_B) + (255,) if tile else (0, 0, 0, 0), (0, 0), holes)
    return out.resize((size, size), Image.LANCZOS)

if __name__ == "__main__":
    name, out = sys.argv[1], sys.argv[2]
    for sz in [int(s) for s in sys.argv[3:]] or [512, 32, 16]:
        png(name, sz).save(f"{out}/{name}-{sz}.png")
    open(f"{out}/{name}.svg", "w").write(svg(name))
