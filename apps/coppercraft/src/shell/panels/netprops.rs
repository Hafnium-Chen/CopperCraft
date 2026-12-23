//! The Net section of Properties for a wire, net label, port or power port: the net's class and
//! parameters with where each comes from, set through sch.tools.set_net_parameter.

use super::cell;
use crate::shell::Shell;
use coppercraft_model::Id;
use egui::{TextEdit, Ui, vec2};
use serde_json::json;

/// The row being added: (is the net class, name, value).
type Adding = Option<(bool, String, String)>;

impl Shell {
    pub(in crate::shell) fn pn_sch_net(&mut self, ui: &mut Ui, sheet: usize, id: u64) {
        let netlist = self.sheet_netlist().clone();
        let Some(info) = coppercraft_engine::commands::net_info(&self.session.project, &netlist, sheet, Id(id)) else { return };
        let slot = ui.make_persistent_id(("sch_net_add", sheet, id));
        let mut adding: Adding = ui.data(|d| d.get_temp(slot)).flatten();
        let focus = slot.with("focus");
        let mut set: Option<(String, String)> = None;
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Net").strong());
        egui::Grid::new(("pn_sch_net", sheet, id)).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            ui.label("Net Name");
            ui.label(&info.net);
            ui.end_row();
            if !matches!(adding, Some((true, ..))) && !info.values.iter().any(|v| v.name.eq_ignore_ascii_case("ClassName")) {
                ui.label("Net Class");
                ui.weak("None");
                ui.end_row();
            }
            for (n, v) in info.values.iter().enumerate() {
                ui.label(if v.name.eq_ignore_ascii_case("ClassName") { "Net Class" } else { v.name.as_str() });
                match &v.fixed {
                    None => {
                        if let Some(t) = cell(ui, &mut self.pn.cells, format!("net:{sheet}:{id}:{n}:{}", v.name), &v.value, 170.0) {
                            set = Some((v.name.clone(), t));
                        }
                    }
                    Some(why) => {
                        ui.add_enabled(false, egui::Label::new(&v.value)).on_disabled_hover_text(why);
                    }
                }
                ui.end_row();
                ui.label("");
                ui.weak(if v.fixed.is_some() { format!("{}, shared", v.source) } else { v.source.clone() });
                ui.end_row();
            }
        });
        if let Some((class, name, value)) = &mut adding {
            let mut enter = false;
            egui::Grid::new(("pn_sch_net_add", sheet, id)).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
                let mut field = |ui: &mut Ui, label: &str, text: &mut String| {
                    ui.label(label);
                    let r = ui.add(TextEdit::singleline(text).desired_width(170.0));
                    // The first field takes the keyboard when the row opens.
                    if ui.data_mut(|d| d.remove_temp::<bool>(focus)).is_some() {
                        r.request_focus();
                    }
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.end_row();
                };
                if !*class {
                    field(ui, "Name", name);
                }
                field(ui, if *class { "Net Class" } else { "Value" }, value);
            });
            let (mut ok, mut cancel) = (enter, false);
            ui.horizontal(|ui| {
                ok |= ui.button("OK").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            if ok && !name.trim().is_empty() && !value.trim().is_empty() {
                set = Some((name.clone(), value.clone()));
                adding = None;
            } else if cancel {
                adding = None;
            }
        } else {
            ui.horizontal(|ui| {
                if ui.button("Add Net Class").on_hover_text("Put this net in a PCB net class on the next Update PCB").clicked() {
                    adding = Some((true, "ClassName".into(), String::new()));
                    ui.data_mut(|d| d.insert_temp(focus, true));
                }
                if ui.button("Add Parameter").on_hover_text("Give this net a parameter").clicked() {
                    adding = Some((false, String::new(), String::new()));
                    ui.data_mut(|d| d.insert_temp(focus, true));
                }
            });
        }
        ui.data_mut(|d| d.insert_temp(slot, adding));
        if let Some((name, value)) = set {
            self.engine("sch.tools.set_net_parameter", json!({"sheet": sheet, "item": id, "name": name, "value": value}));
        }
    }
}
