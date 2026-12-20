//! Area tools on the board: Fill, Solid Region, board and pour cutouts, keepouts (region, fill
//! and track), the polygon pour settings and the Polygon Pour Manager. Each finished shape is
//! one engine command.

use super::Shell;
use super::tools::{Click, Tool, len, xy};
use crate::view;
use cf_model::geom::Point;
use cf_model::pcb;
use egui::{Color32, Shape, Stroke};
use serde_json::{Value, json};

/// What an area tool makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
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
            Area::Fill | Area::KeepoutFill => "Click two opposite corners",
            Area::KeepoutTrack => "Click each point of the line; right click or double click ends it",
            _ => "Click each corner; click the first again, or right click, to close",
        }
    }

    fn rect(self) -> bool {
        matches!(self, Area::Fill | Area::KeepoutFill)
    }
}

/// Settings the area tools and the pour tool keep between uses.
pub struct Areas {
    /// Net of a fill or solid region on copper.
    pub net: Option<String>,
    /// Keepouts on every layer, not just the active one.
    pub keepout_all: bool,
    pub keepout_width: String,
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
        Self { net: None, keepout_all: true, keepout_width: "0.25mm".into(), clearance: String::new(), remove_islands: true, connect: "relief", spoke_width: String::new(), air_gap: String::new(), manager: false }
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

/// The engine's name for a board layer.
pub fn layer_arg(l: pcb::Layer) -> Value {
    match l {
        pcb::Layer::Copper(n) | pcb::Layer::Plane(n) => json!(n),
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
    /// Start an area tool or the pour manager from a menu or key. False for any other command.
    pub(super) fn area_tool(&mut self, command: &str) -> bool {
        if self.board_index().is_none() {
            return false;
        }
        let kind = match command {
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
            _ => layer_arg(active),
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
                    if kind == Area::Fill {
                        let net = self.areas.net.clone().filter(|_| self.layers.get(self.active_layer).is_some_and(|l| l.id.is_copper()));
                        self.engine("pcb.place.fill", json!({"board": board, "a": lo, "b": hi, "layer": layer, "net": net}));
                    } else {
                        self.engine("pcb.place.keepout", json!({"board": board, "a": lo, "b": hi, "layer": layer}));
                    }
                    self.tool = Tool::Area { kind, points: vec![] };
                }
                _ => self.tool = Tool::Select,
            }
            return true;
        }
        // Polygons close on the first corner, a double click or a right click; a keepout track
        // ends on a right click or double click.
        let close = click != Click::Left || (kind != Area::KeepoutTrack && points.len() >= 3 && points[0] == at);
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
            Area::KeepoutTrack if points.len() >= 2 => {
                self.engine("pcb.place.keepout_track", json!({"board": board, "points": p, "width": self.areas.keepout_width, "layer": layer}));
            }
            _ if points.len() < 3 || kind.rect() || kind == Area::KeepoutTrack => {}
            Area::Region => {
                let net = self.areas.net.clone().filter(|_| self.layers.get(self.active_layer).is_some_and(|l| l.id.is_copper()));
                self.engine("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "net": net}));
            }
            Area::PourCutout => {
                if self.engine("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "kind": "pour_cutout"})).is_some() {
                    self.engine("pcb.pour.repour", json!({"board": board}));
                }
            }
            Area::BoardCutout => {
                if self.engine("pcb.place.region", json!({"board": board, "points": p, "kind": "board_cutout"})).is_some() {
                    self.engine("pcb.pour.repour", json!({"board": board}));
                }
            }
            Area::Keepout => {
                self.engine("pcb.place.region", json!({"board": board, "points": p, "layer": layer, "kind": "keepout"}));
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
            _ if keep => Color32::from_rgb(0xFF, 0x40, 0xC0),
            Area::BoardCutout => Color32::from_rgb(0xFF, 0xD0, 0x40),
            Area::PourCutout => Color32::from_gray(0xE0),
            _ => self.layers.get(self.active_layer).map_or(Color32::WHITE, |l| l.color),
        };
        let st = Stroke::new(1.5, col);
        if kind.rect() {
            if let Some(&a) = points.first() {
                let r = egui::Rect::from_two_pos(xf.p(a), c);
                p.rect_filled(r, 0.0, col.gamma_multiply(0.35));
                p.rect_stroke(r, 0.0, st, egui::StrokeKind::Middle);
            }
        } else {
            let mut pts: Vec<egui::Pos2> = points.iter().map(|q| xf.p(*q)).collect();
            pts.push(c);
            if *kind == Area::KeepoutTrack {
                let w = len(&self.areas.keepout_width).map_or(1.5, |w| xf.len(w).max(1.5));
                p.add(Shape::line(pts, Stroke::new(w, col.gamma_multiply(0.7))));
            } else {
                if pts.len() >= 3 {
                    p.add(Shape::convex_polygon(pts.clone(), col.gamma_multiply(0.2), Stroke::NONE));
                    p.extend(Shape::dashed_line(&[c, pts[0]], Stroke::new(1.0, col), 6.0, 4.0));
                }
                p.add(Shape::line(pts, st));
            }
            if let Some(first) = points.first().filter(|f| **f == at && points.len() >= 3) {
                p.circle_stroke(xf.p(*first), 7.0, Stroke::new(1.5, Color32::WHITE));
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
                    egui::ComboBox::from_id_salt("area_net").selected_text(a.net.as_deref().unwrap_or("No Net")).show_ui(ui, |ui| {
                        ui.selectable_value(&mut a.net, None, "No Net");
                        for n in nets {
                            ui.selectable_value(&mut a.net, Some(n.clone()), n);
                        }
                    });
                    ui.end_row();
                }
                Area::KeepoutTrack => {
                    ui.label("Width");
                    ui.text_edit_singleline(&mut a.keepout_width);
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

    /// Tools > Polygon Pours > Polygon Manager (T,G,M): every pour on the board, with repour,
    /// select and delete.
    pub(super) fn pour_manager(&mut self, ctx: &egui::Context) {
        if !self.areas.manager {
            return;
        }
        let Some(board) = self.board_index() else { return };
        let Some(b) = self.session.project.boards.get(board) else { return };
        let copper = b.stack.copper_count().max(2);
        let rows: Vec<(u64, String, String, String, u32, bool, usize)> = b
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                pcb::Kind::Pour(p) => Some((i.id.0, p.name.clone(), p.net.and_then(|n| b.net_name(n)).unwrap_or("No Net").to_string(), view::layer_name(p.layer, copper), p.order, p.remove_islands, p.fill.len())),
                _ => None,
            })
            .collect();
        let (mut open, mut act): (bool, Option<(&str, u64)>) = (true, None);
        egui::Window::new("Polygon Pour Manager").id(egui::Id::unique("pour_manager")).open(&mut open).collapsible(false).fade_in(false).min_width(560.0).show(ctx, |ui| {
            if rows.is_empty() {
                ui.label("No polygon pours on this board. Place one with Place > Polygon Pour.");
            }
            egui::Grid::new("pour_grid").striped(true).num_columns(7).show(ui, |ui| {
                for h in ["Name", "Net", "Layer", "Order", "Islands", "Pieces", ""] {
                    ui.strong(h);
                }
                ui.end_row();
                for (id, name, net, layer, order, islands, pieces) in &rows {
                    ui.label(name);
                    ui.label(net);
                    ui.label(layer);
                    ui.label(order.to_string());
                    ui.label(if *islands { "removed" } else { "kept" });
                    ui.label(pieces.to_string());
                    ui.horizontal(|ui| {
                        for (label, what) in [("Repour", "repour"), ("Select", "select"), ("Delete", "delete")] {
                            if ui.small_button(label).clicked() {
                                act = Some((what, *id));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            ui.separator();
            if ui.button("Repour All").clicked() {
                act = Some(("repour_all", 0));
            }
        });
        self.areas.manager = open;
        match act {
            Some(("repour", id)) => {
                self.engine("pcb.pour.repour", json!({"board": board, "id": id}));
            }
            Some(("repour_all", _)) => {
                self.engine("pcb.pour.repour", json!({"board": board}));
            }
            Some(("select", id)) => {
                let _ = self.session.run("edit.select", json!({"items": [{"in": "board", "board": board, "id": id}]}));
            }
            Some(("delete", id)) => {
                self.engine("pcb.pour.remove", json!({"board": board, "id": id}));
            }
            _ => {}
        }
    }
}
