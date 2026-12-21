//! Finishing touches every generated footprint gets: silkscreen kept off the pads (as a fab would
//! clip it) and an IPC courtyard. [`finish_footprint`] is idempotent, so calling it twice is harmless.

use coppercraft_model::geom::{Coord, Point, Rect, mm, pt};
use coppercraft_model::pcb::{self, Footprint, Item, Layer, Pad, PadShape};

/// Solder mask opens this much around a pad by default.
pub const MASK_EXPANSION: Coord = 50_000;
/// Silk keeps this far from the mask opening (pad plus [`MASK_EXPANSION`]): the 0.15 mm
/// SilkToSolderMaskClearance in every new board's starter rules, plus 2 um for rounding.
pub const SILK_TO_MASK: Coord = 152_000;
/// IPC-7351 nominal courtyard excess around body and pads.
pub const COURTYARD_EXCESS: Coord = 250_000;
/// Courtyard line width.
pub const COURTYARD_LINE: Coord = 50_000;

/// Clip the silkscreen away from the pads, then add a courtyard if the footprint has none.
pub fn finish_footprint(fp: &mut Footprint) {
    let had_courtyard = fp.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Track { layer, .. } if *layer == Layer::COURTYARD));
    let box_ = (!had_courtyard).then(|| courtyard_rect(fp));
    clip_silk(fp, MASK_EXPANSION + SILK_TO_MASK);
    if let Some(r) = box_.filter(|r| !r.is_empty()) {
        push_courtyard(fp, r);
    }
}

fn push_courtyard(fp: &mut Footprint, r: Rect) {
    let first = fp.items.iter().map(|i| i.id.0).max().unwrap_or(0) + 1;
    let c = [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
    for (k, next) in (first..first + 4).enumerate() {
        fp.items.push(Item { id: coppercraft_model::Id(next), origin: None, net: None, kind: pcb::Kind::Track { layer: Layer::COURTYARD, a: c[k], b: c[(k + 1) % 4], width: COURTYARD_LINE } });
    }
}

/// A courtyard from the pads alone, for footprints whose silk outline hugs the pads (chips): the
/// silk sits just outside the pad mask clearance and must not widen the courtyard.
pub fn courtyard_from_pads(fp: &mut Footprint) {
    let pads = Footprint { name: String::new(), description: String::new(), items: fp.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).cloned().collect(), bodies: vec![] };
    let r = courtyard_rect(&pads);
    if !r.is_empty() {
        push_courtyard(fp, r);
    }
}

/// The courtyard rectangle: pads and silk body outline, plus [`COURTYARD_EXCESS`], on a 0.01 mm grid.
pub fn courtyard_rect(fp: &Footprint) -> Rect {
    let mut r = Rect::EMPTY;
    for i in &fp.items {
        match &i.kind {
            pcb::Kind::Pad(p) => r = r.union(pad_rect(p)),
            pcb::Kind::Track { layer: Layer::TopOverlay | Layer::BottomOverlay, a, b, .. } => {
                r.add(*a);
                r.add(*b);
            }
            _ => {}
        }
    }
    if r.is_empty() {
        return r;
    }
    let g = mm(0.01);
    let r = r.inflate(COURTYARD_EXCESS);
    Rect { min: pt(r.min.x.div_euclid(g) * g, r.min.y.div_euclid(g) * g), max: pt(-(-r.max.x).div_euclid(g) * g, -(-r.max.y).div_euclid(g) * g) }
}

/// A pad's bounding box in the footprint frame.
pub fn pad_rect(p: &Pad) -> Rect {
    let (hw, hh) = (p.size.x / 2, p.size.y / 2);
    [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].into_iter().map(|c| c.rotated(p.angle) + p.at).collect()
}

/// Cut every silk track where it comes within `gap` of a pad (pad outline grown by `gap` plus half
/// the track width). Round pads clip as circles, the rest as their rotated rectangle.
pub fn clip_silk(fp: &mut Footprint, gap: Coord) {
    let pads: Vec<Pad> = fp.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p.clone()) } else { None }).collect();
    let mut out = Vec::with_capacity(fp.items.len());
    let mut next = fp.items.iter().map(|i| i.id.0).max().unwrap_or(0) + 1;
    for item in std::mem::take(&mut fp.items) {
        let pcb::Kind::Track { layer: layer @ (Layer::TopOverlay | Layer::BottomOverlay), a, b, width } = item.kind else {
            out.push(item);
            continue;
        };
        let mut spans = vec![(0.0f64, 1.0f64)];
        for p in &pads {
            let (t0, t1) = hit(p, a, b, gap + width / 2);
            if t0 < t1 {
                spans = spans.into_iter().flat_map(|(s, e)| [(s, e.min(t0)), (s.max(t1), e)]).filter(|(s, e)| e - s > 1e-9).collect();
            }
        }
        let len = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
        let at = |t: f64| pt(a.x + ((b.x - a.x) as f64 * t).round() as Coord, a.y + ((b.y - a.y) as f64 * t).round() as Coord);
        let mut first = true;
        for (s, e) in spans {
            // Drop crumbs shorter than the line is wide.
            if (e - s) * len < width as f64 {
                continue;
            }
            let id = if first { item.id } else { next += 1; coppercraft_model::Id(next - 1) };
            first = false;
            out.push(Item { id, origin: item.origin.clone(), net: None, kind: pcb::Kind::Track { layer, a: at(s), b: at(e), width } });
        }
    }
    fp.items = out;
}

/// The parameter interval of segment a-b that lies inside pad `p` grown by `grow`.
fn hit(p: &Pad, a: Point, b: Point, grow: Coord) -> (f64, f64) {
    // Work in the pad's frame.
    let la = (a - p.at).rotated(-p.angle);
    let lb = (b - p.at).rotated(-p.angle);
    let (ax, ay, dx, dy) = (la.x as f64, la.y as f64, (lb.x - la.x) as f64, (lb.y - la.y) as f64);
    if p.shape == PadShape::Round && p.size.x == p.size.y {
        let r = (p.size.x / 2 + grow) as f64;
        let (qa, qb, qc) = (dx * dx + dy * dy, 2.0 * (ax * dx + ay * dy), ax * ax + ay * ay - r * r);
        let disc = qb * qb - 4.0 * qa * qc;
        if qa == 0.0 || disc <= 0.0 {
            return (1.0, 0.0);
        }
        let sq = disc.sqrt();
        return (((-qb - sq) / (2.0 * qa)).max(0.0), ((-qb + sq) / (2.0 * qa)).min(1.0));
    }
    // Liang-Barsky against the grown rectangle.
    let (hw, hh) = ((p.size.x / 2 + grow) as f64, (p.size.y / 2 + grow) as f64);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (q, d) in [(ax + hw, -dx), (hw - ax, dx), (ay + hh, -dy), (hh - ay, dy)] {
        if d == 0.0 {
            if q < 0.0 {
                return (1.0, 0.0);
            }
        } else {
            let t = q / d;
            if d < 0.0 { t0 = t0.max(t) } else { t1 = t1.min(t) }
        }
    }
    (t0, t1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_has_a_courtyard_and_silk_off_its_pads() {
        for p in crate::builtin() {
            let fp = &p.footprint;
            let cy: Vec<_> = fp.items.iter().filter(|i| matches!(&i.kind, pcb::Kind::Track { layer, .. } if *layer == Layer::COURTYARD)).collect();
            assert_eq!(cy.len(), 4, "{} courtyard", p.id);
            let pads: Vec<&Pad> = fp.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p) } else { None }).collect();
            for i in &fp.items {
                if let pcb::Kind::Track { layer: Layer::TopOverlay, a, b, width } = &i.kind {
                    for pad in &pads {
                        let (t0, t1) = hit(pad, *a, *b, MASK_EXPANSION + SILK_TO_MASK + width / 2 - 1000);
                        assert!(t0 >= t1, "{}: silk {a:?}-{b:?} over pad {}", p.id, pad.name);
                    }
                }
            }
            // Running it again changes nothing.
            let mut again = fp.clone();
            finish_footprint(&mut again);
            assert_eq!(&again, fp, "{}", p.id);
        }
    }

    #[test]
    fn leds_keep_their_cathode_mark() {
        for p in crate::builtin().into_iter().filter(|p| p.id.starts_with("LED-")) {
            let silk = p.footprint.items.iter().filter(|i| matches!(&i.kind, pcb::Kind::Track { layer: Layer::TopOverlay, .. })).count();
            assert!(silk >= 1, "{} lost its cathode mark to clipping", p.id);
        }
    }

    #[test]
    fn tact_switch_outline_is_cut_at_the_pads() {
        let sw = crate::builtin().into_iter().find(|p| p.id == "SW-TACT-6MM").unwrap();
        let silk = sw.footprint.items.iter().filter(|i| matches!(&i.kind, pcb::Kind::Track { layer: Layer::TopOverlay, .. })).count();
        assert!(silk > 4, "the 6 mm square should be split around its four pads");
    }
}
