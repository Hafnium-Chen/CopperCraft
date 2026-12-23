//! Edit > Align: Align To Grid, Move All Components Origin To Grid and Position Component Text.
//! Align and Distribute themselves are `edit.align` (edit2.rs).

use super::{Len, Targets, anchor, board_mut, targets, transform};
use crate::{Command, Error, Sel, Session, params};
use coppercraft_model::geom::{Coord, Placement, Point, Rect, pt};
use coppercraft_model::part_text;
use coppercraft_model::pcb::{self, Layer};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&EDIT_ALIGN_TO_GRID, &EDIT_ORIGINS_TO_GRID, &EDIT_POSITION_TEXT]
}

fn snap(p: Point, g: Coord) -> Point {
    let r = |v: Coord| (v as f64 / g as f64).round() as Coord * g;
    pt(r(p.x), r(p.y))
}

fn grid(g: Option<Len>) -> crate::Result<Coord> {
    let g = g.map_or(coppercraft_model::geom::mm(0.25), |g| g.0);
    if g <= 0 {
        return Err(Error::Refused("grid must be more than 0 (for example \"0.25mm\" or \"5mil\")".into()));
    }
    Ok(g)
}

/// Move each object by the step that puts its anchor (a part's origin, a via's centre, a track's
/// first end) on the grid. Locked parts are left where they are.
fn to_grid(s: &mut Session, items: &[Sel], g: Coord) -> crate::Result<(usize, Vec<String>)> {
    let (mut moved, mut locked) = (0, vec![]);
    for &sel in items {
        if let Sel::Board { board, id } = sel
            && let Some(c) = s.project.boards.get(board).and_then(|b| b.components.iter().find(|c| c.id.0 == id))
            && c.locked
        {
            locked.push(c.designator.clone());
            continue;
        }
        if let Some(name) = super::drag::locked_part(s, sel) {
            locked.push(name);
            continue;
        }
        let Some(at) = anchor(s, sel) else { continue };
        let d = snap(at, g) - at;
        if d != Point::ZERO {
            transform(s, sel, &|p| p + d, 0.0)?;
            moved += 1;
        }
    }
    Ok((moved, locked))
}

cmd!(EDIT_ALIGN_TO_GRID, "edit.align.align_to_grid", "Align To Grid", "Move `items` (or the selection) onto the `grid` (default 0.25 mm): each part's origin, via, pad or text anchor, or a track's first end, goes to the nearest grid point and the rest of the object follows. Locked parts stay put.", edits: true,
    example: json!({"grid": "0.5mm"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(flatten)] t: Targets, grid: Option<Len> }
        let a: A = params("edit.align.align_to_grid", v)?;
        let g = grid(a.grid)?;
        let items = targets(s, a.t)?;
        let (moved, locked) = to_grid(s, &items, g)?;
        Ok(json!({"moved": moved, "locked": locked}))
    });

cmd!(EDIT_ORIGINS_TO_GRID, "edit.align.move_all_components_origin_to_grid", "Move All Components Origin To Grid", "Put the origin of every part on the board onto the `grid` (default 0.25 mm), so later moves stay on grid. Locked parts stay put.", edits: true,
    example: json!({"board": 0, "grid": "0.5mm"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, grid: Option<Len> }
        let a: A = params("edit.align.move_all_components_origin_to_grid", v)?;
        let g = grid(a.grid)?;
        let items: Vec<Sel> = board_mut(s, a.board)?.components.iter().map(|c| Sel::Board { board: a.board, id: c.id.0 }).collect();
        let (moved, locked) = to_grid(s, &items, g)?;
        Ok(json!({"moved": moved, "locked": locked}))
    });

/// Where a text goes around its part, as a column (-1 left, 0 centre, 1 right) and a row (-1 below, 0 middle, 1 above).
fn position(name: &str) -> Option<(i8, i8)> {
    Some(match name.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
        "topleft" => (-1, 1),
        "top" | "topcenter" | "topcentre" => (0, 1),
        "topright" => (1, 1),
        "left" | "centerleft" | "centreleft" => (-1, 0),
        "center" | "centre" => (0, 0),
        "right" | "centerright" | "centreright" => (1, 0),
        "bottomleft" => (-1, -1),
        "bottom" | "bottomcenter" | "bottomcentre" => (0, -1),
        "bottomright" => (1, -1),
        _ => return None,
    })
}

fn world_rect(pl: &Placement, r: Rect) -> Rect {
    [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].into_iter().map(|p| pl.apply(p)).collect()
}

/// The part's box on the board: its courtyard, else its pads.
fn part_box(c: &pcb::Component) -> Rect {
    let mut r = Rect::EMPTY;
    for i in &c.footprint.items {
        if let pcb::Kind::Track { layer, a, b, .. } = &i.kind
            && layer.is_courtyard()
        {
            r.add(*a);
            r.add(*b);
        }
    }
    if r.is_empty() {
        for i in &c.footprint.items {
            if let pcb::Kind::Pad(p) = &i.kind {
                r = r.union(coppercraft_parts::tidy::pad_rect(p));
            }
        }
    }
    if r.is_empty() { Rect::new(Point::ZERO, Point::ZERO) } else { world_rect(&c.placement.xf(), r) }
}

/// A part's box for Align and Distribute, as Altium uses: every primitive of its footprint
/// (pads, silk, courtyard, body outlines) but not its designator or comment text, on the board.
pub(super) fn body_box(c: &pcb::Component) -> Rect {
    let pl = &c.placement.xf();
    let mut r = Rect::EMPTY;
    for i in &c.footprint.items {
        r = r.union(match &i.kind {
            pcb::Kind::Track { a, b, width, .. } => Rect::new(pl.apply(*a), pl.apply(*b)).inflate(width / 2),
            pcb::Kind::Arc { arc, width, .. } => world_rect(pl, arc.bbox()).inflate(width / 2),
            pcb::Kind::Pad(p) => world_rect(pl, coppercraft_parts::tidy::pad_rect(p)),
            pcb::Kind::Via(v) => Rect::new(pl.apply(v.at), pl.apply(v.at)).inflate(v.diameter / 2),
            pcb::Kind::Fill { a, b, angle, .. } => coppercraft_model::outline::fill_ring(*a, *b, *angle).into_iter().map(|p| pl.apply(p)).collect(),
            pcb::Kind::Region { polygon, .. } => world_rect(pl, polygon.bbox()),
            pcb::Kind::Pour(p) => world_rect(pl, p.outline.iter().copied().collect()),
            pcb::Kind::Text(_) => Rect::EMPTY,
            pcb::Kind::Dimension(d) => world_rect(pl, d.bbox()),
        });
    }
    if r.is_empty() { Rect::new(pl.at, pl.at) } else { r }
}

/// The box free board text covers, from the strokes the Gerber plots.
pub(super) fn board_text_box(t: &pcb::Text) -> Rect {
    let r: Rect = coppercraft_gerber::font::board_text(t).into_iter().flat_map(|(a, b)| [a, b]).collect();
    if r.is_empty() { Rect::new(t.at, t.at) } else { r.inflate(t.stroke / 2) }
}

/// The box a footprint text covers on the board, as the Gerber plots it.
fn text_box(pl: &Placement, t: &pcb::Text, shown: &str) -> Rect {
    let r: Rect = coppercraft_gerber::font::strokes_spaced(shown, t.height, t.mirror, t.font.altium_spacing()).into_iter().flat_map(|(a, b)| [a, b]).map(|p| pl.apply(t.at + p.rotated(t.angle))).collect();
    if r.is_empty() { Rect::new(pl.apply(t.at), pl.apply(t.at)) } else { r }
}

/// Put one of a part's texts at `cell` around its box, reading left to right on the board.
/// Returns false when the part has no such text.
pub(super) fn place_text(c: &mut pcb::Component, comment: bool, cell: (i8, i8), gap: Coord) -> bool {
    let value = coppercraft_model::param(&c.params, "Value").or_else(|| coppercraft_model::param(&c.params, "Comment")).unwrap_or("").to_string();
    let shown = if comment { value.clone() } else { c.designator.clone() };
    let (pl, bx, designator) = (c.placement.xf(), part_box(c), c.designator.clone());
    let Some(item) = c.footprint.items.iter_mut().find(|i| match &i.kind {
        pcb::Kind::Text(t) if matches!(t.layer, Layer::TopOverlay | Layer::BottomOverlay) => {
            if comment { (!value.is_empty() && t.text == value) || t.text == ".Comment" } else { t.text == designator || t.text == ".Designator" }
        }
        _ => false,
    }) else {
        return false;
    };
    let pcb::Kind::Text(t) = &mut item.kind else { return false };
    // Upright on the board (the world angle 0 taken back into the footprint frame, as pcb.text.move does).
    let d = -pl.rotation;
    t.angle = (if pl.mirror { -d } else { d }).rem_euclid(360.0);
    let tb = text_box(&pl, t, &shown);
    let (w, h) = (tb.max.x - tb.min.x, tb.max.y - tb.min.y);
    let x = match cell.0 {
        -1 if cell.1 == 0 => bx.min.x - gap - w,
        -1 => bx.min.x,
        1 if cell.1 == 0 => bx.max.x + gap,
        1 => bx.max.x - w,
        _ => (bx.min.x + bx.max.x - w) / 2,
    };
    let y = match cell.1 {
        1 => bx.max.y + gap,
        -1 => bx.min.y - gap - h,
        _ => (bx.min.y + bx.max.y - h) / 2,
    };
    let shift = pt(x, y) - tb.min;
    t.at = pl.unapply(pl.apply(t.at) + shift);
    true
}

cmd!(EDIT_POSITION_TEXT, "edit.align.position_component_text", "Position Component Text", "Move the designator and/or comment of `designators` (or the selected parts, or every part) to a spot around each part's courtyard: `designator` and `comment` each take top-left, top, top-right, left, center, right, bottom-left, bottom or bottom-right (leave one out to keep it where it is). The text turns to read left to right, `gap` (default 0.15 mm) clear of the courtyard. Text placed by hand stays put unless its part is named or selected.", edits: true,
    example: json!({"board": 0, "designator": "top", "comment": "bottom"}),
    run: |s, v| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct A { #[serde(default)] board: usize, designators: Option<Vec<String>>, designator: Option<String>, comment: Option<String>, gap: Option<Len> }
        let a: A = params("edit.align.position_component_text", v)?;
        let cell = |p: &Option<String>| -> crate::Result<Option<(i8, i8)>> {
            p.as_deref().map(|n| position(n).ok_or_else(|| Error::Refused(format!("position `{n}` is not one (use top-left, top, top-right, left, center, right, bottom-left, bottom or bottom-right)")))).transpose()
        };
        let (dc, cc) = (cell(&a.designator)?, cell(&a.comment)?);
        if dc.is_none() && cc.is_none() {
            return Err(Error::Refused("say where the text goes: `designator` and/or `comment`, for example \"top\"".into()));
        }
        let gap = a.gap.map_or(150_000, |g| g.0);
        let selected: Vec<u64> = s.selection.iter().filter_map(|x| if let Sel::Board { board, id } = x { (*board == a.board).then_some(*id) } else { None }).collect();
        let b = board_mut(s, a.board)?;
        let pick: Vec<usize> = match &a.designators {
            Some(names) => names
                .iter()
                .map(|n| b.components.iter().position(|c| c.designator.eq_ignore_ascii_case(n)).ok_or_else(|| Error::Refused(format!("no component {n} on the board (update the PCB first)"))))
                .collect::<crate::Result<_>>()?,
            None => {
                let sel: Vec<usize> = (0..b.components.len()).filter(|&i| selected.contains(&b.components[i].id.0)).collect();
                if sel.is_empty() { (0..b.components.len()).collect() } else { sel }
            }
        };
        let all = a.designators.is_none() && !b.components.iter().any(|c| selected.contains(&c.id.0));
        let (mut moved, mut missing) = (vec![], vec![]);
        for i in pick {
            let c = &mut b.components[i];
            let mut any = false;
            for (want, comment) in [(dc, false), (cc, true)] {
                if let Some(cell) = want {
                    if all && part_text::by_hand(c, comment) {
                        missing.push(format!("{0}'s {1} was placed by hand (name {0} in `designators` to move it)", c.designator, if comment { "comment" } else { "designator" }));
                    } else if place_text(c, comment, cell, gap) {
                        part_text::set_by_hand(c, comment, false);
                        any = true;
                    } else {
                        missing.push(format!("{} has no {} on the silkscreen", c.designator, if comment { "comment" } else { "designator" }));
                    }
                }
            }
            if any {
                moved.push(c.designator.clone());
            }
        }
        Ok(json!({"moved": moved, "skipped": missing}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::geom::mm;
    use serde_json::json;

    fn board() -> Session {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["600mil", "2100mil"], "designator": "R1"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["600mil", "1800mil"], "designator": "R2"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        s.run("pcb.component.place", json!({"board": 0, "designator": "R1", "at": ["10.1mm", "5.07mm"]})).unwrap();
        s.run("pcb.component.place", json!({"board": 0, "designator": "R2", "at": ["20mm", "5mm"], "rotation": 90})).unwrap();
        s
    }

    #[test]
    fn schematic_parts_snap_to_the_sheet_grid() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        let r = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["630mil", "2080mil"], "designator": "R1"})).unwrap();
        let sel = json!({"in": "sheet", "sheet": 0, "id": r["id"]});
        s.run("edit.select", json!({"items": [sel]})).unwrap();
        let r = s.run("edit.align.align_to_grid", json!({"grid": "100mil"})).unwrap();
        assert_eq!(r["moved"], 1, "{r:#}");
        let at = s.project.sheets[0].items.iter().find_map(|i| if let coppercraft_model::sch::Kind::Component(c) = &i.kind { Some(c.placement.at) } else { None }).unwrap();
        assert_eq!((at.x, at.y), (600 * 25_400, 2100 * 25_400));
    }

    #[test]
    fn origins_snap_to_the_grid() {
        let mut s = board();
        let r = s.run("edit.align.move_all_components_origin_to_grid", json!({"board": 0, "grid": "0.5mm"})).unwrap();
        assert_eq!(r["moved"], 1, "{r:#}");
        let c = &s.project.boards[0].components[0];
        assert_eq!((c.placement.at.x, c.placement.at.y), (mm(10.0), mm(5.0)));
        assert!(s.run("edit.align.align_to_grid", json!({"items": [], "grid": 0})).is_err());
    }

    #[test]
    fn designator_goes_above_and_reads_left_to_right() {
        let mut s = board();
        let r = s.run("edit.align.position_component_text", json!({"board": 0, "designator": "top"})).unwrap();
        assert_eq!(r["moved"].as_array().unwrap().len(), 2, "{r:#}");
        let b = &s.project.boards[0];
        for c in &b.components {
            let bx = super::part_box(c);
            let t = c.footprint.items.iter().find_map(|i| if let coppercraft_model::pcb::Kind::Text(t) = &i.kind { (t.text == c.designator || t.text == ".Designator").then(|| t.clone()) } else { None }).unwrap();
            let tb = super::text_box(&c.placement.xf(), &t, &c.designator);
            // Above the courtyard by the gap, centred over it, and wider than tall (upright).
            assert!((tb.min.y - (bx.max.y + 150_000)).abs() <= 2, "{} at {:?} over {:?}", c.designator, tb, bx);
            assert!(((tb.min.x + tb.max.x) / 2 - (bx.min.x + bx.max.x) / 2).abs() <= 2, "{}", c.designator);
            assert!(tb.max.x - tb.min.x > tb.max.y - tb.min.y, "{} not upright", c.designator);
        }
        let e = s.run("edit.align.position_component_text", json!({"board": 0, "designator": "upstairs"})).unwrap_err().to_string();
        assert!(e.contains("top-left"), "{e}");
        let e = s.run("edit.align.position_component_text", json!({"board": 0, "designators": ["R9"], "designator": "top"})).unwrap_err().to_string();
        assert!(e.contains("R9"), "{e}");
    }
    #[test]
    fn parts_align_by_their_footprint_box_not_their_origin() {
        // R1 lies flat and R2 stands on end, so their origins and boxes disagree.
        let mut s = board();
        let ids: Vec<_> = s.project.boards[0].components.iter().map(|c| json!({"in": "board", "board": 0, "id": c.id.0})).collect();
        let edge = |s: &Session, f: fn(coppercraft_model::geom::Rect) -> i64| s.project.boards[0].components.iter().map(|c| f(super::body_box(c))).collect::<Vec<_>>();
        s.run("edit.align", json!({"items": ids, "mode": "left"})).unwrap();
        let l = edge(&s, |r| r.min.x);
        assert_eq!(l[0], l[1]);
        let o = &s.project.boards[0].components;
        assert_ne!(o[0].placement.at.x, o[1].placement.at.x, "origins differ when the boxes line up");
        s.run("edit.align", json!({"items": ids, "mode": "top"})).unwrap();
        let t = edge(&s, |r| r.max.y);
        assert_eq!(t[0], t[1]);
        // The box leaves out the designator: it is the same with the text moved far away.
        let c = s.project.boards[0].components[0].clone();
        let mut far = c.clone();
        for i in &mut far.footprint.items {
            if let coppercraft_model::pcb::Kind::Text(t) = &mut i.kind {
                t.at = coppercraft_model::geom::pt(mm(40.0), mm(40.0));
            }
        }
        assert_eq!(super::body_box(&c), super::body_box(&far));
    }
}
