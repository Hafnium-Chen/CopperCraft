# Photoreal splash: Cycles render of the hero board (cycles_scene.py) plus the studio backdrop and grade.
#   python3 cycles.py <out.png> classic|onyx|cobalt|cobalt34 [--size WxH] [--samples N] [--keep]
# Needs Blender (run headless with -b, never a window) and KiCad 10 for the board export.
import os, subprocess, sys
import numpy as np
from PIL import Image
import fx
from hero import HERE, KPY, CLI, lin, srgb

BLENDER = os.environ.get("BLENDER", "/Applications/Blender.app/Contents/MacOS/Blender")
GRADE = {  # backdrop (bottom-left, top-right) in linear RGB, and a glow position behind the board
    "classic": dict(bg=((0.004, 0.005, 0.006), (0.030, 0.034, 0.036)), glow=(0.72, 0.10)),
    "onyx":    dict(bg=((0.003, 0.003, 0.004), (0.028, 0.026, 0.026)), glow=(0.70, 0.08)),
    "cobalt":  dict(bg=((0.002, 0.004, 0.008), (0.016, 0.026, 0.044)), glow=(0.66, 0.12), tint=(0.010, 0.020, 0.034)),
    "cobalt34": dict(bg=((0.002, 0.004, 0.008), (0.016, 0.026, 0.044)), glow=(0.72, 0.10), tint=(0.010, 0.020, 0.034)),
}

def glb():
    pcb = os.path.join(HERE, "out", "cycles.kicad_pcb"); out = pcb[:-10] + ".glb"
    if not os.path.exists(out):
        subprocess.run([sys.executable, os.path.join(HERE, "hero_board.py"), pcb], check=True, env={**os.environ, "HERO_DECALS": "1"})
        subprocess.run(["nice", KPY, os.path.join(HERE, "fill.py"), pcb], check=True, capture_output=True)
        subprocess.run(["nice", CLI, "pcb", "export", "glb", "-f", "--subst-models", "--include-tracks", "--include-pads",
                        "--include-zones", "--include-silkscreen", "--include-soldermask", "-o", out, pcb], check=True, capture_output=True)
    return out

def main():
    out, name = sys.argv[1], sys.argv[2]
    W, H = 1920, 1080
    if "--size" in sys.argv: W, H = map(int, sys.argv[sys.argv.index("--size") + 1].split("x"))
    n = sys.argv[sys.argv.index("--samples") + 1] if "--samples" in sys.argv else "384"
    raw = os.path.join(HERE, "out", f"cycles_{name}_{W}.png")
    if not os.path.exists(raw) or "--keep" not in sys.argv:
        subprocess.run(["nice", BLENDER, "-b", "--factory-startup", "--python", os.path.join(HERE, "cycles_scene.py"), "--",
                        glb(), raw, name, f"{W}x{H}", n], check=True, capture_output=True)
    a = np.asarray(Image.open(raw).convert("RGBA"), np.float32) / 255
    rgb, al = lin(a[..., :3]), a[..., 3:4]
    h, w = al.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32); yn, xn = yy / h, xx / w
    g = GRADE[name]; c0, c1 = (np.array(c, np.float32) for c in g["bg"])
    t = np.clip((1 - yn) * 0.7 + xn * 0.3, 0, 1)[..., None]
    bg = c0 * (1 - t) + c1 * t
    gx, gy = g["glow"]
    bg = bg + np.array(g.get("tint", (0.028, 0.016, 0.009)), np.float32) * np.exp(-(((xn - gx) / 0.35) ** 2 + ((yn - gy) / 0.22) ** 2))[..., None]
    rgb = rgb * al + bg * (1 - al)  # Blender PNGs carry straight alpha
    rgb = fx.bloom(rgb.astype(np.float32), threshold=0.8, sizes=((4, 0.25), (14, 0.18), (44, 0.12), (120, 0.08)))
    vig = 1 - 0.5 * np.clip(((xn - 0.58) ** 2 * 1.1 + (yn - 0.5) ** 2 * 1.3) * 2.2, 0, 1) ** 1.6
    rgb = rgb * vig[..., None]
    o = srgb(rgb) + np.random.default_rng(7).standard_normal(rgb.shape[:2])[..., None] * 0.005
    Image.fromarray((np.clip(o, 0, 1) * 255 + 0.5).astype(np.uint8)).save(out, optimize=True)
    print(out)

if __name__ == "__main__":
    main()
