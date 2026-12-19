import json, sys
sys.path.insert(0, sys.argv[1]); from parts import *
s = [{"command": "project.new", "params": {"name": "Splash"}},
     {"command": "pcb.board.add", "params": {"name": "Splash"}},
     {"command": "pcb.outline.rect", "params": {"a": [0, 0], "b": [f"{W}mm", f"{H}mm"], "corner_radius": "2mm"}}]
for part, des, x, y, rot, val in PARTS:
    s.append({"command": "pcb.place.footprint", "params": {"board": 0, "part": part, "designator": des, "at": [f"{x}mm", f"{y}mm"], "rotation": rot}})
json.dump(s, open(sys.argv[2], "w"), indent=1)
