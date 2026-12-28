//! Area tools on the board: Line, Rectangle, Fill, Solid Region, board and pour cutouts, keepouts (region, fill
//! and track), the polygon pour settings and the Polygon Pour Manager. Each finished shape is
//! one engine command.

use super::Shell;
use super::tools::{Click, Tool, len, xy};
use crate::view::{self, on_board};
use coppercraft_model::geom::Point;
use coppercraft_model::pcb;
use egui::{Color32, Shape, Stroke};
use serde_json::{Value, json};

/// What an area tool makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// A plain line, and the outline of a rectangle, on the active layer.
    Line,
    Rectangle,
    /// A rectangle on the active layer, from two corners.
    Fill,
    /// A polygon on the active layer.
    Region,
    /// An area pours on the active copper layer leave empty.
    PourCutout,
    /// A hole through the board.
    BoardCutout,
    /// Keepout polygon, rectangle and line.
    Keepout,
    KeepoutFill,
    KeepoutTrack,
}

impl Area {
    pub fn name(self) -> &'static str {
        match self {
            Area::Line => "Line",
            Area::Rectangle => "Rectangle",
            Area::Fill => "Fill",
            Area::Region => "Solid Region",
            Area::PourCutout => "Polygon Pour Cutout",
            Area::BoardCutout => "Solid Region (Board Cutout)",
            Area::Keepout => "Keepout Region",
            Area::KeepoutFill => "Keepout Fill",
            Area::KeepoutTrack => "Keepout Track",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Area::Rectangle | Area::Fill | Area::KeepoutFill => "Click two opposite corners, or drag from one to the other",
            Area::Line | Area::KeepoutTrack => "Click each point of the line; right click or double click ends it",
            _ => "Click each corner; click the first again, or right click, to close",
        }
    }

    pub(super) fn rect(self) -> bool {
        matches!(self, Area::Rectangle | Area::Fill | Area::KeepoutFill)
    }

    /// A line through its points, which never closes into a shape.
    pub(super) fn open(self) -> bool {
        matches!(self, Area::Line | Area::KeepoutTrack)
    }
}

/// Settings the area tools and the pour tool keep between uses.
pub struct Areas {
    /// Net of a fill or solid region on copper.
    pub net: Option<String>,
    /// Keepouts on every layer, not just the active one.
    pub keepout_all: bool,
    pub keepout_width: String,
    /// Width of a plain line or rectangle.
    pub line_width: String,
    /// Polygon pour settings, empty for the board rule.
    pub clearance: String,
    pub remove_islands: bool,
    /// "relief", "relief45", "direct" or "none".
    pub connect: &'static str,
    pub spoke_width: String,
    pub air_gap: String,
    /// The Polygon Pour Manager is open.
    pub manager: bool,
}

impl Default for Areas {
    fn default() -> Self {
        Self { net: None, keepout_all: true, keepout_width: "0.25mm".into(), line_width: "0.25mm".into(), clearance: String::new(), remove_islands: true, connect: "relief", spoke_width: String::new(), air_gap: String::new(), manager: false }
    }
}

impl Areas {
    /// The `settings` object for pcb.pour.add: only what was set.
    pub fn pour_settings(&self) -> Value {
        let mut s = json!({"remove_islands": self.remove_islands, "connect": self.connect});
        for (k, v) in [("clearance", &self.clearance), ("spoke_width", &self.spoke_width), ("air_gap", &self.air_gap)] {
            if !v.trim().is_empty() {
                s[k] = json!(v.trim());
            }
        }
        s
    }
}

/// The engine's name for a board layer. It numbers copper from the top, so an internal plane goes by
/// its place in `copper`, the board's copper layers ([`Shell::layer_arg`] has them).
pub fn layer_arg(l: pcb::Layer, copper: &[pcb::Layer]) -> Value {
    match l {
        pcb::Layer::Copper(n) => json!(n),
        pcb::Layer::Plane(n) => json!(coppercraft_model::copper::position(copper, l).unwrap_or(n.into())),
        pcb::Layer::TopOverlay => json!("top_silk"),
        pcb::Layer::BottomOverlay => json!("bottom_silk"),
        pcb::Layer::TopPaste => json!("top_paste"),
        pcb::Layer::BottomPaste => json!("bottom_paste"),
        pcb::Layer::TopSolder => json!("top_solder"),
        pcb::Layer::BottomSolder => json!("bottom_solder"),
        pcb::Layer::Mechanical(n) => json!(format!("mechanical{n}")),
        pcb::Layer::KeepOut => json!("all"),
        pcb::Layer::DrillGuide => json!("drill_guide"),
        pcb::Layer::DrillDrawing => json!("drill_drawing"),
        pcb::Layer::MultiLayer => json!("multilayer"),
    }
}

const CONNECT: [(&str, &str); 4] = [("relief", "Relief, 90"), ("relief45", "Relief, 45"), ("direct", "Direct"), ("none", "No connect")];

impl Shell {
    /// The engine's name for layer `l` of the active board.
    pub(super) fn layer_arg(&self, l: pcb::Layer) -> Value {
        layer_arg(l, &self.be_board().map(coppercraft_model::copper::layers).unwrap_or_default())
    }

    /// Start an area tool or the pour manager from a menu or key. False for any other command.
    pub(super) fn area_tool(&mut self, command: &str) -> bool {
        if self.board_index().is_none() {
            return false;
        }
        let kind = match command {
            "pcb.place.line" => Area::Line,
            "pcb.place.rectangle" => Area::Rectangle,
            "pcb.place.fill" => Area::Fill,
            "pcb.place.solid_region" => Area::Region,
            "pcb.place.solid_region_board_cutout" => Area::BoardCutout,
            "pcb.place.polygon_pour_cutout" => Area::PourCutout,
            "pcb.place.keepout.region" => Area::Keepout,
            "pcb.place.keepout.fill" => Area::KeepoutFill,
            "pcb.place.keepout.track" => Area::KeepoutTrack,
            "pcb.tools.polygon_pours.polygon_manager" => {
                self.areas.manager = true;
                return true;
            }
            _ => return false,
        };
        self.show_panel("view.panel.properties");
        self.tool = Tool::Area { kind, points: vec![] };
        true
    }

    /// The layer an area goes on, as the engine names it.
    fn area_layer(&self, kind: Area) -> Value {
        let active = self.layers.get(self.active_layer).map_or(pcb::Layer::Copper(0), |l| l.id);
        match kind {
            Area::Keepout | Area::KeepoutFill | Area::KeepoutTrack if self.areas.keepout_all || !active.is_copper() => json!("all"),
            Area::PourCutout if !active.is_copper() => json!(0),
            _ => self.layer_arg(active),
        }
    }

    /// A click with an area tool. False when the tool is not one.
    pub(super) fn area_tool_click(&mut self, at: Point, click: Click) -> bool {
        let Tool::Area { kind, mut points } = self.tool.clone() else { return false };
        let Some(board) = self.board_index() else { return false };
        let layer = self.area_layer(kind);
        if kind.rect() {
            match (click, points.first()) {
                (Click::Left, None) => self.tool = Tool::Area { kind, points: vec![at] },
                (Click::Left, Some(&a)) => {
                    let (lo, hi) = ([a.x.min(at.x), a.y.min(at.y)], [a.x.max(at.x), a.y.max(at.y)]);
                    if kind == Area::Rectangle {
                        self.engine_start("pcb.place.rectangle", json!({"board": board, "a": lo, "b": hi, "layer": layer, "width": self.areas.line_width}));
                    } else if kind == Area::Fill {
                        let net = self.areas.net.clone().filter(|_| self.layers.get(self.active_layer).is_some_and(|l| l.id.is_copper()));
                        self.engine_start("pcb.place.fill", json!({"board": board, "a": lo, "b": hi, "layer": layer, "net": net}));
                    } else {
                        self.engine_start("pcb.place.keepout", json!({"board": board, "a": lo, "b": hi, "layer": layer}));
                    }
                    self.tool = Tool::Area { kind, points: vec![] };
                }
                _ => self.tool = Tool::Select,
            }
            return true;
        }
        // Polygons close on the first corner, a double click or a right click; a line ends on
        // a right click or double click.
        let close = click != Click::Left || (!kind.open() && points.len() >= 3 && points[0] == at);
        if !close {
            if points.last() != Some(&at) {
                points.push(at);
            }
            self.tool = Tool::Area { kind, points };
            return true;
        }
        if points.is_empty() {
            self.tool = Tool::Select;
            return true;
        }
        self.area_finish();
        true
    }

    /// Finish the area in progress (Esc or a closing click). Too few points does nothing.
    pub(super) fn area_finish(&mut self) {
        let Tool::Area { kind, points } = self.tool.clone() else { return };
        let board = self.board_index().unwrap_or(0);
        let layer = self.area_layer(kind);
        self.tool = Tool::Area { kind, points: vec![] };
        let p = xy(&points);
        match kind {
            Area::Line if points.len() >= 2 => {
                self.engine_start("pcb.place.drawing_line", json!({"board": board, "points": p, "width": self.areas.line_width, "layer": layer}));
            }
            Area::KeepoutTrack if points.len() >= 2 => {
                self.engine_start("pcb.place.keepout_track", json!({"board": board, "points": p, "width": self.areas.keepout_width, "layer": layer}));
            }
            _ if points.len() < 3 || kind.rect() || kind.open() => {}
            Area::Region => {
                let net = self.areas.net.clone().filter(|_| self.layers.get(self.active_layer).is_some_and(|l| l.id.is_copper()));
                self.engine_start("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "net": net}));
            }
            Area::PourCutout => {
                self.engine_start("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "kind": "pour_cutout"}));
            }
            Area::BoardCutout => {
                self.engine_start("pcb.place.region", json!({"board": board, "points": p, "kind": "board_cutout"}));
            }
            Area::Keepout => {
                self.engine_start("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "kind": "keepout"}));
            }
            _ => {}
        }
    }

    /// The preview at the snapped cursor. False when the tool is not an area tool.
    pub(super) fn area_tool_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let Tool::Area { kind, points } = &self.tool else { return false };
        let c = xf.p(at);
        let keep = matches!(kind, Area::Keepout | Area::KeepoutFill | Area::KeepoutTrack);
        let col = match kind {
            _ if keep => on_board(Color32::from_rgb(0xFF, 0x40, 0xC0)),
            Area::BoardCutout => on_board(Color32::from_rgb(0xFF, 0xD0, 0x40)),
            Area::PourCutout => on_board(Color32::from_gray(0xE0)),
            _ => self.layers.get(self.active_layer).map_or(Color32::WHITE, |l| l.color),
        };
        let st = Stroke::new(1.5, col);
        let line = |width: &str| Stroke::new(len(width).map_or(1.5, |w| xf.len(w).max(1.5)), col.gamma_multiply(0.7));
        if kind.rect() {
            if let Some(&a) = points.first() {
                let r = egui::Rect::from_two_pos(xf.p(a), c);
                if *kind == Area::Rectangle {
                    p.rect_stroke(r, 0.0, line(&self.areas.line_width), egui::StrokeKind::Middle);
                } else {
                    p.rect_filled(r, 0.0, col.gamma_multiply(0.35));
                    p.rect_stroke(r, 0.0, st, egui::StrokeKind::Middle);
                }
            }
        } else {
            let mut pts: Vec<egui::Pos2> = points.iter().map(|q| xf.p(*q)).collect();
            pts.push(c);
            if kind.open() {
                p.add(Shape::line(pts, line(if keep { &self.areas.keepout_width } else { &self.areas.line_width })));
            } else {
                if pts.len() >= 3 {
                    p.add(Shape::convex_polygon(pts.clone(), col.gamma_multiply(0.2), Stroke::NONE));
                    p.extend(Shape::dashed_line(&[c, pts[0]], Stroke::new(1.0, col), 6.0, 4.0));
                }
                p.add(Shape::line(pts, st));
            }
            if let Some(first) = points.first().filter(|f| **f == at && points.len() >= 3 && !kind.open()) {
                p.circle_stroke(xf.p(*first), 7.0, Stroke::new(1.5, on_board(Color32::WHITE)));
            }
        }
        p.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], Stroke::new(1.0, col));
        p.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], Stroke::new(1.0, col));
        true
    }

    /// Properties for an area tool. False when the tool is not one.
    pub(super) fn area_tool_props(&mut self, ui: &mut egui::Ui) -> bool {
        let Tool::Area { kind, .. } = self.tool else { return false };
        let nets: Vec<String> = self.board_index().and_then(|b| self.session.project.boards.get(b)).map(|b| b.nets.iter().map(|n| n.name.clone()).collect()).unwrap_or_default();
        let active = self.layers.get(self.active_layer).map(|l| (l.name, l.id.is_copper())).unwrap_or(("Top Layer", true));
        ui.strong(kind.name());
        ui.weak(kind.hint());
        let a = &mut self.areas;
        egui::Grid::new("area_props").num_columns(2).show(ui, |ui| {
            ui.label("Layer");
            match kind {
                Area::BoardCutout => ui.label("Every layer (cuts the board)"),
                Area::Keepout | Area::KeepoutFill | Area::KeepoutTrack => {
                    ui.checkbox(&mut a.keepout_all, "All layers");
                    ui.end_row();
                    ui.label("");
                    ui.weak(if a.keepout_all || !active.1 { "Keep-Out Layer".to_string() } else { format!("{} only", active.0) })
                }
                Area::PourCutout if !active.1 => ui.label("Top Layer (pick a copper layer below)"),
                _ => ui.label(format!("{} (the active layer)", active.0)),
            };
            ui.end_row();
            match kind {
                Area::Fill | Area::Region if active.1 => {
                    ui.label("Net");
                    if let Some(n) = super::net_pick::combo(ui, "area_net", a.net.as_deref(), &nets, Some("No Net")) {
                        a.net = n;
                    }
                    ui.end_row();
                }
                Area::Line | Area::Rectangle | Area::KeepoutTrack => {
                    ui.label("Width");
                    ui.text_edit_singleline(if kind == Area::KeepoutTrack { &mut a.keepout_width } else { &mut a.line_width });
                    ui.end_row();
                }
                _ => {}
            }
        });
        ui.add_space(8.0);
        true
    }

    /// The pour tool's extra settings, below its net and layer.
    pub(super) fn pour_props(&mut self, ui: &mut egui::Ui) {
        let a = &mut self.areas;
        egui::Grid::new("pour_props").num_columns(2).show(ui, |ui| {
            ui.label("Clearance");
            ui.add(egui::TextEdit::singleline(&mut a.clearance).hint_text("board rule"));
            ui.end_row();
            ui.label("Islands");
            ui.checkbox(&mut a.remove_islands, "Remove dead copper");
            ui.end_row();
            ui.label("Pad connect");
            egui::ComboBox::from_id_salt("pour_connect").selected_text(CONNECT.iter().find(|c| c.0 == a.connect).map_or("", |c| c.1)).show_ui(ui, |ui| {
                for (k, label) in CONNECT {
                    ui.selectable_value(&mut a.connect, k, label);
                }
            });
            ui.end_row();
            if a.connect.starts_with("relief") {
                ui.label("Spoke width");
                ui.add(egui::TextEdit::singleline(&mut a.spoke_width).hint_text("board rule"));
                ui.end_row();
                ui.label("Air gap");
                ui.add(egui::TextEdit::singleline(&mut a.air_gap).hint_text("board rule"));
                ui.end_row();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An imported board counts its internal planes apart from its other copper, and the engine
    /// numbers copper layers from the top, so what is drawn on a plane goes to its place in the stack.
    #[test]
    fn drawing_on_an_internal_plane_goes_to_its_place_in_the_stack() {
        use coppercraft_model::pcb::{Layer, LayerStack, StackKind, StackLayer};
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("pcb.outline.rect", json!({"a": [0, 0], "b": ["60mm", "30mm"]})).unwrap();
        s.active = s.docs.iter().position(|d| d.kind == super::super::DocKind::Pcb).unwrap();
        let sl = |layer, kind| StackLayer { layer: Some(layer), name: format!("{layer:?}"), kind, thickness: 35_000, material: String::new(), dielectric_constant: None, ply: None, altium: None };
        let copper = [Layer::Copper(0), Layer::Plane(0), Layer::Plane(1), Layer::Copper(3)];
        s.session.project.boards[0].stack = LayerStack { layers: copper.map(|l| sl(l, if matches!(l, Layer::Plane(_)) { StackKind::Plane } else { StackKind::Signal })).into() };
        assert_eq!(copper.map(|l| s.layer_arg(l)), [json!(0), json!(1), json!(2), json!(3)]);
        assert_eq!(s.layer_arg(Layer::TopOverlay), json!("top_silk"));

        s.active_layer = s.layers.iter().position(|l| l.id == Layer::Copper(0)).unwrap();
        s.layers[s.active_layer].id = Layer::Plane(1);
        let corner = |x: i64, y: i64| Point { x: x * 1_000_000, y: y * 1_000_000 };
        s.tool = Tool::Area { kind: Area::Fill, points: vec![corner(5, 5)] };
        assert!(s.area_tool_click(corner(10, 10), Click::Left));
        s.tool = Tool::Pour { points: vec![corner(20, 5), corner(30, 5), corner(30, 15)] };
        s.board_finish();
        let on: Vec<Layer> = s.session.project.boards[0].items.iter().filter_map(|i| match &i.kind {
            pcb::Kind::Fill { layer, .. } => Some(*layer),
            pcb::Kind::Pour(p) => Some(p.layer),
            _ => None,
        }).collect();
        // They are on the layer whose tab they were drawn under (#839).
        assert_eq!(on, [Layer::Plane(1); 2], "{:?}", s.messages.last());
    }

    fn on_layer(l: pcb::Layer) -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.home.active = false;
        s.active = s.docs.iter().position(|d| d.kind == super::super::DocKind::Pcb).unwrap();
        s.active_layer = s.layers.iter().position(|x| x.id == l).unwrap();
        s
    }

    fn at(x: i64, y: i64) -> Point {
        Point { x: x * 1_000_000, y: y * 1_000_000 }
    }

    /// Each drawing tool puts what it draws on the current layer, on no net, in one undo step (#1143).
    #[test]
    fn every_drawing_tool_draws_on_the_current_layer() {
        use coppercraft_model::pcb::Layer;
        let tools = [
            ("pcb.place.line", 3),
            ("pcb.place.rectangle", 2),
            ("pcb.place.arc", 3),
            ("pcb.place.arc.arc_edge", 2),
            ("pcb.place.arc.arc_any_angle", 3),
            ("pcb.place.arc.full_circle", 2),
            ("pcb.place.fill", 2),
            ("pcb.place.solid_region", 3),
            ("pcb.place.string", 1),
            ("pcb.place.text_frame", 2),
        ];
        for l in [Layer::Mechanical(1), Layer::TopOverlay, Layer::BottomOverlay, Layer::TopPaste, Layer::BottomSolder, Layer::Copper(0), Layer::Copper(1)] {
            for (tool, clicks) in tools {
                let mut s = on_layer(l);
                s.dispatch(tool);
                for p in [at(20, 20), at(40, 35), at(40, 50)].into_iter().take(clicks) {
                    s.any_click(p, Click::Left, 1_000);
                }
                if matches!(tool, "pcb.place.line" | "pcb.place.solid_region") {
                    s.any_click(at(40, 50), Click::Right, 1_000);
                }
                let items = &s.session.project.boards[0].items;
                assert!(!items.is_empty(), "{tool} on {l:?} drew nothing: {:?}", s.messages.last());
                for i in items {
                    let on = match &i.kind {
                        pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } | pcb::Kind::Fill { layer, .. } | pcb::Kind::Region { layer, .. } => *layer,
                        pcb::Kind::Text(t) => t.layer,
                        k => panic!("{tool}: {k:?}"),
                    };
                    assert_eq!((on, i.net), (l, None), "{tool}");
                }
                assert_eq!(s.layers[s.active_layer].id, l, "{tool}: the current layer stays");
                s.dispatch("edit.undo");
                assert!(s.session.project.boards[0].items.is_empty(), "{tool} on {l:?}: one undo");
            }
        }
    }

    /// P,L and P,R on a board.
    #[test]
    fn the_chords_pick_up_the_line_and_rectangle_tools() {
        for (keys, area) in [(["P", "L"], Area::Line), (["P", "R"], Area::Rectangle)] {
            let mut s = on_layer(pcb::Layer::Mechanical(1));
            let command = keys.iter().filter_map(|k| s.press_text(k)).last().expect("a command");
            s.dispatch(&command);
            assert_eq!(s.tool, Tool::Area { kind: area, points: vec![] });
        }
    }

    /// The routing tool never moves to Top copper by itself: it names a layer to pick.
    #[test]
    fn routing_from_a_mechanical_layer_is_refused_and_names_a_layer() {
        let mut s = on_layer(pcb::Layer::Mechanical(1));
        s.dispatch("pcb.route.interactive");
        s.any_click(at(20, 20), Click::Left, 1_000);
        assert!(s.live.is_none());
        let said = s.messages.last().unwrap().clone();
        assert!(said.contains("Mechanical 1") && said.contains("Top Layer"), "{said}");
        assert_eq!(s.notice, "Pick Top Layer to route: Mechanical 1 is not copper", "the status bar says it");
        assert!(matches!(&s.tool, Tool::Route { points, .. } if points.is_empty()), "the tool stays in hand");
        s.active_layer = s.layers.iter().position(|l| l.id == pcb::Layer::Copper(1)).unwrap();
        s.any_click(at(20, 20), Click::Left, 1_000);
        assert!(s.live.is_some() && matches!(s.tool, Tool::Route { layer: 1, .. }));
        assert_eq!(s.notice, "");
    }

    /// "Pick Top Layer to route" goes when another layer is picked or the tool is put down.
    #[test]
    fn the_line_about_a_layer_that_cannot_be_routed_on_does_not_stay() {
        let draw = |s: &mut Shell| {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(Default::default(), |ui| s.status_bar(ui));
            out.textures_delta.clear();
            s.notice.clone()
        };
        let refused = || {
            let mut s = on_layer(pcb::Layer::Mechanical(1));
            s.dispatch("pcb.route.interactive");
            s.any_click(at(20, 20), Click::Left, 1_000);
            s
        };
        let mut s = refused();
        assert!(draw(&mut s).starts_with("Pick Top Layer"), "it stays until something changes");
        s.active_layer = s.layers.iter().position(|l| l.id == pcb::Layer::Copper(1)).unwrap();
        assert_eq!(draw(&mut s), "");
        let mut s = refused();
        s.tool = Tool::Select;
        assert_eq!(draw(&mut s), "");
        s.notice = "Sent R1 to Parts".into();
        assert_eq!(draw(&mut s), "Sent R1 to Parts", "other lines stay");
    }
}
