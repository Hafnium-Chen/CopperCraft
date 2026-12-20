# Read the copper, silk and holes of a KiCad board into masks in board space (mm, y up).
import math, re
import numpy as np
from PIL import Image, ImageDraw

def sexp(text):
    toks = re.findall(r'\(|\)|"(?:[^"\\]|\\.)*"|[^\s()]+', text)
    stack = [[]]
    for t in toks:
        if t == "(": stack.append([])
        elif t == ")": e = stack.pop(); stack[-1].append(e)
        else: stack[-1].append(t[1:-1] if t[:1] == '"' else t)
    return stack[0][0]

def kids(e, name): return [c for c in e if isinstance(c, list) and c and c[0] == name]
def kid(e, name):
    k = kids(e, name); return k[0] if k else None
def nums(e): return [float(x) for x in e[1:] if not isinstance(x, list)]

class Board:
    """Segments, vias, pads and silk strokes with absolute coordinates (mm, y up)."""
    def __init__(self, path):
        root = sexp(open(path).read())
        self.segs, self.vias, self.pads, self.silk = [], [], [], []
        xs, ys = [], []
        for g in kids(root, "gr_line") + kids(root, "gr_arc"):
            if kid(g, "layer")[1] == "Edge.Cuts":
                for k in ("start", "end"):
                    x, y = nums(kid(g, k)); xs.append(x); ys.append(-y)
        self.x0, self.x1, self.y0, self.y1 = min(xs), max(xs), min(ys), max(ys)
        self.radius = 2.0
        for s in kids(root, "segment"):
            a, b = nums(kid(s, "start")), nums(kid(s, "end"))
            self.segs.append(((a[0], -a[1]), (b[0], -b[1]), nums(kid(s, "width"))[0], kid(s, "layer")[1]))
        for v in kids(root, "via"):
            a = nums(kid(v, "at"))
            self.vias.append(((a[0], -a[1]), nums(kid(v, "size"))[0], nums(kid(v, "drill"))[0]))
        for fp in kids(root, "footprint"):
            at = nums(kid(fp, "at")); fx, fy = at[0], at[1]; th = math.radians(at[2] if len(at) > 2 else 0)
            def tr(px, py):
                return (fx + px * math.cos(th) + py * math.sin(th), -(fy - px * math.sin(th) + py * math.cos(th)))
            for p in kids(fp, "pad"):
                pa = nums(kid(p, "at")); w, h = nums(kid(p, "size"))
                layers = kid(p, "layers")[1:]
                rr = kid(p, "roundrect_rratio")
                drill = kid(p, "drill")
                self.pads.append(dict(at=tr(pa[0], pa[1]), size=(w, h), angle=pa[2] if len(pa) > 2 else 0, shape=p[3],
                                      rr=float(rr[1]) if rr else 0.0, tht=p[2] == "thru_hole",
                                      drill=float(drill[1]) if drill and len(drill) > 1 else 0.0,
                                      top=any(l in ("F.Cu", "*.Cu") for l in layers)))
            for kind in ("fp_line", "fp_rect", "fp_circle", "fp_arc", "fp_poly"):
                for g in kids(fp, kind):
                    if kid(g, "layer")[1] != "F.SilkS": continue
                    st = kid(g, "stroke"); wd = nums(kid(st, "width"))[0] if st else 0.12
                    if kind == "fp_line":
                        self.silk.append(([tr(*nums(kid(g, "start"))), tr(*nums(kid(g, "end")))], wd))
                    elif kind == "fp_rect":
                        (ax, ay), (bx, by) = nums(kid(g, "start")), nums(kid(g, "end"))
                        self.silk.append(([tr(ax, ay), tr(bx, ay), tr(bx, by), tr(ax, by), tr(ax, ay)], wd))
                    elif kind == "fp_circle":
                        (cx, cy), (ex, ey) = nums(kid(g, "center")), nums(kid(g, "end"))
                        r = math.hypot(ex - cx, ey - cy)
                        self.silk.append(([tr(cx + r * math.cos(t), cy + r * math.sin(t)) for t in np.linspace(0, 2 * math.pi, 33)], wd))
                    elif kind == "fp_arc":
                        pts = [nums(kid(g, k)) for k in ("start", "mid", "end")]
                        self.silk.append(([tr(*p) for p in arc3(*pts)], wd))
                    else:
                        pts = [tr(*nums(q)) for q in kids(kid(g, "pts"), "xy")]
                        self.silk.append((pts + pts[:1], wd))

def arc3(a, m, b, n=16):
    (ax, ay), (mx, my), (bx, by) = a, m, b
    d = 2 * (ax * (my - by) + mx * (by - ay) + bx * (ay - my))
    if abs(d) < 1e-9: return [a, b]
    ux = ((ax**2 + ay**2) * (my - by) + (mx**2 + my**2) * (by - ay) + (bx**2 + by**2) * (ay - my)) / d
    uy = ((ax**2 + ay**2) * (bx - mx) + (mx**2 + my**2) * (ax - bx) + (bx**2 + by**2) * (mx - ax)) / d
    r = math.hypot(ax - ux, ay - uy)
    t0, tm, t1 = (math.atan2(p[1] - uy, p[0] - ux) for p in (a, m, b))
    def norm(t): return (t - t0) % (2 * math.pi)
    sweep = norm(t1) if norm(tm) < norm(t1) else norm(t1) - 2 * math.pi
    return [(ux + r * math.cos(t0 + sweep * i / n), uy + r * math.sin(t0 + sweep * i / n)) for i in range(n + 1)]

class Raster:
    """Draws board-space shapes into an 'L' mask at `ppm` pixels per mm (row 0 is the board's top edge)."""
    def __init__(self, board, ppm):
        self.b, self.ppm = board, ppm
        self.w = int(round((board.x1 - board.x0) * ppm)); self.h = int(round((board.y1 - board.y0) * ppm))
    def px(self, p): return ((p[0] - self.b.x0) * self.ppm, (self.b.y1 - p[1]) * self.ppm)
    def new(self, fill=0):
        im = Image.new("L", (self.w, self.h), fill); return im, ImageDraw.Draw(im)
    def stroke(self, d, pts, w, fill=255):
        q = [self.px(p) for p in pts]; r = w * self.ppm / 2
        d.line(q, fill=fill, width=max(1, int(round(w * self.ppm))))
        for x, y in q: d.ellipse((x - r, y - r, x + r, y + r), fill=fill)
    def disc(self, d, c, dia, fill=255):
        x, y = self.px(c); r = dia * self.ppm / 2; d.ellipse((x - r, y - r, x + r, y + r), fill=fill)
    def pad(self, d, p, grow=0.0, fill=255):
        w, h = p["size"]; w += 2 * grow; h += 2 * grow
        if p["shape"] == "circle": return self.disc(d, p["at"], w, fill)
        r = min(w, h) / 2 if p["shape"] == "oval" else (min(w, h) * p["rr"] if p["shape"] == "roundrect" else 0.0)
        pts = []
        for cx, cy, a0 in ((w / 2 - r, h / 2 - r, 0), (-w / 2 + r, h / 2 - r, 90), (-w / 2 + r, -h / 2 + r, 180), (w / 2 - r, -h / 2 + r, 270)):
            for k in range(7):
                t = math.radians(a0 + 15 * k); pts.append((cx + r * math.cos(t), cy + r * math.sin(t)))
        th = math.radians(p["angle"]); c, s = math.cos(th), math.sin(th)
        # Pad angles are counter-clockwise; local pads are y-down, the board here is y-up.
        q = [self.px((p["at"][0] + x * c + y * s, p["at"][1] + x * s - y * c)) for x, y in pts]
        d.polygon(q, fill=fill)
    def outline(self, d, inset=0.0, fill=255):
        b = self.b; r = (b.radius - inset) * self.ppm
        a = self.px((b.x0 + inset, b.y1 - inset)); z = self.px((b.x1 - inset, b.y0 + inset))
        d.rounded_rectangle((a[0], a[1], z[0], z[1]), radius=max(r, 0), fill=fill)

def arr(im): return np.asarray(im, dtype=np.float32) / 255.0
