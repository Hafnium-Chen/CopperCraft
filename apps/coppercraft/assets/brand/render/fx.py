# Image helpers for the splash renders: a pinhole camera, texture sampling, FFT blurs and the grade.
import math
import numpy as np
from PIL import Image

def norm(v): v = np.asarray(v, dtype=np.float64); return v / np.linalg.norm(v)

class Camera:
    """Pinhole camera. `shift` moves the principal point (as a fraction of the frame) so the subject
    can sit off-centre without tilting the view."""
    def __init__(self, eye, target, fov_deg, w, h, shift=(0.0, 0.0), roll_deg=0.0):
        self.eye = np.asarray(eye, dtype=np.float64); self.w, self.h = w, h
        f = norm(np.asarray(target) - self.eye)
        r = norm(np.cross(f, [0, 0, 1.0])); u = np.cross(r, f)
        a = math.radians(roll_deg); r, u = r * math.cos(a) + u * math.sin(a), u * math.cos(a) - r * math.sin(a)
        self.f, self.r, self.u = f, r, u
        self.fl = w / 2 / math.tan(math.radians(fov_deg) / 2)
        self.cx = w / 2 + shift[0] * w; self.cy = h / 2 + shift[1] * h
    def project(self, p):
        d = np.asarray(p, dtype=np.float64) - self.eye
        z = d @ self.f
        return np.stack([self.cx + self.fl * (d @ self.r) / z, self.cy - self.fl * (d @ self.u) / z], -1), z
    def rays(self):
        ys, xs = np.mgrid[0:self.h, 0:self.w].astype(np.float32)
        a = ((xs + 0.5 - self.cx) / self.fl)[..., None]; b = ((ys + 0.5 - self.cy) / self.fl)[..., None]
        return (self.f[None, None, :] + a * self.r[None, None, :] - b * self.u[None, None, :]).astype(np.float32)
    def plane(self, rays, z):
        """Board-space (x, y) and camera depth where each pixel's ray meets the plane at height z."""
        t = (z - self.eye[2]) / np.where(np.abs(rays[..., 2]) < 1e-6, 1e-6, rays[..., 2])
        x = self.eye[0] + t * rays[..., 0]; y = self.eye[1] + t * rays[..., 1]
        t = np.where(t > 0, t, np.inf)
        return x, y, t

def sample(tex, col, row):
    """Bilinear sample of an (h, w, c) array at fractional pixel coordinates; zero outside."""
    h, w = tex.shape[:2]
    ok = (col >= 0) & (row >= 0) & (col < w - 1) & (row < h - 1)
    c = np.clip(col, 0, w - 1.001); r = np.clip(row, 0, h - 1.001)
    c0 = c.astype(np.int32); r0 = r.astype(np.int32); fc = (c - c0)[..., None]; fr = (r - r0)[..., None]
    out = (tex[r0, c0] * (1 - fc) + tex[r0, c0 + 1] * fc) * (1 - fr) + (tex[r0 + 1, c0] * (1 - fc) + tex[r0 + 1, c0 + 1] * fc) * fr
    return out * ok[..., None]

def down(a, k):
    h, w = a.shape[0] // k, a.shape[1] // k
    return a[:h * k, :w * k].reshape(h, k, w, k, *a.shape[2:]).mean(axis=(1, 3))

def _kernel_fft(shape, radius, kind):
    h, w = shape
    fy = np.fft.fftfreq(h)[:, None]; fx = np.fft.rfftfreq(w)[None, :]
    if kind == "gauss":
        return np.exp(-2 * math.pi**2 * radius**2 * (fx**2 + fy**2))
    # Disc (bokeh): built spatially, slightly brighter at the rim like a real lens.
    k = np.zeros(shape, np.float32); R = int(math.ceil(radius)) + 1
    yy, xx = np.mgrid[-R:R + 1, -R:R + 1]; d = np.sqrt(xx**2 + yy**2)
    disc = np.clip(radius + 0.5 - d, 0, 1) * (0.8 + 0.2 * np.clip(d / max(radius, 1), 0, 1))
    disc /= disc.sum()
    for (y, x), v in np.ndenumerate(disc):
        if v: k[(y - R) % h, (x - R) % w] += v
    return np.fft.rfft2(k)

def blur(img, radius, kind="gauss", pad=None):
    """Blur an (h, w) or (h, w, c) float image. Gaussian sigma or disc radius in pixels."""
    if radius < 0.3: return img
    p = int(pad if pad is not None else radius * (3 if kind == "gauss" else 1.2) + 2)
    a = img if img.ndim == 3 else img[..., None]
    h, w = a.shape[:2]
    P = np.pad(a, ((p, p), (p, p), (0, 0)))
    K = _kernel_fft(P.shape[:2], radius, kind)
    out = np.stack([np.fft.irfft2(np.fft.rfft2(P[..., i]) * K, s=P.shape[:2]) for i in range(a.shape[2])], -1)[p:p + h, p:p + w]
    out = out.astype(np.float32)
    return out if img.ndim == 3 else out[..., 0]

def defocus(img, coc, levels=(0, 1.5, 3, 6, 10, 16, 26), kind="disc"):
    """Depth of field by bands: split premultiplied `img` by its circle of confusion (px radius per pixel),
    blur each band by its radius and sum."""
    out = np.zeros_like(img); coc = np.clip(coc, levels[0], levels[-1])
    for i, r in enumerate(levels):
        lo = levels[i - 1] if i else None; hi = levels[i + 1] if i + 1 < len(levels) else None
        wgt = np.zeros_like(coc)
        if lo is not None: m = (coc >= lo) & (coc <= r); wgt[m] = ((coc - lo) / (r - lo))[m]
        if hi is not None: m = (coc > r) & (coc < hi); wgt[m] = ((hi - coc) / (hi - r))[m]
        if lo is None: wgt[coc <= r] = 1
        if hi is None: wgt[coc >= r] = 1
        if wgt.max() <= 0: continue
        out += blur(img * wgt[..., None], r, kind)
    return out

def over(dst, src):
    """Premultiplied RGBA `src` over `dst`."""
    dst[..., :3] = src[..., :3] + dst[..., :3] * (1 - src[..., 3:4]); dst[..., 3:4] = src[..., 3:4] + dst[..., 3:4] * (1 - src[..., 3:4])

def noise(h, w, seed, octaves=5, base=6):
    rng = np.random.default_rng(seed); out = np.zeros((h, w), np.float32); amp = 1.0; tot = 0
    for o in range(octaves):
        n = base * 2**o
        g = rng.random((max(2, n * h // w), n)).astype(np.float32)
        out += amp * np.asarray(Image.fromarray(g).resize((w, h), Image.BICUBIC)); tot += amp; amp *= 0.55
    return out / tot

def godrays(img, center, steps=48, decay=0.965, length=0.35):
    """Radial light shafts streaming from `center` (px)."""
    h, w = img.shape[:2]; out = np.zeros_like(img); wsum = 0
    pil = [Image.fromarray(img[..., i]) for i in range(img.shape[2])]
    for k in range(steps):
        s = 1 - length * k / steps; wgt = decay**k
        cx, cy = center
        box = (cx - cx / s, cy - cy / s, cx + (w - cx) / s, cy + (h - cy) / s)
        out += wgt * np.stack([np.asarray(p.transform((w, h), Image.EXTENT, box, Image.BILINEAR)) for p in pil], -1); wsum += wgt
    return out / wsum

def bloom(rgb, threshold=0.9, sizes=((4, 0.5), (14, 0.35), (40, 0.25), (110, 0.18))):
    lum = rgb @ np.array([0.2126, 0.7152, 0.0722], np.float32)
    bright = rgb * (np.clip(lum - threshold, 0, None) / np.maximum(lum, 1e-4))[..., None]
    small = down(bright, 4); out = np.zeros_like(small)
    for s, k in sizes: out += k * blur(small, s / 4)
    return rgb + up(out, rgb.shape[:2])

def up(a, shape):
    return np.stack([np.asarray(Image.fromarray(a[..., i]).resize((shape[1], shape[0]), Image.BICUBIC)) for i in range(a.shape[2])], -1)

def aces(x):
    a, b, c, d, e = 2.51, 0.03, 2.43, 0.59, 0.14
    return np.clip((x * (a * x + b)) / (x * (c * x + d) + e), 0, 1)

def finish(rgb, exposure=1.0, seed=7, grain=0.006, vignette=0.55, teal=(0.0, 0.035, 0.05), warm=(0.05, 0.0, -0.04)):
    """Tone map, colour grade (teal shadows, copper highlights), vignette, grain; returns 8-bit sRGB."""
    h, w = rgb.shape[:2]
    x = aces(rgb * exposure) ** (1 / 2.2)
    l = (x @ np.array([0.2126, 0.7152, 0.0722], np.float32))[..., None]
    x = x + l * (1 - l)**2 * np.array(teal, np.float32) * 4 + l**2 * np.array(warm, np.float32)
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    r = np.sqrt(((xx - w * 0.55) / (w * 0.75))**2 + ((yy - h * 0.5) / (h * 0.75))**2)
    x = x * (1 - vignette * np.clip(r - 0.35, 0, 1)**1.6)[..., None]
    x = np.clip(x, 0, 1)
    rng = np.random.default_rng(seed)
    g = rng.normal(0, 1, (h, w)).astype(np.float32)
    x = x + grain * g[..., None] * (0.4 + 0.6 * (1 - x))
    return Image.fromarray((np.clip(x, 0, 1) * 255 + 0.5).astype(np.uint8))
