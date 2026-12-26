//! Preview the same engine annotation command that Apply runs on the live project.

use super::Shell;
use coppercraft_model::{Project, sch};
use serde_json::json;
use std::collections::BTreeSet;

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

struct Change {
    sheet: String,
    before: String,
    after: String,
}

const ORDERS: [(&str, &str); 4] = [("up_then_across", "Up Then Across"), ("down_then_across", "Down Then Across"), ("across_then_up", "Across Then Up"), ("across_then_down", "Across Then Down")];

/// What the dialog's controls say, as the engine command's parameters.
#[derive(Clone, PartialEq)]
struct Options {
    order: usize,
    start: u32,
    suffix: String,
    /// Sheets left out of the run (Schematic Sheets To Annotate unticked); none means every sheet.
    skipped: BTreeSet<usize>,
}

impl Options {
    fn new() -> Self {
        Self { order: 3, start: 1, suffix: String::new(), skipped: BTreeSet::new() }
    }

    fn params(&self, sheets: usize) -> serde_json::Value {
        let wanted: Vec<usize> = (0..sheets).filter(|i| !self.skipped.contains(i)).collect();
        // An empty list means every sheet to the engine, so unticking them all leaves nothing to do.
        json!({"order": ORDERS[self.order].0, "start_index": self.start, "suffix": self.suffix, "sheets": if self.skipped.is_empty() { vec![] } else { wanted }})
    }
}

fn preview(project: &Project, scope: Scope, options: &Options) -> Result<Vec<Change>, String> {
    let mut draft = coppercraft_engine::session();
    draft.project = project.clone();
    if options.skipped.len() >= project.sheets.len() && !project.sheets.is_empty() {
        return Ok(vec![]);
    }
    draft.run(scope.command(), options.params(project.sheets.len())).map_err(|error| error.to_string())?;
    Ok(project.sch_components().zip(draft.project.sch_components())
        .filter_map(|((sheet, before), (_, after))| {
            let before = sch::part_designator(before);
            let after = sch::part_designator(after);
            (before != after).then(|| Change { sheet: sheet.name.clone(), before, after })
        })
        .collect())
}

pub(super) struct Annotation {
    scope: Scope,
    options: Options,
    revision: u64,
    changes: Result<Vec<Change>, String>,
}

impl Shell {
    pub(super) fn show_annotation(&mut self, scope: Scope) {
        self.annotation = Some(Annotation {
            scope,
            options: Options::new(),
            revision: self.session.edits,
            changes: preview(&self.session.project, scope, &Options::new()),
        });
    }

    pub(super) fn annotation_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.annotation.take() else { return };
        use crate::shell::dialog::{button, either_or, field, main_button, Part, Popup, Size};
        let (mut cancel, mut accept) = (false, false);
        let count = |dialog: &Annotation| dialog.changes.as_ref().map_or(0, |changes| changes.len());
        let sheets = self.session.project.sheets.len();
        let subtitle = format!("{sheets} sheet{}", if sheets == 1 { "" } else { "s" });
        let shown = Popup { id: "annotate", title: "Annotate Schematics", subtitle: &subtitle, size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                let (previous_scope, previous_options) = (dialog.scope, dialog.options.clone());
                either_or(ui, &mut dialog.scope, &[(Scope::Unnumbered, "Only unannotated parts"), (Scope::All, "Reannotate all parts (locked designators stay)")]);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Order of processing");
                    egui::ComboBox::from_id_salt("annotate_order").selected_text(ORDERS[dialog.options.order].1).show_ui(ui, |ui| {
                        for (i, (_, label)) in ORDERS.iter().enumerate() {
                            ui.selectable_value(&mut dialog.options.order, i, *label);
                        }
                    });
                    ui.label("Start index");
                    ui.add(egui::DragValue::new(&mut dialog.options.start).range(0..=9999));
                    ui.label("Suffix");
                    field(ui, &mut dialog.options.suffix, 40.0);
                });
                ui.collapsing("Schematic Sheets To Annotate", |ui| {
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for (i, sheet) in self.session.project.sheets.iter().enumerate() {
                            let mut on = !dialog.options.skipped.contains(&i);
                            if ui.checkbox(&mut on, &sheet.name).changed() {
                                if on { dialog.options.skipped.remove(&i); } else { dialog.options.skipped.insert(i); }
                            }
                        }
                    });
                });
                if super::soon::shown() {
                    ui.horizontal(|ui| {
                        ui.add_enabled(false, egui::Label::new("Matching Options (match parts by parameters and across sheets)"));
                        ui.label(egui::RichText::new("Soon").small().color(solidcraft_theme::Tokens::get().accent));
                    });
                }
                if previous_scope != dialog.scope || previous_options != dialog.options || dialog.revision != self.session.edits {
                    dialog.changes = preview(&self.session.project, dialog.scope, &dialog.options);
                    dialog.revision = self.session.edits;
                }
                match &dialog.changes {
                    Ok(changes) if changes.is_empty() => {}
                    Ok(changes) => {
                        egui::Grid::new("annotation_preview").num_columns(3).striped(true).show(ui, |ui| {
                            ui.strong("Sheet");
                            ui.strong("Current");
                            ui.strong("Proposed");
                            ui.end_row();
                            for row in changes {
                                ui.label(&row.sheet);
                                ui.monospace(&row.before);
                                ui.monospace(&row.after);
                                ui.end_row();
                            }
                        });
                    }
                    Err(_) => {}
                }
            }
            Part::Buttons => {
                let n = count(&dialog);
                let label = format!("Accept {n} Change{}", if n == 1 { "" } else { "s" });
                accept |= main_button(ui, &label, n > 0).clicked();
                cancel = button(ui, "Cancel").clicked();
            }
            Part::Status => match &dialog.changes {
                Ok(changes) if changes.is_empty() => {
                    ui.label("No designators need to change.");
                }
                Ok(_) => {
                    ui.label("Nothing changes until you accept.");
                }
                Err(error) => {
                    ui.colored_label(solidcraft_theme::Tokens::get().error, error);
                }
            },
        });
        accept |= shown.enter && count(&dialog) > 0;
        if accept {
            self.engine_start(dialog.scope.command(), dialog.options.params(self.session.project.sheets.len()));
        } else if !cancel && !shown.close {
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

    #[test]
    fn unticked_sheets_are_left_out_of_the_preview_and_the_run() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.session.run("sch.sheet.add", json!({"name": "Two"})).unwrap();
        for (sheet, x) in [(0, 1000), (1, 2000)] {
            shell.session.run("sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": [format!("{x}mil"), "1000mil"], "designator": "R?"})).unwrap();
        }
        let mut options = Options::new();
        assert_eq!(preview(&shell.session.project, Scope::Unnumbered, &options).unwrap().len(), 2);
        options.skipped.insert(0);
        let rows = preview(&shell.session.project, Scope::Unnumbered, &options).unwrap();
        assert_eq!(rows.len(), 1, "only the ticked sheet is annotated");
        assert_eq!(rows[0].sheet, shell.session.project.sheets[1].name);
        shell.session.run(Scope::Unnumbered.command(), options.params(shell.session.project.sheets.len())).unwrap();
        let names: Vec<String> = shell.session.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        assert!(names.contains(&"R?".to_string()) && names.contains(&"R1".to_string()), "{names:?}");
        options.skipped.insert(1);
        assert!(preview(&shell.session.project, Scope::All, &options).unwrap().is_empty(), "no sheets, nothing to do");
    }
}
