"""Synthetic large multi-sheet schematic as a coppercraft-cli script.

    python3 gen_schematic.py <sheets> <ports per sheet> <resistors per sheet> <out.json>

Each child sheet has its ports and a grid of resistors with every pin wired and labelled; the top sheet
has one sheet symbol per child. No board, so COPPERCRAFT_FPS stays on the schematic."""
import json, sys
S, E, N = (int(a) for a in sys.argv[1:4])
steps = []
def cmd(c, **p): steps.append({"command": c, "params": p})
m = lambda v: f"{round(v)}mil"
cmd("project.new", name="Perf")
cmd("sch.sheet.add", name="Top", size="E")
for k in range(S):
    sh = k + 1
    cmd("sch.sheet.add", name=f"S{k}", size="E")
    for j in range(E):
        y = 1000 + j * 200
        cmd("sch.place.port", sheet=sh, at=[m(500), m(y)], name=f"P{j}", io="bidirectional")
        cmd("sch.place.wire", sheet=sh, points=[[m(1500), m(y)], [m(1900), m(y)]])
        cmd("sch.place.net_label", sheet=sh, at=[m(1800), m(y)], text=f"P{j}")
    for i in range(N):
        x, y = 2500 + (i % 12) * 1300, 1000 + (i // 12) * 700
        d = f"R{k * 1000 + i + 1}"
        cmd("sch.place.part", sheet=sh, part="RES-0603", at=[m(x), m(y)], designator=d, value="10k")
        cmd("sch.connect", **{"from": f"{d}.1", "to": [m(x - 300), m(y)]})
        cmd("sch.connect", **{"from": f"{d}.2", "to": [m(x + 400), m(y)]})
        cmd("sch.place.net_label", sheet=sh, at=[m(x - 300), m(y)], text=f"P{i % E}" if i < E else f"N{i}")
        cmd("sch.place.net_label", sheet=sh, at=[m(x + 400), m(y)], text=f"N{i + 1}")
cols = 6
for k in range(S):
    x, y = 1000 + (k % cols) * 4500, 1500 + (k // cols) * (E * 100 + 1500)
    cmd("sch.place.sheet_symbol", sheet=0, at=[m(x), m(y)], child_sheet=f"S{k}")
json.dump(steps, open(sys.argv[4], "w"))
print(len(steps), "steps")
