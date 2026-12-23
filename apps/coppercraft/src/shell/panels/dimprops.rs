//! Properties of one dimension object: its points, how far its line sits, and how it writes the
//! value (unit, decimals, format, prefix, suffix, text). Every edit runs pcb.dimension.set, which
//! measures again and refuses what it could not draw.

use super::{cell, len_text};
use crate::shell::Shell;
use coppercraft_model::dimension::{DimFormat, DimKind, DimUnit, Dimension};
use coppercraft_model::pcb;
use egui::{Ui, vec2};
use serde_json::{Value, json};

/// The name of point `i` of a `kind` dimension with `n` points.
fn point_name(kind: DimKind, i: usize, n: usize) -> String {
    match (kind, i) {
        (DimKind::Linear | DimKind::Aligned, 0) => "Start".into(),
        (DimKind::Linear | DimKind::Aligned, _) => "End".into(),
        (DimKind::Angular, 0) | (DimKind::Radial | DimKind::Diameter | DimKind::Center, 0) => "Center".into(),
        (DimKind::Angular, i) => format!("Leg {i}"),
        (DimKind::Radial | DimKind::Diameter | DimKind::Center, _) => "Edge".into(),
        (DimKind::Leader, 0) => "Arrow Tip".into(),
        (DimKind::Leader, i) if i + 1 == n => "Text Point".into(),
        (DimKind::Leader, i) => format!("Bend {i}"),
        (DimKind::Baseline, 0) => "Base".into(),
        (DimKind::Baseline, i) => format!("Point {i}"),
        (DimKind::Datum, 0) => "Datum".into(),
        (DimKind::Ordinate, 0) => "Origin".into(),
        (DimKind::Datum | DimKind::Ordinate, i) => format!("Point {i}"),
        (DimKind::Coordinate, 0) => "Point".into(),
        (DimKind::Coordinate, _) => "Origin".into(),
    }
}

/// What `offset` means for a `kind` dimension, if it has one.
fn offset_name(kind: DimKind) -> Option<&'static str> {
    match kind {
        DimKind::Linear | DimKind::Aligned | DimKind::Baseline | DimKind::Datum | DimKind::Ordinate => Some("Offset"),
        DimKind::Angular => Some("Arc Radius"),
        DimKind::Center => Some("Arm Length"),
        _ => None,
    }
}

impl Shell {
    /// The Properties panel for dimension `id` on `board`. True when it drew it.
    pub(in crate::shell) fn pn_dimension_props(&mut self, ui: &mut Ui, board: usize, id: u64) -> bool {
        let Some(pcb::Kind::Dimension(d)) = self.session.project.boards.get(board).and_then(|b| b.items.iter().find(|i| i.id.0 == id)).map(|i| &i.kind) else { return false };
        let d: Dimension = d.clone();
        let mm = self.units_mm;
        let len = |c: coppercraft_model::geom::Coord| len_text(c, mm);
        let layers: Vec<(pcb::Layer, String)> = self.layers.iter().filter(|l| !matches!(l.id, pcb::Layer::Copper(_) | pcb::Layer::Plane(_) | pcb::Layer::MultiLayer)).map(|l| (l.id, l.name.to_string())).collect();
        let layer_name = layers.iter().find(|l| l.0 == d.layer).map_or(format!("{:?}", d.layer), |l| l.1.clone());
        // (key, typed text) for a typed field, or a ready value.
        let mut typed: Option<(String, String)> = None;
        let mut set: Option<Value> = None;
        ui.strong(d.kind.title());
        let cells = &mut self.pn.cells;
        egui::Grid::new("pn_dimension").num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            ui.label("Value");
            ui.label(if d.label().is_empty() { "-".to_string() } else { d.label() });
            ui.end_row();
            ui.label("Layer");
            egui::ComboBox::from_id_salt("pn_dimension_layer").selected_text(&layer_name).show_ui(ui, |ui| {
                for (l, name) in &layers {
                    if ui.selectable_label(*l == d.layer, name).clicked() && *l != d.layer {
                        set = Some(json!({"layer": crate::shell::areas::layer_arg(*l, &[])}));
                    }
                }
            });
            ui.end_row();
            let n = d.points.len();
            for (i, p) in d.points.iter().enumerate() {
                let name = point_name(d.kind, i, n);
                for (axis, now) in [("x", p.x), ("y", p.y)] {
                    ui.label(format!("{name} {}", axis.to_uppercase()));
                    if let Some(t) = cell(ui, cells, format!("dim:{id}:p{i}{axis}"), &len(now), 150.0) {
                        typed = Some((format!("p{i}{axis}"), t));
                    }
                    ui.end_row();
                }
            }
            if matches!(d.kind, DimKind::Linear | DimKind::Baseline | DimKind::Datum | DimKind::Ordinate) {
                ui.label("Direction");
                if let Some(t) = cell(ui, cells, format!("dim:{id}:angle"), &format!("{}", (d.angle * 1000.0).round() / 1000.0), 150.0) {
                    typed = Some(("angle".into(), t));
                }
                ui.end_row();
            }
            if let Some(name) = offset_name(d.kind) {
                ui.label(name);
                if let Some(t) = cell(ui, cells, format!("dim:{id}:offset"), &len(d.offset), 150.0) {
                    typed = Some(("offset".into(), t));
                }
                ui.end_row();
            }
            if d.kind == DimKind::Baseline {
                ui.label("Step");
                if let Some(t) = cell(ui, cells, format!("dim:{id}:step"), &len(d.step), 150.0) {
                    typed = Some(("step".into(), t));
                }
                ui.end_row();
            }
            for (label, key, now) in [("Text Height", "text_height", d.text_height), ("Line Width", "line_width", d.line_width)] {
                ui.label(label);
                if let Some(t) = cell(ui, cells, format!("dim:{id}:{key}"), &len(now), 150.0) {
                    typed = Some((key.into(), t));
                }
                ui.end_row();
            }
            if !matches!(d.kind, DimKind::Leader | DimKind::Center) {
                if d.kind != DimKind::Angular {
                    ui.label("Unit");
                    ui.horizontal(|ui| {
                        for u in [DimUnit::Mm, DimUnit::Mil, DimUnit::In] {
                            if ui.selectable_label(d.unit == u, u.name()).clicked() && d.unit != u {
                                set = Some(json!({"unit": u.name()}));
                            }
                        }
                    });
                    ui.end_row();
                }
                ui.label("Decimals");
                let mut p = d.precision;
                if ui.add(egui::DragValue::new(&mut p).range(0..=6)).changed() {
                    set = Some(json!({"precision": p}));
                }
                ui.end_row();
                ui.label("Format");
                ui.horizontal(|ui| {
                    for (f, label) in [(DimFormat::Plain, "25.4"), (DimFormat::Unit, "25.4 mm"), (DimFormat::Brackets, "25.4 (mm)")] {
                        if ui.selectable_label(d.format == f, label).clicked() && d.format != f {
                            set = Some(json!({"format": f.name()}));
                        }
                    }
                });
                ui.end_row();
                for (label, key, now) in [("Prefix", "prefix", &d.prefix), ("Suffix", "suffix", &d.suffix)] {
                    ui.label(label);
                    if let Some(t) = cell(ui, cells, format!("dim:{id}:{key}"), now, 150.0) {
                        set = Some(json!({ key: t }));
                    }
                    ui.end_row();
                }
            }
            if !matches!(d.kind, DimKind::Center | DimKind::Datum | DimKind::Ordinate | DimKind::Coordinate) {
                ui.label(if d.kind == DimKind::Leader { "Text" } else { "Override Text" });
                if let Some(t) = cell(ui, cells, format!("dim:{id}:text"), &d.text, 150.0) {
                    set = Some(json!({"text": t}));
                }
                ui.end_row();
            }
        });
        ui.weak("Move a point and the value measures again; leave Override Text empty to show the measurement.");
        ui.add_space(8.0);
        if let Some((key, t)) = typed {
            if key == "angle" {
                match t.trim().trim_end_matches('°').parse::<f64>() {
                    Ok(a) => set = Some(json!({"angle": a})),
                    Err(_) => {
                        self.messages.push(format!("`{t}` is not an angle (0 measures along x, 90 along y)"));
                        return true;
                    }
                }
            } else {
                let Some(nm) = self.pn_parse(&t) else {
                    self.messages.push(format!("`{t}` is not a length (try 0.3 or \"12mil\")"));
                    return true;
                };
                set = Some(match key.strip_prefix('p') {
                    // A point: the other half stays as it is.
                    Some(rest) => {
                        let (i, axis) = rest.split_at(rest.len() - 1);
                        let i: usize = i.parse().unwrap_or(0);
                        let p = d.points.get(i).copied().unwrap_or_default();
                        let q = if axis == "x" { [nm, p.y] } else { [p.x, nm] };
                        json!({"point": [i, q]})
                    }
                    None => json!({ key.as_str(): nm }),
                });
            }
        }
        let Some(mut p) = set else { return true };
        p["board"] = json!(board);
        p["id"] = json!(id);
        self.engine("pcb.dimension.set", p);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_named_for_their_kind() {
        assert_eq!(point_name(DimKind::Linear, 1, 2), "End");
        assert_eq!(point_name(DimKind::Angular, 2, 3), "Leg 2");
        assert_eq!(point_name(DimKind::Leader, 1, 3), "Bend 1");
        assert_eq!(point_name(DimKind::Leader, 2, 3), "Text Point");
        assert_eq!(offset_name(DimKind::Angular), Some("Arc Radius"));
        assert_eq!(offset_name(DimKind::Radial), None);
    }
}
