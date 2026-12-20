//! Drawing helpers for the dimensions that are still plain lines and text (Datum, Ordinate and
//! Place > Coordinate, in dimension_more.rs). The dimension objects (Linear, Aligned, Angular,
//! Radial, Diameter, Leader, Baseline, Center) are in dim_object.rs and draw themselves
//! (cf_model::dimension).

use super::Len;
use super::board::{LayerArg, layer};
use crate::Error;
use cf_model::geom::{Coord, Point, mm, pt, to_mm};
use cf_model::pcb;

pub(super) fn at(p: Point, d: (f64, f64), k: f64) -> Point {
    p + pt((d.0 * k).round() as Coord, (d.1 * k).round() as Coord)
}

pub(super) fn label(length: Coord, unit: &str, precision: usize) -> String {
    match unit {
        "mil" => format!("{:.*} mil", precision, length as f64 / 25_400.0),
        "in" => format!("{:.*} in", precision.max(3), length as f64 / 25_400_000.0),
        _ => format!("{:.*} mm", precision, to_mm(length)),
    }
}

/// Layer, text height and line width shared by every dimension kind.
pub(super) struct Style {
    pub(super) layer: pcb::Layer,
    pub(super) height: Coord,
    pub(super) width: Coord,
}

pub(super) fn style(s: &crate::Session, board: usize, layer_arg: Option<&LayerArg>, text_height: Option<Len>, line_width: Option<Len>) -> crate::Result<Style> {
    let bd = s.project.boards.get(board).ok_or_else(|| Error::Refused(format!("no board {board}")))?;
    let l = layer(bd, layer_arg.unwrap_or(&LayerArg::S("mechanical1".into())))?;
    if matches!(l, pcb::Layer::Copper(_) | pcb::Layer::Plane(_) | pcb::Layer::MultiLayer) {
        return Err(Error::Refused("a dimension on copper would be etched: put it on a mechanical layer (\"mechanical1\") or an overlay".into()));
    }
    let (height, width) = (text_height.map_or(mm(1.0), |h| h.0), line_width.map_or(mm(0.1), |w| w.0));
    if height <= 0 || width <= 0 {
        return Err(Error::Refused("text_height and line_width must be more than 0".into()));
    }
    Ok(Style { layer: l, height, width })
}

pub(super) fn text_width(text: &str, height: Coord) -> Coord {
    cf_gerber::font::strokes(text, height, false).iter().flat_map(|(p, q)| [p.x, q.x]).max().unwrap_or(0)
}

/// Two strokes of an arrowhead with its point at `tip`, opening back along `back` (a unit vector).
pub(super) fn arrow(tip: Point, back: (f64, f64), len: f64) -> [(Point, Point); 2] {
    let n = (-back.1, back.0);
    [0.35, -0.35].map(|t| (tip, at(tip, (back.0 + n.0 * t, back.1 + n.1 * t), len)))
}
