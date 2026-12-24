# Standard stackups

`stackups.json` holds 389 stackups that 11 fabs publish, and 7 portable ones that we propose (#855). All values were read on 2026-12-24 from the fabs' own pages and PDFs. Only facts (thickness, Dk, copper) are recorded. The app does not read this file yet; the picker is drawn in [docs/mockups/stackups](../mockups/stackups/README.md).

## Fabs

| Fab | Stackups | Copper layers | Board thickness, mm | Source |
|---|---|---|---|---|
| PCBWay | 298 | 4L: 112, 6L: 74, 8L: 49, 10L: 33, 12L: 12, 14L: 6, 16L: 6, 18L: 6 | 0.4 to 2.4 | <https://www.pcbway.com/multi-layer-laminated-structure.html> |
| JLCPCB | 50 | 4L: 27, 6L: 23 | 0.8 to 2 | <https://cart.jlcpcb.com/client/template/placeOrder/impedance.html> <https://jlcpcb.com/impedance> |
| AdvancedPCB (Advanced Circuits) | 7 | 4L: 3, 6L: 2, 8L: 1, 10L: 1 | 0.508 to 1.5748 | <https://www.advancedpcb.com/en-us/resources/stackups/> |
| AISLER | 6 | 4L: 4, 6L: 1, 8L: 1 | 0.8 to 1.6 | <https://community.aisler.net/t/4-layers-0-8mm-35-m-stackup/5460> <https://community.aisler.net/t/4-layers-0-8mm-70-m-stackup/5524> <https://community.aisler.net/t/4-layers-1-6mm-35-m-stackup/5457> <https://community.aisler.net/t/4-layers-1-6mm-70-m-stackup/5523> <https://community.aisler.net/t/6-layers-1-6mm-35-m-stackup/5458> <https://community.aisler.net/t/8-layers-1-6mm-35-m-stackup/5459> |
| Elecrow | 6 | 4L: 6 | 0.6 to 2 | <https://www.elecrow.com/download/Elecrow%204%20layer%20PCB%20stock.pdf> |
| Bittele (7pcb) | 5 | 2L: 1, 4L: 1, 6L: 1, 8L: 1, 10L: 1 | 1.5748 to 1.5748 | <https://www.7pcb.com/Upload_file/Multi-layer-stack-up.pdf> |
| OSH Park | 4 | 2L: 2, 4L: 1, 6L: 1 | 0.8 to 1.6 | <https://docs.oshpark.com/services/four-layer/> <https://docs.oshpark.com/services/six-layer/> <https://docs.oshpark.com/services/two-layer-hhdc/> <https://docs.oshpark.com/services/two-layer/> |
| Multi-CB | 4 | 4L: 2, 6L: 1, 8L: 1 | 1 to 1.7 | <https://www.multi-circuit-boards.eu/fileadmin/pdf/leiterplatten_lagenaufbau/Multi-CB_Definierter_Lagenaufbau_Impedanzen_en.pdf> |
| Bay Area Circuits | 4 | 4L: 2, 6L: 2 | 0.7874 to 1.5748 | <https://bayareacircuits.com/multi-layer-stackups/> |
| NextPCB | 3 | 4L: 3 | 1.6 to 1.6 | <https://www.nextpcb.com/tech-center/pcb-layer-stack-up> |
| CircuitHub | 2 | 2L: 1, 4L: 1 | 1.6 to 1.6 | <https://docs.circuithub.com/board/stackups> |

PCBWay's count is high because every copper weight and thickness is given at three inner copper ratios (70, 50 and 30 %).

## Shape

One stackup per line. Lengths are integer nanometres.

- `rows`: top to bottom. Copper has `oz` and `thickness`; prepreg and core have `thickness`, `basis` (`pressed`, `nominal` or null), `dk`, `dk_ghz`, and sometimes `tol`, `material` and `plies` (glass style, count, thickness, Dk of each). The row's `dk` is null when its plies differ.
- `status`: `default`, `standard`, `paid`, `option`, or null when the fab does not say. At JLCPCB, `paid` comes from the fee in the page's data.
- `check`: `ok` when the plies add up to the total; `incomplete` when a ply has no thickness; otherwise what is wrong.
- `superseded`: from JLCPCB's older page. Do not offer these.
- `portable`: our own builds, with `evidence` (the closest published stackups and the difference for each ply), `impedance` and `dk_assumed`.
- `track_widths`: from CopperCraft's `pcb.impedance.profile`, bare copper, 0.15 mm pair gap, planes as in `track_width_basis`. They are ours, not the fab's. 214 stackups have them; the others miss a Dk.

**null means the fab does not publish the value.** `notes` says so. Nothing is filled in.

## Checks and gaps

- Do not add up as stated: `bayarea-6l-0.8` (31.5 mil, the page says 31.0).
- Incomplete: AdvancedPCB (glass styles without thicknesses), AISLER 2 oz (plies vary with stock), CircuitHub 2-layer (core includes copper).
- Only 7 dielectric rows in the whole file give the frequency of their Dk.
- JLCPCB: the page shows 1.6 mm only. Other thicknesses and 2 oz load through `/api`, which their robots.txt disallows, so they were not read. An older page has 0.8 to 2.0 mm with different Dk (7628: 4.6, now 4.4) and is marked `superseded`.
- Old documents: Bittele's PDF is from 2012 and Elecrow's from 2017.
- AdvancedPCB's 0.093 and 0.125 inch builds and NextPCB's 6 and 8-layer drawings (no thicknesses) are not recorded.
- No usable data: Eurocircuits (only in their configurator), Würth Elektronik (page refused, 403), ALLPCB and PCBPower (redirect), Sierra Circuits (articles only), MacroFab (script only). No Australian fab with a ply table was found.

## The five presets we ship

| Preset | Against the JLCPCB page |
|---|---|
| JLC04161H-7628, JLC04161H-3313 | Every ply matches |
| JLC06161H-2116 | Every ply matches, but the page gives no Dk for 2313 prepreg: our 4.1 is assumed. JLCPCB's own 6-layer default is a 3313 build |
| JLC 2-layer 1.6mm | The page has no 2-layer table, so nothing confirms it |
| Generic 4-layer 1.6mm | Has no source. "Everyday 4-layer" below can replace it |

## Portable set

Dielectrics in mm, top to bottom. Widths in mm; in brackets, the range across the matching fabs that publish a Dk. Inner widths are for L3. Every Dk is assumed.

| Name | Dielectrics | Fabs that match | Largest ply difference | Layer | 50 ohm | 90 ohm pair | 100 ohm pair | Impedance |
|---|---|---|---|---|---|---|---|---|
| Simple 2-layer | 1.5 | OSH Park, Bittele (7pcb) | 3.5 % | outer | 2.800 (2.844 to 2.845) | 1.117 (1.132 to 1.160) | 0.863 (0.874 to 0.902) | not suitable |
| Everyday 4-layer | 0.2 / 1.05 / 0.2 | JLCPCB, PCBWay, OSH Park, Elecrow, NextPCB, Bay Area Circuits | 7.2 % | outer | 0.367 (0.321 to 0.420) | 0.274 (0.246 to 0.316) | 0.221 (0.199 to 0.257) | rough |
| 4-layer for USB and Ethernet | 0.12 / 1.2 / 0.12 | JLCPCB, CircuitHub, NextPCB | 11.7 % | outer | 0.223 (0.218 to 0.223) | 0.204 (0.201 to 0.204) | 0.167 (0.165 to 0.167) | rough |
| 6-layer, general | 0.23 / 0.3 / 0.345 / 0.3 / 0.23 | AISLER, Multi-CB, JLCPCB | 7.1 % | outer | 0.435 (0.435 to 0.474) | 0.307 (0.307 to 0.326) | 0.248 (0.248 to 0.263) | rough |
|  |  |  |  | inner | 0.248 (0.246 to 0.281) | 0.197 (0.196 to 0.228) | 0.148 (0.147 to 0.178) |  |
| 6-layer, dense or high-speed | 0.118 / 0.46 / 0.165 / 0.46 / 0.118 | PCBWay, JLCPCB | 8.7 % | outer | 0.215 (0.213 to 0.218) | 0.198 (0.195 to 0.201) | 0.162 (0.159 to 0.165) | rough |
|  |  |  |  | inner | 0.194 (0.173 to 0.194) | 0.159 (0.139 to 0.158) | 0.123 (0.102 to 0.123) |  |
| 8-layer | 0.14 / 0.2 / 0.255 / 0.2 / 0.255 / 0.2 / 0.14 | AISLER, Multi-CB | 0 % | outer | 0.272 (0.272 to 0.272) | 0.234 (0.234 to 0.234) | 0.192 (0.192 to 0.192) | not suitable |
|  |  |  |  | inner | 0.168 (0.168 to 0.168) | 0.149 (0.149 to 0.149) | 0.113 (0.112 to 0.113) |  |
| 4-layer power, 2 oz outer | 0.185 / 0.93 / 0.185 | PCBWay | 0.3 % | outer | 0.312 (0.311 to 0.311) | 0.237 (0.235 to 0.235) | 0.189 (0.188 to 0.188) | not suitable |

Most fabs publish no tolerance for each ply, so "match" means our limit: each ply within about 12 %, not a promise from the fab.

**No portable stackup is good enough for controlled impedance.** "Rough" is fine for a first layout; then choose the fab's own stackup and recalculate. "Not suitable" means do not try.

- Everyday 4-layer: the 50 ohm width moves by about 13 % either way, mostly because OSH Park's Dk is 3.61 and PCBWay's is 4.74.
- 4-layer for USB and Ethernet: AISLER and Multi-CB make the same build with a 17 % thicker prepreg (2 x 1080).
- 8-layer: only two European fabs match, and the plies add up to 1.67 mm. PCBWay and Bittele differ by up to 35 %.
- 2 oz: only PCBWay publishes the plies, so this is **not yet proven portable**.
- Check: Multi-CB publishes 245 um for 50 ohm on its 4-layer build; CopperCraft gives 272 um for bare copper, 11 % more. Solder mask may explain part of that; it is not proven.

Give each signal layer a ground plane on the next layer, and keep the pair of outer layers and their planes close together.

## Found in the app on the way

To fix when the picker is built:

1. Going from 4 to 6 layers with a preset renames GND and PWR to Mid-Layer 1 and 2 and makes them Signal.
2. `solder_mask` on an impedance profile changes nothing, because stacks made from a preset or a layer count have no mask rows.
3. The default 4-layer stack names a prepreg "Core 1" and a core "Prepreg 1".
4. The refusal to drop layers names only the first layer in use.
