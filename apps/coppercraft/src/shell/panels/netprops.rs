//! The Net section of Properties for a wire, net label, port or power port: the net's class and
//! parameters with where each comes from, set through sch.tools.set_net_parameter.

use crate::shell::Shell;
use crate::shell::prop_rows::{self as rows, Shown};
use coppercraft_engine::commands::NetInfo;
use egui::{RichText, TextEdit, Ui};
use serde_json::json;

/// The row being added: (is the net class, name, value).
type Adding = Option<(bool, String, String)>;

impl Shell {
    pub(in crate::shell) fn pn_sch_net(&mut self, ui: &mut Ui, sheet: usize, id: u64, info: &NetInfo) {
        let slot = ui.make_persistent_id(("sch_net_add", sheet, id));
        let mut adding: Adding = ui.data(|d| d.get_temp(slot)).flatten();
        let focus = slot.with("focus");
        let mut set: Option<(String, String)> = None;
        rows::section(ui, |ui| {
            rows::heading(ui, "Net");
            rows::row(ui, "Net Name", "", |ui| ui.label(RichText::new(&info.net).size(14.0)));
            if !matches!(adding, Some((true, ..))) && !info.values.iter().any(|v| v.name.eq_ignore_ascii_case("ClassName")) {
                rows::row(ui, "Net Class", "", |ui| ui.weak("None"));
            }
            for (n, v) in info.values.iter().enumerate() {
                let label = if v.name.eq_ignore_ascii_case("ClassName") { "Net Class" } else { v.name.as_str() };
                rows::row(ui, label, "", |ui| match &v.fixed {
                    None => {
                        if let Some(t) = rows::field(ui, format!("net:{sheet}:{id}:{n}:{}", v.name), ui.available_width(), Shown { value: &v.value, hint: "", unit: "" }) {
                            set = Some((v.name.clone(), t));
                        }
                    }
                    Some(why) => {
                        ui.add_enabled(false, egui::Label::new(&v.value)).on_disabled_hover_text(why);
                    }
                });
                rows::note(ui, &if v.fixed.is_some() { format!("{}, shared", v.source) } else { v.source.clone() });
            }
            if let Some((class, name, value)) = &mut adding {
                let mut enter = false;
                let mut field = |ui: &mut Ui, label: &str, text: &mut String| {
                    let r = rows::row(ui, label, "", |ui| ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY)));
                    // The first field takes the keyboard when the row opens.
                    if ui.data_mut(|d| d.remove_temp::<bool>(focus)).is_some() {
                        r.request_focus();
                    }
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                };
                if !*class {
                    field(ui, "Name", name);
                }
                field(ui, if *class { "Net Class" } else { "Value" }, value);
                let (mut ok, mut cancel) = (enter, false);
                ui.horizontal(|ui| {
                    ok |= rows::button(ui, "OK", 14.0).clicked();
                    cancel = rows::button(ui, "Cancel", 14.0).clicked();
                });
                if ok && !name.trim().is_empty() && !value.trim().is_empty() {
                    set = Some((name.clone(), value.clone()));
                    adding = None;
                } else if cancel {
                    adding = None;
                }
            } else {
                ui.horizontal(|ui| {
                    if rows::button(ui, "Add net class", 14.0).on_hover_text("Put this net in a PCB net class on the next Update PCB").clicked() {
                        adding = Some((true, "ClassName".into(), String::new()));
                        ui.data_mut(|d| d.insert_temp(focus, true));
                    }
                    if rows::button(ui, "Add parameter", 14.0).on_hover_text("Give this net a parameter").clicked() {
                        adding = Some((false, String::new(), String::new()));
                        ui.data_mut(|d| d.insert_temp(focus, true));
                    }
                });
            }
        });
        ui.data_mut(|d| d.insert_temp(slot, adding));
        if let Some((name, value)) = set {
            self.engine("sch.tools.set_net_parameter", json!({"sheet": sheet, "item": id, "name": name, "value": value}));
        }
    }
}
