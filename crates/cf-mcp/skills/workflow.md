# Workflow: from a description to fab files

Coppercraft builds a board in this order. Every step is a command (`find_commands` finds them, `call_command` or the
per-command tool runs them, `run_script` runs many). A failed command changes nothing and says how to fix it.

## Connect

Claude Code: `claude mcp add coppercraft -s project -- <path>/coppercraft-cli mcp --project design.ccprj`
(add `--core` to list only the five core tools: find_commands, call_command, run_script, screenshot, skill_reference).

## Steps

1. **Spec.** Write down the parts, nets and board size before placing anything. `library.search {"query": "0603 res"}`
   lists the parts you can place.
2. **Project and sheet.** `project.new {"name": ...}`, then `sch.sheet.add {"name": "Main"}`.
3. **Place parts.** `sch.place.part {"sheet": 0, "part": "RES-0603", "at": ["1700mil", "1200mil"], "value": "1k"}`.
   Leave designators out; `sch.tools.annotate {}` numbers them (R1, R2, ...). `inspect.pins {"designator": "R1"}` gives
   each pin's position.
4. **Power ports.** `sch.place.power_port {"sheet": 0, "at": [...], "net": "GND", "style": "power_ground", "angle": 270}`.
   A power port names a net everywhere it touches a wire.
5. **Connect.** `sch.connect {"from": "R1.2", "to": "D1.2"}` wires pin to pin, or pin to a point `["800mil", "1000mil"]`.
   `sch.place.wire` draws a polyline; put a `sch.place.manual_junction` where a wire tees into another.
   Check with `design.netlist {}`.
6. **Board.** `pcb.board.add {"name": ...}`, then `pcb.outline.rect {"a": [0, 0], "b": ["25mm", "15mm"], "corner_radius": "1mm"}`.
   A new board starts with starter rules for common low-cost fabs (0.15 mm clearance, tracks 0.15 to 3 mm,
   vias 0.6 mm with a 0.3 mm hole, holes 0.2 to 6.3 mm). `rules.list {}` shows them; `rules.reset {"preset": "altium"}`
   swaps in Altium's own defaults. Change a rule by name, or add a scoped one that wins over the default:
   `rules.set {"name": "Width", "values": {"MAXLIMIT": "1mm"}}`,
   `rules.set {"name": "Power", "kind": "Clearance", "scope1": "InNetClass('Power')", "scope2": "All", "values": {"GAP": "0.3mm"}}`.
   `rules.import` / `rules.export` read and write Altium `.RUL` and native `.ccrules` files. DRC messages name
   the rule that failed, e.g. `Clearance (Power) 0.3mm: ...`.
7. **Update PCB.** `pcb.update_from_schematic {}` brings every component and net onto the board.
8. **Place.** `pcb.component.place {"board": 0, "designator": "R1", "at": ["13mm", "10mm"], "rotation": 90}`
   (`"bottom": true` for the back side). Keep pads well inside the outline: DRC checks board edge clearance.
   A part with no schematic symbol (a mounting hole, a test point) goes straight on the board with
   `pcb.place.footprint {"board": 0, "part": "RES-0603", "at": ["10mm", "5mm"]}`; note that
   `pcb.update_from_schematic` removes footprints the schematic does not have.
9. **Route.** `pcb.route {"from": "J1.1", "to": "R1.1", "width": "0.4mm"}` routes pad to pad on one layer, with one
   45 degree bend, through any `through` points. For layer changes place a `pcb.place.via` and draw
   `pcb.place.line` segments on each layer (`layer` 0 is top, the last is bottom) with the net named.
   A track or via on the wrong net (or on none) moves with `pcb.set_net {"board": 0, "items": [{"in": "board", "board": 0, "id": 12}], "net": "GND"}`
   (`"net": null` for no net); footprint pads take their nets from the schematic instead.
   **Ground pour (optional).** `pcb.pour.add {"board": 0, "net": "GND", "layer": "bottom", "points": [[0, 0], ["25mm", 0], ["25mm", "15mm"], [0, "15mm"]]}`
   fills at once (thermal spokes to GND pads); after moving copper run `pcb.pour.repour {"board": 0}` (pcb.drc lists `stale_pours`).
10. **Check.** `pcb.drc {"board": 0}` must return `count: 0`. Look at `screenshot {"doc": "board:0"}` and
    `screenshot {"doc": "sheet:0"}`. Fix and re-run until clean.
11. **Save and output.** `project.save {"path": "led.ccprj"}`, then `export.gerbers {"board": 0, "dir": "gerbers"}` or
    `outjob.run {"board": 0, "dir": "Project Outputs"}` (Gerbers, drill, BOM and pick-and-place zipped).
    For KiCad users: `export.kicad {"dir": "kicad"}` writes a KiCad 10 project (schematics, board with filled pours, `.kicad_dru` rules,
    stock 3D models). Its `unmapped_rules` lists Altium-style rules KiCad has no equivalent for.
    Copy, paste and align: `edit.copy`, `edit.paste`, `edit.duplicate`, `edit.align`, `edit.mirror`, `pcb.select_connected`.
12. **Keep revisions.** The first save makes the folder a git repository. `vcs.commit {"message": "what changed"}`
    saves and records a revision; `vcs.diff {}` lists what changed since then object by object ("R1 moved 2.0 mm");
    `vcs.log`, `vcs.tag {"name": "sent-to-fab"}` and `vcs.discard` (back to the last revision) do the rest.

## Worked example: a powered LED

Two-pin header J1 (VIN, GND), decoupling cap C1, resistor R1 and LED D1. Send this as `run_script {"steps": [...]}`;
afterwards `pcb.drc` returns `count: 0`.

```json
[
  {"command": "project.new", "params": {"name": "LED Board"}},
  {"command": "sch.sheet.add", "params": {"name": "Main"}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "HDR-1x02-2.54", "at": ["1000mil", "1000mil"]}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "CAP-0603", "at": ["1300mil", "800mil"], "rotation": 90, "value": "100n"}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "RES-0603", "at": ["1700mil", "1200mil"], "value": "1k"}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "LED-0603", "at": ["2300mil", "1200mil"], "value": "Green"}},
  {"command": "sch.tools.annotate", "params": {}},
  {"command": "sch.place.power_port", "params": {"sheet": 0, "at": ["800mil", "1200mil"], "net": "VIN", "angle": 90}},
  {"command": "sch.place.power_port", "params": {"sheet": 0, "at": ["800mil", "500mil"], "net": "GND", "style": "power_ground", "angle": 270}},
  {"command": "sch.place.power_port", "params": {"sheet": 0, "at": ["2700mil", "1000mil"], "net": "GND", "style": "power_ground", "angle": 270}},
  {"command": "sch.connect", "params": {"from": "J1.1", "to": ["800mil", "1000mil"]}},
  {"command": "sch.place.wire", "params": {"sheet": 0, "points": [["800mil", "1000mil"], ["800mil", "1200mil"], ["1300mil", "1200mil"], ["1500mil", "1200mil"]]}},
  {"command": "sch.connect", "params": {"from": "C1.2", "to": ["1300mil", "1200mil"]}},
  {"command": "sch.place.manual_junction", "params": {"sheet": 0, "at": ["1300mil", "1200mil"]}},
  {"command": "sch.connect", "params": {"from": "J1.2", "to": ["800mil", "900mil"]}},
  {"command": "sch.place.wire", "params": {"sheet": 0, "points": [["800mil", "900mil"], ["800mil", "500mil"], ["1300mil", "500mil"], ["1300mil", "600mil"]]}},
  {"command": "sch.connect", "params": {"from": "R1.2", "to": "D1.2"}},
  {"command": "sch.connect", "params": {"from": "D1.1", "to": ["2700mil", "1200mil"]}},
  {"command": "sch.place.wire", "params": {"sheet": 0, "points": [["2700mil", "1200mil"], ["2700mil", "1000mil"]]}},
  {"command": "pcb.board.add", "params": {"name": "LED Board"}},
  {"command": "pcb.outline.rect", "params": {"a": [0, 0], "b": ["25mm", "15mm"], "corner_radius": "1mm"}},
  {"command": "pcb.update_from_schematic", "params": {}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "J1", "at": ["4mm", "8.77mm"]}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "C1", "at": ["9mm", "4mm"], "rotation": 90}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "R1", "at": ["13mm", "10mm"]}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "D1", "at": ["19mm", "10mm"], "rotation": 180}},
  {"command": "pcb.route", "params": {"from": "J1.1", "to": "R1.1", "width": "0.4mm"}},
  {"command": "pcb.route", "params": {"from": "R1.2", "to": "D1.2", "width": "0.25mm"}},
  {"command": "pcb.route", "params": {"from": "J1.1", "to": "C1.2", "width": "0.4mm", "through": [["9mm", "8.77mm"]]}},
  {"command": "pcb.route", "params": {"from": "J1.2", "to": "C1.1", "width": "0.4mm", "through": [["4mm", "3.175mm"]]}},
  {"command": "pcb.place.via", "params": {"board": 0, "at": ["11mm", "3.175mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"}},
  {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "points": [["9mm", "3.175mm"], ["11mm", "3.175mm"]], "width": "0.4mm", "net": "GND"}},
  {"command": "pcb.place.line", "params": {"board": 0, "layer": 1, "points": [["11mm", "3.175mm"], ["21.5mm", "3.175mm"], ["21.5mm", "10mm"]], "width": "0.4mm", "net": "GND"}},
  {"command": "pcb.place.via", "params": {"board": 0, "at": ["21.5mm", "10mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"}},
  {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "points": [["21.5mm", "10mm"], ["19.825mm", "10mm"]], "width": "0.4mm", "net": "GND"}}
]
```

Then save and make fab files:

```json
[
  {"command": "project.save", "params": {"path": "led-board.ccprj"}},
  {"command": "outjob.run", "params": {"board": 0, "dir": "Project Outputs"}}
]
```

## Hierarchy, buses and sheet properties

- `sch.sheet.add {name, size: "A4", title, rev, drawn_by, date, company}` makes a sheet with its title block; `sch.sheet.set` edits them later.
- Multi-sheet designs: put a `sch.place.port {sheet, at, name, io}` on the child sheet for each signal that leaves it, wire the port, then `sch.place.sheet_symbol {sheet, at, child_sheet}` on the parent. The symbol gets one entry per port; wire the entries on the parent. Entries join the child's port of the same name. `sch.place.sheet_entry` adds one by hand.
- Net names, strongest first: net label, power port, port, sheet entry. The fallback is `Net<Designator>_<pin>`. Two different labels on one net is reported as an ERC warning.
- `sch.set_net_scope {scope}`: Automatic (default: global without sheet symbols, hierarchical with them), Global (labels and ports join by name on every sheet) or Hierarchical (labels stay on their sheet). Power ports are always global.
- Buses: `sch.place.bus {points}`, `sch.place.bus_entry {at, dir}`, and label the bus `D[0..7]` (means D0 to D7). Wire labels `D0`..`D7` join the matching bus members, also across sheets through same-named bus ports and entries.
- `sch.place.text`, `sch.place.directive {name, value}` (stored as text `#name=value`, documentation only for now), and `sch.set_property {sheet, id, name, value}` for generic edits (the error lists what each item type accepts).
- `sch.set_param` with `MPN`, `Manufacturer` or `Value` (any case) reaches the BOM.
