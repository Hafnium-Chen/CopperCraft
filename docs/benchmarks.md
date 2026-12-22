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

Open-hardware Altium projects with licences that allow redistribution. They stay outside the repo.
Only their names, commits and licences are recorded here.

| Project | Repository | Commit | Licence | Sheets | Copper layers | Project file |
|---|---|---|---|---|---|---|
| AFC v3.1 (AMC FMC Carrier) | github.com/lnls-dig/afc-hw | `8946039f1b7c5e5a9324316df3dfafda3a873482` | CERN-OHL v1.1 | 37 | 12 | `circuit_board/AMC_FMC_Carrier.PrjPcb` |
| LimeSDR-PCIe v1.3 | github.com/myriadrf/LimeSDR-PCIe | `b0b70191b52c477b37b69770c12d45d5bb7047e3` | CC-BY 3.0 | 16 | 12 | `hardware/1v3/EDA/LimeSDR-PCIe_1v3.PrjPcb` |

AFC is the large hierarchical schematic: 1,485 schematic parts and 1,343 nets. Its board has
34,300 tracks, 4,651 vias and 134 pours. LimeSDR is the dense board: 831 parts, 15,994 tracks,
1,751 vias and 32 pours.

To fetch one:

```sh
git init afc-hw && cd afc-hw
git fetch --depth 1 https://github.com/lnls-dig/afc-hw 8946039f1b7c5e5a9324316df3dfafda3a873482
git checkout FETCH_HEAD
```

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

Edit scripts on the synthetic schematic (60 ports and 240 resistors a sheet, one script per row):

| sheets | edit steps | before s / peak MB | after s / peak MB |
|---|---|---|---|
| 1 | 1,384 | 1.61 / 84 | 1.48 / 29 |
| 2 | 2,766 | 0.83 / 174 | 0.30 / 34 |
| 4 | 5,530 | 2.88 / 318 | 0.60 / 44 |
| 8 | 11,058 | 10.77 / 600 | 1.24 / 64 |
| 16 | 22,114 | 53.21 / 1,252 | 2.61 / 105 |

Each table's first row includes a cold start.

## Known slow spots

- **AFC import (30 s, 5 GB):** most of the time and memory goes to filling the internal planes
  when the board is imported (`coppercraft_pour::repour` in a polygon union).
- **AFC DRC (194 s):** most of it is meshing the STEP models for 3D component clearance. The models
  are now read in parallel, but a run in a fresh process still meshes every model. Clearance
  pairs take most of the rest.
