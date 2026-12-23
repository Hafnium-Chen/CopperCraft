//! Tools > Update Symbols From Libraries: the parts whose symbol differs from the library, what
//! changed, and which to update. The comparison and the change are library.update_symbols.

use super::Shell;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const COMMAND: &str = "sch.tools.update_from_libraries";

/// One designator (all units of a multi-part component).
struct Row {
    designator: String,
    part: String,
    sheets: BTreeSet<String>,
    /// What changed, and whether the line is about pins.
    changes: Vec<(bool, String)>,
    /// Pins move, go or swap, so wires on the sheet may no longer meet them.
    wiring: bool,
    on: bool,
}

#[derive(Default)]
pub struct UpdateSymbols {
    project_replacement: u64,
    /// Session::edits the rows were made for.
    edits: u64,
    rows: Vec<Row>,
    up_to_date: u64,
    missing: Vec<String>,
    /// Selected parts that are not listed because they already match.
    current: Vec<String>,
    allow: bool,
    error: Option<String>,
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// The lines for one entry of the command's `changes`, and whether it can break wiring.
fn describe(e: &Value) -> (Vec<(bool, String)>, bool) {
    let mut lines = vec![];
    let mut wiring = false;
    for p in list(e, "pins_removed") {
        lines.push((true, format!("Pin removed: {}", text(p))));
        wiring = true;
    }
    for p in list(e, "pins_added") {
        lines.push((true, format!("Pin added: {}", text(p))));
    }
    for p in list(e, "pins_changed") {
        wiring |= list(p, "changes").any(|w| w == "moved");
        let what: Vec<&str> = list(p, "changes").map(text).collect();
        lines.push((true, format!("Pin {}: {}", text(&p["pin"]), what.join(", "))));
    }
    let swapped: Vec<&str> = list(e, "pins_swapped").map(text).collect();
    if !swapped.is_empty() {
        lines.push((true, format!("Pins {} are swapped against the library; updating undoes the swap", swapped.join(", "))));
        wiring = true;
    }
    if e["graphics_changed"] == true {
        lines.push((false, "Symbol drawing changed".into()));
    }
    if lines.is_empty() {
        lines.push((false, "Description or number of units changed".into()));
    }
    (lines, wiring)
}

impl Shell {
    pub(super) fn usym_command(&mut self, command: &str) -> bool {
        if command != COMMAND {
            return false;
        }
        let selected = self.selected_designators();
        let mut d = self.usym_rows();
        if !selected.is_empty() {
            d.rows.iter_mut().for_each(|r| r.on = selected.contains(&r.designator));
            d.current = selected.into_iter().filter(|s| !d.rows.iter().any(|r| r.designator == *s)).collect::<BTreeSet<_>>().into_iter().collect();
        }
        self.pn.usym = Some(d);
        true
    }

    /// The window with only the components placed from part `id` ticked. False when all of them match.
    pub(super) fn usym_for_part(&mut self, id: &str) -> bool {
        let mut d = self.usym_rows();
        d.rows.iter_mut().for_each(|r| r.on = r.part.eq_ignore_ascii_case(id));
        if d.error.is_none() && !d.rows.iter().any(|r| r.on) {
            return false;
        }
        self.pn.usym = Some(d);
        true
    }

    /// The preview, every listed part ticked.
    fn usym_rows(&mut self) -> UpdateSymbols {
        let mut d = UpdateSymbols { project_replacement: self.session.project_replacement(), edits: self.session.edits, ..Default::default() };
        let v = match self.session.run("library.update_symbols", json!({})) {
            Ok(v) => v,
            Err(e) => {
                d.error = Some(e.to_string());
                return d;
            }
        };
        d.up_to_date = v["up_to_date"].as_u64().unwrap_or(0);
        d.missing = list(&v, "missing_parts").map(|m| text(m).to_string()).collect();
        for e in list(&v, "changes") {
            let designator = text(&e["designator"]).to_string();
            let (lines, wiring) = describe(e);
            let i = d.rows.iter().position(|r| r.designator == designator).unwrap_or_else(|| {
                d.rows.push(Row { designator, part: text(&e["part"]).into(), sheets: BTreeSet::new(), changes: vec![], wiring: false, on: true });
                d.rows.len() - 1
            });
            let row = &mut d.rows[i];
            row.sheets.insert(text(&e["sheet"]).to_string());
            row.wiring |= wiring;
            for line in lines {
                if !row.changes.contains(&line) {
                    row.changes.push(line);
                }
            }
        }
        d.rows.sort_by(|a, b| (a.designator.len(), &a.designator).cmp(&(b.designator.len(), &b.designator)));
        d
    }

    /// Update the ticked parts in one undo step. The dialog closes when it is done.
    fn usym_apply(&mut self) {
        let Some(d) = &self.pn.usym else { return };
        let ticked: Vec<&Row> = d.rows.iter().filter(|r| r.on).collect();
        let wiring = ticked.iter().any(|r| r.wiring);
        if ticked.is_empty() || wiring && !d.allow {
            return;
        }
        let designators: Vec<&str> = ticked.iter().map(|r| r.designator.as_str()).collect();
        let params = json!({"designators": designators, "apply": true, "allow_pin_changes": wiring});
        self.engine_job("library.update_symbols", params, move |shell, done| {
            if done.is_none() {
                if let Some(d) = &mut shell.pn.usym {
                    d.error = Some(shell.notice.clone());
                }
                return;
            }
            shell.pn.usym = None;
            if wiring {
                shell.messages.push("Update Symbols From Libraries: pins changed; run Project > Compile Document to find wires left unconnected".into());
            }
        });
    }

    pub(super) fn usym_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.pn.usym.take() else { return };
        if d.project_replacement != self.session.project_replacement() {
            return;
        }
        // Edited or undone behind the dialog: compare again, keeping the ticks.
        if d.edits != self.session.edits {
            let mut new = self.usym_rows();
            for r in &mut new.rows {
                r.on = d.rows.iter().any(|o| o.designator == r.designator && o.on);
            }
            d = new;
        }
        let (mut open, mut ok, mut cancel) = (true, false, false);
        let warn = solidcraft_theme::Tokens::get().error;
        super::dialog::window(ctx, "Update Symbols From Libraries", super::dialog::Size::Medium).id(egui::Id::unique("update_symbols")).open(&mut open).show(ctx, |ui| {
            if let Some(e) = &d.error {
                ui.colored_label(warn, e);
            }
            if d.rows.is_empty() {
                if d.error.is_none() {
                    ui.label(if d.up_to_date == 0 { "No part on the sheets was found in the libraries." } else { "Everything is current: every symbol matches its library part." });
                }
            } else {
                ui.horizontal(|ui| {
                    ui.label(format!("{} to update, {} already current", d.rows.len(), d.up_to_date));
                    if ui.button("All").clicked() {
                        d.rows.iter_mut().for_each(|r| r.on = true);
                    }
                    if ui.button("None").clicked() {
                        d.rows.iter_mut().for_each(|r| r.on = false);
                    }
                });
            }
            if !d.current.is_empty() {
                ui.weak(format!("Selected and already current or not in a library: {}", d.current.join(", ")));
            }
            if !d.missing.is_empty() {
                ui.weak(format!("Not checked, no such library part: {}", d.missing.join(", ")));
            }
            ui.separator();
            egui::ScrollArea::vertical().max_height((ui.available_height() - 90.0).max(80.0)).auto_shrink([false, true]).show(ui, |ui| {
                for r in &mut d.rows {
                    ui.checkbox(&mut r.on, format!("{}  ({}, {})", r.designator, r.part, r.sheets.iter().cloned().collect::<Vec<_>>().join(", ")));
                    ui.indent(&r.designator, |ui| {
                        for (pin, line) in &r.changes {
                            if *pin {
                                ui.colored_label(warn, line);
                            } else {
                                ui.weak(line);
                            }
                        }
                    });
                }
            });
            ui.separator();
            let count = d.rows.iter().filter(|r| r.on).count();
            let wiring: Vec<&str> = d.rows.iter().filter(|r| r.on && r.wiring).map(|r| r.designator.as_str()).collect();
            if !wiring.is_empty() {
                ui.colored_label(warn, format!("Pins move, go or swap on {}. Wires stay where they are and may no longer connect.", wiring.join(", ")));
                ui.checkbox(&mut d.allow, "Change these pins anyway");
            }
            let ready = count > 0 && (wiring.is_empty() || d.allow);
            ui.horizontal(|ui| {
                if !d.rows.is_empty() {
                    ok = ui.add_enabled(ready, egui::Button::new(format!("Update {count}"))).clicked();
                }
                cancel = ui.button(if d.rows.is_empty() { "Close" } else { "Cancel" }).clicked();
            });
        });
        if open && !cancel {
            self.pn.usym = Some(d);
        }
        if ok {
            self.usym_apply();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DocKind, Shell};
    use super::*;

    #[test]
    fn selected_parts_start_ticked_pins_need_confirming_and_one_undo_restores() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let sheet = shell.sheet_index().unwrap();
        for (d, x) in [("R1", "1000mil"), ("R2", "3000mil")] {
            shell.session.run("sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": [x, "2000mil"], "designator": d})).unwrap();
        }
        shell.session.run("edit.select", json!({"items": []})).unwrap();
        shell.dispatch(COMMAND);
        assert!(shell.pn.usym.as_ref().is_some_and(|d| d.rows.is_empty() && d.up_to_date == 2));

        let lib = shell.session.library.parts.iter_mut().rev().find(|p| p.id == "RES-0603").unwrap();
        lib.symbol.pins[0].at.x -= 2_540_000;
        lib.units.clear();
        let r1 = shell.session.project.sheets[sheet].items.iter().find(|i| matches!(&i.kind, coppercraft_model::sch::Kind::Component(c) if c.designator == "R1")).unwrap().id.0;
        shell.session.run("edit.select", json!({"items": [coppercraft_engine::Sel::Sheet { sheet, id: r1 }]})).unwrap();
        shell.dispatch(COMMAND);
        let d = shell.pn.usym.as_ref().unwrap();
        assert_eq!(d.rows.iter().map(|r| (r.designator.as_str(), r.on, r.wiring)).collect::<Vec<_>>(), [("R1", true, true), ("R2", false, true)]);

        let before = shell.session.project.clone();
        shell.usym_apply();
        assert_eq!(shell.session.project, before, "moved pins wait for the confirmation");
        shell.pn.usym.as_mut().unwrap().allow = true;
        shell.usym_apply();
        assert!(shell.pn.usym.is_none());
        assert_eq!(shell.usym_rows().rows.len(), 1, "only R1 was updated");
        shell.session.run("edit.undo", json!({})).unwrap();
        assert_eq!(shell.session.project, before);
    }
}
