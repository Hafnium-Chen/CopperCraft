//! What is under a point of the board, in the order clicks take it: [`under`] is the one list
//! that hover, clicks, double-clicks and drags read.

use super::{bottom_side, layer_of, placed_kind, seg_dist, shape, show_special, text_ring};
use coppercraft_model::geom::{Coord, Point, Rect, ring_area};
use coppercraft_model::pcb::{Board, Component, Kind, Layer};
use std::collections::HashMap;

/// The outlines that are expensive to build when picking on a dense board. Their geometry
/// depends on the committed board; the filter and layers are applied at query time.
#[derive(Default)]
pub struct BoardPickCache {
    key: Option<(u64, usize, bool)>,
    text: HashMap<u64, Outline>,
    parts: HashMap<u64, Part>,
}

struct Part {
    body: Outline,
    /// Its placed texts (designator, comment and others) by footprint item id.
    texts: Vec<(u64, Outline)>,
}

struct Outline {
    ring: Vec<Point>,
    bounds: Rect,
}

impl Outline {
    fn new(ring: Vec<Point>) -> Self {
        let bounds = ring.iter().copied().collect();
        Self { ring, bounds }
    }

    fn near(&self, q: Point, tol: Coord) -> bool {
        self.bounds.inflate(tol).contains(q) && shape::near(&self.ring, q, tol)
    }
}

impl BoardPickCache {
    pub fn update(&mut self, edits: u64, index: usize, b: &Board) {
        let key = (edits, index, show_special());
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.text = b.items.iter().filter_map(|i| if let Kind::Text(t) = &i.kind { Some((i.id.0, Outline::new(text_ring(t)))) } else { None }).collect();
        let copper = b.stack.copper_count();
        self.parts = b.components.iter().map(|c| {
            let texts = c.footprint.items.iter().filter(|i| matches!(i.kind, Kind::Text(_)));
            let texts = texts.filter_map(|i| if let Kind::Text(t) = placed_kind(c, &i.kind, copper, key.2) { (!t.text.trim().is_empty()).then(|| (i.id.0, Outline::new(text_ring(&t)))) } else { None });
            (c.id.0, Part { body: Outline::new(shape::hull(&shape::component_rings(c, 0))), texts: texts.collect() })
        }).collect();
    }
}

/// How the board is looked at while picking.
pub struct Look<'a> {
    pub cache: &'a BoardPickCache,
    pub active: Option<Layer>,
    pub shown: &'a dyn Fn(Layer) -> bool,
    /// Whether the Selection Filter lets a kind through; `None` asks for whole parts.
    pub on: &'a dyn Fn(Option<&Kind>) -> bool,
}

/// One object under the pointer: a board item or a part by `id`, or with `item` one primitive of
/// that part's footprint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub id: u64,
    pub item: Option<u64>,
    rank: u8,
    /// Within reach, but not under the pointer itself.
    miss: bool,
    size: f64,
}

/// Whether something of kind `k` is on layer `l`: a via on every copper layer it joins, a
/// through-hole pad on all of them.
fn on_layer(k: &Kind, l: Layer) -> bool {
    match (k, l) {
        (Kind::Via(v), Layer::Copper(n)) => match (v.from, v.to) {
            (Layer::Copper(a), Layer::Copper(b)) => (a.min(b)..=a.max(b)).contains(&n),
            _ => true,
        },
        (Kind::Pad(p), Layer::Copper(_)) if p.layer == Layer::MultiLayer => true,
        _ => layer_of(k) == l,
    }
}

/// Whether `q` is within `tol` of `k` (as placed on the board). Pours answer for their whole area.
fn hit(k: &Kind, text: Option<&Outline>, q: Point, tol: Coord) -> bool {
    match k {
        Kind::Track { a, b, width, .. } => seg_dist(q, *a, *b) <= (width / 2 + tol) as f64,
        Kind::Via(v) => q.distance(v.at) <= (v.diameter / 2 + tol) as f64,
        // Not in its holes, but near their edges.
        Kind::Region { polygon, .. } => shape::near(&polygon.outline, q, tol) && !polygon.holes.iter().any(|h| shape::contains(h, q) && !shape::at_edge(h, q, tol)),
        Kind::Pour(p) => shape::contains(&p.outline, q),
        Kind::Arc { arc, width, .. } if !arc.is_circle() => shape::contains(&shape::arc_band(arc, width / 2 + tol), q),
        Kind::Arc { arc, width, .. } => (q.distance(arc.centre) - arc.radius as f64).abs() <= (width / 2 + tol) as f64,
        Kind::Text(t) => text.map_or_else(|| shape::near(&text_ring(t), q, tol), |o| o.near(q, tol)),
        k => shape::item_rings(k, 0).is_some_and(|rs| rs.iter().any(|r| shape::near(r, q, tol))),
    }
}

/// The area an object covers, in square nm.
fn size(k: &Kind) -> f64 {
    let line = |len: f64, width: Coord| (len + width as f64) * width as f64;
    match k {
        Kind::Track { a, b, width, .. } => line(a.distance(*b), *width),
        Kind::Arc { arc, width, .. } => line(arc.radius as f64 * arc.sweep.abs().to_radians(), *width),
        Kind::Text(t) => ring_area(&text_ring(t)).abs(),
        k => shape::item_rings(k, 0).unwrap_or_default().iter().map(|r| ring_area(r).abs()).sum(),
    }
}

/// A look at one point of a board.
struct Scan<'a> {
    q: Point,
    tol: Coord,
    look: &'a Look<'a>,
    copper: usize,
    /// The side of the board the active layer is on: true for the bottom.
    side: Option<bool>,
}

impl Scan<'_> {
    fn rank(&self, k: &Kind) -> u8 {
        match (k, layer_of(k)) {
            (Kind::Pour(_), _) => 4,
            (Kind::Region { .. }, _) => 3,
            _ if self.look.active.is_some_and(|l| on_layer(k, l)) => 0,
            (_, l @ (Layer::TopOverlay | Layer::BottomOverlay)) => self.near_side(l == Layer::BottomOverlay),
            _ => 2,
        }
    }

    fn near_side(&self, bottom: bool) -> u8 {
        if self.side == Some(bottom) { 1 } else { 2 }
    }

    /// `k` as a candidate, when it is shown, let through and under the point.
    fn see(&self, id: u64, item: Option<u64>, k: &Kind, text: Option<&Outline>) -> Option<Under> {
        let seen = (self.look.on)(Some(k)) && (self.look.shown)(layer_of(k)) && hit(k, text, self.q, self.tol);
        seen.then(|| Under { id, item, rank: self.rank(k), miss: !hit(k, text, self.q, 0), size: size(k) })
    }

    /// Part `c` and its own primitives.
    fn part(&self, c: &Component, out: &mut Vec<Under>) {
        let Some(part) = self.look.cache.parts.get(&c.id.0) else { return };
        let body = |tol: Coord| if part.body.ring.is_empty() { self.q.distance(c.placement.at) <= tol as f64 } else { part.body.near(self.q, tol) };
        let on = body(self.tol);
        if !on && !part.texts.iter().any(|(_, t)| t.near(self.q, self.tol)) {
            return;
        }
        let whole = Under { id: c.id.0, item: None, rank: self.near_side(c.bottom()), miss: !body(0), size: ring_area(&part.body.ring).abs() };
        let placed: Vec<(u64, Kind)> = c.footprint.items.iter().map(|i| (i.id.0, placed_kind(c, &i.kind, self.copper, show_special()))).collect();
        if on && (self.look.on)(None) && (placed.is_empty() || placed.iter().any(|(_, k)| (self.look.shown)(layer_of(k)))) {
            out.push(whole);
        }
        for (id, k) in &placed {
            let text = part.texts.iter().find(|t| t.0 == *id).map(|t| &t.1);
            if matches!(k, Kind::Text(_)) && text.is_none() {
                continue;
            }
            // Pads and texts under the pointer stand on their own; a near miss inside the part, and
            // the lines drawn round it, are the part first.
            out.extend(self.see(c.id.0, Some(*id), k, text).map(|u| match k {
                Kind::Pad(_) | Kind::Text(_) | Kind::Via(_) if whole.miss || !u.miss => u,
                _ => Under { size: whole.size + 1.0, item: u.item, ..whole },
            }));
        }
    }
}

/// Everything under `q` within `tol`, in the order clicks take it, as in Altium. Things on the
/// active layer come first, then parts and silkscreen on its side of the board, then the other
/// layers, then regions, and pours last, so that neither hides what lies on it; among those the smallest first, and of equals the newest. A part's own
/// lines come straight after the part. Nothing on a hidden layer is listed.
pub fn under(b: &Board, q: Point, tol: Coord, look: &Look) -> Vec<Under> {
    let copper = b.stack.copper_count();
    let last = copper.max(2) as u8 - 1;
    let side = look.active.and_then(|l| match l {
        Layer::Copper(0) | Layer::TopOverlay | Layer::TopPaste | Layer::TopSolder => Some(false),
        Layer::Copper(n) if n >= last => Some(true),
        l => bottom_side(l).then_some(true),
    });
    let scan = Scan { q, tol, look, copper, side };
    let (mut out, mut lines, mut via) = (vec![], vec![], 0.0_f64);
    for i in b.items.iter().rev() {
        let Some(u) = scan.see(i.id.0, None, &i.kind, look.cache.text.get(&i.id.0)) else { continue };
        match i.kind {
            Kind::Track { .. } | Kind::Arc { .. } => lines.push(u),
            Kind::Via(_) if !u.miss => {
                via = via.max(u.size);
                out.push(u);
            }
            _ => out.push(u),
        }
    }
    // A via covers the ends of the tracks on it, however short they are.
    out.extend(lines.into_iter().map(|u| Under { size: u.size.max(via), ..u }));
    b.components.iter().rev().for_each(|c| scan.part(c, &mut out));
    out.sort_by(|a, b| (a.rank, a.miss).cmp(&(b.rank, b.miss)).then(a.size.total_cmp(&b.size)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::Id;
    use coppercraft_model::geom::{BoardPlacement, Polygon, pt};
    use coppercraft_model::pcb::{Footprint, Item, Pad, PadShape, Pour, RegionKind, Text, Via};

    const MM: i64 = 1_000_000;

    fn item(id: u64, kind: Kind) -> Item {
        Item { id: Id(id), origin: None, net: None, kind }
    }

    fn track(id: u64, layer: Layer, len: i64) -> Item {
        item(id, Kind::Track { layer, a: pt(0, 0), b: pt(len, 0), width: MM / 4 })
    }

    /// Everything at the origin: tracks on both sides, a top pour, and U1 (id 9) with a pad (1),
    /// its designator (2) and an outline (3) there.
    fn board() -> Board {
        let text = |text: &str| Kind::Text(Text { layer: Layer::TopOverlay, at: pt(-MM / 2, -MM / 2), text: text.into(), height: MM, stroke: MM / 10, angle: 0.0, mirror: false, font: Default::default() });
        let pad = Kind::Pad(Pad { name: "1".into(), at: pt(0, 0), angle: 0.0, layer: Layer::Copper(0), shape: PadShape::Rect, size: pt(MM / 2, MM / 2), bottom: None, mid: None, expansion: Default::default(), hole: None, net: None });
        let line = Kind::Track { layer: Layer::TopOverlay, a: pt(-3 * MM, 0), b: pt(3 * MM, 0), width: MM / 10 };
        let edge = Kind::Track { layer: Layer::TopOverlay, a: pt(-3 * MM, 3 * MM), b: pt(3 * MM, 3 * MM), width: MM / 10 };
        let footprint = Footprint { items: vec![item(1, pad), item(2, text(".Designator")), item(3, line), item(4, edge)], ..Default::default() };
        let part = Component { part: Default::default(), id: Id(9), origin: None, designator: "U1".into(), placement: BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror: false }, footprint, params: vec![], unique_id: String::new(), locked: false };
        let outline = vec![pt(-9 * MM, -9 * MM), pt(9 * MM, -9 * MM), pt(9 * MM, 9 * MM), pt(-9 * MM, 9 * MM)];
        let pour = Kind::Pour(Pour { name: "P".into(), layer: Layer::Copper(0), outline, net: None, order: 0, remove_islands: false, settings: Default::default(), fill: Default::default(), poured: 0 });
        Board { items: [track(20, Layer::Copper(0), 8 * MM), track(21, Layer::Copper(1), 6 * MM), item(22, pour)].map(Into::into).into(), components: vec![part.into()], ..Default::default() }
    }

    fn at_origin(b: &Board, active: Layer, shown: &dyn Fn(Layer) -> bool) -> Vec<(u64, Option<u64>)> {
        let mut cache = BoardPickCache::default();
        cache.update(0, 0, b);
        under(b, pt(0, 0), 10_000, &Look { cache: &cache, active: Some(active), shown, on: &|_| true }).iter().map(|u| (u.id, u.item)).collect()
    }

    #[test]
    fn the_active_layer_comes_first_then_the_smallest() {
        let b = board();
        let (pad, text, line, part, top, bottom, pour) = ((9, Some(1)), (9, Some(2)), (9, Some(3)), (9, None), (20, None), (21, None), (22, None));
        assert_eq!(at_origin(&b, Layer::Copper(0), &|_| true), [pad, top, text, part, line, bottom, pour]);
        assert_eq!(at_origin(&b, Layer::Copper(1), &|_| true), [bottom, pad, text, top, part, line, pour]);
        assert_eq!(at_origin(&b, Layer::TopOverlay, &|_| true), [text, part, line, pad, bottom, top, pour]);
    }

    #[test]
    fn nothing_on_a_hidden_layer_is_listed() {
        let b = board();
        let silk = at_origin(&b, Layer::Copper(0), &|l| l == Layer::TopOverlay);
        assert_eq!(silk, [(9, Some(2)), (9, None), (9, Some(3))]);
        assert_eq!(at_origin(&b, Layer::Copper(0), &|l| l == Layer::Copper(1)), [(21, None)], "a part with every layer hidden is not there");
    }

    fn region(id: u64, kind: RegionKind, layer: Layer, half: i64) -> Item {
        let square = |h: i64| vec![pt(-h, -h), pt(h, -h), pt(h, h), pt(-h, h)];
        let hole = square(MM).into_iter().map(|q| q + pt(3 * MM, 3 * MM)).collect();
        item(id, Kind::Region { layer, kind, polygon: Polygon { outline: square(half), holes: vec![hole] } })
    }

    #[test]
    fn regions_come_after_everything_on_them_smallest_first() {
        let mut b = board();
        b.items.push(region(30, RegionKind::Copper, Layer::Copper(0), 7 * MM).into());
        b.items.push(region(31, RegionKind::KeepOut, Layer::KeepOut, 6 * MM).into());
        b.items.push(region(32, RegionKind::Cutout, Layer::Copper(1), 5 * MM).into());
        for active in [Layer::Copper(0), Layer::KeepOut, Layer::TopOverlay] {
            let list = at_origin(&b, active, &|_| true);
            assert_eq!(list[list.len() - 4..], [(32, None), (31, None), (30, None), (22, None)], "{active:?}");
            assert_eq!(list.len(), 10);
        }
        assert!(!at_origin(&b, Layer::Copper(0), &|l| l != Layer::KeepOut).contains(&(31, None)), "hidden");
        // Alone it is taken by a click inside or near its edge, but not in its hole or outside.
        let mut b = Board { items: [region(30, RegionKind::Copper, Layer::Copper(0), 7 * MM)].map(Into::into).into(), ..Default::default() };
        let hit = |b: &Board, q: Point| {
            let mut cache = BoardPickCache::default();
            cache.update(0, 0, b);
            under(b, q, MM / 10, &Look { cache: &cache, active: None, shown: &|_| true, on: &|_| true }).len()
        };
        for (x, y, want) in [(0, 0, 1), (7 * MM + MM / 20, 0, 1), (8 * MM, 0, 0), (3 * MM, 3 * MM, 0), (4 * MM - MM / 20, 3 * MM, 1)] {
            assert_eq!(hit(&b, pt(x, y)), want, "{x}, {y}");
        }
        b.items.clear();
        assert_eq!(hit(&b, pt(0, 0)), 0);
    }

    #[test]
    fn a_pad_only_near_the_pointer_comes_after_the_part_it_is_in() {
        let (b, mut cache) = (board(), BoardPickCache::default());
        cache.update(0, 0, &b);
        let list = under(&b, pt(MM, MM), 2 * MM, &Look { cache: &cache, active: Some(Layer::Copper(0)), shown: &|_| true, on: &|_| true });
        let at = |item| list.iter().position(|u| u.id == 9 && u.item == item).unwrap();
        assert!(at(None) < at(Some(1)), "{list:?}");
    }

    #[test]
    fn a_via_comes_before_the_short_track_that_ends_on_it() {
        let mut b = board();
        b.items = [track(20, Layer::Copper(0), MM / 10), item(23, Kind::Via(Via { at: pt(0, 0), diameter: 2 * MM, hole: MM, from: Layer::Copper(0), to: Layer::Copper(1) }))].map(Into::into).into();
        b.components.clear();
        assert_eq!(at_origin(&b, Layer::Copper(0), &|_| true), [(23, None), (20, None)]);
    }
}
