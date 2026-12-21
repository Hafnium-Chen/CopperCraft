//! Silkscreen never prints on exposed copper: like a fab's CAM step, the legend files erase every
//! solder mask opening of their side, and [`silk_warnings`] reports where that cut something.

use crate::gbr::{Ap, Attr, Gerber, Prim};
use crate::{Options, collect};
use coppercraft_geom::{Point, Rect, pt, to_mm};
use coppercraft_model::pcb::Board;

/// A legend file: the silk drawn dark, then the mask openings erased from it.
pub(crate) fn clipped_file(silk: &[Prim], mask: &[Prim], attrs: &[String]) -> String {
    let mut g = Gerber::new();
    for p in silk {
        g.add(p, &Attr::default());
    }
    if silk.iter().any(|s| mask.iter().any(|m| touches(s, m))) {
        for m in mask {
            g.add_clear(m);
        }
    }
    g.finish(attrs)
}

/// One line per side where silk overlaps a solder mask opening and was clipped from the Gerber.
pub fn silk_warnings(board: &Board, opts: &Options) -> Vec<String> {
    let c = collect::collect(board, opts);
    let mut out = vec![];
    for (side, name) in [(0, "top"), (1, "bottom")] {
        let hits: Vec<Point> = c.silk[side].iter().filter(|s| c.mask[side].iter().any(|m| touches(s, m))).map(|s| bbox(s).centre()).collect();
        if hits.is_empty() {
            continue;
        }
        let at: Vec<String> = hits.iter().take(5).map(|p| format!("({:.2}, {:.2})", to_mm(p.x), to_mm(p.y))).collect();
        out.push(format!(
            "{} {name} silkscreen stroke(s) cross pad openings near {}{}; they were clipped from the Gerber. Move the text (pcb.text.move) or the part; pcb.drc lists each one.",
            hits.len(),
            at.join(", "),
            if hits.len() > 5 { " and more" } else { "" }
        ));
    }
    out
}

fn flash_rect(at: Point, ap: &Ap) -> Rect {
    let (w, h) = match *ap {
        Ap::C(d) => (d, d),
        Ap::R(w, h) | Ap::O(w, h) | Ap::RoundRect(w, h, _) => (w, h),
    };
    Rect::new(at - pt(w / 2, h / 2), at + pt(w / 2, h / 2))
}

fn bbox(p: &Prim) -> Rect {
    match p {
        Prim::Flash(at, ap) => flash_rect(*at, ap),
        Prim::Draw(a, b, w) => Rect::new(*a, *b).inflate(w / 2),
        Prim::Arc(arc, w) => arc.bbox().inflate(w / 2),
        Prim::Region(poly) => poly.bbox(),
    }
}

/// Whether silk primitive `s` overlaps mask opening `m`: exact for straight strokes against round
/// and rectangular openings, by bounding box otherwise.
fn touches(s: &Prim, m: &Prim) -> bool {
    let (sb, mb) = (bbox(s), bbox(m));
    if !sb.intersects(&mb) {
        return false;
    }
    let Prim::Draw(a, b, w) = s else { return true };
    match m {
        Prim::Flash(c, Ap::C(d)) => seg_dist(*c, *a, *b) < (d + w) as f64 / 2.0,
        _ => seg_hits_rect(*a, *b, mb.inflate(w / 2)),
    }
}

fn seg_dist(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0) };
    ((a.x as f64 + t * dx - p.x as f64).powi(2) + (a.y as f64 + t * dy - p.y as f64).powi(2)).sqrt()
}

/// Liang-Barsky: does segment a-b pass through (strictly inside) rectangle r?
fn seg_hits_rect(a: Point, b: Point, r: Rect) -> bool {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let edges: [(f64, f64); 4] = [((a.x - r.min.x) as f64, -dx), ((r.max.x - a.x) as f64, dx), ((a.y - r.min.y) as f64, -dy), ((r.max.y - a.y) as f64, dy)];
    for (q, d) in edges {
        if d == 0.0 {
            if q <= 0.0 {
                return false;
            }
        } else {
            let t = q / d;
            if d < 0.0 { t0 = t0.max(t) } else { t1 = t1.min(t) }
        }
    }
    t0 < t1
}

