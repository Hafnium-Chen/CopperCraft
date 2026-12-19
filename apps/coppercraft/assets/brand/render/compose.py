import sys
from PIL import Image, ImageDraw, ImageFilter
import math
src, out = sys.argv[1], sys.argv[2]
sc, ox, oy = float(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
W, H = 1600, 900
# Dark backdrop: deep blue-black with a warm copper glow behind the board and a vignette.
bg = Image.new("RGB", (W, H), (10, 12, 16))
glow = Image.new("L", (W, H), 0)
d = ImageDraw.Draw(glow)
d.ellipse((W * 0.40, H * 0.10, W * 1.05, H * 0.95), fill=90)
glow = glow.filter(ImageFilter.GaussianBlur(160))
bg = Image.composite(Image.new("RGB", (W, H), (70, 42, 26)), bg, glow)
vig = Image.new("L", (W, H), 0)
ImageDraw.Draw(vig).ellipse((-W * 0.25, -H * 0.35, W * 1.25, H * 1.35), fill=255)
vig = vig.filter(ImageFilter.GaussianBlur(140))
bg = Image.composite(bg, Image.new("RGB", (W, H), (4, 5, 7)), vig).convert("RGBA")
im = Image.open(src).convert("RGBA")
im = im.resize((int(im.width * sc), int(im.height * sc)), Image.LANCZOS)
# Feather the render's own edges so faint floor shadow never shows a seam.
fm = Image.new("L", im.size, 0)
ImageDraw.Draw(fm).rectangle((24, 24, im.width - 24, im.height - 24), fill=255)
fm = fm.filter(ImageFilter.GaussianBlur(10))
from PIL import ImageChops
im.putalpha(ImageChops.multiply(im.split()[3], fm))
layer = Image.new('RGBA', (W, H), (0, 0, 0, 0)); layer.paste(im, (ox, oy), im); bg.alpha_composite(layer)
bg.convert("RGB").save(out, quality=90)
