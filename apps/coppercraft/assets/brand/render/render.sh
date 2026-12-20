#!/bin/sh
# How splash_render.png was made: a photoreal Blender Cycles render of our own hero board.
# Needs KiCad 10 (kicad-cli and its Python with pcbnew), Blender (tested with 5.3) run headless, and Python 3 with
# numpy and Pillow. Paths to KiCad and Blender are set at the top of hero.py and cycles.py.
#
# cycles.py does every step and caches the board in out/ (delete out/cycles.* to rebuild it):
# 1. hero_board.py writes the 100x62 mm 6 layer board (BGA fanout, tuned memory bus, passives,
#    connectors). HERO_DECALS=1 leaves the chip markings and the RF can out of the KiCad models and
#    lists them in out/cycles.kicad_pcb.extras.json, so Blender can draw them as decals and geometry.
# 2. fill.py (KiCad's Python) pours the planes; kicad-cli exports the board with its stock models to
#    out/cycles.glb.
# 3. cycles_scene.py (blender -b) lights and shades it: glossy blue mask, gold pads, depth of field,
#    AgX tone mapping, transparent film. About 90 s on an M1 Max GPU at 512 samples.
# 4. cycles.py composites the backdrop, bloom, vignette and grain. Output is 1920x1080, the card's 2x size.
# Other looks: cobalt (same blue, low angle), classic (green) and onyx (black).
nice python3 cycles.py ../splash_render.png cobalt34 --samples 512

# The brand mark (logo3.py, pair-c-tuned) and every icon, wordmark and .icns made from it; U1's laser
# marking in the render above uses the same mark. logo2.py and logo3.py also draw the concept sheets.
python3 brand.py
