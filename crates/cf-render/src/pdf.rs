//! A small vector PDF writer: pages of stroked and filled paths, circles, Helvetica text (one of
//! the fonts every PDF reader has, so nothing is embedded) and PNG pictures. Coordinates are points
//! (1/72 inch), Y up from the bottom left of the page.

use std::collections::BTreeSet;
use std::fmt::Write;

/// Points per millimetre.
pub const PT_PER_MM: f32 = 72.0 / 25.4;
/// A4 landscape and portrait, in points.
pub const A4_LANDSCAPE: (f32, f32) = (841.89, 595.28);
pub const A4_PORTRAIT: (f32, f32) = (595.28, 841.89);
/// A3 landscape.
pub const A3_LANDSCAPE: (f32, f32) = (1190.55, 841.89);

pub type Xy = (f32, f32);

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    content: String,
    /// Opacities used, each a graphics state in the page's resources.
    alphas: BTreeSet<u8>,
    /// Pictures, each an image XObject `/Im<n>` with its opacity as a soft mask.
    images: Vec<Image>,
}

#[derive(Debug, Clone)]
struct Image {
    w: u32,
    h: u32,
    rgb: Vec<u8>,
    alpha: Vec<u8>,
}

fn hex(bytes: &[u8]) -> String {
    let mut o = String::with_capacity(bytes.len() * 2 + bytes.len() / 40 + 2);
    for (i, b) in bytes.iter().enumerate() {
        let _ = write!(o, "{b:02X}");
        if i % 40 == 39 {
            o.push('\n');
        }
    }
    o.push('>');
    o
}

fn rgb(c: u32) -> (f32, f32, f32) {
    (((c >> 16) & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0)
}

/// Helvetica advance widths for ASCII 32..=126, in 1/1000 em.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722,
    667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// The width of `s` in Helvetica at `size` points (bold runs about 5% wider).
pub fn text_width(s: &str, size: f32, bold: bool) -> f32 {
    let em: u32 = s.chars().map(|c| if (' '..='~').contains(&c) { u32::from(HELVETICA[c as usize - 32]) } else { 556 }).sum();
    em as f32 / 1000.0 * size * if bold { 1.05 } else { 1.0 }
}

/// `s` as a PDF string in WinAnsi: escaped, with characters it lacks spelled out or replaced.
fn pdf_string(s: &str) -> String {
    let mut o = String::from("(");
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            ' '..='~' => o.push(c),
            'Ω' => o.push_str("Ohm"),
            'µ' | 'μ' => o.push_str("\\265"),
            '°' => o.push_str("\\260"),
            '±' => o.push_str("\\261"),
            '×' => o.push_str("\\327"),
            '–' | '—' => o.push('-'),
            _ => o.push('?'),
        }
    }
    o.push(')');
    o
}

impl Page {
    pub fn new(size: (f32, f32)) -> Page {
        Page { width: size.0, height: size.1, ..Page::default() }
    }

    fn alpha(&mut self, a: u8) {
        if a < 255 {
            self.alphas.insert(a);
            let _ = write!(self.content, "/A{a} gs ");
        }
    }

    fn path(&mut self, sub: &[Xy], close: bool) {
        for (i, (x, y)) in sub.iter().enumerate() {
            let _ = write!(self.content, "{x:.2} {y:.2} {} ", if i == 0 { "m" } else { "l" });
        }
        if sub.len() == 1 {
            // A dot: a zero-length segment that round caps make visible.
            let _ = write!(self.content, "{:.2} {:.2} l ", sub[0].0 + 0.01, sub[0].1);
        }
        if close {
            self.content.push_str("h ");
        }
    }

    /// Stroke each of `paths` with round caps and joins.
    pub fn stroke(&mut self, paths: &[&[Xy]], close: bool, width: f32, colour: u32, alpha: u8) {
        if paths.iter().all(|p| p.is_empty()) {
            return;
        }
        let (r, g, b) = rgb(colour);
        let _ = write!(self.content, "q {r:.3} {g:.3} {b:.3} RG {width:.3} w 1 J 1 j ");
        self.alpha(alpha);
        for p in paths.iter().filter(|p| !p.is_empty()) {
            self.path(p, close);
        }
        self.content.push_str("S Q\n");
    }

    /// Fill `rings` together, even-odd (a ring inside another is a hole).
    pub fn fill(&mut self, rings: &[&[Xy]], colour: u32, alpha: u8) {
        if rings.iter().all(|p| p.len() < 3) {
            return;
        }
        let (r, g, b) = rgb(colour);
        let _ = write!(self.content, "q {r:.3} {g:.3} {b:.3} rg ");
        self.alpha(alpha);
        for p in rings.iter().filter(|p| p.len() >= 3) {
            self.path(p, true);
        }
        self.content.push_str("f* Q\n");
    }

    fn circle_path(&mut self, (x, y): Xy, r: f32) {
        // Four Bezier quarters.
        let k = 0.552_284_8 * r;
        let _ = write!(
            self.content,
            "{:.2} {y:.2} m {:.2} {:.2} {:.2} {:.2} {x:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {y:.2} c {:.2} {:.2} {:.2} {:.2} {x:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {y:.2} c h ",
            x + r,
            x + r,
            y + k,
            x + k,
            y + r,
            y + r,
            x - k,
            y + r,
            x - r,
            y + k,
            x - r,
            x - r,
            y - k,
            x - k,
            y - r,
            y - r,
            x + k,
            y - r,
            x + r,
            y - k,
            x + r
        );
    }

    pub fn disc(&mut self, c: Xy, r: f32, colour: u32, alpha: u8) {
        let (cr, cg, cb) = rgb(colour);
        let _ = write!(self.content, "q {cr:.3} {cg:.3} {cb:.3} rg ");
        self.alpha(alpha);
        self.circle_path(c, r);
        self.content.push_str("f Q\n");
    }

    pub fn ring(&mut self, c: Xy, r: f32, width: f32, colour: u32) {
        let (cr, cg, cb) = rgb(colour);
        let _ = write!(self.content, "q {cr:.3} {cg:.3} {cb:.3} RG {width:.3} w ");
        self.circle_path(c, r);
        self.content.push_str("S Q\n");
    }

    pub fn rect(&mut self, (x, y): Xy, (w, h): Xy, fill: Option<u32>, stroke: Option<(f32, u32)>) {
        let pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        if let Some(c) = fill {
            self.fill(&[&pts], c, 255);
        }
        if let Some((width, c)) = stroke {
            let (r, g, b) = rgb(c);
            let _ = writeln!(self.content, "q {r:.3} {g:.3} {b:.3} RG {width:.3} w 0 J 0 j {x:.2} {y:.2} {w:.2} {h:.2} re S Q");
        }
    }

    pub fn line(&mut self, a: Xy, b: Xy, width: f32, colour: u32) {
        self.stroke(&[&[a, b]], false, width, colour, 255);
    }

    /// Helvetica text with its baseline starting at `at`; `align` 0 left, 0.5 centred, 1 right.
    pub fn text(&mut self, at: Xy, size: f32, s: &str, colour: u32, bold: bool, align: f32) {
        if s.is_empty() {
            return;
        }
        let x = at.0 - align * text_width(s, size, bold);
        let (r, g, b) = rgb(colour);
        let font = if bold { "F2" } else { "F1" };
        let _ = writeln!(self.content, "BT {r:.3} {g:.3} {b:.3} rg /{font} {size:.2} Tf {x:.2} {:.2} Td {} Tj ET", at.1, pdf_string(s));
    }

    /// Helvetica text turned `angle` degrees anticlockwise about `at`; `anchor` is the fraction of
    /// its width and of its capital height that sits on `at` ((0, 0) the left end of the baseline).
    pub fn text_turned(&mut self, at: Xy, size: f32, s: &str, colour: u32, angle: f32, anchor: (f32, f32)) {
        if s.is_empty() {
            return;
        }
        // Helvetica's capitals are 0.718 of its size.
        let (dx, dy) = (-anchor.0 * text_width(s, size, false), -anchor.1 * size * 0.718);
        let snap = |v: f32| if v.abs() < 1e-6 { 0.0 } else { v };
        let (sn, cs) = angle.to_radians().sin_cos();
        let (sn, cs) = (snap(sn), snap(cs));
        let (x, y) = (at.0 + dx * cs - dy * sn, at.1 + dx * sn + dy * cs);
        let (r, g, b) = rgb(colour);
        let _ = writeln!(self.content, "BT {r:.3} {g:.3} {b:.3} rg /F1 {size:.2} Tf {cs:.4} {sn:.4} {:.4} {cs:.4} {x:.2} {y:.2} Tm {} Tj ET", -sn, pdf_string(s));
    }

    /// A PNG fitted into the box at `at` (bottom left) of size `size`, centred and keeping its
    /// shape; false when it does not decode. Pictures over 1000 pixels are sampled down.
    pub fn png(&mut self, png: &[u8], at: Xy, size: Xy) -> bool {
        let Ok(pm) = tiny_skia::Pixmap::decode_png(png) else { return false };
        let (pw, ph) = (pm.width(), pm.height());
        let step = pw.max(ph).div_ceil(1000).max(1);
        let (w, h) = (pw.div_ceil(step), ph.div_ceil(step));
        let (mut rgb, mut alpha) = (Vec::with_capacity((w * h * 3) as usize), Vec::with_capacity((w * h) as usize));
        for y in 0..h {
            for x in 0..w {
                let c = pm.pixel(x * step, y * step).expect("inside the picture").demultiply();
                rgb.extend([c.red(), c.green(), c.blue()]);
                alpha.push(c.alpha());
            }
        }
        let k = (size.0 / pw as f32).min(size.1 / ph as f32);
        let (dw, dh) = (pw as f32 * k, ph as f32 * k);
        let (x, y) = (at.0 + (size.0 - dw) / 2.0, at.1 + (size.1 - dh) / 2.0);
        let _ = writeln!(self.content, "q {dw:.3} 0 0 {dh:.3} {x:.2} {y:.2} cm /Im{} Do Q", self.images.len());
        self.images.push(Image { w, h, rgb, alpha });
        true
    }

    /// Text turned 90 degrees anticlockwise, reading up the page.
    pub fn text_up(&mut self, at: Xy, size: f32, s: &str, colour: u32, align: f32) {
        let y = at.1 - align * text_width(s, size, false);
        let (r, g, b) = rgb(colour);
        let _ = writeln!(self.content, "BT {r:.3} {g:.3} {b:.3} rg /F1 {size:.2} Tf 0 1 -1 0 {:.2} {y:.2} Tm {} Tj ET", at.0, pdf_string(s));
    }
}

/// A PDF document: pages in order, plus the title its readers show.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub title: String,
    pub pages: Vec<Page>,
}

impl Doc {
    pub fn new(title: &str) -> Doc {
        Doc { title: title.into(), pages: vec![] }
    }

    /// The file's bytes: PDF 1.4, uncompressed, with a cross-reference table.
    pub fn to_bytes(&self) -> Vec<u8> {
        // Objects: 1 catalog, 2 page tree, 3 and 4 fonts, 5 info, then a page and its content each,
        // then each picture and its soft mask.
        let n = self.pages.len();
        let mut objs: Vec<String> = vec![];
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into());
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into());
        objs.push(format!("<< /Title {} /Producer (CopperCraft) >>", pdf_string(&self.title)));
        let mut next_image = 6 + 2 * n;
        let mut images = vec![];
        for (i, p) in self.pages.iter().enumerate() {
            let mut xobjects = String::new();
            for (k, im) in p.images.iter().enumerate() {
                let _ = write!(xobjects, "/Im{k} {next_image} 0 R ");
                images.push(format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {} 0 R /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream", im.w, im.h, next_image + 1, im.rgb.len() * 2 + im.rgb.len() / 40 + 2, hex(&im.rgb)));
                images.push(format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream", im.w, im.h, im.alpha.len() * 2 + im.alpha.len() / 40 + 2, hex(&im.alpha)));
                next_image += 2;
            }
            let gs: String = p.alphas.iter().map(|a| format!("/A{a} << /CA {0:.3} /ca {0:.3} >> ", f32::from(*a) / 255.0)).collect();
            objs.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> /ExtGState << {gs}>> /XObject << {xobjects}>> >> /Contents {} 0 R >>",
                p.width,
                p.height,
                7 + 2 * i
            ));
            objs.push(format!("<< /Length {} >>\nstream\n{}\nendstream", p.content.len() + 1, p.content));
        }
        objs.extend(images);
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        let mut t = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for o in offsets {
            let _ = writeln!(t, "{o:010} 00000 n ");
        }
        let _ = write!(t, "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1);
        out.extend_from_slice(t.as_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turned_text_sits_on_its_anchor() {
        let mut p = Page::new(A4_PORTRAIT);
        // Turned a quarter, centred on its capitals: the baseline starts half a cap height to the
        // right of the point and half the width below it.
        p.text_turned((100.0, 100.0), 10.0, "AB", 0, 90.0, (0.5, 0.5));
        let w = text_width("AB", 10.0, false);
        let want = format!("0.0000 1.0000 -1.0000 0.0000 {:.2} {:.2} Tm", 100.0 + 3.59, 100.0 - w / 2.0);
        assert!(p.content.contains(&want), "{}", p.content);
    }

    #[test]
    fn pictures_are_image_objects_with_soft_masks() {
        let mut pm = tiny_skia::Pixmap::new(3, 2).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let png = pm.encode_png().unwrap();
        let mut p = Page::new(A4_PORTRAIT);
        assert!(!p.png(b"not a png", (0.0, 0.0), (10.0, 10.0)));
        // 3 x 2 into a 30 x 30 box: 30 wide, 20 high, centred.
        assert!(p.png(&png, (10.0, 10.0), (30.0, 30.0)));
        assert!(p.content.contains("q 30.000 0 0 20.000 10.00 15.00 cm /Im0 Do Q"), "{}", p.content);
        let mut d = Doc::new("Logo");
        d.pages.push(p);
        let s = String::from_utf8_lossy(&d.to_bytes()).to_string();
        assert!(s.contains("/XObject << /Im0 8 0 R >>") && s.contains("/Width 3 /Height 2") && s.contains("/SMask 9 0 R"), "{s}");
        assert!(s.contains("FF0000FF0000FF0000"));
    }

    #[test]
    fn a_page_makes_a_well_formed_file() {
        let mut d = Doc::new("Test (1)");
        let mut p = Page::new(A4_PORTRAIT);
        p.stroke(&[&[(10.0, 10.0), (100.0, 100.0)]], false, 1.0, 0xFF0000, 128);
        p.text((50.0, 50.0), 12.0, "R1 10kΩ (1%)", 0, true, 0.5);
        p.disc((200.0, 200.0), 5.0, 0x00FF00, 255);
        d.pages.push(p);
        let b = d.to_bytes();
        let s = String::from_utf8_lossy(&b);
        assert!(s.starts_with("%PDF-1.4") && s.ends_with("%%EOF\n"));
        assert!(s.contains("/A128 << /CA 0.502") && s.contains("(R1 10kOhm \\(1%\\)) Tj"), "{s}");
        // The xref offsets point at their objects.
        let xref: usize = s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(b[xref..].starts_with(b"xref"));
        let tail = String::from_utf8_lossy(&b[xref..]);
        let first: usize = tail.lines().nth(3).unwrap()[..10].parse().unwrap();
        assert!(b[first..].starts_with(b"1 0 obj"));
    }
}
