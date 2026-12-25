//! Drawings of boards and sheets from the model, to a PNG (tiny-skia, no window, no GPU) or to a
//! vector PDF page ([`pdf`]). Colours follow Altium's defaults, as the app's own view does. Text
//! uses the stroke font the Gerber writer plots silk with, turned so it never reads upside down.

pub mod frame;
pub mod gerber;
pub mod pdf;
mod pdffont;

use coppercraft_model::flip::Flip;
use coppercraft_model::geom::{Coord, Point, Polygon, Rect, pt};
use coppercraft_model::{panel, pcb, sch};
use coppercraft_shapes::{Corners, pad_ring};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Longest side of a picture, in pixels, when the caller names none.
pub const DEFAULT_SIZE: u32 = 1200;
const MARGIN_PX: f32 = 24.0;

type Xy = (f32, f32);

/// Something to draw on, in its own units: pixels (Y down) or PDF points (Y up).
pub trait Canvas {
    fn stroke(&mut self, paths: &[&[Xy]], close: bool, width: f32, rgb: u32, alpha: u8);
    fn fill(&mut self, rings: &[&[Xy]], rgb: u32, alpha: u8);
    fn disc(&mut self, c: Xy, r: f32, rgb: u32, alpha: u8);
    fn ring(&mut self, c: Xy, r: f32, width: f32, rgb: u32);
    /// The thinnest line worth drawing.
    fn hairline(&self) -> f32;
    /// `s` in a real font (Helvetica, which Arial matches width for width) `size` high, turned
    /// `angle` degrees anticlockwise, `anchor` the fraction of its width and capital height on
    /// `at`. `false` when the canvas has no font, and the stroke font is drawn instead.
    fn font_text(&mut self, _s: &str, _at: Xy, _size: f32, _angle: f32, _anchor: (f32, f32), _rgb: u32) -> bool {
        false
    }

    /// Everything drawn from here on belongs to the named layer (a PDF reader can hide it);
    /// `None` is the page itself.
    fn layer(&mut self, _name: Option<&'static str>) {}

    /// Place searchable text in a named face when the canvas supports it.
    #[allow(clippy::too_many_arguments)]
    fn styled_text(&mut self, _s: &str, _at: Xy, _size: f32, _angle: f32, _anchor: (f32, f32), _rgb: u32, _style: &pdf::Style) -> bool {
        false
    }

    /// A PNG picture filling the box `lo`..`hi` (each canvas's own up is the picture's up), or
    /// fitted inside it when `keep_aspect`. `false` when the canvas draws no pictures.
    fn image(&mut self, _png: &[u8], _lo: Xy, _hi: Xy, _keep_aspect: bool) -> bool {
        false
    }
}

/// The project's pictures by hash (`Project::images`).
pub type Images = std::collections::BTreeMap<String, Vec<u8>>;

fn color(rgb: u32, alpha: u8) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha)
}

fn paint(rgb: u32, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(rgb, alpha));
    p.anti_alias = true;
    p
}

fn sk_path(paths: &[&[Xy]], close: bool) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for p in paths {
        for (i, (x, y)) in p.iter().enumerate() {
            if i == 0 { pb.move_to(*x, *y) } else { pb.line_to(*x, *y) }
        }
        if p.len() == 1 {
            // A dot: a zero-length segment that round caps make visible.
            pb.line_to(p[0].0 + 0.01, p[0].1);
        }
        if close && p.len() > 1 {
            pb.close();
        }
    }
    pb.finish()
}

impl Canvas for Pixmap {
    /// Text in the bundled Arial-metric face, as the sheet editor and Altium draw it.
    fn font_text(&mut self, s: &str, at: Xy, size: f32, angle: f32, anchor: (f32, f32), rgb: u32) -> bool {
        const FACE: &str = "Liberation Sans";
        // Outlines in thousandths of a pixel, Y up, around `at`.
        let m = coppercraft_shapes::ttf::em_metrics(&coppercraft_shapes::ttf::face(FACE, false, false));
        let cell = (f64::from(size) * (m.ascender - m.descender) * 1000.0).round() as Coord;
        for poly in coppercraft_shapes::ttf::placed(s, FACE, false, false, cell, pt(0, 0), f64::from(angle), (f64::from(anchor.0), f64::from(anchor.1))) {
            let rings: Vec<Vec<Xy>> = std::iter::once(&poly.outline).chain(&poly.holes).map(|r| r.iter().map(|p| (at.0 + p.x as f32 / 1000.0, at.1 - p.y as f32 / 1000.0)).collect()).collect();
            Canvas::fill(self, &rings.iter().map(Vec::as_slice).collect::<Vec<_>>(), rgb, 255);
        }
        true
    }
    fn stroke(&mut self, paths: &[&[Xy]], close: bool, width: f32, rgb: u32, alpha: u8) {
        let Some(path) = sk_path(paths, close) else { return };
        let stroke = Stroke { width: width.max(0.75), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        self.stroke_path(&path, &paint(rgb, alpha), &stroke, Transform::identity(), None);
    }
    fn fill(&mut self, rings: &[&[Xy]], rgb: u32, alpha: u8) {
        let rings: Vec<&[Xy]> = rings.iter().copied().filter(|r| r.len() >= 3).collect();
        if let Some(path) = sk_path(&rings, true) {
            self.fill_path(&path, &paint(rgb, alpha), FillRule::EvenOdd, Transform::identity(), None);
        }
    }
    fn disc(&mut self, (x, y): Xy, r: f32, rgb: u32, alpha: u8) {
        if let Some(path) = PathBuilder::from_circle(x, y, r) {
            self.fill_path(&path, &paint(rgb, alpha), FillRule::Winding, Transform::identity(), None);
        }
    }
    fn ring(&mut self, (x, y): Xy, r: f32, width: f32, rgb: u32) {
        if let Some(path) = PathBuilder::from_circle(x, y, r.max(1.0)) {
            let stroke = Stroke { width: width.max(0.75), ..Stroke::default() };
            self.stroke_path(&path, &paint(rgb, 255), &stroke, Transform::identity(), None);
        }
    }
    fn hairline(&self) -> f32 {
        0.75
    }
    fn image(&mut self, png: &[u8], lo: Xy, hi: Xy, keep_aspect: bool) -> bool {
        let Ok(pic) = Pixmap::decode_png(png) else { return false };
        let (bw, bh) = ((hi.0 - lo.0).abs(), (hi.1 - lo.1).abs());
        let (pw, ph) = (pic.width() as f32, pic.height() as f32);
        let (mut sx, mut sy) = (bw / pw, bh / ph);
        if keep_aspect {
            sx = sx.min(sy);
            sy = sx;
        }
        let (x, y) = (lo.0.min(hi.0) + (bw - pw * sx) / 2.0, lo.1.min(hi.1) + (bh - ph * sy) / 2.0);
        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        self.draw_pixmap(0, 0, pic.as_ref(), &paint, Transform::from_row(sx, 0.0, 0.0, sy, x, y), None);
        true
    }
}

impl Canvas for pdf::Page {
    fn stroke(&mut self, paths: &[&[Xy]], close: bool, width: f32, rgb: u32, alpha: u8) {
        pdf::Page::stroke(self, paths, close, width.max(0.15), rgb, alpha);
    }
    fn fill(&mut self, rings: &[&[Xy]], rgb: u32, alpha: u8) {
        pdf::Page::fill(self, rings, rgb, alpha);
    }
    fn disc(&mut self, c: Xy, r: f32, rgb: u32, alpha: u8) {
        pdf::Page::disc(self, c, r, rgb, alpha);
    }
    fn ring(&mut self, c: Xy, r: f32, width: f32, rgb: u32) {
        pdf::Page::ring(self, c, r, width.max(0.15), rgb);
    }
    fn hairline(&self) -> f32 {
        0.15
    }
    fn font_text(&mut self, s: &str, at: Xy, size: f32, angle: f32, anchor: (f32, f32), rgb: u32) -> bool {
        self.text_turned(at, size, s, rgb, angle, anchor);
        true
    }

    fn layer(&mut self, name: Option<&'static str>) {
        pdf::Page::layer(self, name);
    }

    fn image(&mut self, png: &[u8], lo: Xy, hi: Xy, keep_aspect: bool) -> bool {
        self.png_box(png, (lo.0.min(hi.0), lo.1.min(hi.1)), ((hi.0 - lo.0).abs(), (hi.1 - lo.1).abs()), keep_aspect)
    }

    fn styled_text(&mut self, s: &str, at: Xy, size: f32, angle: f32, anchor: (f32, f32), rgb: u32, style: &pdf::Style) -> bool {
        self.text_turned_in(at, size, s, rgb, style, angle, anchor);
        true
    }
}

/// Maps document nanometres (Y up) onto a canvas: scaled, placed, and optionally seen from
/// below (mirrored left to right, as a bottom-side assembly view is drawn).
pub struct View<'a> {
    pub canvas: &'a mut dyn Canvas,
    /// Pictures sheets refer to by hash; none draws only their outline.
    pub images: Option<&'a Images>,
    /// Canvas units per nanometre.
    pub scale: f64,
    origin: (f64, f64),
    sx: f64,
    sy: f64,
    /// The colours and line style of the object being drawn, over the usual ones.
    pub tint: sch::Style,
    /// Draw text at its angle even where that reads upside down, as Altium prints a part's.
    pub as_is: bool,
    /// Schematic text anchored at its bottom sits with the bottom of its box (descenders included) on the point, as Altium sets it.
    pub box_bottom: bool,
}

impl<'a> View<'a> {
    /// `extent` fitted and centred in the canvas box `(x, y, w, h)` (`x, y` its top-left corner when
    /// `y_down`, else its bottom-left).
    pub fn fit(canvas: &'a mut dyn Canvas, extent: Rect, area: (f32, f32, f32, f32), y_down: bool, from_below: bool) -> View<'a> {
        let (x, y, w, h) = (f64::from(area.0), f64::from(area.1), f64::from(area.2), f64::from(area.3));
        let (ew, eh) = (extent.width().max(1) as f64, extent.height().max(1) as f64);
        let scale = (w / ew).min(h / eh);
        let (cx, cy) = ((extent.min.x as f64 + extent.max.x as f64) / 2.0, (extent.min.y as f64 + extent.max.y as f64) / 2.0);
        let sx = if from_below { -scale } else { scale };
        let sy = if y_down { -scale } else { scale };
        let origin = (x + w / 2.0 - cx * sx, y + h / 2.0 - cy * sy);
        View { canvas, images: None, scale, origin, sx, sy, tint: sch::Style::default(), as_is: false, box_bottom: false }
    }

    /// Draw the pictures in `images` where sheets place them.
    pub fn with_images(mut self, images: &'a Images) -> Self {
        self.images = Some(images);
        self
    }

    pub fn xy(&self, q: Point) -> Xy {
        ((self.origin.0 + q.x as f64 * self.sx) as f32, (self.origin.1 + q.y as f64 * self.sy) as f32)
    }

    pub fn len(&self, l: Coord) -> f32 {
        (l as f64 * self.scale) as f32
    }

    pub fn hairline(&self) -> f32 {
        self.canvas.hairline()
    }

    /// `n` picture pixels in canvas units (a PDF page's hairline is thinner than a pixel's).
    pub fn px(&self, n: f32) -> f32 {
        n * self.canvas.hairline() / 0.75
    }

    pub fn polyline(&mut self, pts: &[Point], width: f32, rgb: u32, alpha: u8, close: bool) {
        let rgb = self.tint.color.unwrap_or(rgb);
        let p: Vec<Xy> = pts.iter().map(|q| self.xy(*q)).collect();
        if let Some(pattern) = dash_pattern(self.tint.dash, width) {
            let dashes = dash_path(&p, close, &pattern);
            let refs: Vec<&[Xy]> = dashes.iter().map(|d| &d[..]).collect();
            return self.canvas.stroke(&refs, false, width, rgb, alpha);
        }
        self.canvas.stroke(&[&p], close, width, rgb, alpha);
    }

    pub fn fill(&mut self, rings: &[&[Point]], rgb: u32, alpha: u8) {
        if self.tint.hollow {
            return;
        }
        self.fill_plain(rings, self.tint.fill.unwrap_or(rgb), alpha);
    }

    /// Filled in `rgb` whatever fill the object has, as the outlines of its text are.
    fn fill_plain(&mut self, rings: &[&[Point]], rgb: u32, alpha: u8) {
        let rs: Vec<Vec<Xy>> = rings.iter().map(|r| r.iter().map(|q| self.xy(*q)).collect()).collect();
        let refs: Vec<&[Xy]> = rs.iter().map(Vec::as_slice).collect();
        self.canvas.fill(&refs, rgb, alpha);
    }

    pub fn disc(&mut self, at: Point, radius: Coord, min: f32, rgb: u32, alpha: u8) {
        let rgb = self.tint.color.unwrap_or(rgb);
        let r = self.len(radius).max(min);
        let c = self.xy(at);
        self.canvas.disc(c, r, rgb, alpha);
    }

    pub fn ring(&mut self, at: Point, radius: Coord, width: f32, rgb: u32) {
        let rgb = self.tint.color.unwrap_or(rgb);
        let r = self.len(radius);
        let c = self.xy(at);
        self.canvas.ring(c, r, width, rgb);
    }

    pub fn segments(&mut self, segs: &[(Point, Point)], width: f32, rgb: u32) {
        let rgb = self.tint.color.unwrap_or(rgb);
        let ps: Vec<[Xy; 2]> = segs.iter().map(|(a, b)| [self.xy(*a), self.xy(*b)]).collect();
        let refs: Vec<&[Xy]> = ps.iter().map(|p| if p[0] == p[1] { &p[..1] } else { &p[..] }).collect();
        self.canvas.stroke(&refs, false, width, rgb, 255);
    }

    /// `text` in a font `height` high (its size as Altium gives it, a line high: the em is
    /// [`sch::EM`] of it and capitals [`sch::CAP`] of the em, as in Arial) at `at`, `anchor` the
    /// fraction of its width and capital height that sits on `at` ((0, 0) bottom left, (0.5, 0.5)
    /// centre).
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, text: &str, at: Point, height: Coord, angle: f64, mirror: bool, anchor: (f64, f64), width: f32, rgb: u32) {
        if text.is_empty() {
            return;
        }
        let rgb = self.tint.color.unwrap_or(rgb);
        let at = self.raised(&coppercraft_model::pcb::TextFont::Stroke, at, height, angle, anchor);
        // Upright text on a page that is not seen from below goes in the font, readable as Altium
        // keeps it (turned half round when it would read upside down). `sy` only says whether the
        // canvas counts down (a picture) or up (a PDF page).
        if !mirror && self.sx > 0.0 {
            let (a, an) = if upside_down(angle) && !self.as_is { (angle - 180.0, (1.0 - anchor.0, 1.0 - anchor.1)) } else { (angle, anchor) };
            // A line at a time, one height apart.
            let drawn = text.lines().enumerate().all(|(i, line)| {
                let position = line_at(at, height, angle, a != angle, i, text.lines().count());
                self.canvas.font_text(line, self.xy(position), self.len(height) * sch::EM as f32, a as f32, (an.0 as f32, an.1 as f32), rgb)
            });
            if drawn {
                return;
            }
        }
        let segs = text_segments(text, at, (height as f64 * sch::CAP * sch::EM).round() as Coord, angle, mirror, anchor);
        self.segments(&segs, width, rgb);
    }
}

impl View<'_> {
    /// The baseline of text anchored at `at`: a descent above it when text stands on the bottom of
    /// its box ([`View::box_bottom`]).
    fn raised(&self, font: &coppercraft_model::pcb::TextFont, at: Point, height: Coord, angle: f64, anchor: (f64, f64)) -> Point {
        if !self.box_bottom || anchor.1 != 0.0 {
            return at;
        }
        at + pt(0, coppercraft_shapes::ttf::descent(font, height)).rotated(angle)
    }

    /// The net or pin name `l` in `font`, its overbar markup drawn as bars over the text.
    fn name_in(&mut self, font: &coppercraft_model::pcb::TextFont, mut l: sch::LabelPlace, width: f32, rgb: u32) {
        let (text, bars) = sch::parse_overbar(&l.text);
        self.text_in(font, &text, l.at, l.size, l.angle, l.anchor, width, rgb);
        if bars.is_empty() {
            return;
        }
        l.text = text;
        l.at = self.raised(font, l.at, l.size, l.angle, l.anchor);
        let segs: Vec<_> = coppercraft_shapes::ttf::overbars(font, &l, &bars).into_iter().map(|[a, b]| (a, b)).collect();
        self.segments(&segs, self.len(look::overbar_w(l.size)).max(self.px(1.0)), rgb);
    }

    /// Place unmirrored schematic text in its named face. The default schematic font uses
    /// [`View::text`]. Canvases without font support draw the glyph outlines.
    #[allow(clippy::too_many_arguments)]
    pub fn text_in(&mut self, font: &coppercraft_model::pcb::TextFont, text: &str, at: Point, height: Coord, angle: f64, anchor: (f64, f64), width: f32, rgb: u32) {
        let coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } = font else {
            return self.text(text, at, height, angle, false, anchor, width, rgb);
        };
        let rgb = self.tint.color.unwrap_or(rgb);
        let at = self.raised(font, at, height, angle, anchor);
        if self.sx > 0.0 && self.sy > 0.0 {
            let turned = upside_down(angle) && !self.as_is;
            let style = pdf::Style::new(family, *bold, *italic);
            let face = coppercraft_shapes::ttf::face(family, *bold, *italic);
            let metrics = coppercraft_shapes::ttf::em_metrics(&face);
            let size = self.len(height) / (metrics.ascender - metrics.descender) as f32;
            let (upright, anchor) = if turned {
                (angle - 180.0, (1.0 - anchor.0, 1.0 - anchor.1))
            } else {
                (angle, anchor)
            };
            let anchor = (anchor.0 as f32, anchor.1 as f32);
            let count = text.lines().count();
            let mut lines = text.lines().enumerate();
            if let Some((_, first)) = lines.next()
                && self.canvas.styled_text(first, self.xy(line_at(at, height, angle, turned, 0, count)), size, upright as f32, anchor, rgb, &style)
            {
                for (index, line) in lines {
                    let position = line_at(at, height, angle, turned, index, count);
                    self.canvas.styled_text(line, self.xy(position), size, upright as f32, anchor, rgb, &style);
                }
                return;
            }
        }
        for poly in coppercraft_shapes::ttf::placed(text, family, *bold, *italic, height, at, angle, anchor) {
            let mut rings: Vec<&[Point]> = vec![&poly.outline];
            rings.extend(poly.holes.iter().map(Vec::as_slice));
            self.fill_plain(&rings, rgb, 255);
        }
    }
}

/// Where line `i` of `count` sits: one height apart below `at` for text written at `angle`. Text
/// turned half round to read upright takes the same places in the other order, so it still reads
/// from the top.
fn line_at(at: Point, height: Coord, angle: f64, turned: bool, i: usize, count: usize) -> Point {
    let i = if turned { count.saturating_sub(1 + i) } else { i };
    at + pt(0, -(i as i64) * height).rotated(angle)
}

fn png_view(extent: Rect, size: u32, background: u32) -> Option<Pixmap> {
    let size = size.clamp(64, 4096) as f32;
    let (w, h) = (extent.width().max(1) as f32, extent.height().max(1) as f32);
    let scale = (size - 2.0 * MARGIN_PX) / w.max(h);
    let (pw, ph) = ((w * scale + 2.0 * MARGIN_PX).ceil(), (h * scale + 2.0 * MARGIN_PX).ceil());
    let mut pixmap = Pixmap::new(pw as u32, ph as u32)?;
    pixmap.fill(color(background, 255));
    Some(pixmap)
}

fn encode(p: &Pixmap) -> Result<Vec<u8>, String> {
    p.encode_png().map_err(|e| format!("could not encode the picture: {e}"))
}

/// Text that would read upside down: its angle is in (90, 270].
pub fn upside_down(angle: f64) -> bool {
    let a = angle.rem_euclid(360.0);
    a > 90.0 && a <= 270.0
}

/// The stroke-font segments of `text` in document space: anchored, turned 180 degrees about its
/// own centre when it would read upside down, then rotated by `angle` about `at`.
pub fn text_segments(text: &str, at: Point, height: Coord, angle: f64, mirror: bool, anchor: (f64, f64)) -> Vec<(Point, Point)> {
    let strokes = coppercraft_shapes::font::strokes(text, height, mirror);
    let r: Rect = strokes.iter().flat_map(|(a, b)| [*a, *b]).collect();
    if r.is_empty() {
        return vec![];
    }
    let off = pt(-(r.min.x as f64 + anchor.0 * r.width() as f64).round() as Coord, -(anchor.1 * height as f64).round() as Coord);
    let mut segs: Vec<(Point, Point)> = strokes.into_iter().map(|(a, b)| (a + off, b + off)).collect();
    if upside_down(angle) {
        let c2 = r.min + r.max + off + off;
        segs = segs.into_iter().map(|(a, b)| (c2 - a, c2 - b)).collect();
    }
    segs.into_iter().map(|(a, b)| (at + a.rotated(angle), at + b.rotated(angle))).collect()
}

// ---- board

/// Altium's default layer colours.
pub fn layer_color(l: pcb::Layer, copper: usize) -> u32 {
    use pcb::Layer::*;
    match l {
        Copper(0) => 0xFF0000,
        Copper(n) if n as usize + 1 == copper => 0x0000FF,
        Copper(n) => [0xBC8E00, 0x70DBFA, 0x00CC66, 0x9966FF][n as usize % 4],
        Plane(_) => 0x008000,
        TopOverlay => 0xFFFF00,
        BottomOverlay => 0x808000,
        TopPaste => 0x808080,
        BottomPaste => 0x800000,
        TopSolder => 0x800080,
        BottomSolder | Mechanical(_) | KeepOut => 0xFF00FF,
        DrillGuide => 0x800000,
        DrillDrawing => 0xFF002A,
        MultiLayer => 0xC0C0C0,
    }
}

/// Paint order: bottom side first, the top overlay last.
fn layer_rank(l: pcb::Layer) -> i32 {
    use pcb::Layer::*;
    match l {
        BottomOverlay | BottomPaste | BottomSolder | Mechanical(16) => 0,
        Plane(n) => 1 + n as i32,
        Copper(n) => 40 - (n as i32).min(30),
        MultiLayer => 50,
        TopSolder | TopPaste => 51,
        TopOverlay => 52,
        _ => 53,
    }
}

/// The layers drawn when the caller names none: everything but mask and paste, which would
/// cover the copper, and the layers the board itself hides.
fn shown_by_default(l: pcb::Layer) -> bool {
    !matches!(l, pcb::Layer::TopSolder | pcb::Layer::BottomSolder | pcb::Layer::TopPaste | pcb::Layer::BottomPaste)
}

pub fn layer_of(k: &pcb::Kind) -> pcb::Layer {
    match k {
        pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } | pcb::Kind::Fill { layer, .. } | pcb::Kind::Region { layer, .. } => *layer,
        pcb::Kind::Via(_) => pcb::Layer::MultiLayer,
        pcb::Kind::Pad(p) => p.layer,
        pcb::Kind::Text(t) => t.layer,
        pcb::Kind::Pour(p) => p.layer,
        pcb::Kind::Dimension(d) => d.layer,
    }
}

/// A footprint's primitives placed in board space (bottom-side parts on the swapped layers).
pub fn placed(c: &pcb::Component, flip: impl Into<Flip>) -> Vec<pcb::Kind> {
    let flip = flip.into();
    let (pl, place) = (c.placement.xf(), coppercraft_shapes::Place::of(c));
    let side = |l: pcb::Layer| if pl.mirror { l.other_side(flip) } else { l };
    let mut out = vec![];
    for i in &c.footprint.items {
        let mut k = i.kind.clone();
        match &mut k {
            pcb::Kind::Track { layer, a, b, .. } => (*layer, *a, *b) = (side(*layer), pl.apply(*a), pl.apply(*b)),
            pcb::Kind::Fill { layer, a, b, angle } => {
                *layer = side(*layer);
                coppercraft_model::outline::place_fill(a, b, angle, &pl);
            }
            pcb::Kind::Arc { layer, arc, .. } => {
                *layer = side(*layer);
                let s = pl.apply(arc.start_point());
                arc.centre = pl.apply(arc.centre);
                arc.start = ((s.y - arc.centre.y) as f64).atan2((s.x - arc.centre.x) as f64).to_degrees();
                if pl.mirror {
                    arc.sweep = -arc.sweep;
                }
            }
            pcb::Kind::Pad(pad) => {
                pad.layer = side(pad.layer);
                pad.at = pl.apply(pad.at);
                pad.angle = pl.angle(pad.angle);
                if pl.mirror {
                    pad.swap_sides();
                }
            }
            pcb::Kind::Via(v) => *v = pcb::Via { at: pl.apply(v.at), ..if pl.mirror { v.flipped(side) } else { v.clone() } },
            pcb::Kind::Text(t) => *t = pcb::Text { layer: side(t.layer), ..place.text(t) },
            pcb::Kind::Region { layer, polygon, .. } => {
                *layer = side(*layer);
                polygon.outline.iter_mut().chain(polygon.holes.iter_mut().flatten()).for_each(|q| *q = pl.apply(*q));
            }
            pcb::Kind::Pour(_) => {}
            pcb::Kind::Dimension(d) => {
                d.layer = side(d.layer);
                d.transform(&pl);
            }
        }
        out.push(k);
    }
    out
}

/// Every primitive on the board in board space, footprints included.
pub fn primitives(b: &pcb::Board) -> Vec<pcb::Kind> {
    let flip = b.flip();
    // Dimensions as the lines and text they draw.
    let mut out: Vec<pcb::Kind> = b.items.iter().flat_map(|i| if let pcb::Kind::Dimension(d) = &i.kind { d.shapes() } else { vec![i.kind.clone()] }).collect();
    out.extend(coppercraft_shapes::table::board_kinds(b));
    for c in &b.components {
        out.extend(placed(c, flip));
    }
    out
}

pub fn outline_points(b: &pcb::Board) -> Vec<Point> {
    panel::ring(&b.outline)
}

/// The board's cutouts as point rings, those in footprints included.
pub fn cutout_points(b: &pcb::Board) -> Vec<Vec<Point>> {
    b.cutouts.iter().map(|c| panel::ring(c)).chain(coppercraft_shapes::cutouts(b)).filter(|r| r.len() > 2).collect()
}

/// The board itself: its outline less its cutouts, one polygon per piece. Nothing without an outline.
pub fn board_shape(b: &pcb::Board) -> Vec<Polygon> {
    let outline = outline_points(b);
    if outline.len() > 2 { coppercraft_shapes::less(outline, &cutout_points(b)) } else { vec![] }
}

/// A pad's outline in board space.
pub fn pad_outline(at: Point, angle: f64, shape: pcb::PadShape, size: Point) -> Vec<Point> {
    pad_ring(at, angle, shape, size, Corners::Inside(8))
}

/// The area a board drawing covers: its outline, else what is on it.
pub fn board_extent(b: &pcb::Board) -> Rect {
    let mut extent: Rect = outline_points(b).into_iter().collect();
    if extent.is_empty() {
        for c in &b.components {
            extent.add(c.placement.at);
        }
        for k in &b.items {
            if let pcb::Kind::Track { a, b, .. } = k.kind {
                extent.add(a);
                extent.add(b);
            }
        }
    }
    extent
}

/// Which layers to draw: `None` for the default set.
pub fn board_png(b: &pcb::Board, layers: Option<&[pcb::Layer]>, size: u32) -> Result<Vec<u8>, String> {
    let extent = board_extent(b);
    if extent.is_empty() {
        return Err("the board is empty: give it an outline (pcb.outline.rect) or place something first".into());
    }
    let extent = extent.inflate(1_000_000);
    let mut pm = png_view(extent, size, 0x2B2B2B).ok_or("picture too large")?;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let mut v = View::fit(&mut pm, extent, (MARGIN_PX, MARGIN_PX, w - 2.0 * MARGIN_PX, h - 2.0 * MARGIN_PX), true, false);
    draw_board(&mut v, b, layers);
    encode(&pm)
}

/// The board's layers as the editor shows them: the board black with its cutouts open, layers in Altium's colours.
pub fn draw_board(v: &mut View, b: &pcb::Board, layers: Option<&[pcb::Layer]>) {
    let copper = b.stack.copper_count().max(2);
    let shape: Vec<Vec<Vec<Point>>> = board_shape(b).into_iter().map(coppercraft_shapes::rings).collect();
    let prims = primitives(b);
    for piece in &shape {
        v.fill(&piece.iter().map(Vec::as_slice).collect::<Vec<_>>(), 0x000000, 255);
    }
    let shown = |l: pcb::Layer| match layers {
        Some(ls) => ls.contains(&l) || (l == pcb::Layer::MultiLayer && ls.iter().any(|x| x.is_copper())),
        None => shown_by_default(l) && b.options.as_ref().is_none_or(|o| !o.hidden_layers.contains(&l)),
    };
    let mut order: Vec<pcb::Layer> = prims.iter().map(layer_of).collect();
    order.sort_by_key(|l| layer_rank(*l));
    order.dedup();
    for layer in order.into_iter().filter(|l| shown(*l)) {
        let col = layer_color(layer, copper);
        let alpha = if layer.is_copper() { 220 } else { 255 };
        for k in prims.iter().filter(|k| layer_of(k) == layer) {
            draw_board_prim(v, k, col, alpha);
        }
    }
    // Holes last, so they read through every layer.
    for k in &prims {
        match k {
            pcb::Kind::Pad(p) if shown(p.layer) => {
                if let Some(h) = &p.hole {
                    v.disc(p.at, h.diameter / 2, 1.0, 0x1A1A1A, 255);
                }
            }
            pcb::Kind::Via(via) if shown(pcb::Layer::MultiLayer) => v.disc(via.at, via.hole / 2, 1.0, 0x1A1A1A, 255),
            _ => {}
        }
    }
    for ring in shape.iter().flatten() {
        v.polyline(ring, 1.5, 0xFFFF00, 255, true);
    }
}

/// Whether a region is copper, drawn solid. Cutouts and keepouts are outlined and hatched.
pub fn is_copper_region(kind: pcb::RegionKind) -> bool {
    matches!(kind, pcb::RegionKind::Copper | pcb::RegionKind::Teardrop)
}

/// How opaque the hatch lines of a cutout or keepout are.
pub const HATCH_ALPHA: u8 = 110;

/// The distance between hatch lines: a quarter of the region's narrower side, kept between
/// 0.25 mm and 1 mm, so a small cutout still shows some and a large one is not crowded.
pub fn hatch_pitch(polygon: &Polygon) -> i64 {
    let r: Rect = polygon.outline.iter().copied().collect();
    if r.is_empty() { 250_000 } else { ((r.max.x - r.min.x).min(r.max.y - r.min.y) / 4).clamp(250_000, 1_000_000) }
}

/// The 45 degree hatch of a region, as pairs of end points, clipped to its outline and holes.
pub fn hatch(polygon: &Polygon) -> Vec<Point> {
    // Lines of constant x - y; `step` apart is `hatch_pitch` measured square to them.
    let step = hatch_pitch(polygon) as f64 * std::f64::consts::SQRT_2;
    let mut crossings: std::collections::BTreeMap<i64, Vec<f64>> = Default::default();
    for ring in std::iter::once(&polygon.outline).chain(&polygon.holes).filter(|r| r.len() > 2) {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let (va, vb) = ((a.x - a.y) as f64, (b.x - b.y) as f64);
            let (ua, ub) = ((a.x + a.y) as f64, (b.x + b.y) as f64);
            // Half open, so a corner on a line counts once.
            let (lo, hi) = (va.min(vb), va.max(vb));
            let mut k = (lo / step).ceil() as i64;
            while (k as f64 * step) < hi {
                let t = (k as f64 * step - va) / (vb - va);
                crossings.entry(k).or_default().push(ua + (ub - ua) * t);
                k += 1;
            }
        }
    }
    let mut out = vec![];
    for (k, mut u) in crossings {
        u.sort_by(f64::total_cmp);
        let v = k as f64 * step;
        let at = |u: f64| pt(((u + v) / 2.0).round() as i64, ((u - v) / 2.0).round() as i64);
        for pair in u.chunks_exact(2) {
            out.extend([at(pair[0]), at(pair[1])]);
        }
    }
    out
}

pub fn draw_board_prim(v: &mut View, k: &pcb::Kind, col: u32, alpha: u8) {
    match k {
        pcb::Kind::Track { a, b, width, .. } => {
            let w = v.len(*width);
            v.polyline(&[*a, *b], w, col, alpha, false);
        }
        pcb::Kind::Arc { arc, width, .. } => {
            let w = v.len(*width);
            v.polyline(&arc.flatten(5_000), w, col, alpha, false);
        }
        pcb::Kind::Via(via) => v.disc(via.at, via.diameter / 2, 1.5, col, alpha),
        pcb::Kind::Pad(p) => {
            let col = if p.layer == pcb::Layer::MultiLayer { 0xC0C0C0 } else { col };
            let ring = pad_outline(p.at, p.angle, p.shape, p.size);
            v.fill(&[&ring], col, alpha);
        }
        pcb::Kind::Fill { a, b, angle, .. } => {
            let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
            let size = pt((b.x - a.x).abs(), (b.y - a.y).abs());
            let ring = pad_outline(c, *angle, pcb::PadShape::Rect, size);
            v.fill(&[&ring], col, alpha);
        }
        pcb::Kind::Region { polygon, kind, .. } => {
            let mut rings: Vec<&[Point]> = vec![&polygon.outline];
            rings.extend(polygon.holes.iter().map(Vec::as_slice));
            if is_copper_region(*kind) {
                v.fill(&rings, col, alpha);
            } else {
                // A cutout or keepout is an area without copper: its edge and a light hatch, so
                // what lies under it still shows.
                let w = v.canvas.hairline();
                for ring in rings {
                    v.polyline(ring, w, col, alpha, true);
                }
                for line in hatch(polygon).chunks_exact(2) {
                    v.polyline(line, w, col, alpha.min(HATCH_ALPHA), false);
                }
            }
        }
        pcb::Kind::Pour(p) => {
            if p.fill.is_empty() {
                v.polyline(&p.outline, 1.0, col, 160, true);
            }
            for poly in &p.fill {
                let mut rings: Vec<&[Point]> = vec![&poly.outline];
                rings.extend(poly.holes.iter().map(Vec::as_slice));
                v.fill(&rings, col, alpha);
            }
        }
        pcb::Kind::Text(t) if !t.font.is_stroke() => {
            for poly in coppercraft_shapes::font::board_outline(t) {
                let mut rings: Vec<&[Point]> = vec![&poly.outline];
                rings.extend(poly.holes.iter().map(Vec::as_slice));
                v.fill(&rings, col, alpha);
            }
        }
        pcb::Kind::Text(t) => {
            let w = v.len(t.stroke);
            v.segments(&coppercraft_shapes::font::board_text(t), w, col);
        }
        pcb::Kind::Dimension(d) => d.shapes().iter().for_each(|s| draw_board_prim(v, s, col, alpha)),
    }
}

// ---- schematic

/// Schematic colours, shared by the app canvas and the sheet pictures so the two never drift.
/// They are Altium's defaults for a new object of each kind.
pub mod sch_palette {
    pub const WIRE: u32 = 0x000080;
    /// Signal harnesses and their connectors: our own teal, so a harness never reads as a bus.
    pub const HARNESS: u32 = 0x00776B;
    pub const HARNESS_FILL: u32 = 0xD9F2EE;
    /// A symbol's rectangle: dark red on pale yellow.
    pub const BODY_FILL: u32 = 0xFFFFB0;
    pub const BODY_LINE: u32 = 0x800000;
    /// A symbol's lines, arcs, polylines and polygons.
    pub const SYMBOL_LINE: u32 = 0x0000FF;
    pub const DRAWING: u32 = 0x0000FF;
    pub const DRAWING_FILL: u32 = 0xE8F0FF;
    pub const DIRECTIVE: u32 = 0xC00000;
    pub const PIN: u32 = 0x000000;
    pub const NET_LABEL: u32 = 0x800000;
    pub const POWER: u32 = 0x800000;
    pub const PORT_FILL: u32 = 0xFFFF80;
    pub const PORT_LINE: u32 = 0x800000;
    pub const PORT_TEXT: u32 = 0x800000;
    pub const SHEET_FILL: u32 = 0x80FF80;
    pub const SHEET_LINE: u32 = 0x800000;
    /// A sheet symbol's designator and file name.
    pub const SHEET_TEXT: u32 = 0x000080;
    pub const ENTRY_FILL: u32 = 0xFFFF80;
    pub const ENTRY_LINE: u32 = 0x800000;
    /// Designators, comments and other visible parameters, and free text.
    pub const DESIGNATOR: u32 = 0x000080;
    pub const PARAMETER: u32 = 0x000080;

    #[cfg(test)]
    mod tests {
        use super::*;
        /// Altium stores colours as B<<16 | G<<8 | R.
        fn altium(c: u32) -> u32 { (c & 0xFF) << 16 | (c & 0xFF00) | c >> 16 }

        #[test]
        fn defaults_match_altium() {
            assert_eq!(altium(8_388_608), WIRE);
            assert_eq!(altium(128), NET_LABEL);
            assert_eq!(altium(128), POWER);
            assert_eq!(altium(8_454_143), PORT_FILL);
            assert_eq!(altium(8_454_016), SHEET_FILL);
            assert_eq!(altium(11_599_871), BODY_FILL);
            assert_eq!(altium(16_711_680), SYMBOL_LINE);
            assert_eq!(altium(8_388_608), DESIGNATOR);
        }
    }
}
use sch_palette::*;
use coppercraft_model::sch_look as look;
const BLANKET_LINE: u32 = 0x1F5FA8;
const MASK: u32 = 0xB0B0B0;
const MASK_LINE: u32 = 0x808080;
/// The paper colour of a sheet picture.
pub const SHEET_BG: u32 = coppercraft_model::frame::PAPER;
/// The thinnest schematic line drawn.
const THIN: Coord = look::LINE_W;

fn anchor(j: sch::Justify) -> (f64, f64) {
    use sch::Justify::*;
    match j {
        BottomLeft => (0.0, 0.0),
        BottomCentre => (0.5, 0.0),
        BottomRight => (1.0, 0.0),
        MiddleLeft => (0.0, 0.5),
        MiddleCentre => (0.5, 0.5),
        MiddleRight => (1.0, 0.5),
        TopLeft => (0.0, 1.0),
        TopCentre => (0.5, 1.0),
        TopRight => (1.0, 1.0),
    }
}

/// The area a sheet's objects cover.
pub fn sheet_extent(sheet: &sch::Sheet) -> Rect {
    let mut r = Rect::EMPTY;
    for item in &sheet.items {
        match &item.kind {
            sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => points.iter().for_each(|q| r.add(*q)),
            sch::Kind::Component(c) => {
                r.add(c.placement.at);
                c.symbol.pins.iter().for_each(|p| r.add(c.placement.apply(p.hot())));
            }
            sch::Kind::NetLabel(l) => r.add(l.at),
            sch::Kind::PowerPort(p) => {
                r.add(p.at);
                r.add(Point::polar(p.at, 5_842_000, p.angle));
            }
            sch::Kind::Junction { at } | sch::Kind::NoErc { at, .. } => r.add(*at),
            sch::Kind::Port(p) => p.shape().into_iter().for_each(|q| r.add(q)),
            sch::Kind::SheetSymbol(s) => {
                r.add(s.at);
                r.add(s.at + pt(s.size.x, -s.size.y));
            }
            sch::Kind::HarnessConnector(c) => {
                r.add(c.at);
                r.add(c.at + pt(c.size.x, -c.size.y));
            }
            sch::Kind::Text(t) => r.add(t.at),
            sch::Kind::BusEntry { a, b } => {
                r.add(*a);
                r.add(*b);
            }
            sch::Kind::Shape(s) => r = r.union(s.bbox()),
            sch::Kind::TextFrame(f) => {
                let (lo, hi) = f.shown_box();
                r = r.union(Rect::new(lo, hi));
            }
            sch::Kind::Image(m) => r = r.union(Rect::new(m.a, m.b)),
            sch::Kind::ParameterSet(p) => r.add(p.at),
            sch::Kind::CompileMask { a, b } => r = r.union(Rect::new(*a, *b)),
            sch::Kind::Blanket(b) => r = r.union(b.bbox()),
        }
    }
    // Text reaches past the points above: a long note or a part's value must not be cut off.
    for t in sch::sheet_texts(sheet) {
        r.add(t.rect.min);
        r.add(t.rect.max);
    }
    r
}

/// Sheet `i` of `project` as a PNG, pictures and port cross references included.
pub fn sheet_png(project: &coppercraft_model::Project, i: usize, size: u32) -> Result<Vec<u8>, String> {
    let sheet = project.sheets.get(i).ok_or_else(|| format!("no sheet {i}"))?;
    let images: &Images = &project.images;
    let extent = sheet_extent(sheet);
    if extent.is_empty() {
        return Err(format!("sheet `{}` is empty: place parts first (sch.place.part)", sheet.name));
    }
    let extent = extent.inflate(5_080_000);
    let mut pm = png_view(extent, size, coppercraft_model::frame::paper_color(sheet)).ok_or("picture too large")?;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let mut v = View::fit(&mut pm, extent, (MARGIN_PX, MARGIN_PX, w - 2.0 * MARGIN_PX, h - 2.0 * MARGIN_PX), true, false).with_images(images);
    draw_sheet(&mut v, sheet);
    draw_port_xrefs(&mut v, project, i);
    encode(&pm)
}

/// The port cross references of sheet `i`, if it shows them ([`coppercraft_connect::xref`]).
pub fn draw_port_xrefs(v: &mut View, project: &coppercraft_model::Project, i: usize) {
    let thin = v.len(THIN).max(v.px(1.0));
    for x in coppercraft_connect::xref::port_xrefs(project, i) {
        v.text(&x.text, x.at, look::TEXT_H, 0.0, false, anchor(x.justify), thin, PORT_TEXT);
    }
}

/// The PDF layer an object is drawn on (what Altium's Smart PDF lists as layers).
fn pdf_layer(k: &sch::Kind) -> &'static str {
    match k {
        sch::Kind::Component(_) => "Components",
        sch::Kind::Wire { .. } | sch::Kind::Junction { .. } | sch::Kind::BusEntry { .. } => "Wires",
        sch::Kind::Bus { .. } => "Buses",
        sch::Kind::SignalHarness { .. } | sch::Kind::HarnessConnector(_) => "Harnesses",
        sch::Kind::NetLabel(_) => "Net Labels",
        sch::Kind::PowerPort(_) => "Power Ports",
        sch::Kind::Port(_) => "Ports",
        sch::Kind::SheetSymbol(_) => "Sheet Symbols",
        sch::Kind::Shape(_) | sch::Kind::Text(_) | sch::Kind::TextFrame(_) | sch::Kind::Image(_) => "Text and Shapes",
        sch::Kind::NoErc { .. } | sch::Kind::ParameterSet(_) | sch::Kind::Blanket(_) | sch::Kind::CompileMask { .. } => "Directives",
    }
}

/// Everything on a sheet, in Altium's default schematic colours (the paper is the caller's).
pub fn draw_sheet(v: &mut View, sheet: &sch::Sheet) {
    v.box_bottom = true;
    let thin = v.len(THIN).max(v.px(1.0));
    let room = sch::LabelRoom::new(sheet);
    for item in &sheet.items {
        if matches!(item.kind, sch::Kind::Component(_) | sch::Kind::Shape(_) | sch::Kind::TextFrame(_) | sch::Kind::Blanket(_) | sch::Kind::CompileMask { .. }) {
            v.canvas.layer(Some(pdf_layer(&item.kind)));
        }
        v.tint = item_tint(item);
        match &item.kind {
            sch::Kind::Component(c) => component(v, c, room.labels(c), &sheet.system_font),
            sch::Kind::Shape(s) => sheet_shape(v, s, &sheet.params),
            sch::Kind::TextFrame(f) => text_frame(v, f),
            sch::Kind::Image(m) => image(v, m, thin),
            sch::Kind::Blanket(bl) => blanket(v, bl, thin, &sheet.system_font),
            sch::Kind::CompileMask { a, b } => {
                let r = [*a, pt(b.x, a.y), *b, pt(a.x, b.y)];
                v.fill(&[&r], MASK, 60);
                v.polyline(&r, thin, MASK_LINE, 255, true);
            }
            _ => {}
        }
    }
    for item in &sheet.items {
        if !matches!(item.kind, sch::Kind::Component(_) | sch::Kind::Shape(_) | sch::Kind::TextFrame(_) | sch::Kind::Blanket(_) | sch::Kind::CompileMask { .. }) {
            v.canvas.layer(Some(pdf_layer(&item.kind)));
        }
        v.tint = item_tint(item);
        match &item.kind {
            sch::Kind::Wire { points, style } => v.polyline(points, if style.width.is_some() { v.len(style.width_nm(THIN)).max(v.px(1.0)) } else { thin }, style.color.unwrap_or(WIRE), 255, false),
            sch::Kind::Bus { points, style } => v.polyline(points, v.len(style.width_nm(look::BUS_W)).max(v.px(2.0)), style.color.unwrap_or(WIRE), 255, false),
            sch::Kind::SignalHarness { points, name } => {
                v.polyline(points, v.len(look::HARNESS_W).max(v.px(4.0)), item.style.color.unwrap_or(HARNESS), 255, false);
                if let Some(q) = points.first() {
                    v.text(name, *q + pt(0, 254_000), look::TEXT_H, 0.0, false, (0.0, 0.0), thin, HARNESS);
                }
            }
            sch::Kind::HarnessConnector(c) => {
                use coppercraft_connect::harness::{entry_point, entry_side, exit_point};
                let r = [c.at, c.at + pt(c.size.x, 0), c.at + pt(c.size.x, -c.size.y), c.at - pt(0, c.size.y)];
                v.fill(&[&r], HARNESS_FILL, 255);
                v.polyline(&r, thin, HARNESS, 255, true);
                v.text(&c.type_name, c.at + pt(0, 254_000), look::TEXT_H, 0.0, false, (0.0, 0.0), thin, HARNESS);
                let (inward, anchor) = match entry_side(c) {
                    sch::Side::Left => (pt(1_524_000, 0), (0.0, 0.5)),
                    sch::Side::Right => (pt(-1_524_000, 0), (1.0, 0.5)),
                    sch::Side::Top => (pt(0, -1_524_000), (0.5, 1.0)),
                    sch::Side::Bottom => (pt(0, 1_524_000), (0.5, 0.0)),
                };
                for e in &c.entries {
                    let at = entry_point(c, e);
                    v.disc(at, 508_000, v.px(3.0), HARNESS, 255);
                    v.text(&e.name, at + inward, look::TEXT_H, 0.0, false, anchor, thin, HARNESS);
                }
                v.disc(exit_point(c), 762_000, v.px(4.0), HARNESS, 255);
            }
            sch::Kind::BusEntry { a, b } => v.polyline(&[*a, *b], thin, WIRE, 255, false),
            sch::Kind::Junction { at } => v.disc(*at, look::JUNCTION_R, v.px(2.5), WIRE, 255),
            sch::Kind::NoErc { at, violation } => {
                let d = 762_000;
                v.polyline(&[*at - pt(d, d), *at + pt(d, d)], v.px(1.5), 0xFF0000, 255, false);
                v.polyline(&[*at - pt(d, -d), *at + pt(d, -d)], v.px(1.5), 0xFF0000, 255, false);
                if violation.is_some() {
                    let corners = [*at + pt(-d, -d), *at + pt(-d, d), *at + pt(d, d), *at + pt(d, -d)];
                    v.polyline(&corners, v.px(1.5), 0xFF0000, 255, true);
                }
            }
            sch::Kind::NetLabel(l) => {
                // Upright, just off the hot spot, where the canvas draws it and `Label::rect` hits it.
                let (angle, anchor) = l.readable();
                v.name_in(&l.font, sch::LabelPlace { text: l.text.clone(), at: l.box_bottom(), anchor, size: l.height(), angle, flipped: false }, thin, NET_LABEL);
            }
            sch::Kind::PowerPort(pp) => power_port(v, pp, thin),
            sch::Kind::Port(p) => {
                let r = p.shape();
                v.fill(&[&r], PORT_FILL, 255);
                v.polyline(&r, thin, PORT_LINE, 255, true);
                let (at, angle, anchor) = p.text_place(look::TEXT_GAP);
                // The item's colour is the outline's.
                v.tint.color = None;
                v.name_in(&p.font.face, sch::LabelPlace { text: p.name.clone(), at, anchor: (anchor, 0.5), size: p.font.height(), angle, flipped: false }, thin, p.text_color.unwrap_or(PORT_TEXT));
            }
            sch::Kind::SheetSymbol(s) => {
                let r = [s.at, s.at + pt(s.size.x, 0), s.at + pt(s.size.x, -s.size.y), s.at - pt(0, s.size.y)];
                v.fill(&[&r], SHEET_FILL, 255);
                v.polyline(&r, thin, SHEET_LINE, 255, true);
                v.tint.color = None;
                v.text_in(&s.name_font.face, &s.name, s.at + pt(0, look::TEXT_GAP), s.name_font.height(), 0.0, (0.0, 0.0), thin, SHEET_TEXT);
                v.text_in(&s.file_font.face, &s.file, s.at - pt(0, s.size.y + look::TEXT_GAP), s.file_font.height(), 0.0, (0.0, 1.0), thin, SHEET_TEXT);
                for e in &s.entries {
                    let h = e.font.height();
                    let el = sch::entry_look(s, e, h);
                    v.fill(&[el.outline()], ENTRY_FILL, 255);
                    v.polyline(el.outline(), thin, ENTRY_LINE, 255, true);
                    v.name_in(&e.font.face, sch::LabelPlace { text: e.name.clone(), at: el.text_at, anchor: el.anchor, size: h, angle: el.angle, flipped: false }, thin, ENTRY_LINE);
                }
            }
            sch::Kind::Text(t) => v.text_in(&t.font, &coppercraft_model::params::special(&t.text, &[&sheet.params]), t.at, look::text_height(t.size), t.angle, anchor(t.justify), thin, DESIGNATOR),
            sch::Kind::ParameterSet(p) => parameter_set(v, p, thin, &sheet.system_font),
            sch::Kind::Component(_) | sch::Kind::Shape(_) | sch::Kind::TextFrame(_) | sch::Kind::CompileMask { .. } | sch::Kind::Blanket(_) | sch::Kind::Image(_) => {}
        }
    }
    v.tint = sch::Style::default();
    v.canvas.layer(Some("Wires"));
    for q in sch::junction_points(sheet) {
        v.disc(q, look::JUNCTION_R, v.px(2.5), WIRE, 255);
    }
    v.canvas.layer(None);
    v.box_bottom = false;
}

/// What an item is drawn with: its own colours and line style (a part's symbol and a blanket's
/// edge are drawn by their own code).
fn item_tint(item: &sch::Item) -> sch::Style {
    match item.kind {
        sch::Kind::Component(_) => sch::Style::default(),
        _ => item.style,
    }
}

/// On and off lengths (canvas units) of a line style, for a line `width` wide; None for solid.
fn dash_pattern(d: sch::Dash, width: f32) -> Option<Vec<f32>> {
    let u = width.max(0.01);
    match d {
        sch::Dash::Solid => None,
        // Measured from Altium's own PDF: a dash is 3.6 line widths, the gap 2.4 (a 10 mil line is 36 mil on, 24 off).
        sch::Dash::Dashed => Some(vec![3.6 * u, 2.4 * u]),
        sch::Dash::Dotted => Some(vec![u, 2.4 * u]),
        sch::Dash::DashDot => Some(vec![3.6 * u, 2.4 * u, u, 2.4 * u]),
    }
}

/// The dashes of a path: alternate on and off lengths from `pattern`, starting on at its start.
fn dash_path(p: &[Xy], close: bool, pattern: &[f32]) -> Vec<Vec<Xy>> {
    let mut pts = p.to_vec();
    if close && let Some(&first) = p.first() {
        pts.push(first);
    }
    let (mut out, mut cur): (Vec<Vec<Xy>>, Vec<Xy>) = (vec![], vec![]);
    let (mut k, mut left) = (0, pattern[0]);
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let mut t = 0.0;
        while len - t > 1e-6 {
            let step = left.min(len - t);
            let at = |s: f32| (a.0 + (b.0 - a.0) * s / len, a.1 + (b.1 - a.1) * s / len);
            if k % 2 == 0 {
                if cur.is_empty() {
                    cur.push(at(t));
                }
                cur.push(at(t + step));
            }
            t += step;
            left -= step;
            if left <= 1e-6 {
                if k % 2 == 0 && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                k = (k + 1) % pattern.len();
                left = pattern[k];
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// One of a part's texts; one Altium keeps upside down turns about the anchor it was set by.
fn label(v: &mut View, font: &coppercraft_model::pcb::TextFont, l: &sch::LabelPlace, width: f32, rgb: u32) {
    let (angle, anchor) = if l.flipped { (l.angle + 180.0, (1.0 - l.anchor.0, 1.0 - l.anchor.1)) } else { (l.angle, l.anchor) };
    v.as_is = l.flipped;
    v.text_in(font, &l.text, l.at, l.size, angle, anchor, width, rgb);
    v.as_is = false;
}

/// `pins` is the sheet's system font, which pin names and numbers are drawn in.
fn component(v: &mut View, c: &sch::Component, labels: (sch::LabelPlace, Option<sch::LabelPlace>), pins: &sch::Font) {
    let f = |q: Point| c.placement.apply(q);
    let thin = v.len(THIN).max(v.px(1.0));
    for (i, s) in c.symbol.shapes.iter().enumerate() {
        v.tint = c.symbol.style(i);
        match s {
            // The designator and comment are placed by `sch::component_labels`, clear of the pins.
            sch::Shape::Text(t) if t.text.contains(".Designator") => {}
            sch::Shape::Text(t) => v.text_in(&t.font, &t.text, f(t.at), look::text_height(t.size), t.angle + c.placement.rotation, anchor(t.justify), thin, DESIGNATOR),
            _ => shape(v, s, &f),
        }
    }
    v.tint = sch::Style::default();
    for pin in c.symbol.pins.iter().filter(|p| !p.hidden && (p.part == 0 || p.part == c.part)) {
        let (a, b) = (f(pin.at), f(pin.hot()));
        v.polyline(&[a, b], thin, PIN, 255, false);
        let number_h = pin.number_height(pins);
        let n = look::pin_number(a, b, pin.number.chars().count(), number_h);
        if !pin.hide_number {
            v.text_in(&pins.face, &pin.number, n.at, number_h, n.angle, n.anchor, thin * 0.8, PIN);
        }
        if let Some(l) = sch::pin_label(&c.symbol, pin, &c.placement) {
            let h = pin.name_height(pins);
            v.name_in(&pins.face, sch::LabelPlace { text: pin.name.clone(), at: l.at, anchor: l.anchor, size: h, angle: l.angle, flipped: false }, thin * 0.8, PIN);
        }
    }
    let (d, val) = labels;
    // The designator, value and parameters are set in the sheet's system font, as Altium prints them.
    // A font chosen for one text wins over the sheet's.
    let face = |name| Some(coppercraft_model::part_text::get(c, name).font).filter(|f| !f.is_default()).unwrap_or_else(|| pins.face.clone());
    label(v, &face(coppercraft_model::part_text::DESIGNATOR_TEXT), &d, thin, DESIGNATOR);
    if let Some(val) = val {
        label(v, &face(coppercraft_model::part_text::COMMENT_TEXT), &val, thin, PARAMETER);
    }
    // Visible parameters, each its own text as in Altium.
    for (_, l) in coppercraft_model::params::component_params(c) {
        label(v, &pins.face, &l, thin, PARAMETER);
    }
}

fn shape(v: &mut View, s: &sch::Shape, f: &dyn Fn(Point) -> Point) {
    let w = |v: &View, width: Coord| v.len(width.max(THIN)).max(v.px(1.0));
    match s {
        sch::Shape::Line { a, b, width } => {
            let w = w(v, *width);
            v.polyline(&[f(*a), f(*b)], w, SYMBOL_LINE, 255, false);
        }
        sch::Shape::Polyline { points, width } => {
            let pts: Vec<Point> = points.iter().map(|q| f(*q)).collect();
            let w = w(v, *width);
            v.polyline(&pts, w, SYMBOL_LINE, 255, false);
        }
        sch::Shape::Bezier { points, width } => {
            let pts: Vec<Point> = sch::bezier(points).into_iter().map(f).collect();
            let w = w(v, *width);
            v.polyline(&pts, w, SYMBOL_LINE, 255, false);
        }
        sch::Shape::Polygon { points, width, filled } => {
            let pts: Vec<Point> = points.iter().map(|q| f(*q)).collect();
            v.fill(&[&pts], if *filled { SYMBOL_LINE } else { BODY_FILL }, 255);
            let w = w(v, *width);
            v.polyline(&pts, w, SYMBOL_LINE, 255, true);
        }
        sch::Shape::Rect { a, b, width, filled } => {
            let pts = [*a, pt(b.x, a.y), *b, pt(a.x, b.y)].map(f);
            v.fill(&[&pts], if *filled { BODY_LINE } else { BODY_FILL }, 255);
            let w = w(v, *width);
            v.polyline(&pts, w, BODY_LINE, 255, true);
        }
        sch::Shape::RoundRect { a, b, radius, width, filled } => {
            let pts: Vec<Point> = sch::round_rect(*a, *b, *radius).into_iter().map(f).collect();
            v.fill(&[&pts], if *filled { BODY_LINE } else { BODY_FILL }, 255);
            let w = w(v, *width);
            v.polyline(&pts, w, BODY_LINE, 255, true);
        }
        sch::Shape::Arc { arc, width } => {
            let pts: Vec<Point> = arc.flatten(25_400).into_iter().map(f).collect();
            let w = w(v, *width);
            v.polyline(&pts, w, SYMBOL_LINE, 255, false);
        }
        sch::Shape::Ellipse { centre, radius, width, filled } => {
            let pts: Vec<Point> = (0..32)
                .map(|i| {
                    let t = f64::from(i) / 32.0 * std::f64::consts::TAU;
                    f(*centre + pt((radius.x as f64 * t.cos()) as Coord, (radius.y as f64 * t.sin()) as Coord))
                })
                .collect();
            if *filled {
                v.fill(&[&pts], BODY_FILL, 255);
            }
            let w = w(v, *width);
            v.polyline(&pts, w, BODY_LINE, 255, true);
        }
        sch::Shape::Text(_) => {}
    }
}

/// A drawing shape on a sheet: outlines in blue, closed shapes filled pale only when `filled`
/// (a symbol's shapes use the body colours instead).
fn sheet_shape(v: &mut View, s: &sch::Shape, params: &[coppercraft_model::Param]) {
    let w = |v: &View, width: Coord| v.len(width.max(THIN)).max(v.px(1.0));
    let (ring, width, filled): (Vec<Point>, Coord, bool) = match s {
        sch::Shape::Rect { a, b, width, filled } => (vec![*a, pt(b.x, a.y), *b, pt(a.x, b.y)], *width, *filled),
        sch::Shape::RoundRect { a, b, radius, width, filled } => (sch::round_rect(*a, *b, *radius), *width, *filled),
        sch::Shape::Polygon { points, width, filled } => (points.clone(), *width, *filled),
        sch::Shape::Ellipse { centre, radius, width, filled } => (ellipse(*centre, *radius), *width, *filled),
        sch::Shape::Line { a, b, width } => return v.polyline(&[*a, *b], w(v, *width), DRAWING, 255, false),
        sch::Shape::Polyline { points, width } => return v.polyline(points, w(v, *width), DRAWING, 255, false),
        sch::Shape::Bezier { points, width } => return v.polyline(&sch::bezier(points), w(v, *width), DRAWING, 255, false),
        sch::Shape::Arc { arc, width } => return v.polyline(&arc.flatten(25_400), w(v, *width), DRAWING, 255, false),
        sch::Shape::Text(t) => return v.text_in(&t.font, &coppercraft_model::params::special(&t.text, &[params]), t.at, look::text_height(t.size), t.angle, anchor(t.justify), v.len(THIN).max(v.px(1.0)), DESIGNATOR),
    };
    if filled || v.tint.fill.is_some() {
        v.fill(&[&ring], DRAWING_FILL, 255);
    }
    let w = w(v, width);
    v.polyline(&ring, w, DRAWING, 255, true);
}

fn ellipse(centre: Point, radius: Point) -> Vec<Point> {
    (0..48).map(|i| {
        let t = f64::from(i) / 48.0 * std::f64::consts::TAU;
        centre + pt((radius.x as f64 * t.cos()) as Coord, (radius.y as f64 * t.sin()) as Coord)
    }).collect()
}

/// A text frame (word-wrapped text in a box) or a note (yellow, folded corner, author).
/// A picture: the stored PNG when the view has it, else just the outline so the place shows.
fn image(v: &mut View, m: &sch::Image, thin: f32) {
    let (lo, hi) = (pt(m.a.x.min(m.b.x), m.a.y.min(m.b.y)), pt(m.a.x.max(m.b.x), m.a.y.max(m.b.y)));
    let drawn = match v.images.and_then(|i| i.get(&m.hash)) {
        Some(png) => {
            let (p, q) = (v.xy(lo), v.xy(hi));
            v.canvas.image(png, p, q, m.keep_aspect)
        }
        None => false,
    };
    if m.border || !drawn {
        v.polyline(&[lo, pt(hi.x, lo.y), hi, pt(lo.x, hi.y)], thin, DRAWING, 255, true);
    }
}

fn text_frame(v: &mut View, f: &sch::TextFrame) {
    let thin = v.len(THIN).max(v.px(1.0));
    let (lo, hi) = f.corners();
    let (ring, fold) = f.outline();
    let (paper, ink) = f.box_colours((DRAWING_FILL, DRAWING));
    if f.note || f.fill {
        v.fill(&[&ring], paper, 255);
    }
    if f.note || f.border {
        let border = f.style.border_width.map_or(thin, |w| v.len(w.nm()).max(v.px(1.0)));
        v.polyline(&ring, border, ink, 255, true);
    }
    if let Some(fold) = fold {
        v.polyline(&fold, thin, ink, 255, false);
    }
    // The item's colour is the box's; the text has its own.
    v.tint.color = None;
    let lines = coppercraft_shapes::ttf::frame_lines(f, hi.x - lo.x - 2 * f.margin().0);
    for (line, (at, ax)) in lines.iter().zip(f.line_places(lines.len())) {
        v.text_in(&f.font, line, at, f.size, 0.0, (ax, 1.0), thin, f.color.unwrap_or(DESIGNATOR));
        if f.style.underline {
            v.polyline(&coppercraft_shapes::ttf::underline(f, line, at, ax), thin, f.color.unwrap_or(DESIGNATOR), 255, false);
        }
    }
    // Altium keeps the author of a note off the printed page, so only the note text is drawn.
}

/// A blanket: its dashed outline in the item's colour, the triangle at the top left and the
/// directive as an "i" circle on a stem with its name beside it, as Altium prints them.
fn blanket(v: &mut View, bl: &sch::Blanket, thin: f32, font: &sch::Font) {
    let tint = v.tint;
    let colour = tint.color.unwrap_or(BLANKET_LINE);
    let edge = v.len(look::BLANKET_W).max(v.px(1.0));
    let dash = v.len(look::BLANKET_DASH).max(2.0 * edge);
    let ring: Vec<Xy> = bl.points.iter().map(|q| v.xy(*q)).collect();
    let dashes = dash_path(&ring, true, &[dash, dash]);
    v.canvas.stroke(&dashes.iter().map(|d| &d[..]).collect::<Vec<_>>(), false, edge, colour, 255);
    let Some(l) = look::blanket(bl) else { return };
    v.tint = sch::Style { dash: sch::Dash::Solid, ..tint };
    v.polyline(&l.triangle, edge, colour, 204, true);
    if bl.name.is_empty() && bl.tag.is_none() {
        return;
    }
    let w = v.len(10 * 25_400).max(v.px(1.0));
    if bl.is_diff_pair() {
        for line in look::diff_pair(l.stem[0], bl.tag.map_or(90.0, |t| t.1)) {
            v.polyline(&line, w, colour, 255, false);
        }
        return;
    }
    v.polyline(&l.stem, w, colour, 255, false);
    v.ring(l.circle.0, l.circle.1, w, colour);
    v.text_in(&font.face, "i", l.circle.0, font.height(), 0.0, (0.5, 0.5), thin, colour);
    if !bl.name.is_empty() {
        v.text_in(&font.face, &bl.name, l.label, font.height(), 0.0, l.anchor, thin, colour);
    }
    v.tint = tint;
}

/// A parameter set: the "i" circle on a stem, its name and its visible parameters, in the
/// sheet's system font; a differential pair directive is just its symbol.
fn parameter_set(v: &mut View, p: &sch::ParameterSet, thin: f32, font: &sch::Font) {
    let w = v.len(10 * 25_400).max(v.px(1.0));
    if p.is_diff_pair() {
        let w = v.len(14 * 25_400).max(v.px(1.0));
        for (i, l) in look::diff_pair(p.at, p.angle).iter().enumerate() {
            v.polyline(l, if i == 0 { thin } else { w }, DIRECTIVE, 255, false);
        }
        return;
    }
    let l = look::directive(p.at, p.angle);
    let h = font.height();
    v.polyline(&l.stem, w, DIRECTIVE, 255, false);
    v.ring(l.circle.0, l.circle.1, w, DIRECTIVE);
    v.text_in(&font.face, "i", l.circle.0, h, 0.0, (0.5, 0.5), thin, DIRECTIVE);
    let shown = p.params.iter().filter(|q| !p.hidden.contains(&q.name)).map(|q| format!("{}={}", q.name, q.value));
    let mut at = l.label;
    for line in std::iter::once(p.name.clone()).filter(|n| !n.is_empty()).chain(shown) {
        v.text_in(&font.face, &line, at, h, 0.0, l.anchor, thin, DIRECTIVE);
        at = at - pt(0, h);
    }
}

fn power_port(v: &mut View, pp: &sch::PowerPort, thin: f32) {
    let l = look::power_port(pp);
    for [a, b] in &l.lines {
        v.polyline(&[*a, *b], thin, POWER, 255, false);
    }
    if let Some((c, r)) = l.ring {
        v.ring(c, r, thin, POWER);
    }
    if pp.show_net {
        // In the stroke font the look places the baseline itself, so the name is not lifted by its descent.
        let lifted = v.box_bottom;
        v.box_bottom &= !pp.font.face.is_stroke();
        v.name_in(&pp.font.face, sch::LabelPlace { text: pp.net.clone(), at: l.label, anchor: l.anchor, size: pp.font.height(), angle: 0.0, flipped: false }, thin, POWER);
        v.box_bottom = lifted;
    }
}

#[cfg(test)]
mod text_gap_tests {
    use super::*;
    use coppercraft_model::geom::pt;
    use coppercraft_model::pcb::TextFont;

    const MIL: i64 = 25_400;

    #[test]
    fn net_label_text_clears_its_wire_in_every_rotation() {
        for angle in [0.0, 90.0, 180.0, 270.0] {
            let mut l = sch::Label { at: pt(100 * MIL, 100 * MIL), text: "USB_D-".into(), angle, size: 0, justify: Default::default(), font: TextFont::Stroke };
            let (drawn, anchor) = l.readable();
            // How far `p` is off the wire, on the side the text is read from above.
            let above = |l: &sch::Label, p: Point| if drawn == 0.0 { p.y - l.at.y } else { l.at.x - p.x };
            assert_eq!(above(&l, l.box_bottom()), 15 * MIL / 2, "{angle}");
            assert!(l.rect().contains(l.at), "{angle}");
            // A TrueType face stands its box on the point, where Altium has it.
            l.font = TextFont::TrueType { family: "Liberation Sans".into(), bold: false, italic: false };
            assert_eq!(l.box_bottom(), l.at, "{angle}");
            let glyphs = coppercraft_shapes::ttf::placed(&l.text, "Liberation Sans", false, false, l.height(), l.baseline(), drawn, anchor);
            let lowest = glyphs.iter().flat_map(|g| &g.outline).map(|&p| above(&l, p)).min().expect("glyphs");
            assert!((0..30 * MIL).contains(&lowest), "{angle}: {lowest}");
        }
    }

    #[test]
    fn power_names_keep_a_small_even_gap_from_their_symbol() {
        let port = |net: &str, angle: f64| sch::PowerPort { at: pt(0, 0), net: net.into(), style: sch::PowerStyle::Bar, angle, show_net: true, label: pt(0, 0), font: Default::default() };
        // The bar is 100 mil out; the name starts 20 mil past it, whichever way the port points.
        for (angle, at) in [(0.0, pt(120 * MIL, 0)), (90.0, pt(0, 120 * MIL)), (180.0, pt(-120 * MIL, 0)), (270.0, pt(0, -120 * MIL))] {
            assert_eq!(look::power_label(&port("VBUS", angle)).0, at, "{angle}");
        }
        // Above the symbol an underscore hangs below the baseline, so the baseline sits higher.
        assert!(look::power_label(&port("USB_D-", 90.0)).0.y > 130 * MIL);
        // An imported (TrueType) name stays where Altium puts it.
        let mut p = port("VBUS", 90.0);
        p.font.face = coppercraft_model::pcb::TextFont::TrueType { family: "Times New Roman".into(), bold: false, italic: false };
        assert_eq!(look::power_label(&p).0, pt(0, 110 * MIL));
    }
}

#[cfg(test)]
mod dash_tests {
    use super::*;

    #[test]
    fn a_dashed_line_is_cut_into_dashes_and_a_dotted_one_into_dots() {
        let line = [(0.0, 0.0), (120.0, 0.0)];
        assert_eq!(dash_pattern(sch::Dash::Solid, 1.0), None);
        let dashes = dash_path(&line, false, &dash_pattern(sch::Dash::Dashed, 1.0).unwrap());
        assert_eq!(dashes.len(), 20, "3.6 on, 2.4 off along 120");
        assert!((dashes[0][1].0 - 3.6).abs() < 1e-4);
        assert!((dashes[1][0].0 - 6.0).abs() < 1e-4);
        let dots = dash_path(&line, false, &dash_pattern(sch::Dash::Dotted, 1.0).unwrap());
        assert!((35..=36).contains(&dots.len()), "{}", dots.len());
        // The pattern runs on round a corner and round a closed outline.
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let closed: f32 = dash_path(&square, true, &[3.0, 1.0]).iter().map(|d| d.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f32>()).sum();
        assert!((closed - 30.0).abs() < 1.0, "three quarters of the 40 round: {closed}");
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    /// Records where each line of text goes.
    #[derive(Default)]
    struct Lines(Vec<(String, i64, f32)>);
    impl Canvas for Lines {
        fn stroke(&mut self, _: &[&[Xy]], _: bool, _: f32, _: u32, _: u8) {}
        fn fill(&mut self, _: &[&[Xy]], _: u32, _: u8) {}
        fn disc(&mut self, _: Xy, _: f32, _: u32, _: u8) {}
        fn ring(&mut self, _: Xy, _: f32, _: f32, _: u32) {}
        fn hairline(&self) -> f32 {
            1.0
        }
        fn font_text(&mut self, s: &str, at: Xy, _: f32, angle: f32, _: (f32, f32), _: u32) -> bool {
            self.0.push((s.into(), at.1.round() as i64, angle));
            true
        }
        fn styled_text(&mut self, s: &str, at: Xy, size: f32, angle: f32, anchor: (f32, f32), rgb: u32, _: &pdf::Style) -> bool {
            self.font_text(s, at, size, angle, anchor, rgb)
        }
    }

    /// Records the lowest point filled, on a canvas with no fonts and y down, as a PNG is.
    struct Lowest(f32);
    impl Canvas for Lowest {
        fn stroke(&mut self, _: &[&[Xy]], _: bool, _: f32, _: u32, _: u8) {}
        fn fill(&mut self, rings: &[&[Xy]], _: u32, _: u8) {
            self.0 = rings.iter().copied().flatten().fold(self.0, |low, p| low.max(p.1));
        }
        fn disc(&mut self, _: Xy, _: f32, _: u32, _: u8) {}
        fn ring(&mut self, _: Xy, _: f32, _: f32, _: u32) {}
        fn hairline(&self) -> f32 {
            1.0
        }
    }

    /// An imported power name, net label or note stands at the same height in a PNG as in a PDF (#437).
    #[test]
    fn a_name_in_a_named_face_stands_as_high_in_a_png_as_in_a_pdf() {
        const MIL: i64 = 25_400;
        let face = coppercraft_model::pcb::TextFont::TrueType { family: "Times New Roman".into(), bold: false, italic: false };
        let extent = Rect::new(pt(0, 0), pt(1000 * MIL, 1000 * MIL));
        let at = pt(500 * MIL, 500 * MIL);
        let mut port = sch::PowerPort { at, net: "VBUS".into(), style: sch::PowerStyle::Bar, angle: 90.0, show_net: true, label: pt(0, 0), font: Default::default() };
        port.font.face = face.clone();
        let label = sch::Label { at, text: "VBUS".into(), angle: 0.0, size: 0, justify: Default::default(), font: face };
        for kind in [sch::Kind::PowerPort(port), sch::Kind::NetLabel(label)] {
            let sheet = sch::Sheet { items: vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }.into()], ..Default::default() };
            let (mut pdf, mut png) = (Lines::default(), Lowest(f32::NEG_INFINITY));
            draw_sheet(&mut View::fit(&mut pdf, extent, (0.0, 0.0, 1000.0, 1000.0), false, false), &sheet);
            draw_sheet(&mut View::fit(&mut png, extent, (0.0, 0.0, 1000.0, 1000.0), true, false), &sheet);
            // VBUS has no letter below the line, so its lowest ink is the baseline. One unit is a mil.
            let (pdf, png) = (pdf.0[0].1 as f32, 1000.0 - png.0);
            assert!((pdf - png).abs() < 3.0, "PDF baseline {pdf}, PNG {png}");
        }
    }

    #[test]
    fn upside_down_lines_read_from_the_top_in_the_same_places() {
        let faces = [coppercraft_model::pcb::TextFont::Stroke, coppercraft_model::pcb::TextFont::TrueType { family: "Inter".into(), bold: false, italic: false }];
        for font in faces {
            let draw = |angle: f64| {
                let mut lines = Lines::default();
                // One canvas unit to the nanometre, y up.
                let extent = Rect::new(pt(0, 0), pt(1000, 1000));
                View::fit(&mut lines, extent, (0.0, 0.0, 1000.0, 1000.0), false, false).text_in(&font, "A\nB\nC", pt(500, 500), 100, angle, (0.0, 0.0), 1.0, 0);
                lines.0
            };
            let row = |s: &str, y| (s.to_string(), y, 0.0);
            assert_eq!(draw(0.0), [row("A", 500), row("B", 400), row("C", 300)], "{font:?}");
            // Written at 180 the block runs upwards from the point; A is still on top.
            assert_eq!(draw(180.0), [row("A", 700), row("B", 600), row("C", 500)], "{font:?}");
        }
    }
}

#[cfg(test)]
mod blanket_tests {
    use super::*;

    /// Each stroke call: its number of paths, width, colour and opacity.
    #[derive(Default)]
    struct Strokes(Vec<(usize, f32, u32, u8)>);
    impl Canvas for Strokes {
        fn stroke(&mut self, p: &[&[Xy]], _: bool, w: f32, rgb: u32, alpha: u8) {
            self.0.push((p.len(), w, rgb, alpha));
        }
        fn fill(&mut self, _: &[&[Xy]], _: u32, _: u8) {}
        fn disc(&mut self, _: Xy, _: f32, _: u32, _: u8) {}
        fn ring(&mut self, _: Xy, _: f32, _: f32, _: u32) {}
        fn hairline(&self) -> f32 {
            0.1
        }
    }

    #[test]
    fn a_blanket_edge_is_altiums_fine_dashed_line_not_the_width_of_a_wire() {
        const MIL: i64 = 25_400;
        let points = vec![pt(0, 0), pt(1400 * MIL, 0), pt(1400 * MIL, 1400 * MIL), pt(0, 1400 * MIL)];
        let bl = sch::Blanket { points, name: String::new(), params: vec![], tag: None, hidden: vec![] };
        let mut out = Strokes::default();
        // One canvas unit to the mil.
        let mut v = View::fit(&mut out, Rect::new(pt(0, 0), pt(1400 * MIL, 1400 * MIL)), (0.0, 0.0, 1400.0, 1400.0), false, false);
        v.tint.color = Some(0xFF_0000);
        blanket(&mut v, &bl, 10.0, &sch::Font::default());
        let (dashes, width, rgb, alpha) = out.0[0];
        assert!((195..=205).contains(&dashes), "14 mil on, 14 off along 5600: {dashes}");
        assert!((width - 1.0).abs() < 1e-3 && (rgb, alpha) == (0xFF_0000, 255), "{width} {rgb:x}");
        assert!((out.0[1].1 - 1.0).abs() < 1e-3, "the triangle is as fine");
    }
}

#[cfg(test)]
mod hatch_tests {
    use super::*;

    #[test]
    fn the_hatch_stays_inside_the_outline_and_out_of_the_holes() {
        let square = |a: i64, b: i64| vec![pt(a, a), pt(b, a), pt(b, b), pt(a, b)];
        let mut polygon = Polygon::new(square(0, 8_000_000));
        polygon.holes.push(square(2_000_000, 6_000_000));
        let lines = hatch(&polygon);
        assert!(lines.len() > 20 && lines.len() % 2 == 0, "{}", lines.len());
        for line in lines.chunks_exact(2) {
            let (a, b) = (line[0], line[1]);
            for t in 1..10 {
                let q = pt(a.x + (b.x - a.x) * t / 10, a.y + (b.y - a.y) * t / 10);
                let within = |lo: i64, hi: i64| q.x > lo && q.x < hi && q.y > lo && q.y < hi;
                assert!(within(-2, 8_000_002) && !within(2_000_002, 5_999_998), "{a:?} {b:?}");
            }
        }
        // A small cutout still shows lines, and a huge one is not crowded.
        assert_eq!(hatch_pitch(&Polygon::new(square(0, 400_000))), 250_000);
        assert_eq!(hatch_pitch(&Polygon::new(square(0, 40_000_000))), 1_000_000);
    }
}

#[cfg(test)]
mod overbar_tests {
    use super::*;

    /// The words put on the canvas, and the flat lines above each one's middle.
    #[derive(Default)]
    struct Names {
        words: Vec<(String, Xy)>,
        sizes: Vec<f32>,
        lines: Vec<(Xy, Xy)>,
    }
    impl Canvas for Names {
        fn stroke(&mut self, paths: &[&[Xy]], _: bool, _: f32, _: u32, _: u8) {
            self.lines.extend(paths.iter().filter(|p| p.len() == 2).map(|p| (p[0], p[1])));
        }
        fn fill(&mut self, _: &[&[Xy]], _: u32, _: u8) {}
        fn disc(&mut self, _: Xy, _: f32, _: u32, _: u8) {}
        fn ring(&mut self, _: Xy, _: f32, _: f32, _: u32) {}
        fn hairline(&self) -> f32 {
            0.1
        }
        fn font_text(&mut self, s: &str, at: Xy, size: f32, _: f32, _: (f32, f32), _: u32) -> bool {
            self.words.push((s.into(), at));
            self.sizes.push(size);
            true
        }
        fn styled_text(&mut self, s: &str, at: Xy, size: f32, angle: f32, anchor: (f32, f32), rgb: u32, _: &pdf::Style) -> bool {
            self.font_text(s, at, size, angle, anchor, rgb)
        }
    }

    /// `kind` drawn at one canvas unit to the mil, y up.
    fn drawn(kind: sch::Kind) -> Names {
        let mut names = Names::default();
        let sheet = sch::Sheet { items: vec![sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind }.into()], ..Default::default() };
        let mil = 25_400;
        draw_sheet(&mut View::fit(&mut names, Rect::new(pt(0, 0), pt(1000 * mil, 1000 * mil)), (0.0, 0.0, 1000.0, 1000.0), false, false), &sheet);
        names
    }

    /// The PDF and pictures draw names at the height the canvas does (a canvas is given the em):
    /// the default one, or a label's own.
    #[test]
    fn exported_names_have_the_height_the_sheet_gives_them() {
        let at = pt(5_080_000, 5_080_000);
        let label = |size| sch::Kind::NetLabel(sch::Label { at, text: "NET".into(), angle: 0.0, size, justify: Default::default(), font: Default::default() });
        let power = sch::Kind::PowerPort(sch::PowerPort { at, net: "NET".into(), show_net: true, ..Default::default() });
        let port = sch::Kind::Port(sch::Port { at, name: "NET".into(), width: 20_320_000, height: 2_540_000, ..Default::default() });
        for (kind, height) in [(label(0), look::TEXT_H), (label(3_000_000), 3_000_000), (power, look::TEXT_H), (port, look::TEXT_H)] {
            let sizes = drawn(kind).sizes;
            assert!(sizes.len() == 1 && (f64::from(sizes[0]) - sch::EM * height as f64 / 25_400.0).abs() < 0.01, "{sizes:?} mil for {height} nm");
        }
    }

    /// The background shows through a cutout, and the board is black beside it.
    #[test]
    fn a_board_picture_is_open_at_its_cutouts() {
        let mm = |v: i64| v * 1_000_000;
        let edges = |x: i64, y: i64| -> Vec<pcb::Edge> {
            let r = [pt(mm(-x), mm(-y)), pt(mm(x), mm(-y)), pt(mm(x), mm(y)), pt(mm(-x), mm(y))];
            (0..4).map(|i| pcb::Edge::Line { a: r[i], b: r[(i + 1) % 4] }).collect()
        };
        let mut b = pcb::Board { outline: edges(20, 10), ..Default::default() };
        // The grey of the pixels at the middle and half way to the right edge.
        let look = |b: &pcb::Board| {
            let pm = Pixmap::decode_png(&board_png(b, None, 400).unwrap()).unwrap();
            [2, 4].map(|k| pm.pixel(pm.width() - pm.width() / k, pm.height() / 2).unwrap().red())
        };
        assert_eq!(look(&b), [0, 0]);
        b.cutouts = vec![edges(2, 2)];
        assert_eq!(look(&b), [0x2B, 0]);
    }

    #[test]
    fn every_net_name_on_a_sheet_draws_its_overbar() {
        use coppercraft_model::pcb::TextFont;
        let faces = [TextFont::Stroke, TextFont::TrueType { family: "Liberation Sans".into(), bold: false, italic: false }];
        for face in faces {
            let font = sch::Font { face: face.clone(), ..Default::default() };
            let at = pt(5_080_000, 5_080_000);
            let kinds = |name: &str| {
                let entry = sch::SheetEntry { name: name.into(), offset: 5_080_000, font: font.clone(), ..Default::default() };
                [
                    sch::Kind::NetLabel(sch::Label { at, text: name.into(), angle: 0.0, size: 0, justify: Default::default(), font: face.clone() }),
                    sch::Kind::PowerPort(sch::PowerPort { at, net: name.into(), show_net: true, font: font.clone(), ..Default::default() }),
                    sch::Kind::Port(sch::Port { at, name: name.into(), width: 20_320_000, height: 2_540_000, font: font.clone(), ..Default::default() }),
                    sch::Kind::SheetSymbol(sch::SheetSymbol { at, size: pt(20_320_000, 10_160_000), entries: vec![entry], ..Default::default() }),
                ]
            };
            for (barred, plain) in kinds("/F/A/U/L/T_NOTFAULT").into_iter().zip(kinds("FAULT_NOTFAULT")) {
                let what = format!("{barred:?}");
                let (b, p) = (drawn(barred), drawn(plain));
                // The words and their places are those of the name without its markup.
                assert_eq!(b.words, p.words, "{what}");
                let bars: Vec<_> = b.lines.iter().filter(|l| !p.lines.contains(l)).collect();
                assert_eq!(bars.len(), 1, "{what}");
                let &(from, to) = bars[0];
                assert!((from.1 - to.1).abs() < 0.01 && from.1 > p.words.iter().find(|w| w.0 == "FAULT_NOTFAULT").unwrap().1.1, "{what}: over the text");
                // FAULT is 39% of the width of FAULT_NOTFAULT, not 5 letters in 14.
                let fault = sch::text_ems("FAULT") * sch::EM * look::TEXT_H as f64 / 25_400.0;
                assert!((f64::from(to.0 - from.0) - fault).abs() < 1.0, "{what}: {} for {fault}", to.0 - from.0);
            }
        }
    }

    /// A part's `.Designator` text draws as its name, and a board opens without the layers it hides (#849).
    #[test]
    fn a_board_draws_special_strings_as_values_and_hides_its_hidden_layers() {
        use coppercraft_model::pcb::*;
        let text = |words: &str| Item { id: coppercraft_model::Id(2), origin: None, net: None, kind: Kind::Text(Text { layer: Layer::Mechanical(13), at: pt(0, 0), text: words.into(), height: 1_000_000, stroke: 150_000, angle: 0.0, mirror: false, font: Default::default(), text_box: None }) };
        let picture = |items: Vec<Item>, hidden: Vec<Layer>| {
            let mut c = Component { part: Default::default(), id: coppercraft_model::Id(1), origin: None, designator: "R7".into(), placement: Default::default(), footprint: Default::default(), params: vec![], unique_id: String::new(), locked: false };
            c.footprint.items = items;
            let corners = [pt(-9_000_000, -9_000_000), pt(9_000_000, -9_000_000), pt(9_000_000, 9_000_000), pt(-9_000_000, 9_000_000)];
            let outline = (0..4).map(|i| Edge::Line { a: corners[i], b: corners[(i + 1) % 4] }).collect();
            board_png(&Board { outline, components: vec![c.into()], options: Some(BoardOptions { hidden_layers: hidden, ..Default::default() }), ..Default::default() }, None, 300).unwrap()
        };
        assert!(picture(vec![text(".Designator")], vec![]) == picture(vec![text("R7")], vec![]));
        let (shown, bare) = (picture(vec![text("R7")], vec![]), picture(vec![], vec![]));
        assert!(shown != bare && picture(vec![text("R7")], vec![Layer::Mechanical(13)]) == bare);
    }

    /// Glyphs are drawn in the text's colour whatever fill its object has: Altium's texts are not
    /// solid, and a sheet symbol's names are not its paper (#850).
    #[test]
    fn text_outlines_ignore_the_fill_of_their_object() {
        let picture = |hollow, fill| {
            let mut pic = Pixmap::new(200, 60).unwrap();
            let extent = Rect { min: pt(0, 0), max: pt(20_000_000, 6_000_000) };
            let mut v = View::fit(&mut pic, extent, (0.0, 0.0, 200.0, 60.0), true, false);
            v.tint = sch::Style { color: Some(0x0000FF), fill, hollow, ..Default::default() };
            let font = coppercraft_model::pcb::TextFont::TrueType { family: "Liberation Sans".into(), bold: true, italic: false };
            v.text_in(&font, "Title", pt(1_000_000, 1_000_000), 4_000_000, 0.0, (0.0, 0.0), 1.0, 0);
            pic
        };
        let plain = picture(false, None);
        assert!(plain.pixels().iter().any(|p| p.blue() > 200 && p.red() == 0));
        assert!(picture(true, None) == plain && picture(false, Some(0xFFFF00)) == plain);
    }
}
