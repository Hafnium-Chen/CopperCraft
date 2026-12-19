# Coppercraft

Coppercraft is a schematic and PCB editor written in Rust, built so that people and AI agents can design circuit boards with the same tools.

- **For people:** a modern desktop editor that works the way Altium users expect: the same menus, panels and shortcut chords (`P,W` places a wire, `P,T` routes, `D,U` updates the PCB), with our own look.
- **For agents:** every action in the app is a named command with JSON parameters. The CLI and the MCP server run the same commands headless, so an agent can build a board from a written spec, check it, and produce fab files without ever opening a window.
- **For teams:** every design file is plain text with one object per line, so projects live in git, diff cleanly and merge. Revisions, diffs and merges are being built into the app.

Coppercraft opens Altium Designer files (SchDoc, PcbDoc, SchLib), exports KiCad projects, and writes Gerber X2, Excellon drill, BOM and pick-and-place files.

> Status: early and moving fast. Things marked **Soon** in the app are not built yet. See [Status](#status).

## Build a board without knowing how

```sh
cargo build --release
# Build the example LED board from a 35-step command script, check it, and make fab files
./target/release/coppercraft-cli run examples/led-board/design.json --save led/LED.ccprj
./target/release/coppercraft-cli do pcb.drc --open led/LED.ccprj
./target/release/coppercraft-cli do outjob.run '{"dir": "Project Outputs"}' --open led/LED.ccprj
```

That gives you a zipped Gerber and drill pack plus a BOM and pick-and-place CSV. The script is just a list of commands:

```json
{"command": "sch.place.part", "params": {"part": "RES-0603", "at": ["1000mil", "500mil"], "value": "1k"}},
{"command": "sch.connect",    "params": {"from": "R1.2", "to": "D1.2"}},
{"command": "pcb.route",      "params": {"from": "R1.2", "to": "D1.2", "width": "0.25mm"}}
```

List every command with an example: `coppercraft-cli commands --json`.

### Use it from an AI agent

```sh
claude mcp add coppercraft -s project -- /path/to/coppercraft-cli mcp
```

The MCP server exposes every command as a tool, plus `screenshot` (a PNG of any sheet or board) and `skill_reference` (workflow guides). Agents get structured results and refusals that say how to fix the problem, for example `R1.1 is on VIN and D1.1 is on GND`.

## The desktop app

```sh
cargo run --release -p coppercraft -- examples/led-board/design.json
```

Projects panel on the left, Components and Properties on the right, Messages at the bottom, layer tabs under the board, and an Active Bar over the canvas. Right-drag pans, the wheel zooms. Place parts from the Components panel, draw wires with `P,W`, route with `P,T`, run DRC, and run the Output Job.

## Files

One text file per thing, named like their Altium counterparts:

| File | What it is | Altium equivalent |
|---|---|---|
| `.ccprj` | project: documents, variants, parameters | `.PrjPcb` |
| `.ccsch` | schematic sheet | `.SchDoc` |
| `.ccpcb` | board | `.PcbDoc` |
| `.ccschlib` / `.ccpcblib` | shared symbols / footprints | `.SchLib` / `.PcbLib` |
| `.ccpart` | one component: MPN, parameters, symbol, footprint | (no equivalent) |
| `.ccoutjob` | output job: Gerber, drill, BOM, pick-and-place | `.OutJob` |
| `.ccrules` | design rules | `.RUL` |

Each document is a header line followed by one JSON line per object, sorted by a stable id, so moving a part changes one line.

Libraries are not Altium-style. A component is one `.ccpart` file created from its manufacturer part number, libraries are folders in git, and you find parts by searching, not browsing.

## Workspace

| Crate | Purpose |
|---|---|
| `cf-geom` | integer nanometre geometry, Y up |
| `cf-model` | the design model and native files |
| `cf-engine` | the session: every change is an undoable command |
| `cf-connect` | schematic connectivity and netlists |
| `cf-parts` | `.ccpart` components and the built-in starter library |
| `cf-drc` | design rule check |
| `cf-rules` | Altium-compatible design rules and scope queries |
| `cf-pour` | copper pours |
| `cf-gerber` | Gerber X2, Excellon drill, Gerber job file |
| `cf-outjob` | output jobs, BOM, pick-and-place |
| `cf-altium` | Altium SchDoc/SchLib/PcbDoc reading and writing |
| `cf-kicad` | KiCad project export |
| `cf-mcp` | MCP server for agents |
| `cf-keymap` | Altium-style shortcut chords |
| `apps/coppercraft` | desktop app |
| `apps/coppercraft-cli` | command line |

The GUI uses the open-source UI crates from [SolidCraft](https://github.com/tangency-labs/solidcraft) as a pinned git dependency.

## Status

Working: from-scratch schematic and PCB through commands or the app, netlists, update PCB from schematic, interactive placement and routing, DRC, Gerber/drill/BOM/pick-and-place output jobs, Altium file reading (byte-identical round trip of the records), KiCad export.

In progress: text project files, design rules, copper pour, dragging with connected tracks, MCP server.

Next: git revisions in the app, agent skills and a fab-readiness check, Altium import into the model, push-and-shove routing, symbol and footprint editors, Altium write-back, 3D.

## License

GPL-3.0-or-later. Altium and Altium Designer are trademarks of Altium Limited; Coppercraft is not affiliated with or endorsed by Altium. KiCad is a trademark of the KiCad project.
