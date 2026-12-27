![CopperCraft](docs/images/header.svg)

# CopperCraft

**A schematic and PCB editor, written in Rust, that people and AI agents use with the same tools.**

[Quick start](#quick-start) · [Use it from an AI agent](#use-it-from-an-ai-agent) · [Desktop app](#the-desktop-app) · [What works today](#what-works-today) · [Contributing](CONTRIBUTING.md)

- **For people:** a desktop editor with the menus, panels and shortcut chords Altium users know. `P,W` places a wire, `P,T` routes, `D,U` updates the PCB.
- **For agents:** everything that changes a design is a named command with JSON parameters. An agent can build a board from a written spec, check it and make the fab files without opening a window.
- **For teams:** design files are plain text with one object per line, so they diff cleanly and merge in git.

![The USB hub example's schematic](docs/images/schematic.webp)

![The USB hub example open in the PCB editor](docs/images/board.webp)

This four-layer USB hub is one of the [examples](examples). It is built from start to finish by a [585-step command script](examples/usb-hub/design.json) and passes the design rule check with no problems. Here it is in 3D, drawn without a window:

![The USB hub example in 3D](docs/images/board-3d.webp)

> [!NOTE]
> CopperCraft is early and moving fast. Check your fab files before you order. Features that are not built yet have a **Soon** badge in beta builds; a release leaves them out.

## Quick start

You need a recent stable [Rust](https://rustup.rs). The first build takes a while.

```sh
cargo build --release

# Build the LED board example from a 35-step script
./target/release/coppercraft-cli run examples/led-board/design.json --save led/LED.ccprj

# Check it against the design rules
./target/release/coppercraft-cli do pcb.drc --open led/LED.ccprj

# Make the fab files
./target/release/coppercraft-cli do outjob.run '{"dir": "Project Outputs"}' --open led/LED.ccprj
```

`led/Project Outputs` now holds a zip of Gerber and drill files, a BOM, a pick-and-place file and a schematic PDF.

A script is a list of commands. This one places a resistor and an LED, wires them together, then routes the track on a new board:

```json
[
  {"command": "sch.sheet.add", "params": {"name": "Main"}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "value": "1k"}},
  {"command": "sch.place.part", "params": {"sheet": 0, "part": "LED-0603", "at": ["2000mil", "1000mil"]}},
  {"command": "sch.tools.annotate", "params": {}},
  {"command": "sch.connect", "params": {"from": "R1.2", "to": "D1.2"}},
  {"command": "pcb.board.add", "params": {"name": "Main"}},
  {"command": "pcb.outline.rect", "params": {"a": [0, 0], "b": ["20mm", "10mm"]}},
  {"command": "pcb.update_from_schematic", "params": {}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "R1", "at": ["5mm", "5mm"]}},
  {"command": "pcb.component.place", "params": {"board": 0, "designator": "D1", "at": ["15mm", "5mm"], "rotation": 180}},
  {"command": "pcb.route", "params": {"from": "R1.2", "to": "D1.2", "width": "0.25mm"}}
]
```

`coppercraft-cli commands --json` lists every command (more than 400) with an example.

## Use it from an AI agent

Add the MCP server to Claude Code, using the full path to your build:

```sh
claude mcp add coppercraft -s project -- /path/to/coppercraft-cli mcp
```

Then describe the board you want. The agent gets:

- **Every command as a tool**, or five core tools with `mcp --core`.
- **`screenshot`**: a picture of any sheet or board, in 2D or 3D.
- **Checks as data**: ERC and DRC results as JSON.
- **Errors that name the problem**, such as `R1.1 is on VIN and D1.1 is on GND`. A failed command changes nothing.
- **`skill_reference`**: guides to the workflow and units, with a worked example, and the rules for schematics, boards, symbols, footprints and libraries.

To watch the agent work in the open app, and undo what it does, use `mcp --attach`.

Or work with it inside the app: **View > Panels > Agents** talks to the Claude Code already installed and signed in on your
computer. It sees the open document and selection, asks before it changes anything (you can change that), and everything it
does for one request undoes as one step. The conversation, with the design data the agent reads, goes to your Claude Code provider.

## The desktop app

```sh
cargo run --release -p coppercraft
```

Open an example from the Home page, or start a project:

| Step | Menu | Keys |
|---|---|---|
| Start a project | File > New > Project | `F,N,P` |
| Place parts | Place > Part | `P,P` |
| Wire them | Place > Wire | `P,W` |
| Send the design to the board | Design > Update PCB Document | `D,U` |
| Draw the board shape | Design > Board Shape > Define from Rectangle | `D,B,D` |
| Route | Route > Interactive Routing | `P,T` |
| Pour copper | Place > Polygon Pour | `P,G` |
| Check | Tools > Design Rule Check | `T,D,R` |

Press the keys one after another. [Getting started](docs/getting-started.md) covers each step through to the fab files.

## What works today

| Area | What you can do |
|---|---|
| **Schematic** | Multi-sheet and hierarchical designs, buses and harnesses, directives, ERC, variants |
| **PCB** | Walkaround and push-and-shove routing, differential pairs, length tuning, copper pours, impedance profiles, design rules and DRC, panels |
| **3D** | View the assembled board, export STEP |
| **Parts** | Built-in starter library, symbol and footprint editing, footprint generators, Altium and KiCad library import, supplier search |
| **Outputs** | Gerber X2, Excellon drill, IPC-2581, BOM, pick-and-place, PDF, reusable output jobs |
| **Altium** | Import projects, schematics and boards; write supported edits back to the original files |
| **KiCad** | Export a project for KiCad 10 |
| **Revisions** | Built-in git history, visual compare, object-level merge, push and pull |

Known limits:

- STEP export uses simple bodies for parts, not their own 3D models.
- Parts not checked against the manufacturer's datasheet are flagged as unverified, or as reference-checked if they were only compared with KiCad's library. Check both kinds before you order.

The [roadmap](docs/roadmap.md) says what comes next, and [benchmarks](docs/benchmarks.md) covers speed on large designs.

## Files

| File | What it holds | Altium equivalent |
|---|---|---|
| `.ccprj` | Project: documents, variants, parameters | `.PrjPcb` |
| `.ccsch` | Schematic sheet | `.SchDoc` |
| `.ccpcb` | Board | `.PcbDoc` |
| `.cclib` | Library: parts with their symbols and footprints | None |
| `.ccoutjob` | Output job | `.OutJob` |
| `.ccrules` | Design rules | `.RUL` |

Schematics and boards have a header line, then one line of JSON per object, sorted by a stable id. Moving a part changes one line.

Libraries are the one place CopperCraft does not follow Altium. A library is one text file in git, and you find parts by searching, for example by manufacturer part number.

## Contributing

Start with [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md), which apply to people and agents alike. The [agent workflow](docs/agent-workflow.md) covers branches, reviews and checks.

<details>
<summary>What each crate does</summary>

| Crate | Purpose |
|---|---|
| `apps/coppercraft` | Desktop app |
| `apps/coppercraft-cli` | Command line |
| `coppercraft-engine` | The session: every change is an undoable command |
| `coppercraft-model` | Design model and native files |
| `coppercraft-geom` | Integer nanometre geometry |
| `coppercraft-connect` | Schematic connectivity and netlists |
| `coppercraft-parts` | Libraries and the starter parts |
| `coppercraft-rules` | Design rules and scope queries |
| `coppercraft-drc` | Design rule check |
| `coppercraft-route` | Interactive routing |
| `coppercraft-pour` | Copper pours |
| `coppercraft-render` | PNG and PDF drawings without a window |
| `coppercraft-3d` | 3D board view |
| `coppercraft-models` | STEP models for parts |
| `coppercraft-shapes` | Board objects as exact copper shapes, board text and fonts: what the Gerbers, DRC, pours and views share |
| `coppercraft-gerber` | Gerber X2 and Excellon drill |
| `coppercraft-outjob` | Output jobs, BOM, pick-and-place |
| `coppercraft-altium` | Altium file reading and writing |
| `coppercraft-altium-import` | Altium designs into the native model |
| `coppercraft-kicad` | KiCad project export |
| `coppercraft-vcs` | Git revisions and object-level diffs |
| `coppercraft-mcp` | MCP server for agents |
| `coppercraft-agent` | The Agents panel's connection to the installed agent, and what it may do |
| `coppercraft-keymap` | Shortcut chords |
| `coppercraft-update` | Update channels, and updates for the packaged Mac and Windows apps |

</details>

The app uses the open-source UI crates from [SolidCraft](https://github.com/tangency-labs/solidcraft).

## License

CopperCraft is free and open source under the [GNU General Public License, version 3 or later](LICENSE). You can use it for any work, paid work included. The designs you make with it are yours: [COPYRIGHT](COPYRIGHT) says so. If you pass on a changed version of CopperCraft, you must share its source under the same licence, and [give it your own name](TRADEMARKS.md).

The software and fonts it is built with keep their own licences. Each installer has them in `THIRD-PARTY.txt`.

Altium and Altium Designer are trademarks of Altium Limited. CopperCraft is not affiliated with or endorsed by Altium. KiCad is a trademark of the KiCad project.
