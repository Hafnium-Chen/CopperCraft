//! A sheet's border and title block ([`coppercraft_model::frame`]) drawn on any [`Canvas`]: the PNG
//! screenshot, the PDF export and (through the same [`Prim`]s) the app all show the same frame.

use crate::{View, text_segments};
use coppercraft_model::Project;
use coppercraft_model::frame::{self, Prim};
use coppercraft_model::geom::{Coord, Point, Rect, pt};

/// The sheet's border and title block, from its template, with the fields filled in.
/// `native_text`: the caller draws [`Prim::Text`] and [`Prim::Logo`] itself (the PDF, in a real
/// font and with the logo picture); otherwise text is drawn in the stroke font, shrunk to fit its
/// cell, and the logo slot shows the company name.
pub fn draw_frame(v: &mut View, project: &Project, sheet: usize, native_text: bool) {
    // A sheet with its own Sheet Color has its paper painted first; the usual paper is the page.
    if let Some((s, rgb)) = project.sheets.get(sheet).and_then(|s| Some((s, s.frame.sheet_color?))) {
        draw_prims(v, &[Prim::Rect { min: Point::ZERO, max: s.size, width: 0, rgb, fill: Some(rgb) }], native_text);
    }
    draw_prims(v, &frame::draw(project, sheet), native_text);
}

/// The area to fit when showing a whole sheet: its paper when it has a size, else what is drawn.
pub fn sheet_page(sheet: &coppercraft_model::sch::Sheet) -> Rect {
    if sheet.size.x > 0 && sheet.size.y > 0 { Rect::new(Point::ZERO, sheet.size) } else { crate::sheet_extent(sheet) }
}

pub fn draw_prims(v: &mut View, prims: &[Prim], native_text: bool) {
    for p in prims {
        match p {
            Prim::Line { a, b, width, rgb } => {
                let w = v.len(*width).max(v.hairline());
                v.polyline(&[*a, *b], w, *rgb, 255, false);
            }
            Prim::Rect { min, max, width, rgb, fill } => {
                let ring = [*min, pt(max.x, min.y), *max, pt(min.x, max.y)];
                if let Some(f) = fill {
                    v.fill(&[&ring], *f, 255);
                }
                if *width > 0 {
                    let w = v.len(*width).max(v.hairline());
                    v.polyline(&ring, w, *rgb, 255, true);
                }
            }
            Prim::Text { .. } | Prim::Logo { .. } if native_text => {}
            Prim::Text { text, at, height, anchor, bold, rgb, fit, .. } => label(v, text, *at, *height, *anchor, *bold, *rgb, *fit),
            Prim::Logo { min, max, fallback, .. } => {
                let h = ((max.y - min.y) / 5).min(3_000_000);
                let c = pt((min.x + max.x) / 2, (min.y + max.y) / 2);
                label(v, fallback, c, h, (0.5, 0.5), true, frame::INK, max.x - min.x);
            }
        }
    }
}

/// The cap height `text` is drawn at so it is no wider than `fit` (no limit when `fit` is 0).
pub fn fitted_height(text: &str, height: Coord, fit: Coord) -> Coord {
    if fit <= 0 {
        return height;
    }
    let r: Rect = text_segments(text, Point::ZERO, height, 0.0, false, (0.0, 0.0)).into_iter().flat_map(|(a, b)| [a, b]).collect();
    if r.is_empty() || r.width() <= fit { height } else { (height as f64 * fit as f64 / r.width() as f64) as Coord }
}

#[allow(clippy::too_many_arguments)]
fn label(v: &mut View, s: &str, at: Point, height: Coord, anchor: (f64, f64), bold: bool, rgb: u32, fit: Coord) {
    let h = fitted_height(s, height, fit);
    let w = v.len(h / if bold { 7 } else { 10 }).max(v.hairline());
    v.text(s, at, h, 0.0, false, anchor, w, rgb);
}
