//! The libraries of the Projects panel: the project's own (with parts not yet saved), then every
//! library added to the project, each with its parts. Also the Design > Add/Remove Library window.

use super::project_nodes::stem;
use crate::shell::dialog::{Part as Area, Popup, Size, button};
use crate::shell::{DocKind, Shell};
use coppercraft_parts::Part;
use egui::Ui;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(super) struct Lib {
    pub title: String,
    /// Where it is, in words.
    pub file: String,
    /// Its file, if it is one on this computer.
    pub path: Option<PathBuf>,
    /// The name `library.remove` takes; None for the project's own library.
    pub remove: Option<String>,
    pub parts: Vec<PartRow>,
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

/// What the lists were made from: they are made again when any of it changes.
pub(super) type Made = ((u64, u64), u64, [usize; 4], Option<PathBuf>);

/// The right-click entries shared by Component Libraries and each library.
pub(super) fn library_menu(ui: &mut Ui, todo: &mut Option<LibDo>) {
    for (label, id) in [("New Component", "app.new.library.schematic_library"), ("New Footprint", "app.new.library.pcb_library"), ("Add Existing Library...", "app.library.add_existing")] {
        if ui.button(label).clicked() {
            *todo = Some(LibDo::Command(id));
            ui.close();
        }
    }
}

/// A library's right-click menu.
pub(super) fn lib_menu(ui: &mut Ui, lib: &Lib, todo: &mut Option<LibDo>) {
    library_menu(ui, todo);
    if let Some(name) = &lib.remove
        && ui.button("Remove from Project").on_hover_text("The library file is left as it is").clicked()
    {
        *todo = Some(LibDo::Remove(name.clone()));
        ui.close();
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

impl Shell {
    /// The project's own library, then the ones added to it, made once per change.
    pub(super) fn pn_libs(&mut self) -> Rc<Vec<Lib>> {
        self.update_document_changes();
        let s = &self.session;
        let made = (s.document_change_revision(), s.project_generation(), [s.library.parts.len(), s.pinned.len(), s.editing.len(), s.project.libraries.len()], s.path.clone());
        if let Some((_, libs)) = self.pn.libs.as_ref().filter(|(m, _)| *m == made) {
            return libs.clone();
        }
        let libs = Rc::new(self.pn_list_libs());
        self.pn.libs = Some((made, libs.clone()));
        libs
    }

    fn pn_list_libs(&self) -> Vec<Lib> {
        let s = &self.session;
        let row = |p: &Part, open: Option<usize>, unsaved: bool| {
            let changed = open.and_then(|i| self.document_changes.parts.get(i)).is_some_and(|&(symbol, footprint)| symbol || footprint);
            PartRow { id: p.id.clone(), footprint: p.footprint.name.clone(), symbol_only: p.symbol_only(), dirty: changed || unsaved, unsaved }
        };
        let open: HashMap<&str, usize> = s.editing.iter().enumerate().map(|(i, p)| (p.id.as_str(), i)).collect();
        let mine: HashSet<&str> = s.project_parts.iter().map(String::as_str).collect();
        // By library name, "" for the project's own. The last part with an id is the one it means.
        let mut parts: HashMap<&str, BTreeMap<&str, PartRow>> = HashMap::new();
        for p in &s.library.parts {
            let mut add = |library| {
                let at = open.get(p.id.as_str()).copied();
                parts.entry(library).or_default().insert(&p.id, row(at.map_or(p, |i| &s.editing[i]), at, false));
            };
            if mine.contains(p.id.as_str()) {
                add("");
            }
            if let Some((library, _)) = s.pinned.get(&p.id) {
                add(library);
            }
        }
        // The parts open in the editor that no library holds yet.
        for (i, p) in s.editing.iter().enumerate().filter(|(_, p)| s.library.get(&p.id).is_none()) {
            parts.entry("").or_default().insert(&p.id, row(p, Some(i), true));
        }
        let mut lib = |key: &str, title: String, file: String, path: Option<PathBuf>| Lib { title, file, path, remove: (!key.is_empty()).then(|| key.to_string()), parts: parts.remove(key).unwrap_or_default().into_values().collect() };
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // The project's own library: its saved parts, then the parts not saved yet.
        let own = s.project_lib_path();
        let own_file = own.as_deref().map(name);
        let mut libs = vec![match own {
            Some(f) => lib("", stem(&f), name(&f), Some(f)),
            None => lib("", "Project library".into(), "Project library (not saved yet)".into(), None),
        }];
        let dir = s.path.as_deref().map(|p| if p.is_dir() { p } else { p.parent().unwrap_or(p) });
        for l in s.project.libraries.iter().filter(|l| !(l.url.is_empty() && (l.name == "project" || Some(&l.path) == own_file.as_ref()))) {
            let path = Path::new(&l.path);
            libs.push(if l.url.is_empty() {
                lib(&l.name, stem(path), l.path.clone(), dir.map(|d| d.join(path)))
            } else {
                lib(&l.name, l.name.clone(), format!("{} in {} (git {})", l.path, l.url, &l.rev[..l.rev.len().min(8)]), None)
            });
        }
        libs
    }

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
        let (mut close, mut add, mut remove) = (false, false, None);
        let shown = Popup { id: "libs_window", title: "Add/Remove Library", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Area::Body => {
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
            }
            Area::Buttons => {
                close |= button(ui, "Close").clicked();
                add |= button(ui, "Add Library...").on_hover_text("A .cclib file on this computer (a git library is added in the Components panel)").clicked();
            }
            Area::Status => {}
        });
        self.pn.libs_open = !shown.close && !close;
        if add {
            self.lib_add_dialog();
        }
        if let Some(name) = remove {
            self.engine("library.remove", json!({"name": name}));
        }
    }
}
