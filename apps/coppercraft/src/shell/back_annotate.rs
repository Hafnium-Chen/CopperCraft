//! Tools > Annotation > Back Annotate Schematics and Import Component Designators: both show the
//! proposed Current to New list from `sch.back_annotate` (previewed on a copy), and Accept Changes
//! runs it for real as one undo step.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::Shell;
use coppercraft_engine::Session;
use serde_json::{Value, json};

pub struct BackAnnotate {
    /// The designator file for Import Component Designators; none means "take them from the board".
    file: Option<String>,
    board: usize,
    changes: Result<Vec<(String, String)>, String>,
}

impl BackAnnotate {
    fn params(&self, preview: bool) -> Value {
        match &self.file {
            Some(f) => json!({"file": f, "preview": preview}),
            None => json!({"board": self.board, "preview": preview}),
        }
    }

    fn refresh(&mut self, s: &Session) {
        let mut copy = coppercraft_engine::session_with(s.project.clone());
        copy.library = s.library.clone();
        self.changes = copy.run("sch.back_annotate", self.params(true)).map_err(|e| e.to_string()).map(|r| {
            let field = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
            r["changes"].as_array().into_iter().flatten().map(|c| (field(c, "from"), field(c, "to"))).collect()
        });
    }
}

impl Shell {
    pub(super) fn show_back_annotate(&mut self, import: bool) {
        let file = if import {
            let mut dlg = super::dialog::FileDialog::new().set_title("Designator list (one `Current New` pair per line)").add_filter("Designator list", &["was", "txt", "csv"]);
            if let Some(dir) = self.session.path.as_deref().and_then(|p| p.parent()) {
                dlg = dlg.set_directory(dir);
            }
            match dlg.pick_file() {
                Some(p) => Some(p.display().to_string()),
                None => return,
            }
        } else {
            None
        };
        let mut d = BackAnnotate { file, board: 0, changes: Ok(vec![]) };
        d.refresh(&self.session);
        self.back_annotate = Some(d);
    }

    pub(super) fn back_annotate_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.back_annotate.take() else { return };
        let (mut accept, mut refresh, mut cancel) = (false, false, false);
        let can = matches!(&d.changes, Ok(c) if !c.is_empty());
        let boards = self.session.project.boards.len();
        let title = if d.file.is_some() { "Import Component Designators" } else { "Back Annotate Schematics" };
        let shown = Popup { id: "back_annotate", title, subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Part::Body => {
                match &d.file {
                    Some(f) => { ui.label(format!("From file {f}")); }
                    None if boards > 1 => {
                        ui.horizontal(|ui| {
                            ui.label("Board");
                            for (i, b) in self.session.project.boards.iter().enumerate() {
                                refresh |= ui.selectable_value(&mut d.board, i, &b.name).changed();
                            }
                        });
                    }
                    None => { ui.label("Designators on the board are carried back to every schematic sheet."); }
                }
                match &d.changes {
                    Err(e) => { ui.colored_label(egui::Color32::LIGHT_RED, e); }
                    Ok(c) if c.is_empty() => { ui.label("No designators need to change."); }
                    Ok(c) => {
                        egui::ScrollArea::vertical().max_height(ui.available_height()).show(ui, |ui| {
                            egui::Grid::new("back_annotate_changes").num_columns(2).striped(true).show(ui, |ui| {
                                ui.strong("Current");
                                ui.strong("New");
                                ui.end_row();
                                for (from, to) in c {
                                    ui.monospace(from);
                                    ui.monospace(to);
                                    ui.end_row();
                                }
                            });
                        });
                    }
                }
            }
            Part::Buttons => {
                accept |= main_button(ui, "Accept Changes", can).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if refresh {
            d.refresh(&self.session);
        }
        if accept || shown.enter && can {
            self.engine_start("sch.back_annotate", d.params(false));
        } else if !shown.close && !cancel {
            self.back_annotate = Some(d);
        }
    }
}
