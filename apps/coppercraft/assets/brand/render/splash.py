#!/usr/bin/env python3
"""The splash's picture, ../splash.jpg: the render of our demo board on black, darkened where the type goes.

    python3 apps/coppercraft/assets/brand/render/splash.py [render.png]

Without `render.png` it makes the render too, which needs Blender (made with 5.3; under a minute on
an M1 Max), fontTools and ARCHIVO=Archivo[wdth,wght].ttf:
layout.py invents the board and draws its textures, scene.py models, lights and renders it. Every part is our own
simple geometry. Always needs numpy and Pillow. The app draws the logo, the name and all text itself (src/splash.rs), so
none of it is in the picture. The picture stops where the card's status bar starts.
"""
import os, subprocess, sys, tempfile

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
BRAND = os.path.dirname(HERE)
W, H, BAR = 1920, 1080, 96  # the card at 2x, and its status bar
BLACK = (20, 17, 15)


def render(out):
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    font = os.environ.get("ARCHIVO") or sys.exit("set ARCHIVO to Archivo[wdth,wght].ttf, from fonts.google.com/specimen/Archivo")
    bold = os.path.join(out, "bold.ttf")
    instantiateVariableFont(TTFont(font), {"wght": 700, "wdth": 112}).save(bold)
    subprocess.run([sys.executable, os.path.join(HERE, "layout.py"), os.path.join(BRAND, "png"), bold, out], check=True)
    picture = os.path.join(out, "close.png")
    subprocess.run([os.environ.get("BLENDER", "blender"), "-b", "--factory-startup", "--python-exit-code", "1", "--python",
                    os.path.join(HERE, "scene.py"), "--", out, picture, "256"], check=True)
    return picture


def compose(picture):
    yy, xx = np.mgrid[0:H, 0:W] / np.array([H, W])[:, None, None]
    t = np.clip(xx * .6 + (1 - yy) * .4, 0, 1)[..., None]
    back = np.array((10, 9, 8)) * (1 - t) + np.array((46, 40, 35)) * t
    board = np.asarray(Image.open(picture).convert("RGBA")).astype(float)
    alpha = board[..., 3:] / 255
    im = board[..., :3] * alpha + back * (1 - alpha)
    # Darker to the left, under the type, and a little at the top.
    dark = np.maximum(np.clip((.62 - xx) / .42, 0, 1) ** 1.1 * .93, np.clip((.3 - yy) / .3, 0, 1) * .35)[..., None]
    im = im * (1 - dark) + np.array(BLACK) * dark
    # Half a step of noise, so the dark ramps do not band.
    im += np.random.default_rng(1).uniform(-.5, .5, (H, W, 1))
    return Image.fromarray(np.clip(im + .5, 0, 255).astype("uint8")).crop((0, 0, W, H - BAR))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        im = compose(sys.argv[1] if len(sys.argv) > 1 else render(tmp))
        im.save(os.path.join(BRAND, "splash.jpg"), quality=92, optimize=True)
