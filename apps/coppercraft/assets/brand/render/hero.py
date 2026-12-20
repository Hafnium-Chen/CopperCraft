# Photoreal splash: raytrace the hero board with kicad-cli, then light, defocus and grade it like a studio shot.
#   python3 hero.py <out.png> <variant> [--size 1920x1080] [--keep]
# Builds out/hero_<mask>.kicad_pcb with hero_board.py and pours it with fill.py (KiCad's Python) when missing.
import os, subprocess, sys
import numpy as np
from PIL import Image
import fx

HERE = os.path.dirname(os.path.abspath(__file__))
KICAD = "/Applications/KiCad/KiCad.app/Contents"
CLI = KICAD + "/MacOS/kicad-cli"
KPY = KICAD + "/Frameworks/Python.framework/Versions/3.9/bin/python3"
MASKS = {"black": "#14181DE0", "green": "#0F4A2BD8", "blue": "#0E2A57D8"}

# rotate/zoom/pan go straight to kicad-cli. focus is the in-focus point (x, y as fractions of the frame);
# tilt is how fast the blur grows away from it along the frame's y (the board recedes upwards) and x.
VARIANTS = {
    "onyx":   dict(mask="black", rotate="-58,0,20", zoom=2.8, pan="2.3,0.3,0", focus=(0.68, 0.50), tilt=(16, 4), pool=(0.68, 0.48, 0.55),
                   lights=dict(side=0.55, top=0.22, camera=0.18, elev=32), bg=((0.030, 0.032, 0.036), (0.004, 0.004, 0.005))),
    "classic": dict(mask="green", rotate="-50,0,28", zoom=2.2, pan="2.2,0.6,0", focus=(0.64, 0.52), tilt=(12, 3), pool=(0.64, 0.5, 0.6),
                   lights=dict(side=0.5, top=0.3, camera=0.2, elev=40), bg=((0.026, 0.034, 0.030), (0.003, 0.004, 0.004))),
    "cobalt":  dict(mask="blue", rotate="-70,0,12", zoom=4.0, pan="1.8,-0.2,0", focus=(0.66, 0.56), tilt=(17, 4), pool=(0.64, 0.5, 0.5),
                   lights=dict(side=0.75, top=0.3, camera=0.22, elev=28), bg=((0.024, 0.028, 0.040), (0.003, 0.003, 0.006))),
}

def board(mask):
    out = os.path.join(HERE, "out", f"hero_{mask}.kicad_pcb")
    if not os.path.exists(out):
        subprocess.run([sys.executable, os.path.join(HERE, "hero_board.py"), out, MASKS[mask]], check=True)
        subprocess.run(["nice", KPY, os.path.join(HERE, "fill.py"), out], check=True, capture_output=True)
    return out

def raytrace(pcb, v, w, h, png):
    L = v["lights"]
    cmd = ["nice", CLI, "pcb", "render", "--quality", "high", "--use-board-stackup-colors", "--perspective",
           "--background", "transparent", "--rotate", v["rotate"], "--zoom", str(v["zoom"]), "--pan", v["pan"],
           "--light-side", str(L["side"]), "--light-top", str(L["top"]), "--light-camera", str(L["camera"]),
           "--light-side-elevation", str(L["elev"]), "-w", str(w), "-h", str(h), "-o", png, pcb]
    subprocess.run(cmd, check=True, capture_output=True)

def lin(a): return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)
def srgb(a): a = np.clip(a, 0, 1); return np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)

def main():
    out, name = sys.argv[1], sys.argv[2]
    W, H = 1920, 1080
    if "--size" in sys.argv: W, H = map(int, sys.argv[sys.argv.index("--size") + 1].split("x"))
    v = VARIANTS[name]; S = 2  # supersample
    raw = os.path.join(HERE, "out", f"raw_{name}_{W}.png")
    if not os.path.exists(raw) or "--keep" not in sys.argv:
        raytrace(board(v["mask"]), v, W * S, H * S, raw)
    im = Image.open(raw).convert("RGBA")
    # kicad-cli trims a few pixels off the requested size: scale back up to the exact frame
    im = im.resize((W * S, H * S), Image.LANCZOS)
    a = np.asarray(im, np.float32) / 255
    rgb, al = lin(a[..., :3]), a[..., 3:4]
    h, w = al.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32); yn, xn = yy / h, xx / w
    # studio key: a soft pool of light on the subject, falling off towards the frame edges
    px, py, pr = v["pool"]
    d2 = ((xn - px) * 1.4) ** 2 + (yn - py) ** 2
    pool = 0.35 + 0.95 * np.exp(-d2 / (2 * (pr * 0.55) ** 2))
    rgb = rgb * pool[..., None]
    # depth of field (tilt-shift on the receding board plane): foreground blurs faster than the far side
    fx_, fy_ = v["focus"]; ky, kx = v["tilt"]
    dy = yn - fy_
    coc = (np.where(dy > 0, dy * ky * 1.35, -dy * ky) + np.abs(xn - fx_) * kx) * S
    coc = np.clip(coc - 0.6 * S, 0, None)
    pre = np.concatenate([rgb * al, al], -1)
    pre = fx.defocus(pre, coc, levels=tuple(l * S for l in (0, 1, 2, 4, 7, 11, 17, 26)))
    # background: dark studio sweep with a faint warm glow behind the board
    c0, c1 = (np.array(c, np.float32) for c in v["bg"])
    g = np.clip(yn * 0.9 + (1 - xn) * 0.2, 0, 1)[..., None]
    bg = c0 * (1 - g) + c1 * g
    bg = bg + np.array([0.030, 0.016, 0.008], np.float32) * np.exp(-(((xn - 0.75) / 0.35) ** 2 + ((yn - 0.05) / 0.25) ** 2))[..., None]
    rgb = pre[..., :3] + bg * (1 - pre[..., 3:4])
    # far side of the board falls into the dark (studio falloff), plus bloom on the speculars
    fall = np.clip(1.0 - (0.30 - yn) * 1.6, 0.45, 1.0)
    rgb = rgb * fall[..., None]
    rgb = fx.bloom(rgb.astype(np.float32) * 1.15, threshold=0.75, sizes=((6, 0.35), (20, 0.25), (60, 0.16), (160, 0.10)))
    # grade: gentle filmic shoulder, warm highlights, cool shadows, vignette, grain
    rgb = rgb / (1 + rgb * 0.18)
    lum = (rgb @ np.array([0.2126, 0.7152, 0.0722], np.float32))[..., None]
    rgb = rgb + np.array([0.0, 0.006, 0.012], np.float32) * (1 - np.clip(lum * 4, 0, 1)) + np.array([0.025, 0.008, -0.012], np.float32) * np.clip(lum - 0.25, 0, 1)
    vig = 1 - 0.55 * np.clip(((xn - 0.55) ** 2 * 1.1 + (yn - 0.5) ** 2 * 1.3) * 2.2, 0, 1) ** 1.6
    rgb = rgb * vig[..., None]
    o = srgb(rgb) + (np.random.default_rng(7).standard_normal(rgb.shape[:2])[..., None] * 0.006)
    img = Image.fromarray((np.clip(o, 0, 1) * 255 + 0.5).astype(np.uint8)).resize((W, H), Image.LANCZOS)
    img.save(out, optimize=True)
    print(out)

if __name__ == "__main__":
    main()
