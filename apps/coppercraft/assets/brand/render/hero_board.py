# Generates the splash hero board: a dense, fully populated 6 layer board of our own design
# (BGA with escape fanout, two BGA memories on a length-tuned bus, tuned diff pairs to an FFC,
# QFN and QFP parts, fields of 0402 passives, power stage, connectors and stitching via fences).
# It is drawn as a KiCad board so kicad-cli can raytrace it with the stock 3D models.
#
#   python3 hero_board.py out.kicad_pcb      then   kicad-python fill.py out.kicad_pcb   (pours)
import math, os, re, sys, uuid, random

KICAD = "/Applications/KiCad/KiCad.app/Contents/SharedSupport"
LIB = KICAD + "/footprints"
HERE = os.path.dirname(os.path.abspath(__file__))
WRL = os.environ.get("HERO_DECALS") != "1"  # Cycles adds markings and the can itself, so leave their VRML out
W, H = 100.0, 62.0
_n = [0]
def uid():
    _n[0] += 1
    return str(uuid.UUID(int=(0xC0FFEE << 96) + _n[0]))

def fmt(v): return f"{v:.4f}".rstrip("0").rstrip(".")

def rot(px, py, a):
    c, s = math.cos(math.radians(a)), math.sin(math.radians(a))
    return px * c + py * s, -px * s + py * c

class Board:
    def __init__(self):
        self.nets = {"": 0}; self.fps = []; self.items = []; self.bbox = []
        self.segs = []; self.holes = []  # obstacles for stitching: (ax, ay, bx, by, half width), (x, y, r)
        self.zones = []; self.extras = []  # extras: laser marks and the RF can, for the Blender scene

    def net(self, name):
        if name not in self.nets: self.nets[name] = len(self.nets)
        return self.nets[name]

    def place(self, lib, name, ref, x, y, a=0, nets=None, show_ref=True, ref_size=0.8, ref_at=None, model=None, value=None, mark=None):
        src = open(f"{LIB}/{lib}.pretty/{name}.kicad_mod").read()
        src = re.sub(r'\n\t\((version|generator|generator_version) [^\n]*', "", src)
        src = re.sub(r'\(at ([-\d.]+) ([-\d.]+)(?: ([-\d.]+))?\)',
                     lambda m: f"(at {m.group(1)} {m.group(2)} {fmt((float(m.group(3) or 0) + a) % 360)})", src)
        nets = nets or {}
        pads = []
        def padnet(m):
            body = m.group(0); num = m.group(1)
            pm = re.search(r'\(at ([-\d.]+) ([-\d.]+)', body); sm = re.search(r'\(size ([-\d.]+) ([-\d.]+)', body)
            px, py = float(pm.group(1)), float(pm.group(2)); dx, dy = rot(px, py, a)
            pads.append((num, x + dx, y + dy, float(sm.group(1)), float(sm.group(2))))
            n = nets.get(num, nets.get("*"))
            if n is None: return body
            return body[:-2] + f'\n\t\t(net {self.net(n)} "{n}")\n\t)'
        src = re.sub(r'\t\(pad "([^"]*)".*?\n\t\)', padnet, src, flags=re.S)
        def refprop(m):
            b = m.group(0).replace('"REF**"', f'"{ref}"').replace("(size 1 1)", f"(size {ref_size} {ref_size})").replace("(thickness 0.15)", f"(thickness {fmt(ref_size * 0.15)})")
            if ref_at is not None: b = re.sub(r'\(at [^)]*\)', f"(at {fmt(ref_at[0])} {fmt(ref_at[1])} {fmt(ref_at[2] if len(ref_at) > 2 else a)})", b, count=1)
            if not show_ref: b = b.replace('(layer "F.SilkS")', '(layer "F.SilkS")\n\t\t(hide yes)', 1)
            return b
        src = re.sub(r'\t\(property "Reference".*?\n\t\)', refprop, src, count=1, flags=re.S)
        if value: src = src.replace(f'(property "Value" "{name}"', f'(property "Value" "{value}"', 1)
        if model: src = re.sub(r'\(model "[^"]*"', f'(model "{model}"', src)
        if mark:
            import vrml
            mw, mh, mz, lines, logo = mark
            mp = os.path.join(HERE, "out", f"mark_{ref}.wrl")
            open(mp, "w").write(vrml.marking(mw, mh, mz, lines, logo))
            vrml.marking_image(mw, mh, lines, logo, 96).save(mp[:-4] + ".png")
            self.extras.append({"kind": "mark", "ref": ref, "x": x, "y": y, "a": a, "w": mw, "h": mh, "z": mz, "png": mp[:-4] + ".png"})
            i = src.rindex("\n)") if WRL else len(src)
            if WRL: src = src[:i] + f'\n\t(model "{mp}"\n\t\t(offset\n\t\t\t(xyz 0 0 0)\n\t\t)\n\t\t(scale\n\t\t\t(xyz 1 1 1)\n\t\t)\n\t\t(rotate\n\t\t\t(xyz 0 0 0)\n\t\t)\n\t)' + src[i:]
        src = src.replace(f'(footprint "{name}"', f'(footprint "{lib}:{name}"', 1)
        src = src.replace('\t(layer "F.Cu")', f'\t(layer "F.Cu")\n\t(uuid "{uid()}")\n\t(at {fmt(x)} {fmt(y)} {fmt(a)})', 1)
        src = re.sub(r'\(fp_text user "\$\{REFERENCE\}"', '(fp_text user "${REFERENCE}"', src)
        self.fps.append(src)
        cy = [(float(p), float(q)) for p, q in re.findall(r'\(start ([-\d.]+) ([-\d.]+)\)[\s\S]{0,140}?\(layer "F.CrtYd"\)', src)]
        cy += [(float(p), float(q)) for p, q in re.findall(r'\(end ([-\d.]+) ([-\d.]+)\)[\s\S]{0,120}?\(layer "F.CrtYd"\)', src)]
        pts = [rot(px, py, a) for px, py in cy] or [(p[1] - x, p[2] - y) for p in pads]
        xs = [x + p[0] for p in pts]; ys = [y + p[1] for p in pts]
        self.bbox.append((min(xs), min(ys), max(xs), max(ys)))
        return {p[0]: p[1:3] for p in pads} | {"_list": pads}

    def seg(self, a, b, w=0.12, layer="F.Cu", net=""):
        if abs(a[0] - b[0]) < 1e-6 and abs(a[1] - b[1]) < 1e-6: return
        self.items.append(f'\t(segment\n\t\t(start {fmt(a[0])} {fmt(a[1])})\n\t\t(end {fmt(b[0])} {fmt(b[1])})\n\t\t(width {fmt(w)})\n\t\t(layer "{layer}")\n\t\t(net {self.net(net)})\n\t\t(uuid "{uid()}")\n\t)')
        if layer == "F.Cu": self.segs.append((a[0], a[1], b[0], b[1], w / 2))

    def path(self, pts, w=0.12, layer="F.Cu", net=""):
        for a, b in zip(pts, pts[1:]): self.seg(a, b, w, layer, net)

    def via(self, p, net="", size=0.45, drill=0.2):
        self.items.append(f'\t(via\n\t\t(at {fmt(p[0])} {fmt(p[1])})\n\t\t(size {fmt(size)})\n\t\t(drill {fmt(drill)})\n\t\t(layers "F.Cu" "B.Cu")\n\t\t(net {self.net(net)})\n\t\t(uuid "{uid()}")\n\t)')
        self.holes.append((p[0], p[1], size / 2))

    def text(self, s, x, y, size=1.0, a=0, layer="F.SilkS", bold=False, justify=None):
        j = f"\n\t\t\t(justify {justify})" if justify else ""
        self.items.append(f'\t(gr_text "{s}"\n\t\t(at {fmt(x)} {fmt(y)} {fmt(a)})\n\t\t(layer "{layer}")\n\t\t(uuid "{uid()}")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size {fmt(size)} {fmt(size)})\n\t\t\t\t(thickness {fmt(size * (0.2 if bold else 0.15))})' + ("\n\t\t\t\t(bold yes)" if bold else "") + f'\n\t\t\t){j}\n\t\t)\n\t)')

    def gline(self, a, b, layer="F.SilkS", w=0.15):
        self.items.append(f'\t(gr_line\n\t\t(start {fmt(a[0])} {fmt(a[1])})\n\t\t(end {fmt(b[0])} {fmt(b[1])})\n\t\t(stroke\n\t\t\t(width {fmt(w)})\n\t\t\t(type solid)\n\t\t)\n\t\t(layer "{layer}")\n\t\t(uuid "{uid()}")\n\t)')

    def garc(self, a, m, b, layer="Edge.Cuts", w=0.1):
        self.items.append(f'\t(gr_arc\n\t\t(start {fmt(a[0])} {fmt(a[1])})\n\t\t(mid {fmt(m[0])} {fmt(m[1])})\n\t\t(end {fmt(b[0])} {fmt(b[1])})\n\t\t(stroke\n\t\t\t(width {fmt(w)})\n\t\t\t(type solid)\n\t\t)\n\t\t(layer "{layer}")\n\t\t(uuid "{uid()}")\n\t)')

    def outline(self, r=3.0):
        k = r * (1 - 1 / math.sqrt(2))
        self.gline((r, 0), (W - r, 0), "Edge.Cuts", 0.1); self.gline((W, r), (W, H - r), "Edge.Cuts", 0.1)
        self.gline((W - r, H), (r, H), "Edge.Cuts", 0.1); self.gline((0, H - r), (0, r), "Edge.Cuts", 0.1)
        self.garc((W - r, 0), (W - k, k), (W, r)); self.garc((W, H - r), (W - k, H - k), (W - r, H))
        self.garc((r, H), (k, H - k), (0, H - r)); self.garc((0, r), (k, k), (r, 0))

    def free(self, p, r, clear=0.2):
        """True when a via of radius r at p clears every F.Cu track, via and footprint."""
        x, y = p
        for x0, y0, x1, y1 in self.bbox:
            if x0 - r - clear < x < x1 + r + clear and y0 - r - clear < y < y1 + r + clear: return False
        for hx, hy, hr in self.holes:
            if (hx - x) ** 2 + (hy - y) ** 2 < (hr + r + clear) ** 2: return False
        for ax, ay, bx, by, hw in self.segs:
            dx, dy = bx - ax, by - ay; L = dx * dx + dy * dy
            t = 0 if L == 0 else max(0, min(1, ((x - ax) * dx + (y - ay) * dy) / L))
            if (ax + t * dx - x) ** 2 + (ay + t * dy - y) ** 2 < (hw + r + clear) ** 2: return False
        return True

    def rect_free(self, x0, y0, x1, y1, clear=0.25):
        """True when the rectangle clears every footprint, via and F.Cu track by `clear`."""
        for a0, b0, a1, b1 in self.bbox:
            if a0 < x1 + clear and a1 > x0 - clear and b0 < y1 + clear and b1 > y0 - clear: return False
        for hx, hy, hr in self.holes:
            if x0 - hr - clear < hx < x1 + hr + clear and y0 - hr - clear < hy < y1 + hr + clear: return False
        for ax, ay, bx, by, hw in self.segs:
            if max(ax, bx) < x0 - hw - clear or min(ax, bx) > x1 + hw + clear or max(ay, by) < y0 - hw - clear or min(ay, by) > y1 + hw + clear: continue
            n = max(2, int(math.hypot(bx - ax, by - ay) / 0.15) + 1)
            for i in range(n):
                t = i / (n - 1); x, y = ax + (bx - ax) * t, ay + (by - ay) * t
                if x0 - hw - clear < x < x1 + hw + clear and y0 - hw - clear < y < y1 + hw + clear: return False
        return True

    def save(self, path, mask="#14181DE0"):
        MASK = mask
        cu = ["F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"]
        ids = {"F.Cu": 0, "B.Cu": 2, "In1.Cu": 4, "In2.Cu": 6, "In3.Cu": 8, "In4.Cu": 10}
        layers = "".join(f'\t\t({ids[l]} "{l}" signal)\n' for l in cu)
        layers += "".join(f'\t\t({i} "{n}" user)\n' for i, n in [(1, "F.Mask"), (3, "B.Mask"), (5, "F.SilkS"), (7, "B.SilkS"), (9, "F.Adhes"), (11, "B.Adhes"), (13, "F.Paste"), (15, "B.Paste"), (17, "Dwgs.User"), (19, "Cmts.User"), (25, "Edge.Cuts"), (27, "Margin"), (29, "B.CrtYd"), (31, "F.CrtYd"), (33, "B.Fab"), (35, "F.Fab")])
        st = ['\t\t\t(layer "F.SilkS"\n\t\t\t\t(type "Top Silk Screen")\n\t\t\t\t(color "White")\n\t\t\t)',
              '\t\t\t(layer "F.Paste"\n\t\t\t\t(type "Top Solder Paste")\n\t\t\t)',
              f'\t\t\t(layer "F.Mask"\n\t\t\t\t(type "Top Solder Mask")\n\t\t\t\t(color "{MASK}")\n\t\t\t\t(thickness 0.01)\n\t\t\t)']
        for i, l in enumerate(cu):
            st.append(f'\t\t\t(layer "{l}"\n\t\t\t\t(type "copper")\n\t\t\t\t(thickness 0.035)\n\t\t\t)')
            if i < len(cu) - 1:
                st.append(f'\t\t\t(layer "dielectric {i + 1}"\n\t\t\t\t(type "{"core" if i % 2 else "prepreg"}")\n\t\t\t\t(thickness 0.28)\n\t\t\t\t(material "FR4")\n\t\t\t\t(epsilon_r 4.5)\n\t\t\t\t(loss_tangent 0.02)\n\t\t\t)')
        st += ['\t\t\t(layer "B.Mask"\n\t\t\t\t(type "Bottom Solder Mask")\n\t\t\t\t(color "Black")\n\t\t\t\t(thickness 0.01)\n\t\t\t)',
               '\t\t\t(layer "B.Paste"\n\t\t\t\t(type "Bottom Solder Paste")\n\t\t\t)',
               '\t\t\t(layer "B.SilkS"\n\t\t\t\t(type "Bottom Silk Screen")\n\t\t\t\t(color "White")\n\t\t\t)']
        nets = "".join(f'\t(net {i} "{n}")\n' for n, i in self.nets.items())
        out = (f'(kicad_pcb\n\t(version 20241229)\n\t(generator "coppercraft-hero")\n\t(generator_version "1")\n\t(general\n\t\t(thickness 1.6)\n\t\t(legacy_teardrops no)\n\t)\n\t(paper "A3")\n\t(layers\n{layers}\t)\n'
               f'\t(setup\n\t\t(stackup\n' + "\n".join(st) + '\n\t\t\t(copper_finish "ENIG")\n\t\t\t(dielectric_constraints no)\n\t\t)\n\t\t(pad_to_mask_clearance 0)\n\t)\n'
               + nets + "\n".join(self.fps) + "\n" + "\n".join(self.items) + "\n)\n")
        open(path, "w").write(out)
        import json
        json.dump(self.zones, open(path + ".zones.json", "w"))
        json.dump(self.extras, open(path + ".extras.json", "w"))

# ---------------------------------------------------------------- geometry helpers
def chamfer(pts, c):
    """Cut every corner of a polyline with a 45 degree chamfer of length c along each leg."""
    out = [pts[0]]
    for a, b, d in zip(pts, pts[1:], pts[2:]):
        u = (b[0] - a[0], b[1] - a[1]); v = (d[0] - b[0], d[1] - b[1])
        lu, lv = math.hypot(*u), math.hypot(*v)
        if abs(u[0] * v[1] - u[1] * v[0]) < 1e-9: out.append(b); continue
        cc = min(c, lu / 2.01, lv / 2.01)
        out.append((b[0] - u[0] / lu * cc, b[1] - u[1] / lu * cc)); out.append((b[0] + v[0] / lv * cc, b[1] + v[1] / lv * cc))
    out.append(pts[-1])
    ded = [out[0]]
    for p in out[1:]:
        if math.hypot(p[0] - ded[-1][0], p[1] - ded[-1][1]) > 1e-6: ded.append(p)
    return ded

def offset(pts, d):
    """Mitred offset of a polyline by d to its left."""
    n = []
    for a, b in zip(pts, pts[1:]):
        dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); n.append((-dy / L, dx / L))
    out = [(pts[0][0] + n[0][0] * d, pts[0][1] + n[0][1] * d)]
    for i in range(1, len(pts) - 1):
        m = (n[i - 1][0] + n[i][0], n[i - 1][1] + n[i][1]); k = m[0] * n[i][0] + m[1] * n[i][1]
        out.append((pts[i][0] + m[0] / k * d, pts[i][1] + m[1] / k * d))
    out.append((pts[-1][0] + n[-1][0] * d, pts[-1][1] + n[-1][1] * d))
    return out

def length(pts): return sum(math.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(pts, pts[1:]))

def meander(a, b, n, amp, side=1):
    """Accordion of n periods on the straight run a->b (square wave of amplitude amp, centred on the run)."""
    dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy); t = (dx / L, dy / L); nn = (-t[1] * side, t[0] * side)
    if n <= 0: return [a, b]
    P = L / (n + 1); pts = [a]
    def at(s, o): return (a[0] + t[0] * s + nn[0] * o, a[1] + t[1] * s + nn[1] * o)
    s = P / 2
    for i in range(n):
        o = amp if i % 2 == 0 else -amp
        pts += [at(s, 0), at(s, o), at(s + P, o), at(s + P, 0)] if False else [at(s, o), at(s + P, o)]
        s += P
    pts += [at(s, 0)] if n % 2 == 0 else [at(s, 0)]
    pts.append(b)
    return pts

def tune(a, b, extra, pitch, amp):
    """Trapezoid accordion on a->b that adds about `extra` mm of length."""
    dx, dy = b[0] - a[0], b[1] - a[1]; L = math.hypot(dx, dy)
    if extra < 0.05 or L < 2 * pitch: return [a, b]
    n = max(1, min(int((L - pitch) / pitch), round(extra / (2 * amp))))
    amp = min(amp, extra / (2 * n) + 1e-6) if n else amp
    t = (dx / L, dy / L); nn = (-t[1], t[0])
    def at(s, o): return (a[0] + t[0] * s + nn[0] * o, a[1] + t[1] * s + nn[1] * o)
    s0 = (L - n * pitch) / 2; pts = [a]
    for i in range(n):
        s = s0 + i * pitch; o = amp if i % 2 == 0 else -amp
        pts += [at(s, 0), at(s, o), at(s + pitch * 0.5, o), at(s + pitch * 0.5, 0)]
    pts.append(b)
    return pts

# ---------------------------------------------------------------- the design
def build():
    random.seed(11)
    B = Board(); B.outline(3.0)
    gnd = "GND"
    cx, cy = 46.0, 33.0  # U1, BGA-256 at 1.0 mm pitch
    from logo3 import mask
    mark = mask(1024)  # the CopperCraft mark, lasered above the part number
    u1 = B.place("Package_BGA", "BGA-256_17.0x17.0mm_Layout16x16_P1.0mm_Ball0.5mm_Pad0.4mm_NSMD", "U1", cx, cy, 0,
                 ref_size=1.2, ref_at=(-7.0, -9.6, 0),
                 mark=(17, 17, 1.503, [("CopperCraft", 1.6, True), ("CX7-H256  1.2GHz", 0.8, False), ("2651  A3  E4Q1B", 0.8, False)], mark))
    # BGA fanout: rings 0 and 1 escape on F.Cu, the rest dogbone to vias.
    esc = {0: [], 1: [], 2: [], 3: []}  # per side (0 right, 1 top, 2 left, 3 bottom): list of (along, end point)
    def side_xf(k, u, v):
        # side 0 is the right side; rotate the template by k*90 (CCW on screen)
        for _ in range(k): u, v = v, -u
        return cx + u, cy + v
    for k in range(4):
        for vv in [i - 7.5 for i in range(15)]:  # ring 0
            p = side_xf(k, 7.5, vv); e = side_xf(k, 8.9, vv)
            n = f"U1_{k}_{vv}"; B.seg(p, e, 0.1, net=n); esc[k].append((vv, e, n))
        for vv in [i - 6.5 for i in range(13)]:  # ring 1, between ring 0 balls
            p = side_xf(k, 6.5, vv); q = side_xf(k, 7.0, vv + 0.5); e = side_xf(k, 8.9, vv + 0.5)
            n = f"U1_{k}_{vv}b"; B.path([p, q, e], 0.1, net=n); esc[k].append((vv + 0.5, e, n))
        esc[k].sort(key=lambda t: t[0])
    for i in range(16):
        for j in range(16):
            u, v = i - 7.5, j - 7.5
            if max(abs(u), abs(v)) > 5.6: continue
            sx, sy = (1 if u > 0 else -1), (1 if v > 0 else -1)
            p = (cx + u, cy + v); q = (cx + u + 0.5 * sx, cy + v + 0.5 * sy)
            n = gnd if (i + j) % 3 == 0 else f"PWR{(i * j) % 4}"
            B.seg(p, q, 0.12, net=n); B.via(q, n, 0.4, 0.2)

    # Memories: two BGA-96 on a length-tuned bus from the right side of U1.
    for ref, my, sgn in (("U2", 21.0, -1), ("U3", 45.0, 1)):
        mx = 68.5
        B.place("Package_BGA", "BGA-96_9.0x13.0mm_Layout2x3x16_P0.8mm", ref, mx, my, 0, ref_size=1.0, ref_at=(0, -7.6 if sgn < 0 else 7.6, 0),
                mark=(9, 13, 1.203, [("CCD4", 0.8, True), ("16G-3200", 0.6, False), ("D9XQK", 0.6, False), ("2648 " + ref, 0.6, False)], None))
        for ci, colx in enumerate([-3.2, -2.4, -1.6, 1.6, 2.4, 3.2]):
            for r in range(16):
                if ci == 0: continue
                p = (mx + colx, my - 6 + r * 0.8); q = (p[0] + 0.4, p[1] + 0.4)
                n = gnd if (r + ci) % 4 == 0 else f"{ref}_{ci}_{r}"
                B.seg(p, q, 0.1, net=n); B.via(q, n, 0.4, 0.2)
        lines = [t for t in esc[0] if (t[0] < 0) == (sgn < 0)]
        if sgn < 0: lines = lines[::-1]  # nearest the memory first
        rows = [my - 6 + r * 0.8 for r in range(16)]
        rows = rows[::-1][:len(lines)] if sgn < 0 else rows[:len(lines)]
        # keep the same order (outermost line to outermost row) so the river does not cross
        lines = sorted(lines, key=lambda t: t[0]); rows = sorted(rows)
        if sgn < 0: rows = rows[-len(lines):]
        else: rows = rows[:len(lines)]
        tx = mx - 3.2
        paths = []
        order = range(len(lines)) if sgn < 0 else range(len(lines) - 1, -1, -1)  # trace with the largest jog first
        a = 55.2; c_prev = None
        tmp = {}
        for idx in order:
            vv, e, n = lines[idx]; s, t = e[1], rows[idx]; dy = abs(s - t)
            c = a + dy
            if c_prev is not None and c < c_prev + 0.62: a += c_prev + 0.62 - c; c = a + dy
            c_prev = c
            tmp[idx] = [e, (a, s), (a + dy, t), (tx, t)]
            a += 0.08
        Lmax = max(length(p) for p in tmp.values())
        for idx, p in tmp.items():
            extra = Lmax - length(p)
            q = p[:3] + tune(p[2], p[3], extra, 0.9, 0.3)[1:]
            B.path(q, 0.1, net=lines[idx][2])
        # memory decoupling column on the far side
        for r in range(12):
            y = my - 5.5 + r * 1.0
            pads = B.place("Capacitor_SMD", "C_0402_1005Metric", f"C{300 + r + (0 if sgn < 0 else 20)}", mx + 6.6, y, 0, nets={"1": f"VDDQ", "2": gnd}, show_ref=False)
            B.seg(pads["1"], (pads["1"][0] - 0.0, pads["1"][1]), 0.2)
            v1 = (mx + 6.6 + 1.25, y); B.seg(pads["2"], v1, 0.25, net=gnd); B.via(v1, gnd)

    # Tuned differential pairs from the top of U1 up to an FFC at the top edge.
    ffc = B.place("Connector_FFC-FPC", "Hirose_FH12-24S-0.5SH_1x24-1MP_P0.50mm_Horizontal", "J4", cx, 5.6, 180, ref_size=1.0, ref_at=(9.2, 0, 0),
                  nets={str(24 - i): gnd for i in (1, 4, 7, 10, 13, 16, 19, 22)})
    top = esc[1]  # along runs -7.5..7; on screen these sit at x = cx - along (side 1 maps v -> -x)
    tops = sorted(top, key=lambda t: t[1][0])
    pair_ids = [(2, 3), (7, 8), (12, 13), (17, 18), (22, 23)]
    used = set()
    pins_x = sorted((ffc[str(i)] for i in range(1, 25)), key=lambda p: p[0])  # rotated 180: pin 1 is on the right
    pairs = []
    for k, (i, j) in enumerate(pair_ids):
        a_, b_ = tops[i], tops[j]; used |= {i, j}
        pairs.append((a_, b_, (pins_x[5 + 3 * k], pins_x[6 + 3 * k])))
    half = 0.27; pw = 0.16
    cl = []
    for k, (a_, b_, pins) in enumerate(pairs):
        sx = (a_[1][0] + b_[1][0]) / 2; sy = a_[1][1]
        fx = (pins[0][0] + pins[1][0]) / 2; fy = pins[0][1] + 1.2
        y1 = 12.5 + abs(k - 2) * 0.9
        line = [(sx, sy), (sx, sy - 0.8), (sx, y1 + abs(fx - sx)), (fx, y1), (fx, fy)]
        cl.append(line)
    Lmax = max(length(l) for l in cl)
    for k, (line, (a_, b_, pins)) in enumerate(zip(cl, pairs)):
        extra = Lmax - length(line)
        run = tune(line[1], line[2], extra + 1.6, 1.6, 0.75)
        c = chamfer([line[0]] + run[1:] + line[3:], 0.32)
        L, R = offset(c, half), offset(c, -half)
        # L is the left of travel (travel is up, so left is -x)
        for side, (esc_, pin) in ((L, (a_, pins[0])), (R, (b_, pins[1]))):
            B.path([esc_[1]] + side[1:] + [pin], pw, net=esc_[2])
        for s in (-1, 1):  # GND guard vias either side of each pair along the straight run
            for yy in [y for y in [8.6, 9.6, 10.6]]:
                pass
    # the rest of the top escapes dive to inner layers in a staggered via row
    rest = [t for i, t in enumerate(tops) if i not in used]
    for m, (vv, e, n) in enumerate(rest):
        d = 1.0 + (m % 2) * 0.75
        q = (e[0], e[1] - d); B.seg(e, q, 0.1, net=n); B.via(q, n, 0.4, 0.2)

    # Left escapes: fan up and down at 45 degrees and drop into via fields.
    left = sorted(esc[2], key=lambda t: t[1][1])
    for m, (vv, e, n) in enumerate(left):
        up = e[1] < cy
        k = m if up else len(left) - 1 - m
        x1 = e[0] - 0.6 - 0.15 * k
        dyy = (2.2 + 0.0 * k) * (-1 if up else 1)
        q = (x1 - abs(dyy), e[1] + dyy)
        end = (q[0] - 1.2 - (k % 3) * 0.9, q[1])
        B.path([e, (x1, e[1]), q, end], 0.1, net=n); B.via(end, n, 0.4, 0.2)
    # Bottom escapes: a bus down to a via fence row, then the passive field.
    bot = sorted(esc[3], key=lambda t: t[1][0])
    for m, (vv, e, n) in enumerate(bot):
        d = 1.2 + (m % 3) * 0.8
        q = (e[0], e[1] + d); B.seg(e, q, 0.1, net=n); B.via(q, n, 0.4, 0.2)

    # Clock: crystal by the top-left corner of U1 with its load capacitors.
    y1 = B.place("Crystal", "Crystal_SMD_3225-4Pin_3.2x2.5mm", "Y1", 32.0, 22.0, 0, nets={"2": gnd, "4": gnd}, ref_size=0.8)
    for i, (dx, dy) in enumerate([(-3.0, -0.8), (-3.0, 0.8)]):
        B.place("Capacitor_SMD", "C_0402_1005Metric", f"C{10 + i}", 32 + dx, 22 + dy, 0, nets={"2": gnd}, show_ref=False)

    # Ethernet PHY style QFN with its passives, and a QFP microcontroller.
    q1 = B.place("Package_DFN_QFN", "QFN-32-1EP_5x5mm_P0.5mm_EP3.45x3.45mm", "U5", 22.0, 24.0, 0, nets={"33": gnd, "": gnd}, ref_size=0.9,
                 mark=(5, 5, 0.782, [("CC-PHY", 0.55, True), ("1G 2650", 0.45, False)], None))
    for num, (px, py, sx_, sy_) in [(p[0], p[1:]) for p in q1["_list"]]:
        if num in ("", "33"): continue
        dx, dy = px - 22, py - 24
        if abs(dx) > abs(dy): q = (px + math.copysign(1.4, dx), py)
        else: q = (px, py + math.copysign(1.4, dy))
        if int(num) % 2: B.seg((px, py), q, 0.12, net=f"U5_{num}"); B.via(q, f"U5_{num}", 0.4, 0.2)
        else:
            q2 = (q[0] + math.copysign(0.0, dx), q[1]); B.seg((px, py), q2, 0.12, net=f"U5_{num}")
    for k in range(9):  # thermal pad vias
        B.via((22 - 1.1 + (k % 3) * 1.1, 24 - 1.1 + (k // 3) * 1.1), gnd, 0.45, 0.2)
    lq = B.place("Package_QFP", "LQFP-64_10x10mm_P0.5mm", "U4", 17.0, 44.0, 0, ref_size=1.0,
                 mark=(10, 10, 1.502, [("CC32F7", 0.9, True), ("LQFP64 R2", 0.6, False), ("2647 TW", 0.6, False)], None))
    for num, px, py, *_ in lq["_list"]:
        dx, dy = px - 17, py - 44
        n = int(num)
        if n % 3 == 0: continue
        if abs(dx) > abs(dy): q = (px + math.copysign(1.2 + (n % 2) * 0.8, dx), py)
        else: q = (px, py + math.copysign(1.2 + (n % 2) * 0.8, dy))
        B.seg((px, py), q, 0.15, net=f"U4_{n}"); B.via(q, f"U4_{n}", 0.4, 0.2)

    # USB-C on the left edge, its pair tuned into U1's left via field region.
    usb = B.place("Connector_USB", "USB_C_Receptacle_GCT_USB4105-xx-A_16P_TopMnt_Horizontal", "J1", 3.2, 33.0, 270, ref_size=1.0, ref_at=(0, -5.8, 0),
                  nets={"A1": gnd, "B1": gnd, "A12": gnd, "B12": gnd, "SH": gnd})
    dp, dn = usb.get("A6"), usb.get("A7")
    if dp and dn:
        mid = ((dp[0] + dn[0]) / 2, (dp[1] + dn[1]) / 2)
        line = [(mid[0] + 1.0, mid[1]), (8.0, mid[1]), (10.0, mid[1] - 2.0), (13.0, mid[1] - 2.0)]
        run = tune(line[2], line[3], 1.5, 1.4, 0.6)
        c = chamfer([line[0], line[1]] + run, 0.3)
        for s_, pad, n in ((half, dp, "USB_DP"), (-half, dn, "USB_DN")):
            o = offset(c, s_); B.path([pad] + o, 0.18, net=n); B.via(o[-1], n, 0.4, 0.2)

    # SMA at the top edge with a 50 ohm feed into the RF can, flanked by a via fence.
    sma = B.place("Connector_Coaxial", "SMA_Amphenol_132289_EdgeMount", "J2", 14.0, 0.0, 90, nets={"2": gnd}, ref_size=1.0, ref_at=(4.5, 2.0, 0))
    can = (6.0, 7.5, 22.0, 17.5)  # RF shield fence (our own model)
    feed = [sma["1"], (14.0, can[1])]
    B.path(feed, 0.55, net="RF")
    for yy in [1.6 + 0.8 * i for i in range(8)]:
        for sx_ in (-1.1, 1.1):
            if yy < can[1] - 0.4: B.via((14.0 + sx_, yy), gnd)
    shield_frame(B, can, gnd)

    # Power stage on the right: two inductors, bulk capacitors, a PMIC QFN and LDOs.
    for i, yy in enumerate([8.0, 18.0]):
        B.place("Inductor_SMD", "L_Bourns_SRN6045TA", f"L{i + 1}", 82.5, yy, 0, ref_size=0.9)
        B.place("Capacitor_SMD", "CP_Elec_6.3x7.7", f"C{1 + i}", 92.0, yy, 0, nets={"2": gnd}, ref_size=0.9)
    pm = B.place("Package_DFN_QFN", "QFN-20-1EP_4x4mm_P0.5mm_EP2.5x2.5mm", "U6", 84.0, 29.0, 90, nets={"21": gnd, "": gnd}, ref_size=0.9)
    for num, px, py, *_ in pm["_list"]:
        if not num.isdigit() or num == "21": continue
        dx, dy = px - 84, py - 29
        q = (px + math.copysign(1.3, dx), py) if abs(dx) > abs(dy) else (px, py + math.copysign(1.3, dy))
        B.seg((px, py), q, 0.2, net=f"U6_{num}"); B.via(q, f"U6_{num}", 0.45, 0.2)
    for k in range(4): B.via((84 - 0.6 + (k % 2) * 1.2, 29 - 0.6 + (k // 2) * 1.2), gnd)
    for i, xx in enumerate([80.0, 86.0, 92.0]):
        B.place("Package_TO_SOT_SMD", "SOT-23-5", f"U{7 + i}", xx, 38.5, 0, nets={"2": gnd}, ref_size=0.8)
        for j, (dx, dy, a) in enumerate([(-1.0, 3.0, 90), (0.2, 3.0, 90), (1.4, 3.0, 90)]):
            B.place("Capacitor_SMD", "C_0603_1608Metric", f"C{40 + 3 * i + j}", xx + dx, 38.5 + dy, a, nets={"2": gnd}, show_ref=False)
    for i, yy in enumerate([13.0, 23.0]):
        for j in range(4):
            B.place("Capacitor_SMD", "C_1206_3216Metric", f"C{60 + 4 * i + j}", 87.0 + (j % 2) * 0.0, yy - 1.6 + j * 1.9 if False else yy, 90, nets={"2": gnd}, show_ref=False) if j == 0 else None
    # status LEDs and their resistors
    for i in range(4):
        B.place("LED_SMD", "LED_0603_1608Metric", f"D{i + 1}", 80.0 + i * 2.2, 47.5, 90, show_ref=False)
        B.place("Resistor_SMD", "R_0402_1005Metric", f"R{80 + i}", 80.0 + i * 2.2, 50.0, 90, show_ref=False)
    B.place("Connector_JST", "JST_SH_SM04B-SRSS-TB_1x04-1MP_P1.00mm_Horizontal", "J5", 97.4, 52.0, 90, nets={"MP": gnd}, ref_size=0.8, ref_at=(0, 4.2, 90))
    B.place("Connector_PinHeader_2.54mm", "PinHeader_2x10_P2.54mm_Vertical", "J3", 57.0, 4.6, 90, nets={str(i): gnd for i in (2, 9, 20)}, ref_size=1.0, ref_at=(-2.2, -1.3, 0))
    for (mx, my) in [(3.6, 3.6), (96.4, 3.6), (3.6, 58.4), (96.4, 58.4)]:
        B.place("MountingHole", "MountingHole_3.2mm_M3_Pad_Via", "H?", mx, my, 0, nets={"1": gnd, "*": gnd}, show_ref=False)

    # Fields of 0402 passives with their via stubs.
    def field(x0, y0, cols, rows, px=1.6, py=2.0, kind="C", start=100, rot=0):
        for r in range(rows):
            for c_ in range(cols):
                x, y = x0 + c_ * px, y0 + r * py
                lib, nm = ("Capacitor_SMD", "C_0402_1005Metric") if (kind == "C" or (kind == "M" and (r + c_) % 3)) else ("Resistor_SMD", "R_0402_1005Metric")
                idx = start + r * cols + c_
                n1 = f"N{idx}"
                pads = B.place(lib, nm, f"{'C' if lib[0] == 'C' else 'R'}{idx}", x, y, rot, nets={"2": gnd, "1": n1}, show_ref=False)
                p1, p2 = pads["1"], pads["2"]
                if rot == 0:
                    v1 = (p1[0], p1[1] - 0.8); v2 = (p2[0], p2[1] + 0.8)
                else:
                    v1 = (p1[0] - 0.8, p1[1]); v2 = (p2[0] + 0.8, p2[1])
                B.seg(p1, v1, 0.2, net=n1); B.via(v1, n1); B.seg(p2, v2, 0.25, net=gnd); B.via(v2, gnd)
    field(39.0, 47.8, 11, 4, kind="M", start=100)          # under U1
    field(27.0, 33.5, 3, 6, kind="C", start=200, rot=90, px=2.0, py=1.6)   # left of U1 between fanout fields
    field(58.0, 32.0, 6, 1, kind="R", start=250, px=1.6)    # between the memories: terminations
    field(25.5, 53.0, 3, 3, kind="M", start=270)
    field(73.5, 33.0, 4, 2, kind="C", start=290, px=1.6, py=2.0)
    field(62.0, 54.5, 8, 2, kind="M", start=320)
    field(76.0, 52.6, 2, 3, kind="C", start=360, px=1.6, py=2.0)
    field(36.0, 13.0, 6, 2, kind="M", start=380, px=1.6, py=2.0)
    field(56.0, 10.0, 6, 2, kind="C", start=400, px=1.6, py=2.0)
    field(26.0, 12.0, 3, 3, kind="C", start=460)


    # More silicon: a level shifter, flash, an I2C sensor, small FETs and a reset button.
    for ref, lib, nm, x, y, a in [("U11", "Package_SO", "TSSOP-20_4.4x6.5mm_P0.65mm", 8.5, 22.0, 0),
                                   ("U12", "Package_SO", "SOIC-8_3.9x4.9mm_P1.27mm", 31.0, 45.0, 90),
                                   ("U13", "Package_DFN_QFN", "DFN-8-1EP_3x3mm_P0.5mm_EP1.66x2.38mm", 60.5, 50.5, 0),
                                   ("U14", "Package_TO_SOT_SMD", "SOT-223-3_TabPin2", 89.0, 31.0, 0),
                                   ("SW1", "Button_Switch_SMD", "SW_SPST_TL3342", 7.5, 51.0, 0)]:
        fp = B.place(lib, nm, ref, x, y, a, nets={"9": gnd}, ref_size=0.8)
        for num, px, py, *_ in fp["_list"]:
            if not num.isdigit() or ref == "SW1": continue
            dx, dy = px - x, py - y
            q = (px + math.copysign(1.1, dx), py) if abs(dx) >= abs(dy) else (px, py + math.copysign(1.1, dy))
            if int(num) % 2: B.seg((px, py), q, 0.15, net=f"{ref}_{num}"); B.via(q, f"{ref}_{num}", 0.4, 0.2)
    for i, (x, y) in enumerate([(74.5, 46.0), (76.5, 49.0), (90.5, 47.0), (93.0, 47.0), (25.0, 18.0), (60.0, 36.0)]):
        B.place("Package_TO_SOT_SMD", "SOT-23-3", f"Q{i + 1}", x, y, 90 * (i % 2), ref_size=0.6)

    B.bbox += [(57.5, 56.8, 78.5, 61.2), (78.5, 59.4, 93.0, 61.0)]  # board name and revision text
    # Fill the open copper with passives: 0402 mostly, some 0603 and 0805, each with its via stubs.
    rng = random.Random(5)
    kinds = [("Capacitor_SMD", "C_0402_1005Metric", "C", 1.0, 0.5, 0.48), ("Resistor_SMD", "R_0402_1005Metric", "R", 1.0, 0.5, 0.48),
             ("Capacitor_SMD", "C_0603_1608Metric", "C", 1.6, 0.8, 0.78), ("Inductor_SMD", "L_0603_1608Metric", "FB", 1.6, 0.8, 0.78),
             ("Capacitor_SMD", "C_0805_2012Metric", "C", 2.0, 1.25, 0.95)]
    weights = [52, 30, 10, 4, 4]
    idx = 500
    for gy in [2.4 + 1.2 * i for i in range(int((H - 4) / 1.2))]:
        for gx in [2.6 + 1.5 * i for i in range(int((W - 4) / 1.5))]:
            if rng.random() < 0.04: continue
            lib, nm, pre, L, Wd, pdx = rng.choices(kinds, weights)[0]
            a = rng.choice((0, 0, 90))
            hx, hy = ((L / 2 + 0.25, Wd / 2 + 0.75) if a == 0 else (Wd / 2 + 0.75, L / 2 + 0.25))
            x, y = gx + rng.uniform(-0.15, 0.15), gy
            if not (3 < x < W - 3 and 3 < y < H - 3): continue
            if not B.rect_free(x - hx, y - hy, x + hx, y + hy, 0.1): continue
            n1 = f"N{idx}"
            pads = B.place(lib, nm, f"{pre}{idx}", x, y, a, nets={"2": gnd, "1": n1}, show_ref=False); idx += 1
            p1, p2 = pads["1"], pads["2"]
            v1, v2 = ((p1[0], p1[1] - 0.75), (p2[0], p2[1] + 0.75)) if a == 0 else ((p1[0] - 0.75, p1[1]), (p2[0] + 0.75, p2[1]))
            if rng.random() < 0.8: B.seg(p1, v1, 0.2, net=n1); B.via(v1, n1)
            B.seg(p2, v2, 0.25, net=gnd); B.via(v2, gnd)

    # Board silkscreen: our name, revision and a little panel art.
    B.text("CopperCraft", 58.5, 60.0, 1.4, bold=True, justify="left")
    B.text("HERO-1  REV B  6L  ENIG", 58.5, 58.0, 0.8, justify="left")
    B.text("DESIGNED IN COPPERCRAFT", 79.0, 60.2, 0.6, justify="left")
    for (x, y, t) in [(54.5, 24.0, "DDR_A"), (54.5, 42.4, "DDR_B"), (40.5, 7.6, "MIPI CSI-2")]:
        B.text(t, x, y, 0.6, justify="left")

    # Stitching vias: a fence along the edge and a grid in the open pour.
    inset = 1.3; pitch = 1.3
    per = []
    x = 4.0
    while x < W - 4: per += [(x, inset), (x, H - inset)]; x += pitch
    y = 4.0
    while y < H - 4: per += [(inset, y), (W - inset, y)]; y += pitch
    for p in per:
        if B.free(p, 0.225, 0.25): B.via(p, gnd)
    for gy in [2.2 + 1.6 * i for i in range(int(H / 1.6))]:
        for gx in [2.2 + 1.6 * i + (0.8 if int(gy / 1.6) % 2 else 0) for i in range(int(W / 1.6))]:
            if B.free((gx, gy), 0.225, 0.45): B.via((gx, gy), gnd)

    B.zones = [{"layer": l, "net": gnd} for l in ("F.Cu", "In1.Cu", "In4.Cu", "B.Cu")] + [{"layer": "In2.Cu", "net": "PWR0"}, {"layer": "In3.Cu", "net": "PWR1"}]
    return B

def shield_frame(B, can, gnd):
    """RF can over the radio: a fence of pads (the lid is our own 3D model)."""
    x0, y0, x1, y1 = can
    model = os.path.join(HERE, "out", "rf_can.wrl")
    fp = (f'\t(footprint "coppercraft:RF_Can_16x10"\n\t\t(layer "F.Cu")\n\t\t(uuid "{uid()}")\n\t\t(at {fmt((x0 + x1) / 2)} {fmt((y0 + y1) / 2)} 0)\n'
          f'\t\t(property "Reference" "SH1"\n\t\t\t(at {fmt((x1 - x0) / 2 + 1.6)} {fmt(-(y1 - y0) / 2 + 0.5)} 90)\n\t\t\t(layer "F.SilkS")\n\t\t\t(uuid "{uid()}")\n\t\t\t(effects\n\t\t\t\t(font\n\t\t\t\t\t(size 0.8 0.8)\n\t\t\t\t\t(thickness 0.12)\n\t\t\t\t)\n\t\t\t)\n\t\t)\n\t\t(attr smd)\n')
    w, h = x1 - x0, y1 - y0
    k = 0
    for (ax, ay, bx, by) in [(-w / 2, -h / 2, w / 2, -h / 2), (w / 2, -h / 2, w / 2, h / 2), (w / 2, h / 2, -w / 2, h / 2), (-w / 2, h / 2, -w / 2, -h / 2)]:
        L = math.hypot(bx - ax, by - ay); n = int(L / 2.0)
        for i in range(n):
            t = (i + 0.5) / n; px, py = ax + (bx - ax) * t, ay + (by - ay) * t
            horiz = abs(by - ay) < 1e-6
            sx, sy = (1.4, 0.7) if horiz else (0.7, 1.4)
            k += 1
            fp += f'\t\t(pad "1" smd rect\n\t\t\t(at {fmt(px)} {fmt(py)})\n\t\t\t(size {sx} {sy})\n\t\t\t(layers "F.Cu" "F.Mask" "F.Paste")\n\t\t\t(net {B.net(gnd)} "{gnd}")\n\t\t\t(uuid "{uid()}")\n\t\t)\n'
    if WRL: fp += f'\t\t(model "{model}"\n\t\t\t(offset\n\t\t\t\t(xyz 0 0 0)\n\t\t\t)\n\t\t\t(scale\n\t\t\t\t(xyz 1 1 1)\n\t\t\t)\n\t\t\t(rotate\n\t\t\t\t(xyz 0 0 0)\n\t\t\t)\n\t\t)\n\t)'
    else: fp += "\t)"
    B.fps.append(fp)
    B.extras.append({"kind": "can", "x": (x0 + x1) / 2, "y": (y0 + y1) / 2, "w": w, "h": h, "t": 2.0})
    B.bbox.append((x0 - 0.8, y0 - 0.8, x1 + 0.8, y1 + 0.8))
    # parts under the can (visible only through the lid's vent holes)
    B.place("Package_DFN_QFN", "QFN-20-1EP_4x4mm_P0.5mm_EP2.5x2.5mm", "U10", (x0 + x1) / 2, (y0 + y1) / 2, 0, show_ref=False)

if __name__ == "__main__":
    b = build(); b.save(sys.argv[1], *sys.argv[2:3])
    print(len(b.fps), "footprints,", sum(1 for i in b.items if i.startswith("\t(via")), "vias,", sum(1 for i in b.items if i.startswith("\t(segment")), "segments")
