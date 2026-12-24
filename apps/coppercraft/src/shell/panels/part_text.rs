//! A part's designator or comment text selected on its own, and its Properties, as in Altium.
//! Every change is one `sch.label.set`.

use super::schprops::ROTATIONS;
use super::{len_text, with_unit};
use crate::shell::Shell;
use crate::shell::prop_rows as rows;
use crate::shell::props::{Ed, Field, Lists, Look, Set};
use coppercraft_model::geom::{Coord, Point, Rect};
use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT, PartText};
use coppercraft_model::sch;
use egui::Ui;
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
        self.picked_text().map(|t| crate::view::label_box(&t.style.font, &t.drawn))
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
        rows::header(ui, if t.comment { "Comment Text" } else { "Designator Text" }, &format!("{}: {}", t.designator, t.drawn.text), None);
        let row = |section, label: &str, prop: &str, ed, now| Field { section, label: label.into(), prop: prop.into(), ed, now };
        let fields = [
            row("General", "Size", "size", Ed::Len, len_text(t.drawn.size, mm)),
            row("General", "Font", "", Ed::Font("Default"), json!(t.style.font).to_string()),
            row("Location", "X", "x", Ed::Len, len_text(t.drawn.at.x, mm)),
            row("Location", "Y", "y", Ed::Len, len_text(t.drawn.at.y, mm)),
            row("Location", "Rotation", "rotation", Ed::Seg(ROTATIONS), t.rotation.to_string()),
            row("Location", "Autoposition", "autoposition", Ed::Check, t.style.at.is_none().to_string()),
        ];
        let id = format!("part_text:{}:{}", t.comment, t.designator);
        let sets = Look { group: 0, id: &id, lists: &Lists::default(), mm, note: None }.sections(ui, &mut self.pn.cells, fields.iter());
        for Set { prop, value, .. } in sets {
            let value = if matches!(&*prop, "x" | "y" | "size") { json!(with_unit(value.as_str().unwrap_or_default(), mm)) } else { value };
            let change = match &*prop {
                "x" => ("at", json!([value, t.drawn.at.y])),
                "y" => ("at", json!([t.drawn.at.x, value])),
                prop => (prop, value),
            };
            self.set_part_text(&t, change);
        }
        true
    }
}
