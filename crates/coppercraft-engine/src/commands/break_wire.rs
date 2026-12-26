//! Edit > Break Wire: cut a piece out of a wire or bus. The cut is planned by functions the
//! command and the app's preview share, so the preview shows exactly what a click does.

use super::{Len, P, sheet_mut};
use crate::{Command, Error, Session, params};
use coppercraft_model::geom::{Coord, Point, distance_to_segment, mil, pt};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&EDIT_BREAK_WIRE]
}

/// A planned cut: the item's index on the sheet, its segment `k` (points k-1 to k), and how far
/// along that segment the cut starts and ends.
pub type WireCut = (usize, usize, f64, f64);

/// The piece Break Wire takes out of the wire (or bus) nearest `at` on `sheet`, within 10 mil.
/// `gap` None takes the whole segment; a gap is centred on `at` and shrinks to the segment.
pub fn wire_cut(sheet: &sch::Sheet, at: Point, gap: Option<Coord>) -> Option<WireCut> {
    let mut best: Option<(f64, usize, usize)> = None;
    for (ii, it) in sheet.items.iter().enumerate() {
        let (sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. }) = &it.kind else { continue };
        for k in 1..points.len() {
            let d = distance_to_segment(at, points[k - 1], points[k]);
            if d <= mil(10.0) as f64 && best.is_none_or(|b| d < b.0) {
                best = Some((d, ii, k));
            }
        }
    }
    let (_, ii, k) = best?;
    let (sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. }) = &sheet.items[ii].kind else { return None };
    let (p, q) = (points[k - 1], points[k]);
    let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
    let len = dx.hypot(dy);
    let Some(gap) = gap else { return Some((ii, k, 0.0, len)) };
    // Project `at` onto the segment, then step half the gap each way.
    let t = (((at.x - p.x) as f64 * dx + (at.y - p.y) as f64 * dy) / len.max(1.0)).clamp(0.0, len);
    let gap = (gap.max(0) as f64).min(len);
    let t = t.clamp(gap / 2.0, len - gap / 2.0);
    Some((ii, k, t - gap / 2.0, t + gap / 2.0))
}

/// What a new end `e` of a cut wire would join that the wire did not join before, named for the
/// refusal (`R1.2`, `a crossing wire`). Follows the compiler's rules: labels, ports and entries
/// already name the wire wherever they touch it and a wire junction already joins all that passes
/// through it, but a pin joins only a wire end or corner (so one at a `corner` is joined already),
/// and a wire end joins any wire it lies on, where a corner did not.
pub fn cut_contacts(sheet: &sch::Sheet, ii: usize, e: Point, corner: bool) -> Vec<String> {
    let bus = matches!(sheet.items[ii].kind, sch::Kind::Bus { .. });
    if !bus && sheet.items.iter().any(|it| matches!(it.kind, sch::Kind::Junction { at, .. } if at == e)) {
        return vec![];
    }
    let on = |p: Point, a: Point, b: Point| distance_to_segment(p, a, b) < 1.0;
    let mut out = vec![];
    for (jj, it) in sheet.items.iter().enumerate() {
        match &it.kind {
            sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } if jj != ii && bus == matches!(it.kind, sch::Kind::Bus { .. }) => {
                if points.first() != Some(&e) && points.last() != Some(&e) && points.windows(2).any(|w| on(e, w[0], w[1])) {
                    out.push(format!("a crossing {}", if bus { "bus" } else { "wire" }));
                }
            }
            sch::Kind::Component(c) if !bus && !corner => out.extend(c.symbol.pins.iter().filter(|p| (p.part == 0 || p.part == c.part) && c.placement.apply(p.hot()) == e).map(|p| format!("{}.{}", c.designator, p.number))),
            _ => {}
        }
    }
    out.dedup();
    out
}

/// The two pieces Break Wire leaves of a wire's `points` when it takes out `t0..t1` of segment
/// `k`; a piece with no length is empty.
pub fn cut_pieces(points: &[Point], k: usize, t0: f64, t1: f64) -> [Vec<Point>; 2] {
    let len = ((points[k].x - points[k - 1].x) as f64).hypot((points[k].y - points[k - 1].y) as f64);
    let mut first: Vec<Point> = points[..k].to_vec();
    let mut second: Vec<Point> = points[k..].to_vec();
    if t0 > 0.0 { first.push(wire_point(points, k, t0)) }
    if t1 < len { second.insert(0, wire_point(points, k, t1)) }
    [first, second].map(|v| if v.len() >= 2 && v.windows(2).any(|w| w[0] != w[1]) { v } else { vec![] })
}

/// The new end each piece of a cut leaves (the first piece's last point, the second's first),
/// and whether it was a corner of the wire before; None where the piece goes.
pub fn cut_ends(points: &[Point], pieces: &[Vec<Point>; 2]) -> [Option<(Point, bool)>; 2] {
    [pieces[0].last(), pieces[1].first()].map(|e| e.map(|&e| (e, points.contains(&e))))
}

/// The point `t` along segment `k` of a wire's `points`.
pub fn wire_point(points: &[Point], k: usize, t: f64) -> Point {
    let (p, q) = (points[k - 1], points[k]);
    let len = ((q.x - p.x) as f64).hypot((q.y - p.y) as f64).max(1.0);
    pt(p.x + ((q.x - p.x) as f64 * t / len).round() as i64, p.y + ((q.y - p.y) as f64 * t / len).round() as i64)
}

/// Put `pieces` in the place of wire or bus `ii` of sheet `sheet`, drawn as it was, and return the
/// ids of those with a length. The first of them keeps the wire's id.
pub(super) fn leave_pieces(s: &mut Session, sheet: usize, ii: usize, pieces: [Vec<Point>; 2]) -> Vec<u64> {
    let old = s.project.sheets[sheet].items.remove(ii);
    let mut ids = vec![];
    for left in pieces.into_iter().filter(|p| !p.is_empty()) {
        let id = if ids.is_empty() { old.id } else { s.project.new_id() };
        let mut item = sch::Item { id, origin: None, style: old.style, kind: old.kind.clone() };
        if let sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } = &mut item.kind { *points = left }
        s.project.sheets[sheet].items.insert(ii + ids.len(), item.into());
        ids.push(id.0);
    }
    if ids.is_empty() {
        s.selection.retain(|x| *x != crate::Sel::Sheet { sheet, id: old.id.0 });
    }
    ids
}

cmd!(EDIT_BREAK_WIRE, "edit.break_wire", "Break Wire", "Cut the wire (or bus) under `at` on `sheet` in two. With `gap` (a length) a piece that long centred on `at` is taken out, leaving two separate wires; a gap longer than the segment takes the whole segment. `segment: true` takes out the whole segment under `at` (a one-segment wire is deleted). With neither the wire is just split there, so each half can be moved or deleted on its own. A cut that would leave a new end on a pin or a crossing wire (with no junction) is refused, as that end would join them. The result has the ids of the wires left.", edits: true,
    example: json!({"sheet": 0, "at": ["1250mil", "1000mil"], "gap": "100mil"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: P, gap: Option<Len>, #[serde(default)] segment: bool }
        let a: A = params("edit.break_wire", v)?;
        let at = a.at.pt();
        let gap = if a.segment { None } else { Some(a.gap.map_or(0, |l| l.0)) };
        let sh = sheet_mut(s, a.sheet)?;
        let Some((ii, k, t0, t1)) = wire_cut(sh, at, gap) else { return Err(Error::Refused(format!("no wire at ({:.0} mil, {:.0} mil) on sheet {}; give `at` a point on a wire", at.x as f64 / 25400.0, at.y as f64 / 25400.0, a.sheet))) };
        let (sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. }) = &sh.items[ii].kind else { unreachable!() };
        let pieces = cut_pieces(points, k, t0, t1);
        if pieces.iter().all(Vec::is_empty) && !a.segment {
            return Err(Error::Refused("the gap takes the whole wire; delete the wire instead (or give segment: true)".into()));
        }
        let hit: Vec<String> = cut_ends(points, &pieces).into_iter().flatten().flat_map(|(e, corner)| cut_contacts(sh, ii, e, corner)).collect();
        if !hit.is_empty() {
            return Err(Error::Refused(format!("the cut would end the wire on {}, joining it there; move the cut or change the gap", hit.join(" and "))));
        }
        Ok(json!({"ids": leave_pieces(s, a.sheet, ii, pieces)}))
    });
