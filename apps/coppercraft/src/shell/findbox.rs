//! Edit > Find Text (Ctrl+F) and Replace Text (Ctrl+H): one small dialog over the
//! `edit.find_text` and `edit.replace_text` commands. Find selects every match; Replace All
//! edits designators, values, net labels, port names and text on every sheet.
//! Dev: `find:<text>` and `replace:<text>` fill the fields, `find:go` and `replace:go` press the buttons.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::Shell;
use serde_json::json;

#[derive(Default)]
pub struct FindBox {
    pub open: bool,
    pub replace: bool,
    pub text: String,
    pub with: String,
    pub case: bool,
    pub word: bool,
    pub status: String,
}

impl Shell {
    pub(super) fn open_find(&mut self, replace: bool) {
        self.findbox.open = true;
        self.findbox.replace = replace;
    }

    fn find_params(&self) -> serde_json::Value {
        let f = &self.findbox;
        json!({"text": f.text, "case_sensitive": f.case, "whole_word": f.word})
    }

    pub(super) fn find_go(&mut self) {
        let p = self.find_params();
        match self.engine("edit.find_text", p) {
            Some(v) => self.findbox.status = format!("{} found (selected)", v["count"].as_u64().unwrap_or(0)),
            None => self.findbox.status = self.messages.last().cloned().unwrap_or_default().trim().to_string(),
        }
    }

    pub(super) fn replace_go(&mut self) {
        let f = &self.findbox;
        let p = json!({"find": f.text, "replace": f.with, "case_sensitive": f.case, "whole_word": f.word});
        match self.engine("edit.replace_text", p) {
            Some(v) => self.findbox.status = format!("{} replaced", v["count"].as_u64().unwrap_or(0)),
            None => self.findbox.status = self.messages.last().cloned().unwrap_or_default().trim().to_string(),
        }
    }

    pub(super) fn find_window(&mut self, ctx: &egui::Context) {
        if !self.findbox.open {
            return;
        }
        let (mut find, mut replace, mut close) = (false, false, false);
        let title = if self.findbox.replace { "Find and Replace Text" } else { "Find Text" };
        let f = &mut self.findbox;
        let shown = Popup { id: "findbox", title, subtitle: "", size: Size::Small }.show(ctx, |ui, part| match part {
            Part::Body => {
                egui::Grid::new("findbox_grid").num_columns(2).show(ui, |ui| {
                    ui.label("Text to find");
                    ui.add(egui::TextEdit::singleline(&mut f.text).desired_width(260.0));
                    ui.end_row();
                    if f.replace {
                        ui.label("Replace with");
                        ui.add(egui::TextEdit::singleline(&mut f.with).desired_width(260.0));
                        ui.end_row();
                    }
                });
                ui.checkbox(&mut f.case, "Case sensitive");
                ui.checkbox(&mut f.word, "Whole word");
            }
            Part::Buttons => {
                find |= main_button(ui, "Find", true).clicked();
                if f.replace {
                    replace |= button(ui, "Replace All").clicked();
                }
                close |= button(ui, "Close").clicked();
            }
            Part::Status => {
                ui.add(egui::Label::new(&f.status).truncate());
            }
        });
        self.findbox.open = !shown.close && !close;
        if find || shown.enter {
            self.find_go();
        }
        if replace {
            self.replace_go();
        }
    }
}
