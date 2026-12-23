//! Where things turn: the middle of a part's body and pins or pads (or of a whole selection),
//! moved to the nearest point that keeps pins on the grid. Rotate, the drag and place tools and
//! the paste in the hand all turn about this one point, so four quarter turns come back exactly.

use super::edit2::{Clip, kind_box};
use super::{anchor, reflect, transform};
use crate::sch_snap::{item_points, on_grid, symbol_box};
use crate::{Error, Result, Sel, Session, params};
use coppercraft_model::geom::{Coord, Placement, Point, Rect, pt};
use coppercraft_model::{Id, pcb, sch};
use serde_json::Value;
use std::cmp::Ordering;

/// The snap grid a sheet is turned on when the caller does not say: 25 mil.
pub(super) const SHEET_GRID: Coord = 635_000;

/// What a turn has to know of an object: its box, its electrical points (which stay on the grid)
/// and a point of its own that turns with it.
type Extent = (Rect, Vec<Point>, Point);

fn sheet_item(i: &sch::Item) -> Extent {
    let hot: Vec<Point> = item_points(i).into_iter().map(|p| p.0).collect();
    let at = super::sch_anchor(i);
    match &i.kind {
        sch::Kind::Component(c) => (symbol_box(&c.symbol, c.part, &c.placement), hot, at),
        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => (points.iter().copied().collect(), points.clone(), at),
        sch::Kind::BusEntry { a, b } => (Rect::new(*a, *b), vec![*a, *b], at),
        sch::Kind::Shape(s) => (s.bbox(), hot, at),
        sch::Kind::TextFrame(sch::TextFrame { a, b, .. }) | sch::Kind::Image(sch::Image { a, b, .. }) | sch::Kind::CompileMask { a, b } => (Rect::new(*a, *b), hot, at),
        sch::Kind::Blanket(b) => (b.points.iter().copied().collect(), hot, at),
        // The rest (labels, ports, sheet symbols) keep their shape or hang off one point: that point moves.
        _ => (Rect::new(at, at), vec![at], at),
    }
}

/// The pads and body of a footprint placed at `pl`: its text and silkscreen do not count, so a
/// pin 1 mark or a long value does not pull the middle off the part.
pub fn footprint_box(fp: &pcb::Footprint, pl: &Placement) -> Rect {
    let of = |silk: bool| fp.items.iter().fold(Rect::EMPTY, |r, i| r.union(match &i.kind {
        pcb::Kind::Text(_) => Rect::EMPTY,
        pcb::Kind::Pad(p) => coppercraft_parts::tidy::pad_rect(p),
        pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } | pcb::Kind::Fill { layer, .. } | pcb::Kind::Region { layer, .. } if !silk && matches!(layer, pcb::Layer::TopOverlay | pcb::Layer::BottomOverlay) => Rect::EMPTY,
        k => kind_box(k),
    }));
    let r = Some(of(false)).filter(|r| !r.is_empty()).unwrap_or_else(|| of(true));
    if r.is_empty() { Rect::new(pl.at, pl.at) } else { coppercraft_parts::label::world_rect(pl, r) }
}

fn extent_of(s: &Session, sel: Sel) -> Option<Extent> {
    match sel {
        Sel::Sheet { sheet, id } => s.project.sheets.get(sheet)?.items.iter().find(|i| i.id == Id(id)).map(|i| sheet_item(i)),
        Sel::Board { board, id } => {
            let b = s.project.boards.get(board)?;
            let at = anchor(s, sel)?;
            if let Some(c) = b.components.iter().find(|c| c.id == Id(id)) {
                return Some((footprint_box(&c.footprint, &c.placement.xf()), vec![], at));
            }
            let kind = &b.items.iter().find(|i| i.id == Id(id))?.kind;
            Some((kind_box(kind), vec![], if let pcb::Kind::Region { polygon, .. } = kind { *polygon.outline.first()? } else { at }))
        }
        Sel::Part { board, id, item } => {
            let r = kind_box(&super::part_kind(s, board, id, item).ok()?);
            Some((r, vec![], anchor(s, sel).unwrap_or(r.min)))
        }
    }
}

/// The point `items` (all on one sheet or board) turn about: the middle of their bodies and pins
/// or pads, moved to the nearest point about which a quarter turn (or with `flip` a mirror) keeps
/// pins that are on `grid` on it. That is a grid point or the middle of a grid square.
pub fn turn_point(s: &Session, items: &[Sel], grid: Coord, flip: bool) -> Option<Point> {
    let all: Vec<Extent> = items.iter().filter_map(|&i| extent_of(s, i)).collect();
    let r = all.iter().fold(Rect::EMPTY, |r, e| r.union(e.0));
    if r.is_empty() {
        return None;
    }
    let hot: Vec<Point> = all.iter().flat_map(|e| e.1.iter().copied()).collect();
    let own = all.iter().map(|e| e.2);
    // Graphics that are off the grid have nothing to keep on it: they turn about their very middle.
    let sheet = matches!(items.first(), Some(Sel::Sheet { .. }));
    let grid = if sheet && (!hot.is_empty() || own.clone().any(|p| on_grid(p, grid))) { grid } else { 1 };
    let base = if hot.is_empty() || hot.iter().any(|p| on_grid(*p, grid)) { Point::ZERO } else { hot[0] };
    let refs: Vec<Point> = hot.into_iter().chain(own).collect();
    Some(pivot(r.min + r.max, base, &refs, grid, flip))
}

/// The allowed turning point nearest the middle, given as twice the middle so it is exact. Of
/// points equally near, the one nearest the first of `refs` wins: that choice turns with the
/// objects, so the next turn finds the same point again.
fn pivot(twice: Point, base: Point, refs: &[Point], grid: Coord, flip: bool) -> Point {
    let g = grid.max(1);
    let half = g % 2 == 0;
    let step = if half { g / 2 } else { g };
    let (i, j) = ((twice.x - 2 * base.x).div_euclid(2 * step), (twice.y - 2 * base.y).div_euclid(2 * step));
    let far = |c: Point, to: Point| {
        let (x, y) = (i128::from(2 * c.x - to.x), i128::from(2 * c.y - to.y));
        x * x + y * y
    };
    let side = |c: Point, r: Point| {
        let (u, v) = (pt(2 * c.x, 2 * c.y) - twice, pt(2 * r.x, 2 * r.y) - twice);
        (i128::from(u.x) * i128::from(v.y) - i128::from(u.y) * i128::from(v.x)).signum()
    };
    (-1..=2)
        .flat_map(|x| (-1..=2).map(move |y| (i + x, j + y)))
        .filter(|(x, y)| flip || !half || (x + y) % 2 == 0)
        .map(|(x, y)| base + pt(x * step, y * step))
        .min_by(|a, b| {
            far(*a, twice).cmp(&far(*b, twice)).then_with(|| {
                refs.iter().map(|r| far(*a, pt(2 * r.x, 2 * r.y)).cmp(&far(*b, pt(2 * r.x, 2 * r.y))).then(side(*a, *r).cmp(&side(*b, *r)))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
            })
        })
        .unwrap_or(base)
}

/// Where the origin of a footprint being placed at `cursor` goes once turned: it is held by the
/// same point of its body it had before the turn, so it turns about its middle under the cursor.
pub fn footprint_origin(fp: &pcb::Footprint, rotation: f64, mirror: bool, cursor: Point) -> Point {
    let mid = |rotation| {
        let r = footprint_box(fp, &Placement { at: Point::ZERO, rotation, mirror });
        r.min + r.max
    };
    let d = mid(0.0) - mid(rotation);
    cursor + pt(d.x / 2, d.y / 2)
}

/// Turn a clipboard from `edit.copy` by `angle` degrees, or flip it (`mirror` "x" swaps left and
/// right, "y" top and bottom), about the middle of what it holds. Nothing in the design changes.
pub fn turn_clip(clip: &Value, angle: f64, mirror: Option<&str>, grid: Coord) -> Result<Value> {
    let mut clip: Clip = params("edit.paste", clip.clone())?;
    let mut s = crate::session_with(Default::default());
    let mut items = vec![];
    if clip.kind == "sheet" {
        items.extend(clip.sheet_items.iter().map(|i| Sel::Sheet { sheet: 0, id: i.id.0 }));
        s.project.sheets = vec![sch::Sheet { items: std::mem::take(&mut clip.sheet_items).into_iter().map(Into::into).collect(), ..Default::default() }.into()];
    } else {
        items.extend(clip.board_items.iter().map(|i| i.id).chain(clip.components.iter().map(|c| c.id)).map(|id| Sel::Board { board: 0, id: id.0 }));
        s.project.boards = vec![pcb::Board {
            items: std::mem::take(&mut clip.board_items).into_iter().map(Into::into).collect(),
            components: std::mem::take(&mut clip.components).into_iter().map(Into::into).collect(),
            ..Default::default()
        }.into()];
    }
    let c = turn_point(&s, &items, grid, mirror.is_some()).ok_or_else(|| Error::Refused("the clipboard is empty: copy something first".into()))?;
    for &sel in &items {
        match mirror {
            Some(axis) => reflect(&mut s, sel, &|p| if axis == "x" { pt(2 * c.x - p.x, p.y) } else { pt(p.x, 2 * c.y - p.y) }, axis == "x")?,
            None => transform(&mut s, sel, &|p| (p - c).rotated(angle) + c, angle)?,
        }
    }
    if let Some(sheet) = s.project.sheets.first() {
        clip.sheet_items = sheet.items.iter().map(|i| (**i).clone()).collect();
    }
    if let Some(b) = s.project.boards.first() {
        clip.board_items = b.items.iter().map(|i| (**i).clone()).collect();
        clip.components = b.components.iter().map(|c| (**c).clone()).collect();
    }
    serde_json::to_value(clip).map_err(|e| Error::Refused(format!("the clipboard could not be turned: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sch_snap::off_grid_pins;
    use serde_json::json;

    const G: Coord = 2_540_000;

    fn place(s: &mut Session, sheet: bool, part: &str, at: Point) -> Sel {
        let (cmd, doc) = if sheet { ("sch.place.part", "sheet") } else { ("pcb.place.footprint", "board") };
        let id = s.run(cmd, json!({doc: 0, "part": part, "at": [at.x, at.y]})).unwrap()["id"].as_u64().unwrap();
        if sheet { Sel::Sheet { sheet: 0, id } } else { Sel::Board { board: 0, id } }
    }

    /// A session with a sheet and a board, and a mix of parts whose origins are not their middles.
    fn design(sheet: bool) -> (Session, Vec<Sel>) {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.project.boards.push(pcb::Board::default().into());
        let ids = s.library.parts.iter().filter(|p| !p.symbol.pins.is_empty() && !p.footprint.items.is_empty()).map(|p| p.id.clone()).step_by(7).take(12).collect::<Vec<_>>();
        assert!(ids.len() > 5);
        let items = ids.iter().enumerate().map(|(i, p)| place(&mut s, sheet, p, pt(G * (10 + 20 * i as Coord), G * (10 + 3 * i as Coord)))).collect();
        (s, items)
    }

    fn middle(s: &Session, items: &[Sel]) -> Point {
        let r = items.iter().filter_map(|&i| extent_of(s, i)).fold(Rect::EMPTY, |r, e| r.union(e.0));
        r.min + r.max
    }

    #[test]
    fn a_turn_keeps_the_middle_in_place_and_four_bring_everything_back() {
        for sheet in [true, false] {
            let (mut s, items) = design(sheet);
            for sel in items.iter().map(std::slice::from_ref).chain([&items[..]]) {
                let (before, mid) = (s.project.clone(), middle(&s, sel));
                for turn in 1..=4 {
                    s.run("edit.rotate", json!({"items": sel})).unwrap();
                    let d = middle(&s, sel) - mid;
                    // On a sheet the turning point is within half a 25 mil grid square of the middle.
                    let most = if sheet { SHEET_GRID } else { 1 };
                    assert!(d.x.abs() <= 2 * most && d.y.abs() <= 2 * most, "sheet {sheet} {sel:?} turn {turn}: the middle moved {d:?}");
                    assert!(!sheet || off_grid_pins(&s.project.sheets[0], SHEET_GRID).is_empty(), "{sel:?} turn {turn}");
                }
                assert!(s.project.sheets == before.sheets && s.project.boards == before.boards, "sheet {sheet} {sel:?}: four turns come back exactly");
            }
        }
    }

    #[test]
    fn labels_and_silkscreen_do_not_move_the_middle() {
        let mut s = design(false).0;
        let sel = place(&mut s, false, "RES-0603", pt(G, G));
        let was = turn_point(&s, &[sel], 1, false);
        let mark = pcb::Kind::Track { layer: pcb::Layer::TopOverlay, a: pt(5 * G, 5 * G), b: pt(6 * G, 5 * G), width: 100_000 };
        let c = s.project.boards[0].components.last().unwrap();
        let mut c = (**c).clone();
        c.footprint.items.push(pcb::Item { id: Id(999_999), origin: None, net: None, kind: mark });
        *s.project.boards[0].components.last_mut().unwrap() = c.into();
        assert_eq!(turn_point(&s, &[sel], 1, false), was);
    }

    #[test]
    fn a_turned_clipboard_pastes_turned_about_its_middle() {
        for sheet in [true, false] {
            let (mut s, items) = design(sheet);
            let clip = s.run("edit.copy", json!({"items": items})).unwrap()["clipboard"].clone();
            let mut turned = clip.clone();
            for _ in 0..4 {
                turned = turn_clip(&turned, 90.0, None, SHEET_GRID).unwrap();
            }
            assert_eq!(turned, clip, "four turns bring the copy back");
            let once = turn_clip(&clip, 90.0, None, SHEET_GRID).unwrap();
            s.run("edit.paste", json!({"clipboard": once, "at": [once["at"]["x"], once["at"]["y"]]})).unwrap();
            let pasted = s.selection.clone();
            s.run("edit.rotate", json!({"items": items})).unwrap();
            assert_eq!(middle(&s, &pasted), middle(&s, &items), "sheet {sheet}: the same as turning the originals");
        }
        assert!(turn_clip(&json!({"kind": "sheet", "at": [0, 0]}), 90.0, None, 1).is_err());
    }

    #[test]
    fn a_board_part_in_the_clipboard_refuses_a_mirror() {
        let (mut s, items) = design(false);
        let clip = s.run("edit.copy", json!({"items": items})).unwrap()["clipboard"].clone();
        assert!(turn_clip(&clip, 0.0, Some("x"), 1).unwrap_err().to_string().contains("cannot be mirrored"));
    }

    #[test]
    fn a_footprint_being_placed_turns_about_its_middle() {
        let s = crate::session();
        for p in s.library.parts.iter().filter(|p| !p.footprint.items.is_empty()) {
            let mid = |rotation| {
                let at = footprint_origin(&p.footprint, rotation, false, pt(G, G));
                let r = footprint_box(&p.footprint, &Placement { at, rotation, mirror: false });
                r.min + r.max
            };
            for r in [90.0, 180.0, 270.0] {
                let d = mid(r) - mid(0.0);
                assert!(d.x.abs() <= 1 && d.y.abs() <= 1, "{} at {r}: {d:?}", p.id);
            }
        }
    }
}
