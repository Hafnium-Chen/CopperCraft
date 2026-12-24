//! Project > Component Links (PCB): which schematic part each board part is tied to, as Altium's
//! Component Links dialog. The rows and the edits are the engine's `pcb.component_links` and
//! `pcb.component_link.set`, so an agent sees and fixes the same links.

use super::dialog::{Part, Popup, Size, button};
use super::Shell;
use eframe::egui;
use serde_json::{Value, json};

impl Shell {
    pub(super) fn component_links(&mut self, ctx: &egui::Context) {
        let Some(board) = self.pn.links_board else { return };
        let key = (self.session.edits, self.session.project_generation(), board);
        let r = match self.pn.links.get(key, || self.session.run("pcb.component_links", json!({"board": board})).map_err(|e| e.to_string())) {
            Ok(r) => r.clone(),
            Err(e) => {
                self.messages.push(e.clone());
                self.pn.links_board = None;
                return;
            }
        };
        let rows: Vec<Value> = r["links"].as_array().cloned().unwrap_or_default();
        let free: Vec<String> = rows.iter().filter(|l| l["status"] == "schematic only").filter_map(|l| l["schematic"].as_str().map(String::from)).collect();
        let mut picks = std::mem::take(&mut self.pn.links_pick);
        let (mut close, mut act): (bool, Option<(String, Option<String>)>) = (false, None);
        let summary = format!("{} linked, {} on the board only, {} in the schematic only", r["linked"], r["board_only"], r["schematic_only"]);
        let text = |l: &Value, k: &str| l[k].as_str().unwrap_or("").to_string();
        let shown = Popup { id: "component_links", title: "Component Links", subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("component-links-grid").striped(true).num_columns(6).spacing([14.0, 4.0]).show(ui, |ui| {
                        for h in ["PCB", "Footprint", "Schematic", "Footprint", "Linked by", "Status"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for l in &rows {
                            ui.label(text(l, "designator"));
                            ui.label(text(l, "footprint"));
                            ui.label(text(l, "schematic"));
                            ui.label(text(l, "schematic_footprint"));
                            ui.label(text(l, "link").replace('_', " "));
                            let status = text(l, "status");
                            ui.horizontal(|ui| {
                                ui.label(&status);
                                let d = text(l, "designator");
                                if status == "board only" {
                                    let mut pick = picks.get(&d).cloned().unwrap_or_default();
                                    if !free.contains(&pick) {
                                        pick = free.first().cloned().unwrap_or_default();
                                    }
                                    ui.add_enabled_ui(!free.is_empty(), |ui| {
                                        egui::ComboBox::from_id_salt(("cl-combo", d.clone())).selected_text(if pick.is_empty() { "none free" } else { pick.as_str() }).show_ui(ui, |ui| {
                                            for f in &free {
                                                ui.selectable_value(&mut pick, f.clone(), f);
                                            }
                                        });
                                        if ui.button("Link").clicked() {
                                            act = Some((d.clone(), Some(pick.clone())));
                                        }
                                    });
                                    picks.insert(d, pick);
                                } else if status == "linked" && l["link"] == "unique_id" && ui.button("Unlink").clicked() {
                                    act = Some((d, None));
                                }
                            });
                            ui.end_row();
                        }
                    });
                });
            }
            Part::Buttons => {
                close = button(ui, "Close").clicked();
            }
            Part::Status => {
                ui.label(&summary);
            }
        });
        self.pn.links_pick = picks;
        if let Some((component, schematic)) = act {
            self.engine("pcb.component_link.set", json!({"board": board, "component": component, "schematic": schematic}));
        }
        if shown.close || close {
            self.pn.links_board = None;
        }
    }
}
