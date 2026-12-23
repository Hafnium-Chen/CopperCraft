//! A part's designator or comment text selected on its own, and its Properties, as in Altium.
//! Every change is one `sch.label.set`.

use super::{cell, len_text, with_unit};
use crate::shell::Shell;
use coppercraft_model::geom::{Coord, Point, Rect};
use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT, PartText};
use coppercraft_model::sch;
use egui::{Ui, vec2};
use serde_json::{Value, json};

/// The selected text: its sheet, its `D:U1` / `C:U1#2` name, and the edit it was picked at.
#[derive(Clone)]
pub(in crate::shell) struct Picked {
    sheet: usize,
    label: String,
    edits: u64,
}

struct Shown {
    designator: String,
    unit: Option<u32>,
    comment: bool,
    drawn: sch::LabelPlace,
    style: PartText,
    /// Degrees on the sheet.
    rotation: f64,
}

impl Shell {
    /// A click on a designator or comment text selects it alone. A miss forgets the last one.
    pub(in crate::shell) fn select_part_text(&mut self, q: Point, tol: Coord) -> bool {
        let sheet = self.sheet_index();
        let label = sheet.and_then(|i| self.session.project.sheets.get(i)).and_then(|s| crate::view::sch_label_at(s, q, tol));
        // Other shown parameters (`P:`) are only dragged.
        let label = label.filter(|l| l.starts_with("D:") || l.starts_with("C:"));
        let (Some(sheet), Some(label)) = (sheet, label) else {
            self.st.part_text = None;
            return false;
        };
        let _ = self.session.run("edit.select", json!({"items": []}));
        self.st.selected_entry = None;
        self.st.part_text = Some(Picked { sheet, label, edits: self.session.edits });
        true
    }

    fn picked_text(&self) -> Option<Shown> {
        let p = self.st.part_text.as_ref()?;
        if self.sheet_index() != Some(p.sheet) || self.session.edits != p.edits || !self.session.selection.is_empty() {
            return None;
        }
        self.shown_text(p)
    }

    fn shown_text(&self, p: &Picked) -> Option<Shown> {
        let sheet = self.session.project.sheets.get(p.sheet)?;
        let (kind, name) = p.label.split_once(':')?;
        let (designator, unit) = name.split_once('#').map_or((name, None), |(a, b)| (a, b.parse::<u32>().ok()));
        let c = sheet.items.iter().find_map(|i| match &i.kind {
            sch::Kind::Component(c) if c.designator == designator && unit.is_none_or(|u| u == c.part) => Some(c),
            _ => None,
        })?;
        let comment = kind == "C";
        let (d, k) = sch::LabelRoom::new(sheet).labels(c);
        let drawn = if comment { k? } else { d };
        let style = part_text::get(c, if comment { COMMENT_TEXT } else { DESIGNATOR_TEXT });
        let rotation = style.at.map_or(drawn.angle, |_| c.placement.angle(style.angle)).rem_euclid(360.0).round();
        Some(Shown { designator: designator.into(), unit, comment, drawn, style, rotation })
    }

    pub(in crate::shell) fn has_picked_text(&self) -> bool {
        self.picked_text().is_some()
    }

    /// The box of the selected text, for its highlight on the sheet.
    pub(in crate::shell) fn picked_text_rect(&self) -> Option<Rect> {
        self.picked_text().map(|t| sch::label_rect(&t.drawn))
    }

    fn set_part_text(&mut self, t: &Shown, change: (&str, Value)) {
        let mut params = json!({"designator": t.designator, "unit": t.unit, "which": if t.comment { "comment" } else { "designator" }});
        match change {
            ("", Value::Object(m)) => params.as_object_mut().unwrap().extend(m),
            (k, v) => params[k] = v,
        }
        let Some(mut picked) = self.st.part_text.clone() else { return };
        if self.engine("sch.label.set", params).is_some() {
            picked.edits = self.session.edits;
            self.st.part_text = Some(picked);
        }
    }

    /// Space on a part's text, held or selected: turn it by `by` degrees where it is. False when
    /// neither is there.
    pub(in crate::shell) fn turn_part_text(&mut self, by: f64) -> bool {
        let Some(label) = self.opts.drag_text.clone().filter(|_| self.drag.is_some()) else {
            let Some(t) = self.picked_text() else { return false };
            self.set_part_text(&t, ("rotation", json!((t.rotation + by).rem_euclid(360.0))));
            return true;
        };
        let Some(sheet) = self.sheet_index() else { return false };
        if let Some((id, name)) = label.strip_prefix("P:").and_then(|l| l.split_once('|')) {
            let angle = self.session.project.sheets[sheet].items.iter().find_map(|i| match &i.kind {
                sch::Kind::Component(c) if i.id.0.to_string() == id => c.shown.iter().flatten().find(|t| t.name.eq_ignore_ascii_case(name)).map(|t| c.placement.angle(t.angle)),
                _ => None,
            });
            let Some(angle) = angle else { return false };
            self.engine("sch.component.set_param", json!({"sheet": sheet, "id": id.parse::<u64>().unwrap_or(0), "name": name, "angle": (angle + by).rem_euclid(360.0)}));
        } else {
            let p = Picked { sheet, label, edits: self.session.edits };
            let Some(t) = self.shown_text(&p) else { return false };
            self.st.part_text = Some(p);
            self.set_part_text(&t, ("rotation", json!((t.rotation + by).rem_euclid(360.0))));
        }
        self.redo_drag_preview();
        true
    }

    pub(in crate::shell) fn pn_part_text_props(&mut self, ui: &mut Ui) -> bool {
        let Some(t) = self.picked_text() else { return false };
        let mm = self.units_mm;
        let key = format!("part_text:{}:{}", t.comment, t.designator);
        let mut change: Option<(&str, Value)> = None;
        ui.strong(if t.comment { "Comment Text" } else { "Designator Text" });
        ui.label(format!("{}: {}", t.designator, t.drawn.text));
        let cells = &mut self.pn.cells;
        egui::Grid::new(&key).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            for (label, now, axis) in [("X", t.drawn.at.x, 0), ("Y", t.drawn.at.y, 1)] {
                ui.label(label);
                if let Some(v) = cell(ui, cells, format!("{key}:{label}"), &len_text(now, mm), 170.0) {
                    let mut at = [json!(t.drawn.at.x), json!(t.drawn.at.y)];
                    at[axis] = json!(with_unit(&v, mm));
                    change = Some(("at", json!(at)));
                }
                ui.end_row();
            }
            ui.label("Rotation");
            egui::ComboBox::from_id_salt(format!("{key}:rotation")).selected_text(format!("{} degrees", t.rotation)).show_ui(ui, |ui| {
                for r in [0.0, 90.0, 180.0, 270.0] {
                    if ui.selectable_label(r == t.rotation, format!("{r} degrees")).clicked() && r != t.rotation {
                        change = Some(("rotation", json!(r)));
                    }
                }
            });
            ui.end_row();
            ui.label("Size");
            if let Some(v) = cell(ui, cells, format!("{key}:size"), &len_text(t.drawn.size, mm), 170.0) {
                change = Some(("size", json!(with_unit(&v, mm))));
            }
            ui.end_row();
            ui.label("Autoposition");
            let mut auto = t.style.at.is_none();
            if ui.checkbox(&mut auto, "").changed() {
                change = Some(("autoposition", json!(auto)));
            }
            ui.end_row();
        });
        // Below the grid, so Bold and Italic have their own line.
        if let Some(f) = crate::shell::font_pick::picker_as(ui, &format!("{key}:font"), &t.style.font, "Default", "The sheet's own font") {
            change = Some(("", Value::Object(crate::shell::font_pick::params(&f, ""))));
        }
        if let Some(change) = change {
            self.set_part_text(&t, change);
        }
        true
    }
}
