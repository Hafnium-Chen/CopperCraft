//! The window that lists why a bill of materials would build the wrong board, before the file is
//! written: Cancel to put it right, or Export Anyway.

use super::Shell;
use super::dialog::{Part, Popup, Size, button, main_button};
use coppercraft_engine::commands::export_problems;
use coppercraft_engine::{Command, Error};
use serde_json::{Value, json};

type Then = Box<dyn FnOnce(&mut Shell, Option<Value>)>;

/// A command that was stopped, with what it takes to run it all the same.
pub struct Stopped {
    command: &'static Command,
    params: Value,
    /// The project's generation and replacement when it ran.
    before: (u64, u64),
    error: Error,
    then: Then,
}

/// Whether `error` stopped an export that can be written all the same.
pub fn asks(error: &Error) -> bool {
    !export_problems(&error.to_string()).is_empty()
}

impl Stopped {
    pub fn new(command: &'static Command, params: Value, before: (u64, u64), error: Error, then: Then) -> Self {
        Stopped { command, params, before, error, then }
    }
}

impl Shell {
    pub(super) fn export_anyway_window(&mut self, ctx: &egui::Context) {
        let Some(stopped) = &self.stopped else { return };
        let error = stopped.error.to_string();
        let problems = export_problems(&error);
        let (mut anyway, mut cancel) = (false, false);
        let shown = Popup { id: "export_anyway", title: "The Parts List Has Errors", subtitle: stopped.command.title, size: Size::Medium }.show_blocking(ctx, |ui, part| match part {
            Part::Body => {
                ui.label("Nothing was written yet. These would build the wrong board:");
                for p in &problems {
                    ui.add_space(6.0);
                    ui.horizontal_top(|ui| {
                        ui.colored_label(solidcraft_theme::Tokens::get().error, "\u{25CF}");
                        ui.add(egui::Label::new(*p).wrap());
                    });
                }
            }
            Part::Buttons => {
                cancel |= main_button(ui, "Cancel", true).clicked();
                anyway |= button(ui, "Export Anyway").on_hover_text("Write the files with these errors in them").clicked();
            }
            Part::Status => {}
        });
        // Enter is Cancel: writing a wrong parts list takes a click of its own.
        if anyway || cancel || shown.close || shown.enter {
            self.export_anyway_answer(anyway);
        }
    }

    fn export_anyway_answer(&mut self, anyway: bool) {
        let Some(Stopped { command, mut params, before, error, then }) = self.stopped.take() else { return };
        if anyway {
            params["export_anyway"] = json!(true);
            self.engine_job(command.id, params, then);
        } else {
            let value = self.engine_done(command.id, before, Err(error));
            then(self, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn finish(ctx: &egui::Context, shell: &mut Shell) {
        let start = std::time::Instant::now();
        while shell.job_running() {
            assert!(start.elapsed().as_secs() < 60, "the command never finished");
            ctx.run_ui(egui::RawInput::default(), |ui| shell.jobs_frame(ui.ctx())).textures_delta.clear();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_wrong_parts_list_is_written_only_after_export_anyway() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        for (id, params) in [
            ("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "2000mil"], "designator": "R1", "value": "10k"})),
            ("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "3000mil"], "designator": "R2", "value": "10k"})),
            ("pcb.outline.rect", json!({"board": 0, "a": [0, 0], "b": ["40mm", "30mm"]})),
            ("pcb.update_from_schematic", json!({})),
        ] {
            shell.session.run(id, params).unwrap();
        }
        // R1 is deleted from the schematic and still on the board.
        shell.session.project.sheets[0].items.remove(0);
        let path = std::env::temp_dir().join(format!("cc-export-anyway-{}.csv", std::process::id()));
        for anyway in [false, true] {
            shell.engine_job("reports.export_csv", json!({"path": path}), |shell, v| shell.messages.push(format!("then {}", v.is_some())));
            finish(&ctx, &mut shell);
            assert!(shell.stopped.is_some() && !path.exists(), "it asks first");
            assert!(!shell.messages.last().is_some_and(|m| m.starts_with("then")), "what follows waits for the answer");
            shell.export_anyway_answer(anyway);
            finish(&ctx, &mut shell);
            assert!(shell.stopped.is_none());
            assert_eq!(path.exists(), anyway);
            assert_eq!(shell.messages.last(), Some(&format!("then {anyway}")));
            shell.messages.push("next".into());
        }
        assert!(std::fs::read_to_string(&path).unwrap().contains("R1"));
        std::fs::remove_file(&path).unwrap();
    }
}
