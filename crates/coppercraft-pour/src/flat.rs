//! A board flattened into world copper shapes per copper layer, the same way coppercraft-gerber and
//! coppercraft-drc place footprints (mirrored components land on the opposite copper layers).

use crate::geo::{self, Contour};
use coppercraft_geom::{Arc, Coord, Placement, Point, Polygon, pt};
use coppercraft_model::pcb::*;

#[derive(Clone)]
pub enum Geo {
    /// Every point within `r` of the segment.
    Cap(Point, Point, f64),
    /// Outline then holes.
    Poly(Vec<Vec<Point>>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Copper,
    Pad,
    Via,
    /// A drilled hole, on every layer; `true` when plated.
    Hole(bool),
    /// Removes pour without clearance (a polygon cutout).
    Cutout,
    /// A keep-out: removes pour with clearance whatever its net.
    KeepOut,
}

#[derive(Clone)]
pub struct Cu {
    pub layer: usize,
    pub net: Option<NetId>,
    pub geo: Geo,
    pub role: Role,
    /// Pad centre and angle, for thermal spokes.
    pub at: Point,
    pub angle: f64,
    /// The board item index for free items, to skip the pour itself.
    pub item: Option<usize>,
    /// Owning component and source item indexes for footprint primitives.
    pub footprint_item: Option<(usize, usize)>,
}

impl Geo {
    /// Grown by `g`, as contours for a non-zero union.
    pub fn grown(&self, g: f64, tol: f64, out: &mut Vec<Contour>) {
        match self {
            Geo::Cap(a, b, r) => geo::capsule((a.x as f64, a.y as f64), (b.x as f64, b.y as f64), r + g, tol, out),
            Geo::Poly(rings) => {
                let cs = geo::polygon(rings);
                if g > 0.0 {
                    for c in &cs {
                        geo::stroke_ring(c, g, tol, out);
                    }
                }
                out.extend(cs);
            }
        }
    }

    /// Lower left and upper right corners of the box around it.
    pub fn bounds(&self) -> (Point, Point) {
        match self {
            Geo::Cap(a, b, r) => {
                let r = r.ceil() as Coord;
                (pt(a.x.min(b.x) - r, a.y.min(b.y) - r), pt(a.x.max(b.x) + r, a.y.max(b.y) + r))
            }
            Geo::Poly(rings) => {
                let o = rings.first().map_or(&[][..], |o| &o[..]);
                let lo = o.iter().fold(pt(Coord::MAX, Coord::MAX), |m, p| pt(m.x.min(p.x), m.y.min(p.y)));
                let hi = o.iter().fold(pt(Coord::MIN, Coord::MIN), |m, p| pt(m.x.max(p.x), m.y.max(p.y)));
                (lo, hi)
            }
        }
    }

    /// How far the shape reaches from `c` along the unit direction `d`.
    pub fn reach(&self, c: Point, d: (f64, f64)) -> f64 {
        let along = |p: Point| (p.x - c.x) as f64 * d.0 + (p.y - c.y) as f64 * d.1;
        match self {
            Geo::Cap(a, b, r) => along(*a).max(along(*b)) + r,
            Geo::Poly(rings) => rings.first().map_or(0.0, |o| o.iter().map(|p| along(*p)).fold(0.0, f64::max)),
        }
    }
}

impl Cu {
    /// Feed everything a pour reads from this object into `h`.
    pub fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.net.hash(h);
        let role: u8 = match self.role {
            Role::Copper => 0,
            Role::Pad => 1,
            Role::Via => 2,
            Role::Hole(false) => 3,
            Role::Hole(true) => 4,
            Role::Cutout => 5,
            Role::KeepOut => 6,
        };
        role.hash(h);
        self.at.hash(h);
        self.angle.to_bits().hash(h);
        match &self.geo {
            Geo::Cap(a, b, r) => (a, b, r.to_bits()).hash(h),
            Geo::Poly(rings) => rings.hash(h),
        }
    }
}

#[derive(Clone, Copy)]
struct Xf(Option<Placement>);

impl Xf {
    fn p(&self, p: Point) -> Point {
        self.0.map_or(p, |pl| pl.apply(p))
    }
    fn mirror(&self) -> bool {
        self.0.is_some_and(|p| p.mirror)
    }
    fn angle(&self, a: f64) -> f64 {
        self.0.map_or(a, |p| p.angle(a))
    }
    fn arc(&self, a: &Arc) -> Arc {
        match self.0 {
            None => *a,
            Some(pl) => Arc { centre: pl.apply(a.centre), radius: a.radius, start: pl.angle(a.start), sweep: if pl.mirror { -a.sweep } else { a.sweep } },
        }
    }
}

/// The board's copper layers, top to bottom.
pub fn copper_layers(board: &Board) -> Vec<Layer> {
    let layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() { vec![Layer::Copper(0), Layer::Copper(1)] } else { layers }
}

pub fn cu_pos(layers: &[Layer], l: Layer) -> Option<usize> {
    layers.iter().position(|x| *x == l).or(match l {
        Layer::Copper(i) if (i as usize) < layers.len() => Some(i as usize),
        _ => None,
    })
}

struct Flat<'a> {
    layers: &'a [Layer],
    tol: Coord,
    out: Vec<Cu>,
    /// [`Board::stripped`] by object, and the component being flattened.
    stripped: std::collections::HashMap<(coppercraft_model::Id, Option<&'a str>), &'a [Layer]>,
    comp: Option<coppercraft_model::Id>,
}

/// Every copper object of the board, pour fills included.
pub fn flatten(board: &Board, tol: Coord) -> Vec<Cu> {
    let layers = copper_layers(board);
    let stripped = board.stripped.iter().map(|s| ((s.id, s.pad.as_deref()), &s.layers[..])).collect();
    let mut f = Flat { layers: &layers, tol, out: vec![], stripped, comp: None };
    for (i, item) in board.items.iter().enumerate() {
        f.item(item, Xf(None), Some(i));
    }
    for (component, comp) in board.components.iter().enumerate() {
        f.comp = Some(comp.id);
        for (index, item) in comp.footprint.items.iter().enumerate() {
            let start = f.out.len();
            f.item(item, Xf(Some(comp.placement.xf())), None);
            for copper in &mut f.out[start..] {
                copper.footprint_item = Some((component, index));
            }
        }
    }
    f.out
}

/// The copper [`flatten`] makes of board pour `item` on copper layer `layer`, if it held `fill`.
pub fn fill(item: &Item, idx: Option<usize>, layer: usize, fill: &[Polygon]) -> Vec<Cu> {
    let Kind::Pour(p) = &item.kind else { return vec![] };
    fill.iter().map(|g| {
        let rings = std::iter::once(&g.outline).chain(&g.holes).cloned().collect();
        Cu { layer, net: p.net.or(item.net), geo: Geo::Poly(rings), role: Role::Copper, at: Point::ZERO, angle: 0.0, item: idx, footprint_item: None }
    }).collect()
}

fn rect(c: Point, w: Coord, h: Coord, angle: f64) -> Vec<Point> {
    let (hw, hh) = (w / 2, h / 2);
    [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].iter().map(|p| p.rotated(angle) + c).collect()
}

/// Corner arcs drawn from outside: tangent vertices, so the polygon covers the true pad.
fn rounded_rect(c: Point, w: Coord, h: Coord, r: Coord, angle: f64) -> Vec<Point> {
    let (hw, hh) = ((w / 2 - r) as f64, (h / 2 - r) as f64);
    let n = 8;
    let step = 90.0 / n as f64;
    let big = r as f64 / (step.to_radians() / 2.0).cos();
    let mut pts = vec![];
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        let (cx, cy) = (sx * hw, sy * hh);
        let a0 = k as f64 * 90.0;
        pts.push(pt((cx + r as f64 * a0.to_radians().cos()).round() as Coord, (cy + r as f64 * a0.to_radians().sin()).round() as Coord));
        for i in 0..n {
            let a = (a0 + step * (i as f64 + 0.5)).to_radians();
            pts.push(pt((cx + big * a.cos()).round() as Coord, (cy + big * a.sin()).round() as Coord));
        }
        let a1 = (a0 + 90.0).to_radians();
        pts.push(pt((cx + r as f64 * a1.cos()).round() as Coord, (cy + r as f64 * a1.sin()).round() as Coord));
    }
    pts.iter().map(|p| p.rotated(angle) + c).collect()
}

fn oval(at: Point, w: Coord, h: Coord, angle: f64) -> Geo {
    let (long, short) = (w.max(h), w.min(h));
    let half = (long - short) / 2;
    let dir = if w >= h { pt(half, 0) } else { pt(0, half) }.rotated(angle);
    Geo::Cap(at - dir, at + dir, short as f64 / 2.0)
}

pub fn pad_geo(at: Point, angle: f64, shape: PadShape, size: Point) -> Option<Geo> {
    let (w, h) = (size.x, size.y);
    if w <= 0 || h <= 0 {
        return None;
    }
    let (hw, hh) = (w / 2, h / 2);
    Some(match shape {
        PadShape::Round => oval(at, w, h, angle),
        PadShape::Rect => Geo::Poly(vec![rect(at, w, h, angle)]),
        PadShape::Octagon => {
            let k = w.min(h) / 4;
            let v = [pt(hw - k, -hh), pt(hw, -hh + k), pt(hw, hh - k), pt(hw - k, hh), pt(-hw + k, hh), pt(-hw, hh - k), pt(-hw, -hh + k), pt(-hw + k, -hh)];
            Geo::Poly(vec![v.iter().map(|p| p.rotated(angle) + at).collect()])
        }
        PadShape::RoundRect(pct) => {
            let r = (w.min(h) as f64 / 2.0 * f64::from(pct) / 100.0).round() as Coord;
            if r <= 0 {
                return pad_geo(at, angle, PadShape::Rect, size);
            }
            if 2 * r >= w.min(h) {
                return Some(oval(at, w, h, angle));
            }
            Geo::Poly(vec![rounded_rect(at, w, h, r, angle)])
        }
    })
}

impl Flat<'_> {
    fn n(&self) -> usize {
        self.layers.len()
    }

    fn targets(&self, l: Layer, mirror: bool) -> Vec<usize> {
        match l {
            Layer::Copper(_) | Layer::Plane(_) => cu_pos(self.layers, l).map(|p| if mirror { self.n() - 1 - p } else { p }).into_iter().collect(),
            Layer::MultiLayer | Layer::KeepOut => (0..self.n()).collect(),
            _ => vec![],
        }
    }

    fn put(&mut self, l: Layer, xf: Xf, net: Option<NetId>, geo: Geo, role: Role, item: Option<usize>) {
        let role = if l == Layer::KeepOut { Role::KeepOut } else { role };
        for layer in self.targets(l, xf.mirror()) {
            self.out.push(Cu { layer, net, geo: geo.clone(), role, at: Point::ZERO, angle: 0.0, item, footprint_item: None });
        }
    }

    fn item(&mut self, item: &Item, xf: Xf, idx: Option<usize>) {
        let net = item.net;
        match &item.kind {
            Kind::Track { layer, a, b, width } => self.put(*layer, xf, net, Geo::Cap(xf.p(*a), xf.p(*b), *width as f64 / 2.0), Role::Copper, idx),
            Kind::Arc { layer, arc, width } => {
                // Chords sit inside the true centre line by at most `tol`; widen to cover it.
                let pts = xf.arc(arc).flatten(self.tol);
                let r = *width as f64 / 2.0 + self.tol as f64;
                for w in pts.windows(2) {
                    self.put(*layer, xf, net, Geo::Cap(w[0], w[1], r), Role::Copper, idx);
                }
            }
            Kind::Via(v) => {
                let at = xf.p(v.at);
                if let (Some(a), Some(b)) = (cu_pos(self.layers, v.from), cu_pos(self.layers, v.to)) {
                    let bare = self.stripped.get(&(item.id, None)).copied().unwrap_or_default();
                    for layer in a.min(b)..=a.max(b) {
                        let size = if bare.contains(&self.layers[layer]) { v.hole } else { v.diameter };
                        self.out.push(Cu { layer, net, geo: Geo::Cap(at, at, size as f64 / 2.0), role: Role::Via, at, angle: 0.0, item: idx, footprint_item: None });
                    }
                }
                for layer in 0..self.n() {
                    self.out.push(Cu { layer, net, geo: Geo::Cap(at, at, v.hole as f64 / 2.0), role: Role::Hole(true), at, angle: 0.0, item: idx, footprint_item: None });
                }
            }
            Kind::Pad(p) => self.pad(item.id, p, net, xf, idx),
            Kind::Fill { layer, a, b, angle } => {
                let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                let ring = rect(Point::ZERO, (b.x - a.x).abs(), (b.y - a.y).abs(), *angle).into_iter().map(|p| xf.p(p + c)).collect();
                self.put(*layer, xf, net, Geo::Poly(vec![ring]), Role::Copper, idx);
            }
            Kind::Region { layer, polygon, kind } => {
                let rings: Vec<Vec<Point>> = std::iter::once(&polygon.outline).chain(&polygon.holes).map(|r| r.iter().map(|p| xf.p(*p)).collect()).collect();
                let role = match kind {
                    RegionKind::Copper | RegionKind::Teardrop => Role::Copper,
                    RegionKind::Cutout => Role::Cutout,
                    RegionKind::KeepOut => Role::KeepOut,
                    RegionKind::BoardCutout => return,
                };
                self.put(*layer, xf, net, Geo::Poly(rings), role, idx);
            }
            Kind::Text(t) if t.layer.is_copper() => {
                // The box of what is plotted: an outline font can be much wider than the stroke font.
                let (lo, hi, s) = match &t.font {
                    TextFont::Stroke | TextFont::StrokeAltium => {
                        let w = coppercraft_model::stroke_font::width_spaced(&t.text, t.height, t.font.altium_spacing());
                        let (x0, x1) = if t.mirror { (-w, 0) } else { (0, w) };
                        // Strokes reach half their width past the glyph box.
                        (pt(x0, 0), pt(x1, t.height), t.stroke as f64 / 2.0)
                    }
                    TextFont::TrueType { family, bold, italic } => {
                        let drawn = coppercraft_gerber::ttf::outlines(&t.text, family, *bold, *italic, t.height, t.mirror);
                        let points = || drawn.iter().flat_map(|p| p.outline.iter().copied());
                        let Some(first) = points().next() else { return };
                        let lo = points().fold(first, |m, p| pt(m.x.min(p.x), m.y.min(p.y)));
                        let hi = points().fold(first, |m, p| pt(m.x.max(p.x), m.y.max(p.y)));
                        (lo, hi, 0.0)
                    }
                };
                let ring = [lo, pt(hi.x, lo.y), hi, pt(lo.x, hi.y)].iter().map(|p| xf.p(t.at + p.rotated(t.angle))).collect::<Vec<_>>();
                if s > 0.0 {
                    for i in 0..ring.len() {
                        self.put(t.layer, xf, net, Geo::Cap(ring[i], ring[(i + 1) % ring.len()], s), Role::Copper, idx);
                    }
                }
                self.put(t.layer, xf, net, Geo::Poly(vec![ring]), Role::Copper, idx);
            }
            Kind::Pour(p) => {
                for g in &p.fill {
                    let rings: Vec<Vec<Point>> = std::iter::once(&g.outline).chain(&g.holes).map(|r| r.iter().map(|q| xf.p(*q)).collect()).collect();
                    self.put(p.layer, xf, p.net.or(net), Geo::Poly(rings), Role::Copper, idx);
                }
            }
            // The lines, arcs and text a copper dimension plots.
            Kind::Dimension(d) if d.layer.is_copper() => {
                for kind in d.shapes() {
                    self.item(&Item { id: item.id, origin: None, net, kind }, xf, idx);
                }
            }
            _ => {}
        }
    }

    fn pad(&mut self, id: coppercraft_model::Id, pad: &Pad, item_net: Option<NetId>, xf: Xf, idx: Option<usize>) {
        let n = self.n();
        let at = xf.p(pad.at);
        let angle = xf.angle(pad.angle);
        let net = pad.net.or(item_net);
        let positions: Vec<usize> = match pad.layer {
            Layer::MultiLayer => (0..n).collect(),
            l => cu_pos(self.layers, l).into_iter().collect(),
        };
        for p in positions {
            let (shape, size) = if p + 1 == n && n > 1 { pad.bottom.unwrap_or((pad.shape, pad.size)) } else { (pad.shape, pad.size) };
            let layer = if xf.mirror() { n - 1 - p } else { p };
            // Without a pad on this layer, only the plated barrel (pushed below) is there.
            let bare = self.comp.and_then(|c| self.stripped.get(&(c, Some(pad.name.as_str())))).or_else(|| self.stripped.get(&(id, None)));
            if pad.hole.as_ref().is_some_and(|h| h.plated) && bare.is_some_and(|l| l.contains(&self.layers[layer])) {
                continue;
            }
            if let Some(geo) = pad_geo(at, angle, shape, size) {
                self.out.push(Cu { layer, net, geo, role: Role::Pad, at, angle, item: idx, footprint_item: None });
            }
        }
        if let Some(h) = &pad.hole {
            let r = h.diameter as f64 / 2.0;
            let (a, b) = match h.slot.filter(|s| *s > h.diameter) {
                Some(len) => {
                    let half = pt((len - h.diameter) / 2, 0).rotated(angle);
                    (at - half, at + half)
                }
                None => (at, at),
            };
            for layer in 0..n {
                self.out.push(Cu { layer, net, geo: Geo::Cap(a, b, r), role: Role::Hole(h.plated), at, angle, item: idx, footprint_item: None });
            }
        }
    }
}
