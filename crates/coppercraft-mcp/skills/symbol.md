# Symbol: rules for drawing a schematic symbol

- **Pins come from the datasheet.** Take every pin number, name and type from the pin table of the manufacturer datasheet named in the part, never from memory. Prefer `part.symbol.from_pins` (the whole table at once, laid out as a box) to `part.pin.add` for each pin.
- **The body is always filled.** A `rect` or `round_rect` from `part.shape.add` gets the pale body fill by itself: leave `filled` out, because `filled: true` paints it solid in the dark outline colour. An `ellipse` body needs `filled: true` to get the pale fill. A `polygon` or lines have no pale fill in the window (`filled: true` paints a polygon solid, as for a small arrow), so tell the user when a body needs that shape.
- **Pins sit on the 100 mil grid.** What counts is the pin's electrical end, where wires connect: that is `at` in `part.pin.add` and `part.pin.set`.
- **Overbars** in a pin name: a leading `~` bars the whole name (`~RESET`), `~{WR}` a part of it (`A~{WR}B`), and a slash before each letter (`/F/A/U/L/T_NOTFAULT`) or Altium's backslash after it (`E\N\`) bars those letters. A single slash stays a slash (`I/O`, `PA5/SPI1_SCK`).
- **Check it.** `part.get` reads the symbol back: compare it with the datasheet's pin table. `part.save` warns about pins with no pad and pads with no pin.
- **Every edit leaves the part unverified.** Do not mark it verified unless it was checked against the datasheet named in the part.
