# CopperCraft

CopperCraft is a schematic and PCB editor written in Rust, built so that people and AI agents can design circuit boards with the same tools.

- **For people:** a modern desktop editor that works the way Altium users expect: the same menus, panels and shortcut chords (`P,W` places a wire, `P,T` routes, `D,U` updates the PCB), with our own look.
- **For agents:** every action in the app is a named command with JSON parameters. The CLI and the MCP server run the same commands headless, so an agent can build a board from a written spec, check it, and produce fab files without ever opening a window.
- **For teams:** every design file is plain text with one object per line, so projects live in git, diff cleanly and merge. Every save can be a revision; the app compares any two and git merges them object by object.

CopperCraft opens Altium Designer files (SchDoc, PcbDoc, SchLib), exports KiCad projects, and writes Gerber X2, Excellon drill, BOM and pick-and-place files.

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
cargo run --release -p coppercraft
```

The Home page opens an example board or starts a new project. **Help > Getting Started** walks through a whole board, naming the menu and keys for each step:

1. **File > New > Project** (`F,N,P`), then place parts with **Place > Part** (`P,P`) and wire them with **Place > Wire** (`P,W`).
2. **Design > Update PCB Document** (`D,U`) puts the footprints beside the board.
3. On the board tab: **Design > Board Shape > Define from Rectangle**, drag the parts inside, route with **Route > Interactive Routing** (`P,T`) and pour copper with **Place > Polygon Pour** (`P,G`).
4. **Tools > Design Rule Check** (`T,D,R`), then **File > Fabrication Outputs > Gerber Files** writes the fab zip, BOM and pick and place into `Project Outputs`.

Right-drag pans and the wheel zooms. Ctrl+Z undoes and **Edit > Undo History** lists every step. **Project > Show Differences** shows what changed since the last revision.

## Files

One text file per thing, named like their Altium counterparts:

| File | What it is | Altium equivalent |
|---|---|---|
| `.ccprj` | project: documents, variants, parameters | `.PrjPcb` |
| `.ccsch` | schematic sheet | `.SchDoc` |
| `.ccpcb` | board | `.PcbDoc` |
| `.cclib` | a library in one file: parts (MPN, parameters) with their shared symbols and footprints | (no equivalent) |
| `.ccoutjob` | output job: Gerber, drill, BOM, pick-and-place | `.OutJob` |
| `.ccrules` | design rules | `.RUL` |

Each document is a header line followed by one JSON line per object, sorted by a stable id, so moving a part changes one line.

Libraries are not Altium-style. A component is one line of a `.cclib` library file created from its manufacturer part number, a library is one file in git, and you find parts by searching, not browsing.

## Workspace

| Crate | Purpose |
|---|---|
| `coppercraft-geom` | integer nanometre geometry, Y up |
| `coppercraft-model` | the design model and native files |
| `coppercraft-engine` | the session: every change is an undoable command |
| `coppercraft-connect` | schematic connectivity and netlists |
| `coppercraft-parts` | `.cclib` libraries and the built-in starter parts |
| `coppercraft-drc` | design rule check |
| `coppercraft-rules` | Altium-compatible design rules and scope queries |
| `coppercraft-pour` | copper pours |
| `coppercraft-gerber` | Gerber X2, Excellon drill, Gerber job file |
| `coppercraft-outjob` | output jobs, BOM, pick-and-place |
| `coppercraft-altium` | Altium SchDoc/SchLib/PcbDoc reading and writing |
| `coppercraft-kicad` | KiCad project export |
| `coppercraft-mcp` | MCP server for agents |
| `coppercraft-keymap` | Altium-style shortcut chords |
| `apps/coppercraft` | desktop app |
| `apps/coppercraft-cli` | command line |

The GUI uses the open-source UI crates from [SolidCraft](https://github.com/tangency-labs/solidcraft) as a pinned git dependency.

## Status

Working: from-scratch schematic and PCB through commands or the app, netlists, update PCB from schematic, interactive placement and routing, copper pour, DRC, Gerber/drill/BOM/pick-and-place output jobs, text project files, git revisions with visual compare and merge, autosave and crash recovery, Altium file reading, KiCad export, the MCP server.

Next: push-and-shove routing, symbol and footprint editors, Altium write-back, 3D.

## License

GPL-3.0-or-later. Altium and Altium Designer are trademarks of Altium Limited; CopperCraft is not affiliated with or endorsed by Altium. KiCad is a trademark of the KiCad project.
