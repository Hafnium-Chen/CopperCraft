//! Interactive tools: parts, wires, power ports, net labels and junctions on sheets; routing and
//! vias on boards; select, move, rotate and delete on both. Every change is an engine command.

use super::{DocKind, Shell};
use crate::view;
use cf_engine::Sel;
use cf_model::geom::{Coord, Placement, Point, pt};
use cf_model::{pcb, sch};
use egui::{Align2, Color32, FontId, Shape, Stroke, StrokeKind};
use serde_json::{Value, json};

/// 100 mil, the schematic snap grid.
pub const SHEET_GRID: Coord = 2_540_000;
/// 0.25 mm, the board snap grid.
pub const BOARD_GRID: Coord = 250_000;
/// How near (in screen pixels) the cursor must be to pick an object or snap to a pad.
const PICK_PX: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Tool {
    Select,
    PlacePart { part: String, rotation: f64 },
    Wire { points: Vec<Point> },
    Power { net: String },
    Label { text: String },
    Junction,
    Route { points: Vec<Point>, net: Option<String>, layer: u8 },
    Via,
}

/// Tool options the Properties panel edits, kept between uses.
pub struct Opts {
    pub power_net: String,
    pub label: String,
    pub width: String,
    pub via_diameter: String,
    pub via_hole: String,
    pub search: String,
    pub last_part: Option<String>,
}

impl Default for Opts {
    fn default() -> Self {
        Self { power_net: "GND".into(), label: "NET1".into(), width: "0.25mm".into(), via_diameter: "0.6mm".into(), via_hole: "0.3mm".into(), search: String::new(), last_part: None }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Click {
    Left,
    Right,
    Double,
}

// ---- pure geometry, unit tested below

fn round_to(v: Coord, g: Coord) -> Coord {
    (v as f64 / g as f64).round() as Coord * g
}

pub fn snap(p: Point, grid: Coord) -> Point {
    pt(round_to(p.x, grid), round_to(p.y, grid))
}

/// The points after `a` of a wire to `b`: horizontal first, then vertical.
pub fn l_path(a: Point, b: Point) -> Vec<Point> {
    if a.x == b.x || a.y == b.y { vec![b] } else { vec![pt(b.x, a.y), b] }
}

/// The points after `a` of a track to `b`: straight along the longer axis, then 45 degrees.
pub fn path45(a: Point, b: Point) -> Vec<Point> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let m = dx.abs().min(dy.abs());
    let corner = if dx.abs() > dy.abs() { pt(b.x - dx.signum() * m, a.y) } else { pt(a.x, b.y - dy.signum() * m) };
    if corner == a || corner == b { vec![b] } else { vec![corner, b] }
}

/// Drop repeated points and the middle of straight runs.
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

fn xy(points: &[Point]) -> Value {
    json!(points.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>())
}

fn len(s: &str) -> Option<Coord> {
    serde_json::from_value::<cf_engine::commands::Len>(json!(s)).ok().map(|l| l.0)
}

impl Tool {
    pub fn name(&self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::PlacePart { .. } => "Place Part",
            Tool::Wire { .. } => "Wire",
            Tool::Power { .. } => "Power Port",
            Tool::Label { .. } => "Net Label",
            Tool::Junction => "Junction",
            Tool::Route { .. } => "Interactive Routing",
            Tool::Via => "Via",
        }
    }
}

impl Shell {
    fn sheet_index(&self) -> Option<usize> {
        self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic).map(|d| d.index)
    }

    fn board_index(&self) -> Option<usize> {
        self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index)
    }

    /// Commands the tools own. Returns false for anything else (and for a tool in the wrong editor).
    pub(super) fn tool_command(&mut self, command: &str) -> bool {
        let (sheet, board) = (self.sheet_index().is_some(), self.board_index().is_some());
        let tool = match command {
            "sch.place.wire" if sheet => Tool::Wire { points: vec![] },
            "sch.place.power_port" if sheet => Tool::Power { net: self.opts.power_net.clone() },
            "sch.place.net_label" if sheet => Tool::Label { text: self.opts.label.clone() },
            "sch.place.manual_junction" if sheet => Tool::Junction,
            "sch.place.part" if sheet => {
                let part = self.opts.last_part.clone().or_else(|| self.session.library.parts.first().map(|p| p.id.clone()));
                self.show_panel("view.panel.components");
                match part {
                    Some(part) => Tool::PlacePart { part, rotation: 0.0 },
                    None => return true,
                }
            }
            "pcb.route.interactive" | "pcb.place.line" if board => Tool::Route { points: vec![], net: None, layer: 0 },
            "pcb.place.via" if board => Tool::Via,
            "edit.rotate" => {
                if let Tool::PlacePart { rotation, .. } = &mut self.tool {
                    *rotation = (*rotation + 90.0) % 360.0;
                } else if !self.session.selection.is_empty() {
                    self.engine("edit.rotate", json!({}));
                }
                return true;
            }
            "edit.delete" => {
                if !self.session.selection.is_empty() {
                    self.engine("edit.delete", json!({}));
                }
                return true;
            }
            "app.cancel" => {
                self.cancel();
                return true;
            }
            _ => return false,
        };
        self.tool = tool;
        true
    }

    pub(super) fn show_panel(&mut self, panel: &str) {
        if !self.open_panels.iter().any(|p| p == panel) {
            self.open_panels.push(panel.into());
        }
        let dock = self.panel_dock(panel);
        self.dock_tab[dock] = Some(panel.into());
    }

    /// Esc: finish the wire or track in progress, else leave the tool, else clear the selection.
    fn cancel(&mut self) {
        match &self.tool {
            Tool::Wire { points } | Tool::Route { points, .. } if !points.is_empty() => self.finish(),
            Tool::Select => {
                let _ = self.session.run("edit.select", json!({"items": []}));
            }
            _ => self.tool = Tool::Select,
        }
    }

    /// Commit the wire or track in progress (if it has a length) and start the next one.
    fn finish(&mut self) {
        match std::mem::replace(&mut self.tool, Tool::Select) {
            Tool::Wire { points } => {
                let points = tidy(&points);
                if let (Some(sheet), true) = (self.sheet_index(), points.len() >= 2) {
                    self.engine("sch.place.wire", json!({"sheet": sheet, "points": xy(&points)}));
                }
                self.tool = Tool::Wire { points: vec![] };
            }
            Tool::Route { points, net, layer } => {
                let points = tidy(&points);
                if let (Some(board), true) = (self.board_index(), points.len() >= 2) {
                    self.engine("pcb.place.line", json!({"board": board, "layer": layer, "points": xy(&points), "width": self.opts.width, "net": net}));
                }
                self.tool = Tool::Route { points: vec![], net: None, layer: 0 };
            }
            other => self.tool = other,
        }
    }

    /// A snapped board point and, when it lands on a pad, that pad's net (None for no net).
    fn board_snap(&self, raw: Point, tol: Coord) -> (Point, Option<Option<String>>) {
        let Some(b) = self.board_index().and_then(|i| self.session.project.boards.get(i)) else { return (snap(raw, BOARD_GRID), None) };
        let near = view::pads(b).into_iter().filter(|(c, half, _)| raw.distance(*c) <= (*half).max(tol) as f64).min_by_key(|(c, _, _)| raw.distance(*c) as i64);
        match near {
            Some((c, _, net)) => (c, Some(net.and_then(|n| b.net_name(n)).map(str::to_string))),
            None => (snap(raw, BOARD_GRID), None),
        }
    }

    /// Where the active tool would put something for a raw cursor point.
    fn tool_point(&self, raw: Point, tol: Coord) -> Point {
        match self.kind() {
            DocKind::Schematic => snap(raw, SHEET_GRID),
            DocKind::Pcb => self.board_snap(raw, tol).0,
        }
    }

    /// One click on the canvas at a raw document point.
    pub(super) fn tool_click(&mut self, raw: Point, click: Click, tol: Coord) {
        if click != Click::Left {
            if matches!(self.tool, Tool::Wire { .. } | Tool::Route { .. }) {
                self.finish();
            } else if click == Click::Right && self.tool != Tool::Select {
                self.tool = Tool::Select;
            }
            return;
        }
        let at = self.tool_point(raw, tol);
        let (sheet, board) = (self.sheet_index().unwrap_or(0), self.board_index().unwrap_or(0));
        match self.tool.clone() {
            Tool::Select => {
                let hit = match self.kind() {
                    DocKind::Schematic => self.session.project.sheets.get(sheet).and_then(|s| view::pick_sheet(s, raw, tol)).map(|id| Sel::Sheet { sheet, id }),
                    DocKind::Pcb => self.session.project.boards.get(board).and_then(|b| view::pick_board(b, raw, tol)).map(|id| Sel::Board { board, id }),
                };
                let _ = self.session.run("edit.select", json!({"items": hit.into_iter().collect::<Vec<_>>()}));
            }
            Tool::Wire { mut points } => {
                match points.last() {
                    None => points.push(at),
                    Some(&last) => points.extend(l_path(last, at)),
                }
                let done = points.len() >= 2 && self.session.project.sheets.get(sheet).is_some_and(|s| view::pin_ends(s).contains(&at));
                self.tool = Tool::Wire { points };
                if done {
                    self.finish();
                }
            }
            Tool::Route { mut points, mut net, mut layer } => {
                let (snapped, pad) = self.board_snap(raw, tol);
                let done = match points.last() {
                    None => {
                        net = pad.flatten();
                        layer = match self.layers[self.active_layer].id {
                            pcb::Layer::Copper(n) => n,
                            _ => 0,
                        };
                        points.push(snapped);
                        false
                    }
                    Some(&last) => {
                        points.extend(path45(last, at));
                        pad.is_some()
                    }
                };
                self.tool = Tool::Route { points, net, layer };
                if done {
                    self.finish();
                }
            }
            Tool::PlacePart { part, rotation } => {
                let p = json!({"sheet": sheet, "part": part, "at": [at.x, at.y], "rotation": rotation});
                self.engine("sch.place.part", p);
            }
            Tool::Power { net } => {
                let ground = net.to_uppercase().contains("GND");
                let p = json!({"sheet": sheet, "at": [at.x, at.y], "net": net, "style": if ground { "power_ground" } else { "bar" }, "angle": if ground { 270 } else { 90 }});
                self.engine("sch.place.power_port", p);
            }
            Tool::Label { text } => {
                let p = json!({"sheet": sheet, "at": [at.x, at.y], "text": text});
                self.engine("sch.place.net_label", p);
            }
            Tool::Junction => {
                self.engine("sch.place.manual_junction", json!({"sheet": sheet, "at": [at.x, at.y]}));
            }
            Tool::Via => {
                // A via dropped on a track takes the track's net.
                let net = self.session.project.boards.get(board).and_then(|b| {
                    b.items.iter().find(|i| matches!(&i.kind, pcb::Kind::Track { a, b: e, width, .. } if view::seg_dist(at, *a, *e) <= (*width / 2) as f64)).and_then(|i| i.net).and_then(|n| b.net_name(n)).map(str::to_string)
                });
                let p = json!({"board": board, "at": [at.x, at.y], "diameter": self.opts.via_diameter, "hole": self.opts.via_hole, "net": net});
                self.engine("pcb.place.via", p);
            }
        }
    }

    /// Canvas input and the tool overlay, after the document is drawn.
    pub(super) fn tool_frame(&mut self, ui: &egui::Ui, resp: &egui::Response, p: &egui::Painter, xf: view::Xf) {
        let tol = (PICK_PX / xf.zoom * view::NM_PER_MIL) as Coord;
        let raw = self.dev.cursor.or_else(|| resp.hover_pos().map(|s| xf.world(s)));
        if let Some(raw) = raw {
            if resp.double_clicked() {
                self.tool_click(raw, Click::Double, tol);
            } else if resp.clicked() {
                self.tool_click(raw, Click::Left, tol);
            } else if resp.secondary_clicked() {
                self.tool_click(raw, Click::Right, tol);
            }
        }
        // Drag with the select tool moves what is under the cursor.
        if self.tool == Tool::Select {
            let grid = if self.kind() == DocKind::Schematic { SHEET_GRID } else { BOARD_GRID };
            if resp.drag_started_by(egui::PointerButton::Primary)
                && let Some(start) = resp.interact_pointer_pos().map(|s| xf.world(s))
            {
                self.tool_click(start, Click::Left, tol);
                self.drag = (!self.session.selection.is_empty()).then_some(start);
            }
            if resp.drag_stopped_by(egui::PointerButton::Primary)
                && let (Some(start), Some(end)) = (self.drag.take(), raw)
            {
                let d = snap(end - start, grid);
                if d != Point::ZERO {
                    self.engine("edit.move", json!({"dx": d.x, "dy": d.y}));
                }
            }
        }
        let offset = match (self.drag, raw) {
            (Some(start), Some(now)) if ui.input(|i| i.pointer.primary_down()) => snap(now - start, if self.kind() == DocKind::Schematic { SHEET_GRID } else { BOARD_GRID }),
            _ => Point::ZERO,
        };
        self.draw_selection(p, &xf, offset);
        if let Some(raw) = raw {
            self.draw_tool(p, &xf, self.tool_point(raw, tol));
        }
    }

    fn draw_selection(&self, p: &egui::Painter, xf: &view::Xf, offset: Point) {
        let (sheet, board) = (self.sheet_index(), self.board_index());
        let stroke = Stroke::new(1.5, Color32::from_rgb(0x00, 0xB4, 0xFF));
        for sel in &self.session.selection {
            let r = match *sel {
                Sel::Sheet { sheet: s, id } if Some(s) == sheet => self.session.project.sheets.get(s).and_then(|sh| sh.items.iter().find(|i| i.id.0 == id)).map(view::sheet_item_box),
                Sel::Board { board: b, id } if Some(b) == board => self.session.project.boards.get(b).and_then(|bd| view::board_item_box(bd, id)),
                _ => None,
            };
            if let Some(r) = r.filter(|r| !r.is_empty()) {
                let r = r.inflate((3.0 / xf.zoom * view::NM_PER_MIL) as Coord);
                let rect = egui::Rect::from_two_pos(xf.p(r.min + offset), xf.p(r.max + offset));
                p.rect_stroke(rect, 2.0, stroke, StrokeKind::Outside);
            }
        }
    }

    /// The live preview of the item under construction, at the snapped cursor.
    fn draw_tool(&self, p: &egui::Painter, xf: &view::Xf, at: Point) {
        let c = xf.p(at);
        let navy = Color32::from_rgb(0x00, 0x00, 0x80);
        let cross = |col: Color32| {
            p.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], Stroke::new(1.0, col));
            p.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], Stroke::new(1.0, col));
        };
        match &self.tool {
            Tool::Select => {}
            Tool::Wire { points } => {
                cross(navy);
                if let Some(&last) = points.last() {
                    let mut all = points.clone();
                    all.extend(l_path(last, at));
                    p.add(Shape::line(all.iter().map(|q| xf.p(*q)).collect(), Stroke::new(xf.len(254_000).max(1.5), navy)));
                }
            }
            Tool::Route { points, layer, .. } => {
                let col = if points.is_empty() { self.layers[self.active_layer].color } else { view::layer_color(pcb::Layer::Copper(*layer), 2) };
                cross(Color32::WHITE);
                if let Some(&last) = points.last() {
                    let mut all = points.clone();
                    all.extend(path45(last, at));
                    let w = xf.len(len(&self.opts.width).unwrap_or(250_000)).max(1.5);
                    let pts: Vec<egui::Pos2> = all.iter().map(|q| xf.p(*q)).collect();
                    for q in &pts {
                        p.circle_filled(*q, w / 2.0, col.gamma_multiply(0.7));
                    }
                    p.add(Shape::line(pts, Stroke::new(w, col.gamma_multiply(0.7))));
                }
            }
            Tool::PlacePart { part, rotation } => {
                if let Some(part) = self.session.library.get(part) {
                    view::symbol_ghost(p, xf, &part.symbol, &Placement { at, rotation: *rotation, mirror: false });
                }
                cross(navy);
            }
            Tool::Power { net } => {
                let ground = net.to_uppercase().contains("GND");
                let style = if ground { sch::PowerStyle::PowerGround } else { sch::PowerStyle::Bar };
                view::power_port(p, xf, &sch::PowerPort { at, net: net.clone(), style, angle: if ground { 270.0 } else { 90.0 }, show_net: true });
            }
            Tool::Label { text } => {
                cross(navy);
                p.text(c, Align2::LEFT_BOTTOM, text, FontId::proportional(xf.len(2_540_000).max(9.0)), Color32::BLACK);
            }
            Tool::Junction => {
                p.circle_filled(c, xf.len(1_016_000).max(2.5), navy);
            }
            Tool::Via => {
                let d = len(&self.opts.via_diameter).unwrap_or(600_000);
                let h = len(&self.opts.via_hole).unwrap_or(300_000);
                p.circle_filled(c, xf.len(d / 2).max(2.0), Color32::from_gray(0xC0));
                p.circle_filled(c, xf.len(h / 2).max(1.0), Color32::from_gray(0x40));
            }
        }
    }

    /// The Components panel: search the library, click a part to place it.
    pub(super) fn components_panel(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut self.opts.search).hint_text("Search parts").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let mut pick = None;
        let placing = match &self.tool {
            Tool::PlacePart { part, .. } => Some(part.as_str()),
            _ => None,
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            for part in self.session.library.search(&self.opts.search) {
                let r = ui.selectable_label(placing == Some(part.id.as_str()), egui::RichText::new(&part.id).strong()).on_hover_text(&part.description);
                if !part.description.is_empty() {
                    ui.weak(&part.description);
                }
                if r.clicked() {
                    pick = Some(part.id.clone());
                }
            }
        });
        if let Some(id) = pick {
            if self.sheet_index().is_none()
                && let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Schematic)
            {
                self.active = i;
            }
            self.opts.last_part = Some(id.clone());
            self.tool = Tool::PlacePart { part: id, rotation: 0.0 };
        }
    }

    /// Properties for the active tool, or for one selected schematic part.
    pub(super) fn tool_properties(&mut self, ui: &mut egui::Ui) {
        if self.tool != Tool::Select {
            ui.strong(self.tool.name());
            egui::Grid::new("tool_props").num_columns(2).show(ui, |ui| {
                match &mut self.tool {
                    Tool::Power { net } => {
                        ui.label("Net");
                        if ui.text_edit_singleline(net).changed() {
                            self.opts.power_net = net.clone();
                        }
                    }
                    Tool::Label { text } => {
                        ui.label("Net Name");
                        if ui.text_edit_singleline(text).changed() {
                            self.opts.label = text.clone();
                        }
                    }
                    Tool::PlacePart { part, rotation } => {
                        ui.label("Part");
                        ui.label(part.as_str());
                        ui.end_row();
                        ui.label("Rotation");
                        ui.label(format!("{rotation:.0} (Space)"));
                    }
                    Tool::Route { net, .. } => {
                        ui.label("Width");
                        ui.text_edit_singleline(&mut self.opts.width);
                        ui.end_row();
                        ui.label("Net");
                        ui.label(net.as_deref().unwrap_or("(from start pad)"));
                    }
                    Tool::Via => {
                        ui.label("Diameter");
                        ui.text_edit_singleline(&mut self.opts.via_diameter);
                        ui.end_row();
                        ui.label("Hole");
                        ui.text_edit_singleline(&mut self.opts.via_hole);
                    }
                    _ => {
                        ui.weak("Click to place, Esc to finish");
                    }
                }
                ui.end_row();
            });
            ui.add_space(8.0);
            return;
        }
        let one = match self.session.selection.as_slice() {
            [Sel::Sheet { sheet, id }] => self.session.project.sheets.get(*sheet).and_then(|s| s.items.iter().find(|i| i.id.0 == *id)).and_then(|i| match &i.kind {
                sch::Kind::Component(c) => Some((*sheet, *id, c.designator.clone(), cf_model::param(&c.params, "Value").unwrap_or_default().to_string())),
                _ => None,
            }),
            [] => {
                ui.weak("Nothing selected");
                return;
            }
            many => {
                ui.weak(format!("{} selected", many.len()));
                return;
            }
        };
        let Some((sheet, id, designator, value)) = one else {
            ui.weak("1 selected");
            return;
        };
        let key = (sheet, id);
        if self.prop_buf.as_ref().is_none_or(|b| b.0 != key) {
            self.prop_buf = Some((key, designator.clone(), value.clone()));
        }
        let mut commit = vec![];
        ui.strong("Component");
        let buf = self.prop_buf.as_mut().unwrap();
        egui::Grid::new("comp_props").num_columns(2).show(ui, |ui| {
            for (name, edit, now) in [("Designator", &mut buf.1, &designator), ("Value", &mut buf.2, &value)] {
                ui.label(name);
                let r = ui.text_edit_singleline(edit);
                if r.lost_focus() && edit != now {
                    commit.push((name, edit.clone()));
                }
                ui.end_row();
            }
        });
        for (name, v) in commit {
            self.engine("sch.set_param", json!({"sheet": sheet, "id": id, "name": name, "value": v}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_grid() {
        assert_eq!(snap(pt(2_600_000, -1_300_000), SHEET_GRID), pt(2_540_000, -2_540_000));
        assert_eq!(snap(pt(124_999, 125_000), BOARD_GRID), pt(0, 250_000));
    }

    #[test]
    fn wire_corners_are_horizontal_first() {
        assert_eq!(l_path(pt(0, 0), pt(10, 5)), vec![pt(10, 0), pt(10, 5)]);
        assert_eq!(l_path(pt(0, 0), pt(0, 5)), vec![pt(0, 5)]);
    }

    #[test]
    fn tracks_bend_at_45() {
        // Longer in x: straight first, then the diagonal.
        assert_eq!(path45(pt(0, 0), pt(10, 4)), vec![pt(6, 0), pt(10, 4)]);
        assert_eq!(path45(pt(0, 0), pt(-3, -10)), vec![pt(0, -7), pt(-3, -10)]);
        assert_eq!(path45(pt(0, 0), pt(5, 5)), vec![pt(5, 5)]);
        assert_eq!(path45(pt(0, 0), pt(7, 0)), vec![pt(7, 0)]);
        for w in [path45(pt(1, 2), pt(40, -17)), path45(pt(1, 2), pt(-9, 60))] {
            let mut prev = if w.len() == 2 { pt(1, 2) } else { continue };
            for q in w {
                let d = q - prev;
                assert!(d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs(), "{d:?}");
                prev = q;
            }
        }
    }

    #[test]
    fn tidy_drops_repeats_and_straight_middles() {
        let t = tidy(&[pt(0, 0), pt(0, 0), pt(5, 0), pt(10, 0), pt(10, 5), pt(10, 5)]);
        assert_eq!(t, vec![pt(0, 0), pt(10, 0), pt(10, 5)]);
        // A path that doubles back keeps its turn.
        assert_eq!(tidy(&[pt(0, 0), pt(10, 0), pt(5, 0)]).len(), 3);
    }
}
