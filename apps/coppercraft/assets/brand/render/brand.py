# Writes the CopperCraft brand set from the chosen mark (logo3.mark: a differential pair sweeping a C,
# with a serpentine on the inner run, in polished gold on a black tile).
#   python3 brand.py            -> ../png/logo-<size>.png, wordmark-1080.png,
#                                  ../Coppercraft.icns, ../logo.svg, ../logo-mono.svg, ../wordmark.svg
#                                  and templates/sheets/logo-mono-256.png
# Every icon in the app comes from these files: the window icon, splash corner and home screen use the
# PNGs, scripts/bundle-macos.sh uses the .icns (and stamp_icon.py stamps the PNGs for dev builds).
import os, shutil, subprocess, tempfile
from PIL import Image, ImageDraw, ImageFont
from logo2 import render
from logo3 import mark, mask, csweep

HERE = os.path.dirname(os.path.abspath(__file__))
BRAND = os.path.dirname(HERE)
PNG = os.path.join(BRAND, "png")
SHEET_ASSETS = os.path.normpath(os.path.join(HERE, "../../../../../templates/sheets"))
SIZES = (16, 24, 32, 48, 64, 128, 256, 512, 1024)
TEXT, ACCENT = (0xEE, 0xF0, 0xF4), (0xD6, 0xAF, 0x5F)  # wordmark colours, as in splash.rs and home.rs: "Craft" in the mark's gold

def icon(size): return render(mark(size), size)

def mono(size):
    """The mark alone in black on transparent (for one-colour print and templates)."""
    a = mask(size * 4, size).resize((size, size), Image.LANCZOS)
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0)); im.putalpha(a); return im

def font(px):
    return ImageFont.truetype("/System/Library/Fonts/HelveticaNeue.ttc", px, index=10)  # Medium

def wordmark(h=192, w=1080):
    im = Image.new("RGBA", (w, h), (0, 0, 0, 0)); m = icon(h - 16); im.paste(m, (8, 8), m)
    d = ImageDraw.Draw(im); f = font(int(h * 0.42)); x = h + 24
    y = h / 2 - (f.getbbox("CopperCraft")[1] + f.getbbox("CopperCraft")[3]) / 2
    d.text((x, y), "Copper", font=f, fill=TEXT); d.text((x + d.textlength("Copper", font=f), y), "Craft", font=f, fill=ACCENT)
    return im

class Svg:
    """Records logo3's ImageDraw calls (in 0..1000 units) as SVG elements."""
    def __init__(self, on, off): self.on, self.off, self.el, self.holes = on, off, [], []
    def _c(self, fill): return self.on if fill else self.off
    def _add(self, fill, e):  # holes are painted in order over the copper, and also kept apart for masks
        self.el.append(e)
        if not fill: self.holes.append(e)
    def line(self, xy, fill, width):
        (x0, y0), (x1, y1) = xy
        self._add(fill, f'<line x1="{x0:.1f}" y1="{y0:.1f}" x2="{x1:.1f}" y2="{y1:.1f}" stroke="{self._c(fill)}" stroke-width="{width}" stroke-linecap="round"/>')
    def ellipse(self, xy, fill):
        (x0, y0), (x1, y1) = xy
        self._add(fill, f'<circle cx="{(x0 + x1) / 2:.1f}" cy="{(y0 + y1) / 2:.1f}" r="{(x1 - x0) / 2:.1f}" fill="{self._c(fill)}"/>')
    def rectangle(self, xy, fill):
        (x0, y0), (x1, y1) = xy
        self._add(fill, f'<rect x="{x0:.1f}" y="{y0:.1f}" width="{x1 - x0:.1f}" height="{y1 - y0:.1f}" fill="{self._c(fill)}"/>')

class Null:
    def __getattr__(self, _): return lambda *a, **k: None

def mark_svg(on, off, holes=False):
    """The mark's SVG elements; with holes=True only the drilled holes."""
    g = Svg(on, off); csweep(g, Null(), Null(), 10, False, True); return "\n    ".join(g.holes if holes else g.el)

GOLD = '''<linearGradient id="gold" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="1000" y2="1000">
      <stop offset="0" stop-color="#ffdb7a"/><stop offset="0.5" stop-color="#d9a441"/><stop offset="1" stop-color="#7a4510"/>
    </linearGradient>'''
TILE = '<rect x="0" y="0" width="1000" height="1000" rx="225" fill="#050505"/>\n  <rect x="2" y="2" width="996" height="996" rx="223" fill="none" stroke="#ffffff" stroke-opacity="0.06" stroke-width="4"/>'

def svgs():
    inner = f'<g transform="translate(160 160) scale(0.68)">\n    {mark_svg("url(#gold)", "#050505")}\n  </g>'
    logo = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" width="64" height="64">
  <!-- CopperCraft mark: a differential pair sweeping a C with 45 degree corners, vias to pads, with a
       length-tuning serpentine on the inner run; gold on a black tile. Made by render/brand.py. -->
  <defs>
    {GOLD}
  </defs>
  {TILE}
  {inner}
</svg>
'''
    mono_svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" width="64" height="64">
  <!-- Monochrome CopperCraft mark (no tile). The via holes are cut out with a mask. -->
  <defs>
    <mask id="holes"><rect width="1000" height="1000" fill="#fff"/>
    {mark_svg("#fff", "#000", holes=True)}
    </mask>
  </defs>
  <g mask="url(#holes)">
    {mark_svg("#000000", "#000000")}
  </g>
</svg>
'''
    word = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 5625 1000" width="360" height="64">
  <!-- CopperCraft wordmark: the mark plus the name. Text needs Helvetica Neue, Inter or Arial. -->
  <defs>
    {GOLD}
  </defs>
  {TILE}
  {inner}
  <text x="1220" y="690" font-family="Helvetica Neue, Inter, Arial, sans-serif" font-size="530" font-weight="500" fill="#eef0f4">Copper<tspan fill="#d6af5f">Craft</tspan></text>
</svg>
'''
    return logo, mono_svg, word

def main():
    os.makedirs(PNG, exist_ok=True)
    for s in SIZES: icon(s).save(os.path.join(PNG, f"logo-{s}.png"), optimize=True)
    mono(256).save(os.path.join(SHEET_ASSETS, "logo-mono-256.png"), optimize=True)
    wordmark().save(os.path.join(PNG, "wordmark-1080.png"), optimize=True)
    tmp = tempfile.mkdtemp(); iconset = os.path.join(tmp, "Coppercraft.iconset"); os.makedirs(iconset)
    for s in (16, 32, 128, 256, 512):
        for k in (1, 2):
            shutil.copy(os.path.join(PNG, f"logo-{s * k}.png"), os.path.join(iconset, f"icon_{s}x{s}{'@2x' if k == 2 else ''}.png"))
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(BRAND, "Coppercraft.icns")], check=True)
    shutil.rmtree(tmp)
    for name, text in zip(("logo.svg", "logo-mono.svg", "wordmark.svg"), svgs()):
        open(os.path.join(BRAND, name), "w").write(text)

if __name__ == "__main__":
    main()
