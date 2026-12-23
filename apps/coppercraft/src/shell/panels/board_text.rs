//! Properties of selected board texts: strings, and the designators and comments of parts. With
//! several selected each field shows the value they share, or Mixed, and changes them all at once.

use super::{cell, len_text};
use crate::shell::{Shell, font_pick};
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::{part_text, pcb};
use egui::{Ui, vec2};
use serde_json::{Map, Value, json};

const MIXED: &str = "Mixed";

/// The value all of `texts` share, else Mixed.
fn shared(texts: &[pcb::Text], f: impl Fn(&pcb::Text) -> String) -> String {
    let first = f(&texts[0]);
    if texts.iter().all(|t| f(t) == first) { first } else { MIXED.into() }
}

impl Shell {
    /// The selected texts as they lie on the board, when nothing but texts is selected.
    pub(in crate::shell) fn board_texts(&self) -> Option<Vec<pcb::Text>> {
        let text = |s: &Sel| {
            let b = self.session.project.boards.get(s.board()?)?;
            let kind = match *s {
                Sel::Part { id, item, .. } => view::part_item(b, id, item)?.1,
                Sel::Board { id, .. } => b.items.iter().find(|i| i.id.0 == id)?.kind.clone(),
                Sel::Sheet { .. } => return None,
            };
            if let pcb::Kind::Text(t) = kind { Some(t) } else { None }
        };
        let all: Option<Vec<_>> = self.session.selection.iter().map(text).collect();
        all.filter(|t| !t.is_empty())
    }

    /// Whether automatic placement still has all the selected texts. None when one of them is not a
    /// part's designator or comment on the silkscreen.
    pub(in crate::shell) fn texts_autoposition(&self) -> Option<bool> {
        let auto = |s: &Sel| {
            let Sel::Part { board, id, item } = *s else { return None };
            let c = self.session.project.boards.get(board)?.components.iter().find(|c| c.id.0 == id)?;
            let i = c.footprint.items.iter().find(|i| i.id.0 == item)?;
            let pcb::Kind::Text(t) = &i.kind else { return None };
            Some(!part_text::by_hand(c, part_text::silk_text(c, t)?))
        };
        let all: Vec<bool> = self.session.selection.iter().map(auto).collect::<Option<_>>()?;
        (!all.is_empty()).then(|| all.iter().all(|a| *a))
    }

    /// Change the selected texts together: one `pcb.text.set`, so one undo step.
    pub(in crate::shell) fn set_board_texts(&mut self, key: &str, typed: &str) {
        let value = if key == "rotation" {
            typed.trim().trim_end_matches('°').parse::<f64>().ok().filter(|a| a.is_finite()).map(|a| json!(a)).ok_or("an angle (try 45)")
        } else {
            self.pn_parse(typed).map(|v| json!(v)).ok_or("a length (try 0.3 or \"12mil\")")
        };
        match value {
            Ok(v) => {
                self.engine("pcb.text.set", json!({ key: v }));
            }
            Err(what) => self.messages.push(format!("`{typed}` is not {what}")),
        }
    }

    /// Draw the fields. False when the selection is not only board texts.
    pub(super) fn pn_board_text_props(&mut self, ui: &mut Ui) -> bool {
        let Some(texts) = self.board_texts() else { return false };
        let sel = self.session.selection.clone();
        let mm = self.units_mm;
        let salt = sel.iter().map(|s| format!("{s:?}")).collect::<String>();
        let one = if let [s] = sel[..] { Some(s) } else { None };
        ui.strong(one.map_or(format!("{} Texts", texts.len()), |_| "Text".into()));
        let owner = one.and_then(|s| match s {
            Sel::Part { board, id, item } => view::part_item(self.session.project.boards.get(board)?, id, item).map(|(c, _)| c.designator.clone()),
            _ => None,
        });
        let layer_name = |l: pcb::Layer| self.layers.iter().find(|x| x.id == l).map_or(format!("{l:?}"), |x| x.name.to_string());
        let now_layer = shared(&texts, |t| layer_name(t.layer));
        // Copper goes by its number, the overlays by name.
        let layers: Vec<(String, Value)> = self.layers.iter().filter_map(|l| match l.id {
            pcb::Layer::Copper(n) => Some((l.name.to_string(), json!(n))),
            pcb::Layer::TopOverlay => Some((l.name.to_string(), json!("top_silk"))),
            pcb::Layer::BottomOverlay => Some((l.name.to_string(), json!("bottom_silk"))),
            _ => None,
        }).collect();
        let deg = |a: f64| format!("{}", (a * 1000.0).round() / 1000.0);
        let rows = [
            ("Location X", "x", shared(&texts, |t| len_text(t.at.x, mm))),
            ("Location Y", "y", shared(&texts, |t| len_text(t.at.y, mm))),
            ("Rotation", "rotation", shared(&texts, |t| deg(t.angle))),
            ("Text Height", "height", shared(&texts, |t| len_text(t.height, mm))),
            ("Stroke Width", "stroke", shared(&texts, |t| len_text(t.stroke, mm))),
        ];
        let auto = self.texts_autoposition();
        let (mut set, mut words, mut layer, mut place) = (None, None, None, None);
        let cells = &mut self.pn.cells;
        egui::Grid::new("pn_board_text").num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            if let Some(d) = &owner {
                ui.label("Component");
                ui.label(d);
                ui.end_row();
            }
            if one.is_some() {
                ui.label("Text");
                if owner.is_some() {
                    ui.label(&texts[0].text);
                } else {
                    words = cell(ui, cells, format!("text:{salt}:text"), &texts[0].text, 150.0);
                }
                ui.end_row();
            }
            ui.label("Layer");
            egui::ComboBox::from_id_salt("pn_board_text_layer").selected_text(&now_layer).show_ui(ui, |ui| {
                for (name, key) in &layers {
                    if ui.selectable_label(*name == now_layer, name).clicked() && *name != now_layer {
                        layer = Some(key.clone());
                    }
                }
            });
            ui.end_row();
            for (label, key, now) in &rows {
                ui.label(*label);
                if let Some(t) = cell(ui, cells, format!("text:{salt}:{key}"), now, 150.0) {
                    set = Some((*key, t));
                }
                ui.end_row();
            }
            if let Some(mut on) = auto {
                ui.label("Autoposition");
                if ui.checkbox(&mut on, "").on_hover_text("On: Tidy Designators may move this text. Off: it stays where you put it. Turn it on to put it back beside its part.").changed() {
                    place = Some(on);
                }
                ui.end_row();
            }
        });
        let mixed = texts.iter().any(|t| t.font != texts[0].font);
        let font = font_pick::picker_mixed(ui, "board_text_font", &texts[0].font, "Stroke", font_pick::STROKE_HOVER, mixed);
        ui.add_space(8.0);
        if let Some((key, typed)) = set {
            self.set_board_texts(key, &typed);
        } else if let Some(on) = place {
            self.engine("pcb.text.set", json!({"autoposition": on}));
        } else if let Some(l) = layer {
            self.engine("pcb.text.set", json!({"layer": l}));
        } else if let Some(f) = font {
            let p: Map<String, Value> = font_pick::params(&f, "");
            self.engine("pcb.text.set", Value::Object(p));
        } else if let (Some(text), Some(Sel::Board { board, id })) = (words, one) {
            self.engine("pcb.set_text", json!({"board": board, "id": id, "text": text}));
        }
        true
    }
}
