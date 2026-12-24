//! What a drawn corner or a moved object lines up with, the same for boards and sheets: the edge
//! being drawn holds 45 degree steps, a corner lines up with the first one so shapes close square,
//! and centres, edges and equal gaps of nearby objects pull gently, each with the line that shows
//! what it lined up with. Pure geometry: nothing here edits.

use crate::sch_snap::snap;
use coppercraft_model::geom::{Coord, Point, Rect, pt};

/// The angles an edge being drawn keeps to, as Shift+Space steps through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    Eighths,
    Quarters,
    Any,
}

impl Hold {
    pub fn next(self) -> Hold {
        match self {
            Hold::Eighths => Hold::Quarters,
            Hold::Quarters => Hold::Any,
            Hold::Any => Hold::Eighths,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Hold::Eighths => "45 degree",
            Hold::Quarters => "90 degree",
            Hold::Any => "Any angle",
        }
    }

    /// The direction (-1, 0 or 1 in x and y) an edge along `d` is held to. None when it is free.
    fn along(self, d: Point) -> Option<(Coord, Coord)> {
        if self == Hold::Any || d == Point::ZERO {
            return None;
        }
        let (x, y) = (d.x.abs() as f64, d.y.abs() as f64);
        // Half way between two steps: 22.5 degrees.
        let flat = if self == Hold::Eighths { std::f64::consts::SQRT_2 - 1.0 } else { 1.0 };
        Some(if y <= x * flat {
            (d.x.signum(), 0)
        } else if x <= y * flat {
            (0, d.y.signum())
        } else {
            (d.x.signum(), d.y.signum())
        })
    }
}

/// A line that shows what something lined up with, or with `gap` one of the equal gaps and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guide {
    pub a: Point,
    pub b: Point,
    pub gap: Option<Coord>,
}

/// How things line up here.
#[derive(Debug, Clone, Copy)]
pub struct Rule<'a> {
    /// The boxes of the objects nearby. A box of no size is a point.
    pub near: &'a [Rect],
    /// How far a guide pulls from.
    pub reach: Coord,
    pub grid: Coord,
    /// Guides never take it off the grid (a sheet's pins and wires connect only there).
    pub on_grid: bool,
    /// Equal gaps are measured from centre to centre and not from edge to edge.
    pub pitch: bool,
}

/// The corner being drawn: the one before it and the first of the shape, when there are any.
#[derive(Debug, Clone, Copy, Default)]
pub struct Corner {
    pub last: Option<Point>,
    pub first: Option<Point>,
    pub hold: Hold,
}

/// x (0) or y (1) of a point.
fn get(p: Point, axis: usize) -> Coord {
    if axis == 0 { p.x } else { p.y }
}

/// The point `v` along `axis` and `w` across it.
fn put(axis: usize, v: Coord, w: Coord) -> Point {
    if axis == 0 { pt(v, w) } else { pt(w, v) }
}

/// A box's low edge, centre and high edge along `axis`.
fn stops(r: &Rect, axis: usize) -> [Coord; 3] {
    [get(r.min, axis), get(r.centre(), axis), get(r.max, axis)]
}

/// How far two boxes are apart along `axis` (0 when they overlap).
fn apart(a: &Rect, b: &Rect, axis: usize) -> Coord {
    (get(a.min, axis) - get(b.max, axis)).max(get(b.min, axis) - get(a.max, axis)).max(0)
}

impl Rule<'_> {
    /// Whether `v` is a place `on_grid` allows, for something that is on the grid at `from`.
    fn allowed(&self, v: Coord, from: Coord) -> bool {
        !self.on_grid || self.grid <= 1 || (v - from) % self.grid == 0
    }

    /// The stop nearest `v` along `axis` within reach, of the first corner before the objects;
    /// between two as near, the one of the object nearest `at`.
    fn stop(&self, axis: usize, v: Coord, from: Coord, first: Option<Point>, at: Point) -> Option<Coord> {
        let ok = |s: &Coord| (s - v).abs() <= self.reach && self.allowed(*s, from);
        let own = first.map(|f| get(f, axis)).filter(ok);
        let here = Rect::new(at, at);
        own.or_else(|| self.near.iter().flat_map(|r| stops(r, axis).map(|s| (s, r))).filter(|(s, _)| ok(s)).min_by_key(|(s, r)| ((s - v).abs(), apart(r, &here, 1 - axis))).map(|p| p.0))
    }

    /// The line at `v` along `axis` from the nearest object that has a stop there to `of`.
    fn line(&self, axis: usize, which: impl Fn(&Rect) -> bool, v: Coord, of: &Rect) -> Option<Guide> {
        let r = self.near.iter().filter(|r| which(r)).min_by_key(|r| apart(r, of, 1 - axis))?;
        let all = r.union(*of);
        Some(Guide { a: put(axis, v, get(all.min, 1 - axis)), b: put(axis, v, get(all.max, 1 - axis)), gap: None })
    }

    /// Where a corner drawn with the pointer at `raw` goes: on the held angle, lined up with the
    /// first corner or a nearby object, else on the grid.
    pub fn corner(&self, raw: Point, c: &Corner) -> (Point, Vec<Guide>) {
        let grid = snap(raw, self.grid);
        let first = c.first.filter(|f| c.last != Some(*f));
        let free = |axis: usize| self.stop(axis, get(raw, axis), get(grid, axis), first, raw);
        let held = c.last.and_then(|l| Some((l, c.hold.along(raw - l)?)));
        let at = match held {
            Some((l, (dx, 0))) if dx != 0 => pt(free(0).unwrap_or(grid.x), l.y),
            Some((l, (0, _))) => pt(l.x, free(1).unwrap_or(grid.y)),
            Some((l, (dx, dy))) => {
                // The pointer's own place on the diagonal, then the nearer of the stops it crosses.
                let d = ((raw.x - l.x) * dx + (raw.y - l.y) * dy) / 2;
                let on = l + pt(d * dx, d * dy);
                let mut cuts = [(0, dx), (1, dy)].into_iter().filter_map(|(axis, sign)| {
                    let v = self.stop(axis, get(on, axis), get(grid, axis), first, on)?;
                    Some((v - get(l, axis)) * sign)
                }).collect::<Vec<_>>();
                cuts.sort_by_key(|t| (t - d).abs());
                let t = cuts.into_iter().find(|t| *t > 0).unwrap_or((snap(on, self.grid).x - l.x) * dx);
                l + pt(t * dx, t * dy)
            }
            None => pt(free(0).unwrap_or(grid.x), free(1).unwrap_or(grid.y)),
        };
        let here = Rect::new(at, at);
        let mut guides = vec![];
        for axis in [0, 1] {
            // An edge held along this line shows it by itself.
            if held.is_some_and(|(l, _)| get(l, axis) == get(at, axis)) {
                continue;
            }
            let v = get(at, axis);
            match first.filter(|f| get(*f, axis) == v) {
                Some(f) => guides.push(Guide { a: f, b: at, gap: None }),
                None => guides.extend(self.line(axis, |r| stops(r, axis).contains(&v), v, &here)),
            }
        }
        guides.retain(|g| g.a != g.b);
        (at, guides)
    }

    /// The offset of the box `held` moved by the pointer's `by`, when the grid alone would move it
    /// by `grid_by`: lined up, or with equal gaps, on each axis that has something within reach.
    pub fn moved(&self, held: Rect, by: Point, grid_by: Point) -> (Point, Vec<Guide>) {
        let mut d = grid_by;
        for axis in [0, 1] {
            let at = shift(held, by);
            let from = get(grid_by, axis);
            let ok = |s: &Coord| s.abs() <= self.reach && self.allowed(get(by, axis) + s, from);
            // Centres with centres and edges with edges.
            let own = stops(&at, axis);
            let level = self.near.iter().flat_map(|r| {
                let s = stops(r, axis);
                [(s[1] - own[1], 0), (s[0] - own[0], 1), (s[2] - own[2], 1), (s[0] - own[2], 2), (s[2] - own[0], 2)].map(|(s, k)| (s, k, apart(r, &at, 1 - axis)))
            }).filter(|(s, _, _)| ok(s)).min_by_key(|(s, k, far)| (s.abs(), *k, *far)).map(|p| p.0);
            let even = self.gaps(axis, &at).into_iter().map(|g| g.0).filter(ok).min_by_key(|s| s.abs());
            let best = [level, even].into_iter().flatten().min_by_key(|s| s.abs());
            if let Some(s) = best {
                if axis == 0 { d.x = by.x + s } else { d.y = by.y + s }
            }
        }
        let at = shift(held, d);
        let mut guides = vec![];
        for axis in [0, 1] {
            guides.extend(self.level(axis, &at));
            if let Some((_, pairs)) = self.gaps(axis, &at).into_iter().find(|g| g.0 == 0) {
                guides.extend(pairs);
            }
        }
        (d, guides)
    }

    /// The lines at which `at` is level with something: its centre's, else those of its edges.
    fn level(&self, axis: usize, at: &Rect) -> Vec<Guide> {
        let own = stops(at, axis);
        if let Some(g) = self.line(axis, |r| stops(r, axis)[1] == own[1], own[1], at) {
            return vec![g];
        }
        let edge = |v: Coord| self.line(axis, |r| [get(r.min, axis), get(r.max, axis)].contains(&v), v, at);
        [edge(own[0]), edge(own[2])].into_iter().flatten().collect()
    }

    /// The moves along `axis` that give `at` equal gaps with the objects in its row, with the gaps
    /// as they are now: between the two beside it, or as far from one as that one is from the next.
    fn gaps(&self, axis: usize, at: &Rect) -> Vec<(Coord, [Guide; 2])> {
        let lo = |r: &Rect| if self.pitch { get(r.centre(), axis) } else { get(r.min, axis) };
        let hi = |r: &Rect| if self.pitch { get(r.centre(), axis) } else { get(r.max, axis) };
        let row = || self.near.iter().filter(|r| apart(r, at, 1 - axis) == 0 && get(r.max, axis) > get(r.min, axis));
        // The nearest one wholly before or after a box in the row.
        let before = |of: &Rect| row().filter(|r| get(r.max, axis) <= get(of.min, axis)).max_by_key(|r| get(r.max, axis)).copied();
        let after = |of: &Rect| row().filter(|r| get(r.min, axis) >= get(of.max, axis)).min_by_key(|r| get(r.min, axis)).copied();
        // Boxes a little over their neighbour still count: `at` is under the pointer.
        let slim = Rect::new(at.centre(), at.centre());
        let (l, r) = (before(&slim), after(&slim));
        let w = get(at.min, 1 - axis);
        let span = |a: Coord, b: Coord| Guide { a: put(axis, a, w), b: put(axis, b, w), gap: Some(b - a) };
        let mut out = vec![];
        if let (Some(l), Some(r)) = (l, r) {
            let (g, h) = (lo(at) - hi(&l), lo(&r) - hi(at));
            if g + h > 0 {
                out.push(((h - g) / 2, [span(hi(&l), lo(at)), span(hi(at), lo(&r))]));
            }
        }
        if let Some((l, ll)) = l.and_then(|l| Some((l, before(&l)?))) {
            let g = lo(&l) - hi(&ll);
            if g > 0 {
                out.push((hi(&l) + g - lo(at), [span(hi(&ll), lo(&l)), span(hi(&l), lo(at))]));
            }
        }
        if let Some((r, rr)) = r.and_then(|r| Some((r, after(&r)?))) {
            let g = lo(&rr) - hi(&r);
            if g > 0 {
                out.push((lo(&r) - g - hi(at), [span(hi(at), lo(&r)), span(hi(&r), lo(&rr))]));
            }
        }
        out
    }
}

fn shift(r: Rect, d: Point) -> Rect {
    Rect { min: r.min + d, max: r.max + d }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Coord = 100;

    fn rule(near: &[Rect]) -> Rule<'_> {
        Rule { near, reach: 60, grid: G, on_grid: false, pitch: false }
    }

    fn from(x: Coord, y: Coord, hold: Hold) -> Corner {
        Corner { last: Some(pt(x, y)), first: None, hold }
    }

    fn sq(x: Coord, y: Coord, half: Coord) -> Rect {
        Rect::new(pt(x - half, y - half), pt(x + half, y + half))
    }

    #[test]
    fn a_wobbly_edge_is_held_at_exact_steps() {
        let r = rule(&[]);
        for (raw, want) in [((5020, 340), (5000, 0)), ((-4980, -200), (-5000, 0)), ((130, 3010), (0, 3000)), ((3100, 2900), (3000, 3000)), ((3100, -2900), (3000, -3000)), ((-900, 1180), (-1000, 1000))] {
            assert_eq!(r.corner(pt(raw.0, raw.1), &from(0, 0, Hold::Eighths)).0, pt(want.0, want.1), "{raw:?}");
        }
        assert_eq!(r.corner(pt(3100, 2900), &from(0, 0, Hold::Quarters)).0, pt(3100, 0));
        assert_eq!(r.corner(pt(3120, 2910), &from(0, 0, Hold::Any)).0, pt(3100, 2900), "any angle is only on the grid");
        assert_eq!(r.corner(pt(3120, 2910), &Corner::default()).0, pt(3100, 2900), "the first corner too");
        // From a corner off the grid the edge stays straight.
        assert_eq!(r.corner(pt(5020, 40), &from(33, 7, Hold::Eighths)).0, pt(5000, 7));
        assert_eq!([Hold::Eighths, Hold::Quarters, Hold::Any].map(Hold::next), [Hold::Quarters, Hold::Any, Hold::Eighths]);
    }

    #[test]
    fn a_corner_lines_up_with_the_first_so_the_shape_closes_square() {
        let c = Corner { last: Some(pt(5000, 3000)), first: Some(pt(33, 7)), hold: Hold::Eighths };
        let (at, guides) = rule(&[]).corner(pt(5060, 40), &c);
        assert_eq!(at, pt(5000, 7));
        assert_eq!(guides, [Guide { a: pt(33, 7), b: pt(5000, 7), gap: None }]);
        // Down a diagonal, the same.
        let (at, _) = rule(&[]).corner(pt(2030, 20), &c);
        assert_eq!(at, pt(5000 - 2993, 7));
    }

    #[test]
    fn a_corner_lines_up_with_a_nearby_object_on_the_held_edge() {
        let near = [sq(4030, 2000, 200)];
        let (at, guides) = rule(&near).corner(pt(4000, 90), &from(0, 0, Hold::Eighths));
        assert_eq!(at, pt(4030, 0), "its centre, and the edge stays level");
        assert_eq!(guides, [Guide { a: pt(4030, 0), b: pt(4030, 2200), gap: None }]);
        assert_eq!(rule(&near).corner(pt(3850, 90), &from(0, 0, Hold::Eighths)).0, pt(3830, 0), "its edge");
        assert_eq!(rule(&near).corner(pt(3650, 90), &from(0, 0, Hold::Eighths)).0, pt(3700, 0), "nothing within reach");
        let sheet = Rule { on_grid: true, ..rule(&near) };
        assert_eq!(sheet.corner(pt(4000, 90), &from(0, 0, Hold::Eighths)).0, pt(4000, 0), "never off the grid");
    }

    #[test]
    fn a_moved_box_lines_up_by_centre_and_by_edge() {
        let near = [sq(1030, 5000, 200)];
        let (d, guides) = rule(&near).moved(sq(0, 0, 100), pt(1000, 0), pt(1000, 0));
        assert_eq!(d, pt(1030, 0), "centres");
        assert_eq!(guides, [Guide { a: pt(1030, -100), b: pt(1030, 5200), gap: None }]);
        let (d, guides) = rule(&near).moved(sq(0, 0, 100), pt(920, 0), pt(900, 0));
        assert_eq!(d, pt(930, 0), "left edges");
        assert_eq!(guides.len(), 1);
        let (d, guides) = rule(&near).moved(sq(0, 0, 100), pt(5010, 0), pt(5000, 0));
        assert!(d == pt(5000, 0) && guides.is_empty(), "far from it, on the grid");
        let on = Rule { on_grid: true, ..rule(&near) };
        assert_eq!(on.moved(sq(0, 0, 100), pt(1000, 0), pt(1000, 0)).0, pt(1000, 0), "never off the grid");
    }

    #[test]
    fn equal_gaps_are_found_beside_and_between() {
        let near = [sq(0, 0, 200), sq(1030, 0, 200)];
        // As far from the second as the second is from the first.
        let (d, guides) = rule(&near).moved(sq(0, 0, 150), pt(2000, 3), pt(2000, 0));
        assert_eq!(d, pt(1230 + 630 + 150, 0));
        let gaps: Vec<_> = guides.iter().filter_map(|g| g.gap).collect();
        assert_eq!(gaps, [630, 630]);
        // Half way between two.
        let near = [sq(0, 0, 200), sq(3010, 0, 200)];
        let (d, guides) = rule(&near).moved(sq(0, 0, 100), pt(1480, 0), pt(1500, 0));
        assert_eq!(d, pt(1505, 0));
        assert_eq!(guides.iter().filter(|g| g.gap == Some(1205)).count(), 2);
        // On a sheet the distance is from middle to middle.
        let near = [sq(0, 0, 200), sq(800, 0, 200)];
        let (d, guides) = Rule { on_grid: true, pitch: true, ..rule(&near) }.moved(sq(0, 0, 200), pt(1590, 0), pt(1600, 0));
        assert_eq!(d, pt(1600, 0));
        assert_eq!(guides.iter().filter(|g| g.gap == Some(800)).count(), 2);
    }
}
