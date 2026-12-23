//! The libraries of the Projects panel: the project's own (with parts not yet saved), whose parts
//! the panel lists itself, and every library added to the project, with its parts under it.
//! Also the Design > Add/Remove Library window.

use crate::shell::{DocKind, Shell, icons};
use egui::{Sense, Ui, Vec2};
use serde_json::json;

/// Parts listed under one library; a whole KiCad import is searched in Components instead.
const SHOWN: usize = 200;

pub(super) struct Lib {
    pub title: String,
    /// The name `library.remove` takes; None for the project's own library.
    remove: Option<String>,
    pub parts: Vec<PartRow>,
    pub more: usize,
}

pub(super) struct PartRow {
    pub id: String,
    pub footprint: String,
    /// It names no footprint and has no pads.
    pub symbol_only: bool,
    /// Has changes (or is new) and is not saved.
    pub dirty: bool,
    /// Not in any library yet, so it cannot be placed.
    unsaved: bool,
}

/// What a click or right-click in the section asked for.
pub(super) enum LibDo {
    Open(String, DocKind),
    Place(String),
    Remove(String),
    Command(&'static str),
}

/// The right-click entries shared by the parts heading and each library.
pub(super) fn library_menu(ui: &mut Ui, todo: &mut Option<LibDo>) {
    for (label, id) in [("New Component", "app.new.library.schematic_library"), ("New Footprint", "app.new.library.pcb_library"), ("Add Existing Library...", "app.library.add_existing")] {
        if ui.button(label).clicked() {
            *todo = Some(LibDo::Command(id));
            ui.close();
        }
    }
}

impl Shell {
    pub(super) fn pn_libs(&self) -> Vec<Lib> {
        let s = &self.session;
        let open = |id: &str| s.editing.iter().position(|p| p.id == id);
        let row = |id: &str| {
            let at = open(id);
            let part = at.map(|i| &s.editing[i]).or_else(|| s.library.get(id));
            let unsaved = s.library.get(id).is_none();
            let changed = at.and_then(|i| self.document_changes.parts.get(i)).is_some_and(|&(symbol, footprint)| symbol || footprint);
            PartRow { id: id.to_string(), footprint: part.map(|p| p.footprint.name.clone()).unwrap_or_default(), symbol_only: part.is_some_and(coppercraft_parts::Part::symbol_only), dirty: changed || unsaved, unsaved }
        };
        let list = |title: String, remove: Option<String>, mut ids: Vec<&str>| {
            ids.sort_unstable();
            ids.dedup();
            let more = ids.len().saturating_sub(SHOWN);
            Lib { title, remove, parts: ids.into_iter().take(SHOWN).map(row).collect(), more }
        };
        // The project's own library: its saved parts, then the parts open in the editor that no
        // library holds yet.
        let own_file = s.project_lib_path().and_then(|l| l.file_name().map(|n| n.to_string_lossy().to_string()));
        let own: Vec<&str> = s.project_parts.iter().map(String::as_str).chain(s.editing.iter().filter(|p| s.library.get(&p.id).is_none()).map(|p| p.id.as_str())).collect();
        let mut libs = vec![list(own_file.clone().unwrap_or_else(|| "Project library (not saved yet)".into()), None, own)];
        for l in s.project.libraries.iter().filter(|l| !(l.url.is_empty() && (l.name == "project" || Some(&l.path) == own_file.as_ref()))) {
            let ids = s.pinned.iter().filter(|(_, (name, _))| *name == l.name).map(|(id, _)| id.as_str()).collect();
            let title = if l.url.is_empty() { std::path::Path::new(&l.path).file_name().map_or_else(|| l.path.clone(), |n| n.to_string_lossy().to_string()) } else { format!("{} (git {})", l.name, &l.rev[..l.rev.len().min(8)]) };
            libs.push(list(title, Some(l.name.clone()), ids));
        }
        libs
    }
}

/// Draw the libraries added to the project; returns what was asked.
pub(super) fn tree(ui: &mut Ui, libs: &[Lib], todo: &mut Option<LibDo>) {
    for lib in libs {
        let h = egui::CollapsingHeader::new(&lib.title).id_salt(("pn_lib", &lib.remove)).default_open(libs.len() == 1).show(ui, |ui| {
            if lib.parts.is_empty() {
                ui.weak("No parts (the library file is missing or empty)");
            }
            for part in &lib.parts {
                part_row(ui, lib, part, todo);
            }
            if lib.more > 0 {
                ui.weak(format!("{} more: search them in the Components panel", lib.more));
            }
        });
        h.header_response.context_menu(|ui| {
            library_menu(ui, todo);
            if let Some(name) = &lib.remove
                && ui.button("Remove from Project").on_hover_text("The library file is left as it is").clicked()
            {
                *todo = Some(LibDo::Remove(name.clone()));
                ui.close();
            }
        });
    }
}

/// A part's right-click menu.
pub(super) fn part_menu(ui: &mut Ui, part: &PartRow, todo: &mut Option<LibDo>) {
    for (label, kind) in [("Edit Symbol", DocKind::Schematic), ("Edit Footprint", DocKind::Pcb)] {
        if ui.button(label).clicked() {
            *todo = Some(LibDo::Open(part.id.clone(), kind));
            ui.close();
        }
    }
    if ui.add_enabled(!part.unsaved, egui::Button::new("Place")).on_disabled_hover_text("Save the part first").clicked() {
        *todo = Some(LibDo::Place(part.id.clone()));
        ui.close();
    }
}

fn part_row(ui: &mut Ui, lib: &Lib, part: &PartRow, todo: &mut Option<LibDo>) {
    let id = ui.make_persistent_id(("pn_part", &lib.remove, &part.id));
    let open = part.unsaved || lib.parts.len() <= 8;
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open)
        .show_header(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icons::doc(ui.painter(), r, "schematic");
            let label = if part.dirty { format!("{} *", part.id) } else { part.id.clone() };
            let r = ui.selectable_label(false, label).on_hover_text("Double-click to edit its symbol and footprint");
            if r.double_clicked() {
                *todo = Some(LibDo::Open(part.id.clone(), DocKind::Schematic));
            }
            r.context_menu(|ui| part_menu(ui, part, todo));
        })
        .body(|ui| {
            let footprint = if part.footprint.is_empty() { "Footprint".to_string() } else { format!("Footprint {}", part.footprint) };
            for (label, icon, kind) in [("Symbol".to_string(), "schematic", DocKind::Schematic), (footprint, "pcb", DocKind::Pcb)] {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    icons::doc(ui.painter(), r, icon);
                    if ui.selectable_label(false, label).on_hover_text("Double-click to open its tab").double_clicked() {
                        *todo = Some(LibDo::Open(part.id.clone(), kind));
                    }
                });
            }
        });
}

impl Shell {
    pub(super) fn pn_lib_do(&mut self, what: LibDo) {
        match what {
            LibDo::Open(id, kind) => self.lib_open_part(&id, kind),
            LibDo::Place(id) => self.pn_place(id),
            LibDo::Remove(name) => {
                self.engine("library.remove", json!({"name": name}));
            }
            LibDo::Command(id) => self.dispatch(id),
        }
    }

    /// Ask for a .cclib file and list it in the project.
    pub(in crate::shell) fn lib_add_dialog(&mut self) {
        if let Some(path) = crate::shell::dialog::FileDialog::new().set_title("Library to add to the project").add_filter("CopperCraft library", &["cclib"]).pick_file() {
            self.lib_add(&path);
        }
    }

    pub(in crate::shell) fn lib_add(&mut self, path: &std::path::Path) {
        if self.engine("library.add", json!({"path": path})).is_some() {
            self.show_panel("view.panel.projects");
        }
    }

    /// Design > Add/Remove Library: the project's libraries, while the window is open.
    pub(in crate::shell) fn libs_window(&mut self, ctx: &egui::Context) {
        if !self.pn.libs_open {
            return;
        }
        let libs: Vec<(String, String)> = self.session.project.libraries.iter().filter(|l| l.name != "project").map(|l| (l.name.clone(), if l.url.is_empty() { l.path.clone() } else { format!("{} in {}", l.path, l.url) })).collect();
        let (mut open, mut add, mut remove) = (true, false, None);
        crate::shell::dialog::window(ctx, "Add/Remove Library", crate::shell::dialog::Size::Medium).id(egui::Id::unique("libs_window")).open(&mut open).show(ctx, |ui| {
            ui.label("Libraries added to this project. Their parts show in the Projects and Components panels.");
            if libs.is_empty() {
                ui.weak("None yet. The project's own library is always there.");
            }
            for (name, at) in &libs {
                ui.horizontal(|ui| {
                    if ui.button("Remove").clicked() {
                        remove = Some(name.clone());
                    }
                    ui.strong(name);
                    ui.weak(at);
                });
            }
            ui.separator();
            add = ui.button("Add Library...").on_hover_text("A .cclib file on this computer (a git library is added in the Components panel)").clicked();
        });
        self.pn.libs_open = open;
        if add {
            self.lib_add_dialog();
        }
        if let Some(name) = remove {
            self.engine("library.remove", json!({"name": name}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_of_built_in_parts_lists_them() {
        let dir = std::env::temp_dir().join(format!("cc-std-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Shell::new(&egui::Context::default(), None);
        let part = s.session.library.get("RES-0603").unwrap().clone();
        coppercraft_parts::cclib::merge_into(&dir.join("std-copy.cclib"), [part]).unwrap();
        s.session.run("library.add", serde_json::json!({"path": dir.join("std-copy.cclib")})).unwrap();
        let libs = s.pn_libs();
        let lib = libs.iter().find(|l| l.title == "std-copy.cclib").expect("the library is in the tree");
        assert_eq!(lib.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["RES-0603"]);
        std::fs::remove_dir_all(dir).ok();
    }
}
