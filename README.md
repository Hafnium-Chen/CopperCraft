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
> **The open alpha is coming soon.** There are no downloads here yet, but the source code is here and you can [build it](#build-it).
> Watch this repository to hear about the first release: **Watch > Custom > Releases**.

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

## Known limits

This is alpha software. Check the fab files before you order a board.

- KiCad projects do not open yet. That is coming soon. KiCad libraries work today.
- Some edits to imported projects are not exported yet. [See which](https://coppercraft.app/import/?from=github#limits).
- Dragging is slow on boards with 800 parts or more.
- A full rule check took over three minutes on AFC v4, which has 1,716 parts and 48,934 tracks.
- STEP export uses simple bodies for parts.
- Features that are not built yet have a Soon badge in the app.

## Build it

You need [Rust](https://rustup.rs) 1.95 or later, and git. The first build takes a while.

- **Mac:** first run `xcode-select --install`.
- **Windows:** first install the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++".
- **Debian and Ubuntu:** first run `sudo apt-get install build-essential cmake pkg-config libdbus-1-dev libfontconfig1-dev libudev-dev libx11-dev libxkbcommon-dev poppler-utils`.

```sh
git clone https://github.com/Impedance-Works/CopperCraft
cd CopperCraft
cargo run --release -p coppercraft
```

## Scripts and agents

Every command that changes a design can also run from a script. You can check a board and make its fab files without opening a window.

If you use Claude Code, the Agents panel can work on the open design with you. By default it asks before it changes anything, and one undo takes back everything it did for a request. Your design data goes to your Claude Code provider when you use it. You do not need it to use CopperCraft.

## Help build it

- **Try a finished board** when the alpha opens, and tell us what broke.
- **Tell us what you need** in an [issue](../../issues/new/choose).
- **Write some Rust** once the contributor agreement is ready.

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. A way to donate is coming soon. The [roadmap](https://coppercraft.app/roadmap/?from=github) shows what comes next and how we will fund it.

## Licence

CopperCraft is released under the [GNU General Public License](LICENSE), version 3 or later. You can use it for any work, paid work included. The boards you design with it are yours, and so are the files it writes for them. If you pass on a changed version of CopperCraft, you must share its source under the same licence.

## Credits

CopperCraft is inspired by [SolidCraft](https://github.com/tangency-labs/solidcraft), an open-source 3D CAD app in Rust, and builds on its code for the interface, the 3D view, STEP files and the tools that agents use. Thank you to the people who make it. CopperCraft is a separate project. It is not affiliated with or endorsed by SolidCraft.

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
