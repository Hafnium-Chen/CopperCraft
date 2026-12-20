//! Place > Dimension > Linear Dimension: click the two points to measure, then where the
//! dimension line goes. One pcb.place.dimension per dimension; it lands on the active layer when
//! that is a mechanical layer, else Mechanical 1.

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

pub struct DimTool {
    pub dir: Dir,
    pub unit: &'static str,
    pub precision: usize,
}

impl Default for DimTool {
    fn default() -> Self {
        Self { dir: Dir::Auto, unit: "mm", precision: 2 }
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
        if self.board_index().is_none() || !matches!(command, "pcb.place.dimension" | "pcb.place.dimension.linear_dimension_quick") {
            return false;
        }
        self.show_panel("view.panel.properties");
        self.tool = Tool::Dimension { points: vec![] };
        self.messages.push("Linear Dimension: click the first point".into());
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
        if click == Click::Right {
            self.tool = if points.is_empty() { Tool::Select } else { Tool::Dimension { points: vec![] } };
            return true;
        }
        match points.as_slice() {
            [a, b] => {
                let (a, b) = (*a, *b);
                let u = along(self.dimtool.dir, a, b);
                let dir = match self.dimtool.dir {
                    Dir::Aligned => "aligned",
                    _ if u.0 == 1.0 => "horizontal",
                    _ => "vertical",
                };
                let offset = Self::dim_offset(u, a, b, at);
                self.engine("pcb.place.dimension", json!({"board": board, "a": [a.x, a.y], "b": [b.x, b.y], "direction": dir, "offset": offset, "layer": self.dim_layer(), "unit": self.dimtool.unit, "precision": self.dimtool.precision}));
                self.tool = Tool::Dimension { points: vec![] };
            }
            [a] if *a == at => {}
            _ => {
                points.push(at);
                self.messages.push(if points.len() == 1 { "Linear Dimension: click the second point" } else { "Linear Dimension: click where the dimension line goes" }.into());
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
        ui.strong("Linear Dimension");
        ui.weak("Click the two points to measure, then where the dimension line goes. Right click starts over.");
        egui::Grid::new("dim_props").num_columns(2).show(ui, |ui| {
            ui.label("Direction");
            egui::ComboBox::from_id_salt("dim_dir").selected_text(format!("{:?}", d.dir)).show_ui(ui, |ui| {
                for x in [Dir::Auto, Dir::Horizontal, Dir::Vertical, Dir::Aligned] {
                    ui.selectable_value(&mut d.dir, x, format!("{x:?}"));
                }
            });
            ui.end_row();
            ui.label("Unit");
            ui.horizontal(|ui| {
                for u in ["mm", "mil", "in"] {
                    ui.radio_value(&mut d.unit, u, u);
                }
            });
            ui.end_row();
            ui.label("Decimals");
            ui.add(egui::DragValue::new(&mut d.precision).range(0..=4));
            ui.end_row();
            ui.label("Layer");
            ui.label(layer);
            ui.end_row();
        });
        true
    }

    /// Screenshot hooks: `dim:horizontal|vertical|aligned|auto` and `dim:mil|mm|in`.
    pub(super) fn dim_dev(&mut self, c: &str) -> bool {
        let Some(c) = c.strip_prefix("dim:") else { return false };
        match c {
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
