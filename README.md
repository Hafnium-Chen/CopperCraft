<p align="center">
  <img src="images/banner.png" alt="CopperCraft, with the AFC v4 board open in 3D" width="100%">
</p>

<h1 align="center">CopperCraft™</h1>

<p align="center">
  <b>The free PCB editor for complex boards.</b><br>
  Schematics, routing, rule checks, 3D and fab files in one app. Written in Rust, for Windows, Mac and Linux.
</p>

<p align="center">
  <a href="https://coppercraft.app/?from=github">Website</a> ·
  <a href="https://coppercraft.app/features/?from=github">Features</a> ·
  <a href="https://coppercraft.app/boards/?from=github">Boards</a> ·
  <a href="https://coppercraft.app/why/?from=github">Why</a> ·
  <a href="https://coppercraft.app/roadmap/?from=github">Roadmap</a> ·
  <a href="CONTRIBUTING.md">Help out</a>
</p>

> [!NOTE]
> **The source code is here.** You can [build it](#build-it) on Windows, Mac and Linux today. Installers for the open alpha are coming soon.
> Watch this repository to hear about them: **Watch > Custom > Releases**.

## Built for big boards

![Kasli, top copper, drawn by CopperCraft](images/kasli.webp)

Kasli controls the electronics in quantum physics labs. It has 788 parts and 29,059 tracks on 6 layers. LimeSDR-USB, a 12-layer radio board, imports in under a second.

## See it work

| Route | Look at it in 3D |
|:---:|:---:|
| <img src="images/route.webp" alt="A track being routed around a flash chip" width="420"> | <img src="images/flip.webp" alt="A Pixhawk flight controller turning over in 3D" width="420"> |
| **Pour and stitch** | **Make a panel** |
| <img src="images/stitch.webp" alt="A chip on a ground pour, with a grid of vias around it" width="420"> | <img src="images/panel.webp" alt="Six Pixhawk boards in one panel with rails" width="420"> |

## Bring your projects with you

| | |
|---|---|
| **Import** | Altium projects, schematics, boards and libraries. KiCad symbol and footprint libraries, with KiCad projects coming soon |
| **Export** | A KiCad 10 project. An Altium project, or supported edits back into an imported one |
| **Fab files** | Gerber X2, Excellon drill, IPC-2581 |
| **Assembly** | BOM, pick and place, PDF, STEP |

Exports go to a new folder, so your originals stay as they were.

## Build it

You need [Rust](https://rustup.rs) 1.95 or later, and git. The first build takes a while.

**Mac.** Install the Xcode command line tools first: `xcode-select --install`.

**Linux** (Debian and Ubuntu). Install the libraries first:

```sh
sudo apt-get install build-essential cmake pkg-config libdbus-1-dev libfontconfig1-dev libudev-dev libx11-dev libxkbcommon-dev poppler-utils
```

**Windows.** Install the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++" first.

Then, on all three:

```sh
git clone https://github.com/Impedance-Works/CopperCraft
cd CopperCraft
cargo run --release -p coppercraft
```

Open an example from the Home page, or follow [Getting started](docs/getting-started.md) from an empty project to fab files. `NO_INSTALL=1 scripts/bundle-macos.sh` makes a Mac app in `target/`.

## Scripts and agents

Every command that changes a design can also run from a script. You can check a board and make its fab files without opening a window:

```sh
cargo build --release -p coppercraft-cli

# Build the LED board example from a script
./target/release/coppercraft-cli run examples/led-board/design.json --save led/LED.ccprj

# Check it against the design rules
./target/release/coppercraft-cli do pcb.drc --open led/LED.ccprj

# Make the fab files
./target/release/coppercraft-cli do outjob.run '{"dir": "Project Outputs"}' --open led/LED.ccprj
```

`coppercraft-cli commands --json` lists every command with an example. `coppercraft-cli mcp` is an MCP server, so an agent can use the same commands. To add it to Claude Code:

```sh
claude mcp add coppercraft -s project -- /path/to/coppercraft-cli mcp
```

If you use Claude Code, the Agents panel can work on the open design with you. By default it asks before it changes anything, and one undo takes back everything it did for a request. Your design data goes to your Claude Code provider when you use it. You do not need it to use CopperCraft.

## Files

| File | What it holds | Similar file in Altium |
|---|---|---|
| `.ccprj` | Project: documents, variants, parameters | `.PrjPcb` |
| `.ccsch` | Schematic sheet | `.SchDoc` |
| `.ccpcb` | Board | `.PcbDoc` |
| `.cclib` | Library: parts with their symbols and footprints | None |
| `.ccoutjob` | Output job | `.OutJob` |
| `.ccrules` | Design rules | `.RUL` |

Schematics and boards have a header line, then one line of JSON per object, sorted by a stable id. Moving a part changes one line.

A library is one text file in git, and you find parts by searching, for example by manufacturer part number.

## Help build it

- **Try a finished board**, and tell us what broke.
- **Tell us what you need** in an [issue](../../issues/new/choose).
- **Read the code.** Code contributions open once the contributor agreement is ready.

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. [AGENTS.md](AGENTS.md) has the rules the code follows, and [benchmarks](docs/benchmarks.md) covers speed on large designs. A way to donate is coming soon. The [roadmap](https://coppercraft.app/roadmap/?from=github) shows what comes next and how we will fund it.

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

## Licence

CopperCraft is free and open source under the [GNU General Public License, version 3 or later](LICENSE). You can use it for any work, paid work included. The boards you design with it are yours: [COPYRIGHT](COPYRIGHT) says so. If you pass on a changed version of CopperCraft, you must share its source under the same licence, and [give it your own name](TRADEMARKS.md).

The software and fonts it is built with keep their own licences. `scripts/third_party.py` collects them for an installer.

## Credits

CopperCraft is inspired by [SolidCraft](https://github.com/tangency-labs/solidcraft), an open-source 3D CAD app in Rust, and builds on its code for the interface, the 3D view, STEP files and the tools that agents use. Thank you to the people who make it. CopperCraft is a separate project. It is not affiliated with or endorsed by SolidCraft.

The keys of the KiCad keyboard preset come from the source code of [KiCad](https://www.kicad.org), which is under the GNU General Public License, version 3 or later. Thank you to the KiCad developers.

<details>
<summary>Boards in the pictures</summary>

- [AFC v4](https://github.com/uob-hep-cad/DUNE-Variant-AMC-FMC-Carrier-AFC) by Warsaw University of Technology and LNLS, in a variant by the University of Bristol. CERN OHL v1.1.
- [Kasli](https://github.com/sinara-hw/Kasli) by the Sinara project. CERN OHL v1.2.
- [LimeSDR-PCIe](https://github.com/myriadrf/LimeSDR-PCIe) by Lime Microsystems, in the routing clip, with copper pours removed. [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
- [Pixhawk FMUv3](https://github.com/PX4/Hardware) by the PX4 project, in the 3D clip and the panel. [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/), and so are our pictures of it.
- The length tuning picture shows a small test board of ours.

</details>

Altium and KiCad are trademarks of their owners, who do not endorse CopperCraft.

Made by [Impedance Works](https://impedance.works/?from=github).
