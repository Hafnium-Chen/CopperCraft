# Benchmarks

`scripts/bench/bench.py` times CopperCraft on large designs. Each phase runs in its own
`coppercraft-cli` process under `/usr/bin/time`, so every row has its own wall time and peak memory.
Phases: import an Altium project and save it, open, netlist, ERC, schematic PDF, DRC and Gerbers.
`--edits` also runs long edit scripts on a synthetic schematic (`gen_schematic.py`) at 1 to 16
sheets, which shows how the cost of an edit, undo snapshot included, grows with the design.

```sh
python3 scripts/bench/bench.py --cli path/to/release/coppercraft-cli [--edits] project.PrjPcb ...
```

Use a release build. A phase that takes more than 300 s is reported as a timeout.

## Projects

Open-hardware Altium projects, used with thanks to their authors. They stay outside the repo:
nothing from them, converted or not, is committed. Only their names, sources, commits and licences
are recorded here.

| Project | Authors | Source | Commit | Licence | Sheets | Copper layers | Project file | Cache name |
|---|---|---|---|---|---|---|---|---|
| AFC v3.1 (AMC FMC Carrier) | LNLS and Warsaw University of Technology | [https://github.com/lnls-dig/afc-hw](https://github.com/lnls-dig/afc-hw) | `8946039f` | [CERN-OHL v1.1](https://github.com/lnls-dig/afc-hw/blob/8946039f1b7c5e5a9324316df3dfafda3a873482/LICENSE.txt) | 38 | 12 | `circuit_board/AMC_FMC_Carrier.PrjPcb` | `afc-v3` |
| AFC v4, DUNE variant | University of Bristol HEP, after the AFC by LNLS and Warsaw University of Technology | [https://github.com/uob-hep-cad/DUNE-Variant-AMC-FMC-Carrier-AFC](https://github.com/uob-hep-cad/DUNE-Variant-AMC-FMC-Carrier-AFC) | `183a8efe` | [CERN-OHL v1.1](https://github.com/uob-hep-cad/DUNE-Variant-AMC-FMC-Carrier-AFC/blob/183a8efeef0109269c56410594a01636b5fbf63c/LICENSE.txt) | 42 | 12 | `circuit_board/AMC_FMC_Carrier v4.PrjPcb` | `afc-v4-dune` |
| LimeSDR-PCIe v1.3 | Lime Microsystems | [https://github.com/myriadrf/LimeSDR-PCIe](https://github.com/myriadrf/LimeSDR-PCIe) | `b0b70191` | [CC-BY 3.0](https://github.com/myriadrf/LimeSDR-PCIe/blob/b0b70191b52c477b37b69770c12d45d5bb7047e3/hardware/COPYING) | 16 | 12 | `hardware/1v3/EDA/LimeSDR-PCIe_1v3.PrjPcb` | `limesdr-pcie` |
| LimeSDR-QPCIe v1.2 | Lime Microsystems | [https://github.com/myriadrf/LimeSDR-QPCIe](https://github.com/myriadrf/LimeSDR-QPCIe) | `b956ed9b` | [CC-BY 3.0, licence stated in README](https://github.com/myriadrf/LimeSDR-QPCIe/blob/b956ed9b38742895941aad578ae080a9f8116a9d/README.md) | 29 | 14 | `hardware/1v2/LimeSDR-QPCIe_1v2.PrjPcb` | `limesdr-qpcie` |
| LimeSDR-USB v1.4 | Lime Microsystems | [https://github.com/myriadrf/LimeSDR-USB](https://github.com/myriadrf/LimeSDR-USB) | `c6ea7cea` | [CC-BY 3.0, licence stated in README](https://github.com/myriadrf/LimeSDR-USB/blob/c6ea7cea27b90e94625b8e49b71ee2a10a5345bb/README.md) | 15 | 12 | `hardware/plug/1v4/LimeSDR-USB_1v4.PrjPcb` | `limesdr-usb` |

Sheet counts are the `.SchDoc` files in each project folder. The two LimeSDR boards marked
"licence stated in README" have no licence file; their README gives CC-BY 3.0.

The AFC boards are the large hierarchical schematics (AFC v3.1: 1,485 schematic parts, 1,343 nets).
LimeSDR-PCIe is the dense board: 831 parts, 15,994 tracks, 1,751 vias and 32 pours.

To fetch them (about 620 MB in all), into `~/.cache/coppercraft-bench` or `$COPPERCRAFT_BENCH`:

```sh
scripts/bench/fetch.sh               # all five
scripts/bench/fetch.sh afc-v3        # one, by cache name
```

Each is a shallow, blobless fetch of the pinned commit with only the project folder checked out,
less Altium's generated `Project Outputs`. Sizes on disk: afc-v3 112 MB, afc-v4-dune 131 MB,
limesdr-pcie 95 MB, limesdr-qpcie 185 MB, limesdr-usb 97 MB.

## Results

Apple M1 Max, release builds. "minus open" is the phase time less the time to open the project.

Before is origin/main at `cd91976`. After is with the undo sharing and DRC changes from the same
merge request.

| design | phase | before s | after s | after minus open s | after peak MB |
|---|---|---|---|---|---|
| AFC | import Altium + save | 27.5 | 30.6 | | 4,952 |
| AFC | open | 0.40 | 0.50 | | 278 |
| AFC | netlist | 0.52 | 0.68 | 0.18 | 290 |
| AFC | ERC | 0.70 | 0.82 | 0.32 | 303 |
| AFC | schematic PDF | 0.72 | 0.90 | 0.40 | 302 |
| AFC | DRC | over 300 | 193.8 | 193.3 | 1,820 |
| AFC | Gerbers | 2.22 | 2.11 | 1.61 | 455 |
| LimeSDR | import Altium + save | 0.72 | 0.69 | | 167 |
| LimeSDR | open | 0.11 | 0.11 | | 94 |
| LimeSDR | netlist | 0.14 | 0.14 | 0.03 | 100 |
| LimeSDR | ERC | 0.19 | 0.19 | 0.08 | 107 |
| LimeSDR | schematic PDF | 0.20 | 0.20 | 0.09 | 105 |
| LimeSDR | DRC | 38.9 | 8.8 | 8.7 | 604 |
| LimeSDR | Gerbers | 0.66 | 0.76 | 0.65 | 150 |

The small differences outside DRC are run-to-run noise.

The DRC reports the same violations as before: 10,532 on LimeSDR and 17,376 on AFC. One LimeSDR
marker moved by 2 µm, to a different point of a pair whose closest points tie.

The other three boards, after only:

| design | phase | after s | after minus open s | after peak MB |
|---|---|---|---|---|
| AFC v4 DUNE | import Altium + save | 26.0 | | 4,106 |
| AFC v4 DUNE | open | 0.46 | | 302 |
| AFC v4 DUNE | netlist | 0.61 | 0.15 | 316 |
| AFC v4 DUNE | ERC | 0.80 | 0.34 | 326 |
| AFC v4 DUNE | schematic PDF | 0.79 | 0.33 | 327 |
| AFC v4 DUNE | DRC | 201.6 | 201.1 | 2,352 |
| AFC v4 DUNE | Gerbers | 2.29 | 1.83 | 481 |
| LimeSDR-QPCIe | import Altium + save | 1.77 | | 354 |
| LimeSDR-QPCIe | open | 0.29 | | 201 |
| LimeSDR-QPCIe | netlist | 0.45 | 0.16 | 213 |
| LimeSDR-QPCIe | ERC | 0.68 | 0.39 | 224 |
| LimeSDR-QPCIe | schematic PDF | 0.61 | 0.32 | 212 |
| LimeSDR-QPCIe | DRC | 42.6 | 42.3 | 1,190 |
| LimeSDR-QPCIe | Gerbers | 3.64 | 3.35 | 331 |
| LimeSDR-USB | import Altium + save | 0.65 | | 171 |
| LimeSDR-USB | open | 0.13 | | 101 |
| LimeSDR-USB | netlist | 0.17 | 0.04 | 105 |
| LimeSDR-USB | ERC | 0.23 | 0.10 | 110 |
| LimeSDR-USB | schematic PDF | 0.25 | 0.12 | 109 |
| LimeSDR-USB | DRC | 11.4 | 11.3 | 689 |
| LimeSDR-USB | Gerbers | 0.72 | 0.59 | 172 |

Edit scripts on the synthetic schematic (60 ports and 240 resistors a sheet, one script per row):

| sheets | edit steps | before s / peak MB | after s / peak MB |
|---|---|---|---|
| 1 | 1,384 | 1.61 / 84 | 1.48 / 29 |
| 2 | 2,766 | 0.83 / 174 | 0.30 / 34 |
| 4 | 5,530 | 2.88 / 318 | 0.60 / 44 |
| 8 | 11,058 | 10.77 / 600 | 1.24 / 64 |
| 16 | 22,114 | 53.21 / 1,252 | 2.61 / 105 |

Each table's first row includes a cold start.

## Schematic editing

`scripts/bench/sch_bench.py` picks each converted project's busiest sheet and runs compile, ERC,
drags, undo and redo, wires, select all, Find Similar, select connection and save through
`coppercraft-cli run --timing`, printing the median and worst time of each step:

```sh
python3 scripts/bench/sch_bench.py --cli target/release/coppercraft-cli <project.ccprj>...
```

For the editor, `COPPERCRAFT_FPS=200 COPPERCRAFT_FPS_MODE=pan|select|drag|tabs COPPERCRAFT_DOC=<sheet>`
times frames on a sheet, and `COPPERCRAFT_PANELS` opens panels for the run (for example
`view.panel.navigator`). `COPPERCRAFT_TIMING=1` adds the import phases (SchDoc and PcbDoc read and
map) to a conversion.

Release build, M1 Max, busiest sheet, median of 5 runs (ms):

| project (sheet, items) | compile | ERC | Navigator open, frame | pan frame |
|---|---|---|---|---|
| AFC v3 (FMC_connector, 1665) | 19 | 51 | | 7.2 |
| AFC v4 (FPGA_MGT, 1735) | 19 | 51 | 9-11 | 6.3 |
| LimeSDR QPCIe (16_FPGA_pwr_banks, 925) | 11 | 39 | | 3.6 |
| LimeSDR USB (10_FPGA_misc, 1060) | 5 | 17 | | 3.7 |
| LimeSDR PCIe (12_DDR2, 731) | 4 | 15 | | 3.3 |

Edits on these sheets (drag with rubber-banding, undo, redo, place wire, select all, Find
Similar) take under 3 ms each; select connection up to 8 ms.

## Known slow spots

- **AFC import (30 s, 5 GB):** most of the time and memory goes to filling the internal planes
  when the board is imported (`coppercraft_pour::repour` in a polygon union).
- **AFC DRC (194 s):** most of it is meshing the STEP models for 3D component clearance. The models
  are now read in parallel, but a run in a fresh process still meshes every model. Clearance
  pairs take most of the rest.
