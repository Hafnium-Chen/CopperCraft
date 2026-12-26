//! Placing by click and drag. A tool that takes two points (a rectangle's corners, a circle's
//! centre and edge, a line to measure) takes them from two clicks, or from one drag: the press is
//! the first point and the release the second. Shared by the sheets, the boards and the symbol and
//! footprint editors (panels/partedit/draw.rs).

use super::Shell;
use super::board_edit::Edit;
use super::dimtool::Kind;
use super::sch_tools::Tool as SchTool;
use super::tools::{Click, Tool};
use super::trackedit::Op;
use coppercraft_model::geom::{Coord, Point};

/// The mouse button held down with a two-point tool.
#[derive(Clone, Copy)]
pub(super) struct Press {
    /// Where it was pressed, in document nm, and how far from there still counts as a click.
    start: Point,
    pub tol: Coord,
    /// The first point was there before the press: a click's, or the end of the last line.
    pub second: bool,
}

impl Press {
    pub fn new(start: Point, tol: Coord, second: bool) -> Self {
        Self { start, tol, second }
    }

    /// Let go at `end` it is only the first click, however the hand shook. `same`: both ends snap
    /// to one point.
    pub fn is_click(&self, end: Point, same: bool) -> bool {
        !self.second && (self.start.distance(end) <= self.tol as f64 || same)
    }
}

#[derive(Default)]
pub(super) struct State {
    press: Option<Press>,
    /// A right click cancelled the press. That click does nothing more when it comes up.
    cancelled: bool,
}

impl Shell {
    /// Whether the two-point tool in hand has its first point. None when it is not such a tool.
    fn two_point(&self) -> Option<bool> {
        if super::viewcmds::picking() {
            return super::viewcmds::two_point();
        }
        if let Some((a, b)) = self.rep.measure {
            return Some(a.is_some() && b.is_none());
        }
        if let Some(t) = &self.st.tool {
            return self.sheet_index().and_then(|_| t.two_point());
        }
        self.board_index()?;
        Some(match &self.tool {
            Tool::Shape { points, rect: true } => !points.is_empty(),
            Tool::Area { kind, points } if kind.rect() => !points.is_empty(),
            Tool::Edit(Edit::Draw { kind, pts }) if kind.clicks() == 2 => !pts.is_empty(),
            Tool::Edit(Edit::Shape { held }) => held.is_some(),
            Tool::Dimension { points } if self.dimtool.kind == Kind::Center => !points.is_empty(),
            Tool::Pick { area, corner } if super::selmore::AREAS[*area].2 => corner.is_some(),
            Tool::Arrange { corner: at } | Tool::StitchArea { first: at } => at.is_some(),
            Tool::Plan(super::planning::PlanTool::Split { a: at } | super::planning::PlanTool::Move { from: at }) => at.is_some(),
            Tool::Track { op: Op::Slice | Op::Break | Op::DragEnd, from } => from.is_some(),
            _ => return None,
        })
    }

    /// A two-point tool is in hand, so a drag is its own and not the select tool's.
    pub(super) fn two_points(&self) -> bool {
        self.two.press.is_some() || self.two_point().is_some()
    }

    /// Where the tool puts a point.
    fn two_at(&self, raw: Point, tol: Coord) -> Point {
        if super::viewcmds::picking() {
            raw
        } else if self.rep.measure.is_some() {
            self.measure_snap(raw, tol).0
        } else {
            self.tool_point(raw, tol)
        }
    }

    fn two_click(&mut self, at: Point, tol: Coord) {
        if super::viewcmds::picking() { self.view_click(at, tol) } else { self.any_click(at, Click::Left, tol) }
    }

    /// Press: the first point, unless there is one already. False when the tool is not a two-point one.
    pub(super) fn two_begin(&mut self, start: Point, tol: Coord) -> bool {
        let Some(second) = self.two_point() else { return false };
        if !self.opts.paused {
            if !second {
                self.two_click(start, tol);
            }
            self.two.press = Some(Press::new(start, tol, second));
        }
        true
    }

    /// Release: the second point. False when nothing was pressed.
    pub(super) fn two_end(&mut self, end: Point) -> bool {
        let Some(d) = self.two.press.take() else { return false };
        // Without a first point the press found nothing to take hold of.
        if !self.opts.paused && self.two_point() == Some(true) && !d.is_click(end, self.two_at(d.start, d.tol) == self.two_at(end, d.tol)) {
            self.two_click(end, d.tol);
        }
        true
    }

    /// Esc or a right click with the button down: the first point goes, the tool stays. True when
    /// it was down.
    pub(super) fn two_drop(&mut self) -> bool {
        if self.two.press.take().is_none() {
            return false;
        }
        if self.two_point() == Some(true) {
            if super::viewcmds::picking() {
                super::viewcmds::drop_first();
            } else if self.rep.measure.is_some() {
                self.rep.measure = Some((None, None));
            } else {
                match &mut self.st.tool {
                    Some(SchTool::Draw { points, .. }) => points.clear(),
                    Some(SchTool::Area { first, .. } | SchTool::Graphic { first, .. }) => *first = None,
                    _ => self.cancel(),
                }
            }
        }
        true
    }

    /// The right button went down: cancels a shape being dragged, here or in a part editor.
    pub(super) fn drag_right_press(&mut self, ctx: &egui::Context) {
        if !self.opts.paused && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary)) {
            self.two.cancelled = self.two_drop() || self.pe_drop_draw();
        }
    }

    /// A right click on the canvas, but not the one that cancelled a drag.
    pub(super) fn right_clicked(&mut self, resp: &egui::Response) -> bool {
        let clicked = resp.secondary_clicked() && !self.two.cancelled;
        if !resp.ctx.input(|i| i.pointer.any_down()) {
            self.two.cancelled = false;
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{DocKind, docking, focus::tests::Rig};
    use coppercraft_model::geom::{mm, pt};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};

    const TOL: Coord = 200_000;

    const SHEET: [&str; 8] = [
        "sch.place.drawing_tools.rectangle",
        "sch.place.drawing_tools.rounded_rectangle",
        "sch.place.drawing_tools.full_circle",
        "sch.place.drawing_tools.ellipse",
        "sch.place.drawing_tools.text_frame",
        "sch.place.drawing_tools.note",
        "sch.place.directives.compile_mask",
        "sch.place.directives.blanket",
    ];
    const BOARD: [&str; 9] = [
        "pcb.place.fill",
        "pcb.place.rectangle",
        "pcb.place.keepout.fill",
        "pcb.place.arc.arc_edge",
        "pcb.place.arc.full_circle",
        "pcb.place.keepout.full_circle",
        "pcb.place.slot",
        "pcb.place.text_frame",
        "pcb.place.room",
    ];

    fn shell(kind: DocKind) -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.home.active = false;
        s.active = s.docs.iter().position(|d| d.kind == kind).unwrap();
        s
    }

    /// How much is drawn on the sheet and on the board (a room is a rule).
    fn drawn(s: &Shell) -> (usize, usize) {
        let p = &s.session.project;
        (p.sheets[0].items.len(), p.boards[0].items.len() + p.boards[0].rules.len())
    }

    fn drag(s: &mut Shell, a: Point, b: Point) {
        s.drag_begin(a, TOL);
        s.drag_end(b);
    }

    fn click(s: &mut Shell, at: Point) {
        s.any_click(at, Click::Left, TOL);
    }

    fn ends() -> (Point, Point) {
        (pt(mm(30.0), mm(30.0)), pt(mm(60.0), mm(50.0)))
    }

    #[test]
    fn a_drag_places_what_two_clicks_place_in_one_undo_step() {
        let (a, b) = ends();
        for (kind, tool) in SHEET.map(|t| (DocKind::Schematic, t)).into_iter().chain(BOARD.map(|t| (DocKind::Pcb, t))) {
            let (mut dragged, mut clicked) = (shell(kind), shell(kind));
            dragged.dispatch(tool);
            clicked.dispatch(tool);
            let none = drawn(&dragged);
            assert_eq!(dragged.two_point(), Some(false), "{tool}");
            drag(&mut dragged, a, b);
            click(&mut clicked, a);
            assert_eq!((drawn(&clicked), clicked.two_point()), (none, Some(true)), "{tool}: one click only starts it");
            click(&mut clicked, b);
            assert_ne!(drawn(&dragged), none, "{tool}: the drag placed nothing");
            assert_eq!(drawn(&dragged), drawn(&clicked), "{tool}");
            assert_eq!(dragged.two_point(), Some(false), "{tool}: ready for the next one");
            dragged.dispatch("edit.undo");
            assert_eq!(drawn(&dragged), none, "{tool}: one undo takes it away");
        }
    }

    #[test]
    fn a_shaky_click_is_the_first_click_and_a_shaky_second_ends_the_shape() {
        let (a, b) = ends();
        for (kind, tool) in [(DocKind::Schematic, SHEET[0]), (DocKind::Pcb, BOARD[0])] {
            let mut s = shell(kind);
            s.dispatch(tool);
            let none = drawn(&s);
            drag(&mut s, a, a + pt(TOL / 2, TOL / 2));
            assert_eq!((drawn(&s), s.two_point()), (none, Some(true)), "{tool}: only the first point");
            drag(&mut s, b, b + pt(TOL / 2, 0));
            assert_ne!(drawn(&s), none, "{tool}: the second point");
        }
    }

    #[test]
    fn esc_in_a_drag_drops_the_shape_and_keeps_the_tool() {
        let (a, b) = ends();
        let tools = SHEET.map(|t| (DocKind::Schematic, t)).into_iter().chain(BOARD.map(|t| (DocKind::Pcb, t)));
        let more = [(DocKind::Schematic, "edit.select.inside_area"), (DocKind::Schematic, "edit.select.touching_line"), (DocKind::Pcb, "pcb.reports.measure_distance"), (DocKind::Pcb, "edit.slice_tracks"), (DocKind::Pcb, "pcb.place.dimension.center_dimension"), (DocKind::Pcb, "pcb.tools.component_placement.arrange_within_rectangle")];
        for (kind, tool) in tools.chain(more) {
            let mut s = shell(kind);
            s.dispatch(tool);
            let none = drawn(&s);
            assert_eq!(s.two_point(), Some(false), "{tool} is in hand");
            s.drag_begin(a, TOL);
            assert_eq!(s.two_point(), Some(true), "{tool}: the press is the first point");
            s.dispatch("app.cancel");
            s.drag_end(b);
            assert_eq!((drawn(&s), s.two_point()), (none, Some(false)), "{tool}");
        }
    }

    #[test]
    fn a_drag_measures_and_boxes() {
        let (a, b) = ends();
        let mut s = shell(DocKind::Pcb);
        s.dispatch("pcb.reports.measure_distance");
        drag(&mut s, a, b);
        assert_eq!(s.measured(), Some((a, b)));
        let mut s = shell(DocKind::Schematic);
        s.session.run("sch.place.part", serde_json::json!({"sheet": 0, "part": "RES-0603", "at": ["45mm", "40mm"]})).unwrap();
        s.session.selection.clear();
        s.dispatch("edit.select.inside_area");
        drag(&mut s, pt(mm(20.0), mm(20.0)), pt(mm(80.0), mm(70.0)));
        assert_eq!(s.session.selection.len(), 1);
    }

    /// The real pointer, in the app's own frames: a drag draws, a right click during it cancels,
    /// and one with nothing being drawn puts the tool down as before.
    #[test]
    fn the_pointer_draws_by_dragging_and_a_right_click_cancels() {
        for (kind, tool) in [(DocKind::Schematic, SHEET[0]), (DocKind::Pcb, BOARD[0]), (DocKind::Pcb, "pcb.reports.measure_distance")] {
            let mut r = Rig::new(kind);
            r.s.dispatch(tool);
            let none = drawn(&r.s);
            let a = docking::uncovered().unwrap().center() + vec2(-60.0, -40.0);
            let b = a + vec2(140.0, 90.0);
            let press = |r: &mut Rig| {
                r.frame(vec![Event::PointerMoved(a)]);
                r.button(a, true);
                r.frame(vec![Event::PointerMoved(a + (b - a) / 2.0)]);
                r.frame(vec![Event::PointerMoved(b)]);
                assert_eq!(r.s.two_point(), Some(true), "{tool}: the preview starts at the press");
            };
            let right = |r: &mut Rig, pos: Pos2| {
                for pressed in [true, false] {
                    r.frame(vec![Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
                }
            };
            press(&mut r);
            right(&mut r, b);
            r.button(b, false);
            assert_eq!((drawn(&r.s), r.s.two_point()), (none, Some(false)), "{tool}: cancelled, still in hand");
            press(&mut r);
            r.press(Key::Escape);
            r.button(b, false);
            assert_eq!((drawn(&r.s), r.s.two_point()), (none, Some(false)), "{tool}: Esc the same");
            press(&mut r);
            r.button(b, false);
            if r.s.rep.measure.is_some() { assert!(r.s.measured().is_some()) } else { assert_ne!(drawn(&r.s), none, "{tool}") };
            r.frame(vec![]);
            right(&mut r, b);
            assert_eq!(r.s.two_point(), None, "{tool}: a right click puts the tool down");
        }
    }

    #[test]
    fn a_paused_tool_takes_no_drag() {
        let (a, b) = ends();
        let mut s = shell(DocKind::Pcb);
        s.dispatch(BOARD[0]);
        let none = drawn(&s);
        s.opts.paused = true;
        drag(&mut s, a, b);
        assert_eq!((drawn(&s), s.two_point()), (none, Some(false)));
        // Tab with the button down: the release waits too, and the next click ends the shape.
        s.opts.paused = false;
        s.drag_begin(a, TOL);
        s.opts.paused = true;
        s.drag_end(b);
        assert_eq!((drawn(&s), s.two_point()), (none, Some(true)));
    }
}
