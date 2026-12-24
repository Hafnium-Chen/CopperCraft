//! Keepouts drawn on a copper layer. Altium keeps one as an ordinary track, arc, fill or region
//! with a flag; here each is a keepout region of the same shape, so nothing takes it for copper.

use crate::pcb::capsule;
use coppercraft_altium::pcb::{PcbDoc, Primitive, Region};
use coppercraft_model::geom::{Arc, Coord, Point, Polygon, pt};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb::{Kind, Layer, RegionKind};

pub(crate) use coppercraft_model::pcb::KEEPOUT_REV;

/// Every kind of object a keepout can keep out: via, track, copper, SMD pad, through-hole pad.
pub(crate) const ALL: i64 = 0b11111;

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

/// The object of `stream` a keepout `region` on `layer` was read from, the opposite of [`read`].
/// `None` for a region, and when the shape was edited into one that object cannot have.
pub(crate) fn drawn(stream: &str, layer: Layer, region: &Polygon) -> Option<Kind> {
    let p = &region.outline;
    let mid = |a: Point, b: Point| pt((a.x + b.x) / 2, (a.y + b.y) / 2);
    let kind = match (stream, p.len()) {
        ("Tracks6", 18) => Kind::Track { layer, a: mid(p[9], p[17]), b: mid(p[0], p[8]), width: p[0].distance(p[8]).round() as Coord },
        ("Fills6", 4) => {
            let (c, side) = (mid(p[0], p[2]), p[1] - p[0]);
            let half = pt((p[0].distance(p[1]) / 2.0).round() as Coord, (p[1].distance(p[2]) / 2.0).round() as Coord);
            Kind::Fill { layer, a: c - half, b: c + half, angle: (side.y as f64).atan2(side.x as f64).to_degrees() }
        }
        ("Arcs6", _) => middle(p).map(|(arc, width)| Kind::Arc { layer, arc, width })?,
        _ => return None,
    };
    let Kind::Region { polygon, .. } = read(kind.clone(), true) else { return None };
    // A mirrored part turns the ring round, so any order will do.
    let on = |a: &[Point], b: &[Point]| a.iter().all(|p| b.iter().any(|q| p.distance(*q) <= NEAR));
    (region.holes.is_empty() && on(p, &polygon.outline) && on(&polygon.outline, p)).then_some(kind)
}

/// How far rounding to Altium's units and turning with a part can move a point.
const NEAR: f64 = 20.0;

/// The arc and width that [`thick`] made `ring` from. The ring begins with the outer side, so
/// the longest run of points on one circle from its start is that.
fn middle(ring: &[Point]) -> Option<(Arc, Coord)> {
    let first = *ring.first()?;
    let (centre, end) = (2..ring.len()).rev().find_map(|e| {
        let c = centre(first, ring[e / 2], ring[e])?;
        ring[..=e].iter().all(|p| (p.distance(c) - first.distance(c)).abs() <= NEAR).then_some((c, e))
    })?;
    let outer = first.distance(centre);
    let angle = |p: Point| ((p.y - centre.y) as f64).atan2((p.x - centre.x) as f64).to_degrees();
    // A full circle comes back to its first point, which no circle through three points shows.
    let end = if ring.get(end + 1) == Some(&first) { end + 1 } else { end };
    let sweep: f64 = ring[..=end].windows(2).map(|w| (angle(w[1]) - angle(w[0]) + 180.0).rem_euclid(360.0) - 180.0).sum();
    let inner = ring.iter().map(|p| p.distance(centre)).fold(outer, f64::min);
    Some((Arc { centre, radius: ((outer + inner) / 2.0).round() as Coord, start: angle(first), sweep }, (outer - inner).round() as Coord))
}

/// The centre of the circle through three points.
fn centre(a: Point, b: Point, c: Point) -> Option<Point> {
    let ((bx, by), (cx, cy)) = [b - a, c - a].map(|p| (p.x as f64, p.y as f64)).into();
    let d = 2.0 * (bx * cy - by * cx);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let at = |v: f64| (v / d).round() as Coord;
    (d != 0.0).then(|| a + pt(at(cy * b2 - by * c2), at(bx * c2 - cx * b2)))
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
