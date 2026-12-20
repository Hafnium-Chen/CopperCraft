# Differential-pair logo variants (developed from trace45), rendered with logo2's gold-on-black finish.
#   python3 logo3.py <out-dir>
import math, os, sys
from logo2 import P, thick, sheet

def offset(pts, d):
    """The polyline moved sideways by d (left of travel), mitred at the bends so the gap stays constant."""
    out = []
    for i, p in enumerate(pts):
        ns = []
        segs = ([(pts[i - 1], p)] if i else []) + ([(p, pts[i + 1])] if i + 1 < len(pts) else [])
        for a, b in segs:
            dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); ns.append((dy / L, -dx / L))
        if len(ns) == 1: nx, ny = ns[0]; k = 1
        else:
            nx, ny = ns[0][0] + ns[1][0], ns[0][1] + ns[1][1]; L = math.hypot(nx, ny); nx, ny = nx / L, ny / L
            k = 1 / (nx * ns[0][0] + ny * ns[0][1])
        out.append((p[0] + nx * d * k, p[1] + ny * d * k))
    return out

def tune(a, b, side, amp, n, at=0.5, span=0.6):
    """Points along a->b with n trapezoid bumps (45-degree flanks) of height amp on one side, centred at `at`."""
    dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); ux, uy = dx / L, dy / L
    nx, ny = uy * side, -ux * side
    S = L * span; cell = S / n; top = max(cell - 2 * amp, 0.5) * 0.5
    s0 = L * at - S / 2
    pts = [a]
    for i in range(n):
        s = s0 + i * cell
        for along, up in ((0, 0), (amp, amp), (amp + top, amp), (2 * amp + top, 0)):
            pts.append((a[0] + ux * (s + along) + nx * up, a[1] + uy * (s + along) + ny * up))
    pts.append(b)
    return pts

def pad(g, u, c, w, h):
    g.rectangle(P(u, [(c[0] - w / 2, c[1] - h / 2), (c[0] + w / 2, c[1] + h / 2)]), fill=255)

def via(g, hd, u, c, r, hole):
    g.ellipse(P(u, [(c[0] - r, c[1] - r), (c[0] + r, c[1] + r)]), fill=255)
    g.ellipse(P(u, [(c[0] - hole, c[1] - hole), (c[0] + hole, c[1] + hole)]), fill=0)
    hd.ellipse(P(u, [(c[0] - hole, c[1] - hole), (c[0] + hole, c[1] + hole)]), fill=255)

def dims(small):
    """Trace width and centre spacing: fatter and wider apart when it has to survive 16 px."""
    return (15, 27) if small else (6.5, 14)

def pair(g, h, t, u, small, tuned=False):
    w, s = dims(small)
    c = [(16, 80), (40, 80), (76, 44), (76, 16)] if not small else [(10, 76), (36, 76), (70, 42), (70, 10)]
    A, B = offset(c, s / 2), offset(c, -s / 2)
    if tuned and not small:  # the inner (shorter) leg gets the serpentine, bumps away from its partner
        A = A[:2] + tune(A[1], A[2], 1, 5.5, 2, 0.5, 0.9)[1:-1] + A[2:]
    if tuned and small:
        A = A[:2] + tune(A[1], A[2], -1, 11, 1, 0.5, 0.55)[1:-1] + A[2:]
    for leg in (A, B): thick(g, u, leg, w)
    if small: return
    for leg in (A, B): pad(g, u, (leg[0][0] - 3, leg[0][1]), 14, 10.5)
    for leg in (A, B): via(g, h, u, leg[-1], 6.6, 2.8)

def tuned(g, h, t, u, small): pair(g, h, t, u, small, tuned=True)

def csweep(g, h, t, u, small, serp=False, ws=None, bumps=(5.0, 2)):
    w, s = ws or dims(small)
    c = [(86, 20), (40, 20), (20, 40), (20, 60), (40, 80), (86, 80)] if not small else [(92, 16), (40, 16), (16, 40), (16, 60), (40, 84), (92, 84)]
    A, B = offset(c, s / 2), offset(c, -s / 2)  # A runs inside the C
    if serp and not small:
        A = A[:1] + tune(A[0], A[1], 1, bumps[0], bumps[1], 0.5, 0.9)[1:-1] + A[1:]  # bumps into the C, away from the partner
    for leg in (A, B): thick(g, u, leg, w)
    if small: return
    for leg in (A, B): via(g, h, u, (leg[0][0] + 1, leg[0][1]), 6.4, 2.7)
    for leg in (A, B): pad(g, u, (leg[-1][0] + 1, leg[-1][1]), 11, 10)

def csweep_tuned(g, h, t, u, small): csweep(g, h, t, u, small, serp=True)

def mark(size):
    """The chosen brand mark (pair-c-tuned) drawn for one pixel size: the plain C at 32 px and below,
    heavier traces with a single bump at 48 and 64 px, the full detail above."""
    if 32 < size <= 64: return lambda g, h, t, u, small: csweep(g, h, t, u, False, True, (9.5, 19), (6.5, 1))
    return csweep_tuned

def breakout(g, h, t, u, small):
    """Pads at a wide pitch converge with 45-degree jogs into a tightly coupled pair."""
    w, s = dims(small)
    r2 = math.sqrt(0.5)
    ux, uy = r2, -r2                 # the coupled run heads up and to the right
    nx, ny = r2, r2                  # its normal
    c0, c1 = (30, 70), (78, 22)
    wide = 19 if not small else 22   # half pitch at the pads
    legs = []
    for sg in (-1, 1):
        o = s / 2 * sg
        p0 = (c0[0] + nx * wide * sg - ux * 14, c0[1] + ny * wide * sg - uy * 14)
        # 45-degree jog towards the partner: travel along (u - sg*n)/|...| until the offset is s/2
        jx, jy = ux - sg * nx, uy - sg * ny; jl = math.hypot(jx, jy); jx, jy = jx / jl, jy / jl
        L = (wide - s / 2) / r2
        p1 = (c0[0] + nx * wide * sg, c0[1] + ny * wide * sg)
        p2 = (p1[0] + jx * L, p1[1] + jy * L)
        end = (c1[0] + nx * o, c1[1] + ny * o)
        legs.append([p0, p1, p2, end])
    for leg in legs: thick(g, u, leg, w)
    if small: return
    for leg in legs: pad(g, u, leg[0], 12, 12)
    for leg in legs: via(g, h, u, (leg[-1][0] + ux * 3, leg[-1][1] + uy * 3), 6.2, 2.6)

def mask(px, size=None):
    """The mark as an L mask px pixels square (drawn for `size` px, default the full detail), vias drilled out."""
    from PIL import Image, ImageDraw
    g, h = Image.new("L", (px, px), 0), Image.new("L", (px, px), 0)
    mark(size or 1024)(ImageDraw.Draw(g), ImageDraw.Draw(h), ImageDraw.Draw(Image.new("L", (1, 1))), px / 100, (size or 1024) <= 32)
    return g

VARIANTS = [("pair", pair, "Coupled pair, SMD pads to vias, constant gap"),
            ("pair-tuned", tuned, "The same with a length-tuning serpentine on the inner leg"),
            ("pair-c", csweep, "The pair sweeps a C with 45-degree corners: vias to pads"),
            ("pair-c-tuned", csweep_tuned, "The C with a small serpentine on the top run"),
            ("breakout", breakout, "Wide-pitch pads converging into tight coupling")]

if __name__ == "__main__":
    out = sys.argv[1]; os.makedirs(out, exist_ok=True)
    print(sheet(out, VARIANTS, "CopperCraft: differential pair marks"))
