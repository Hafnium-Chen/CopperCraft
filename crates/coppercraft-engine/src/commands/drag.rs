//! Dragging that keeps connections, as Altium's drag: wire ends follow a part's pins on a sheet;
//! track ends follow pads, vias and tracks on a board; one track dragged on its own slides
//! square to itself and its neighbours stretch along their own lines so corners keep their angle.

use super::{Len, P, Targets, board_mut, push_sch, reflect, sheet_mut, targets, transform};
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

pub(super) fn on_segment(q: Point, (a, b): (Point, Point)) -> bool {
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
    match items.iter().find_map(|sel| locked_part(s, *sel)) {
        Some(name) => Err(locked_error(&name)),
        None => Ok(()),
    }
}

pub(super) fn locked_error(designator: &str) -> Error {
    Error::Refused(format!("{designator} is locked (untick Locked in its Properties, or sch.set_property locked false, to move, rotate or mirror it)"))
}

/// The designator of the schematic part `sel` when its Locked box is ticked.
pub(super) fn locked_part(s: &Session, sel: Sel) -> Option<String> {
    let Sel::Sheet { sheet, id } = sel else { return None };
    match &s.project.sheets.get(sheet)?.items.iter().find(|i| i.id == Id(id))?.kind {
        sch::Kind::Component(c) if c.attrs.locked => Some(c.designator.clone()),
        _ => None,
    }
}

cmd!(SCH_DRAG, "sch.drag", "Drag", "Move `items` (or the selection) by dx, dy, dragging the ends of wires attached to moved pins and ports, and of wires teed onto a moved wire, so the wires stay square. Where a part, wire, net label, power port, port, No ERC or directive sat straight on a pin, power port or port with no wire to stretch, a new wire is added so it stays connected. Net labels, No ERC markers, parameter set directives and junctions on a moved pin, or on a wire that moves or stretches, stay on it, except that a net label or junction also on a wire that stays is left there. With `angle` (degrees counter-clockwise) or `mirror` (\"x\" swaps left and right, \"y\" top and bottom) about `about` it turns or flips them instead, the wires still following, as Space, X and Y do in the middle of a drag.", edits: true,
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
            return Err(Error::Refused("a turn or flip needs `about`, the point it turns about (for example the middle of the part)".into()));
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
        let links = pin_links(s, &items, &ends, &segs, &f);
        for sel in &items {
            if let Some(swap_x) = horiz {
                reflect(s, *sel, &f, swap_x)?;
            } else {
                transform(s, *sel, &f, angle)?;
            }
        }
        let (mut stretched, mut followed, mut added) = (0, 0, 0);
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
                // What sits on a pin, power port or port that does not move stays on it.
                let fixed = |at: Point| links.iter().any(|l| l.sheet == si && l.from == at);
                let at = match &item.kind {
                    sch::Kind::NetLabel(l) if !stays(l.at) && !fixed(l.at) => l.at,
                    sch::Kind::Junction { at } if !stays(*at) && !fixed(*at) => *at,
                    sch::Kind::NoErc { at, .. } if !fixed(*at) => *at,
                    sch::Kind::ParameterSet(p) if !fixed(p.at) => p.at,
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
        for l in &links {
            push_sch(s, l.sheet, sch::Kind::Wire { points: l.points(), style: Default::default() })?;
            added += 1;
        }
        // Part text follows the part and steps clear of anything it now sits on.
        for sel in &items {
            let Sel::Sheet { sheet, id } = *sel else { continue };
            if let Some(sh) = s.project.sheets.get_mut(sheet) {
                super::labels::tidy_sheet(sh, Some(&[Id(id)]), false, &mut vec![], &mut vec![]);
            }
        }
        Ok(json!({"moved": items.len(), "wires_stretched": stretched, "wires_added": added, "followed": followed}))
    });

/// A wire to add from something that stays put to where the thing that sat on it went.
struct Link {
    sheet: usize,
    from: Point,
    to: Point,
    /// The way a pin points out from its part, to leave it that way.
    out: Point,
    /// Points the corner keeps clear of: a corner on a pin would connect to it.
    taken: Vec<Point>,
}

impl Link {
    fn points(&self) -> Vec<Point> {
        let (a, b) = (self.from, self.to);
        if a.x == b.x || a.y == b.y {
            return vec![a, b];
        }
        let (flat, upright) = (pt(b.x, a.y), pt(a.x, b.y));
        // Carry on out of the pin when the far end is ahead of it, else turn off at once.
        let along = if self.out.x.abs() >= self.out.y.abs() {
            if (b.x - a.x).signum() == -self.out.x.signum() { [upright, flat] } else { [flat, upright] }
        } else if (b.y - a.y).signum() == -self.out.y.signum() {
            [flat, upright]
        } else {
            [upright, flat]
        };
        let corner = along.into_iter().find(|c| !self.taken.contains(c)).unwrap_or(along[0]);
        vec![a, corner, b]
    }
}

/// The wires a drag has to add: one from each pin, power port and port that stays put and had
/// something moving sat straight on it. `ends` and `segs` are what moves, before it moves.
fn pin_links(s: &Session, items: &[Sel], ends: &[(usize, Point)], segs: &[(usize, Point, Point)], f: &impl Fn(Point) -> Point) -> Vec<Link> {
    let mut links: Vec<Link> = vec![];
    for (si, sheet) in s.project.sheets.iter().enumerate() {
        let selected = |id: Id| items.contains(&Sel::Sheet { sheet: si, id: id.0 });
        let mut moved: Vec<Point> = ends.iter().filter(|e| e.0 == si).map(|e| e.1).collect();
        moved.extend(sheet.items.iter().filter(|i| selected(i.id)).filter_map(|i| match &i.kind {
            sch::Kind::NoErc { at, .. } => Some(*at),
            sch::Kind::ParameterSet(p) => Some(p.at),
            _ => None,
        }));
        if moved.is_empty() {
            continue;
        }
        let mut fixed: Vec<(Point, Point, bool)> = vec![];
        for item in sheet.items.iter().filter(|i| !selected(i.id)) {
            match &item.kind {
                sch::Kind::Component(c) => fixed.extend(c.symbol.pins.iter().filter(|p| p.part == 0 || p.part == c.part).map(|p| {
                    let hot = c.placement.apply(p.hot());
                    (hot, hot - c.placement.apply(p.at), true)
                })),
                sch::Kind::PowerPort(p) => fixed.push((p.at, Point::ZERO, false)),
                sch::Kind::Port(p) => fixed.extend(coppercraft_connect::port_ends(p).map(|q| (q, Point::ZERO, false))),
                _ => {}
            }
        }
        let taken: Vec<Point> = fixed.iter().map(|p| p.0).collect();
        for (from, out, pin) in fixed {
            // A power port or port also takes a wire that passes through it; a pin only an end.
            let touched = moved.contains(&from) || !pin && segs.iter().any(|g| g.0 == si && on_segment(from, (g.1, g.2)));
            let to = f(from);
            if touched && to != from && !links.iter().any(|l| l.sheet == si && l.from == from) {
                links.push(Link { sheet: si, from, to, out, taken: taken.clone() });
            }
        }
    }
    links
}

/// Where the lines a+t*r and c+u*q cross, or None when parallel.
pub(super) fn cross_point(a: Point, r: Point, c: Point, q: Point) -> Option<Point> {
    let den = r.cross(q) as f64;
    if den == 0.0 {
        return None;
    }
    let t = (c - a).cross(q) as f64 / den;
    Some(pt(a.x + (r.x as f64 * t).round() as i64, a.y + (r.y as f64 * t).round() as i64))
}

/// Copper that track and arc ends can be plugged into: a pad, a via or the end of a line.
pub(super) struct Port {
    pub(super) at: Point,
    net: Option<pcb::NetId>,
    from: pcb::Layer,
    to: pcb::Layer,
    pad: Option<pcb::Pad>,
    /// Nothing farther from `at` than this, in x or in y, is in the port.
    reach: i64,
}

/// Rounding between an arc's end and the track that meets it.
pub(super) const TOUCH: i64 = 2;

pub(super) fn same_net(a: Option<pcb::NetId>, b: Option<pcb::NetId>) -> bool {
    a.is_none() || b.is_none() || a == b
}

impl Port {
    fn line_end(at: Point, net: Option<pcb::NetId>, layer: pcb::Layer) -> Port {
        Port { at, net, from: layer, to: layer, pad: None, reach: TOUCH }
    }

    /// The pad or via `item` of the board, if it is one.
    fn of(kind: &pcb::Kind, net: Option<pcb::NetId>) -> Option<Port> {
        match kind {
            pcb::Kind::Via(v) => Some(Port { at: v.at, net, from: v.from, to: v.to, pad: None, reach: v.diameter / 2 }),
            pcb::Kind::Pad(p) => {
                let size = [p.mid, p.bottom].into_iter().flatten().fold(p.size, |a, (_, b)| pt(b.x.max(a.x), b.y.max(a.y)));
                Some(Port { at: p.at, net: p.net.or(net), from: p.layer, to: p.layer, pad: Some(p.clone()), reach: size.x.max(size.y) })
            }
            _ => None,
        }
    }

    fn on(&self, layer: pcb::Layer) -> bool {
        use pcb::Layer as L;
        match (self.from, self.to, layer) {
            (L::MultiLayer, _, L::Copper(_)) => true,
            (L::Copper(f), L::Copper(t), L::Copper(n)) => (f.min(t)..=f.max(t)).contains(&n),
            (f, t, l) => l == f || l == t,
        }
    }

    /// Whether an end at `q` on `layer` of `net` is plugged into this.
    pub(super) fn holds(&self, layer: pcb::Layer, net: Option<pcb::NetId>, q: Point) -> bool {
        let off = q - self.at;
        if off.x.abs() > self.reach || off.y.abs() > self.reach || !self.on(layer) || !same_net(self.net, net) {
            return false;
        }
        if off.x.abs() <= TOUCH && off.y.abs() <= TOUCH {
            return true;
        }
        match &self.pad {
            Some(p) => in_pad(p, layer, q),
            None => self.at.distance(q) <= self.reach as f64,
        }
    }
}

/// Whether `q` is on the copper of pad `p` on `layer`. Below the top layer either of the pad's
/// inner and bottom shapes counts, as the layer alone does not say which of the two it is.
fn in_pad(p: &pcb::Pad, layer: pcb::Layer, q: Point) -> bool {
    let top = (p.shape, p.size);
    if p.layer == pcb::Layer::MultiLayer && layer != pcb::Layer::Copper(0) {
        [p.mid, p.bottom].into_iter().any(|s| in_shape(p, s.unwrap_or(top), q))
    } else {
        in_shape(p, top, q)
    }
}

/// Whether `q` is inside `shape` drawn at pad `p`'s place and angle.
fn in_shape(p: &pcb::Pad, (shape, size): (pcb::PadShape, Point), q: Point) -> bool {
    let (sin, cos) = (-p.angle).to_radians().sin_cos();
    let v = q - p.at;
    let x = (v.x as f64 * cos - v.y as f64 * sin).abs();
    let y = (v.x as f64 * sin + v.y as f64 * cos).abs();
    let (hw, hh) = (size.x as f64 / 2.0, size.y as f64 / 2.0);
    let m = hw.min(hh);
    let r = match shape {
        pcb::PadShape::Round => m,
        pcb::PadShape::RoundRect(pct) => f64::from(pct.min(100)) / 100.0 * m,
        _ => 0.0,
    };
    x <= hw + 0.5 && y <= hh + 0.5 && (x - (hw - r)).max(0.0).hypot((y - (hh - r)).max(0.0)) <= r + 0.5 && (shape != pcb::PadShape::Octagon || hw - x + hh - y >= m / 2.0)
}

/// The pads and vias of the board, footprints' included, leaving out the items `but`.
pub(super) fn ports(b: &pcb::Board, but: &[u64]) -> Vec<Port> {
    let mut out: Vec<Port> = b.items.iter().filter(|i| !but.contains(&i.id.0)).filter_map(|i| Port::of(&i.kind, i.net)).collect();
    for c in b.components.iter().filter(|c| !but.contains(&c.id.0)) {
        out.extend(part_ports(b, c));
    }
    out
}

fn part_ports<'a>(b: &pcb::Board, c: &'a pcb::Component) -> impl Iterator<Item = Port> + 'a {
    let (pl, last) = (c.placement.xf(), (b.stack.copper_count().max(2) - 1) as u8);
    c.footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_) | pcb::Kind::Via(_))).filter_map(move |i| Port::of(&super::convert::placed(&i.kind, &pl, last, ""), i.net))
}

/// Whether `q` lies on the drawn line of `arc`.
fn on_arc(arc: &coppercraft_model::geom::Arc, q: Point) -> bool {
    let near = |p: Point| (p.x - q.x).abs() <= TOUCH && (p.y - q.y).abs() <= TOUCH;
    let v = q - arc.centre;
    near(arc.start_point()) || near(arc.end_point()) || ((arc.centre.distance(q) - arc.radius as f64).abs() <= TOUCH as f64 && arc.covers((v.y as f64).atan2(v.x as f64).to_degrees()))
}

/// Whether shortening or turning the neighbour `far`-`end` to `far`-`x` would leave behind
/// something of its net that is joined to it: the track or arc ending on it, a via or a pad.
pub(super) fn cuts_off(b: &pcb::Board, lands: &[Port], but: [usize; 2], (layer, net): (pcb::Layer, Option<pcb::NetId>), (far, end): (Point, Point), x: Point) -> bool {
    let lost = |q: Point| q != end && on_segment(q, (far, end)) && !on_segment(q, (far, x));
    let ends = b.items.iter().enumerate().filter(|(j, item)| !but.contains(j) && same_net(item.net, net)).any(|(_, item)| match &item.kind {
        pcb::Kind::Track { layer: l, a, b, .. } => *l == layer && (lost(*a) || lost(*b)),
        pcb::Kind::Arc { layer: l, arc, .. } => *l == layer && (lost(arc.start_point()) || lost(arc.end_point())),
        _ => false,
    });
    ends || lands.iter().any(|p| p.holds(layer, net, nearest_on(&[far, end], p.at)) && !p.holds(layer, net, nearest_on(&[far, x], p.at)))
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
    let lands = ports(b, &[]);
    let mut new_ends = [a, e];
    let mut joins = vec![];
    // Only copper is wired: a drawing line meeting an arc or another line's middle joins nothing.
    let wired = layer.is_copper();
    let met = [a, e].map(|end| {
        let neighbours: Vec<usize> = (0..b.items.len()).filter(|&j| j != i && matches!(b.items[j].kind, pcb::Kind::Track { layer: l, a: p, b: q, .. } if l == layer && (p == end || q == end))).collect();
        // In a pad or via, or on an arc: none of those stretches, so a new piece joins them.
        let fixed = lands.iter().any(|p| p.holds(layer, net, end)) || wired && b.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Arc { layer: l, arc, .. } if *l == layer && same_net(i.net, net) && on_arc(arc, end)));
        // On the middle of another track of the net: it may slide along that one, not off it.
        let trunks: Vec<(Point, Point)> = b.items.iter().enumerate().filter_map(|(j, item)| match item.kind {
            pcb::Kind::Track { layer: l, a: p, b: q, .. } if wired && j != i && l == layer && same_net(item.net, net) && p != end && q != end && on_segment(end, (p, q)) => Some((p, q)),
            _ => None,
        }).collect();
        // The one neighbour that may be stretched along its own line, with its far end.
        let line = match neighbours.as_slice() {
            [j] if !fixed && trunks.is_empty() => match b.items[*j].kind {
                pcb::Kind::Track { a: p, b: q, .. } => Some((*j, if p == end { q } else { p })),
                _ => None,
            },
            _ => None,
        };
        (neighbours, fixed, trunks, line)
    });
    // Where the two neighbours meet, the track has shrunk to nothing: past that it would turn
    // inside out and they would cross, so it stops there and they join.
    let mut k = d.dot(n) as f64 / nn;
    if let [(.., Some((_, p))), (.., Some((_, q)))] = &met
        && let Some(apex) = cross_point(a, *p - a, e, *q - e)
    {
        let top = (apex - a).dot(n) as f64 / nn;
        if top * k > 0.0 && top.abs() < k.abs() {
            k = top;
        }
    }
    let off = pt((n.x as f64 * k).round() as i64, (n.y as f64 * k).round() as i64);
    if off == Point::ZERO {
        return Ok(json!({"moved": 0}));
    }
    let start = a + off;
    for (slot, (end, (neighbours, fixed, trunks, line))) in [a, e].into_iter().zip(met).enumerate() {
        let slide = line.and_then(|(j, far)| cross_point(far, end - far, start, dir).filter(|&x| !cuts_off(b, &lands, [i, j], (layer, net), (far, end), x)).map(|x| (j, x)));
        match slide {
            Some((j, x)) => {
                if let pcb::Kind::Track { a: p, b: q, .. } = &mut b.items[j].kind {
                    if *p == end { *p = x } else { *q = x }
                }
                new_ends[slot] = x;
            }
            None => {
                new_ends[slot] = end + off;
                if !wired {
                    // Drawing never gains a piece: what met this end comes with it.
                    for &j in &neighbours {
                        if let pcb::Kind::Track { a: p, b: q, .. } = &mut b.items[j].kind {
                            if *p == end { *p = end + off } else { *q = end + off }
                        }
                    }
                } else if !neighbours.is_empty() || fixed || (!trunks.is_empty() && !trunks.iter().any(|&t| on_segment(end + off, t))) {
                    joins.push((end, end + off));
                }
            }
        }
    }
    // Whatever is joined to the middle of the track gets a piece across to where it went.
    let mid = |q: Point| wired && q != a && q != e && on_segment(q, (a, e));
    let mut tees: Vec<Point> = lands.iter().filter(|p| p.on(layer) && same_net(p.net, net) && mid(p.at)).map(|p| p.at).collect();
    for (_, item) in b.items.iter().enumerate().filter(|(j, item)| *j != i && same_net(item.net, net)) {
        match &item.kind {
            pcb::Kind::Track { layer: l, a: p, b: q, .. } if *l == layer => tees.extend([*p, *q].into_iter().filter(|&q| mid(q))),
            pcb::Kind::Arc { layer: l, arc, .. } if *l == layer => tees.extend([arc.start_point(), arc.end_point()].into_iter().filter(|&q| mid(q))),
            _ => {}
        }
    }
    tees.sort_by_key(|p| (p.x, p.y));
    tees.dedup();
    joins.extend(tees.into_iter().map(|q| (q, nearest_on(&new_ends, q + off))).filter(|(p, q)| p != q));
    if new_ends[0].distance(new_ends[1]) <= TOUCH as f64 {
        // Shrunk to nothing: its neighbours meet in one corner.
        for item in &mut b.items {
            let on = item.net;
            if let pcb::Kind::Track { layer: l, a: p, b: q, .. } = &mut item.kind && *l == layer && same_net(on, net) {
                for end in [p, q] {
                    if *end == new_ends[1] { *end = new_ends[0] }
                }
            }
        }
        b.items.remove(i);
    } else if let pcb::Kind::Track { a: p, b: q, .. } = &mut b.items[i].kind {
        (*p, *q) = (new_ends[0], new_ends[1]);
    }
    let added = joins.len();
    for (p, q) in joins {
        let id = s.project.new_id();
        board_mut(s, board)?.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Track { layer, a: p, b: q, width } }.into());
    }
    Ok(json!({"moved": 1, "tracks_added": added}))
}

cmd!(PCB_DRAG, "pcb.drag", "Drag", "Move `items` (or the selection) by dx, dy keeping connections: track ends of the same net and layer on moved pads, vias and tracks follow, as do arcs and a via in a moved pad. One track alone slides square to itself, keeping its corners' angles, and whatever is joined to it stays joined. With `mode` \"shove\" (Push Obstacles) other nets' tracks and vias in the way are pushed aside ahead of the drag, keeping the clearance rules; the drag is refused, naming it, when a pad, a part or the board edge is in the way.", edits: true,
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
    // Every place a track may be plugged into, before it moves.
    let mut moving: Vec<(usize, Port)> = vec![];
    for sel in items {
        let Sel::Board { board, id } = *sel else { continue };
        let Some(b) = s.project.boards.get(board) else { continue };
        if let Some(c) = b.components.iter().find(|c| c.id == Id(id)) {
            moving.extend(part_ports(b, c).map(|p| (board, p)));
        } else if let Some(i) = b.items.iter().find(|i| i.id == Id(id)) {
            match &i.kind {
                pcb::Kind::Track { layer, a, b, .. } => moving.extend([*a, *b].map(|q| (board, Port::line_end(q, i.net, *layer)))),
                pcb::Kind::Arc { layer, arc, .. } => moving.extend([arc.start_point(), arc.end_point()].map(|q| (board, Port::line_end(q, i.net, *layer)))),
                k => moving.extend(Port::of(k, i.net).map(|p| (board, p))),
            }
        }
    }
    let selected = |board: usize, id: Id| items.contains(&Sel::Board { board, id: id.0 });
    let one_via = super::drag_via::Before::of(s, items);
    // A via in a moved pad of its own net goes with it, and so does what ends on the via.
    let mut carried: Vec<(usize, Id)> = vec![];
    let boards: std::collections::BTreeSet<usize> = moving.iter().map(|e| e.0).collect();
    for &bi in &boards {
        let Some(b) = s.project.boards.get(bi) else { continue };
        let mut vias = vec![];
        for item in b.items.iter().filter(|i| !selected(bi, i.id)) {
            let pcb::Kind::Via(v) = &item.kind else { continue };
            let Some(via) = Port::of(&item.kind, item.net) else { continue };
            if moving.iter().any(|(pb, p)| *pb == bi && p.pad.as_ref().is_some_and(|pad| same_net(p.net, item.net) && (pad.layer == pcb::Layer::MultiLayer || via.on(pad.layer)) && v.at.distance(p.at) <= p.reach as f64 && in_pad(pad, pad.layer, v.at))) {
                carried.push((bi, item.id));
                vias.push((bi, via));
            }
        }
        moving.extend(vias);
    }
    let still: std::collections::BTreeMap<usize, Vec<Port>> = boards.iter().filter_map(|&bi| {
        let gone: Vec<u64> = items.iter().filter_map(|i| if let Sel::Board { board, id } = *i && board == bi { Some(id) } else { None }).chain(carried.iter().filter(|c| c.0 == bi).map(|c| c.1.0)).collect();
        Some((bi, ports(s.project.boards.get(bi)?, &gone).into_iter().filter(|p| p.pad.is_some()).collect()))
    }).collect();
    // Selected tracks move whole: where each was and where it goes.
    let taken_along: Vec<_> = items
        .iter()
        .filter_map(|sel| {
            let Sel::Board { board, id } = *sel else { return None };
            let item = s.project.boards.get(board)?.items.iter().find(|i| i.id == Id(id))?;
            match item.kind {
                pcb::Kind::Track { layer, a, b, width } if layer.is_copper() => Some((board, (item.net, layer, (a, b), vec![a + d, b + d], width))),
                _ => None,
            }
        })
        .collect();
    for sel in items {
        transform(s, *sel, &|p| p + d, 0.0)?;
    }
    let (mut followed, mut added) = (0, 0);
    for (bi, fixed) in &still {
        let here: Vec<&Port> = moving.iter().filter(|e| e.0 == *bi).map(|e| &e.1).collect();
        // Off the centre of what moves but on a pad that stays: it stays with that pad.
        let goes = |layer: pcb::Layer, net: Option<pcb::NetId>, q: Point| {
            let mut off_centre = false;
            for p in here.iter().filter(|p| p.holds(layer, net, q)) {
                if (p.at.x - q.x).abs() <= TOUCH && (p.at.y - q.y).abs() <= TOUCH {
                    return true;
                }
                off_centre = true;
            }
            off_centre && !fixed.iter().any(|p| p.holds(layer, net, q))
        };
        // What may be joined to the middle of a track and stays where it is.
        let b = &s.project.boards[*bi];
        let gone: Vec<u64> = items.iter().filter_map(|i| if let Sel::Board { board, id } = *i && board == *bi { Some(id) } else { None }).chain(carried.iter().filter(|c| c.0 == *bi).map(|c| c.1.0)).collect();
        let lands = ports(b, &gone);
        let mut stays: Vec<(Option<pcb::NetId>, pcb::Layer, Point)> = vec![];
        for item in b.items.iter().filter(|i| !selected(*bi, i.id)) {
            let (layer, ends) = match &item.kind {
                pcb::Kind::Track { layer, a, b, .. } => (*layer, [*a, *b]),
                pcb::Kind::Arc { layer, arc, .. } => (*layer, [arc.start_point(), arc.end_point()]),
                _ => continue,
            };
            stays.extend(ends.into_iter().filter(|&q| !goes(layer, item.net, q)).map(|q| (item.net, layer, q)));
        }
        let mut joins = vec![];
        // Tracks that moved or bent: where each was and the path it takes now.
        let mut bent: Vec<_> = taken_along.iter().filter(|t| t.0 == *bi).map(|t| t.1.clone()).collect();
        for item in &mut board_mut(s, *bi)?.items {
            if selected(*bi, item.id) {
                continue;
            }
            let net = item.net;
            let taken = carried.contains(&(*bi, item.id));
            match &mut item.kind {
                pcb::Kind::Via(v) if taken => v.at = v.at + d,
                pcb::Kind::Track { layer, a, b, width } => {
                    // Moved vias and pads on its middle: it is split there and goes with them.
                    let (from, to) = (*a, *b);
                    let mut mids: Vec<Point> = here.iter().filter(|p| (p.pad.is_some() || p.reach > TOUCH) && d != Point::ZERO && p.on(*layer) && same_net(p.net, net) && on_segment(p.at, (from, to)) && !p.holds(*layer, net, from) && !p.holds(*layer, net, to) && !fixed.iter().any(|f| f.holds(*layer, net, p.at))).map(|p| p.at).collect();
                    mids.sort_by_key(|&m| (m - from).dot(to - from));
                    mids.dedup();
                    let mut hit = !mids.is_empty();
                    let mut chain: Vec<Point> = vec![];
                    for end in [&mut *a, &mut *b] {
                        if goes(*layer, net, *end) {
                            *end = *end + d;
                            hit = true;
                        }
                    }
                    followed += usize::from(hit);
                    if hit {
                        chain = std::iter::once(*a).chain(mids.iter().map(|&m| m + d)).chain([*b]).collect();
                        if layer.is_copper() {
                            bent.push((net, *layer, (from, to), chain.clone(), *width));
                        }
                    }
                    if !mids.is_empty() {
                        *b = chain[1];
                        joins.extend(chain[1..].windows(2).map(|w| (net, *layer, w[0], w[1], *width)));
                    }
                }
                // An arc held at both ends moves whole; held at one, a new piece keeps it on.
                pcb::Kind::Arc { layer, arc, width } if !arc.is_circle() => {
                    let ends = [arc.start_point(), arc.end_point()];
                    match ends.map(|q| goes(*layer, net, q)) {
                        [true, true] => arc.centre = arc.centre + d,
                        [false, false] => {}
                        // Drawing never gains a piece.
                        [first, _] if layer.is_copper() => {
                            let q = ends[usize::from(!first)];
                            joins.push((net, *layer, q, q + d, *width));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // What was joined to the middle of one of those, and stayed, gets a piece across to it.
        for (net, layer, (from, to), chain, width) in &bent {
            let (net, layer, ends) = (*net, *layer, (*from, *to));
            let mid = |q: Point| q != ends.0 && q != ends.1 && on_segment(q, ends);
            let off = |q: Point| !chain.windows(2).any(|w| on_segment(q, (w[0], w[1])));
            let mut tees: Vec<Point> = lands.iter().filter(|p| p.on(layer) && same_net(p.net, net) && mid(p.at) && !p.holds(layer, net, nearest_on(chain, p.at))).map(|p| p.at).collect();
            tees.extend(stays.iter().filter(|&&(n, l, q)| l == layer && same_net(n, net) && mid(q) && off(q)).map(|s| s.2));
            tees.sort_by_key(|p| (p.x, p.y));
            tees.dedup();
            joins.extend(tees.into_iter().map(|q| (net, layer, q, nearest_on(chain, q), *width)));
        }
        if d != Point::ZERO {
            added += joins.len();
            for (net, layer, a, b, width) in joins {
                let id = s.project.new_id();
                board_mut(s, *bi)?.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Track { layer, a, b, width } }.into());
            }
        }
    }
    if let Some(before) = one_via {
        added += before.square_up(s, d)?;
    }
    Ok(json!({"moved": items.len(), "tracks_followed": followed, "tracks_added": added}))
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
        let mut s = crate::session();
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
    fn a_dragged_track_stops_where_its_neighbours_meet() {
        // A flat top between two 45 degree sides, which meet 1000 above it.
        for (dy, len) in [(400, Some(1200)), (1000, None), (5000, None), (-300, Some(2600))] {
            let mut s = crate::session();
            s.run("pcb.board.add", json!({"name": "B"})).unwrap();
            let t = ids(&s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], [2000, 2000], [4000, 2000], [6000, 0]], "width": 100})).unwrap());
            s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t[1]}], "dx": 0, "dy": dy})).unwrap();
            let (left, right) = (track(&s, t[0]), track(&s, t[2]));
            assert_eq!((left.0, right.1), (pt(0, 0), pt(6000, 0)), "{dy}");
            match len {
                Some(len) => {
                    assert_eq!(track(&s, t[1]), (left.1, right.0), "{dy}");
                    assert_eq!(right.0.x - left.1.x, len, "{dy}");
                }
                None => {
                    assert_eq!((left.1, right.0), (pt(3000, 3000), pt(3000, 3000)), "{dy}");
                    assert_eq!(s.project.boards[0].items.len(), 2, "{dy}");
                }
            }
        }
    }

    #[test]
    fn a_track_from_a_via_gets_a_joining_segment() {
        let mut s = crate::session();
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
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [1000, 0], "diameter": 600, "hole": 300})).unwrap()["id"].as_u64().unwrap();
        let t = ids(&s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], [1000, 0]], "width": 100})).unwrap());
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": via}], "dx": 0, "dy": 400})).unwrap();
        assert_eq!(r["tracks_followed"], 1);
        // It leaves its far end as it did, and bends at 45 degrees into the via.
        assert_eq!(track(&s, t[0]), (pt(0, 0), pt(600, 0)));
        assert_eq!(r["tracks_added"], 1);
    }

    #[test]
    fn tracks_follow_a_moved_footprint() {
        let mut s = crate::session();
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
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let part = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
        let id = part["id"].clone();
        s.run("sch.set_property", json!({"sheet": 0, "id": id, "props": {"locked": true, "type": "Net Tie"}})).unwrap();
        let item = |s: &Session| match &s.project.sheets[0].items[0].kind {
            sch::Kind::Component(c) => c.attrs.clone(),
            _ => unreachable!(),
        };
        assert!(item(&s).locked && item(&s).kind == sch::PartType::NetTie);
        let moved = s.run("sch.drag", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": "100mil", "dy": 0}));
        assert!(moved.unwrap_err().to_string().contains("locked"));
        let moved = s.run("edit.move", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": "100mil", "dy": 0}));
        assert!(moved.unwrap_err().to_string().contains("locked"), "edit.move refuses a locked part too");
        let sel = json!([{"in": "sheet", "sheet": 0, "id": id}]);
        let placed = |s: &Session| match &s.project.sheets[0].items[0].kind {
            sch::Kind::Component(c) => c.placement,
            _ => unreachable!(),
        };
        let before = placed(&s);
        for (cmd, p) in [
            ("edit.rotate", json!({"items": sel, "angle": 90})),
            ("edit.mirror", json!({"items": sel, "axis": "x"})),
            ("sch.drag", json!({"items": sel, "angle": 90, "about": ["1000mil", "1000mil"]})),
            ("sch.drag", json!({"items": sel, "mirror": "x", "about": ["1000mil", "1000mil"]})),
            ("sch.set_property", json!({"sheet": 0, "id": id, "name": "rotation", "value": 90})),
            ("sch.set_property", json!({"sheet": 0, "id": id, "name": "mirror", "value": true})),
            ("sch.set_property", json!({"sheet": 0, "id": id, "name": "x", "value": "500mil"})),
        ] {
            let e = s.run(cmd, p).unwrap_err().to_string();
            assert!(e.contains("is locked") && e.contains("untick Locked"), "{cmd}: {e}");
            assert_eq!(placed(&s), before, "{cmd} left the part alone");
        }
        let r = s.run("edit.align.align_to_grid", json!({"items": sel, "grid": "70mil"})).unwrap();
        assert_eq!((r["moved"].as_u64(), r["locked"].as_array().map(Vec::len)), (Some(0), Some(1)), "{r}");
        s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "locked", "value": false})).unwrap();
        s.run("edit.rotate", json!({"items": sel, "angle": 90})).unwrap();
        s.run("edit.mirror", json!({"items": sel, "axis": "x"})).unwrap();
        s.run("sch.drag", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": "100mil", "dy": 0})).unwrap();
    }

    #[test]
    fn wires_follow_a_dragged_part() {
        let mut s = crate::session();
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

        let mut s = crate::session();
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

        let mut s = crate::session();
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
            let mut s = crate::session();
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
        let mut s = crate::session();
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
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s
    }

    /// The pin ends of a part, by pin order.
    fn pins(s: &Session, id: u64) -> Vec<Point> {
        let item = s.project.sheets[0].items.iter().find(|i| i.id.0 == id).unwrap();
        let sch::Kind::Component(c) = &item.kind else { unreachable!() };
        c.symbol.pins.iter().map(|p| c.placement.apply(p.hot())).collect()
    }

    fn part(s: &mut Session, designator: &str, x: i64, y: i64) -> (u64, Vec<Point>) {
        let id = place(s, "sch.place.part", json!({"part": "RES-0603", "at": [x * G, y * G], "designator": designator}));
        (id, pins(s, id))
    }

    fn nets(s: &Session) -> Vec<(String, Vec<String>)> {
        let mut out: Vec<_> = coppercraft_connect::netlist(&s.project).nets.into_iter().map(|n| {
            let mut pins: Vec<_> = n.pins.iter().map(|p| format!("{}.{}", p.designator, p.pin)).collect();
            pins.sort();
            (n.name, pins)
        }).collect();
        out.sort();
        out
    }

    fn wires(s: &Session) -> Vec<Vec<Point>> {
        s.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Wire { points, .. } = &i.kind { Some(points.clone()) } else { None }).collect()
    }

    fn wire(s: &mut Session, a: Point, b: Point) -> u64 {
        place(s, "sch.place.wire", json!({"points": [[a.x, a.y], [b.x, b.y]]}))
    }

    /// Sideways, along, and both, each way.
    fn drags() -> [Point; 6] {
        [pt(0, 3 * G), pt(0, -3 * G), pt(3 * G, 0), pt(-3 * G, 0), pt(2 * G, 3 * G), pt(-2 * G, -3 * G)]
    }

    /// Drag `id` by each of `drags`, and check the net list and that wires stay square.
    fn keeps_nets(build: impl Fn(&mut Session) -> u64) {
        for d in drags() {
            let mut s = session();
            let id = build(&mut s);
            let before = nets(&s);
            drag(&mut s, id, json!({"dx": d.x, "dy": d.y}));
            assert_eq!(nets(&s), before, "drag by {d:?}: {:?}", wires(&s));
            assert!(wires(&s).iter().all(|w| w.windows(2).all(|g| g[0] != g[1] && (g[0].x == g[1].x || g[0].y == g[1].y))), "drag by {d:?}: {:?}", wires(&s));
        }
    }

    #[test]
    fn a_wire_dragged_off_a_pin_stays_connected() {
        keeps_nets(|s| {
            let (_, p) = part(s, "R1", 10, 10);
            let (_, q) = part(s, "R2", 30, 10);
            let w = wire(s, p[1], p[1] + pt(4 * G, 0));
            wire(s, p[1] + pt(4 * G, 0), q[0]);
            w
        });
    }

    #[test]
    fn a_wire_between_two_pins_stays_connected() {
        keeps_nets(|s| {
            let (_, p) = part(s, "R1", 10, 10);
            let (_, q) = part(s, "R2", 30, 10);
            wire(s, p[1], q[0])
        });
    }

    #[test]
    fn a_marker_dragged_off_a_pin_stays_on_its_net() {
        for (cmd, params) in [
            ("sch.place.net_label", json!({"text": "A"})),
            ("sch.place.power_port", json!({"net": "GND"})),
            ("sch.place.port", json!({"name": "OUT"})),
            ("sch.place.no_erc", json!({})),
            ("sch.place.directives.parameter_set", json!({"params": {"ClassName": "Power"}})),
        ] {
            for d in drags() {
                let mut s = session();
                let (_, p) = part(&mut s, "R1", 10, 10);
                let mut params = params.clone();
                params["at"] = json!([p[1].x, p[1].y]);
                let id = place(&mut s, cmd, params);
                let before = nets(&s);
                drag(&mut s, id, json!({"dx": d.x, "dy": d.y}));
                assert_eq!(nets(&s), before, "{cmd} by {d:?}");
                let w = wires(&s);
                assert!(w.len() == 1 && w[0].first() == Some(&p[1]) && w[0].last() == Some(&(p[1] + d)), "{cmd} by {d:?}: {w:?}");
            }
        }
    }

    #[test]
    fn a_dragged_part_stays_connected_to_what_sits_on_its_pins() {
        for (cmd, params) in [
            ("sch.place.net_label", json!({"text": "A"})),
            ("sch.place.power_port", json!({"net": "GND"})),
            ("sch.place.port", json!({"name": "OUT"})),
        ] {
            keeps_nets(|s| {
                let (r, p) = part(s, "R1", 10, 10);
                let mut params = params.clone();
                params["at"] = json!([p[1].x, p[1].y]);
                place(s, cmd, params);
                r
            });
        }
    }

    #[test]
    fn parts_joined_pin_to_pin_stay_connected() {
        keeps_nets(|s| {
            let (r, p) = part(s, "R1", 10, 10);
            let q = part(s, "R2", 30, 10).0;
            let d = p[1] - pins(s, q)[0];
            drag(s, q, json!({"dx": d.x, "dy": d.y}));
            assert!(wires(s).is_empty());
            r
        });
    }

    #[test]
    fn dropping_back_and_a_plain_move_add_nothing() {
        let mut s = session();
        let (_, p) = part(&mut s, "R1", 10, 10);
        let id = place(&mut s, "sch.place.net_label", json!({"text": "A", "at": [p[1].x, p[1].y]}));
        drag(&mut s, id, json!({"dx": 0, "dy": 0}));
        assert!(wires(&s).is_empty());
        s.run("edit.move", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}], "dx": G, "dy": G})).unwrap();
        assert!(wires(&s).is_empty());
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

#[cfg(test)]
mod board_tests {
    use super::*;
    use serde_json::Value;

    const MM: i64 = 1_000_000;

    fn board() -> Session {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s
    }
    fn pad(s: &mut Session) -> u64 {
        s.run("pcb.place.pad", json!({"board": 0, "at": [0, 0], "size": ["1.6mm", "1.6mm"], "shape": "rect", "name": "1", "net": "A"})).unwrap()["id"].as_u64().unwrap()
    }
    fn line(s: &mut Session, layer: u8, a: (i64, i64), b: (i64, i64), net: &str) -> u64 {
        s.run("pcb.place.line", json!({"board": 0, "layer": layer, "points": [[a.0, a.1], [b.0, b.1]], "width": "0.2mm", "net": net})).unwrap()["ids"][0].as_u64().unwrap()
    }
    fn arc(s: &mut Session, centre: (i64, i64), start: f64, end: f64) {
        s.run("pcb.place.arc", json!({"board": 0, "layer": 0, "centre": [centre.0, centre.1], "radius": "2mm", "start": start, "end": end, "width": "0.2mm", "net": "A"})).unwrap();
    }
    fn ends(s: &Session, id: u64) -> (Point, Point) {
        match s.project.boards[0].items.iter().find(|i| i.id == Id(id)).map(|i| &i.kind) {
            Some(pcb::Kind::Track { a, b, .. }) => (*a, *b),
            _ => panic!("no track {id}"),
        }
    }
    fn joined(s: &Session, p: Point, q: Point) -> bool {
        s.project.boards[0].items.iter().any(|i| matches!(i.kind, pcb::Kind::Track { a, b, .. } if (a, b) == (p, q) || (a, b) == (q, p)))
    }
    fn drag(s: &mut Session, id: u64, dy: i64) -> Value {
        s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": id}], "dx": 0, "dy": dy})).unwrap()
    }

    #[test]
    fn a_dragged_pad_takes_only_copper_of_its_net_and_layer() {
        let mut s = board();
        let p = pad(&mut s);
        let own = line(&mut s, 0, (-5 * MM, 0), (0, 0), "A");
        let other = line(&mut s, 1, (-5 * MM, MM), (0, 0), "B");
        let under = line(&mut s, 1, (-5 * MM, -MM), (0, 0), "A");
        let off = line(&mut s, 0, (-5 * MM, 3 * MM), (-300_000, 200_000), "A");
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [500_000, 0], "diameter": "0.4mm", "hole": "0.2mm", "net": "A"})).unwrap()["id"].as_u64().unwrap();
        let below = line(&mut s, 1, (500_000, 0), (5 * MM, 0), "A");
        drag(&mut s, p, 2 * MM);
        assert_eq!(ends(&s, own).1, pt(0, 2 * MM), "own track");
        assert_eq!(ends(&s, other).1, pt(0, 0), "other net on the other layer");
        assert_eq!(ends(&s, under).1, pt(0, 0), "a top pad does not take a bottom track");
        assert_eq!(ends(&s, off).1, pt(-300_000, 2_200_000), "off-centre end");
        assert_eq!(ends(&s, below).0, pt(500_000, 2 * MM), "track on the via in the pad");
        assert!(s.project.boards[0].items.iter().any(|i| i.id == Id(via) && matches!(&i.kind, pcb::Kind::Via(v) if v.at == pt(500_000, 2 * MM))), "via in pad");
    }

    #[test]
    fn an_arc_on_a_dragged_pad_stays_joined_to_it() {
        let mut s = board();
        let p = pad(&mut s);
        arc(&mut s, (0, -2 * MM), 0.0, 90.0);
        drag(&mut s, p, 2 * MM);
        assert!(joined(&s, pt(0, 0), pt(0, 2 * MM)));
    }

    #[test]
    fn a_dragged_track_stays_on_the_arc_it_ended_on() {
        let mut s = board();
        let t = line(&mut s, 0, (0, 0), (5 * MM, 0), "A");
        arc(&mut s, (5 * MM, 2 * MM), 270.0, 0.0);
        drag(&mut s, t, -MM);
        assert!(joined(&s, pt(5 * MM, 0), pt(5 * MM, -MM)));
    }

    #[test]
    fn a_dragged_track_stays_in_the_pad_it_ended_off_centre_in() {
        let mut s = board();
        pad(&mut s);
        let t = line(&mut s, 0, (300_000, 200_000), (5 * MM, 200_000), "A");
        drag(&mut s, t, -2 * MM);
        assert!(joined(&s, pt(300_000, 200_000), pt(300_000, -1_800_000)));
    }

    #[test]
    fn a_branch_from_the_middle_of_a_dragged_track_stays_joined() {
        let mut s = board();
        let t = line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        line(&mut s, 0, (5 * MM, 0), (7 * MM, 5 * MM), "A");
        drag(&mut s, t, -MM);
        assert!(joined(&s, pt(5 * MM, 0), pt(5 * MM, -MM)));
    }

    #[test]
    fn a_track_slid_off_the_middle_of_a_trunk_stays_joined_to_it() {
        // At 45 degrees, and square but past the trunk's end.
        for (to, by, from, moved) in [((7 * MM, 2 * MM), (0, MM), pt(5 * MM, 0), pt(4_500_000, 500_000)), ((5 * MM, 5 * MM), (6 * MM, 0), pt(5 * MM, 0), pt(11 * MM, 0))] {
            let mut s = board();
            line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
            let t = line(&mut s, 0, (5 * MM, 0), to, "A");
            s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t}], "dx": by.0, "dy": by.1})).unwrap();
            assert!(joined(&s, from, moved), "{to:?}");
        }
        // Slid along the trunk it is still on it, so nothing is added.
        let mut s = board();
        line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        let t = line(&mut s, 0, (5 * MM, 0), (5 * MM, 5 * MM), "A");
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t}], "dx": "2mm", "dy": 0})).unwrap();
        assert_eq!(r["tracks_added"], 0);
    }

    #[test]
    fn a_neighbour_is_not_shortened_past_what_is_joined_to_it() {
        for via in [false, true] {
            let mut s = board();
            let t = line(&mut s, 0, (0, 0), (5 * MM, 0), "A");
            let n = line(&mut s, 0, (5 * MM, 0), (5 * MM, 10 * MM), "A");
            if via {
                s.run("pcb.place.via", json!({"board": 0, "at": [5 * MM, MM], "diameter": "0.4mm", "hole": "0.2mm", "net": "A"})).unwrap();
            } else {
                line(&mut s, 0, (5 * MM, MM), (8 * MM, MM), "A");
            }
            drag(&mut s, t, 2 * MM);
            assert_eq!(ends(&s, n), (pt(5 * MM, 0), pt(5 * MM, 10 * MM)), "via {via}");
            assert!(joined(&s, pt(5 * MM, 0), pt(5 * MM, 2 * MM)), "via {via}");
        }
    }

    #[test]
    fn a_via_dragged_from_the_middle_of_a_track_takes_it_along() {
        let mut s = board();
        line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [5 * MM, 0], "diameter": "0.6mm", "hole": "0.3mm", "net": "A"})).unwrap()["id"].as_u64().unwrap();
        drag(&mut s, via, MM);
        // The track stays level and a 45 degree piece on each side reaches the via.
        let path = [pt(0, 0), pt(4 * MM, 0), pt(5 * MM, MM), pt(6 * MM, 0), pt(10 * MM, 0)];
        assert!(path.windows(2).all(|w| joined(&s, w[0], w[1])));
    }

    #[test]
    fn a_bent_track_keeps_what_joins_its_middle() {
        // A via at 5 mm splits the track; a branch at 2 mm and an arc at 8 mm hang on its middle.
        let mut s = board();
        line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        line(&mut s, 0, (2 * MM, -3 * MM), (2 * MM, 0), "A");
        arc(&mut s, (8 * MM, 2 * MM), 270.0, 0.0);
        let via = s.run("pcb.place.via", json!({"board": 0, "at": [5 * MM, 0], "diameter": "0.6mm", "hole": "0.3mm", "net": "A"})).unwrap()["id"].as_u64().unwrap();
        assert_eq!(drag(&mut s, via, MM)["tracks_added"], 3, "the split, and a piece for each joint");
        let joined = |q: Point| s.project.boards[0].items.iter().any(|i| matches!(i.kind, pcb::Kind::Track { a, b, .. } if a == q && b != q && b.y > 0));
        assert!(joined(pt(2 * MM, 0)));
        assert!(joined(pt(8 * MM, 0)));
    }

    #[test]
    fn a_track_dragged_along_keeps_what_joins_its_middle() {
        let mut s = board();
        let t = line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        let other = line(&mut s, 0, (10 * MM, 0), (10 * MM, 5 * MM), "A");
        line(&mut s, 0, (2 * MM, -3 * MM), (2 * MM, 0), "A");
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t}, {"in": "board", "board": 0, "id": other}], "dx": 0, "dy": "1mm"})).unwrap();
        assert_eq!(r["tracks_added"], 1);
        assert!(s.project.boards[0].items.iter().any(|i| matches!(i.kind, pcb::Kind::Track { a, b, .. } if a == pt(2 * MM, 0) && b == pt(2 * MM, MM))));
    }

    fn to_overlay(s: &mut Session) {
        for i in &mut s.project.boards[0].items {
            i.net = None;
            if let pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } = &mut i.kind {
                *layer = pcb::Layer::TopOverlay;
            }
        }
    }

    #[test]
    fn a_drawing_line_takes_its_neighbours_along_without_new_pieces() {
        let mut s = board();
        let t = line(&mut s, 0, (0, 0), (5 * MM, 0), "A");
        // One line carries straight on from one end, two meet the other.
        let on = line(&mut s, 0, (5 * MM, 0), (9 * MM, 0), "A");
        let up = line(&mut s, 0, (0, 0), (0, 3 * MM), "A");
        let left = line(&mut s, 0, (0, 0), (-3 * MM, 0), "A");
        to_overlay(&mut s);
        assert_eq!(drag(&mut s, t, MM)["tracks_added"], 0);
        assert_eq!(ends(&s, on).0, pt(5 * MM, MM));
        assert_eq!((ends(&s, up).0, ends(&s, left).0), (pt(0, MM), pt(0, MM)));
    }

    #[test]
    fn a_drawing_arc_between_dragged_lines_moves_with_them() {
        let mut s = board();
        let a = line(&mut s, 0, (0, 0), (5 * MM, 0), "A");
        let b = line(&mut s, 0, (7 * MM, 2 * MM), (7 * MM, 6 * MM), "A");
        arc(&mut s, (5 * MM, 2 * MM), 270.0, 0.0);
        to_overlay(&mut s);
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": a}, {"in": "board", "board": 0, "id": b}], "dx": 0, "dy": "1mm"})).unwrap();
        assert_eq!(r["tracks_added"], 0);
        assert!(s.project.boards[0].items.iter().any(|i| matches!(&i.kind, pcb::Kind::Arc { arc, .. } if arc.centre == pt(5 * MM, 3 * MM))));
    }

    #[test]
    fn what_moved_in_the_same_drag_is_not_joined_again() {
        // The shorter track lands on the line the longer one has just left.
        let mut s = board();
        let long = line(&mut s, 0, (0, 0), (10 * MM, 0), "A");
        let short = line(&mut s, 0, (2 * MM, -MM), (8 * MM, -MM), "A");
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": long}, {"in": "board", "board": 0, "id": short}], "dx": 0, "dy": "1mm"})).unwrap();
        assert_eq!(r["tracks_added"], 0);
    }

    #[test]
    fn a_dragged_drawing_line_gets_no_joining_pieces() {
        // Silk is drawing, not wiring: an arc, a line's middle or a branch on it is no connection.
        let mut s = board();
        // No command draws on silk (imports do): place on copper, then move it all to the overlay.
        let t = line(&mut s, 0, (0, 0), (5 * MM, 0), "A");
        line(&mut s, 0, (0, -5 * MM), (0, 5 * MM), "A");
        let other = line(&mut s, 0, (2 * MM, 0), (2 * MM, 3 * MM), "A");
        arc(&mut s, (5 * MM, 2 * MM), 270.0, 0.0);
        for i in &mut s.project.boards[0].items {
            i.net = None;
            if let pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } = &mut i.kind {
                *layer = pcb::Layer::TopOverlay;
            }
        }
        assert_eq!(drag(&mut s, t, -MM)["tracks_added"], 0);
        // Nor when it goes as part of a selection.
        let r = s.run("pcb.drag", json!({"items": [{"in": "board", "board": 0, "id": t}, {"in": "board", "board": 0, "id": other}], "dx": 0, "dy": "1mm"})).unwrap();
        assert_eq!(r["tracks_added"], 0);
    }

    #[test]
    fn a_dragged_part_leaves_another_nets_track_under_its_pad() {
        let mut s = crate::session();
        let script: Value = serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap();
        s.run_script(&script).unwrap();
        let r1 = s.project.boards[0].components.iter().find(|c| c.designator == "R1").unwrap();
        let p = r1.footprint.items.iter().find_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(r1.placement.apply(p.at)) } else { None }).unwrap();
        let id = r1.id.0;
        let other = line(&mut s, 1, (p.x - 3 * MM, p.y - 3 * MM), (p.x, p.y), "OTHER");
        drag(&mut s, id, MM);
        assert_eq!(ends(&s, other).1, p);
    }
}
