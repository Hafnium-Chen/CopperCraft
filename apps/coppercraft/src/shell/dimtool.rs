//! Place > Dimension: Linear (two points, then where the line goes), Angular (the corner, a
//! point on each leg, then the arc radius), Radial (the center, a point on the edge, then where
//! the label goes) and Leader (the arrow tip, any bends, right click to finish). One engine
//! command per dimension; it lands on the active layer when that is a mechanical layer, else
//! Mechanical 1.

use super::Shell;
use super::tools::{Click, Tool};
use crate::view;
use cf_model::geom::{Point, to_mm};
use cf_model::pcb;
use egui::{Color32, Stroke};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Auto,
    Horizontal,
    Vertical,
    Aligned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Linear,
    Angular,
    Radial,
    Leader,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Linear => "Linear Dimension",
            Kind::Angular => "Angular Dimension",
            Kind::Radial => "Radial Dimension",
            Kind::Leader => "Leader Dimension",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Kind::Linear => "Click the two points to measure, then where the dimension line goes. Right click starts over.",
            Kind::Angular => "Click the corner, a point on each leg (counter-clockwise), then where the arc goes. Right click starts over.",
            Kind::Radial => "Click the center, a point on the edge, then where the label goes. Right click starts over.",
            Kind::Leader => "Click the arrow tip, then each bend; right click places the text at the last point.",
        }
    }

    /// The prompt after `n` clicks.
    fn prompt(self, n: usize) -> &'static str {
        match (self, n) {
            (Kind::Linear, 0) => "click the first point",
            (Kind::Linear, 1) => "click the second point",
            (Kind::Linear, _) => "click where the dimension line goes",
            (Kind::Angular, 0) => "click the corner",
            (Kind::Angular, 1) => "click a point on the first leg",
            (Kind::Angular, 2) => "click a point on the second leg (counter-clockwise from the first)",
            (Kind::Angular, _) => "click where the arc goes",
            (Kind::Radial, 0) => "click the center",
            (Kind::Radial, 1) => "click a point on the edge",
            (Kind::Radial, _) => "click where the label goes",
            (Kind::Leader, 0) => "click the arrow tip",
            (Kind::Leader, _) => "click the next bend, or right click to place the text here",
        }
    }
}

pub struct DimTool {
    pub kind: Kind,
    pub diameter: bool,
    pub note: String,
    pub dir: Dir,
    pub unit: &'static str,
    pub precision: usize,
}

impl Default for DimTool {
    fn default() -> Self {
        Self { kind: Kind::Linear, diameter: false, note: "NOTE".into(), dir: Dir::Auto, unit: "mm", precision: 2 }
    }
}

/// The direction measured along (a unit vector) for points `a` and `b`.
fn along(dir: Dir, a: Point, b: Point) -> (f64, f64) {
    let (dx, dy) = ((b - a).x as f64, (b - a).y as f64);
    match dir {
        Dir::Horizontal => (1.0, 0.0),
        Dir::Vertical => (0.0, 1.0),
        Dir::Auto if dx.abs() >= dy.abs() => (1.0, 0.0),
        Dir::Auto => (0.0, 1.0),
        Dir::Aligned => {
            let h = dx.hypot(dy).max(1.0);
            (dx / h, dy / h)
        }
    }
}

impl Shell {
    pub(super) fn dim_tool(&mut self, command: &str) -> bool {
        let kind = match command {
            "pcb.place.dimension" | "pcb.place.dimension.linear_dimension_quick" => Kind::Linear,
            "pcb.place.dimension.angular_dimension" => Kind::Angular,
            "pcb.place.dimension.radial_dimension" => Kind::Radial,
            "pcb.place.dimension.leader_dimension" => Kind::Leader,
            _ => return false,
        };
        if self.board_index().is_none() {
            return false;
        }
        self.dimtool.kind = kind;
        self.show_panel("view.panel.properties");
        self.tool = Tool::Dimension { points: vec![] };
        self.messages.push(format!("{}: {}", kind.title(), kind.prompt(0)));
        true
    }

    fn dim_layer(&self) -> serde_json::Value {
        match self.layers.get(self.active_layer).map(|l| l.id) {
            Some(l @ pcb::Layer::Mechanical(_)) => super::areas::layer_arg(l),
            _ => json!("mechanical1"),
        }
    }

    /// The offset the engine wants, for the cursor at `c`: the distance from `a` along the left normal.
    fn dim_offset(u: (f64, f64), a: Point, b: Point, c: Point) -> i64 {
        // Horizontal and vertical measure in +u whatever the click order; the engine starts from the lower point.
        let s = if (b - a).x as f64 * u.0 + (b - a).y as f64 * u.1 < 0.0 { b } else { a };
        let n = (-u.1, u.0);
        ((c - s).x as f64 * n.0 + (c - s).y as f64 * n.1).round() as i64
    }

    pub(super) fn dim_click(&mut self, at: Point, click: Click) -> bool {
        let Tool::Dimension { mut points } = self.tool.clone() else { return false };
        let Some(board) = self.board_index() else { return false };
        let kind = self.dimtool.kind;
        let p = |q: &Point| json!([q.x, q.y]);
        if click == Click::Right {
            if kind == Kind::Leader && points.len() >= 2 {
                let pts: Vec<_> = points.iter().map(p).collect();
                self.engine("pcb.place.dimension.leader_dimension", json!({"board": board, "points": pts, "text": self.dimtool.note, "layer": self.dim_layer()}));
            }
            self.tool = if points.is_empty() { Tool::Select } else { Tool::Dimension { points: vec![] } };
            return true;
        }
        if points.last() == Some(&at) {
            return true;
        }
        let (layer, unit, precision) = (self.dim_layer(), self.dimtool.unit, self.dimtool.precision);
        match (kind, points.as_slice()) {
            (Kind::Linear, [a, b]) => {
                let (a, b) = (*a, *b);
                let u = along(self.dimtool.dir, a, b);
                let dir = match self.dimtool.dir {
                    Dir::Aligned => "aligned",
                    _ if u.0 == 1.0 => "horizontal",
                    _ => "vertical",
                };
                let offset = Self::dim_offset(u, a, b, at);
                self.engine("pcb.place.dimension", json!({"board": board, "a": p(&a), "b": p(&b), "direction": dir, "offset": offset, "layer": layer, "unit": unit, "precision": precision}));
                self.tool = Tool::Dimension { points: vec![] };
            }
            (Kind::Angular, [c, a, b]) => {
                let radius = ((at - *c).x as f64).hypot((at - *c).y as f64).round() as i64;
                self.engine("pcb.place.dimension.angular_dimension", json!({"board": board, "center": p(c), "a": p(a), "b": p(b), "radius": radius, "layer": layer, "precision": precision.min(2)}));
                self.tool = Tool::Dimension { points: vec![] };
            }
            (Kind::Radial, [c, e]) => {
                self.engine("pcb.place.dimension.radial_dimension", json!({"board": board, "center": p(c), "point": p(e), "at": p(&at), "diameter": self.dimtool.diameter, "layer": layer, "unit": unit, "precision": precision}));
                self.tool = Tool::Dimension { points: vec![] };
            }
            _ => {
                points.push(at);
                self.messages.push(format!("{}: {}", kind.title(), kind.prompt(points.len())));
                self.tool = Tool::Dimension { points };
            }
        }
        true
    }

    pub(super) fn dim_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let Tool::Dimension { points } = &self.tool else { return false };
        let col = Color32::from_rgb(0xE0, 0x60, 0xE0);
        let st = Stroke::new(1.2, col);
        let font = egui::FontId::proportional(12.0);
        let dist = |a: Point, b: Point| ((b - a).x as f64).hypot((b - a).y as f64);
        let deg = |c: Point, q: Point| ((q - c).y as f64).atan2((q - c).x as f64);
        match (self.dimtool.kind, points.as_slice()) {
            (_, []) => {
                p.circle_stroke(xf.p(at), 4.0, st);
                return true;
            }
            (Kind::Angular, [c, rest @ ..]) => {
                for q in rest.iter().chain((rest.len() < 2).then_some(&at)) {
                    p.line_segment([xf.p(*c), xf.p(*q)], st);
                }
                if let [a, b] = rest {
                    let (sa, sb) = (deg(*c, *a), deg(*c, *b));
                    let sweep = (sb - sa).rem_euclid(std::f64::consts::TAU);
                    let r = dist(*c, at);
                    let pts: Vec<_> = (0..=48).map(|i| sa + sweep * i as f64 / 48.0).map(|t| xf.p(*c + cf_model::geom::pt((r * t.cos()) as i64, (r * t.sin()) as i64))).collect();
                    p.add(egui::Shape::line(pts, st));
                    p.text(xf.p(at) + egui::vec2(10.0, -14.0), egui::Align2::LEFT_BOTTOM, format!("{:.1} deg", sweep.to_degrees()), font, col);
                }
                return true;
            }
            (Kind::Radial, [c, rest @ ..]) => {
                let e = rest.first().copied().unwrap_or(at);
                let r = dist(*c, e);
                p.circle_stroke(xf.p(*c), xf.len(r as i64), Stroke::new(1.0, col.gamma_multiply(0.5)));
                p.line_segment([xf.p(*c), xf.p(e)], st);
                if !rest.is_empty() {
                    p.line_segment([xf.p(e), xf.p(at)], st);
                }
                let v = if self.dimtool.diameter { 2.0 * r } else { r };
                p.text(xf.p(at) + egui::vec2(10.0, -14.0), egui::Align2::LEFT_BOTTOM, format!("{}{:.*} {}", if self.dimtool.diameter { "DIA " } else { "R" }, self.dimtool.precision, self.dim_value(v), self.dimtool.unit), font, col);
                return true;
            }
            (Kind::Leader, pts) => {
                let mut v: Vec<_> = pts.iter().map(|q| xf.p(*q)).collect();
                v.push(xf.p(at));
                p.add(egui::Shape::line(v, st));
                p.circle_filled(xf.p(pts[0]), 3.0, col);
                p.text(xf.p(at) + egui::vec2(10.0, -4.0), egui::Align2::LEFT_BOTTOM, &self.dimtool.note, font, col);
                return true;
            }
            _ => {}
        }
        match points.as_slice() {
            [] => {
                p.circle_stroke(xf.p(at), 4.0, st);
            }
            [a] => {
                p.line_segment([xf.p(*a), xf.p(at)], st);
                let u = along(self.dimtool.dir, *a, at);
                let l = ((at - *a).x as f64 * u.0 + (at - *a).y as f64 * u.1).abs();
                p.text(xf.p(at) + egui::vec2(10.0, -14.0), egui::Align2::LEFT_BOTTOM, format!("{:.2} mm", to_mm(l as i64)), font, col);
            }
            [a, b] => {
                let u = along(self.dimtool.dir, *a, *b);
                let off = Self::dim_offset(u, *a, *b, at) as f64;
                let s = if (*b - *a).x as f64 * u.0 + (*b - *a).y as f64 * u.1 < 0.0 { *b } else { *a };
                let e = if s == *a { *b } else { *a };
                let n = (-u.1, u.0);
                let l = (e - s).x as f64 * u.0 + (e - s).y as f64 * u.1;
                let w = |q: Point, d: (f64, f64), k: f64| q + cf_model::geom::pt((d.0 * k) as i64, (d.1 * k) as i64);
                let p1 = w(s, n, off);
                let p2 = w(p1, u, l);
                p.line_segment([xf.p(s), xf.p(p1)], Stroke::new(1.0, col.gamma_multiply(0.6)));
                p.line_segment([xf.p(e), xf.p(p2)], Stroke::new(1.0, col.gamma_multiply(0.6)));
                p.line_segment([xf.p(p1), xf.p(p2)], st);
                let mid = xf.p(w(p1, u, l / 2.0));
                p.text(mid + egui::vec2(0.0, -6.0), egui::Align2::CENTER_BOTTOM, format!("{:.*} {}", self.dimtool.precision, self.dim_value(l), self.dimtool.unit), font, col);
            }
            _ => return false,
        }
        true
    }

    fn dim_value(&self, l: f64) -> f64 {
        match self.dimtool.unit {
            "mil" => l / 25_400.0,
            "in" => l / 25_400_000.0,
            _ => l / 1e6,
        }
    }

    pub(super) fn dim_props(&mut self, ui: &mut egui::Ui) -> bool {
        if !matches!(self.tool, Tool::Dimension { .. }) {
            return false;
        }
        let layer = match self.layers.get(self.active_layer) {
            Some(l) if matches!(l.id, pcb::Layer::Mechanical(_)) => l.name.to_string(),
            _ => "Mechanical 1".into(),
        };
        let d = &mut self.dimtool;
        ui.strong(d.kind.title());
        ui.weak(d.kind.help());
        egui::Grid::new("dim_props").num_columns(2).show(ui, |ui| {
            if d.kind == Kind::Linear {
                ui.label("Direction");
                egui::ComboBox::from_id_salt("dim_dir").selected_text(format!("{:?}", d.dir)).show_ui(ui, |ui| {
                    for x in [Dir::Auto, Dir::Horizontal, Dir::Vertical, Dir::Aligned] {
                        ui.selectable_value(&mut d.dir, x, format!("{x:?}"));
                    }
                });
                ui.end_row();
            }
            if d.kind == Kind::Radial {
                ui.label("Measure");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.diameter, false, "Radius");
                    ui.radio_value(&mut d.diameter, true, "Diameter");
                });
                ui.end_row();
            }
            if d.kind == Kind::Leader {
                ui.label("Text");
                ui.text_edit_singleline(&mut d.note);
                ui.end_row();
            }
            if matches!(d.kind, Kind::Linear | Kind::Radial) {
                ui.label("Unit");
                ui.horizontal(|ui| {
                    for u in ["mm", "mil", "in"] {
                        ui.radio_value(&mut d.unit, u, u);
                    }
                });
                ui.end_row();
            }
            if d.kind != Kind::Leader {
                ui.label("Decimals");
                ui.add(egui::DragValue::new(&mut d.precision).range(0..=4));
                ui.end_row();
            }
            ui.label("Layer");
            ui.label(layer);
            ui.end_row();
        });
        true
    }

    /// Screenshot hooks: `dim:horizontal|vertical|aligned|auto`, `dim:mil|mm|in`, `dim:diameter`
    /// and `dim:note=TEXT`.
    pub(super) fn dim_dev(&mut self, c: &str) -> bool {
        let Some(c) = c.strip_prefix("dim:") else { return false };
        if let Some(t) = c.strip_prefix("note=") {
            self.dimtool.note = t.into();
            return true;
        }
        match c {
            "diameter" => self.dimtool.diameter = true,
            "horizontal" => self.dimtool.dir = Dir::Horizontal,
            "vertical" => self.dimtool.dir = Dir::Vertical,
            "aligned" => self.dimtool.dir = Dir::Aligned,
            "auto" => self.dimtool.dir = Dir::Auto,
            "mil" => self.dimtool.unit = "mil",
            "in" => self.dimtool.unit = "in",
            _ => self.dimtool.unit = "mm",
        }
        true
    }
}
