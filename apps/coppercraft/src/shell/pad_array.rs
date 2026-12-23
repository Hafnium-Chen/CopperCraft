//! Place > Pad Array on a board: a dialog for a row, grid or circle of free pads, then a click
//! where the first pad (or the circle's centre) goes, with the pads previewed under the cursor.
//! Placing runs pcb.place.pad_array. In a footprint tab the same menu item places pads in the
//! footprint instead (shell/libdoc.rs).
//! Dev (COPPERCRAFT_CLICKS): `pa:count=4`, `pa:circle=on`, `pa:net=GND` and so on fill the dialog,
//! `pa:place` presses Place.

use super::tools::{Click, Tool};
use super::{DocKind, Shell};
use crate::view;
use coppercraft_model::geom::Point;
use egui::{Color32, Stroke};
use serde_json::{Value, json};

/// The dialog's settings, kept between uses.
pub struct PadArray {
    pub open: bool,
    circle: bool,
    count: String,
    pitch_x: String,
    pitch_y: String,
    rows: String,
    row_x: String,
    row_y: String,
    radius: String,
    from: String,
    step: String,
    turn: bool,
    prefix: String,
    first: String,
    size_x: String,
    size_y: String,
    hole: String,
    shape: &'static str,
    net: Option<String>,
}

impl Default for PadArray {
    fn default() -> Self {
        let s = |v: &str| v.to_string();
        Self { open: false, circle: false, count: s("5"), pitch_x: s("2.54mm"), pitch_y: s("0mm"), rows: s("1"), row_x: s("0mm"), row_y: s("2.54mm"), radius: s("5mm"), from: s("0"), step: String::new(), turn: true, prefix: s("TP"), first: String::new(), size_x: s("1.6mm"), size_y: s("1.6mm"), hole: s("0.8mm"), shape: "round", net: None }
    }
}

const SHAPES: [&str; 4] = ["round", "rect", "octagon", "roundrect"];

/// A length field: a bare number is in the editor's units.
fn length(s: &str, mm: bool) -> Value {
    let t = s.trim();
    match t.parse::<f64>() {
        Ok(v) => json!(format!("{v}{}", if mm { "mm" } else { "mil" })),
        Err(_) => json!(t),
    }
}

impl PadArray {
    /// pcb.place.pad_array's params with the first pad (or the centre) at `at`.
    fn params(&self, board: usize, at: Point, mm: bool) -> Value {
        let n = |s: &str, d: f64| s.trim().parse::<f64>().unwrap_or(d);
        let mut p = json!({"board": board, "at": [at.x, at.y], "count": n(&self.count, 1.0).max(1.0) as usize, "size": [length(&self.size_x, mm), length(&self.size_y, mm)], "shape": self.shape, "prefix": self.prefix.trim(), "net": self.net});
        if self.circle {
            p["radius"] = length(&self.radius, mm);
            p["from"] = json!(n(&self.from, 0.0));
            p["turn"] = json!(self.turn);
            if let Ok(step) = self.step.trim().parse::<f64>() {
                p["step"] = json!(step);
            }
        } else {
            p["pitch"] = json!([length(&self.pitch_x, mm), length(&self.pitch_y, mm)]);
            let rows = n(&self.rows, 1.0).max(1.0) as usize;
            if rows > 1 {
                p["rows"] = json!(rows);
                p["row_pitch"] = json!([length(&self.row_x, mm), length(&self.row_y, mm)]);
            }
        }
        if let Ok(first) = self.first.trim().parse::<u64>() {
            p["first"] = json!(first);
        }
        if !self.hole.trim().is_empty() && self.hole.trim().parse::<f64>() != Ok(0.0) {
            p["hole"] = length(&self.hole, mm);
        }
        p
    }
}

impl Shell {
    /// Place > Pad Array on a board opens the dialog; false for anything else.
    pub(super) fn pad_array_command(&mut self, command: &str) -> bool {
        if command != "pcb.place.pad_array" || self.kind() != DocKind::Pcb || self.board_index().is_none() {
            return false;
        }
        self.pad_array.open = true;
        true
    }

    /// The placing click: put the array down and go back to selecting. Right click goes back to
    /// the dialog.
    pub(super) fn pad_array_click(&mut self, at: Point, click: Click) -> bool {
        if self.tool != Tool::PadArray {
            return false;
        }
        let Some(b) = self.board_index() else { return false };
        match click {
            Click::Right => {
                self.tool = Tool::Select;
                self.pad_array.open = true;
            }
            Click::Left => {
                let p = self.pad_array.params(b, at, self.units_mm);
                self.engine_job("pcb.place.pad_array", p, |shell, placed| {
                    if placed.is_some() {
                        shell.tool = Tool::Select;
                    }
                });
            }
            _ => {}
        }
        true
    }

    /// The pads where they would go, under the cursor.
    pub(super) fn pad_array_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        if self.tool != Tool::PadArray {
            return false;
        }
        let Some(b) = self.board_index() else { return false };
        let ink = Color32::from_rgb(120, 170, 255);
        let font = egui::FontId::proportional(11.0);
        let a = &self.pad_array;
        let params = a.params(b, at, self.units_mm);
        let size = |k: usize| xf.len(super::tools::len(params["size"][k].as_str().unwrap_or_default()).unwrap_or(1_600_000)) / 2.0;
        let (w, h) = (size(0), size(1));
        match coppercraft_engine::commands::pad_array::layout(&params) {
            Ok(spots) => {
                if a.circle {
                    p.circle_stroke(xf.p(at), xf.p(spots[0].0).distance(xf.p(at)), Stroke::new(1.0, ink.gamma_multiply(0.5)));
                }
                for (k, (q, angle)) in spots.iter().enumerate() {
                    let c = xf.p(*q);
                    let stroke = Stroke::new(if k == 0 { 2.0 } else { 1.2 }, ink);
                    if a.shape == "round" && (w - h).abs() < 0.01 {
                        p.circle_stroke(c, w, stroke);
                    } else {
                        // A turned rectangle; the screen's y runs down.
                        let (s, co) = (-angle.to_radians() as f32).sin_cos();
                        let turn = |x: f32, y: f32| c + egui::vec2(x * co - y * s, x * s + y * co);
                        let pts = vec![turn(-w, -h), turn(w, -h), turn(w, h), turn(-w, h)];
                        p.add(egui::Shape::closed_line(pts, stroke));
                    }
                }
                let text = format!("Pad Array: {} pads, click where {} goes (right click: back to the dialog)", spots.len(), if a.circle { "the centre" } else { "the first pad" });
                p.text(xf.p(at) + egui::vec2(12.0, 12.0), egui::Align2::LEFT_TOP, text, font, ink);
            }
            Err(e) => {
                p.text(xf.p(at) + egui::vec2(12.0, 12.0), egui::Align2::LEFT_TOP, e.to_string(), font, Color32::from_rgb(240, 110, 100));
            }
        }
        true
    }

    /// Screenshot hooks: `pa:<field>=<value>` fills the dialog, `pa:place` presses Place.
    pub(super) fn pad_array_dev(&mut self, c: &str) -> bool {
        let Some(c) = c.strip_prefix("pa:") else { return false };
        let a = &mut self.pad_array;
        if c == "place" {
            a.open = false;
            self.tool = Tool::PadArray;
            return true;
        }
        let Some((k, v)) = c.split_once('=') else { return true };
        let v = v.trim().to_string();
        match k {
            "circle" => a.circle = v == "on",
            "turn" => a.turn = v == "on",
            "count" => a.count = v,
            "pitch" => (a.pitch_x, a.pitch_y) = v.split_once(' ').map_or((v.clone(), "0mm".into()), |(x, y)| (x.into(), y.into())),
            "rows" => a.rows = v,
            "row_pitch" => (a.row_x, a.row_y) = v.split_once(' ').map_or(("0mm".into(), v.clone()), |(x, y)| (x.into(), y.into())),
            "radius" => a.radius = v,
            "from" => a.from = v,
            "step" => a.step = v,
            "prefix" => a.prefix = v,
            "first" => a.first = v,
            "size" => (a.size_x, a.size_y) = v.split_once(' ').map_or((v.clone(), v.clone()), |(x, y)| (x.into(), y.into())),
            "hole" => a.hole = v,
            "shape" => a.shape = SHAPES.into_iter().find(|s| *s == v).unwrap_or("round"),
            "net" => a.net = Some(v).filter(|n| !n.is_empty()),
            _ => {}
        }
        true
    }

    pub(super) fn pad_array_window(&mut self, ctx: &egui::Context) {
        if !self.pad_array.open {
            return;
        }
        let Some(b) = self.board_index() else {
            self.pad_array.open = false;
            return;
        };
        let nets: Vec<String> = self.session.project.boards.get(b).map(|b| b.nets.iter().map(|n| n.name.clone()).collect()).unwrap_or_default();
        let (mut open, mut place) = (true, false);
        let a = &mut self.pad_array;
        let field = |ui: &mut egui::Ui, s: &mut String, hint: &str| {
            ui.add(egui::TextEdit::singleline(s).hint_text(hint).desired_width(70.0));
        };
        super::dialog::window(ctx, "Pad Array", super::dialog::Size::Medium).id(egui::Id::unique("pad_array")).open(&mut open).fade_in(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut a.circle, false, "Rows");
                ui.radio_value(&mut a.circle, true, "Circle");
            });
            egui::Grid::new("pad_array_grid").num_columns(2).show(ui, |ui| {
                ui.label("Pads");
                field(ui, &mut a.count, "5");
                ui.end_row();
                if a.circle {
                    ui.label("Radius");
                    field(ui, &mut a.radius, "5mm");
                    ui.end_row();
                    ui.label("First angle");
                    field(ui, &mut a.from, "0");
                    ui.end_row();
                    ui.label("Angle step");
                    field(ui, &mut a.step, "all round");
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut a.turn, "Turn the pads with the circle");
                    ui.end_row();
                } else {
                    ui.label("Pitch X, Y");
                    ui.horizontal(|ui| {
                        field(ui, &mut a.pitch_x, "2.54mm");
                        field(ui, &mut a.pitch_y, "0mm");
                    });
                    ui.end_row();
                    ui.label("Rows");
                    field(ui, &mut a.rows, "1");
                    ui.end_row();
                    ui.label("Row pitch X, Y");
                    ui.horizontal(|ui| {
                        field(ui, &mut a.row_x, "0mm");
                        field(ui, &mut a.row_y, "2.54mm");
                    });
                    ui.end_row();
                }
                ui.label("Names");
                ui.horizontal(|ui| {
                    field(ui, &mut a.prefix, "prefix");
                    field(ui, &mut a.first, "next free");
                });
                ui.end_row();
                ui.label("Size X, Y");
                ui.horizontal(|ui| {
                    field(ui, &mut a.size_x, "1.6mm");
                    field(ui, &mut a.size_y, "1.6mm");
                });
                ui.end_row();
                ui.label("Hole");
                field(ui, &mut a.hole, "none (SMD)");
                ui.end_row();
                ui.label("Shape");
                egui::ComboBox::from_id_salt("pad_array_shape").selected_text(a.shape).show_ui(ui, |ui| {
                    for s in SHAPES {
                        ui.selectable_value(&mut a.shape, s, s);
                    }
                });
                ui.end_row();
                ui.label("Net");
                if let Some(n) = super::net_pick::combo(ui, "pad_array_net", a.net.as_deref(), &nets, Some("No Net")) {
                    a.net = n;
                }
                ui.end_row();
            });
            ui.weak("SMD pads go on the current layer; pads with a hole go through every layer.");
            ui.horizontal(|ui| {
                place = ui.button("Place").clicked();
            });
        });
        if place {
            self.pad_array.open = false;
            self.tool = Tool::PadArray;
        } else if !open {
            self.pad_array.open = false;
        }
    }
}
