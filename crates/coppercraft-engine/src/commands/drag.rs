//! Dragging that keeps connections, as Altium's drag: wire ends follow a part's pins on a sheet;
//! track ends follow pads, vias and tracks on a board; one track dragged on its own slides
//! square to itself and its neighbours stretch along their own lines so corners keep their angle.

use super::{Len, P, Targets, board_mut, reflect, sheet_mut, targets, transform};
use crate::{Command, Error, Result, Sel, Session, params};
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::{Id, pcb, sch};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_DRAG, &PCB_DRAG]
}

#[derive(Deserialize)]
struct DragArgs {
    #[serde(flatten)]
    t: Targets,
    dx: Len,
    dy: Len,
    /// `shove` pushes other nets' tracks and vias out of the way (Push Obstacles).
    #[serde(default)]
    mode: Option<coppercraft_route::Mode>,
}

/// Drop repeated points and the middles of straight runs.
pub fn tidy(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    for &q in points {
        if out.last() == Some(&q) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            if (b - a).cross(q - b) == 0 && (b - a).dot(q - b) > 0 {
                out.pop();
            }
        }
        out.push(q);
    }
    out
}

/// A wire whose end moved by `d` stays square: when its first leg is followed by a square
/// corner that leg slides with the end, otherwise a corner goes on the first leg's line.
/// Returns how far a slid leg moved sideways (zero when nothing slid).
fn stretch(points: &mut Vec<Point>, first: bool, d: Point) -> Point {
    if !first {
        points.reverse();
    }
    let (e, n, e2) = (points[0], points[1], points[0] + d);
    let next = points.get(2).copied();
    let mut slid = Point::ZERO;
    if e.y == n.y && d.y != 0 && next.is_some_and(|q| q.x == n.x) {
        points[1].y += d.y;
        points[0] = e2;
        slid = pt(0, d.y);
    } else if e.x == n.x && d.x != 0 && next.is_some_and(|q| q.y == n.y) {
        points[1].x += d.x;
        points[0] = e2;
        slid = pt(d.x, 0);
    } else {
        let corner = if e.y == n.y { pt(e2.x, e.y) } else if e.x == n.x { pt(e.x, e2.y) } else { e2 };
        points[0] = corner;
        points.insert(0, e2);
    }
    *points = tidy(points);
    if !first {
        points.reverse();
    }
    slid
}

/// A wire that was stretched: how it ran before and after, and the leg that slid sideways.
struct Stretched {
    before: Vec<Point>,
    after: Vec<Point>,
    leg: (Point, Point),
    slid: Point,
}

fn on_segment(q: Point, (a, b): (Point, Point)) -> bool {
    coppercraft_model::geom::distance_to_segment(q, a, b) < 1.0
}

/// The point of the path `points` closest to `q`.
fn nearest_on(points: &[Point], q: Point) -> Point {
    let on = points.windows(2).map(|w| {
        let (a, ab) = (w[0], w[1] - w[0]);
        let len = ab.dot(ab) as f64;
        let t = if len == 0.0 { 0.0 } else { ((q - a).dot(ab) as f64 / len).clamp(0.0, 1.0) };
        a + pt((ab.x as f64 * t).round() as i64, (ab.y as f64 * t).round() as i64)
    });
    on.min_by(|a, b| q.distance(*a).total_cmp(&q.distance(*b))).unwrap_or(q)
}

#[derive(Deserialize)]
struct SchDragArgs {
    #[serde(flatten)]
    t: Targets,
    #[serde(default)]
    dx: Option<Len>,
    #[serde(default)]
    dy: Option<Len>,
    /// Turn counter-clockwise (degrees) about `about` instead of moving.
    angle: Option<f64>,
    /// Flip about `about`: "x" swaps left and right, "y" top and bottom.
    mirror: Option<String>,
    about: Option<P>,
}

/// A component whose Properties Locked box is ticked stays where it is until it is unticked.
pub(super) fn refuse_locked(s: &Session, items: &[Sel]) -> Result<()> {
    for sel in items {
        let Sel::Sheet { sheet, id } = *sel else { continue };
        let Some(item) = s.project.sheets.get(sheet).and_then(|sh| sh.items.iter().find(|i| i.id == Id(id))) else { continue };
        if let sch::Kind::Component(c) = &item.kind
            && c.attrs.locked
        {
            return Err(Error::Refused(format!("{} is locked (untick Locked in its Properties to move it)", c.designator)));
        }
    }
    Ok(())
}

cmd!(SCH_DRAG, "sch.drag", "Drag", "Move `items` (or the selection) by dx, dy, dragging the ends of wires attached to moved pins and ports, and of wires teed onto a moved wire, so the wires stay square. Net labels, No ERC markers, parameter set directives and junctions on a moved pin, or on a wire that moves or stretches, stay on it, except that a net label or junction also on a wire that stays is left there. With `angle` (degrees counter-clockwise) or `mirror` (\"x\" swaps left and right, \"y\" top and bottom) about `about` it turns or flips them instead, the wires still following, as Space, X and Y do in the middle of an Altium drag.", edits: true,
    example: json!({"dx": "100mil", "dy": 0}),
    run: |s, v| {
        let a: SchDragArgs = params("sch.drag", v)?;
        let c = a.about.map(P::pt).unwrap_or_default();
        let (horiz, angle) = match a.mirror.as_deref() {
            None => (None, a.angle.unwrap_or(0.0)),
            Some("x") => (Some(true), 0.0),
            Some("y") => (Some(false), 0.0),
            Some(other) => return Err(Error::Refused(format!("mirror `{other}` is not x or y (x swaps left and right)"))),
        };
        if (a.angle.is_some() || horiz.is_some()) && a.about.is_none() {
            return Err(Error::Refused("a turn or flip needs `about`, the point it turns about (the grabbed pin end)".into()));
        }
        let d = pt(a.dx.map_or(0, |l| l.0), a.dy.map_or(0, |l| l.0));
        let f = move |p: Point| match horiz {
            Some(true) => pt(2 * c.x - p.x, p.y) + d,
            Some(false) => pt(p.x, 2 * c.y - p.y) + d,
            None if angle != 0.0 => (p - c).rotated(angle) + c + d,
            None => p + d,
        };
        let items = targets(s, a.t)?;
        refuse_locked(s, &items)?;
        // Every connection point of what moves, before it moves.
        let mut ends: Vec<(usize, Point)> = vec![];
        let mut segs: Vec<(usize, Point, Point)> = vec![];
        for sel in &items {
            let Sel::Sheet { sheet, id } = *sel else { continue };
            let Some(item) = s.project.sheets.get(sheet).and_then(|sh| sh.items.iter().find(|i| i.id == Id(id))) else { continue };
            match &item.kind {
                sch::Kind::Component(c) => ends.extend(c.symbol.pins.iter().filter(|p| p.part == 0 || p.part == c.part).map(|p| (sheet, c.placement.apply(p.hot())))),
                sch::Kind::PowerPort(p) => ends.push((sheet, p.at)),
                sch::Kind::NetLabel(l) => ends.push((sheet, l.at)),
                sch::Kind::Port(p) => ends.push((sheet, p.at)),
                sch::Kind::Junction { at } => ends.push((sheet, *at)),
                sch::Kind::Wire { points, .. } => {
                    if let Some((&first, &last)) = points.first().zip(points.last()) {
                        ends.extend([(sheet, first), (sheet, last)]);
                    }
                    segs.extend(points.windows(2).map(|w| (sheet, w[0], w[1])));
                }
                _ => {}
            }
        }
        for sel in &items {
            if let Some(swap_x) = horiz {
                reflect(s, *sel, &f, swap_x)?;
            } else {
                transform(s, *sel, &f, angle)?;
            }
        }
        let (mut stretched, mut followed) = (0, 0);
        let sheets: std::collections::BTreeSet<usize> = ends.iter().map(|e| e.0).collect();
        for si in sheets {
            let here: Vec<Point> = ends.iter().filter(|e| e.0 == si).map(|e| e.1).collect();
            // A wire teed onto the side of a moved wire follows it too (its end was on the old side).
            let mut sides: Vec<(Point, Point)> = segs.iter().filter(|e| e.0 == si).map(|e| (e.1, e.2)).collect();
            let held = |q: Point, sides: &[(Point, Point)]| here.contains(&q) || sides.iter().any(|(a, b)| coppercraft_model::geom::distance_to_segment(q, *a, *b) < 1.0);
            let wires: Vec<_> = s.project.sheets[si].items.iter().filter_map(|item| match &item.kind {
                sch::Kind::Wire { points, .. } if points.len() >= 2 && !items.contains(&Sel::Sheet { sheet: si, id: item.id.0 }) => Some((item.id, points)),
                _ => None,
            }).collect();
            let mut moving_wires = std::collections::HashSet::new();
            // A wire with both ends held moves as a whole. Add its original sides before
            // editing any wires so a branch attached to that wire follows it too.
            loop {
                let before = moving_wires.len();
                for &(id, points) in &wires {
                    if !moving_wires.contains(&id) && held(points[0], &sides) && held(points[points.len() - 1], &sides) {
                        moving_wires.insert(id);
                        sides.extend(points.windows(2).map(|w| (w[0], w[1])));
                    }
                }
                if moving_wires.len() == before {
                    break;
                }
            }
            let mut changed: Vec<Stretched> = vec![];
            // The legs of wires that neither move nor stretch.
            let mut staying: Vec<(Point, Point)> = vec![];
            for item in &mut sheet_mut(s, si)?.items {
                let id = item.id;
                if items.contains(&Sel::Sheet { sheet: si, id: id.0 }) {
                    continue;
                }
                // Decide on the shared copy first so only the wires that change are copied.
                let sch::Kind::Wire { points, .. } = &item.kind else { continue };
                let n = points.len();
                if n < 2 {
                    continue;
                }
                let (first, last) = (held(points[0], &sides), held(points[n - 1], &sides));
                let moving = moving_wires.contains(&id);
                if !moving && !first && !last {
                    staying.extend(points.windows(2).map(|w| (w[0], w[1])));
                    continue;
                }
                let sch::Kind::Wire { points, .. } = &mut item.kind else { continue };
                if moving {
                    points.iter_mut().for_each(|p| *p = f(*p));
                } else {
                    let end = if first { points[0] } else { points[n - 1] };
                    let leg = if first { (points[0], points[1]) } else { (points[n - 2], points[n - 1]) };
                    let before = points.clone();
                    let slid = stretch(points, first, f(end) - end);
                    if points.len() < 2 {
                        return Err(Error::Refused(format!("drag would leave wire {} with no length", id.0)));
                    }
                    changed.push(Stretched { before, after: points.clone(), leg, slid });
                }
                stretched += 1;
            }
            // What is pinned to a moved pin or wire goes with it (turning with it); what sits
            // on a stretched wire stays on the wire.
            let marks: Vec<(Id, Point)> = s.project.sheets[si].items.iter().filter_map(|item| {
                // A net label or junction also on a wire that stays belongs to that wire.
                let stays = |at: Point| staying.iter().any(|&g| on_segment(at, g));
                let at = match &item.kind {
                    sch::Kind::NetLabel(l) if !stays(l.at) => l.at,
                    sch::Kind::Junction { at } if !stays(*at) => *at,
                    sch::Kind::NoErc { at, .. } => *at,
                    sch::Kind::ParameterSet(p) => p.at,
                    _ => return None,
                };
                (!items.contains(&Sel::Sheet { sheet: si, id: item.id.0 })).then_some((item.id, at))
            }).collect();
            for (id, at) in marks {
                let sel = Sel::Sheet { sheet: si, id: id.0 };
                if held(at, &sides) {
                    transform(s, sel, &f, angle)?;
                    followed += 1;
                } else if let Some(w) = changed.iter().find(|w| w.before.windows(2).any(|g| on_segment(at, (g[0], g[1])))) {
                    let shift = if on_segment(at, w.leg) { w.slid } else { Point::ZERO };
                    let to = nearest_on(&w.after, at + shift);
                    if to != at {
                        transform(s, sel, &|_| to, 0.0)?;
                        followed += 1;
                    }
                }
            }
        }
        // Part text follows the part and steps clear of anything it now sits on.
        for sel in &items {
            let Sel::Sheet { sheet, id } = *sel else { continue };
            if let Some(sh) = s.project.sheets.get_mut(sheet) {
                super::labels::tidy_sheet(sh, Some(&[Id(id)]), false, &mut vec![], &mut vec![]);
            }
        }
        Ok(json!({"moved": items.len(), "wires_stretched": stretched, "followed": followed}))
    });

/// Where the lines a+t*r and c+u*q cross, or None when parallel.
fn cross_point(a: Point, r: Point, c: Point, q: Point) -> Option<Point> {
    let den = r.cross(q) as f64;
    if den == 0.0 {
        return None;
    }
    let t = (c - a).cross(q) as f64 / den;
    Some(pt(a.x + (r.x as f64 * t).round() as i64, a.y + (r.y as f64 * t).round() as i64))
}

/// Pad centres on the board, footprints included.
fn pad_centres(b: &pcb::Board) -> Vec<Point> {
    let mut out: Vec<Point> = b.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p.at) } else { None }).collect();
    for c in &b.components {
        out.extend(c.footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(c.placement.apply(p.at)) } else { None }));
    }
    out
}

/// One track dragged by `d`: it slides square to itself; at each end a single non-parallel
/// neighbour on its layer is stretched along its own line to meet it, otherwise a new segment
/// joins the old end to the new one so nothing comes unplugged.
fn drag_track(s: &mut Session, board: usize, id: u64, d: Point) -> Result<serde_json::Value> {
    let b = board_mut(s, board)?;
    let i = b.items.iter().position(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no board item {id}")))?;
    let pcb::Kind::Track { layer, a, b: e, width } = b.items[i].kind else { unreachable!() };
    let net = b.items[i].net;
    let dir = e - a;
    let n = pt(-dir.y, dir.x);
    let nn = n.dot(n) as f64;
    if nn == 0.0 {
        return Ok(json!({"moved": 0}));
    }
    let k = d.dot(n) as f64 / nn;
    let off = pt((n.x as f64 * k).round() as i64, (n.y as f64 * k).round() as i64);
    if off == Point::ZERO {
        return Ok(json!({"moved": 0}));
    }
    let (start, pads) = (a + off, pad_centres(b));
    let vias: Vec<Point> = b.items.iter().filter_map(|i| if let pcb::Kind::Via(v) = &i.kind { Some(v.at) } else { None }).collect();
    let mut new_ends = [a, e];
    let mut joins = vec![];
    for (slot, end) in [a, e].into_iter().enumerate() {
        let neighbours: Vec<usize> = (0..b.items.len()).filter(|&j| j != i && matches!(b.items[j].kind, pcb::Kind::Track { layer: l, a: p, b: q, .. } if l == layer && (p == end || q == end))).collect();
        let slide = match neighbours.as_slice() {
            [j] if !pads.contains(&end) && !vias.contains(&end) => {
                let pcb::Kind::Track { a: p, b: q, .. } = b.items[*j].kind else { unreachable!() };
                cross_point(p, q - p, start, dir).map(|x| (*j, x))
            }
            _ => None,
        };
        match slide {
            Some((j, x)) => {
                if let pcb::Kind::Track { a: p, b: q, .. } = &mut b.items[j].kind {
                    if *p == end { *p = x } else { *q = x }
                }
                new_ends[slot] = x;
            }
            None => {
                new_ends[slot] = end + off;
                if !neighbours.is_empty() || pads.contains(&end) || vias.contains(&end) {
                    joins.push((end, end + off));
                }
            }
        }
    }
    if let pcb::Kind::Track { a: p, b: q, .. } = &mut b.items[i].kind {
        (*p, *q) = (new_ends[0], new_ends[1]);
    }
    let added = joins.len();
    for (p, q) in joins {
        let id = s.project.new_id();
        board_mut(s, board)?.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Track { layer, a: p, b: q, width } }.into());
    }
    Ok(json!({"moved": 1, "tracks_added": added}))
}

cmd!(PCB_DRAG, "pcb.drag", "Drag", "Move `items` (or the selection) by dx, dy keeping connections: track ends on moved pads, vias and tracks follow. One track alone slides square to itself, keeping its corners' angles. With `mode` \"shove\" (Push Obstacles) other nets' tracks and vias in the way are pushed aside ahead of the drag, keeping the clearance rules; the drag is refused, naming it, when a pad, a part or the board edge is in the way.", edits: true,
    example: json!({"dx": "0.5mm", "dy": 0}),
    run: |s, v| {
        let a: DragArgs = params("pcb.drag", v)?;
        let d = pt(a.dx.0, a.dy.0);
        let items = targets(s, a.t)?;
        let boards: std::collections::BTreeSet<usize> = items.iter().filter_map(|i| if let Sel::Board { board, .. } = i { Some(*board) } else { None }).collect();
        let before: Vec<_> = if a.mode == Some(coppercraft_route::Mode::Shove) { boards.iter().map(|&b| (b, super::drag_push::snapshot(s, b))).collect() } else { vec![] };
        let mut out = drag_board(s, &items, d)?;
        let mut pushed = 0;
        for (b, snap) in &before {
            pushed += super::drag_push::push_changed(s, *b, snap, d)?;
        }
        if !before.is_empty() {
            out["pushed"] = json!(pushed);
        }
        Ok(out)
    });

/// Drag board `items` by `d`, keeping connections.
fn drag_board(s: &mut Session, items: &[Sel], d: Point) -> Result<serde_json::Value> {
    if let [Sel::Board { board, id }] = items
        && s.project.boards.get(*board).is_some_and(|b| b.items.iter().any(|i| i.id == Id(*id) && matches!(i.kind, pcb::Kind::Track { .. })))
    {
        return drag_track(s, *board, *id, d);
    }
    // Every point a track may be plugged into, before it moves.
    let mut anchors: Vec<(usize, Point)> = vec![];
    for sel in items {
        let Sel::Board { board, id } = *sel else { continue };
        let Some(b) = s.project.boards.get(board) else { continue };
        if let Some(c) = b.components.iter().find(|c| c.id == Id(id)) {
            anchors.extend(c.footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some((board, c.placement.apply(p.at))) } else { None }));
        } else if let Some(i) = b.items.iter().find(|i| i.id == Id(id)) {
            match &i.kind {
                pcb::Kind::Via(v) => anchors.push((board, v.at)),
                pcb::Kind::Pad(p) => anchors.push((board, p.at)),
                pcb::Kind::Track { a, b, .. } => anchors.extend([(board, *a), (board, *b)]),
                _ => {}
            }
        }
    }
    for sel in items {
        transform(s, *sel, &|p| p + d, 0.0)?;
    }
    let mut followed = 0;
    let boards: std::collections::BTreeSet<usize> = anchors.iter().map(|e| e.0).collect();
    for bi in boards {
        let here: Vec<Point> = anchors.iter().filter(|e| e.0 == bi).map(|e| e.1).collect();
        for item in &mut board_mut(s, bi)?.items {
            if items.contains(&Sel::Board { board: bi, id: item.id.0 }) {
                continue;
            }
            if let pcb::Kind::Track { a, b, .. } = &mut item.kind {
                let mut hit = false;
                for end in [a, b] {
                    if here.contains(end) {
                        *end = *end + d;
                        hit = true;
                    }
                }
                if hit {
                    followed += 1;
                }
            }
        }
    }
    Ok(json!({"moved": items.len(), "tracks_followed": followed}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn track(s: &Session, id: u64) -> (Point, Point) {
        match s.project.boards[0].items.iter().find(|i| i.id == Id(id)).map(|i| &i.kind) {
            Some(pcb::Kind::Track { a, b, .. }) => (*a, *b),
            _ => panic!("no track {id}"),
        }
    }
    fn ids(v: &Value) -> Vec<u64> {
        v["ids"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect()
    }

    #[test]
    fn a_dragged_track_keeps_its_corners() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        // A step: right, 45 up, right. Drag the diagonal one sideways.
        let out = s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], [1000, 0], [2000, 1000], [3000, 1000]], "width": 100})).unwrap();
        let t = ids(&out);
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t[1]}], "dx": 200, "dy": 0})).unwrap();
        assert_eq!(r["tracks_added"], 0);
        let (a, b) = track(&s, t[1]);
        // Neighbours stretched along their own (horizontal) lines; the diagonal stays at 45.
        assert_eq!(track(&s, t[0]), (pt(0, 0), a));
        assert_eq!(track(&s, t[2]).0, b);
        assert_eq!((a.y, b.y), (0, 1000));
        assert_eq!((b - a).x.abs(), (b - a).y.abs());
        assert_eq!(a.x, 1200);
        // One undo step puts it all back.
        s.undo();
        assert_eq!(track(&s, t[1]), (pt(1000, 0), pt(2000, 1000)));
    }

    #[test]
    fn a_track_from_a_via_gets_a_joining_segment() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.place.via", json!({"board": 0, "at": [0, 0], "diameter": 600, "hole": 300})).unwrap();
        let t = ids(&s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], [5000, 0]], "width": 100})).unwrap());
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t[0]}], "dx": 30, "dy": 500})).unwrap();
        assert_eq!(r["tracks_added"], 1);
        // Moved square to itself only: the along-track part of the drag is dropped.
        assert_eq!(track(&s, t[0]), (pt(0, 500), pt(5000, 500)));
        let joins: Vec<_> = s.project.boards[0].items.iter().filter_map(|i| if let pcb::Kind::Track { a, b, .. } = i.kind { Some((a, b)) } else { None }).collect();
        assert!(joins.contains(&(pt(0, 0), pt(0, 500))));
    }

    #[test]
    fn tracks_follow_a_moved_via() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [1000, 0], "diameter": 600, "hole": 300})).unwrap()["id"].as_u64().unwrap();
        let t = ids(&s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], [1000, 0]], "width": 100})).unwrap());
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": via}], "dx": 0, "dy": 400})).unwrap();
        assert_eq!(r["tracks_followed"], 1);
        assert_eq!(track(&s, t[0]), (pt(0, 0), pt(1000, 400)));
    }

    #[test]
    fn tracks_follow_a_moved_footprint() {
        let mut s = Session::default();
        let script: Value = serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap();
        s.run_script(&script).unwrap();
        let b = &s.project.boards[0];
        let r1 = b.components.iter().find(|c| c.designator == "R1").unwrap();
        let pads: Vec<Point> = r1.footprint.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(r1.placement.apply(p.at)) } else { None }).collect();
        let on_pads = |s: &Session| s.project.boards[0].items.iter().filter(|i| matches!(i.kind, pcb::Kind::Track { a, b, .. } if pads.iter().any(|p| [a, b].contains(&(*p + pt(0, 1_000_000)))))).count();
        let id = r1.id.0;
        s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": 0, "dy": "1mm"})).unwrap();
        assert!(on_pads(&s) >= 2, "both R1 tracks follow the pads");
    }

    #[test]
    fn a_locked_part_refuses_to_move_and_the_type_is_set() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let part = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
        let id = part["id"].clone();
        s.run("sch.set_property", json!({"sheet": 0, "id": id, "props": {"locked": true, "type": "Net Tie"}})).unwrap();
        let item = |s: &Session| match &s.project.sheets[0].items[0].kind {
            sch::Kind::Component(c) => c.attrs,
            _ => unreachable!(),
        };
        assert!(item(&s).locked && item(&s).kind == sch::PartType::NetTie);
        let moved = s.run("sch.drag", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": "100mil", "dy": 0}));
        assert!(moved.unwrap_err().to_string().contains("locked"));
        s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "locked", "value": false})).unwrap();
        s.run("sch.drag", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": "100mil", "dy": 0})).unwrap();
    }

    #[test]
    fn wires_follow_a_dragged_part() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let part = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
        let (id, pin) = (part["id"].as_u64().unwrap(), &part["pins"][0]["at"]);
        let p = pt(pin["x"].as_i64().unwrap(), pin["y"].as_i64().unwrap());
        // A wire leaving pin 1 to the left, then down.
        let far = p - pt(5_080_000, 5_080_000);
        s.run("sch.place.wire", json!({"sheet": 0, "points": [[p.x, p.y], [far.x, p.y], [far.x, far.y]]})).unwrap();
        s.run("sch.drag", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": 0, "dy": "200mil"})).unwrap();
        let sch::Kind::Wire { points, .. } = &s.project.sheets[0].items[1].kind else { panic!() };
        let p2 = p + pt(0, 5_080_000);
        // The end follows the pin and the wire stays square: the far leg is kept, the corner moves up.
        assert_eq!(points.as_slice(), [p2, pt(far.x, p2.y), far]);
    }

    #[test]
    fn turning_both_attached_ends_keeps_the_wire_intact() {
        use coppercraft_model::geom::mil;

        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let (a, b) = (pt(mil(1000.0), mil(1000.0)), pt(mil(2000.0), mil(1000.0)));
        let anchor = |p: Point| [p.x, p.y];
        let first = s.run("sch.place.port", json!({"sheet": 0, "at": anchor(a), "name": "A"})).unwrap();
        let last = s.run("sch.place.port", json!({"sheet": 0, "at": anchor(b), "name": "B"})).unwrap();
        let wire = s.run("sch.place.wire", json!({"sheet": 0, "points": [anchor(a), anchor(b)]})).unwrap();
        let items = [first["id"].clone(), last["id"].clone()].map(|id| json!({"in": "sheet", "sheet": 0, "id": id}));
        s.run("sch.drag", json!({"items": items, "angle": 180, "about": ["1500mil", "1000mil"]})).unwrap();
        let item = s.project.sheets[0].items.iter().find(|i| Some(i.id.0) == wire["id"].as_u64()).unwrap();
        let sch::Kind::Wire { points, .. } = &item.kind else { panic!("expected the wire") };
        assert_eq!(points.as_slice(), [b, a]);
    }

    #[test]
    fn turning_an_implicitly_moved_wire_keeps_its_tee_connected() {
        use coppercraft_model::geom::mil;

        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let a = [mil(1000.0), mil(1000.0)];
        let b = [mil(2000.0), mil(1000.0)];
        let first = s.run("sch.place.port", json!({"sheet": 0, "at": a, "name": "A"})).unwrap();
        let last = s.run("sch.place.port", json!({"sheet": 0, "at": b, "name": "B"})).unwrap();
        s.run("sch.place.wire", json!({"sheet": 0, "points": [a, b]})).unwrap();
        let tee = s.run("sch.place.wire", json!({"sheet": 0, "points": [["1250mil", "1000mil"], ["1250mil", "1800mil"]]})).unwrap();
        let items = [first["id"].clone(), last["id"].clone()].map(|id| json!({"in": "sheet", "sheet": 0, "id": id}));
        s.run("sch.drag", json!({"items": items, "angle": 90, "about": ["1500mil", "1000mil"]})).unwrap();
        let item = s.project.sheets[0].items.iter().find(|i| Some(i.id.0) == tee["id"].as_u64()).unwrap();
        let sch::Kind::Wire { points, .. } = &item.kind else { panic!("expected the tee") };
        assert_eq!(points[0], pt(mil(1500.0), mil(750.0)));
        assert_eq!(*points.last().unwrap(), pt(mil(1250.0), mil(1800.0)));
        assert!(square(&s));
    }

    /// Every wire leg is horizontal or vertical.
    fn square(s: &Session) -> bool {
        s.project.sheets[0].items.iter().all(|i| match &i.kind {
            sch::Kind::Wire { points, .. } => points.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y),
            _ => true,
        })
    }

    #[test]
    fn diagonal_drag_keeps_wires_square_and_a_plain_move_breaks_them() {
        for (cmd, follows) in [("sch.drag", true), ("edit.move", false)] {
            let mut s = Session::default();
            s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
            let a = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "1000mil"], "designator": "R2"})).unwrap();
            s.run("sch.connect", json!({"from": "R1.2", "to": "R2.1"})).unwrap();
            s.run("sch.connect", json!({"from": "R1.1", "to": [pt(0, 0).x + 5_080_000, 40_000_000]})).unwrap();
            let before = s.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Wire { points, .. } = &i.kind { Some(points.clone()) } else { None }).collect::<Vec<_>>();
            s.run(cmd, json!({"items": [{"in": "sheet", "sheet": 0, "id": a["id"]}], "dx": "150mil", "dy": "250mil"})).unwrap();
            let after = s.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Wire { points, .. } = &i.kind { Some(points.clone()) } else { None }).collect::<Vec<_>>();
            if follows {
                assert!(square(&s), "{cmd}: wires stay square: {after:?}");
                assert_ne!(before, after, "{cmd}: wires follow the part");
                let nl = s.run("design.netlist", json!({})).unwrap();
                assert!(nl["nets"].as_array().unwrap().iter().any(|n| n["pins"].as_array().unwrap().len() == 2), "R1.2 and R2.1 stay joined");
            } else {
                assert_eq!(before, after, "{cmd}: wires stay where they were (the connection breaks)");
                let nl = s.run("design.netlist", json!({})).unwrap();
                assert!(nl["nets"].as_array().unwrap().iter().all(|n| n["pins"].as_array().unwrap().len() < 2), "the move breaks the connection");
            }
        }
    }

    #[test]
    fn tidy_drops_repeats_and_straight_middles() {
        assert_eq!(tidy(&[pt(0, 0), pt(0, 0), pt(5, 0), pt(10, 0), pt(10, 5)]), vec![pt(0, 0), pt(10, 0), pt(10, 5)]);
    }

    #[test]
    fn junction_dots_follow_the_wires() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.run("sch.place.wire", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["2000mil", "1000mil"]]})).unwrap();
        assert!(sch::junction_points(&s.project.sheets[0]).is_empty(), "a lone wire has no dot");
        let b = s.run("sch.place.wire", json!({"sheet": 0, "points": [["1500mil", "1000mil"], ["1500mil", "1500mil"]]})).unwrap();
        assert_eq!(sch::junction_points(&s.project.sheets[0]).len(), 1, "a branch off a wire's side gets a dot");
        let c = s.run("sch.place.wire", json!({"sheet": 0, "points": [["1500mil", "1000mil"], ["1500mil", "500mil"]]})).unwrap();
        assert_eq!(sch::junction_points(&s.project.sheets[0]).len(), 1, "still one dot with branches both sides");
        s.run("edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": b["id"]}]})).unwrap();
        assert_eq!(sch::junction_points(&s.project.sheets[0]).len(), 1, "the remaining branch is still a tee");
        s.run("edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": c["id"]}]})).unwrap();
        assert!(sch::junction_points(&s.project.sheets[0]).is_empty(), "no branches, no dot");
    }
}

#[cfg(test)]
mod follow_tests {
    use crate::Session;
    use coppercraft_model::geom::{Point, pt};
    use coppercraft_model::sch;
    use serde_json::{Value, json};

    const G: i64 = 2_540_000;

    fn place(s: &mut Session, id: &str, mut params: Value) -> u64 {
        params["sheet"] = json!(0);
        s.run(id, params).unwrap()["id"].as_u64().unwrap()
    }

    fn at(s: &Session, id: u64) -> Point {
        let item = s.project.sheets[0].items.iter().find(|i| i.id.0 == id).unwrap();
        match &item.kind {
            sch::Kind::NetLabel(l) => l.at,
            sch::Kind::NoErc { at, .. } | sch::Kind::Junction { at } => *at,
            sch::Kind::ParameterSet(p) => p.at,
            _ => unreachable!(),
        }
    }

    fn drag(s: &mut Session, id: u64, mut params: Value) -> Value {
        params["items"] = json!([{"in": "sheet", "sheet": 0, "id": id}]);
        s.run("sch.drag", params).unwrap()
    }

    /// One of each marker at `p`.
    fn marks(s: &mut Session, p: Point) -> [u64; 4] {
        let at = [p.x, p.y];
        [
            place(s, "sch.place.net_label", json!({"text": "A", "at": at})),
            place(s, "sch.place.no_erc", json!({"at": at})),
            place(s, "sch.place.manual_junction", json!({"at": at})),
            place(s, "sch.place.directives.parameter_set", json!({"at": at, "params": {"ClassName": "Power"}})),
        ]
    }

    /// A resistor with one pin end, and where that end is.
    fn resistor(s: &mut Session) -> (u64, Point) {
        let id = place(s, "sch.place.part", json!({"part": "RES-0603", "at": [10 * G, 10 * G]}));
        let item = s.project.sheets[0].items.iter().find(|i| i.id.0 == id).unwrap();
        let sch::Kind::Component(c) = &item.kind else { unreachable!() };
        (id, c.placement.apply(c.symbol.pins[0].hot()))
    }

    fn session() -> Session {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s
    }

    #[test]
    fn markers_on_a_moved_pin_follow_moves_turns_and_flips() {
        for (params, f) in [
            (json!({"dx": G, "dy": 2 * G}), (|p: Point, _: Point| p + pt(G, 2 * G)) as fn(Point, Point) -> Point),
            (json!({"angle": 90}), |p, c| (p - c).rotated(90.0) + c),
            (json!({"mirror": "x"}), |p, c| pt(2 * c.x - p.x, p.y)),
            (json!({"mirror": "y"}), |p, c| pt(p.x, 2 * c.y - p.y)),
        ] {
            let mut s = session();
            let (r, pin) = resistor(&mut s);
            let ids = marks(&mut s, pin);
            let about = pt(8 * G, 8 * G);
            let mut params = params;
            if params.get("dx").is_none() {
                params["about"] = json!([about.x, about.y]);
            }
            let out = drag(&mut s, r, params.clone());
            assert_eq!(out["followed"], 4, "{params}");
            for id in ids {
                assert_eq!(at(&s, id), f(pin, about), "{params}");
            }
        }
    }

    #[test]
    fn markers_stay_on_a_wire_that_moves_or_stretches() {
        let mut s = session();
        let (r, pin) = resistor(&mut s);
        // Out from the pin, up, then on: the first leg slides when the pin moves up.
        let way = [pin, pin - pt(4 * G, 0), pin + pt(-4 * G, 6 * G), pin + pt(-8 * G, 6 * G)];
        place(&mut s, "sch.place.wire", json!({"points": way.map(|p| [p.x, p.y])}));
        let on_leg = marks(&mut s, pin - pt(2 * G, 0));
        let on_riser = marks(&mut s, pin + pt(-4 * G, G));
        let on_far = marks(&mut s, pin + pt(-6 * G, 6 * G));
        drag(&mut s, r, json!({"dx": 0, "dy": 2 * G}));
        for i in 0..4 {
            assert_eq!(at(&s, on_leg[i]), pin + pt(-2 * G, 2 * G), "slid leg");
            // The riser now starts above it.
            assert_eq!(at(&s, on_riser[i]), pin + pt(-4 * G, 2 * G), "shortened riser");
            assert_eq!(at(&s, on_far[i]), pin + pt(-6 * G, 6 * G), "untouched leg");
        }

        // A wire dragged on its own takes its markers with it.
        let mut s = session();
        let a = pt(20 * G, 20 * G);
        let w = place(&mut s, "sch.place.wire", json!({"points": [[a.x, a.y], [a.x + 4 * G, a.y]]}));
        let ids = marks(&mut s, a + pt(G, 0));
        drag(&mut s, w, json!({"dx": 0, "dy": G}));
        for id in ids {
            assert_eq!(at(&s, id), a + pt(G, G));
        }

        // A straight wire that gains a corner keeps them, or takes them to its new end.
        let mut s = session();
        let (r, pin) = resistor(&mut s);
        let far = pin - pt(8 * G, 0);
        place(&mut s, "sch.place.wire", json!({"points": [[pin.x, pin.y], [far.x, far.y]]}));
        let near = marks(&mut s, pin - pt(G, 0));
        let further = marks(&mut s, pin - pt(5 * G, 0));
        drag(&mut s, r, json!({"dx": -2 * G, "dy": 2 * G}));
        for i in 0..4 {
            assert_eq!(at(&s, near[i]), pin - pt(2 * G, 0));
            assert_eq!(at(&s, further[i]), pin - pt(5 * G, 0));
        }
    }

    #[test]
    fn a_net_label_on_a_wire_that_stays_is_left_on_it() {
        let mut s = session();
        let (r, pin) = resistor(&mut s);
        // Passes through the pin end mid-segment.
        place(&mut s, "sch.place.wire", json!({"points": [[pin.x, pin.y - 4 * G], [pin.x, pin.y + 4 * G]]}));
        let label = place(&mut s, "sch.place.net_label", json!({"text": "A", "at": [pin.x, pin.y]}));
        let no_erc = place(&mut s, "sch.place.no_erc", json!({"at": [pin.x, pin.y]}));
        let out = drag(&mut s, r, json!({"dx": 2 * G, "dy": G}));
        assert_eq!(out["wires_stretched"], 0);
        assert_eq!(at(&s, label), pin);
        assert_eq!(at(&s, no_erc), pin + pt(2 * G, G), "the pin's own mark still follows");
    }

    #[test]
    fn the_junction_of_two_wires_that_stay_is_left_on_them() {
        let mut s = session();
        let (r, pin) = resistor(&mut s);
        place(&mut s, "sch.place.wire", json!({"points": [[pin.x, pin.y - 4 * G], [pin.x, pin.y + 4 * G]]}));
        place(&mut s, "sch.place.wire", json!({"points": [[pin.x - 4 * G, pin.y], [pin.x + 2 * G, pin.y]]}));
        let junction = place(&mut s, "sch.place.manual_junction", json!({"at": [pin.x, pin.y]}));
        let out = drag(&mut s, r, json!({"dx": 2 * G, "dy": G}));
        assert_eq!(out["wires_stretched"], 0);
        assert_eq!(at(&s, junction), pin);
    }
}
