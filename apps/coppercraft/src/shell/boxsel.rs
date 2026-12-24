//! Box selection with the Select tool, as in Altium: drag on empty canvas to draw a box. Left to
//! right is a window (blue, solid) that takes what lies wholly inside; right to left is touching
//! (green, dashed) that takes anything it crosses. Shift adds to the selection and Ctrl (Cmd on a
//! Mac) toggles. What the box would select is outlined live, and the release is one `edit.select`.

use super::Shell;
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Point, Rect, pt};
use coppercraft_model::outline::at_edge;
use coppercraft_model::{pcb, sch};
use egui::{Color32, Stroke};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Replace,
    Add,
    Toggle,
}

/// The box being dragged: where it started, how it combines, and what it would select now.
#[derive(Clone, Debug)]
pub struct BoxSel<T = Sel> {
    pub start: Point,
    pub how: How,
    /// The view is mirrored left to right (board seen from the bottom), so screen left is world right.
    pub mirrored: bool,
    /// The live result and the corner it was worked out for.
    pub live: Vec<T>,
    last: Option<Point>,
}

impl<T> BoxSel<T> {
    pub fn new(start: Point, shift: bool, ctrl: bool) -> Self {
        let how = if ctrl { How::Toggle } else if shift { How::Add } else { How::Replace };
        BoxSel { start, how, mirrored: false, live: vec![], last: None }
    }

    /// Left to right on screen: a window.
    pub fn window(&self, cur: Point) -> bool {
        (cur.x >= self.start.x) != self.mirrored
    }

    /// Each frame while the box is out: work out the live result when the corner moves, and draw.
    pub fn frame(&mut self, p: &egui::Painter, xf: &view::Xf, cur: Point, result: impl FnOnce(&Self) -> Vec<T>) {
        self.mirrored = xf.p(pt(1_000_000, 0)).x < xf.p(Point::ZERO).x;
        if self.last != Some(cur) {
            self.live = result(self);
            self.last = Some(cur);
        }
        draw(p, xf, self.start, cur, self.window(cur));
    }

    /// The live result, once there is one.
    pub fn shown(&self) -> Option<&[T]> {
        self.last.is_some().then_some(&self.live[..])
    }
}

/// The selection after a box: `hits` replace, add to or toggle against `base`.
pub fn combine<T: Clone + Eq + std::hash::Hash>(base: &[T], hits: Vec<T>, how: How) -> Vec<T> {
    let set = |v: &[T]| v.iter().cloned().collect::<std::collections::HashSet<T>>();
    match how {
        How::Replace => hits,
        How::Add => {
            let had = set(base);
            base.iter().cloned().chain(hits.into_iter().filter(|h| !had.contains(h))).collect()
        }
        How::Toggle => {
            let (had, hit) = (set(base), set(&hits));
            base.iter().filter(|s| !hit.contains(s)).cloned().chain(hits.into_iter().filter(|h| !had.contains(h))).collect()
        }
    }
}

fn cross(o: Point, a: Point, b: Point) -> i128 {
    (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128
}

/// Whether segments `a`-`b` and `c`-`d` meet (touching counts).
fn segs_meet(a: Point, b: Point, c: Point, d: Point) -> bool {
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    let on = |p: Point, q: Point, r: Point| r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y);
    ((d1 > 0) != (d2 > 0) && (d3 > 0) != (d4 > 0) && d1 != 0 && d2 != 0 && d3 != 0 && d4 != 0)
        || (d1 == 0 && on(c, d, a))
        || (d2 == 0 && on(c, d, b))
        || (d3 == 0 && on(a, b, c))
        || (d4 == 0 && on(a, b, d))
}

/// Whether segment `a`-`b` meets the rectangle `r`.
pub fn seg_hits(a: Point, b: Point, r: Rect) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let c = [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)];
    (0..4).any(|i| segs_meet(a, b, c[i], c[(i + 1) % 4]))
}

/// Whether a closed ring's edge or a corner lies in `r`; `solid` also counts `r` lying inside it.
pub fn ring_hits(ring: &[Point], r: Rect, solid: bool) -> bool {
    !ring.is_empty() && ((0..ring.len()).any(|i| seg_hits(ring[i], ring[(i + 1) % ring.len()], r)) || (solid && view::inside(ring, r.centre())))
}

/// Whether part `c` shows on the layers `shown` lets through. Single layer mode asks what it has on
/// them, through pads included, and any other time the copper of its side stands for all of it.
fn part_shows(b: &pcb::Board, c: &pcb::Component, shown: &dyn Fn(pcb::Layer) -> bool, single: bool) -> bool {
    if single { part_kinds(b, c, shown).next().is_some() } else { shown(if c.bottom() { pcb::Layer::Copper(b.stack.copper_count().max(2) as u8 - 1) } else { pcb::Layer::Copper(0) }) }
}

/// What part `c` has on the layers `shown` lets through, as placed.
fn part_kinds<'a>(b: &'a pcb::Board, c: &'a pcb::Component, shown: &'a dyn Fn(pcb::Layer) -> bool) -> impl Iterator<Item = pcb::Kind> + 'a {
    let copper = b.stack.copper_count();
    c.footprint.items.iter().map(move |i| view::placed_kind(c, &i.kind, copper, true)).filter(|k| shown(view::layer_of(k)))
}

/// The items and parts of `b` with something on a layer `shown` lets through.
pub fn showing(b: &pcb::Board, shown: &dyn Fn(pcb::Layer) -> bool, single: bool) -> std::collections::HashSet<u64> {
    let items = b.items.iter().filter(|i| shown(view::layer_of(&i.kind))).map(|i| i.id.0);
    items.chain(b.components.iter().filter(|c| part_shows(b, c, shown, single)).map(|c| c.id.0)).collect()
}

/// The board items and components a box `r` selects: wholly inside for a window, crossed for
/// touching. Only what the Selection Filter `f` lets through and what is on a shown layer counts;
/// with `single` (single layer mode) a part is what it has on those layers and nothing else of it.
pub fn board_hits(b: &pcb::Board, r: Rect, window: bool, f: u16, shown: &dyn Fn(pcb::Layer) -> bool, single: bool) -> Vec<u64> {
    let on = |i: usize| f & (1 << i) != 0;
    let within = |bb: Rect| !bb.is_empty() && r.contains(bb.min) && r.contains(bb.max);
    let rings_hit = |rings: Vec<Vec<Point>>| rings.iter().any(|g| ring_hits(g, r, true));
    let touches = |k: &pcb::Kind| match k {
        pcb::Kind::Track { a, b: e, width, .. } => seg_hits(*a, *e, r.inflate(width / 2)),
        pcb::Kind::Via(v) => {
            let c = pt(v.at.x.clamp(r.min.x, r.max.x), v.at.y.clamp(r.min.y, r.max.y));
            c.distance(v.at) <= (v.diameter / 2) as f64
        }
        // A pour or region is touched by its edge: a box drawn inside a ground pour leaves it alone.
        pcb::Kind::Pour(p) => ring_hits(&p.outline, r, false),
        pcb::Kind::Region { polygon, .. } => ring_hits(&polygon.outline, r, false),
        k => view::kind_outline(k, 0).is_some_and(rings_hit),
    };
    let take = |k: &pcb::Kind| if window { within(view::kind_box(k)) } else { touches(k) };
    let items = b.items.iter().filter(|i| on(super::board_props::object_of(&i.kind)) && shown(view::layer_of(&i.kind)));
    let items = items.filter(|i| take(&i.kind)).map(|i| i.id.0);
    let parts = b.components.iter().filter(|c| on(0) && part_shows(b, c, shown, single));
    let part = |c: &pcb::Component| {
        if !single {
            return if window { within(view::footprint_box(c)) } else { rings_hit(coppercraft_model::outline::component_rings(c, 0)) };
        }
        let rings: Vec<Vec<Point>> = part_kinds(b, c, shown).filter_map(|k| view::kind_outline(&k, 0)).flatten().collect();
        if window { within(rings.iter().flatten().copied().collect()) } else { rings_hit(rings) }
    };
    items.chain(parts.filter(|c| part(c)).map(|c| c.id.0)).collect()
}

/// The designators, comments and other texts of parts a box `r` selects, as (part, text): not those
/// of the parts in `whole`, which come with their part.
pub fn text_hits(b: &pcb::Board, r: Rect, window: bool, f: u16, shown: &dyn Fn(pcb::Layer) -> bool, whole: &[u64]) -> Vec<(u64, u64)> {
    let whole: std::collections::HashSet<u64> = whole.iter().copied().collect();
    let mut out = vec![];
    for c in b.components.iter().filter(|c| !whole.contains(&c.id.0)) {
        for i in c.footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Text(_)) && super::board_props::lets(f, Some(&i.kind))) {
            let Some(k @ pcb::Kind::Text(_)) = view::part_item_of(b, c, i.id.0) else { continue };
            let rings = view::kind_outline(&k, 0).filter(|_| shown(view::layer_of(&k))).unwrap_or_default();
            let all: Rect = rings.iter().flatten().copied().collect();
            if !all.is_empty() && if window { r.contains(all.min) && r.contains(all.max) } else { rings.iter().any(|g| ring_hits(g, r, true)) } {
                out.push((c.id.0, i.id.0));
            }
        }
    }
    out
}

/// The sheet items a box `r` selects: parts, wires, labels, ports, junctions, text and the rest.
pub fn sheet_hits(s: &sch::Sheet, r: Rect, window: bool) -> Vec<u64> {
    let within = |bb: Rect| !bb.is_empty() && r.contains(bb.min) && r.contains(bb.max);
    let touches = |i: &sch::Item| match &i.kind {
        sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } | sch::Kind::SignalHarness { points, .. } => points.windows(2).any(|w| seg_hits(w[0], w[1], r)),
        sch::Kind::BusEntry { a, b } | sch::Kind::Shape(sch::Shape::Line { a, b, .. }) => seg_hits(*a, *b, r),
        _ => view::sheet_item_box(i).intersects(&r),
    };
    s.items.iter().filter(|i| view::sch_shown(&i.kind)).filter(|i| if window { within(view::sheet_item_box(i)) } else { touches(i) }).map(|i| i.id.0).collect()
}

/// The box: blue and solid for a window, green and dashed for touching.
pub fn draw(p: &egui::Painter, xf: &view::Xf, a: Point, b: Point, window: bool) {
    let r = egui::Rect::from_two_pos(xf.p(a), xf.p(b));
    if window {
        let blue = Color32::from_rgb(0x00, 0xB4, 0xFF);
        p.rect_filled(r, 0.0, blue.gamma_multiply(0.12));
        p.rect_stroke(r, 0.0, Stroke::new(1.0, blue), egui::StrokeKind::Inside);
    } else {
        let green = Color32::from_rgb(0x2E, 0xC8, 0x50);
        p.rect_filled(r, 0.0, green.gamma_multiply(0.10));
        let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        p.extend(egui::Shape::dashed_line(&c, Stroke::new(1.0, green), 5.0, 3.0));
    }
}

impl Shell {
    /// Start a box at `start` (the press found nothing to drag).
    pub(super) fn box_begin(&mut self, start: Point) {
        let (shift, ctrl) = (self.opts.shift || self.dev.shift, self.opts.ctrl || self.dev.ctrl);
        self.opts.boxsel = Some(BoxSel::new(start, shift, ctrl));
        self.drag = None;
    }

    /// What a box from the start to `cur` selects, combined with the selection it started from.
    fn box_result(&self, b: &BoxSel, cur: Point) -> Vec<Sel> {
        let (r, window) = (Rect::new(b.start, cur), b.window(cur));
        let hits: Vec<Sel> = if let Some(sheet) = self.sheet_index() {
            self.session.project.sheets.get(sheet).map(|s| { let mut ids = sheet_hits(s, r, window); super::sch_filter::retain(s, &mut ids, super::sch_filter::filter()); ids.into_iter().map(|id| Sel::Sheet { sheet, id }).collect() }).unwrap_or_default()
        } else if let Some(board) = self.board_index() {
            let shown = |l: pcb::Layer| self.can_pick(l);
            let f = super::board_props::filter();
            let own = coppercraft_model::panel::own_text(&self.session.project, board);
            own.as_ref().or(self.session.project.boards.get(board).map(|b| &**b)).map(|bd| {
                let ids = board_hits(bd, r, window, f, &shown, self.pn.show.single);
                let texts = text_hits(bd, r, window, f, &shown, &ids).into_iter().map(|(id, item)| Sel::Part { board, id, item });
                let arrays = super::panels::arrays::boxed(&self.session.project, board, r, window, f);
                ids.iter().map(|&id| Sel::Board { board, id }).chain(texts).chain(arrays).collect()
            }).unwrap_or_default()
        } else {
            vec![]
        };
        combine(&self.session.selection, hits, b.how)
    }

    /// Each frame while the box is out.
    pub(super) fn box_frame(&mut self, p: &egui::Painter, xf: &view::Xf, cur: Point) {
        let Some(mut b) = self.opts.boxsel.take() else { return };
        b.frame(p, xf, cur, |b| self.box_result(b, cur));
        self.opts.boxsel = Some(b);
    }

    /// Release: one `edit.select` with the result.
    pub(super) fn box_end(&mut self, b: BoxSel, end: Point) {
        let items = self.box_result(&b, end);
        let _ = self.session.run("edit.select", json!({"items": items}));
    }

    /// The live result, outlined as the selection would be while the box is out.
    pub(super) fn box_live(&self) -> Option<&[Sel]> {
        self.opts.boxsel.as_ref()?.shown()
    }
}

/// A press inside a pour or a region, away from its edges, starts a box rather than dragging it.
pub fn area_inside(b: &pcb::Board, id: u64, q: Point, tol: Coord) -> bool {
    b.items.iter().find(|i| i.id.0 == id).is_some_and(|i| match &i.kind {
        pcb::Kind::Pour(p) => !at_edge(&p.outline, q, tol),
        pcb::Kind::Region { polygon, .. } => !polygon.holes.iter().chain([&polygon.outline]).any(|r| at_edge(r, q, tol)),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::DocKind;

    fn mm(x: f64, y: f64) -> Point {
        pt((x * 1e6) as i64, (y * 1e6) as i64)
    }

    fn item(id: u64, kind: pcb::Kind) -> pcb::Item {
        pcb::Item { id: coppercraft_model::Id(id), origin: None, net: None, kind }
    }

    fn track(id: u64, layer: pcb::Layer, a: Point, b: Point) -> pcb::Item {
        item(id, pcb::Kind::Track { layer, a, b, width: 250_000 })
    }

    fn board() -> pcb::Board {
        let mut b = pcb::Board::default();
        b.items.push(track(1, pcb::Layer::Copper(0), mm(2.0, 2.0), mm(4.0, 2.0)).into());
        b.items.push(track(2, pcb::Layer::Copper(0), mm(4.0, 5.0), mm(12.0, 5.0)).into());
        b.items.push(track(3, pcb::Layer::Copper(1), mm(3.0, 3.0), mm(4.0, 3.0)).into());
        b.items.push(item(4, pcb::Kind::Via(pcb::Via { at: mm(3.0, 4.0), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() })).into());
        b
    }

    const ALL: u16 = u16::MAX;

    #[test]
    fn hidden_no_erc_markers_cannot_be_clicked_or_box_selected() {
        use std::sync::atomic::Ordering::Relaxed;
        let mut s = sch::Sheet::default();
        let at = mm(2.0, 2.0);
        s.items.push(sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind: sch::Kind::NoErc { at, violation: None } }.into());
        let r = Rect::new(mm(0.0, 0.0), mm(4.0, 4.0));
        assert_eq!((view::pick_sheet(&s, at, 1), sheet_hits(&s, r, true)), (Some(1), vec![1]));
        view::SHOW_NO_ERC.store(false, Relaxed);
        let hidden = (view::pick_sheet(&s, at, 1), sheet_hits(&s, r, true), sheet_hits(&s, r, false));
        view::SHOW_NO_ERC.store(true, Relaxed);
        assert_eq!(hidden, (None, vec![], vec![]));
    }

    #[test]
    fn a_window_takes_what_is_wholly_inside_and_touching_takes_what_it_crosses() {
        let (b, all) = (board(), |_: pcb::Layer| true);
        let r = Rect::new(mm(1.0, 1.0), mm(6.0, 6.0));
        let mut w = board_hits(&b, r, true, ALL, &all, false);
        w.sort();
        assert_eq!(w, vec![1, 3, 4], "the long track runs out of the box");
        let mut t = board_hits(&b, r, false, ALL, &all, false);
        t.sort();
        assert_eq!(t, vec![1, 2, 3, 4], "touching takes the track it crosses");
        // A thin box across the middle of the long track touches it with neither end inside.
        assert_eq!(board_hits(&b, Rect::new(mm(7.0, 4.0), mm(8.0, 6.0)), false, ALL, &all, false), vec![2]);
        assert!(board_hits(&b, Rect::new(mm(7.0, 4.0), mm(8.0, 6.0)), true, ALL, &all, false).is_empty());
    }

    #[test]
    fn hidden_layers_and_the_selection_filter_are_respected() {
        let b = board();
        let r = Rect::new(mm(1.0, 1.0), mm(6.0, 6.0));
        let top_only = |l: pcb::Layer| l != pcb::Layer::Copper(1);
        let mut h = board_hits(&b, r, true, ALL, &top_only, false);
        h.sort();
        assert_eq!(h, vec![1, 4], "the bottom track is hidden; the via still shows on top");
        let no_tracks = ALL & !(1 << 3);
        assert_eq!(board_hits(&b, r, true, no_tracks, &|_| true, false), vec![4]);
    }

    #[test]
    fn a_box_inside_a_pour_leaves_it_alone_unless_it_crosses_the_edge() {
        let mut b = pcb::Board::default();
        let outline = vec![mm(0.0, 0.0), mm(20.0, 0.0), mm(20.0, 20.0), mm(0.0, 20.0)];
        b.items.push(item(9, pcb::Kind::Pour(pcb::Pour { name: "GND".into(), layer: pcb::Layer::Copper(0), outline, net: None, order: 0, remove_islands: false, settings: Default::default(), fill: Default::default(), poured: 0 })).into());
        let all = |_: pcb::Layer| true;
        assert!(board_hits(&b, Rect::new(mm(5.0, 5.0), mm(8.0, 8.0)), false, ALL, &all, false).is_empty());
        assert_eq!(board_hits(&b, Rect::new(mm(15.0, 5.0), mm(25.0, 8.0)), false, ALL, &all, false), vec![9]);
        assert!(area_inside(&b, 9, mm(5.0, 5.0), 100_000));
        assert!(!area_inside(&b, 9, mm(0.05, 5.0), 100_000), "on the edge the pour is picked");
        let hole = vec![mm(8.0, 8.0), mm(12.0, 8.0), mm(12.0, 12.0), mm(8.0, 12.0)];
        let polygon = coppercraft_model::geom::Polygon { outline: vec![mm(0.0, 0.0), mm(20.0, 0.0), mm(20.0, 20.0), mm(0.0, 20.0)], holes: vec![hole] };
        b.items.push(item(10, pcb::Kind::Region { layer: pcb::Layer::Copper(0), kind: pcb::RegionKind::Copper, polygon }).into());
        assert!(area_inside(&b, 10, mm(5.0, 5.0), 100_000), "a region is the same");
        assert!(!area_inside(&b, 10, mm(0.05, 5.0), 100_000) && !area_inside(&b, 10, mm(7.95, 10.0), 100_000));
    }

    #[test]
    fn shift_adds_and_ctrl_toggles() {
        let s = |id| Sel::Board { board: 0, id };
        assert_eq!(combine(&[s(1), s(2)], vec![s(3)], How::Replace), vec![s(3)]);
        assert_eq!(combine(&[s(1), s(2)], vec![s(2), s(3)], How::Add), vec![s(1), s(2), s(3)]);
        assert_eq!(combine(&[s(1), s(2)], vec![s(2), s(3)], How::Toggle), vec![s(1), s(3)]);
    }

    fn shell(kind: DocKind) -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == kind).expect("the new project has the document");
        s
    }

    #[test]
    fn dragging_on_the_empty_sheet_box_selects_wires_and_labels() {
        let mut s = shell(DocKind::Schematic);
        let sheet = s.sheet_index().unwrap();
        // Away from the sheet's corner and title block, in open space.
        let at = |x: f64, y: f64| mm(100.0 + x, 100.0 + y);
        let (a, b, l) = (at(2.54, 2.54), at(20.32, 2.54), at(3.81, 2.54));
        s.session.run("sch.place.wire", json!({"sheet": sheet, "points": [[a.x, a.y], [b.x, b.y]]})).unwrap();
        s.session.run("sch.place.net_label", json!({"sheet": sheet, "at": [l.x, l.y], "text": "SDA"})).unwrap();
        let tol = 100_000;
        // Right to left across the wire's far end: touching takes the wire alone.
        s.drag_begin(at(17.0, 4.0), tol);
        assert!(s.opts.boxsel.is_some(), "an empty press starts a box (drag text {:?})", s.opts.drag_text);
        s.drag_end(at(14.0, 1.0));
        assert_eq!(s.session.selection.len(), 1, "{:?}", s.session.selection);
        // Left to right around the label only: a window takes the label, not the long wire.
        s.drag_begin(at(3.0, 1.0), tol);
        s.drag_end(at(14.0, 8.0));
        assert_eq!(s.session.selection.len(), 1, "{:?}", s.session.selection);
        assert_ne!(s.session.selection, vec![Sel::Sheet { sheet, id: s.session.project.sheets[sheet].items.iter().find(|i| matches!(i.kind, sch::Kind::Wire { .. })).unwrap().id.0 }]);
        // Ctrl toggles the label off again.
        s.dev.ctrl = true;
        s.drag_begin(at(3.0, 1.0), tol);
        s.drag_end(at(14.0, 8.0));
        assert!(s.session.selection.is_empty());
    }

    #[test]
    fn dragging_on_the_empty_board_box_selects() {
        let mut s = shell(DocKind::Pcb);
        s.session.project.boards[0].items.push(track(900_001, pcb::Layer::Copper(0), mm(2.0, 2.0), mm(4.0, 2.0)).into());
        s.drag_begin(mm(1.0, 1.0), 100_000);
        s.drag_end(mm(6.0, 3.0));
        assert_eq!(s.session.selection.len(), 1);
        // Shift adds a second window around nothing: the track stays selected.
        s.dev.shift = true;
        s.drag_begin(mm(30.0, 30.0), 100_000);
        s.drag_end(mm(31.0, 31.0));
        assert_eq!(s.session.selection.len(), 1);
    }
}
