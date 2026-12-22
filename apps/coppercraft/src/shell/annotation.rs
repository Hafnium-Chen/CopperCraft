//! Preview the same engine annotation command that Apply runs on the live project.

use super::Shell;
use coppercraft_engine::Session;
use coppercraft_model::{Project, sch};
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

struct Change {
    sheet: String,
    before: String,
    after: String,
}

fn preview(project: &Project, scope: Scope) -> Result<Vec<Change>, String> {
    let mut draft = Session::default();
    draft.project = project.clone();
    draft.run(scope.command(), json!({})).map_err(|error| error.to_string())?;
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
    revision: u64,
    changes: Result<Vec<Change>, String>,
}

impl Shell {
    pub(super) fn show_annotation(&mut self, scope: Scope) {
        self.annotation = Some(Annotation {
            scope,
            revision: self.session.edits,
            changes: preview(&self.session.project, scope),
        });
    }

    pub(super) fn annotation_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.annotation.take() else { return };
        let result = crate::shell::dialog::modal(egui::Id::new("annotate_schematics")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() * 0.8).min(530.0));
            ui.heading("Annotate Schematics");
            let previous_scope = dialog.scope;
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut dialog.scope, Scope::Unnumbered, "Unnumbered parts");
                ui.radio_value(&mut dialog.scope, Scope::All, "Reannotate all parts");
            });
            if previous_scope != dialog.scope || dialog.revision != self.session.edits {
                dialog.changes = preview(&self.session.project, dialog.scope);
                dialog.revision = self.session.edits;
            }
            match &dialog.changes {
                Ok(changes) if changes.is_empty() => { ui.label("No designators need to change."); }
                Ok(changes) => {
                    let height = (ctx.content_rect().height() * 0.55).min(380.0);
                    egui::ScrollArea::both().max_height(height).show(ui, |ui| {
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
                    });
                }
                Err(error) => { ui.label(error); }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
                ui.add_enabled(
                    dialog.changes.as_ref().is_ok_and(|changes| !changes.is_empty()),
                    egui::Button::new("Apply"),
                ).clicked()
            }).inner
        });
        if result.inner {
            self.engine(dialog.scope.command(), json!({}));
        } else if !result.should_close() {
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
