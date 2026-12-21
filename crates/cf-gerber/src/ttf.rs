//! TrueType board text: glyph outlines from the bundled OFL fonts, flattened and resolved into
//! filled polygons (outline plus holes), in board nanometres.
//!
//! As in Altium, a TrueType text's height is the font's whole cell, ascender to descender, so
//! its capitals stand lower than a Stroke text of the same height, and its anchor is the lower
//! left corner of that cell (descenders sit on it, they do not hang below).

use cf_geom::{Coord, Point, Polygon, pt};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use std::cell::RefCell;
use std::collections::HashMap;

/// The bundled families, in the order the font picker lists them. An unknown family draws in
/// the first. Liberation Sans has Arial's metrics, so text imported from Arial keeps its width.
pub const FAMILIES: [&str; 3] = ["Inter", "JetBrains Mono", "Liberation Sans"];

static INTER: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
static INTER_BOLD: &[u8] = include_bytes!("../fonts/Inter-Bold.ttf");
static MONO: &[u8] = include_bytes!("../fonts/JetBrainsMono-Regular.ttf");
static LIBERATION: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

/// Slant of synthesised italics, in degrees (the bundled fonts carry no italic faces).
const ITALIC_DEG: f64 = 12.0;
/// Straight pieces per curve segment. Glyph curves are short, so eight keep a 10 mm letter
/// within a few microns of the true curve.
const CURVE_STEPS: usize = 8;

/// Whether the family has a bold face of its own. Only Inter does; the others' bold draws
/// regular.
pub fn has_bold(family: &str) -> bool {
    family_index(family) == 0
}

fn family_index(family: &str) -> usize {
    FAMILIES.iter().position(|f| f.eq_ignore_ascii_case(family)).unwrap_or(0)
}

fn data(family: &str, bold: bool) -> &'static [u8] {
    match (family_index(family), bold) {
        (0, false) => INTER,
        (0, true) => INTER_BOLD,
        (1, _) => MONO,
        _ => LIBERATION,
    }
}

/// One glyph in font units: closed contours, and the advance to the next glyph.
#[derive(Clone)]
struct Glyph {
    contours: Vec<Vec<(f64, f64)>>,
    advance: f64,
}

/// Font metrics in font units: the cell's ascender and (negative) descender, and the height of
/// the capitals.
#[derive(Clone, Copy)]
struct Metrics {
    ascender: f64,
    descender: f64,
    cap: f64,
}

struct Flatten {
    contours: Vec<Vec<(f64, f64)>>,
    at: (f64, f64),
}

impl Flatten {
    fn push(&mut self, p: (f64, f64)) {
        if let Some(c) = self.contours.last_mut() {
            c.push(p);
        }
        self.at = p;
    }
}

impl ttf_parser::OutlineBuilder for Flatten {
    fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(Vec::new());
        self.push((x as f64, y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push((x as f64, y as f64));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (p0, p1, p2) = (self.at, (x1 as f64, y1 as f64), (x as f64, y as f64));
        for i in 1..=CURVE_STEPS {
            let t = i as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            self.push((u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0, u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1));
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (p0, p1, p2, p3) = (self.at, (x1 as f64, y1 as f64), (x2 as f64, y2 as f64), (x as f64, y as f64));
        for i in 1..=CURVE_STEPS {
            let t = i as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.push((a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1));
        }
    }
    fn close(&mut self) {}
}

thread_local! {
    static GLYPHS: RefCell<HashMap<(usize, bool, char), Glyph>> = RefCell::new(HashMap::new());
}

fn metrics(family: &str, bold: bool) -> Metrics {
    let face = ttf_parser::Face::parse(data(family, bold), 0).expect("bundled font parses");
    let ascender = face.ascender() as f64;
    Metrics { ascender, descender: face.descender() as f64, cap: face.capital_height().map_or(ascender * 0.7, f64::from) }
}

fn glyph(family: &str, bold: bool, c: char) -> Glyph {
    let key = (family_index(family), bold && has_bold(family), c);
    GLYPHS.with(|g| {
        g.borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let face = ttf_parser::Face::parse(data(family, bold), 0).expect("bundled font parses");
                let id = face.glyph_index(c).or_else(|| face.glyph_index('?')).unwrap_or_default();
                let mut f = Flatten { contours: Vec::new(), at: (0.0, 0.0) };
                face.outline_glyph(id, &mut f);
                f.contours.retain(|c| c.len() >= 3);
                Glyph { contours: f.contours, advance: face.glyph_hor_advance(id).unwrap_or(0) as f64 }
            })
            .clone()
    })
}

/// Filled outlines of `text` in `family`, anchored at the lower left corner of the font cell at
/// the origin, before rotation. `height` is the cell height. With `mirror` the text runs to the
/// left and its glyphs flip, as the Stroke font's do. Overlapping contours are merged, so the
/// polygons never overlap one another.
pub fn outlines(text: &str, family: &str, bold: bool, italic: bool, height: Coord, mirror: bool) -> Vec<Polygon> {
    let m = metrics(family, bold && has_bold(family));
    let cell = (m.ascender - m.descender).max(1.0);
    let s = height as f64 / cell;
    let shear = if italic { ITALIC_DEG.to_radians().tan() } else { 0.0 };
    let mut contours: Vec<Vec<IntPoint<i64>>> = Vec::new();
    let mut x0 = 0.0;
    for c in text.chars() {
        if c == '\n' || c == '\r' {
            continue;
        }
        let g = glyph(family, bold, c);
        for con in &g.contours {
            let pts: Vec<IntPoint<i64>> = con
                .iter()
                .map(|&(x, y)| {
                    let y = y - m.descender;
                    let x = (x + x0 + y * shear) * s;
                    IntPoint::new((if mirror { -x } else { x }).round() as i64, (y * s).round() as i64)
                })
                .collect();
            contours.push(pts);
        }
        x0 += g.advance;
    }
    if contours.is_empty() {
        return Vec::new();
    }
    let mut o: Overlay<i64> = Overlay::new(contours.iter().map(Vec::len).sum());
    for c in &contours {
        o.add_contour(c, ShapeType::Subject);
    }
    o.overlay(OverlayRule::Subject, FillRule::NonZero)
        .into_iter()
        .filter_map(|shape| {
            let mut rings = shape.into_iter().map(|r| r.into_iter().map(|p| pt(p.x, p.y)).collect::<Vec<Point>>());
            let outline = rings.next()?;
            Some(Polygon { outline, holes: rings.collect() })
        })
        .collect()
}

/// The pen advance of `text` (its width before any slant), in nanometres.
pub fn advance(text: &str, family: &str, bold: bool, height: Coord) -> Coord {
    let m = metrics(family, bold && has_bold(family));
    let s = height as f64 / (m.ascender - m.descender).max(1.0);
    (text.chars().filter(|c| *c != '\n' && *c != '\r').map(|c| glyph(family, bold, c).advance).sum::<f64>() * s).round() as Coord
}

/// The lines schematic text frame `f` shows in `width`: wrapped by the widths of its TrueType
/// font, or by an average letter for the schematic default.
pub fn frame_lines(f: &cf_model::sch::TextFrame, width: Coord) -> Vec<String> {
    match &f.font {
        cf_model::pcb::TextFont::TrueType { family, bold, .. } => cf_model::sch::wrap_by(&f.text, width, |s| advance(s, family, *bold, f.size)),
        cf_model::pcb::TextFont::Stroke => cf_model::sch::wrap_text(&f.text, f.size, width),
    }
}

/// The cell height (what [`outlines`] and [`placed`] take) whose capitals stand `cap` tall.
pub fn cell_of_cap(family: &str, bold: bool, cap: Coord) -> Coord {
    let m = metrics(family, bold && has_bold(family));
    (cap as f64 * (m.ascender - m.descender) / m.cap.max(1.0)).round() as Coord
}

/// Outlines of `text` set as schematic text is: `height` the cell, `anchor` the fraction of the
/// advance width and of the capital height that sits on `at` ((0, 0) the left end of the
/// baseline, (0.5, 0.5) the middle of the capitals), turned `angle` degrees counter-clockwise,
/// and turned half round when it would read upside down (as Altium keeps it). Further lines
/// stack one cell below the first.
#[allow(clippy::too_many_arguments)]
pub fn placed(text: &str, family: &str, bold: bool, italic: bool, height: Coord, at: Point, angle: f64, anchor: (f64, f64)) -> Vec<Polygon> {
    let a = angle.rem_euclid(360.0);
    let (angle, anchor) = if a > 90.0 && a <= 270.0 { (angle - 180.0, (1.0 - anchor.0, 1.0 - anchor.1)) } else { (angle, anchor) };
    let m = metrics(family, bold && has_bold(family));
    let s = height as f64 / (m.ascender - m.descender).max(1.0);
    let (base, cap) = (-m.descender * s, m.cap * s);
    let (sin, cos) = angle.to_radians().sin_cos();
    let mut out = Vec::new();
    for (k, line) in text.lines().enumerate() {
        let w = advance(line, family, bold, height) as f64;
        let (dx, dy) = (-anchor.0 * w, -(base + anchor.1 * cap) - k as f64 * height as f64);
        let at = |p: &Point| {
            let (x, y) = (p.x as f64 + dx, p.y as f64 + dy);
            at + pt((x * cos - y * sin).round() as Coord, (x * sin + y * cos).round() as Coord)
        };
        out.extend(outlines(line, family, bold, italic, height, false).iter().map(|p| Polygon { outline: p.outline.iter().map(at).collect(), holes: p.holes.iter().map(|h| h.iter().map(at).collect()).collect() }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truetype_frames_wrap_by_their_letters() {
        let f = |family: &str| cf_model::sch::TextFrame {
            text: "iiii iiii iiii WWWW WWWW WWWW".into(),
            size: 1_000_000,
            font: cf_model::pcb::TextFont::TrueType { family: family.into(), bold: false, italic: false },
            a: Point::ZERO,
            b: Point::ZERO,
            border: true,
            fill: false,
            note: false,
            author: String::new(),
        };
        let width = 6_000_000;
        for family in FAMILIES {
            let lines = frame_lines(&f(family), width);
            assert!(lines.iter().all(|l| advance(l, family, false, 1_000_000) <= width), "{family}: {lines:?}");
        }
        // Narrow i's share a line in a proportional font.
        assert!(frame_lines(&f("Inter"), width)[0].contains("iiii iiii"));
    }

    #[test]
    fn counters_are_holes_and_dots_are_their_own_polygons() {
        let o = outlines("O", "Inter", false, false, 1_000_000, false);
        assert_eq!((o.len(), o[0].holes.len()), (1, 1));
        assert_eq!(outlines("i", "Inter", false, false, 1_000_000, false).len(), 2);
        assert!(outlines(" ", "Inter", false, false, 1_000_000, false).is_empty());
    }

    #[test]
    fn scales_to_the_cell_and_mirrors_to_the_left() {
        let r: cf_geom::Rect = outlines("Hg", "JetBrains Mono", false, false, 2_000_000, false).iter().flat_map(|p| p.outline.clone()).collect();
        assert!(r.min.y >= 0 && r.max.y <= 2_000_000 && r.min.x >= 0, "{r:?}");
        let m: cf_geom::Rect = outlines("Hg", "JetBrains Mono", false, false, 2_000_000, true).iter().flat_map(|p| p.outline.clone()).collect();
        assert!(m.max.x <= 0 && (m.min.x + r.max.x).abs() < 10, "{m:?} {r:?}");
        // Mono advances are all equal; italics lean right; unknown families draw in Inter.
        assert_eq!(advance("ii", "JetBrains Mono", false, 1_000_000), advance("MM", "JetBrains Mono", false, 1_000_000));
        let it: cf_geom::Rect = outlines("I", "Inter", false, true, 1_000_000, false).iter().flat_map(|p| p.outline.clone()).collect();
        let up: cf_geom::Rect = outlines("I", "Inter", false, false, 1_000_000, false).iter().flat_map(|p| p.outline.clone()).collect();
        assert!(it.max.x > up.max.x);
        assert_eq!(outlines("A", "Nope", true, false, 1_000_000, false), outlines("A", "inter", true, false, 1_000_000, false));
    }

    #[test]
    fn placed_text_sits_on_its_anchor_and_reads_upright() {
        let bbox = |p: &[Polygon]| p.iter().flat_map(|p| p.outline.clone()).collect::<cf_geom::Rect>();
        let at = pt(10_000_000, 5_000_000);
        // Left end of the baseline: capitals rise from `at` to the cap height and no further.
        let h = bbox(&placed("H", "Liberation Sans", false, false, 2_540_000, at, 0.0, (0.0, 0.0)));
        let top = bbox(&placed("H", "Liberation Sans", false, false, 2_540_000, at, 0.0, (0.0, 1.0)));
        assert!((h.min.y - at.y).abs() < 5_000 && (top.max.y - at.y).abs() < 50_000 && h.height() > 1_400_000, "{h:?} {top:?}");
        // Centred, and turned half round it stays where it was (it reads the same way up).
        let c = bbox(&placed("H", "Liberation Sans", false, false, 2_540_000, at, 0.0, (0.5, 0.5)));
        let u = bbox(&placed("H", "Liberation Sans", false, false, 2_540_000, at, 180.0, (0.5, 0.5)));
        assert!(((c.min.x + c.max.x) / 2 - at.x).abs() < 120_000 && (c.min.x - u.min.x).abs() < 5 && (c.max.y - u.max.y).abs() < 5, "{c:?} {u:?}");
        // A quarter turn stands the text up, reading bottom to top.
        let v = bbox(&placed("HHH", "Liberation Sans", false, false, 2_540_000, at, 90.0, (0.0, 0.0)));
        assert!(v.height() > v.width() && v.min.y >= at.y - 5_000 && v.max.x <= at.x + 5_000, "{v:?}");
        // Arial's metrics: a 10 point line of capitals is as wide in Liberation Sans as in Arial.
        assert!((advance("HELLO", "Liberation Sans", false, 1_117_000) - 3_279_000).abs() < 30_000, "{}", advance("HELLO", "Liberation Sans", false, 1_117_000));
    }
}
