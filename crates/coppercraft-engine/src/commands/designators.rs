//! Designators on the silkscreen: find the ones sitting on another part (its courtyard or pads),
//! and move each to the first clear spot beside its own part.

use super::board_mut;
use crate::{Command, Error, params};
use coppercraft_model::geom::{Coord, Placement, Rect, pt, ring_contains, to_mm};
use coppercraft_model::part_text;
use coppercraft_model::pcb::{self, Board, Layer, Text};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&PCB_DESIGNATORS_TIDY]
}

/// Silk keeps this far from a pad's copper: the 0.05 mm mask expansion plus the 0.15 mm starter
/// SilkToSolderMaskClearance.
const PAD_GAP: Coord = 200_000;
/// Gap between a designator and its own part's courtyard.
const GAP: Coord = 150_000;
/// Gap between a designator and other silkscreen (designators, part outlines): the 0.254 mm
/// starter SilkToSilkClearance and a little over.
const SILK_GAP: Coord = 260_000;
/// Silk stays this far inside the board outline.
const EDGE_GAP: Coord = 300_000;

/// One part's footprint in board coordinates, per side (`true` is the top).
struct Part {
    courtyard: Rect,
    top: bool,
    /// Pad rectangles and whether each is on the top, the bottom or both (through-hole).
    pads: Vec<(Rect, bool, bool)>,
}

fn world_rect(pl: &Placement, r: Rect) -> Rect {
    [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].into_iter().map(|p| pl.apply(p)).collect()
}

fn parts(b: &Board) -> Vec<Part> {
    b.components
        .iter()
        .map(|c| {
            let pl = &c.placement.xf();
            let mut cy = Rect::EMPTY;
            for i in &c.footprint.items {
                if let pcb::Kind::Track { layer, a, b, .. } = &i.kind
                    && layer.is_courtyard()
                {
                    cy.add(*a);
                    cy.add(*b);
                }
            }
            if cy.is_empty() {
                cy = coppercraft_parts::tidy::courtyard_rect(&c.footprint);
            }
            let pads = c
                .footprint
                .items
                .iter()
                .filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p) } else { None })
                .map(|p| {
                    let r = world_rect(pl, coppercraft_parts::tidy::pad_rect(p));
                    match p.layer {
                        Layer::MultiLayer => (r, true, true),
                        l => {
                            let top = (l == Layer::Copper(0)) != pl.mirror;
                            (r, top, !top)
                        }
                    }
                })
                .collect();
            Part { courtyard: world_rect(pl, cy), top: !pl.mirror, pads }
        })
        .collect()
}

/// The footprint item holding a part's designator, if it shows on a silkscreen.
fn designator_item(c: &pcb::Component) -> Option<usize> {
    c.footprint.items.iter().position(|i| matches!(&i.kind, pcb::Kind::Text(t) if matches!(t.layer, Layer::TopOverlay | Layer::BottomOverlay) && (t.text == c.designator || t.text == ".Designator")))
}

/// The box a footprint text covers on the board, strokes included.
fn text_box(pl: &Placement, t: &Text, shown: &str) -> Rect {
    let r: Rect = coppercraft_gerber::font::strokes_spaced(shown, t.height, t.mirror, t.font.altium_spacing()).into_iter().flat_map(|(a, b)| [a, b]).map(|p| pl.apply(t.at + p.rotated(t.angle))).collect();
    if r.is_empty() { Rect::new(pl.apply(t.at), pl.apply(t.at)) } else { r.inflate(t.stroke / 2) }
}

/// Does the segment `a`-`b` touch the rectangle `r`? (Liang-Barsky clip.)
fn seg_hits(r: &Rect, a: coppercraft_model::geom::Point, b: coppercraft_model::geom::Point) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    for (p, q) in [(-dx, (a.x - r.min.x) as f64), (dx, (r.max.x - a.x) as f64), (-dy, (a.y - r.min.y) as f64), (dy, (r.max.y - a.y) as f64)] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 { t0 = t0.max(t) } else { t1 = t1.min(t) }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// Routing and vias on the board as (a, b, half width, on top, on bottom): copper a designator
/// should not sit on, since silk over copper is clipped at the fab.
fn copper(b: &Board) -> Vec<(coppercraft_model::geom::Point, coppercraft_model::geom::Point, Coord, bool, bool)> {
    b.items
        .iter()
        .filter_map(|i| match &i.kind {
            pcb::Kind::Track { layer, a, b, width } if matches!(layer, Layer::Copper(_)) => Some((*a, *b, width / 2, *layer == Layer::Copper(0), *layer != Layer::Copper(0))),
            pcb::Kind::Via(v) => Some((v.at, v.at, v.diameter / 2, true, true)),
            _ => None,
        })
        .collect()
}

/// Each part's silkscreen strokes (outlines, marks) as (part index, a, b, half width, on top).
fn silk(b: &Board) -> Vec<(usize, coppercraft_model::geom::Point, coppercraft_model::geom::Point, Coord, bool)> {
    let mut out = vec![];
    for (ci, c) in b.components.iter().enumerate() {
        let pl = c.placement.xf();
        for i in &c.footprint.items {
            if let pcb::Kind::Track { layer, a, b, width } = &i.kind
                && matches!(*layer, Layer::TopOverlay | Layer::BottomOverlay)
            {
                out.push((ci, pl.apply(*a), pl.apply(*b), width / 2, (*layer == Layer::TopOverlay) != pl.mirror));
            }
            // The filled pin 1 mark: its edges, so a designator keeps off it too.
            if let pcb::Kind::Region { layer, polygon, .. } = &i.kind
                && matches!(*layer, Layer::TopOverlay | Layer::BottomOverlay)
            {
                let top = (*layer == Layer::TopOverlay) != pl.mirror;
                let next = polygon.outline.iter().cycle().skip(1);
                out.extend(polygon.outline.iter().zip(next).map(|(a, b)| (ci, pl.apply(*a), pl.apply(*b), 0, top)));
            }
        }
    }
    out
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// Designators that sit on another part's courtyard or pads, or on their own pads.
pub fn crowded(b: &Board) -> Vec<Value> {
    let ps = parts(b);
    let mut out = vec![];
    for (ci, c) in b.components.iter().enumerate() {
        let Some(k) = designator_item(c) else { continue };
        let pcb::Kind::Text(t) = &c.footprint.items[k].kind else { continue };
        let top = (t.layer == Layer::TopOverlay) != c.placement.mirror;
        let tb = text_box(&c.placement.xf(), t, &c.designator);
        let mut on = vec![];
        for (pi, p) in ps.iter().enumerate() {
            let other = &b.components[pi].designator;
            if pi != ci && p.top == top && overlaps(&tb, &p.courtyard) {
                on.push(format!("{other}'s courtyard"));
            } else if p.pads.iter().any(|(r, t_, b_)| (if top { *t_ } else { *b_ }) && overlaps(&tb, r)) {
                on.push(if pi == ci { "its own pads".to_string() } else { format!("{other}'s pads") });
            }
        }
        if !on.is_empty() {
            out.push(json!({"message": format!("{} designator overlaps {}", c.designator, on.join(", ")), "designator": c.designator, "at": tb.centre()}));
        }
    }
    out
}

/// Move every silkscreen designator to the nearest clear spot beside its part: above, right,
/// below, left, the corners and along the sides, a step further out each round. Returns what moved and what found no spot.
pub(super) fn tidy(b: &mut Board, only: Option<&[String]>) -> (Vec<Value>, Vec<String>) {
    let ps = parts(b);
    let cu = copper(b);
    let sk = silk(b);
    let ring = super::check::outline_ring(b);
    let inside = |r: &Rect| ring.len() < 3 || [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].iter().all(|p| ring_contains(&ring, *p));
    // Boxes of designators already settled, per side; the ones left alone count too.
    let mut placed: Vec<(Rect, bool)> = vec![];
    // One placed by hand stays put unless its part is named.
    let wanted = |c: &pcb::Component| only.map_or(!part_text::by_hand(c, false), |o| o.iter().any(|x| x.eq_ignore_ascii_case(&c.designator)));
    for c in &b.components {
        if let Some(k) = designator_item(c)
            && !wanted(c)
            && let pcb::Kind::Text(t) = &c.footprint.items[k].kind
        {
            placed.push((text_box(&c.placement.xf(), t, &c.designator), (t.layer == Layer::TopOverlay) != c.placement.mirror));
        }
    }
    let (mut moved, mut stuck) = (vec![], vec![]);
    for ci in 0..b.components.len() {
        let c = &b.components[ci];
        if !wanted(c) {
            continue;
        }
        let Some(k) = designator_item(c) else { continue };
        let pl = c.placement.xf();
        let pcb::Kind::Text(t0) = &c.footprint.items[k].kind else { continue };
        let top = (t0.layer == Layer::TopOverlay) != pl.mirror;
        // Read left to right on the board: world angle 0 (see pcb.text.move); where that does not
        // fit, world 90 (reading upwards, as a part's side is read).
        let base = (if pl.mirror { 180.0 + pl.rotation } else { -pl.rotation }).rem_euclid(360.0);
        let turned = |extra: f64| {
            let mut t = t0.clone();
            t.angle = (base + if pl.mirror { -extra } else { extra }).rem_euclid(360.0);
            let tb = text_box(&pl, &t, &c.designator);
            (t, tb)
        };
        let cy = ps[ci].courtyard;
        let clear = |r: &Rect| {
            inside(&r.inflate(EDGE_GAP))
                && ps.iter().enumerate().all(|(pi, p)| {
                    (pi == ci || p.top != top || !overlaps(r, &p.courtyard)) && p.pads.iter().all(|(pr, t_, b_)| !(if top { *t_ } else { *b_ }) || !overlaps(r, &pr.inflate(PAD_GAP)))
                })
                && placed.iter().all(|(o, side)| *side != top || !overlaps(r, &o.inflate(SILK_GAP)))
                && sk.iter().all(|(pi, a, b, hw, t_)| *pi == ci || *t_ != top || !seg_hits(&r.inflate(hw + SILK_GAP), *a, *b))
                && cu.iter().all(|(a, b, hw, t_, b_)| !(if top { *t_ } else { *b_ }) || !seg_hits(&r.inflate(hw + 50_000), *a, *b))
        };
        let variants = [turned(0.0), turned(90.0)];
        let mut found = None;
        // Nearest first: each step out tries the four sides' middles, then the corners, then
        // sliding along each side, upright before turned.
        'search: for step in 0..12 {
            let g = GAP + step * 250_000;
            let (cx, cyy) = (cy.centre().x, cy.centre().y);
            for (vi, (_, tb)) in variants.iter().enumerate() {
                let (w, h) = (tb.width(), tb.height());
                let at = |x0: Coord, y0: Coord| Rect::new(pt(x0, y0), pt(x0 + w, y0 + h));
                let (above, below, right, left) = (cy.max.y + g, cy.min.y - g - h, cy.max.x + g, cy.min.x - g - w);
                let mut targets = vec![at(cx - w / 2, above), at(right, cyy - h / 2), at(cx - w / 2, below), at(left, cyy - h / 2), at(right, above), at(left, above), at(right, below), at(left, below)];
                for n in 1..=4 {
                    let dx = n * w / 4;
                    let dy = n * h / 2;
                    targets.extend([at(cx - w / 2 + dx, above), at(cx - w / 2 - dx, above), at(cx - w / 2 + dx, below), at(cx - w / 2 - dx, below)]);
                    targets.extend([at(right, cyy - h / 2 + dy), at(right, cyy - h / 2 - dy), at(left, cyy - h / 2 + dy), at(left, cyy - h / 2 - dy)]);
                }
                if let Some(target) = targets.into_iter().find(|r| clear(r)) {
                    found = Some((vi, target));
                    break 'search;
                }
            }
        }
        let c = &mut b.components[ci];
        let Some((vi, target)) = found else {
            stuck.push(c.designator.clone());
            if let pcb::Kind::Text(t) = &c.footprint.items[k].kind {
                placed.push((text_box(&pl, t, &c.designator), top));
            }
            continue;
        };
        let (mut t, tb) = variants[vi].clone();
        let d = target.min - tb.min;
        t.at = pl.unapply(pl.apply(t.at) + d);
        placed.push((target, top));
        moved.push(json!({"designator": c.designator, "at": [to_mm(target.min.x), to_mm(target.min.y)]}));
        c.footprint.items[k].kind = pcb::Kind::Text(t);
        part_text::set_by_hand(c, false, false);
    }
    (moved, stuck)
}

cmd!(PCB_DESIGNATORS_TIDY, "pcb.designators.tidy", "Tidy Designators", "Move each component's designator to the nearest clear spot outside its courtyard (above, right, below, left, then the corners and along each side, up to 3 mm out), reading left to right, or reading upwards where only that fits; off other parts' courtyards, pads and silkscreen outlines, routing, other designators (0.26 mm apart, over the silk-to-silk rule) and the board edge. `designators` limits it to some parts. Parts with no clear spot are listed and left where they are; so are those placed by hand (`by_hand`), unless `designators` names them.", edits: true,
    example: json!({"board": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] board: usize, designators: Option<Vec<String>> }
        let a: A = params("pcb.designators.tidy", v)?;
        let b = board_mut(s, a.board)?;
        if let Some(d) = &a.designators
            && let Some(x) = d.iter().find(|x| !b.components.iter().any(|c| c.designator.eq_ignore_ascii_case(x)))
        {
            return Err(Error::Refused(format!("no component {x} on the board (update the PCB first)")));
        }
        let by_hand: Vec<String> = b.components.iter().filter(|c| a.designators.is_none() && part_text::by_hand(c, false)).map(|c| c.designator.clone()).collect();
        let (moved, stuck) = tidy(b, a.designators.as_deref());
        let crowded = crowded(b);
        Ok(json!({"moved": moved, "no_room": stuck, "by_hand": by_hand, "still_crowded": crowded}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn a_designator_on_a_neighbour_is_found_and_moved_clear() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["600mil", "2100mil"], "designator": "R1"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["600mil", "1800mil"], "designator": "R2"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        s.run("pcb.component.place", json!({"board": 0, "designator": "R1", "at": ["10mm", "10mm"]})).unwrap();
        s.run("pcb.component.place", json!({"board": 0, "designator": "R2", "at": ["10mm", "12.2mm"]})).unwrap();
        // R1's text right on top of R2.
        s.run("pcb.text.move", json!({"designator": "R1", "at": ["9.5mm", "11.8mm"]})).unwrap();
        let before = super::crowded(&s.project.boards[0]);
        assert!(before.iter().any(|v| v["message"].as_str().unwrap().starts_with("R1 designator overlaps R2")), "{before:?}");
        // Placed by hand, it stays until its part is named.
        let r = s.run("pcb.designators.tidy", json!({})).unwrap();
        assert_eq!(r["by_hand"], json!(["R1"]), "{r}");
        assert!(r["still_crowded"][0].to_string().contains("R1 designator overlaps R2"), "{r}");
        let r = s.run("pcb.designators.tidy", json!({"designators": ["R1"]})).unwrap();
        assert_eq!(r["still_crowded"], json!([]), "{r}");
        assert_eq!(r["no_room"], json!([]), "{r}");
        assert_eq!(s.run("pcb.designators.tidy", json!({})).unwrap()["by_hand"], json!([]), "naming it handed it back");
        assert!(s.run("pcb.designators.tidy", json!({"designators": ["R9"]})).unwrap_err().to_string().contains("R9"));
    }

    #[test]
    fn tidy_keeps_designators_off_routing() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["600mil", "2100mil"], "designator": "R1"})).unwrap();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        s.run("pcb.component.place", json!({"board": 0, "designator": "R1", "at": ["10mm", "10mm"]})).unwrap();
        s.run("pcb.designators.tidy", json!({})).unwrap();
        let at = |s: &Session| {
            let c = &s.project.boards[0].components[0];
            let i = super::designator_item(c).unwrap();
            let super::pcb::Kind::Text(t) = &c.footprint.items[i].kind else { panic!() };
            super::text_box(&c.placement.xf(), t, &c.designator)
        };
        let first = at(&s);
        // A track straight through the spot it picked.
        let y = first.centre().y;
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[to_mm_str(first.min.x - 2_000_000), to_mm_str(y)], [to_mm_str(first.max.x + 2_000_000), to_mm_str(y)]], "width": "0.25mm"})).unwrap();
        s.run("pcb.designators.tidy", json!({})).unwrap();
        let after = at(&s);
        assert!(after.min.y > y + 100_000 || after.max.y < y - 100_000, "{first:?} {after:?}");
    }

    /// A part boxed in on all four sides (as the passives round a QFN are): its designator goes
    /// to a corner, along a side or turned, not left on a neighbour.
    #[test]
    fn a_boxed_in_part_still_gets_a_clear_designator() {
        let mut s = crate::session();
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        let at = [("R1", 10.0, 10.0), ("R2", 10.0, 11.5), ("R3", 10.0, 8.5), ("R4", 12.3, 10.0), ("R5", 7.7, 10.0)];
        for (i, (d, _, _)) in at.iter().enumerate() {
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [format!("{}mil", 600 + 400 * i), "2100mil"], "designator": d})).unwrap();
        }
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["30mm", "20mm"]})).unwrap();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        for (d, x, y) in at {
            s.run("pcb.component.place", json!({"board": 0, "designator": d, "at": [format!("{x}mm"), format!("{y}mm")]})).unwrap();
        }
        let r = s.run("pcb.designators.tidy", json!({})).unwrap();
        assert_eq!(r["no_room"], json!([]), "{r}");
        assert_eq!(r["still_crowded"], json!([]), "{r}");
        // And no designator ends up too near another, or near a neighbour's outline.
        let drc = s.run("pcb.drc", json!({})).unwrap();
        let silk: Vec<_> = drc["violations"].as_array().unwrap().iter().filter(|v| v["kind"] == "silk_to_silk" && v["message"].as_str().unwrap_or("").contains("Text")).collect();
        assert!(silk.is_empty(), "{silk:?}");
    }

    fn to_mm_str(v: i64) -> String {
        format!("{}mm", v as f64 / 1e6)
    }
}
