//! The Libraries section of the Projects panel: the project's own library (with what is open and
//! not saved yet), then every library added to the project. Each lists its parts and, on their
//! own, its footprints: a part links to a footprint, and several parts may link to one.
//! Also the Design > Add/Remove Library window.

use super::project_find::holds;
use super::project_tree::{Fold, Glyph, NOTE, Row, heading};
use crate::shell::fp_choose::Target;
use crate::shell::footprint_tools::{Ask, What, parts_text};
use crate::shell::{DocKind, Shell};
use coppercraft_engine::commands::{footprint, part_fp};
use coppercraft_parts::Part;
use egui::{Align, Key, RichText, Ui};
use serde_json::{Value, json};
use solidcraft_theme::Tokens;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// Rows listed in one group; a whole KiCad import is searched in Components instead.
const SHOWN: usize = 200;

pub(super) struct Lib {
    pub title: String,
    note: String,
    /// Where it is on disk.
    file: String,
    /// The name `library.remove` takes; None for the project's own library.
    remove: Option<String>,
    pub parts: Vec<PartRow>,
    pub footprints: Vec<FpRow>,
}

impl Lib {
    /// Names a row (a part id, a footprint name, or "" for the group) in the folds and the selection.
    fn key(&self, group: &str, row: &str) -> String {
        format!("{}|{group}|{row}", self.remove.as_deref().unwrap_or_default())
    }
}

pub(super) struct PartRow {
    pub id: String,
    pub footprint: String,
    /// Has changes (or is new) and is not saved.
    pub dirty: bool,
    /// Not in any library yet, so it cannot be placed.
    unsaved: bool,
}

pub(super) struct FpRow {
    pub name: String,
    /// The parts that link to it.
    pub parts: Vec<String>,
    /// Open with changes that are not saved.
    pub dirty: bool,
    /// Open and never saved, so no library has it.
    unsaved: bool,
    /// The params that name it for the `footprint.*` commands.
    which: Value,
    file: Option<PathBuf>,
}

/// What the lists were made from: they are made again when any of it changes.
type Made = ((u64, u64), u64, [usize; 4], Option<PathBuf>);

/// The section between frames.
#[derive(Default)]
pub struct Tree {
    made: Option<(Made, Rc<Vec<Lib>>)>,
    /// Rows folded or unfolded by hand; the rest are as they start.
    folds: HashMap<String, bool>,
    selected: Vec<String>,
    /// The part rows drawn on this frame and the last, in order: a Shift+click selects a run of them.
    rows: [Vec<String>; 2],
    /// Where that run starts: the row clicked last without Shift.
    anchor: String,
    /// Scroll to the first selected row on the next frame.
    reveal: bool,
}

/// What a click or right-click in the section asked for.
pub(super) enum LibDo {
    Open(String, DocKind),
    Place(String),
    ChooseFootprint(String),
    /// Send these parts to a shared library.
    Contribute(Vec<String>),
    Remove(String),
    Command(&'static str),
    /// Start one in this library (None: the project's own).
    NewFootprint(Option<String>),
    OpenFootprint(Value),
    Ask(Ask),
    /// Select these parts in the library with this title.
    ShowParts(String, Vec<String>),
    FindOnBoard(String),
}

/// The entries that add to a library, shared by the section's + button and each library's menu.
fn library_menu(ui: &mut Ui, library: Option<&str>, todo: &mut Option<LibDo>) {
    for (label, what) in [
        ("New Component", LibDo::Command("app.new.library.schematic_library")),
        ("New Footprint", LibDo::NewFootprint(library.map(String::from))),
        ("Add Existing Library...", LibDo::Command("app.library.add_existing")),
    ] {
        if ui.button(label).clicked() {
            *todo = Some(what);
            ui.close();
        }
    }
}

impl Shell {
    /// The project's own library, then the ones added to it, made once per change.
    pub(super) fn pn_libs(&mut self) -> Rc<Vec<Lib>> {
        self.update_document_changes();
        let s = &self.session;
        let made = (s.document_change_revision(), s.project_generation(), [s.library.parts.len(), s.footprints.len(), s.editing.len(), s.project.libraries.len()], s.path.clone());
        if let Some((_, libs)) = self.pn.libs.made.as_ref().filter(|(m, _)| *m == made) {
            return libs.clone();
        }
        let libs = Rc::new(self.pn_list_libs());
        self.pn.libs.made = Some((made, libs.clone()));
        libs
    }

    fn pn_list_libs(&self) -> Vec<Lib> {
        let s = &self.session;
        let own = s.project_lib_path();
        let changed = |i: usize| self.document_changes.parts.get(i).copied().unwrap_or_default();
        let open: HashMap<&str, usize> = s.editing.iter().enumerate().map(|(i, p)| (p.id.as_str(), i)).collect();
        let row = |p: &Part, unsaved: bool| {
            let at = open.get(p.id.as_str());
            let p = at.map_or(p, |&i| &s.editing[i]);
            PartRow { id: p.id.clone(), footprint: p.footprint.name.clone(), dirty: unsaved || at.is_some_and(|&i| changed(i) != (false, false)), unsaved }
        };
        // By library name, "" for the project's own. The last part with an id is the one it means.
        let mine: HashSet<&str> = s.project_parts.iter().map(String::as_str).collect();
        let mut parts: HashMap<&str, BTreeMap<&str, PartRow>> = HashMap::new();
        for p in &s.library.parts[s.library.base.min(s.library.parts.len())..] {
            let library = if mine.contains(p.id.as_str()) { "" } else if let Some((l, _)) = s.pinned.get(&p.id) { l } else { continue };
            parts.entry(library).or_default().insert(&p.id, row(p, false));
        }
        // A library's record of a built-in part is not loaded a second time.
        for (id, (library, _)) in s.pinned.iter().filter(|(id, _)| !mine.contains(id.as_str())) {
            if let Some(p) = s.library.get(id) {
                parts.entry(library).or_default().entry(&p.id).or_insert_with(|| row(p, false));
            }
        }
        for p in s.editing.iter().filter(|p| !footprint::is_footprint(&p.id) && s.library.get(&p.id).is_none()) {
            parts.entry("").or_default().insert(&p.id, row(p, true));
        }
        let mut footprints: HashMap<&str, Vec<FpRow>> = HashMap::new();
        for e in footprint::listed(s, own.as_deref(), false, |_| true) {
            let rows = footprints.entry(if e.library == "Project" { "" } else { e.library }).or_default();
            let mut which = json!({"footprint": e.footprint.name, "library": e.library});
            // Two of one name in a library are told apart by a part.
            if let (Some(before), Some(part)) = (rows.last_mut().filter(|r| r.name.eq_ignore_ascii_case(&e.footprint.name)), e.parts.first()) {
                which["part"] = json!(part);
                if let Some(p) = before.parts.first() { before.which["part"] = json!(p) }
            }
            rows.push(FpRow { name: e.footprint.name.clone(), parts: e.parts.iter().map(|p| p.to_string()).collect(), dirty: false, unsaved: false, which, file: e.file.map(Into::into) });
        }
        for (i, p) in s.editing.iter().enumerate() {
            let file = part_fp::save_path(s, &p.id);
            let name = &p.footprint.name;
            let saved = footprints.values_mut().flatten().find(|r| r.file == file && r.name.eq_ignore_ascii_case(name));
            match (saved, footprint::is_footprint(&p.id)) {
                (Some(r), true) => r.dirty = changed(i).1,
                // An open part that was just linked to it counts before it is saved.
                (Some(r), false) => if !r.parts.contains(&p.id) { r.parts.push(p.id.clone()) },
                (None, true) => {
                    let library = s.pinned.values().find(|(_, f)| Some(f) == file.as_ref()).map_or("", |(l, _)| l);
                    let rows = footprints.entry(library).or_default();
                    let at = rows.partition_point(|r| r.name.to_lowercase() < name.to_lowercase());
                    rows.insert(at, FpRow { name: name.clone(), parts: vec![], dirty: true, unsaved: true, which: json!({"footprint": name}), file });
                }
                (None, false) => {}
            }
        }
        let mut lib = |key: &str, title: String, note: String, file: String, remove: Option<String>| Lib {
            title, note, file, remove,
            parts: parts.remove(key).unwrap_or_default().into_values().collect(),
            footprints: footprints.remove(key).unwrap_or_default(),
        };
        let stem = |p: &std::path::Path| p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut libs = vec![match &own {
            Some(f) => lib("", format!("{} library", stem(f)), "project".into(), f.display().to_string(), None),
            None => lib("", "Project library".into(), "not saved yet".into(), "It goes beside the project when that is saved".into(), None),
        }];
        let own_file = own.as_ref().and_then(|l| l.file_name().map(|n| n.to_string_lossy().to_string()));
        for l in s.project.libraries.iter().filter(|l| !(l.url.is_empty() && (l.name == "project" || Some(&l.path) == own_file.as_ref()))) {
            let (title, note, file) = if l.url.is_empty() { (stem(std::path::Path::new(&l.path)), String::new(), l.path.clone()) } else { (l.name.clone(), format!("git {}", &l.rev[..l.rev.len().min(8)]), format!("{} in {}", l.path, l.url)) };
            libs.push(lib(&l.name, title, note, file, Some(l.name.clone())));
        }
        libs
    }
}

/// Draws the rows of the section, with what they share.
pub(super) struct Section<'a> {
    pub tree: &'a mut Tree,
    /// The search text, in lower case.
    pub want: &'a str,
    /// The id of the part or footprint in the active tab.
    pub active: Option<&'a str>,
    pub todo: &'a mut Option<LibDo>,
}

impl Section<'_> {
    pub(super) fn show(&mut self, ui: &mut Ui, libs: &[Lib]) {
        self.tree.rows = [vec![], std::mem::take(&mut self.tree.rows[0])];
        let all = |l: &Lib| l.parts.iter().map(|p| &p.id).chain(l.footprints.iter().map(|f| &f.name)).any(|n| holds(n, self.want)) || l.parts.iter().any(|p| holds(&p.footprint, self.want));
        let libs: Vec<&Lib> = libs.iter().filter(|l| self.want.is_empty() || all(l)).collect();
        if libs.is_empty() {
            return;
        }
        let (_, add) = heading(ui, "Libraries", "Add a part, a footprint or a library");
        egui::Popup::menu(&add).show(|ui| library_menu(ui, None, self.todo));
        for lib in libs {
            let key = lib.key("", "");
            let open = self.open(&key, lib.remove.is_none());
            let r = Row { fold: Fold::of(open), note: &lib.note, ..Row::new(Glyph::Library, &lib.title) }.show(ui).on_hover_text(&lib.file);
            if r.clicked() {
                self.tree.folds.insert(key, !open);
            }
            r.context_menu(|ui| {
                library_menu(ui, lib.remove.as_deref(), self.todo);
                if let Some(name) = &lib.remove
                    && ui.button("Remove from Project").on_hover_text("The library file is left as it is").clicked()
                {
                    *self.todo = Some(LibDo::Remove(name.clone()));
                    ui.close();
                }
            });
            if open {
                self.group(ui, lib, "Parts", &lib.parts, |p, want| holds(&p.id, want) || holds(&p.footprint, want), Self::part);
                self.group(ui, lib, "Footprints", &lib.footprints, |f, want| holds(&f.name, want), Self::footprint);
            }
        }
    }

    /// Whether a row is unfolded: all are while searching.
    fn open(&self, key: &str, start: bool) -> bool {
        !self.want.is_empty() || self.tree.folds.get(key).copied().unwrap_or(start)
    }

    fn group<T>(&mut self, ui: &mut Ui, lib: &Lib, title: &str, rows: &[T], fits: impl Fn(&T, &str) -> bool, draw: impl Fn(&mut Self, &mut Ui, &Lib, &T)) {
        let rows: Vec<&T> = rows.iter().filter(|r| self.want.is_empty() || fits(r, self.want)).collect();
        if rows.is_empty() && !self.want.is_empty() {
            return;
        }
        let key = lib.key(title, "");
        let open = self.open(&key, true);
        let fold = if rows.is_empty() { Fold::Leaf } else { Fold::of(open) };
        if (Row { depth: 1, fold, note: &rows.len().to_string(), ..Row::new(None, title) }).show(ui).clicked() {
            self.tree.folds.insert(key, !open);
        }
        if !open {
            return;
        }
        for r in rows.iter().take(SHOWN) {
            draw(self, ui, lib, r);
        }
        if rows.len() > SHOWN {
            let text = format!("{} more: search for them above", rows.len() - SHOWN);
            egui::Frame::NONE.inner_margin(egui::Margin { left: 60, right: 10, top: 6, bottom: 6 }).show(ui, |ui| ui.label(RichText::new(text).size(NOTE).color(Tokens::get().form_dim)));
        }
    }

    /// A row that can be selected; a click selects it alone.
    fn pick(&mut self, ui: &mut Ui, key: &str, active: bool, mut row: Row) -> egui::Response {
        row.selected = active || self.tree.selected.iter().any(|k| k == key);
        let r = row.show(ui);
        if self.tree.reveal && self.tree.selected.first().is_some_and(|k| k == key) {
            r.scroll_to_me(Some(Align::Center));
            self.tree.reveal = false;
        }
        if r.clicked() || r.secondary_clicked() {
            self.tree.selected = vec![key.into()];
        }
        r
    }

    /// [`Self::pick`] for a part: Ctrl (Cmd on a Mac) adds it to the selection or takes it out,
    /// Shift takes the run from the last one, and a right-click on a selected one keeps them all.
    fn pick_part(&mut self, ui: &mut Ui, key: &str, active: bool, row: Row) -> egui::Response {
        self.tree.rows[0].push(key.into());
        let before = self.tree.selected.clone();
        let r = self.pick(ui, key, active, row);
        let (m, tree) = (ui.input(|i| i.modifiers), &mut *self.tree);
        if r.secondary_clicked() {
            if before.iter().any(|k| k == key) { tree.selected = before }
        } else if r.clicked() && m.command {
            tree.selected = before;
            match tree.selected.iter().position(|k| k == key) {
                Some(i) => drop(tree.selected.remove(i)),
                None => tree.selected.push(key.into()),
            }
            tree.anchor = key.into();
        } else if r.clicked() {
            let at = |k: &str| tree.rows[1].iter().position(|r| r == k);
            match (m.shift, at(&tree.anchor), at(key)) {
                (true, Some(a), Some(b)) => tree.selected = tree.rows[1][a.min(b)..=a.max(b)].to_vec(),
                _ => tree.anchor = key.into(),
            }
        }
        r
    }

    /// The parts selected, `id` among them.
    fn picked_parts(&self, id: &str) -> Vec<String> {
        let mut ids: Vec<String> = self.tree.selected.iter().filter_map(|k| k.split_once("|Parts|").map(|(_, id)| id.to_string())).filter(|id| !id.is_empty()).collect();
        if !ids.iter().any(|i| i == id) { ids = vec![id.into()] }
        ids.sort();
        ids.dedup();
        ids
    }

    fn part(&mut self, ui: &mut Ui, lib: &Lib, part: &PartRow) {
        let key = lib.key("Parts", &part.id);
        // A search lists parts folded: their footprint is on the row.
        let open = self.tree.folds.get(&key).copied().unwrap_or(false);
        let label = starred(&part.id, part.dirty);
        let linked = if part.footprint.is_empty() { "no footprint" } else { &part.footprint };
        let row = Row { depth: 2, fold: Fold::of(open), note: if open { "" } else { linked }, ..Row::new(Glyph::Part, &label) };
        let r = self.pick_part(ui, &key, self.active == Some(&part.id), row);
        if r.double_clicked() {
            *self.todo = Some(LibDo::Open(part.id.clone(), DocKind::Schematic));
        } else if r.clicked() && Row::on_fold(&r, 2) {
            self.tree.folds.insert(key, !open);
        }
        r.context_menu(|ui| part_menu(ui, part, self.picked_parts(&part.id), self.todo));
        r.on_hover_text(format!("{}: {linked}{}\nDouble-click to open its symbol", part.id, if part.dirty { " (not saved)" } else { "" }));
        if !open {
            return;
        }
        let footprint = if part.footprint.is_empty() { ("no footprint", "", "Double-click to draw one") } else { (linked, "link", "Double-click to open the footprint it links to") };
        for (glyph, (name, note, tip), kind) in [(Glyph::Symbol, ("Symbol", "", "Double-click to open it"), DocKind::Schematic), (Glyph::Footprint, footprint, DocKind::Pcb)] {
            if (Row { depth: 3, fold: Fold::Leaf, note, ..Row::new(glyph, name) }).show(ui).on_hover_text(tip).double_clicked() {
                *self.todo = Some(LibDo::Open(part.id.clone(), kind));
            }
        }
    }

    fn footprint(&mut self, ui: &mut Ui, lib: &Lib, f: &FpRow) {
        let label = starred(&f.name, f.dirty);
        let used = match f.parts.len() {
            0 => String::new(),
            1 => "1 part".into(),
            n => format!("{n} parts"),
        };
        let active = self.active.is_some_and(|a| a.eq_ignore_ascii_case(&footprint::id_of(&f.name)));
        let r = self.pick(ui, &lib.key("Footprints", &f.name), active, Row { depth: 2, fold: Fold::Leaf, note: &used, ..Row::new(Glyph::Footprint, &label) });
        if r.clicked() {
            r.request_focus();
        }
        if r.double_clicked() {
            *self.todo = Some(LibDo::OpenFootprint(f.which.clone()));
        }
        let ask = |what| Some(LibDo::Ask(Ask::new(what, &f.name, f.which.clone(), f.unsaved, &lib.title, &f.parts)));
        if r.has_focus() {
            // F2 and Delete work on the row clicked last, while the pointer stays in the panel.
            let key = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
            if key(Key::F2) {
                *self.todo = ask(What::Rename);
            } else if key(Key::Delete) || key(Key::Backspace) {
                *self.todo = ask(if f.parts.is_empty() { What::Delete } else { What::InUse });
            } else if !ui.rect_contains_pointer(ui.clip_rect()) {
                r.surrender_focus();
            }
        }
        r.context_menu(|ui| {
            let mut entry = |ui: &mut Ui, on: bool, label: &str, hint: &str, off: &str, what: &dyn Fn() -> Option<LibDo>| {
                if ui.add_enabled(on, egui::Button::new(label).shortcut_text(hint)).on_disabled_hover_text(off).clicked() {
                    *self.todo = what();
                    ui.close();
                }
            };
            ui.set_min_width(230.0);
            entry(ui, true, "Open", "Double-click", "", &|| Some(LibDo::OpenFootprint(f.which.clone())));
            entry(ui, true, "Rename...", "F2", "", &|| ask(What::Rename));
            entry(ui, !f.unsaved, "Make a Copy...", "", "Save it first", &|| ask(What::Copy));
            ui.separator();
            entry(ui, !f.parts.is_empty(), "Show Parts That Use It", &f.parts.len().to_string(), "No part links to it", &|| Some(LibDo::ShowParts(lib.title.clone(), f.parts.clone())));
            entry(ui, !f.unsaved, "Find on the Board", "", "Save it first", &|| Some(LibDo::FindOnBoard(f.name.clone())));
            ui.separator();
            let by = if used.is_empty() { String::new() } else { format!("used by {used}") };
            entry(ui, f.parts.is_empty(), "Delete", &by, &format!("{} to it: choose another footprint there first", parts_text(&f.parts, "links", "link")), &|| ask(What::Delete));
        });
        r.on_hover_text(if f.parts.is_empty() { format!("{}: no part links to it", f.name) } else { format!("{} to {}", parts_text(&f.parts, "links", "link"), f.name) });
    }
}

/// A star marks what is not saved, as on its tab.
fn starred(name: &str, dirty: bool) -> String {
    format!("{name}{}", if dirty { " *" } else { "" })
}

/// A part's right-click menu.
fn part_menu(ui: &mut Ui, part: &PartRow, picked: Vec<String>, todo: &mut Option<LibDo>) {
    for (label, kind) in [("Edit Symbol", DocKind::Schematic), ("Edit Footprint", DocKind::Pcb)] {
        if ui.button(label).clicked() {
            *todo = Some(LibDo::Open(part.id.clone(), kind));
            ui.close();
        }
    }
    if ui.button("Choose Footprint...").clicked() {
        *todo = Some(LibDo::ChooseFootprint(part.id.clone()));
        ui.close();
    }
    if ui.add_enabled(!part.unsaved, egui::Button::new("Place")).on_disabled_hover_text("Save the part first").clicked() {
        *todo = Some(LibDo::Place(part.id.clone()));
        ui.close();
    }
    ui.separator();
    let label = if picked.len() > 1 { format!("Contribute {} Parts...", picked.len()) } else { "Contribute Part...".into() };
    if ui.button(label).on_hover_text("Send to a shared library, with nothing of this project in it. Ctrl or Shift selects more parts.").clicked() {
        *todo = Some(LibDo::Contribute(picked));
        ui.close();
    }
}

impl Shell {
    pub(super) fn pn_lib_do(&mut self, what: LibDo) {
        match what {
            LibDo::Open(id, DocKind::Pcb) => self.lib_edit_footprint(&id),
            LibDo::Open(id, kind) => self.lib_open_part(&id, kind),
            LibDo::Place(id) => self.pn_place(id),
            LibDo::ChooseFootprint(id) => self.choose_footprint(Target::Part(id)),
            LibDo::Contribute(parts) => self.contribute_open(parts),
            LibDo::Remove(name) => {
                self.engine("library.remove", json!({"name": name}));
            }
            LibDo::Command(id) => self.dispatch(id),
            LibDo::NewFootprint(library) => self.fp_new(library.as_deref()),
            LibDo::OpenFootprint(which) => self.fp_open(which, None),
            LibDo::Ask(ask) => self.pn.fp_ask = Some(ask),
            LibDo::ShowParts(library, parts) => self.pn_show_parts(&library, &parts),
            LibDo::FindOnBoard(name) => self.fp_find_on_board(&name),
        }
    }

    /// Select `parts` in the library titled `library`, unfolded and scrolled to.
    pub(in crate::shell) fn pn_show_parts(&mut self, library: &str, parts: &[String]) {
        self.show_panel("view.panel.projects");
        let libs = self.pn_libs();
        let Some(lib) = libs.iter().find(|l| l.title == library) else { return };
        let tree = &mut self.pn.libs;
        tree.folds.extend([(lib.key("", ""), true), (lib.key("Parts", ""), true)]);
        tree.selected = lib.parts.iter().filter(|p| parts.contains(&p.id)).map(|p| lib.key("Parts", &p.id)).collect();
        tree.reveal = true;
        self.pn.find.clear();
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
        let lib = libs.iter().find(|l| l.title == "std-copy").expect("the library is in the tree");
        assert_eq!(lib.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["RES-0603"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_library_lists_parts_and_footprints_apart_with_who_links_to_what() {
        let dir = std::env::temp_dir().join(format!("coppercraft-pnlibs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Shell::new(&egui::Context::default(), None);
        let mut run = |id: &str, v: Value| s.session.run(id, v).unwrap();
        run("project.save", json!({"path": dir.join("Sensor.ccprj")}));
        for (id, footprint) in [("A", "R_0603_1608Metric"), ("B", "R_0603_1608Metric"), ("C", "")] {
            run("part.new", json!({"id": id}));
            run("part.pin.add", json!({"part": id, "at": [0, 0], "side": "left", "number": "1"}));
            if !footprint.is_empty() {
                run("part.footprint.use", json!({"part": id, "from": "RES-0603"}));
            }
            run("part.save", json!({"part": id}));
            run("part.close", json!({"part": id}));
        }
        run("footprint.new", json!({"name": "TP-1MM"}));
        let libs = s.pn_libs();
        assert_eq!((libs.len(), libs[0].title.as_str()), (1, "Sensor library"));
        let linked = s.session.library.get("A").unwrap().footprint.name.clone();
        assert_eq!(libs[0].parts.iter().map(|p| (p.id.as_str(), p.footprint.as_str(), p.dirty)).collect::<Vec<_>>(), [("A", linked.as_str(), false), ("B", &linked, false), ("C", "", false)]);
        let rows = |l: &Lib| l.footprints.iter().map(|f| (f.name.clone(), f.parts.len(), f.dirty)).collect::<Vec<_>>();
        assert_eq!(rows(&libs[0]), [(linked.clone(), 2, false), ("TP-1MM".into(), 0, true)]);
        assert!(Rc::ptr_eq(&libs, &s.pn_libs()), "made once until something changes");
        // Saved, the star goes; edited, the shared one gets it and its parts do not.
        s.session.run("part.pad.add", json!({"part": "footprint:TP-1MM", "at": [0, 0], "size": ["1mm", "1mm"]})).unwrap();
        s.session.run("footprint.save", json!({"footprint": "TP-1MM"})).unwrap();
        let which = s.pn_libs()[0].footprints[0].which.clone();
        s.session.run("footprint.open", which).unwrap();
        s.session.run("part.pad.add", json!({"part": format!("footprint:{linked}"), "at": ["5mm", 0], "size": ["1mm", "1mm"]})).unwrap();
        let libs = s.pn_libs();
        assert_eq!(rows(&libs[0]), [(linked, 2, true), ("TP-1MM".into(), 0, false)]);
        assert!(libs[0].parts.iter().all(|p| !p.dirty));
        // Show Parts That Use It selects them.
        s.pn_show_parts("Sensor library", &["A".into(), "B".into()]);
        assert_eq!(s.pn.libs.selected, [libs[0].key("Parts", "A"), libs[0].key("Parts", "B")]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Clicks on the rows of the Projects panel, with the keys held.
    #[test]
    fn ctrl_and_shift_select_several_parts_and_a_right_click_keeps_them() {
        use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Shape};
        let dir = std::env::temp_dir().join(format!("coppercraft-pnpick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        let part = s.session.library.get("RES-0603").unwrap().clone();
        coppercraft_parts::cclib::merge_into(&dir.join("t.cclib"), ["AAA", "BBB", "CCC", "DDD"].map(|id| coppercraft_parts::Part { id: id.into(), ..part.clone() })).unwrap();
        s.session.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        // Adding a library reads them all again.
        coppercraft_parts::cclib::merge_into(&dir.join("other.cclib"), [part]).unwrap();
        s.session.run("library.add", json!({"path": dir.join("other.cclib")})).unwrap();
        let mut frame = |s: &mut Shell, modifiers, mut events: Vec<Event>| {
            events.insert(0, Event::ModifiersChanged(modifiers));
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 900.0))), events, focused: true, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| s.pn_projects(ui));
            out.textures_delta.clear();
            out.shapes.iter().filter_map(|x| if let Shape::Text(t) = &x.shape { Some((t.galley.job.text.clone(), t.pos)) } else { None }).collect::<Vec<_>>()
        };
        let mut click = |s: &mut Shell, id: &str, button, modifiers| {
            for _ in 0..2 { frame(s, modifiers, vec![]); }
            let shown = frame(s, modifiers, vec![]);
            let at = shown.iter().find(|(t, _)| t == id).unwrap_or_else(|| panic!("no {id} in {shown:?}")).1 + egui::vec2(4.0, 4.0);
            frame(s, modifiers, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] { frame(s, modifiers, vec![Event::PointerButton { pos: at, button, pressed, modifiers }]); }
            let texts: Vec<String> = frame(s, modifiers, vec![]).into_iter().map(|t| t.0).collect();
            let picked: Vec<String> = s.pn.libs.selected.iter().map(|k| k.rsplit('|').next().unwrap().to_string()).collect();
            (picked.join(" "), texts)
        };
        let (left, right, none) = (PointerButton::Primary, PointerButton::Secondary, Modifiers::NONE);
        assert_eq!(click(&mut s, "AAA", left, none).0, "AAA");
        assert_eq!(click(&mut s, "CCC", left, Modifiers::COMMAND).0, "AAA CCC");
        assert_eq!(click(&mut s, "AAA", left, Modifiers::COMMAND).0, "CCC");
        click(&mut s, "BBB", left, none);
        assert_eq!(click(&mut s, "DDD", left, Modifiers::SHIFT).0, "BBB CCC DDD");
        let (picked, texts) = click(&mut s, "CCC", right, none);
        assert_eq!(picked, "BBB CCC DDD");
        assert!(texts.iter().any(|t| t == "Contribute 3 Parts..."), "{texts:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
