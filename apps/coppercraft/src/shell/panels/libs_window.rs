//! Design > Add/Remove Library: the libraries added to the project, updating and committing the
//! ones in git, and adding more: a file here, a git repository or KiCad's.

use crate::shell::Shell;
use crate::shell::dialog::{Part as Area, Popup, Size, button};
use coppercraft_engine::commands::contribute::address;
use egui::{RichText, Ui, vec2};
use serde_json::{Value, json};

/// What the window was asked to do.
enum Ask {
    Run(&'static str, Value),
    AddFile,
    Import(&'static str),
}

/// A library's line: its name, where it is, and its pinned commit if it is in git.
struct Line {
    name: String,
    at: String,
    rev: Option<String>,
}

impl Shell {
    /// The window, while it is open.
    pub(in crate::shell) fn libs_window(&mut self, ctx: &egui::Context) {
        if !self.pn.libs_open {
            return;
        }
        let lines: Vec<Line> = self.session.project.libraries.iter().filter(|l| l.name != "project").map(|l| {
            let git = !l.url.is_empty();
            Line { name: l.name.clone(), at: if git { format!("{} in {}", l.path, l.url) } else { l.path.clone() }, rev: git.then(|| l.rev.chars().take(8).collect()) }
        }).collect();
        let (mut close, mut ask) = (false, None);
        let shown = Popup { id: "libs_window", title: "Add/Remove Library", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Area::Body => {
                ui.label("Libraries added to this project. Their parts show in the Projects and Components panels.");
                if lines.is_empty() {
                    ui.weak("None yet. The project's own library is always there.");
                }
                lines.iter().for_each(|l| line(ui, l, &mut ask));
                if let Some((id, params, at)) = &self.pn.lib_asked && let Some(name) = params["name"].as_str().filter(|n| lines.iter().any(|l| l.name == *n)) {
                    ui.add_space(12.0);
                    if crate::shell::contribute::ask_address(ui, name, at) {
                        let mut params = params.clone();
                        params["approve_address"] = json!(at);
                        ask = Some(Ask::Run(id, params));
                    }
                }
                ui.add_space(12.0);
                self.libs_git_form(ui, &mut ask);
            }
            Area::Buttons => {
                close |= button(ui, "Close").clicked();
                if button(ui, "Add Library...").on_hover_text("A .cclib file on this computer").clicked() {
                    ask = Some(Ask::AddFile);
                }
            }
            Area::Status => {}
        });
        self.pn.libs_open = !shown.close && !close;
        match ask {
            Some(Ask::AddFile) => self.lib_add_dialog(),
            Some(Ask::Import(id)) => { self.file_command(id); }
            Some(Ask::Run(id, params)) => self.libs_run(id, params),
            None => {}
        }
    }

    fn libs_git_form(&mut self, ui: &mut Ui, ask: &mut Option<Ask>) {
        ui.strong("Add a library kept in git");
        for (i, hint) in ["Name", "Git url or path", "File or folder in the repository (parts.cclib, passives, .)"].into_iter().enumerate() {
            ui.add(egui::TextEdit::singleline(&mut self.pn.lib_form[i]).hint_text(hint).margin(egui::Margin::symmetric(8, 5)).desired_width(f32::INFINITY));
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Add from Git").clicked() {
                let [name, url, path] = &self.pn.lib_form;
                *ask = Some(Ask::Run("library.add", json!({"name": name, "url": url, "path": path})));
            }
            if button(ui, "Import KiCad Library...").on_hover_text("One symbol file (.kicad_sym) and footprint folders (.pretty) into the project's library, Not verified").clicked() {
                *ask = Some(Ask::Import("app.import.kicad_library"));
            }
            if button(ui, "KiCad Folders...").on_hover_text("KiCad's whole symbols and footprints folders (about 18000 parts, takes half a minute)").clicked() {
                *ask = Some(Ask::Import("app.import.kicad_folders"));
            }
        });
        match &self.pn.lib_out {
            Some(Ok(t)) => drop(ui.weak(t)),
            Some(Err(e)) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
            None => {}
        }
    }

    pub(in crate::shell) fn libs_run(&mut self, id: &'static str, params: Value) {
        (self.pn.lib_asked, self.pn.lib_out) = (None, None);
        // The project names the address: ask before anything goes to a new one.
        if matches!(id, "library.update" | "library.commit")
            && let Ok((at, false)) = address(&self.session, params["name"].as_str().unwrap_or(""))
            && params["approve_address"] != at.as_str()
        {
            self.pn.lib_asked = Some((id, params, at));
            return;
        }
        let r = self.session.run(id, params).map(|v| v.to_string()).map_err(|e| e.to_string());
        if r.is_ok() && id == "library.add" {
            self.pn.lib_form = Default::default();
        }
        self.pn.lib_out = Some(r);
        self.pn_library_changed();
    }
}

fn line(ui: &mut Ui, l: &Line, ask: &mut Option<Ask>) {
    ui.add_space(6.0);
    ui.strong(&l.name);
    ui.add(egui::Label::new(RichText::new(&l.at).weak()).truncate()).on_hover_text(&l.at);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let mut act = |ui: &mut Ui, text: &str, tip: &str, id: &'static str, params: Value| {
            if button(ui, text).on_hover_text(tip).clicked() {
                *ask = Some(Ask::Run(id, params));
            }
        };
        if let Some(rev) = &l.rev {
            act(ui, "Update", "Fetch and show what changed; nothing moves until you Apply", "library.update", json!({"name": l.name}));
            act(ui, "Apply", "Move the pin to the latest commit", "library.update", json!({"name": l.name, "apply": true}));
            act(ui, "Commit", "Commit the parts you made or edited in this library, push them and move the pin", "library.commit", json!({"name": l.name}));
            act(ui, "Remove", "Unpin; the parts the design uses stay in the project", "library.remove", json!({"name": l.name}));
            ui.weak(format!("at {rev}"));
        } else {
            act(ui, "Remove", "Take it off the project; the parts the design uses stay", "library.remove", json!({"name": l.name}));
        }
    });
}
