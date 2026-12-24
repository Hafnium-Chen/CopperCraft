//! Keepouts drawn on a copper layer. Altium keeps one as an ordinary track, arc, fill or region
//! with a flag; here each is a keepout region of the same shape, so nothing takes it for copper.

use crate::pcb::capsule;
use coppercraft_altium::pcb::{PcbDoc, Primitive, Region};
use coppercraft_model::geom::{Arc, Coord, Point, Polygon};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb::{Kind, Layer, RegionKind};

/// The import revision from which they are read as keepouts. Before, they were copper.
pub(crate) const KEEPOUT_REV: u32 = 8;

/// Every kind of object a keepout can keep out: via, track, copper, SMD pad, through-hole pad.
const ALL: i64 = 0b11111;

/// `kind` as the keepout it is, when its record is `flagged` and it is on a copper layer.
pub(crate) fn read(kind: Kind, flagged: bool) -> Kind {
    let (layer, polygon) = match kind {
        Kind::Track { layer, a, b, width } if flagged && layer.is_copper() => (layer, capsule(a, b, width)),
        Kind::Arc { layer, arc, width } if flagged && layer.is_copper() => (layer, thick(arc, width)),
        Kind::Fill { layer, a, b, angle } if flagged && layer.is_copper() => (layer, Polygon::new(fill_ring(a, b, angle))),
        kind => return kind,
    };
    Kind::Region { layer, polygon, kind: RegionKind::KeepOut }
}

/// What an arc `width` wide with round ends covers, as one ring: a full circle is cut open where
/// it starts, and one as wide as its radius is the whole disc.
fn thick(arc: Arc, width: Coord) -> Polygon {
    const ERR: Coord = 1_000;
    let half = width / 2;
    let side = |radius: Coord| Arc { radius, ..arc }.flatten(ERR);
    let (outer, mut inner) = (side(arc.radius + half), if arc.radius > half { side(arc.radius - half) } else { vec![] });
    inner.reverse();
    // The ends of a nearly full circle run into each other: closed, it covers the gap too.
    let gap = (360.0 - arc.sweep.abs()).max(0.0).to_radians() * arc.radius as f64;
    if inner.is_empty() || gap <= width as f64 {
        let full = |radius: Coord| Arc { radius, sweep: 360.0, ..arc }.flatten(ERR);
        let mut ring = full(arc.radius + half);
        if !inner.is_empty() {
            ring.extend(full(arc.radius - half).into_iter().rev());
        }
        return Polygon::new(ring);
    }
    let turn = 180.0_f64.copysign(arc.sweep);
    let cap = |centre: Point, start: f64| Arc { centre, radius: half, start, sweep: turn }.flatten(ERR);
    let mut ring = [outer, cap(arc.end_point(), arc.end_angle()), inner, cap(arc.start_point(), arc.start + 180.0)].concat();
    ring.dedup();
    Polygon::new(ring)
}

/// Whether record `i` of `stream` is flagged as a keepout.
pub(crate) fn flagged(doc: &PcbDoc, stream: &str, i: usize) -> bool {
    match stream {
        "Tracks6" => doc.tracks().get(i).is_some_and(Primitive::is_keepout),
        "Arcs6" => doc.arcs().get(i).is_some_and(Primitive::is_keepout),
        "Fills6" => doc.fills().get(i).is_some_and(Primitive::is_keepout),
        "Regions6" => doc.regions().get(i).is_some_and(Primitive::is_keepout),
        _ => false,
    }
}

/// How many keepouts of the file keep out only some kinds of object: a byte of the record, or a
/// region's property. Older records end before it and keep out everything.
pub(crate) fn partial(doc: &PcbDoc) -> usize {
    fn some<T: Primitive>(v: &[T], at: usize) -> usize {
        v.iter().filter(|p| p.is_keepout() && p.main().get(at).is_some_and(|&b| i64::from(b) & ALL != ALL)).count()
    }
    let region = |r: &&Region| r.is_keepout() && r.props().get_i64("KEEPOUTRESTRICTIONS").is_some_and(|v| v & ALL != ALL);
    some(doc.tracks(), 45) + some(doc.arcs(), 56) + some(doc.fills(), 46) + doc.regions().iter().filter(region).count()
}

/// How far `now` is from `was`, when it is the same shape in another place.
pub(crate) fn shift(now: &Polygon, was: &Polygon) -> Option<Point> {
    let d = *now.outline.first()? - *was.outline.first()?;
    let same = |a: &[Point], b: &[Point]| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| *p - *q == d);
    (same(&now.outline, &was.outline) && now.holes.len() == was.holes.len() && now.holes.iter().zip(&was.holes).all(|(a, b)| same(a, b))).then_some(d)
}

/// Whether a flagged record on `layer` was read as a keepout region by import revision `rev`.
pub(crate) fn is_region(rev: u32, flagged: bool, layer: Layer) -> bool {
    rev >= KEEPOUT_REV && flagged && layer.is_copper()
}
