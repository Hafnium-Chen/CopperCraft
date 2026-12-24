# Units: lengths, points, angles, pins and layers

- **Lengths** are integer nanometres, or strings with a unit: `"0.25mm"`, `"10mil"`, `"2.54mm"`, `"0.1in"`, `"250um"`.
  `254000` and `"10mil"` are the same length. Results always come back in nanometres.
- **Points** are `[x, y]` pairs of lengths: `["25mm", "15mm"]`, `[0, 0]`. Mixing is fine: `[0, "1.5mm"]`.
- **Y is up**, origin at the bottom left, on sheets and boards alike.
- **Angles** are degrees, counter-clockwise; part rotations are 0, 90, 180 or 270.
- **Pins and pads** are `"<designator>.<pin>"`: `"R1.2"` is pin 2 of R1, `"J1.1"` pin 1 of J1. The pin comes after the last dot: when a sheet is used several times its parts are R1.1, R1.2 on the board (an imported Altium project may keep its own names, R1A and R1B), and `"R1.2.1"` is pin 1 of R1.2. In schematic commands `"R1.1"` is still pin 1 of the drawn R1; in board commands it is refused with the way to write it.
- **Layers** are numbered from the top: `layer: 0` is the top copper, the last copper layer is the bottom
  (1 on a two-layer board). Screenshots also take `"top"`, `"bottom"`, `"copper"`, `"silk"`, `"multi_layer"`.
- **Sheets and boards** are indexes: `"sheet": 0`, `"board": 0`; both default to 0 where optional.
- **Grid**: schematics work on a 100 mil grid; keep part positions and wire corners on it so wires meet pins. What must be on the grid is the pin end, not the part origin: a symbol whose pins sit off its origin needs its `at` shifted so the pins land on it (the app does this when placing). `sch.drag` keeps wires on moved pins, and on a moved wire for wires teed onto it; `edit.move` leaves them where they are. Rotate or mirror with `about` on a pin end to keep the pins on the grid.
