//! The two halves of a differential pair dragged as one, their gap and widths kept.

use coppercraft_model::geom::{Point, segment_distance};
use coppercraft_model::{pairs, pcb};

use super::run::{Net, Run};
use super::{Line, Plan, Port, Side, Slide};

/// Rounding of the corners, which the gap may lose.
const SLACK: f64 = 10.0;

/// Tracks whose distances to a line differ by less than this are on one line.
const LEVEL: f64 = 1_000.0;

/// The other half of a dragged track's pair.
pub(in crate::commands) struct Half {
    /// The track beside it.
    pub(in crate::commands) id: u64,
    /// The pair's name.
    pub(in crate::commands) name: String,
    /// The run of each half, when there are length matching bumps on them to take along.
    pub(in crate::commands) runs: Option<[Run; 2]>,
}

/// The track that runs beside track `i` as the other half of its pair, within two and a half times
/// the pair's gap (farther off the two are not coupled). `lands` are the pads and vias of the board.
pub(in crate::commands) fn partner(b: &pcb::Board, lands: &[Port], i: usize) -> Option<Half> {
    let pcb::Kind::Track { layer, a, b: e, .. } = b.items[i].kind else { return None };
    let net = b.items[i].net.filter(|_| layer.is_copper() && a != e)?;
    let pair = pairs::diff_pairs(b).into_iter().find(|p| p.pos == net || p.neg == net)?;
    let other = if pair.pos == net { pair.neg } else { pair.pos };
    let most = 2.5 * coppercraft_route::pair_rules(b, &pair, Some(layer)).gap.max(100_000) as f64;
    let half = |j: usize, runs| Some(Half { id: b.items[j].id.0, name: pair.name.clone(), runs });
    if let Some((j, runs)) = bumpy(b, lands, i, [net, other], most) {
        return half(j, Some(runs));
    }
    let (j, gap, _) = beside(b, i, &[(a, e)], other).min_by(|x, y| x.1.total_cmp(&y.1))?;
    if gap <= most { half(j, None) } else { None }
}

/// The tracks of `net` that run beside the `legs` (tracks along one line, as wide as track `i` and
/// on its layer): each with its gap to them and how much of it is beside the first leg.
fn beside<'a>(b: &'a pcb::Board, i: usize, legs: &'a [Line], net: pcb::NetId) -> impl Iterator<Item = (usize, f64, f64)> + 'a {
    let on = if let pcb::Kind::Track { layer, width, .. } = b.items[i].kind { Some((layer, width)) } else { None };
    b.items.iter().enumerate().filter_map(move |(j, item)| {
        let (pcb::Kind::Track { layer, a: p, b: q, width: w }, Some((l, width))) = (&item.kind, on) else { return None };
        let way = *q - *p;
        if *layer != l || item.net != Some(net) || way == Point::ZERO {
            return None;
        }
        let shared = |&(a, e): &Line| {
            let along = |q: Point| (q - a).dot(e - a) as f64 / (e - a).length();
            along(*p).max(along(*q)).min((e - a).length()) - along(*p).min(along(*q)).max(0.0)
        };
        let leg = legs.iter().find(|l| (way.cross(l.1 - l.0) as f64).abs() <= 0.02 * way.length() * (l.1 - l.0).length() && shared(l) > 0.5 * (l.1 - l.0).length().min(way.length()))?;
        let dir = leg.1 - leg.0;
        let gap = ((*p - leg.0).cross(dir) as f64 / dir.length()).abs() - (width + w) as f64 / 2.0;
        (gap > 0.0).then(|| (j, gap, shared(&legs[0])))
    })
}

/// The track beside the run of track `i`, and the runs of both, when either has bumps on it. None
/// when track `i` is itself part of a bump.
fn bumpy(b: &pcb::Board, lands: &[Port], i: usize, [net, other]: [pcb::NetId; 2], most: f64) -> Option<(usize, [Run; 2])> {
    let pcb::Kind::Track { layer, .. } = b.items[i].kind else { return None };
    let [here, there] = [net, other].map(|n| Net::of(b, lands, layer, Some(n)));
    let run = here.run(i)?;
    // The picked track first.
    let lines = |r: &Run, i: usize| -> Vec<Line> { r.legs.iter().filter(|l| l.0 == i).chain(r.legs.iter().filter(|l| l.0 != i)).map(|l| l.1).collect() };
    let legs = lines(&run, i);
    let found: Vec<_> = beside(b, i, &legs, other).collect();
    let gap = found.iter().map(|f| f.1).min_by(f64::total_cmp).filter(|g| *g <= most)?;
    let j = found.iter().filter(|f| f.1 <= gap + LEVEL).max_by(|x, y| x.2.total_cmp(&y.2))?.0;
    let with = there.run(j)?;
    if run.bumps.is_empty() && with.bumps.is_empty() || here.tops(&run) || there.tops(&with) {
        return None;
    }
    // On the top of a bump: its foot is nearer to the other half.
    let nearer = beside(b, j, &lines(&with, j), net).any(|f| f.1 < gap - LEVEL);
    (!nearer).then_some((j, [run, with]))
}

/// What dragging the halves `a` and `b` by `off` does; None when one would turn inside out or
/// the two would come closer than they were.
pub(super) fn plan(a: &Slide, b: &Slide, off: Point) -> Option<[Plan; 2]> {
    let dir = a.ends[1] - a.ends[0];
    // Along the first half; the second may have been drawn the other way.
    let ends = if (b.ends[1] - b.ends[0]).dot(dir) > 0 { [0, 1] } else { [1, 0] };
    let unit = |v: Point, by: Point| v.dot(by) as f64 / by.length();
    let pitch = unit(b.ends[0] - a.ends[0], off).abs();
    let mut leads = [[0.0; 2]; 2];
    for k in [0, 1] {
        let at = |s: &Slide, k: usize| if let Side::From(c, _) = s.end(k, off, &mut Plan::default()) { Some(c) } else { None };
        let (Some(p), Some(q)) = (at(a, k), at(b, ends[k])) else { continue };
        let (ahead, apart) = (a.ahead(k), unit(q - p, off));
        // Straight out past both pads first, so that neither runs over the other's.
        let out = [(a, p), (b, q)].iter().flat_map(|(s, c)| s.lands.iter().filter(|l| l.holds(s.layer, None, *c))).map(|l| l.reach as f64 + pitch / 2.0).fold(0.0, f64::max);
        let (start, outer) = if apart > 0.0 { (unit(q - p, ahead), 0) } else { (unit(p - q, ahead), 1) };
        // Along from the one on the outside: the other turns first, and two turns at 45 degrees
        // keep their distance when the outer one is this much later.
        let inner = if out > 0.0 { start.max(0.0) + out } else { start };
        let later = (inner + std::f64::consts::SQRT_2 * pitch - apart.abs()).max(out);
        let turns = if outer == 0 { [later, inner - start] } else { [inner - start, later] };
        (leads[0][k], leads[1][ends[k]]) = (turns[0], turns[1]);
    }
    let plans = [a.plan(off, Some(leads[0]))?, b.plan(off, Some(leads[1]))?];
    let (was, now) = ([a, b].map(|s| lines(s, None)), [(a, &plans[0]), (b, &plans[1])].map(|(s, p)| lines(s, Some(p))));
    // Where they were closer than their run, as between two pads, they may still be.
    (apart(&now) >= pitch.min(apart(&was)) - SLACK).then_some(plans)
}

/// The least distance between the middles of the two halves.
fn apart([a, b]: &[Vec<Line>; 2]) -> f64 {
    a.iter().flat_map(|p| b.iter().map(|q| segment_distance(p.0, p.1, q.0, q.1))).fold(f64::INFINITY, f64::min)
}

/// The dragged track and what meets it, as it was or as planned.
fn lines(s: &Slide, plan: Option<&Plan>) -> Vec<Line> {
    let mut near: Vec<usize> = s.met.iter().flat_map(|m| m.next.iter().map(|n| n.0)).collect();
    let Some(plan) = plan else {
        let own = s.run.map_or_else(|| vec![(s.ends[0], s.ends[1])], |r| r.lines(s.b, None));
        return near.into_iter().filter_map(|j| track(s, j)).chain(own).collect();
    };
    near.extend(plan.moved.iter().map(|m| m.0));
    near.sort_unstable();
    near.dedup();
    let left = near.into_iter().filter(|j| !plan.gone.contains(j)).filter_map(|j| {
        let (mut p, mut q) = track(s, j)?;
        for m in plan.moved.iter().filter(|m| m.0 == j) {
            if p == m.1 { p = m.2 } else { q = m.2 }
        }
        Some((p, q))
    });
    let own = s.run.map_or_else(|| vec![(plan.ends[0], plan.ends[1])], |r| r.lines(s.b, Some(plan)));
    left.chain(plan.add.iter().copied()).chain(own).collect()
}

fn track(s: &Slide, j: usize) -> Option<Line> {
    if let pcb::Kind::Track { a, b, .. } = s.b.items[j].kind { Some((a, b)) } else { None }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::geom::{Point, pt, segment_distance};
    use coppercraft_model::{Id, pcb};
    use serde_json::{Value, json};

    const UM: i64 = 1_000;

    fn board() -> Session {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": ["-20mm", "-20mm"], "b": ["20mm", "20mm"]})).unwrap();
        s
    }

    /// Tracks of `net` through the given micrometres; their ids.
    fn line(s: &mut Session, net: &str, pts: &[(i64, i64)]) -> Vec<u64> {
        let pts: Vec<_> = pts.iter().map(|p| json!([p.0 * UM, p.1 * UM])).collect();
        let r = s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": pts, "width": "0.2mm", "net": net})).unwrap();
        r["ids"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect()
    }

    fn pad(s: &mut Session, net: &str, at: (i64, i64)) {
        s.run("pcb.place.pad", json!({"board": 0, "at": [at.0 * UM, at.1 * UM], "size": ["0.25mm", "0.25mm"], "name": "1", "net": net})).unwrap();
    }

    fn drag(s: &mut Session, id: u64, by: (i64, i64)) -> Value {
        s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": by.0 * UM, "dy": by.1 * UM, "mode": "shove"})).unwrap()
    }

    fn ends(s: &Session, id: u64) -> (Point, Point) {
        s.project.boards[0].items.iter().find_map(|i| if let pcb::Kind::Track { a, b, .. } = i.kind { (i.id == Id(id)).then_some((a, b)) } else { None }).unwrap()
    }

    fn all(s: &Session, net: &str) -> Vec<(Point, Point)> {
        let b = &s.project.boards[0];
        b.items.iter().filter(|i| i.net == b.net(net)).filter_map(|i| if let pcb::Kind::Track { a, b, .. } = i.kind { Some((a, b)) } else { None }).collect()
    }

    fn apart(s: &Session) -> f64 {
        let (p, n) = (all(s, "USB_P"), all(s, "USB_N"));
        p.iter().flat_map(|p| n.iter().map(|n| segment_distance(p.0, p.1, n.0, n.1))).fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn dragging_one_half_of_a_pair_takes_the_other_along_at_the_same_gap() {
        for (by, half) in [(1000, 0), (-1000, 0), (1000, 1), (-1000, 1)] {
            let mut s = board();
            // Along, up at 45 degrees and along, 0.35 mm apart; the second half drawn backwards.
            let p = line(&mut s, "USB_P", &[(-9000, 0), (0, 0), (4000, 4000), (9000, 4000)]);
            let mut n = line(&mut s, "USB_N", &[(9000, 4350), (3855, 4350), (-145, 350), (-9000, 350)]);
            n.reverse();
            let before = s.project.boards.clone();
            let gap = apart(&s);
            let r = drag(&mut s, [&p, &n][half][1], (by, 0));
            assert_eq!((r["moved"].clone(), r["pair"].clone(), r["tracks_added"].clone()), (json!(2), json!("USB"), json!(0)), "{r}");
            assert_eq!(ends(&s, p[1]), (pt(by * UM, 0), pt((4000 + by) * UM, 4000 * UM)));
            assert_eq!(ends(&s, n[1]), (pt((3855 + by) * UM, 4350 * UM), pt((by - 145) * UM, 350 * UM)));
            assert!((apart(&s) - gap).abs() < 5.0);
            s.undo();
            assert_eq!(s.project.boards, before, "one undo step");
        }
    }

    #[test]
    fn a_pair_from_pads_keeps_its_gap_round_the_new_corners() {
        for (x, by) in [(0, 1500), (0, -1500), (300, 1500), (300, -1500), (-300, 1500), (0, 9000)] {
            let mut s = board();
            for (net, at, y) in [("USB_P", 0, 0), ("USB_N", x, 500)] {
                pad(&mut s, net, (at, y));
                pad(&mut s, net, (12000 + at, y));
                line(&mut s, net, &[(at, y), (12000 + at, y)]);
            }
            let id = s.project.boards[0].items.iter().find(|i| matches!(i.kind, pcb::Kind::Track { .. })).unwrap().id.0;
            let r = drag(&mut s, id, (0, by));
            assert_eq!(r["moved"], 2, "{r}");
            assert!(apart(&s) >= 499_980.0, "{x} {by}: {} {:?} {:?}", apart(&s), all(&s, "USB_P"), all(&s, "USB_N"));
            let top = |net: &str| all(&s, net).iter().map(|l| l.0.y).max_by_key(|y| y.abs()).unwrap();
            assert_eq!(top("USB_N") - top("USB_P"), 500 * UM);
            assert!(top("USB_P").abs() >= 1500 * UM);
            let v = s.run("pcb.drc", json!({})).unwrap();
            assert!(v["violations"].as_array().unwrap().iter().all(|v| v["kind"] != "unrouted" && v["kind"] != "clearance"), "{v}");
        }
    }

    #[test]
    fn only_the_coupled_part_of_a_pair_moves_together() {
        let mut s = board();
        // Together, then each to its own pad.
        let p = line(&mut s, "USB_P", &[(-9000, 0), (0, 0), (3000, -3000), (9000, -3000)]);
        let n = line(&mut s, "USB_N", &[(-9000, 350), (0, 350), (3000, 3350), (9000, 3350)]);
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": p[2]}], "dx": 0, "dy": "-0.5mm"})).unwrap();
        assert_eq!(r["moved"], 1, "{r}");
        assert_eq!(ends(&s, n[2]), (pt(3000 * UM, 3350 * UM), pt(9000 * UM, 3350 * UM)));
        // Told to, one half moves alone; so does a track with another net beside it.
        s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": p[0]}], "dx": 0, "dy": "-0.3mm", "pair": false})).unwrap();
        assert_eq!(ends(&s, n[0]), (pt(-9000 * UM, 350 * UM), pt(0, 350 * UM)));
        let mut s = board();
        let a = line(&mut s, "A", &[(-9000, 0), (0, 0)]);
        line(&mut s, "B", &[(-9000, 350), (0, 350)]);
        assert_eq!(drag(&mut s, a[0], (0, -500))["moved"], 1);
    }
}
