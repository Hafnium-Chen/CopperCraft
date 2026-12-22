//! The query box PCB Filter and SCH Filter share: the query with Ctrl+Enter (Cmd+Enter on a Mac), option rows, Apply
//! and Clear, examples, and the result with its warnings. Only the options, the extra buttons and
//! the command each panel runs differ.

use egui::Ui;
use serde_json::Value;

/// What the user asked for this frame.
#[derive(PartialEq, Eq)]
pub(super) enum Act {
    None,
    Apply,
    Clear,
}

/// Draw the query box. `options` draws rows under the query; `buttons` adds to the Apply and Clear
/// row and returns true to apply (a history pick or a net that sets the query).
pub(super) fn query_box(ui: &mut Ui, query: &mut String, intro: &str, hint: &str, examples: &[&str], options: impl FnOnce(&mut Ui), buttons: impl FnOnce(&mut Ui, &mut String) -> bool) -> Act {
    let mut act = Act::None;
    ui.weak(intro);
    let r = ui.add(egui::TextEdit::multiline(query).hint_text(hint).desired_rows(2).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command) {
        act = Act::Apply;
    }
    options(ui);
    ui.horizontal(|ui| {
        let keys = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter));
        if ui.button("Apply").on_hover_text(format!("Run the query ({keys})")).clicked() {
            act = Act::Apply;
        }
        if ui.button("Clear").on_hover_text("Clear the query and the selection").clicked() {
            query.clear();
            act = Act::Clear;
        }
        if buttons(ui, query) {
            act = Act::Apply;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Examples:");
        for q in examples {
            if ui.small_button(*q).clicked() {
                *query = (*q).into();
                act = Act::Apply;
            }
        }
    });
    act
}

/// The last result: a prompt, the error, or `ok` on the command's answer, then its warnings.
pub(super) fn query_result(ui: &mut Ui, out: &Option<Result<Value, String>>, ok: impl FnOnce(&mut Ui, &Value)) {
    ui.separator();
    match out {
        None => {
            ui.weak("Type a query and Apply");
        }
        Some(Err(e)) => {
            ui.colored_label(solidcraft_theme::Tokens::get().error, e);
        }
        Some(Ok(v)) => {
            ok(ui, v);
            for w in v["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                ui.weak(w);
            }
        }
    }
}
