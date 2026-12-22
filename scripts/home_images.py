"""Draws the Home page example pictures. Run through scripts/home-images.sh, which passes the
coppercraft-cli binary. Each example's command script runs in an MCP session (files it would
write are skipped), the board is rendered in 3D with the same headless renderer the MCP
screenshot tool uses, then cropped to a 2:1 card, scaled and palette-optimised."""
import base64, io, json, subprocess, sys, tempfile
from pathlib import Path
from PIL import Image

CLI, ROOT = sys.argv[1], Path(sys.argv[2])
W, H = 720, 360  # twice the card's usual size, for sharp edges on high-DPI screens
# (picture name, script, 3D view). Only our own boards in examples/ belong here.
EXAMPLES = [
    ("led-board", "examples/led-board/design.json", "iso"),
    ("usb-led-board", "examples/usb_led_board.json", "iso"),
    ("rp2040-min", "examples/rp2040-min/design.json", "iso"),
    ("rp2040-hierarchy", "examples/rp2040-hierarchy/design.json", "iso"),
    ("usb-4layer", "examples/usb-4layer/design.json", "iso"),
    ("usb-hub", "examples/usb-hub/design.json", "iso"),
]


def writes_files(step):
    c = step.get("command", "")
    return c == "outjob.run" or c.startswith("export.") or (c == "project.add_template" and step.get("params", {}).get("kind") == "outjob")


def shot(script, view):
    tmp = tempfile.mkdtemp(prefix="home-images-")
    steps = []
    for s in json.loads((ROOT / script).read_text()):
        if writes_files(s):
            continue
        if s.get("command") == "project.save":  # some steps (part.save) need a saved project: save into a temp folder
            s = {**s, "params": {**s["params"], "path": f"{tmp}/{Path(s['params']['path']).name}"}}
        steps.append(s)
    p = subprocess.Popen([CLI, "mcp", "--core"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    n = 0

    def rpc(method, params=None, notify=False):
        nonlocal n
        msg = {"jsonrpc": "2.0", "method": method, "params": params or {}}
        if not notify:
            n += 1
            msg["id"] = n
        p.stdin.write(json.dumps(msg) + "\n")
        p.stdin.flush()
        return None if notify else json.loads(p.stdout.readline())

    rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "home-images", "version": "1"}})
    rpc("notifications/initialized", notify=True)
    r = rpc("tools/call", {"name": "run_script", "arguments": {"steps": steps}})["result"]
    if r.get("isError"):
        sys.exit(f"{script}: {r['content'][0]['text']}")
    r = rpc("tools/call", {"name": "screenshot", "arguments": {"doc": "board:0", "view3d": view, "size": 1800}})["result"]
    p.stdin.close()
    p.wait()
    img = next((c for c in r["content"] if c["type"] == "image"), None)
    if img is None:
        sys.exit(f"{script}: {r['content'][0]['text']}")
    return Image.open(io.BytesIO(base64.b64decode(img["data"]))).convert("RGB")


def card(img):
    from PIL import ImageChops
    # The backdrop is a vertical gradient: the left column, stretched across, is the empty scene.
    solid = img.crop((0, 0, 1, img.height)).resize(img.size)
    box = ImageChops.difference(img, solid).point(lambda v: 255 if v > 12 else 0).convert("L").getbbox() or (0, 0, *img.size)
    # A 2:1 window around the board that fills most of the card, kept inside the render so the
    # background gradient is never padded with a flat colour.
    bw, bh = box[2] - box[0], box[3] - box[1]
    w = min(max(bw / 0.90, bh / 0.84 * W / H), img.width, img.height * W / H)
    h = w * H / W
    x = min(max((box[0] + box[2]) / 2 - w / 2, 0), img.width - w)
    y = min(max((box[1] + box[3]) / 2 - h / 2, 0), img.height - h)
    out = img.crop((round(x), round(y), round(x + w), round(y + h)))
    out = out.resize((W, H), Image.LANCZOS)
    return out.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)


dest = ROOT / "apps/coppercraft/assets/home"
dest.mkdir(parents=True, exist_ok=True)
for name, script, view in EXAMPLES:
    path = dest / f"{name}.png"
    card(shot(script, view)).save(path, optimize=True)
    print(f"{path.relative_to(ROOT)}  {path.stat().st_size // 1024} KB")
