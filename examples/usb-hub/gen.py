"""Generates examples/usb-hub/design.json: a 4-port USB 2.0 hub test board (USB2514B) for
impedance-controlled, length-matched diff pairs on a 4-layer stack."""
import json, math, sys

import os
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from hubpart import TABLE, DIMS

SYMS = json.load(open(os.path.join(HERE, 'syms.json')))
SYMS['CAP-0805'] = SYMS['CAP-0603']
MIL = 25400

steps = []
def cmd(c, **p):
    steps.append({"command": c, "params": p})

def mil(v):
    return f"{round(v)}mil"

placed = {}  # designator -> (part, x, y, rot)

def part(p, des, x, y, rot=0, value=None, **extra):
    placed[des] = (p, x, y, rot)
    prm = {"sheet": 0, "part": p, "at": [mil(x), mil(y)], "designator": des}
    if rot:
        prm["rotation"] = rot
    if value:
        prm["value"] = value
    prm.update(extra)
    cmd("sch.place.part", **prm)

def rotate(x, y, rot):
    r = math.radians(rot)
    return (x * math.cos(r) - y * math.sin(r), x * math.sin(r) + y * math.cos(r))

def pin_geom(des, number):
    p, x, y, rot = placed[des]
    for n, _name, ax, ay, ln, ang in SYMS[p]:
        if n == number:
            hx, hy = ax + ln * math.cos(math.radians(ang)), ay + ln * math.sin(math.radians(ang))
            hx, hy = rotate(hx / MIL, hy / MIL, rot)
            dx, dy = rotate(math.cos(math.radians(ang)), math.sin(math.radians(ang)), rot)
            return (x + round(hx), y + round(hy)), (round(dx), round(dy))
    raise KeyError(f"{des}.{number}")

POWER = {"GND", "VBUS", "+3V3"}

NETS = {}
def net(des, number, name, stub=200):
    """A short wire out of the pin ending in a net label, or a power port for supplies."""
    NETS.setdefault(name, []).append(f"{des}.{number}")
    (hx, hy), (dx, dy) = pin_geom(des, number)
    end = (hx + dx * stub, hy + dy * stub)
    cmd("sch.connect", **{"from": f"{des}.{number}", "to": [mil(end[0]), mil(end[1])]})
    if name in POWER:
        style = {"style": "power_ground", "angle": 270} if name == "GND" else {"angle": 90}
        cmd("sch.place.power_port", sheet=0, at=[mil(end[0]), mil(end[1])], net=name, **style)
    else:
        lab = {"angle": 180} if dx < 0 else {}
        cmd("sch.place.net_label", sheet=0, at=[mil(end[0]), mil(end[1])], text=name, **lab)

def noerc(des, number):
    cmd("sch.place.no_erc", pin=f"{des}.{number}")

# Two-pin parts go in a grid of slots, upright: pin 1 at the bottom, pin 2 on top.
slots = iter([(x, y) for y in (9400, 8000, 6600, 5200, 3800, 2400, 1000) for x in range(9600, 13800, 600)])
def two_pin(p, des, value, top, bottom, **extra):
    x, y = next(slots)
    part(p, des, x, y, 90, value, **extra)
    net(des, "2", top)
    net(des, "1", bottom)

def led(des, value, anode, cathode):
    x, y = next(slots)
    part("LED-0603", des, x, y, 270, value)
    net(des, "2", anode)   # A on top
    net(des, "1", cathode)

# ---------------------------------------------------------------- project and the hub part
cmd("project.new", name="USB Hub")
# The LDO's output deliberately feeds the hub's power pins on +3V3.
cmd("sch.erc.set_matrix", a="output", b="power", level="warning")
cmd("sch.sheet.add", name="Hub", size="A3", title="4-port USB 2.0 hub test board", rev="A")
cmd("project.save", path="usb-hub/usb-hub.ccprj")
cmd("part.new", id="USB2514B", prefix="U", description="4-port USB 2.0 hub controller, QFN-36 6x6 mm, 0.5 mm pitch")
cmd("part.symbol.from_pins", part="USB2514B", table=TABLE)
cmd("part.footprint.generate", part="USB2514B", kind="qfn", dims=DIMS)
cmd("part.set", part="USB2514B", value="USB2514B", mpn="USB2514B-I/M2", manufacturer="Microchip",
    datasheet="https://ww1.microchip.com/downloads/en/DeviceDoc/USB2514B-Data-Sheet-DS00001692.pdf")
cmd("part.save", part="USB2514B")

# ---------------------------------------------------------------- schematic
part("USB2514B", "U1", 7400, 5800, value="USB2514B")
UP = ("UP_D+", "UP_D-")
DN = [(f"DN{i}_D+", f"DN{i}_D-") for i in range(1, 5)]
net("U1", "31", UP[0]); net("U1", "30", UP[1])
for i, (p, n) in enumerate(DN):
    pin_p, pin_n = [("2", "1"), ("4", "3"), ("7", "6"), ("9", "8")][i]
    net("U1", pin_p, p); net("U1", pin_n, n)
# The six supply pins on top share one rail and one port.
rail = []
for n in ("5", "10", "29", "36", "15", "23"):
    (hx, hy), _d = pin_geom("U1", n)
    cmd("sch.connect", **{"from": f"U1.{n}", "to": [mil(hx), mil(hy + 200)]})
    rail.append(hx)
cmd("sch.place.wire", sheet=0, points=[[mil(min(rail)), mil(hy + 200)], [mil(max(rail)), mil(hy + 200)]])
for x in sorted(rail)[1:-1]:
    cmd("sch.place.manual_junction", sheet=0, at=[mil(x), mil(hy + 200)])
cmd("sch.place.wire", sheet=0, points=[[mil(max(rail)), mil(hy + 200)], [mil(max(rail) + 200), mil(hy + 200)]])
cmd("sch.place.power_port", sheet=0, at=[mil(max(rail) + 200), mil(hy + 200)], net="+3V3", angle=90)
net("U1", "37", "GND")  # the exposed pad, numbered after the last lead
net("U1", "33", "XI"); net("U1", "32", "XO")
net("U1", "26", "RESET_N"); net("U1", "27", "VBUS_DET"); net("U1", "11", "GND")
net("U1", "24", "CFG_SEL0"); net("U1", "22", "NON_REM1")
net("U1", "25", "HS_IND"); net("U1", "28", "SUSP_IND")
net("U1", "14", "CRFILT"); net("U1", "34", "PLLFILT"); net("U1", "35", "RBIAS")
for n in ("13", "17", "19", "21", "12", "16", "18", "20"):
    noerc("U1", n)  # over-current inputs (internal pull-ups) and port power outputs: no power switches on this test board

# The USB 90R blanket covers every D+/D- label at the hub.
lx = 7400 - 500 - 300 - 200
cmd("sch.place.directives.blanket", sheet=0, a=[mil(lx - 600), mil(5800 + 1100 + 150)], b=[mil(lx + 150), mil(5800 + 200 - 150)],
    name="USB 90R", **{"class": "USB90", "differential_pairs": True, "impedance": "90R diff"})

# Connectors and their ESD arrays, upstream at the top of the column, then downstream 1 to 4.
ports = [("J1", "D1", UP, 9800)] + [(f"J{i + 2}", f"D{i + 2}", DN[i], 8200 - 1600 * i) for i in range(4)]
for j, d, (p, n), y in ports:
    # In from the sheet's left border so the CC labels on the connector's left side clear it.
    part("USB-C-16P", j, 2300, y, value="USB-C")
    net(j, "D+", p); net(j, "D-", n)
    net(j, "VBUS", "VBUS"); net(j, "GND", "GND"); net(j, "SHIELD", "GND")
    noerc(j, "SBU1"); noerc(j, "SBU2")
    cc = (f"{j}_CC1", f"{j}_CC2")
    net(j, "CC1", cc[0]); net(j, "CC2", cc[1])
    part("USBLC6-2SC6", d, 4500, y, value="USBLC6-2SC6")
    # Flow-through: I/O1 (pins 1, 6) carries D-, I/O2 (pins 3, 4) D+, to match the hub's pin order.
    net(d, "1", n); net(d, "6", n); net(d, "3", p); net(d, "4", p)
    net(d, "5", "VBUS"); net(d, "2", "GND")

# Regulator: VBUS to 3.3 V.
part("AP2112K-3.3TRG1", "U2", 6300, 9800, value="AP2112K-3.3")
net("U2", "1", "VBUS"); net("U2", "3", "VBUS"); net("U2", "5", "+3V3"); net("U2", "2", "GND"); noerc("U2", "4")

# Crystal, 24 MHz with its load capacitors and a 1M across it.
part("XTAL-3225", "Y1", 9800, 10400, value="24MHz")
net("Y1", "1", "XI"); net("Y1", "3", "XO"); net("Y1", "2", "GND"); net("Y1", "4", "GND")

two_pin("CAP-0603", "C1", "18pF", "XI", "GND")
two_pin("CAP-0603", "C2", "18pF", "XO", "GND")
two_pin("RES-0603", "R1", "1M", "XO", "XI")
two_pin("RES-0603", "R2", "5.1k", "J1_CC1", "GND")
two_pin("RES-0603", "R3", "5.1k", "J1_CC2", "GND")
for k, (j, *_rest) in enumerate(ports[1:]):
    two_pin("RES-0603", f"R{4 + 2 * k}", "56k", "VBUS", f"{j}_CC1")
    two_pin("RES-0603", f"R{5 + 2 * k}", "56k", "VBUS", f"{j}_CC2")
two_pin("RES-0603", "R12", "12k 1%", "RBIAS", "GND", mpn="0603WAF1202T5E", manufacturer="UNI-ROYAL")
two_pin("RES-0603", "R13", "10k", "+3V3", "RESET_N")
two_pin("CAP-0603", "C3", "100n", "RESET_N", "GND")
two_pin("RES-0603", "R14", "47k", "VBUS", "VBUS_DET")
two_pin("RES-0603", "R15", "100k", "VBUS_DET", "GND")
two_pin("RES-0603", "R16", "10k", "CFG_SEL0", "GND")
two_pin("RES-0603", "R17", "10k", "NON_REM1", "GND")
led("D6", "green", "HS_IND", "HS_K")
two_pin("RES-0603", "R18", "470", "HS_K", "GND")
led("D7", "yellow", "SUSP_IND", "SUSP_K")
two_pin("RES-0603", "R19", "470", "SUSP_K", "GND")
led("D8", "blue", "+3V3", "PWR_K")
two_pin("RES-0603", "R20", "1k", "PWR_K", "GND")
two_pin("CAP-0603", "C4", "1u", "VBUS", "GND")
two_pin("CAP-0603", "C5", "1u", "+3V3", "GND")
for k in range(6):
    two_pin("CAP-0603", f"C{6 + k}", "100n", "+3V3", "GND")
two_pin("CAP-0805", "C12", "4.7u", "+3V3", "GND")
two_pin("CAP-0603", "C13", "1u", "CRFILT", "GND")
two_pin("CAP-0603", "C14", "1u", "PLLFILT", "GND")
for k in range(4):
    two_pin("CAP-0805", f"C{15 + k}", "10u", "VBUS", "GND")
cmd("sch.labels.tidy", sheet=0)
# Part numbers by designator (no item ids): the MPN where the library's default is not the one
# wanted, and the LCSC number for each, read from the JLC/LCSC catalogue. LCSC fills itself in
# from the MPN only at placement, so a part whose MPN changes afterwards gets it here too.
LCSC = [("C1", "CL10C180JB8NNNC", "C1647"), ("C2", "CL10C180JB8NNNC", "C1647"), ("C12", "CL21A475KAQNNNE", "C1779"),
        ("Y1", "X322524MOB4SI", "C70590"), ("R12", None, "C22790"), ("U1", None, "C220679")]
LCSC += [(f"R{k}", "0603WAF5602T5E", "C23206") for k in range(4, 12)]
LCSC += [(f"D{k}", None, "C7519") for k in range(1, 6)]
for des, mpn, lcsc in LCSC:
    if mpn:
        cmd("sch.set_param", designator=des, name="MPN", value=mpn)
    cmd("sch.set_param", designator=des, name="LCSC", value=lcsc)
cmd("sch.erc")

# ---------------------------------------------------------------- board
W, H = 66, 56
def mm(v):
    return f"{round(v, 4)}mm"
outline = [[0, 0], [mm(W), 0], [mm(W), mm(H)], [0, mm(H)]]
cmd("pcb.board.add", name="USB Hub")
cmd("pcb.stackup", board=0, layers=["Top Layer", {"name": "GND", "kind": "plane"}, {"name": "PWR", "kind": "plane"}, "Bottom Layer"],
    thickness="1.6mm", copper="1oz", inner_copper="0.5oz", finish="ENIG", mask="green", silk="white")
# A JLC-style 1.6 mm 4-layer build: 7628 prepreg (0.21 mm) under each outer layer, a 1.065 mm core between the planes.
# Rows count from 0 at the Top Layer, so the dielectrics are rows 1, 3 and 5 whatever they are called.
for old, kind, t, dk, name in [(1, "prepreg", "0.2104mm", 4.4, "Prepreg Top"), (3, "core", "1.065mm", 4.6, "Core"), (5, "prepreg", "0.2104mm", 4.4, "Prepreg Bottom")]:
    cmd("pcb.stackup.layer", board=0, layer=old, kind=kind, thickness=t, dk=dk, name=name)
cmd("pcb.outline.polygon", board=0, points=outline, corner_radius="2mm")
cmd("pcb.update_from_schematic")

BP = {}
def put(des, x, y, rot=0, bottom=False):
    BP[des] = (x, y, rot)
    p = {"board": 0, "designator": des, "at": [mm(x), mm(y)]}
    if rot:
        p["rotation"] = rot
    if bottom:
        p["bottom"] = True
    cmd("pcb.component.place", **p)

def world(des, lx, ly):
    x, y, rot = BP[des]
    r = math.radians(rot)
    return (x + lx * math.cos(r) - ly * math.sin(r), y + lx * math.sin(r) + ly * math.cos(r))

def via_stub(net, points, layer=0):
    """A short track from a pad through `points` to a via at the last one."""
    cmd("pcb.place.line", board=0, layer=layer, net=net, width="0.3mm", points=[[mm(x), mm(y)] for x, y in points])
    x, y = points[-1]
    cmd("pcb.place.via", board=0, at=[mm(x), mm(y)], diameter="0.6mm", hole="0.3mm", net=net)

UX, UY = 40, 28
put("U1", UX, UY)
# Downstream ports down the left edge, each with its ESD array in line with the pair.
PORT_Y = [46, 34, 22, 10]
for i, y in enumerate(PORT_Y):
    j, d = f"J{i + 2}", f"D{i + 2}"
    put(j, 3.65, y, 270)
    put(d, 15.5, y + 0.5)
    put(f"R{4 + 2 * i}", 11.5, y + 3.4, 90)       # CC1 to VBUS
    put(f"R{5 + 2 * i}", 11.5, y - 3.0, 90)       # CC2 to VBUS
    put(f"C{15 + i}", 15.5, y - 3.2, 0)           # 10u VBUS
# Upstream port on the top edge.
put("J1", 47, H - 3.65, 180)
put("D1", 47, 41, 270)
put("R2", 51.6, 44.6, 90)
put("R3", 42.4, 44.6, 90)
# Regulator in the top right corner.
put("U2", 58, 40, 90)
put("C4", 58, 44.5, 0)
put("C5", 58, 35.5, 180)
put("C12", 61.5, 35.5, 90)
put("D8", 62, 46, 90)
put("R20", 62, 42.5, 90)
# Crystal and the analog pins along the top of the hub.
put("Y1", 35, 38.4)
put("C1", 31.5, 37.4, 90)
put("C2", 31.5, 40.9, 90)
put("R1", 35, 41.5)
put("C14", 37.8, 33.8, 270)
put("R12", 35.0, 33.8, 270)
# Straps, reset, VBUS sense and status LEDs to the right of the hub.
col = [("R14", 0), ("R15", 180), ("R13", 0), ("C3", 180), ("R16", 180), ("R17", 180)]
for k, (des, rot) in enumerate(col):
    put(des, 49.5, 32.8 - 2.0 * k, rot)
put("D6", 49.5, 19.8, 180); put("R18", 52.8, 19.8, 180)
put("D7", 49.5, 35.2, 180); put("R19", 52.8, 35.2, 180)
# Filter caps beside their pins; 3V3 decoupling next to the pins that have room, the rest on the bottom.
put("C13", 39.3, 22.6, 90)
put("C8", 44.8, 34.4, 180)     # pin 29
put("C9", 45.4, 28.0, 180)     # pin 23
for k, c in enumerate(["C6", "C7", "C10", "C11"]):
    put(c, 35.5 + 2.6 * k, 19.5, 90, bottom=True)
for x, y in [(24, 4), (W - 4, 4), (W - 4, H - 4), (26, H - 4)]:
    cmd("pcb.place.hole", board=0, at=[mm(x), mm(y)], diameter="3.2mm")

# Rules: clearance, and the 90R pair rule from the blanket's impedance profile.
cmd("rules.set", name="Clearance", values={"GAP": "0.15mm", "GENERICCLEARANCE": "0.15mm"})
cmd("pcb.impedance.profile", board=0, name="90R diff", differential=True, target="90R", gap="0.15mm")
cmd("pcb.impedance", board=0)
PAIRS = ["UP_D", "DN1_D", "DN2_D", "DN3_D", "DN4_D"]
for p in PAIRS:
    cmd("rules.set", name=f"{p} skew", kind="MatchedLengths", scope1=f"InDifferentialPair('{p}')", values={"TOLERANCE": "0.1mm"})

# Supply escapes the fanout command cannot make: the connectors' VBUS and GND pads, the ESD
# arrays' middle pads (boxed in by the pair), and the hub's supply pins hemmed in by the pairs.
for j in ["J1", "J2", "J3", "J4", "J5"]:
    for lx, net_ in ((-3.25, "GND"), (3.25, "GND"), (-2.45, "VBUS"), (2.45, "VBUS")):
        a = world(j, lx, 4.045)
        b = world(j, lx, 4.045 + 1.4)
        via_stub(net_, [a, b])
for d in ["D1", "D2", "D3", "D4", "D5"]:
    for lx, net_ in ((-1.1375, "GND"), (1.1375, "VBUS")):
        x, y = world(d, lx, 0)
        cmd("pcb.place.via", board=0, at=[mm(x), mm(y)], diameter="0.5mm", hole="0.2mm", net=net_)
via_stub("+3V3", [(UX - 2.935, UY), (UX - 4.6, UY)])                       # pin 5, between the pairs
via_stub("+3V3", [(UX + 0.5, UY - 2.935), (UX + 0.5, UY - 3.6), (UX + 1.2, UY - 4.3)])   # pin 15

# The pairs: connector to ESD array, through the array (flow-through), then on to the hub.
U_PADS = [("31", "30"), ("2", "1"), ("4", "3"), ("7", "6"), ("9", "8")]
# Route each side's pairs from the corner pins outward so an earlier pair never fences in a later one.
for k in (4, 3, 1, 2, 0):
    j, d = f"J{k + 1}", f"D{k + 1}"
    cmd("pcb.route.diff_pair", board=0, **{"from": j, "to": [f"{d}.3", f"{d}.1"]})
    p, n = U_PADS[k]
    cmd("pcb.route.diff_pair", board=0, **{"from": [f"{d}.4", f"{d}.6"], "to": [f"U1.{p}", f"U1.{n}"]})
# Skew: bring the shorter net of each pair up to its partner.
for p in PAIRS:
    cmd("pcb.route.tune_length", board=0, pair=p, amplitude="0.5mm")

# The two top-side decoupling caps, then every other signal: a track pad to pad.
cmd("pcb.route", board=0, **{"from": "U1.23", "to": "C9.2"})
cmd("pcb.route", board=0, **{"from": "U1.29", "to": "C8.2"})
for c in ("C8", "C9"):    # via in the 3V3 pad down to the plane
    x, y = world(c, 0.825, 0)
    cmd("pcb.place.via", board=0, at=[mm(x), mm(y)], diameter="0.5mm", hole="0.2mm", net="+3V3")
# XO in the order the parts sit: Y1.3, then R1.2 just above it, then C2. Going Y1 to C2 to R1
# sends the second track back out along the first (a 0 degree corner).
NETS["XO"] = sorted(NETS["XO"], key=lambda p: ["U1.32", "Y1.3", "R1.2", "C2.2"].index(p))
THROUGH = {"J1.CC2": [["45.25mm", "46.2mm"]]}
for name, pins in NETS.items():
    if name in POWER or name.endswith(("_D+", "_D-")):
        continue
    for a, b in zip(pins, pins[1:]):
        extra = {"through": THROUGH[a]} if a in THROUGH else {}
        cmd("pcb.route", board=0, **{"from": a, "to": b}, **extra)
# Supplies drop to their planes: GND on In1, 3V3 on In2, VBUS to a pour on the bottom.
for n, layer in (("GND", None), ("+3V3", None), ("VBUS", "bottom")):
    p = {"board": 0, "net": n}
    if layer:
        p["layer"] = layer
    cmd("pcb.fanout", **p)
for layer, n in ((1, "GND"), (2, "+3V3"), (3, "VBUS")):
    cmd("pcb.pour.add", board=0, layer=layer, net=n, points=outline)
cmd("pcb.designators.tidy", board=0)
cmd("pcb.place.text", board=0, at=["30mm", "8mm"], text="USB HUB TEST", height="1.5mm")
cmd("pcb.place.text", board=0, at=["30mm", "5.5mm"], text="90R DIFF / 4 LAYER", height="1mm")
cmd("pcb.drc", board=0)
cmd("design.check", board=0)

if __name__ == "__main__":
    upto = sys.argv[1] if len(sys.argv) > 1 else None
    steps.append({"command": "project.save", "params": {"path": "usb-hub/usb-hub.ccprj"}})
    steps.append({"command": "project.add_template", "params": {"kind": "outjob", "name": "JLCPCB"}})
    steps.append({"command": "outjob.run", "params": {"board": 0, "dir": "Project Outputs", "job": "JLCPCB.ccoutjob"}})
    out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, 'design.json')
    with open(out, 'w') as f:
        f.write("[\n" + ",\n".join("  " + json.dumps(s) for s in steps) + "\n]\n")
    print(len(steps), "steps")
