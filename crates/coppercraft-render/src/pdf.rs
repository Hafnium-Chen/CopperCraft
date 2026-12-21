//! A small vector PDF writer: pages of stroked and filled paths, circles, Liberation Sans text (Arial's metrics, a
//! subset embedded so every reader shows the same glyphs) and PNG pictures. Coordinates are points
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
    /// Clickable areas.
    links: Vec<Link>,
    /// Notes readers show on hover (what Altium's Smart PDF embeds as component and net information).
    notes: Vec<Note>,
}

/// Where a link or bookmark goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Dest {
    /// A page (0 based) and optionally the point on it to bring to the top left of the window.
    Page { page: usize, at: Option<Xy> },
    Uri(String),
}

/// A clickable rectangle `(x0, y0, x1, y1)` on a page, in page units with Y up.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: (f32, f32, f32, f32),
    pub to: Dest,
}

/// A hover note over a rectangle: a title (the designator or net name) and lines of text.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub rect: (f32, f32, f32, f32),
    pub title: String,
    pub text: String,
}

/// An entry of the reader's bookmark pane (PDF outline).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bookmark {
    pub title: String,
    pub page: usize,
    pub at: Option<Xy>,
    pub open: bool,
    pub children: Vec<Bookmark>,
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
            '\n' => o.push_str("\\r"),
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

    /// Liberation Sans (Arial's metrics, embedded) text with its baseline starting at `at`; `align` 0 left, 0.5 centred, 1 right.
    pub fn text(&mut self, at: Xy, size: f32, s: &str, colour: u32, bold: bool, align: f32) {
        if s.is_empty() {
            return;
        }
        let x = at.0 - align * text_width(s, size, bold);
        let (r, g, b) = rgb(colour);
        let font = if bold { "F2" } else { "F1" };
        if bold {
            // The one embedded face drawn with a thin outline, so bold reads bold.
            let _ = writeln!(self.content, "q {r:.3} {g:.3} {b:.3} RG {:.3} w 1 J 1 j BT {r:.3} {g:.3} {b:.3} rg 2 Tr /{font} {size:.2} Tf {x:.2} {:.2} Td {} Tj ET Q", size * 0.03, at.1, pdf_string(s));
            return;
        }
        let _ = writeln!(self.content, "BT {r:.3} {g:.3} {b:.3} rg /{font} {size:.2} Tf {x:.2} {:.2} Td {} Tj ET", at.1, pdf_string(s));
    }

    /// Liberation Sans text turned `angle` degrees anticlockwise about `at`; `anchor` is the fraction of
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
    /// A hover note over the rectangle with these corners (any order).
    pub fn note(&mut self, a: Xy, b: Xy, title: &str, text: &str) {
        self.notes.push(Note { rect: (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)), title: title.into(), text: text.into() });
    }

    /// A clickable rectangle (corners in any order) that jumps to `to`.
    pub fn link(&mut self, a: Xy, b: Xy, to: Dest) {
        self.links.push(Link { rect: (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)), to });
    }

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

fn deflate(b: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    let _ = e.write_all(b);
    e.finish().unwrap_or_default()
}

/// The file as text with its compressed page streams inflated, for reading what a page says.
pub fn text(pdf: &[u8]) -> String {
    use std::io::Read;
    let key: &[u8] = b"/Filter /FlateDecode >>\nstream\n";
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = pdf[at..].windows(key.len()).position(|w| w == key) {
        let head = at + i;
        let start = head + key.len();
        // `/Length n` sits just before the filter.
        let dict_start = pdf[..head].windows(2).rposition(|w| w == b"<<").unwrap_or(0);
        let len: usize = String::from_utf8_lossy(&pdf[dict_start..head]).split("/Length ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(0);
        out.extend_from_slice(&pdf[at..start]);
        let mut inflated = vec![];
        let _ = flate2::read::ZlibDecoder::new(&pdf[start..(start + len).min(pdf.len())]).read_to_end(&mut inflated);
        out.extend_from_slice(&inflated);
        at = start + len;
    }
    out.extend_from_slice(&pdf[at..]);
    String::from_utf8_lossy(&out).into_owned()
}

/// A PDF document: pages in order, plus the title its readers show.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub title: String,
    pub pages: Vec<Page>,
    /// The bookmark pane; empty for none.
    pub outline: Vec<Bookmark>,
}

fn dest(d: &Dest, page_obj: &dyn Fn(usize) -> usize) -> String {
    match d {
        Dest::Page { page, at: Some((x, y)) } => format!("[{} 0 R /XYZ {x:.2} {y:.2} null]", page_obj(*page)),
        Dest::Page { page, at: None } => format!("[{} 0 R /Fit]", page_obj(*page)),
        Dest::Uri(_) => String::new(),
    }
}

fn outline_size(items: &[Bookmark]) -> usize {
    items.iter().map(|b| 1 + outline_size(&b.children)).sum()
}

/// Items visible when `items`' parent is open.
fn outline_visible(items: &[Bookmark]) -> usize {
    items.iter().map(|b| 1 + if b.open { outline_visible(&b.children) } else { 0 }).sum()
}

/// The outline item objects for `items` under object `parent`, numbered from `first` in pre-order.
fn outline_items(items: &[Bookmark], parent: usize, first: usize, page_obj: &dyn Fn(usize) -> usize, out: &mut Vec<String>) {
    let mut nums = vec![];
    let mut at = first;
    for b in items {
        nums.push(at);
        at += 1 + outline_size(&b.children);
    }
    for (k, b) in items.iter().enumerate() {
        let me = nums[k];
        let mut o = format!("<< /Title {} /Parent {parent} 0 R /Dest {}", pdf_string(&b.title), dest(&Dest::Page { page: b.page, at: b.at }, page_obj));
        if k > 0 {
            let _ = write!(o, " /Prev {} 0 R", nums[k - 1]);
        }
        if k + 1 < items.len() {
            let _ = write!(o, " /Next {} 0 R", nums[k + 1]);
        }
        if !b.children.is_empty() {
            let kids = outline_size(&b.children);
            let last = me + 1 + (kids - 1 - outline_size(&b.children[b.children.len() - 1].children));
            let vis = outline_visible(&b.children) as i64;
            let _ = write!(o, " /First {} 0 R /Last {last} 0 R /Count {}", me + 1, if b.open { vis } else { -vis });
        }
        o.push_str(" >>");
        out.push(o);
        outline_items(&b.children, me, me + 1, page_obj, out);
    }
}

/// The embedded font's name: a subset tag and Liberation Sans.
const FONT: &str = "CCSUBA+LiberationSans";

impl Doc {
    pub fn new(title: &str) -> Doc {
        Doc { title: title.into(), pages: vec![], outline: vec![] }
    }

    /// The file's bytes: PDF 1.4, page streams compressed, with a cross-reference table.
    pub fn to_bytes(&self) -> Vec<u8> {
        // Objects: 1 catalog, 2 page tree, 3 and 4 fonts, 5 info, then a page and its content each,
        // then each picture and its soft mask.
        let n = self.pages.len();
        let mut objs: Vec<String> = vec![];
        // Binary streams by object index: the dictionary is in `objs`, the bytes are written after it.
        let mut bin: std::collections::BTreeMap<usize, Vec<u8>> = Default::default();
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
        let page_obj = |i: usize| 6 + 2 * i;
        let n_images: usize = self.pages.iter().map(|p| p.images.len() * 2).sum();
        let n_links: usize = self.pages.iter().map(|p| p.links.len() + p.notes.len()).sum();
        let outline_root = 6 + 2 * n + n_images + n_links;
        if self.outline.is_empty() {
            objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        } else {
            objs.push(format!("<< /Type /Catalog /Pages 2 0 R /Outlines {outline_root} 0 R /PageMode /UseOutlines >>"));
        }
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
        // Fonts 3 and 4 are filled in once the objects after them are numbered (the embedded font goes last).
        objs.push(String::new());
        objs.push(String::new());
        objs.push(format!("<< /Title {} /Producer (CopperCraft) >>", pdf_string(&self.title)));
        let mut next_image = 6 + 2 * n;
        let mut images = vec![];
        let mut annots = vec![];
        let mut next_annot = 6 + 2 * n + n_images;
        for (i, p) in self.pages.iter().enumerate() {
            let mut xobjects = String::new();
            for (k, im) in p.images.iter().enumerate() {
                let _ = write!(xobjects, "/Im{k} {next_image} 0 R ");
                images.push(format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {} 0 R /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream", im.w, im.h, next_image + 1, im.rgb.len() * 2 + im.rgb.len() / 40 + 2, hex(&im.rgb)));
                images.push(format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream", im.w, im.h, im.alpha.len() * 2 + im.alpha.len() / 40 + 2, hex(&im.alpha)));
                next_image += 2;
            }
            let gs: String = p.alphas.iter().map(|a| format!("/A{a} << /CA {0:.3} /ca {0:.3} >> ", f32::from(*a) / 255.0)).collect();
            let mut refs = String::new();
            for l in &p.links {
                let target = match &l.to {
                    Dest::Uri(u) => format!("/A << /S /URI /URI {} >>", pdf_string(u)),
                    d => format!("/Dest {}", dest(d, &page_obj)),
                };
                annots.push(format!("<< /Type /Annot /Subtype /Link /Rect [{:.2} {:.2} {:.2} {:.2}] /Border [0 0 0] {target} >>", l.rect.0, l.rect.1, l.rect.2, l.rect.3));
                let _ = write!(refs, "{next_annot} 0 R ");
                next_annot += 1;
            }
            for n in &p.notes {
                annots.push(format!("<< /Type /Annot /Subtype /Square /Rect [{:.2} {:.2} {:.2} {:.2}] /T {} /Contents {} /C [] /BS << /W 0 >> /F 4 >>", n.rect.0, n.rect.1, n.rect.2, n.rect.3, pdf_string(&n.title), pdf_string(&n.text)));
                let _ = write!(refs, "{next_annot} 0 R ");
                next_annot += 1;
            }
            let annots_key = if refs.is_empty() { String::new() } else { format!(" /Annots [{refs}]") };
            objs.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> /ExtGState << {gs}>> /XObject << {xobjects}>> >> /Contents {} 0 R{annots_key} >>",
                p.width,
                p.height,
                7 + 2 * i
            ));
            let packed = deflate(format!("{}\n", p.content).as_bytes());
            bin.insert(objs.len(), packed.clone());
            objs.push(format!("<< /Length {} /Filter /FlateDecode >>", packed.len()));
        }
        objs.extend(images);
        objs.extend(annots);
        if !self.outline.is_empty() {
            let root = objs.len() + 1;
            debug_assert_eq!(root, outline_root);
            let last = root + 1 + (outline_size(&self.outline) - 1 - outline_size(&self.outline[self.outline.len() - 1].children));
            objs.push(format!("<< /Type /Outlines /First {} 0 R /Last {last} 0 R /Count {} >>", root + 1, outline_visible(&self.outline)));
            outline_items(&self.outline, root, root + 1, &page_obj, &mut objs);
        }
        match crate::pdffont::subset(coppercraft_gerber::ttf::font_file("Liberation Sans", false)) {
            Some(f) => {
                let (file, desc) = (objs.len() + 1, objs.len() + 2);
                let packed = deflate(&f.file);
                bin.insert(objs.len(), packed.clone());
                objs.push(format!("<< /Length {} /Length1 {} /Filter /FlateDecode >>", packed.len(), f.file.len()));
                objs.push(format!("<< /Type /FontDescriptor /FontName /{FONT} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight 716 /StemV 80 /FontFile2 {file} 0 R >>", f.bbox[0], f.bbox[1], f.bbox[2], f.bbox[3], f.ascent, f.descent));
                let widths: Vec<String> = f.widths.iter().map(u32::to_string).collect();
                let dict = format!("<< /Type /Font /Subtype /TrueType /BaseFont /{FONT} /FirstChar 32 /LastChar 255 /Widths [{}] /FontDescriptor {desc} 0 R /Encoding /WinAnsiEncoding >>", widths.join(" "));
                // Bold is the same face drawn with an outline (see `Page::text`).
                objs[2] = dict.clone();
                objs[3] = dict;
            }
            None => {
                objs[2] = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into();
                objs[3] = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into();
            }
        }
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}", i + 1).as_bytes());
            if let Some(b) = bin.get(&i) {
                out.extend_from_slice(b"\nstream\n");
                out.extend_from_slice(b);
                out.extend_from_slice(b"\nendstream");
            }
            out.extend_from_slice(b"\nendobj\n");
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
    fn bookmarks_and_links_are_outline_and_annotation_objects() {
        let mut d = Doc::new("Nav");
        let mut p0 = Page::new(A4_PORTRAIT);
        p0.link((50.0, 60.0), (10.0, 20.0), Dest::Page { page: 1, at: Some((5.0, 700.0)) });
        p0.link((0.0, 0.0), (1.0, 1.0), Dest::Uri("https://example.com".into()));
        d.pages.push(p0);
        d.pages.push(Page::new(A4_PORTRAIT));
        let leaf = |t: &str, page| Bookmark { title: t.into(), page, ..Default::default() };
        d.outline = vec![Bookmark { title: "Top".into(), open: true, children: vec![leaf("Child", 1), leaf("Other", 1)], ..Default::default() }, leaf("Second", 1)];
        let s = String::from_utf8_lossy(&d.to_bytes()).to_string();
        // Objects: 1-5 fixed, 6 7 page 0, 8 9 page 1, 10 11 links, 12 outline root, 13.. items.
        assert!(s.contains("/Outlines 12 0 R /PageMode /UseOutlines"), "{s}");
        assert!(s.contains("/Annots [10 0 R 11 0 R ]"), "{s}");
        assert!(s.contains("/Rect [10.00 20.00 50.00 60.00] /Border [0 0 0] /Dest [8 0 R /XYZ 5.00 700.00 null]"), "{s}");
        assert!(s.contains("/A << /S /URI /URI (https://example.com) >>"));
        assert!(s.contains("<< /Type /Outlines /First 13 0 R /Last 16 0 R /Count 4 >>"), "{s}");
        assert!(s.contains("/Title (Top) /Parent 12 0 R /Dest [6 0 R /Fit] /Next 16 0 R /First 14 0 R /Last 15 0 R /Count 2 >>"), "{s}");
        assert!(s.contains("/Title (Child) /Parent 13 0 R /Dest [8 0 R /Fit] /Next 15 0 R >>"), "{s}");
        assert!(s.contains("/Title (Second) /Parent 12 0 R /Dest [8 0 R /Fit] /Prev 13 0 R >>"), "{s}");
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
        let s = text(&b);
        assert!(s.contains("/A128 << /CA 0.502") && s.contains("(R1 10kOhm \\(1%\\)) Tj"), "{s}");
        // The xref offsets point at their objects.
        let xref: usize = s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(b[xref..].starts_with(b"xref"));
        let tail = String::from_utf8_lossy(&b[xref..]);
        let first: usize = tail.lines().nth(3).unwrap()[..10].parse().unwrap();
        assert!(b[first..].starts_with(b"1 0 obj"));
    }
}
