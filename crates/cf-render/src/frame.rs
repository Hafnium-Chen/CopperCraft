//! A sheet's border and title block ([`cf_model::frame`]) drawn on any [`Canvas`]: the PNG
//! screenshot, the PDF export and (through the same [`Prim`]s) the app all show the same frame.

use crate::{View, text_segments};
use cf_model::Project;
use cf_model::frame::{self, Prim};
use cf_model::geom::{Coord, Point, Rect, pt};

/// The sheet's border and title block, from its template, with the fields filled in.
/// `native_text`: the caller draws [`Prim::Text`] and [`Prim::Logo`] itself (the PDF, in a real
/// font and with the logo picture); otherwise text is drawn in the stroke font, shrunk to fit its
/// cell, and the logo slot shows the company name.
pub fn draw_frame(v: &mut View, project: &Project, sheet: usize, native_text: bool) {
    draw_prims(v, &frame::draw(project, sheet), native_text);
}

/// The area to fit when showing a whole sheet: its paper when it has a size, else what is drawn.
pub fn sheet_page(sheet: &cf_model::sch::Sheet) -> Rect {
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
            Prim::Text { text, at, height, anchor, rgb, fit, font: font @ cf_model::pcb::TextFont::TrueType { family, bold, .. }, .. } => {
                let cell = fitted_cell(text, family, *bold, *height, *fit);
                v.text_in(font, text, *at, cell, 0.0, *anchor, 0.0, *rgb);
            }
            Prim::Text { .. } | Prim::Logo { .. } if native_text => {}
            Prim::Text { text, at, height, anchor, bold, rgb, fit, .. } => label(v, text, *at, *height, *anchor, *bold, *rgb, *fit),
            Prim::Logo { min, max, fallback } => {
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

/// The TrueType cell height for capitals `cap` tall, shrunk so the widest line is no wider
/// than `fit` (no limit when `fit` is 0).
pub fn fitted_cell(text: &str, family: &str, bold: bool, cap: Coord, fit: Coord) -> Coord {
    let cell = cf_gerber::ttf::cell_of_cap(family, bold, cap);
    let w = text.lines().map(|l| cf_gerber::ttf::advance(l, family, bold, cell)).max().unwrap_or(0);
    if fit <= 0 || w <= fit { cell } else { (cell as f64 * fit as f64 / w as f64) as Coord }
}

#[allow(clippy::too_many_arguments)]
fn label(v: &mut View, s: &str, at: Point, height: Coord, anchor: (f64, f64), bold: bool, rgb: u32, fit: Coord) {
    let h = fitted_height(s, height, fit);
    let w = v.len(h / if bold { 7 } else { 10 }).max(v.hairline());
    v.text(s, at, h, 0.0, false, anchor, w, rgb);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truetype_frame_text_fits_its_cell() {
        let cell = fitted_cell("Power supply", "Inter", false, 1_100_000, 0);
        assert!(cell > 1_100_000, "the cell is taller than the capitals: {cell}");
        let wide = cf_gerber::ttf::advance("Power supply", "Inter", false, cell);
        let fit = fitted_cell("Power supply", "Inter", false, 1_100_000, wide / 2);
        assert!((cf_gerber::ttf::advance("Power supply", "Inter", false, fit) - wide / 2).abs() < 20_000);
        assert_eq!(fitted_cell("Power supply", "Inter", false, 1_100_000, wide * 2), cell);
    }
}
