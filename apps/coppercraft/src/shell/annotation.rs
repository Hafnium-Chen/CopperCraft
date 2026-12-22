//! Tools > Annotation > Annotate Schematics: processing order, scope and sheets, the proposed
//! designator changes (`sch.tools.annotation.preview`), and Accept Changes, which runs the same
//! engine command with the same options.

use super::Shell;
use coppercraft_engine::Session;
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Unnumbered,
    All,
}

impl Scope {
    fn command(self) -> &'static str {
        match self {
            Self::Unnumbered => "sch.tools.annotate",
            Self::All => "sch.tools.annotation.force_annotate_all_schematics",
        }
    }
}

/// Altium's Processing Order, as the engine names them.
const ORDERS: [(&str, &str); 4] = [
    ("down_then_across", "Down Then Across"),
    ("up_then_across", "Up Then Across"),
    ("across_then_down", "Across Then Down"),
    ("across_then_up", "Across Then Up"),
];

struct Change {
    sheet: String,
    before: String,
    after: String,
}

/// What the engine would change with these options, leaving the project alone.
fn preview(session: &mut Session, scope: Scope, order: &str, sheets: &[bool]) -> Result<Vec<Change>, String> {
    let chosen: Vec<usize> = sheets.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect();
    let v = session.run("sch.tools.annotation.preview", json!({"order": order, "sheets": chosen, "all": scope == Scope::All})).map_err(|error| error.to_string())?;
    let name = |i: u64| session.project.sheets.get(i as usize).map(|s| s.name.clone()).unwrap_or_default();
    Ok(v["changes"].as_array().into_iter().flatten().map(|c| Change {
        sheet: name(c["sheet"].as_u64().unwrap_or(0)),
        before: c["from"].as_str().unwrap_or_default().to_string(),
        after: c["to"].as_str().unwrap_or_default().to_string(),
    }).collect())
}

pub(super) struct Annotation {
    scope: Scope,
    /// The engine name of the processing order.
    order: &'static str,
    /// Which sheets are numbered, by sheet index.
    sheets: Vec<bool>,
    /// The options the list was last made with: when they differ the list is out of date.
    listed: (Scope, &'static str, Vec<bool>),
    revision: u64,
    changes: Result<Vec<Change>, String>,
}

impl Shell {
    pub(super) fn show_annotation(&mut self, scope: Scope) {
        let order = ORDERS[2].0;
        let sheets = vec![true; self.session.project.sheets.len()];
        self.annotation = Some(Annotation {
            scope,
            order,
            listed: (scope, order, sheets.clone()),
            revision: self.session.edits,
            changes: preview(&mut self.session, scope, order, &sheets),
            sheets,
        });
    }

    pub(super) fn annotation_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.annotation.take() else { return };
        let (mut open, mut update, mut accept) = (true, false, false);
        super::dialog::window(ctx, "Annotate", super::dialog::Size::Medium).id(egui::Id::unique("annotate_schematics")).open(&mut open).fade_in(false).show(ctx, |ui| {
            ui.columns(2, |cols| {
                cols[0].strong("Order of Processing");
                egui::ComboBox::from_id_salt("annotate_order").selected_text(ORDERS.iter().find(|o| o.0 == dialog.order).map_or("", |o| o.1)).show_ui(&mut cols[0], |ui| {
                    for (id, label) in ORDERS {
                        ui.selectable_value(&mut dialog.order, id, label);
                    }
                });
                cols[0].add_space(6.0);
                cols[0].strong("Matching Options");
                cols[0].radio_value(&mut dialog.scope, Scope::Unnumbered, "Unnumbered parts");
                cols[0].radio_value(&mut dialog.scope, Scope::All, "Reannotate all parts");
                cols[1].strong("Schematic Sheets To Annotate");
                egui::ScrollArea::vertical().id_salt("annotate_sheets").max_height(110.0).show(&mut cols[1], |ui| {
                    for (i, on) in dialog.sheets.iter_mut().enumerate() {
                        let name = self.session.project.sheets.get(i).map_or("", |s| s.name.as_str());
                        ui.checkbox(on, name);
                    }
                });
            });
            ui.separator();
            let stale = dialog.revision != self.session.edits || dialog.listed != (dialog.scope, dialog.order, dialog.sheets.clone());
            ui.horizontal(|ui| {
                ui.strong("Proposed Change List");
                if stale {
                    ui.weak("Out of date: press Update Changes List");
                }
            });
            let height = (ui.available_height() - 40.0).max(80.0);
            ui.add_enabled_ui(!stale, |ui| match &dialog.changes {
                Ok(changes) if changes.is_empty() => {
                    ui.label("No designators need to change.");
                }
                Ok(changes) => {
                    egui::ScrollArea::both().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("annotation_preview").num_columns(3).striped(true).show(ui, |ui| {
                            ui.strong("Current");
                            ui.strong("Proposed");
                            ui.strong("Sheet");
                            ui.end_row();
                            for row in changes {
                                ui.monospace(&row.before);
                                ui.monospace(&row.after);
                                ui.label(&row.sheet);
                                ui.end_row();
                            }
                        });
                    });
                }
                Err(error) => {
                    ui.label(error);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                update = ui.button("Update Changes List").clicked();
                let can = !stale && dialog.changes.as_ref().is_ok_and(|changes| !changes.is_empty());
                accept = ui.add_enabled(can, egui::Button::new("Accept Changes")).clicked();
            });
        });
        if update {
            dialog.listed = (dialog.scope, dialog.order, dialog.sheets.clone());
            dialog.revision = self.session.edits;
            dialog.changes = preview(&mut self.session, dialog.scope, dialog.order, &dialog.sheets);
        }
        if accept {
            let chosen: Vec<usize> = dialog.sheets.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect();
            self.engine(dialog.scope.command(), json!({"order": dialog.order, "sheets": chosen}));
        } else if open {
            self.annotation = Some(dialog);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_preview_leaves_designators_untouched_and_matches_apply() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        for (name, x) in [("R?", 1000), ("R1", 2000)] {
            shell.session.run("sch.place.part", json!({
                "sheet": 0, "part": "RES-0603", "at": [format!("{x}mil"), "1000mil"], "designator": name,
            })).unwrap();
        }
        let original = shell.session.project.clone();
        shell.dispatch("sch.tools.annotate");
        let dialog = shell.annotation.take().expect("Annotate opens a preview");
        assert_eq!(dialog.scope, Scope::Unnumbered);
        let rows = dialog.changes.unwrap();
        assert_eq!((&*rows[0].before, &*rows[0].after), ("R?", "R2"));
        assert_eq!(shell.session.project, original);

        shell.dispatch(Scope::All.command());
        let force = shell.annotation.take().expect("Force Annotate opens the same preview");
        assert_eq!(force.scope, Scope::All);
        assert_eq!(force.changes.unwrap().len(), 2);
        assert_eq!(shell.session.project, original);
        shell.session.run(Scope::All.command(), json!({})).unwrap();
        assert_eq!(shell.session.project.sch_components().map(|(_, c)| c.designator.as_str()).collect::<Vec<_>>(), ["R1", "R2"]);
        shell.session.undo();
        assert_eq!(shell.session.project, original);
    }
}
