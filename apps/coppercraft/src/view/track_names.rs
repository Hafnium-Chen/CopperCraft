//! Where the net name goes along a track: in the parts that no pad, via or other name covers.

use super::{BoardCache, Xf, drill, shape};
use coppercraft_model::geom::{Coord, Point, Rect};
use coppercraft_model::pcb;
use egui::{Pos2, Vec2};

/// A stretch of a track, in nm from its start.
pub(super) type Span = (f64, f64);

/// The height of the name on a track this wide, in nm.
pub(super) fn height(width: Coord) -> f64 {
    width as f64 * 0.7
}

/// How much longer than its name a stretch must be to take it.
pub(super) const ROOM: f64 = 1.3;

impl BoardCache {
    /// The parts of track `i` that no pad or via covers, worked out the first time its name is drawn.
    pub(super) fn free_spans(&self, i: usize) -> Vec<Span> {
        let (layer, pcb::Kind::Track { a, b, width, .. }, _) = &self.prims[i] else { return vec![] };
        let work = || {
            let half = height(*width) / 2.0;
            let r = Rect::new(*a, *b).inflate(half as Coord + 1);
            let near = self.tree.locate_in_envelope_intersecting(&rstar::AABB::from_corners([r.min.x, r.min.y], [r.max.x, r.max.y]));
            let covers = near.map(|e| &self.prims[e.data]).filter(|(l, k, _)| drill(k).is_some() || (l == layer || *l == pcb::Layer::MultiLayer) && matches!(k, pcb::Kind::Pad(_)));
            let covered = covers.filter_map(|(_, k, _)| shape::item_rings(k, 0)).flatten().filter_map(|ring| covered(&ring, *a, *b, half)).collect();
            free(covered, a.distance(*b))
        };
        self.free.borrow_mut().entry(i).or_insert_with(work).clone()
    }
}

/// The stretch of the line from `a` to `b` that `ring` covers, for writing `half` tall to each side.
fn covered(ring: &[Point], a: Point, b: Point, half: f64) -> Option<Span> {
    let (d, len) = (b - a, a.distance(b));
    if len == 0.0 {
        return None;
    }
    let (ux, uy) = (d.x as f64 / len, d.y as f64 / len);
    let pts: Vec<(f64, f64)> = ring.iter().map(|q| ((q.x - a.x) as f64, (q.y - a.y) as f64)).map(|(x, y)| (x * ux + y * uy, y * ux - x * uy)).collect();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for (i, &p) in pts.iter().enumerate() {
        let q = pts[(i + 1) % pts.len()];
        // The part of this edge within the band the writing takes.
        let Some((s, t)) = clip(p.1, q.1 - p.1, -half, half, (0.0, 1.0)) else { continue };
        for x in [s, t].map(|t| p.0 + (q.0 - p.0) * t) {
            (lo, hi) = (lo.min(x), hi.max(x));
        }
    }
    (lo < hi).then_some((lo, hi))
}

/// The part of `t` where `at + t * step` lies between `lo` and `hi`.
fn clip(at: f64, step: f64, lo: f64, hi: f64, t: Span) -> Option<Span> {
    if step == 0.0 {
        return (lo..=hi).contains(&at).then_some(t);
    }
    let (p, q) = ((lo - at) / step, (hi - at) / step);
    let (s, e) = (t.0.max(p.min(q)), t.1.min(p.max(q)));
    (s < e).then_some((s, e))
}

/// What is left of a track `len` long.
fn free(mut covered: Vec<Span>, len: f64) -> Vec<Span> {
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut from) = (vec![], 0.0f64);
    for (s, e) in covered {
        if s > from {
            out.push((from, s.min(len)));
        }
        from = from.max(e);
    }
    if from < len {
        out.push((from, len));
    }
    out.retain(|(s, e)| e > s);
    out
}

/// Where the names go, as the middle of each in nm along the track, best first, and how many of
/// them to write. Names `label` long keep their places while the view moves: one per stretch of about four label
/// lengths of each free part, or one in the middle of the longest. When none of those is whole in
/// `view` (the stretch of the track on screen), the longest free part in view gets one.
pub(super) fn places(free: &[Span], label: f64, view: Span) -> (Vec<f64>, usize) {
    let fits = |(s, e): &Span| e - s >= label * ROOM;
    let whole = |at: &f64| at - label / 2.0 >= view.0 && at + label / 2.0 <= view.1;
    let longest = |mut v: Vec<Span>| -> Vec<f64> {
        v.retain(fits);
        v.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
        v.into_iter().map(|(s, e)| (s + e) / 2.0).collect()
    };
    let mut fixed: Vec<f64> = vec![];
    for (s, e) in free {
        let count = ((e - s) / (label * 4.0)).floor();
        fixed.extend((0..count as usize).map(|i| s + (e - s) * (i as f64 + 0.5) / count));
    }
    let one = fixed.is_empty();
    if one {
        // The first stands; the others wait in case another name is in its way.
        fixed = longest(free.to_vec());
    }
    if one && fixed.first().is_some_and(whole) || !one && fixed.iter().any(whole) {
        fixed.retain(whole);
        let count = if one { 1 } else { fixed.len() };
        return (fixed, count);
    }
    (longest(free.iter().map(|(s, e)| (s.max(view.0), e.min(view.1))).collect()), 1)
}

/// The stretch of the line from `a` to `b` inside the window `clip_to`, in nm from `a`.
pub(super) fn in_view(xf: &Xf, a: Point, b: Point, clip_to: egui::Rect) -> Span {
    let (p, q) = (xf.p(a), xf.p(b));
    let part = clip(p.x.into(), (q.x - p.x).into(), clip_to.min.x.into(), clip_to.max.x.into(), (0.0, 1.0))
        .and_then(|t| clip(p.y.into(), (q.y - p.y).into(), clip_to.min.y.into(), clip_to.max.y.into(), t));
    let len = a.distance(b);
    part.map_or((0.0, 0.0), |(s, e)| (s * len, e * len))
}

/// The box a name takes on screen, turned with its track.
pub(super) struct Name {
    pub at: Pos2,
    /// Along the writing, one long.
    pub along: Vec2,
    /// Half its length and half its height.
    pub half: Vec2,
}

impl Name {
    pub(super) fn meets(&self, other: &Name) -> bool {
        let d = other.at - self.at;
        if d.length() > self.half.length() + other.half.length() {
            return false;
        }
        let reach = |n: &Name, axis: Vec2| n.half.x * n.along.dot(axis).abs() + n.half.y * n.along.rot90().dot(axis).abs();
        [self.along, self.along.rot90(), other.along, other.along.rot90()].into_iter().all(|axis| d.dot(axis).abs() < reach(self, axis) + reach(other, axis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{LayerLook, board, rgb, tests::scene};
    use coppercraft_model::geom::pt;
    use egui::{Shape, vec2};

    const MM: Coord = 1_000_000;

    fn item(id: u64, kind: pcb::Kind) -> pcb::Item {
        pcb::Item { id: coppercraft_model::Id(id), origin: None, net: Some(pcb::NetId(0)), kind }
    }

    fn track(id: u64, a: Point, b: Point) -> pcb::Item {
        item(id, pcb::Kind::Track { layer: pcb::Layer::Copper(0), a, b, width: MM / 2 })
    }

    fn pad(id: u64, at: Point, size: Point) -> pcb::Item {
        item(id, pcb::Kind::Pad(pcb::Pad {
            name: String::new(), at, angle: 0.0, layer: pcb::Layer::Copper(0), shape: pcb::PadShape::Rect,
            size, bottom: None, mid: None, expansion: Default::default(), hole: None, net: None,
        }))
    }

    /// The middles of the names written on tracks of net PLLFILT, in mm: pads and vias are too small on
    /// screen to have one, or are left out by their place.
    fn names(items: Vec<pcb::Item>) -> Vec<[f32; 2]> {
        let b = pcb::Board { nets: ["PLLFILT"].map(|name| pcb::Net { name: name.into() }).into(), items: items.into_iter().map(Into::into).collect(), ..Default::default() };
        let xf = Xf { screen: egui::pos2(400.0, 400.0), centre: Pos2::ZERO, zoom: 1.0 };
        let looks = [pcb::Layer::Copper(0), pcb::Layer::MultiLayer].map(|l| LayerLook::new(l, rgb(0xFF0000), true));
        let mm = |p: Pos2| [(p.x - 400.0) * 0.0254, (400.0 - p.y) * 0.0254];
        let mut out: Vec<[f32; 2]> = scene(|p| board(p, &xf, &b, &looks, pcb::Layer::Copper(0), None))
            .iter()
            .filter_map(|s| match s {
                Shape::Text(t) if t.galley.job.text == "PLLFILT" && (t.galley.size().y * 0.0254) > 0.38 => Some(mm(t.pos + egui::emath::Rot2::from_angle(t.angle) * (t.galley.size() / 2.0))),
                _ => None,
            })
            .collect();
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    }

    /// A USB hub: the track ends in a long pad, which cut its name off.
    #[test]
    fn a_name_moves_off_the_pad_its_track_ends_in() {
        let t = track(1, pt(0, 0), pt(5 * MM, 0));
        let at = names(vec![t.clone()]);
        assert!(at.len() == 1 && (at[0][0] - 2.5).abs() < 0.1, "alone, in the middle: {at:?}");
        let at = names(vec![t.clone(), pad(2, pt(4 * MM, 0), pt(3 * MM, MM / 2))]);
        assert!(at.len() == 1 && (at[0][0] - 1.25).abs() < 0.1, "in the middle of what the pad leaves: {at:?}");
        // A via over the middle leaves two halves too short for the name: it is left out.
        let via = item(3, pcb::Kind::Via(pcb::Via { at: pt(5 * MM / 2, 0), diameter: 2 * MM, hole: MM, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() }));
        assert!(names(vec![t, via]).iter().all(|q| q[0] > 1.6 && q[0] < 3.4), "only the via's own name");
    }

    #[test]
    fn names_on_tracks_that_cross_do_not_overlap() {
        let cross = vec![track(1, pt(-2 * MM, 0), pt(2 * MM, 0)), track(2, pt(0, -2 * MM), pt(0, 2 * MM))];
        assert_eq!(names(cross).len(), 1);
        // Side by side on a slope they are clear of each other.
        assert_eq!(names(vec![track(1, pt(0, 0), pt(3 * MM, 3 * MM)), track(2, pt(MM, 0), pt(4 * MM, 3 * MM))]).len(), 2);
    }

    #[test]
    fn a_name_keeps_its_place_until_it_leaves_the_view() {
        let all = (0.0, 100.0);
        assert_eq!(places(&[all], 20.0, all), (vec![50.0], 1));
        assert_eq!(places(&[all], 10.0, all), (vec![25.0, 75.0], 2));
        assert_eq!(places(&[all], 20.0, (30.0, 100.0)), (vec![50.0], 1), "still whole in view");
        assert_eq!(places(&[all], 20.0, (60.0, 100.0)), (vec![80.0], 1), "gone from view: the middle of what shows");
        assert_eq!(places(&[(0.0, 30.0), (40.0, 100.0)], 20.0, all).0[0], 70.0, "the longest free part");
        assert_eq!(places(&[(0.0, 25.0), (80.0, 100.0)], 20.0, all).0, [0.0; 0], "no part is long enough");
    }

    #[test]
    fn what_a_pad_covers_counts_only_where_the_writing_goes() {
        let ring = [pt(40, -5), pt(60, -5), pt(60, 50), pt(40, 50)];
        assert_eq!(covered(&ring, pt(0, 0), pt(100, 0), 10.0), Some((40.0, 60.0)));
        assert_eq!(covered(&ring, pt(0, -20), pt(100, -20), 10.0), None);
        assert_eq!(free(vec![(40.0, 60.0), (90.0, 120.0), (-5.0, 10.0)], 100.0), [(10.0, 40.0), (60.0, 90.0)]);
        let name = |x: f32, y: f32| Name { at: egui::pos2(x, y), along: vec2(1.0, 0.0), half: vec2(10.0, 2.0) };
        assert!(name(0.0, 0.0).meets(&name(15.0, 3.0)) && !name(0.0, 0.0).meets(&name(15.0, 5.0)));
    }
}
