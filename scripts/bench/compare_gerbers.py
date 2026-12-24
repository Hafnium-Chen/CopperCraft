#!/usr/bin/env python3
"""Compares two Gerber files as pictures drawn by gerbv, a viewer that is not ours.

  compare_gerbers.py theirs.GTS ours.GTS --origin -0.05 -0.05 --size 4.1 2.5 --out mask.png

Origin and size are the part to draw, in inches, and must hold the whole board: both files are drawn with
the same ones. Prints the area of each file and what only one of them has, in mm2. The picture shows what
both have in grey, only theirs in red and only ours in blue. Needs gerbv, numpy and Pillow.
"""
import argparse
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None


def draw(gerber, args, out):
    x, y = args.origin
    w, h = args.size
    run = subprocess.run(["gerbv", "-x", "png", "-D", str(args.dpi), "-O", f"{x}x{y}", "-W", f"{w}x{h}",
                          "-b", "#000000", "-f", "#ffffff", "-o", str(out), str(gerber)], capture_output=True, text=True)
    if not out.exists():
        raise SystemExit(f"gerbv could not draw {gerber}: {run.stderr.strip()}")
    return np.array(Image.open(out).convert("L")) > 127


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("theirs", type=Path)
    p.add_argument("ours", type=Path)
    p.add_argument("--origin", type=float, nargs=2, required=True, metavar=("X", "Y"))
    p.add_argument("--size", type=float, nargs=2, required=True, metavar=("W", "H"))
    p.add_argument("--dpi", type=int, default=1270)
    p.add_argument("--out", type=Path, help="write the picture of the differences here")
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        a = draw(args.theirs, args, Path(tmp) / "theirs.png")
        b = draw(args.ours, args, Path(tmp) / "ours.png")
    if not a.any():
        raise SystemExit(f"{args.theirs} is empty in this window: check --origin and --size")
    mm2 = (25.4 / args.dpi) ** 2
    print(f"theirs {a.sum() * mm2:.1f}  ours {b.sum() * mm2:.1f}  only theirs {(a & ~b).sum() * mm2:.1f}  "
          f"only ours {(b & ~a).sum() * mm2:.1f}  differs {100 * (a ^ b).sum() / a.sum():.2f}%")
    if args.out:
        o = np.full(a.shape + (3,), 255, np.uint8)
        o[a & b], o[a & ~b], o[b & ~a] = (170, 170, 170), (220, 40, 40), (20, 90, 220)
        Image.fromarray(o).save(args.out)


if __name__ == "__main__":
    main()
