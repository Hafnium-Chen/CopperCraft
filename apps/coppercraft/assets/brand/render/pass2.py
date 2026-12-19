import json, sys, math
sys.path.insert(0, "."); from parts import *
pads = json.load(open(sys.argv[1]))
s = json.load(open("p1.json"))
def P(n): return tuple(pads[n]) if isinstance(n, str) else n
def sgn(v): return (v > 0) - (v < 0)
def oct2(a, b, mode):
    dx, dy = b[0] - a[0], b[1] - a[1]
    d = min(abs(dx), abs(dy))
    if d < 1e-6 or abs(abs(dx) - abs(dy)) < 1e-6: return [b]
    if mode == "d":
        c = (a[0] + sgn(dx) * d, a[1] + sgn(dy) * d)
    else:
        c = (b[0] - sgn(dx) * d, b[1] - sgn(dy) * d)
    return [c, b]
def line(pts, w=0.25, layer=0, mode="s"):
    pts = [P(p) for p in pts]
    out = [pts[0]]
    for b in pts[1:]:
        out += oct2(out[-1], b, mode)
    s.append({"command": "pcb.place.line", "params": {"board": 0, "layer": layer, "width": f"{w}mm",
              "points": [[f"{x:.4f}mm", f"{y:.4f}mm"] for x, y in out]}})
def via(at, d=0.6, h=0.3):
    s.append({"command": "pcb.place.via", "params": {"board": 0, "at": [f"{at[0]:.4f}mm", f"{at[1]:.4f}mm"], "diameter": f"{d}mm", "hole": f"{h}mm"}})
def gnd(pad, dx, dy, w=0.3):
    a = P(pad); v = (a[0] + dx, a[1] + dy); line([a, v], w); via(v)

# Power: VBUS to C1 and the LDO, 3V3 rail across the top.
line(["J1.VBUS", (8.0, 19.4), (8.0, 24.6), "C1.1"], 0.5)
line(["C1.1", (10.6, 25.59), (11.2, 26.95), "U2.1"], 0.5)
line(["U2.5", (15.6, 26.95), "C2.2"], 0.5)
line(["C2.2", (18.6, 29.0), (18.6, 32.3), (37.6, 32.3), (39.095, 30.8), "U3.8"], 0.5)
line([(35.6, 32.3), (35.6, 23.4), "C8.2"], 0.4)
line(["C8.1", (33.2, 19.99), "U1.26"], 0.3, mode="d")
line(["C8.2", (33.2, 22.01), (31.9, 22.01), "U1.28"], 0.3)
line([(18.6, 29.0), (21.6, 26.0), "C3.2"], 0.3)
# LEDs to the MCU.
for r, d in [("R3", "D1"), ("R4", "D2"), ("R5", "D3"), ("R6", "D4")]:
    line([r + ".2", d + ".1"], 0.25)
line(["R3.1", (23.5, 21.3), (24.2, 20.575), "U1.2"], 0.25)
line(["R4.1", (26.5, 23.0), (25.6, 22.1), (25.6, 21.225)], 0.25)
line(["R5.1", (29.5, 23.0), (30.4, 22.1), (30.4, 21.225)], 0.25)
line(["R6.1", (32.5, 21.3), (31.8, 20.575), "U1.27"], 0.25)
for d in ["D1.2", "D2.2", "D3.2", "D4.2"]:
    pass
line(["D1.2", (23.5, 32.3)], 0.3); line(["D4.2", (32.5, 32.3)], 0.3)
line(["D2.2", (26.5, 32.3)], 0.3); line(["D3.2", (29.5, 32.3)], 0.3)
# Flash SPI bus into U1's right side.
for k, (src, dst) in enumerate([("U3.1", "U1.25"), ("U3.2", "U1.24"), ("U3.3", "U1.23"), ("U3.4", "U1.22")]):
    a, b = P(src), P(dst)
    yc = 22.3
    xe = a[0] - (yc - b[1])
    line([a, (a[0], yc), (xe, b[1]), b], 0.2)
# SWD header bus into U1's lower right.
for src, dst in [("J2.2", "U1.15"), ("J2.4", "U1.16"), ("J2.6", "U1.17"), ("J2.8", "U1.18")]:
    a, b = P(src), P(dst)
    yc = 10.6 if src != "J2.2" else 10.3
    xe = a[0] - (b[1] - yc)
    line([a, (a[0], yc), (xe, b[1]), b], 0.2)
line(["J2.10", (50.66, 11.0), (46.0, 15.66), (33.0, 15.66), "U1.19"], 0.2)
# Crystal.
line(["Y1.4", (26.9, 11.2), (25.6, 12.5), (25.6, 12.775)], 0.2)
line(["Y1.3", (29.1, 11.2), (30.4, 12.5), (30.4, 12.775)], 0.2)
line(["Y1.1", (25.9, 5.65), "C5.1"], 0.2); line(["Y1.2", (30.1, 5.65), "C6.1"], 0.2)
# USB: CC resistors and the D+/D- pair.
line(["J1.CC1", (8.2, 18.25), (8.2, 19.2), (9.5, 20.5), "R1.1"], 0.2)
line(["J1.CC2", (8.2, 15.25), (8.2, 14.6), (9.3, 13.5), "R2.1"], 0.2)
line(["J1.D-", (20.6, 17.75), (20.825, 17.975), "U1.6"], 0.22)
line(["J1.D+", (20.6, 17.25), (20.675, 17.325), "U1.7"], 0.22)
# Reset.
line(["SW1.2", (17.0, 11.75), (18.5, 10.25), "R7.2"], 0.25)
line(["R7.2", (19.9, 11.4), (22.6, 14.075), "U1.12"], 0.25)
line(["Q1.3", (40.5, 3.6), (40.5, 7.0)], 0.3)
line(["Q1.1", (34.8625, 6.0), (33.0, 7.8), (33.0, 9.6), "C4.1"], 0.25)
line(["C7.2", (24.0, 10.6), (25.15, 11.75), (25.15, 12.775)], 0.3)
# Ground stubs to vias.
for p, dx, dy in [("J1.GND", 1.2, 1.4), ("R1.2", 0.9, 0), ("R2.2", 0.9, 0), ("U2.2", -1.2, 0), ("C1.2", 0, 1.1), ("C2.1", 0, -1.1),
                  ("C5.2", -1.0, 0.0), ("C6.2", 1.0, 0.0), ("C3.1", -1.0, 0), ("C7.1", -1.0, 0), ("C4.2", 1.0, 0),
                  ("C9.1", -1.0, 0), ("Q1.2", -1.2, 0), ("R7.1", 0, -1.0), ("U3.5", 0, 1.3), ("Y1.4", -1.4, 0)]:
    gnd(p, dx, dy)
line(["U3.8", (39.095, 29.2)], 0.3)
line(["C9.2", (46.0, 30.2), (46.0, 28.0), (43.2, 28.0)], 0.3)
# I2C and power from J3 on the bottom layer, up through vias by U1.
for src, v, dst in [("J3.1", (36.2, 15.0), "U1.20"), ("J3.2", (35.2, 16.675), "U1.21")]:
    a = P(src)
    line([a, (46.0, a[1]), (v[0] + (46.0 - v[0]) - (a[1] - v[1]), v[1]), v], 0.25, layer=1)
    via(v)
    line([v, (33.0, v[1]), (33.0 - 0.0, P(dst)[1]) if False else P(dst)], 0.2, mode="d")
# Stitching vias around the edge, and mounting holes.
for x in [5.0 + 2.5 * i for i in range(19)]:
    for y in (2.0, H - 2.0):
        if 5.5 < x < 50.5: via((x, y), 0.5, 0.25)
for y in [5.5 + 2.5 * i for i in range(10)]:
    if not (11 < y < 23): via((2.0, y), 0.5, 0.25)
    if not (15 < y < 28): via((W - 2.0, y), 0.5, 0.25)
for at in [(3.2, 3.2), (W - 3.2, 3.2), (3.2, H - 3.2), (W - 3.2, H - 3.2)]:
    via(at, 4.4, 3.0)
json.dump(s, open(sys.argv[2], "w"), indent=0)
