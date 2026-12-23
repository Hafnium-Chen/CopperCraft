#!/usr/bin/env python3
"""Writes the routing scenes in this folder: python3 gen.py

Each scene is a script that builds a board, where the route starts, and a recorded cursor path.
A path entry is a point (the cursor moves there), {"to": [x, y], "steps": n} (n even moves from the
last point), "click", or "via:<layer>". `returns` says the path ends where the cursor was at the
`home` move (counted from 0), so the preview there must be the same both times.
"""
import json
from pathlib import Path

HERE = Path(__file__).parent


class Scene:
    def __init__(self, about, unit, size):
        self.u = unit
        self.about = about
        self.c = []
        self.cmd("project.new", name="Routing scene")
        self.cmd("pcb.board.add", name="Main")
        self.cmd("pcb.outline.rect", a=[0, 0], b=self.p(*size))

    def l(self, v):
        return f"{round(v, 4)}{self.u}"

    def p(self, x, y):
        return [self.l(x), self.l(y)]

    def cmd(self, name, /, **params):
        if name.startswith("pcb.") and name != "pcb.board.add" or name.startswith("rules."):
            params["board"] = 0
        self.c.append({"command": name, "params": params})

    def pad(self, name, net, at, size, hole=None, layer=None, shape="round"):
        extra = {"hole": self.l(hole)} if hole else {"layer": layer or "top"}
        w, h = size if isinstance(size, tuple) else (size, size)
        self.cmd("pcb.place.pad", at=self.p(*at), name=name, net=net, shape=shape, size=[self.l(w), self.l(h)], **extra)

    def line(self, net, pts, width, layer=0):
        self.cmd("pcb.place.line", layer=layer, net=net, points=[self.p(*q) for q in pts], width=self.l(width))

    def via(self, net, at, dia=0.6, hole=0.3):
        self.cmd("pcb.place.via", at=self.p(*at), net=net, diameter=self.l(dia), hole=self.l(hole))

    def arc(self, net, centre, radius, start, end, width):
        self.cmd("pcb.place.arc", layer=0, net=net, centre=self.p(*centre), radius=self.l(radius), start=start, end=end, width=self.l(width))

    def write(self, name, start, path, home=None):
        def entry(e):
            if isinstance(e, tuple):
                return self.p(*e)
            if isinstance(e, dict):
                return {"to": self.p(*e["to"]), "steps": e["steps"]}
            return e

        d = {"about": self.about, "start": self.p(*start), "path": [entry(e) for e in path]}
        if home is not None:
            d["home"] = home
        d["board"] = self.c
        rows = ",\n".join("  " + json.dumps(c) for c in self.c)
        head = json.dumps({k: v for k, v in d.items() if k != "board"}, indent=1)[:-2]
        (HERE / f"{name}.json").write_text(f'{head},\n "board": [\n{rows}\n ]\n}}\n')


def to(x, y, steps):
    return {"to": (x, y), "steps": steps}


# Parallel tracks between through pads, pushed up from below towards a mounting hole, and back.
# These are the scenes Push failed on in beta 3044.
for n in (1, 2, 3, 5):
    s = Scene(f"{n} parallel track(s) between pads, pushed up towards a mounting hole and let go", "mil", (2000, 1200))
    for i in range(n):
        y = 560 + i * 24
        yp = 560 + (i - (n - 1) / 2) * 70 + (n - 1) * 12
        d = abs(yp - y)
        for k, xp in enumerate((180, 1820)):
            s.pad(f"{'AB'[k]}{i + 1}", f"D{i}", (xp, yp), 45, 24)
        s.line(f"D{i}", [(180, yp), (430 - d, yp), (430, y), (1570, y), (1570 + d, yp), (1820, yp)], 8)
    s.pad("MH", "GND", (1000, 900), 90, 50)
    for name, x in (("S1", 400), ("S2", 1600)):
        s.pad(name, "CLK", (x, 300), 50, 28)
    s.write(f"push{n}", (400, 300), [(1000, 480), to(1000, 720, 30), to(1000, 480, 30)], 0)

W, G, P = 0.2, 0.2, 0.4


def bundle(s, nets, y0, x0, x1, pitch=P, first=1):
    for i in range(nets):
        y = y0 + i * pitch
        s.line(f"N{first + i}", [(x0, y), (x1, y)], W)


# Pushed tracks that change layer: their vias must move, and the tracks on the other side follow.
s = Scene("four tracks that each drop to the bottom through a staggered via, pushed from below", "mm", (40, 30))
for i in range(4):
    x, y = 16 + i * 2.0, 14 + i * 0.9
    s.pad(f"A{i}", f"N{i}", (4, y), 0.6)
    s.pad(f"B{i}", f"N{i}", (36, y), 0.6, layer="bottom")
    s.line(f"N{i}", [(4, y), (x, y)], W)
    s.via(f"N{i}", (x, y))
    s.line(f"N{i}", [(x, y), (36, y)], W, 1)
s.pad("S1", "SIG", (4, 6), 1)
s.pad("S2", "SIG", (36, 6), 1)
s.write("vias", (4, 6), [(20, 10), to(20, 18, 32), to(20, 10, 16)], 0)

# A field of loose vias with no tracks.
s = Scene("a field of loose ground vias 1.1 mm apart that the route must part", "mm", (40, 30))
for i in range(12):
    for j in range(5):
        s.via("GND", (12 + i * 1.1, 11 + j * 1.1))
s.pad("S1", "SIG", (5, 13.4), 1)
s.pad("S2", "SIG", (35, 13.4), 1)
s.write("via_field", (5, 13.4), [to(35, 13.4, 40)])

# Arc corners.
s = Scene("three concentric tracks with arc corners, pushed outwards from the inside of the bend", "mm", (40, 40))
for i in range(3):
    r = 3 + i * P
    s.line(f"N{i}", [(6 - i * 1.2, 20 + r), (20, 20 + r)], W)
    s.arc(f"N{i}", (20, 20), r, 0, 90, W)
    s.line(f"N{i}", [(20 + r, 20), (20 + r, 6 - i * 1.2)], W)
    s.pad(f"A{i}", f"N{i}", (6 - i * 1.2, 20 + r), 0.2)
    s.pad(f"B{i}", f"N{i}", (20 + r, 6 - i * 1.2), 0.2)
s.pad("S1", "SIG", (8, 8), 1)
s.write("arcs", (8, 8), [(18, 18), to(23, 23, 30), to(18, 18, 15)], 0)

# Two rows of pads with a channel between them. Eleven tracks at 0.2/0.2 fit in 4.7 mm of copper-free
# space (0.2 + 11 x 0.4) with 0.1 mm to spare, and the ones there are spread out, so all must close up.
for name, n, about in (("channel_fits", 10, "ten tracks spread across a channel with room for eleven and no more: all must close up"), ("channel_full", 11, "a channel already holding all it can: the route must refuse or go round, never squeeze")):
    s = Scene(about, "mm", (60, 30))
    for i in range(20):
        s.pad(f"T{i}", f"T{i}", (15 + i * 1.5, 17.4 + 0.6), (1.2, 1.2), shape="rect")
        s.pad(f"L{i}", f"L{i}", (15 + i * 1.5, 12.7 - 0.6), (1.2, 1.2), shape="rect")
    for i in range(n):
        y = 13.0 + 0.4 * (i if n == 11 else i * 10 / 9)
        s.pad(f"A{i}", f"N{i}", (4 - (i % 2) * 1.5, y), 0.3)
        s.pad(f"B{i}", f"N{i}", (56 + (i % 2) * 1.5, y), 0.3)
        s.line(f"N{i}", [(4 - (i % 2) * 1.5, y), (56 + (i % 2) * 1.5, y)], W)
    s.pad("S1", "SIG", (10, 9), 1)
    s.write(name, (10, 9), [(12, 11), to(12, 13.05, 8), "click", to(47, 13.05, 24)])

# A 10 x 10 ball grid at 1 mm: the 0.6 mm between balls takes two 0.1 mm tracks, if they are not in the middle.
s = Scene("a 10 x 10 ball grid with a track in the middle of most gaps; route a ball out through a gap that must be shared", "mm", (40, 40))
s.cmd("rules.set", name="Clearance", kind="Clearance", scope1="All", scope2="All", values={"GAP": "0.1mm"})
s.cmd("rules.set", name="Width", kind="Width", scope1="All", values={"MINLIMIT": "0.1mm", "PREFEREDWIDTH": "0.1mm", "MAXLIMIT": "1mm"})
for i in range(10):
    for j in range(10):
        s.pad(f"{'ABCDEFGHIJ'[j]}{i + 1}", f"B{i}_{j}", (14 + i * 1.0, 14 + j * 1.0), 0.4)
for k in range(8):
    y = 14.5 + k
    s.pad(f"E{k}", f"B5_{k}", (33, y), 0.4)
    s.line(f"B5_{k}", [(19, 14 + k), (19.5, y), (33, y)], 0.1)
s.write("bga", (18, 17), [to(18.3, 17.3, 3), "click", to(31, 17.4, 30)])

# Classes: a wide high-voltage track wants more room than its neighbours.
s = Scene("a wide high-voltage track with its own clearance among thin tracks, all pushed", "mm", (40, 30))
for i, (net, w, y) in enumerate((("N0", 0.15, 12.0), ("HV", 1.0, 13.8), ("N1", 0.15, 15.6), ("N2", 0.3, 16.1), ("N3", 0.15, 16.6))):
    s.pad(f"A{i}", net, (4, 9 + i * 2.6), 0.8, 0.4)
    s.pad(f"B{i}", net, (36, 9 + i * 2.6), 0.8, 0.4)
    yp = 9 + i * 2.6
    d = abs(yp - y)
    s.line(net, [(4, yp), (8, yp), (8 + d, y), (32 - d, y), (32, yp), (36, yp)], w)
s.pad("S1", "SIG", (6, 5), 1)
s.cmd("pcb.class.set", name="High", nets=["HV"])
s.cmd("rules.set", name="HV gap", kind="Clearance", scope1="InNetClass('High')", scope2="All", values={"GAP": "1mm"})
s.write("classes", (6, 5), [(20, 10), to(20, 16, 30), to(20, 10, 15)], 0)

# The board edge stops a push.
s = Scene("three tracks near the board edge: pushed until they are against it, then no further", "mm", (40, 20))
bundle(s, 3, 17.6, 6, 34)
for i in range(3):
    s.pad(f"A{i}", f"N{i + 1}", (6, 17.6 + i * P), 0.2)
    s.pad(f"B{i}", f"N{i + 1}", (34, 17.6 + i * P), 0.2)
s.pad("S1", "SIG", (5, 8), 1)
s.write("edge", (5, 8), [(20, 16), to(20, 19.4, 34), to(20, 16, 17)], 0)

# A branch: the T must stay joined.
s = Scene("a track with a branch in the middle, pushed towards the branch: the joint must hold", "mm", (40, 30))
s.pad("A", "N0", (8, 14), 0.8)
s.pad("B", "N0", (32, 14), 0.8)
s.pad("C", "N0", (20, 20), 0.8)
s.line("N0", [(8, 14), (20, 14)], W)
s.line("N0", [(20, 14), (32, 14)], W)
s.line("N0", [(20, 14), (20, 20)], W)
s.pad("S1", "SIG", (6, 8), 1)
s.write("branch", (6, 8), [(20, 12), to(20, 17, 25), to(20, 12, 12)], 0)

# Straight tracks end to end, across the way: the only way over is round a pad.
s = Scene("a bundle at 45 degrees between pads, met head on by a track coming across", "mm", (40, 40))
for i in range(5):
    o = i * 0.6
    s.pad(f"A{i}", f"N{i}", (10 + o, 14 - o), 0.35)
    s.pad(f"B{i}", f"N{i}", (26 + o, 30 - o), 0.35)
    s.line(f"N{i}", [(10 + o, 14 - o), (26 + o, 30 - o)], W)
s.pad("S1", "SIG", (32, 12), 1)
s.write("diagonal", (32, 12), [(24, 20), to(17, 27, 28), to(24, 20, 14)], 0)

# Through a pin field: tracks thread between pads, so a push must go round pads on the way.
s = Scene("a track down the middle of each channel between pins: the route shares one, so the track must move over all the way", "mm", (50, 40))
for i in range(8):
    for j in range(4):
        s.pad(f"P{i}_{j}", f"P{i}_{j}", (15 + i * 2.54, 14 + j * 2.54), 1.5, 0.8)
for i, y in enumerate((15.27, 17.81)):
    s.pad(f"A{i}", f"N{i}", (6, y), 0.3)
    s.pad(f"B{i}", f"N{i}", (44, y), 0.3)
    s.line(f"N{i}", [(6, y), (44, y)], W)
s.pad("S1", "SIG", (9, 10), 1)
s.write("pins", (9, 10), [(12, 13), to(18, 15.07, 14), "click", to(38, 15.07, 20)])
