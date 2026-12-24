//! Compare mode (Project > Show Differences): the design as it is now against a saved revision.
//! The canvas tints what changed, added green, changed amber (with a dashed outline where it
//! was), removed red as a ghost drawn from the old revision. The Differences panel lists the
//! changes; clicking one zooms to it. Read only: nothing here edits the design.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::{DocKind, Shell};
use crate::view;
use coppercraft_model::Project;
use coppercraft_model::geom::Rect as GRect;
use coppercraft_model::{pcb, sch};
use coppercraft_vcs::{Change, ChangeKind};
use egui::{Color32, Painter, Shape, Stroke, Ui, pos2};
use std::path::PathBuf;

const ADDED: Color32 = Color32::from_rgb(0x3C, 0xC8, 0x5A);
const REMOVED: Color32 = Color32::from_rgb(0xE6, 0x4B, 0x4B);
const CHANGED: Color32 = Color32::from_rgb(0xF0, 0xA8, 0x30);

#[derive(Default)]
pub struct State {
    on: Option<Compare>,
    /// Revisions to pick from in the panel: id and one-line label.
    revisions: Option<Result<Vec<(String, String)>, String>>,
    /// The Show Differences chooser, while it is open.
    chooser: Option<Chooser>,
}

/// What the chooser has picked: a revision (index into the list) or another document.
struct Chooser {
    revisions: Result<Vec<(String, String)>, String>,
    /// 0: the current document against a revision, 1: against another document.
    mode: usize,
    rev: usize,
    /// Index of the other document (a sheet or board of the same kind).
    other: usize,
}

struct Compare {
    label: String,
    path: Option<PathBuf>,
    from: Project,
    changes: Vec<Change>,
    /// `Session::edits` when `changes` was worked out; edits since then redo the diff.
    edits: u64,
}

fn color(k: ChangeKind) -> Color32 {
    match k {
        ChangeKind::Added => ADDED,
        ChangeKind::Removed => REMOVED,
        ChangeKind::Changed => CHANGED,
    }
}

fn word(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Added => "Added",
        ChangeKind::Removed => "Removed",
        ChangeKind::Changed => "Changed",
    }
}

/// The box of object `id` on the sheet or board with id `doc`.
fn object_box(p: &Project, on: &str, doc: u64, id: u64) -> Option<GRect> {
    match on {
        "sheet" => p.sheets.iter().find(|s| s.id.0 == doc)?.items.iter().find(|i| i.id.0 == id).map(|i| view::sheet_item_box(i)),
        "board" => view::board_item_box(p.boards.iter().find(|b| b.id.0 == doc)?, id),
        _ => None,
    }
    .filter(|r| !r.is_empty())
}

fn dashed_box(p: &Painter, xf: &view::Xf, r: GRect, c: Color32) {
    let (a, b) = (xf.p(r.min), xf.p(r.max));
    let r = egui::Rect::from_two_pos(a, b).expand(3.0);
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(Shape::dashed_line(&pts, Stroke::new(1.5, c), 6.0, 4.0));
}

fn tint_box(p: &Painter, xf: &view::Xf, r: GRect, c: Color32) {
    let r = egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)).expand(3.0);
    p.rect_filled(r, 2.0, c.gamma_multiply(0.18));
    p.rect_stroke(r, 2.0, Stroke::new(1.8, c), egui::StrokeKind::Outside);
}

impl Shell {
    /// Start comparing the design with revision `rev` (an id, a tag or HEAD).
    pub(super) fn compare_start(&mut self, rev: &str) {
        match self.compare_load(rev) {
            Ok(c) => {
                self.messages.push(format!("Comparing with {}: {} changes", c.label, c.changes.len()));
                self.cmp.on = Some(c);
                self.show_panel("view.panel.differences");
            }
            Err(e) => {
                self.messages.push(format!("Show Differences: {e}"));
                self.show_panel("view.panel.differences");
            }
        }
    }

    /// Project > Show Differences: open the chooser for what to compare the active document with.
    pub(super) fn compare_choose(&mut self) {
        let kind = self.kind();
        let count = if kind == DocKind::Pcb { self.session.project.boards.len() } else { self.session.project.sheets.len() };
        let current = self.docs.get(self.active).map_or(0, |d| d.index);
        let revisions = self.compare_revisions();
        let mode = usize::from(revisions.as_ref().map_or(true, Vec::is_empty) && count > 1);
        let other = (0..count).find(|i| *i != current).unwrap_or(0);
        self.cmp.chooser = Some(Chooser { revisions, mode, rev: 0, other });
    }

    /// Compare the active document with another of the same kind: its objects are matched by id,
    /// so a document that is a copy of the other compares cleanly.
    fn compare_documents(&mut self, other: usize) {
        let kind = self.kind();
        let Some(current) = self.docs.get(self.active).map(|d| d.index) else { return };
        let mut from = self.session.project.clone();
        let label = match kind {
            DocKind::Pcb => {
                let (Some(a), Some(b)) = (self.session.project.boards.get(other), from.boards.get_mut(current)) else { return };
                let (id, name) = (b.id, a.name.clone());
                *b = a.clone();
                b.id = id;
                format!("the board {name}")
            }
            DocKind::Schematic => {
                let (Some(a), Some(b)) = (self.session.project.sheets.get(other), from.sheets.get_mut(current)) else { return };
                let (id, name) = (b.id, a.name.clone());
                *b = a.clone();
                b.id = id;
                format!("the sheet {name}")
            }
        };
        let changes = coppercraft_vcs::diff(&from, &self.session.project);
        self.messages.push(format!("Comparing with {label}: {} changes", changes.len()));
        self.cmp.on = Some(Compare { label, path: self.session.path.clone(), from, changes, edits: self.session.edits });
        self.show_panel("view.panel.differences");
    }

    /// The chooser window, while it is open.
    pub(super) fn compare_chooser(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.cmp.chooser.take() else { return };
        let kind = self.kind();
        let current = self.docs.get(self.active).map_or(0, |d| d.index);
        let names: Vec<(usize, String)> = if kind == DocKind::Pcb {
            self.session.project.boards.iter().enumerate().map(|(i, b)| (i, b.name.clone())).collect()
        } else {
            self.session.project.sheets.iter().enumerate().map(|(i, s)| (i, s.name.clone())).collect()
        };
        let others: Vec<&(usize, String)> = names.iter().filter(|(i, _)| *i != current).collect();
        let this = names.iter().find(|(i, _)| *i == current).map_or("", |(_, n)| n.as_str());
        let (mut go, mut can, mut cancel) = (false, false, false);
        let shown = Popup { id: "show_differences", title: "Show Differences", subtitle: "", size: Size::Small }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.label(format!("Compare {this} with:"));
                let revs = c.revisions.as_ref().ok().filter(|r| !r.is_empty());
                ui.add_enabled_ui(revs.is_some(), |ui| {
                    ui.radio_value(&mut c.mode, 0, "A saved revision");
                    if let Some(revs) = revs {
                        c.rev = c.rev.min(revs.len() - 1);
                        egui::ComboBox::from_id_salt("diff_rev").width(ui.available_width() - 8.0).selected_text(&revs[c.rev].1).show_ui(ui, |ui| {
                            for (i, (_, label)) in revs.iter().enumerate() {
                                ui.selectable_value(&mut c.rev, i, label);
                            }
                        });
                    }
                });
                if revs.is_none() {
                    ui.weak(c.revisions.as_ref().err().map_or("There are no revisions yet: commit one in Storage Manager", String::as_str));
                }
                ui.add_enabled_ui(!others.is_empty(), |ui| {
                    ui.radio_value(&mut c.mode, 1, "Another document");
                    if let Some((_, n)) = others.iter().find(|(i, _)| *i == c.other).or(others.first()) {
                        egui::ComboBox::from_id_salt("diff_doc").width(ui.available_width() - 8.0).selected_text(n).show_ui(ui, |ui| {
                            for (i, n) in &others {
                                ui.selectable_value(&mut c.other, *i, n);
                            }
                        });
                    }
                });
                can = if c.mode == 0 { revs.is_some() } else { !others.is_empty() };
            }
            Part::Buttons => {
                go |= main_button(ui, "Compare", can).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {}
        });
        if go || shown.enter && can {
            if c.mode == 0 {
                let id = c.revisions.as_ref().ok().and_then(|r| r.get(c.rev)).map(|r| r.0.clone());
                if let Some(id) = id {
                    self.compare_start(&id);
                }
            } else if others.iter().any(|(i, _)| *i == c.other) {
                self.compare_documents(c.other);
            }
        } else if !shown.close && !cancel {
            self.cmp.chooser = Some(c);
        }
    }

    fn compare_load(&self, rev: &str) -> Result<Compare, String> {
        let path = self.session.path.clone().ok_or("the project has not been saved yet; save it and commit a revision in Storage Manager first")?;
        let file = coppercraft_model::file::locate(&path).map_err(|e| e.to_string())?;
        let repo = coppercraft_vcs::open(&file).map_err(|e| e.to_string())?;
        let log = repo.log(200).map_err(|e| e.to_string())?;
        if log.is_empty() {
            return Err("there are no revisions yet; commit one in Storage Manager first".into());
        }
        let from = repo.project_at(rev, &file).map_err(|e| e.to_string())?;
        let label = match rev {
            "HEAD" => format!("the last revision ({} {})", log[0].short, log[0].message),
            _ => log.iter().find(|c| c.id.starts_with(rev)).map(|c| format!("{} {}", c.short, c.message)).unwrap_or_else(|| rev.to_string()),
        };
        let changes = coppercraft_vcs::diff(&from, &self.session.project);
        Ok(Compare { label, path: Some(path), from, changes, edits: self.session.edits })
    }

    /// Keep the change list in step with edits made while comparing; leave Compare when another project is opened.
    fn compare_refresh(&mut self) {
        let Some(c) = &mut self.cmp.on else { return };
        if self.session.path != c.path {
            self.cmp.on = None;
        } else if c.edits != self.session.edits {
            c.changes = coppercraft_vcs::diff(&c.from, &self.session.project);
            c.edits = self.session.edits;
        }
    }

    /// Paint the differences over the active sheet or board. Called by the canvas after the document is drawn.
    pub(super) fn compare_draw(&self, p: &Painter, xf: view::Xf) {
        let Some(c) = &self.cmp.on else { return };
        let Some(doc) = self.docs.get(self.active) else { return };
        let (on, now) = (if doc.kind == DocKind::Schematic { "sheet" } else { "board" }, &self.session.project);
        let doc_id = match doc.kind {
            DocKind::Schematic => now.sheets.get(doc.index).map(|s| s.id.0),
            DocKind::Pcb => now.boards.get(doc.index).map(|b| b.id.0),
        };
        let Some(doc_id) = doc_id else { return };
        let here = || c.changes.iter().filter(|x| x.on == on && x.doc.is_some_and(|d| d.0 == doc_id));
        // Removed objects: ghosts from the old revision.
        let gone: Vec<u64> = here().filter(|x| x.change == ChangeKind::Removed).filter_map(|x| x.id.map(|i| i.0)).collect();
        if !gone.is_empty() {
            self.compare_ghosts(p, &xf, on, doc_id, &gone);
        }
        for x in here() {
            let Some(id) = x.id.map(|i| i.0) else { continue };
            match x.change {
                ChangeKind::Removed => {
                    if let Some(r) = object_box(&c.from, on, doc_id, id) {
                        dashed_box(p, &xf, r, REMOVED);
                    }
                }
                k => {
                    let new = object_box(now, on, doc_id, id);
                    if let Some(r) = new {
                        tint_box(p, &xf, r, color(k));
                    }
                    if k == ChangeKind::Changed && let Some(old) = object_box(&c.from, on, doc_id, id).filter(|o| Some(*o) != new) {
                        dashed_box(p, &xf, old, CHANGED);
                    }
                }
            }
        }
    }

    /// Removed objects drawn from the old revision in red.
    fn compare_ghosts(&self, p: &Painter, xf: &view::Xf, on: &str, doc: u64, ids: &[u64]) {
        let Some(c) = &self.cmp.on else { return };
        let ghost = REMOVED.gamma_multiply(0.55);
        if on == "board" {
            let Some(old) = c.from.boards.iter().find(|b| b.id.0 == doc) else { return };
            let b = pcb::Board {
                nets: old.nets.clone(),
                items: old.items.iter().filter(|i| ids.contains(&i.id.0)).cloned().collect(),
                components: old.components.iter().filter(|i| ids.contains(&i.id.0)).cloned().collect(),
                ..Default::default()
            };
            let looks: Vec<view::LayerLook> = self.layers.iter().map(|l| view::LayerLook { layer: l.id, color: ghost, visible: l.visible }).collect();
            view::board(p, xf, &b, &looks, self.layers[self.active_layer].id, None);
        } else if let Some(old) = c.from.sheets.iter().find(|s| s.id.0 == doc) {
            for i in old.items.iter().filter(|i| ids.contains(&i.id.0)) {
                match &i.kind {
                    sch::Kind::Wire { points, .. } | sch::Kind::Bus { points, .. } => {
                        let pts: Vec<_> = points.iter().map(|q| xf.p(*q)).collect();
                        p.add(Shape::line(pts, Stroke::new(2.0, ghost)));
                    }
                    sch::Kind::Component(comp) => view::symbol_ghost(p, xf, &comp.symbol, &comp.placement, false),
                    _ => {}
                }
            }
        }
    }

    /// The Differences panel: pick a revision, then the list of changes.
    pub(super) fn compare_panel(&mut self, ui: &mut Ui) {
        self.compare_refresh();
        let (mut start, mut exit, mut go) = (None, false, None);
        if let Some(c) = &self.cmp.on {
            ui.horizontal(|ui| {
                ui.strong("Comparing with");
                if ui.button("Exit Compare").on_hover_text("Stop tinting the changes").clicked() {
                    exit = true;
                }
            });
            ui.weak(&c.label);
            let n = |k| c.changes.iter().filter(|x| x.change == k).count();
            ui.horizontal(|ui| {
                for (k, what) in [(ChangeKind::Added, "added"), (ChangeKind::Changed, "changed"), (ChangeKind::Removed, "removed")] {
                    ui.colored_label(color(k), format!("{} {what}", n(k)));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if c.changes.is_empty() {
                    ui.weak("No differences: the design matches this revision");
                }
                for (i, x) in c.changes.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.colored_label(color(x.change), word(x.change));
                        let r = ui.selectable_label(false, &x.summary);
                        if x.id.is_some() && r.on_hover_text("Zoom to it").clicked() {
                            go = Some(i);
                        }
                    });
                }
            });
        } else {
            ui.weak("Compare the design with a saved revision: what was added shows green, changed amber, removed red.");
            if ui.button("Compare with Last Revision").clicked() {
                start = Some("HEAD".to_string());
            }
            if self.cmp.revisions.is_none() {
                self.cmp.revisions = Some(self.compare_revisions());
            }
            match self.cmp.revisions.as_ref() {
                Some(Err(e)) => {
                    ui.weak(e);
                }
                Some(Ok(list)) => {
                    ui.add_space(4.0);
                    ui.strong("Or pick a revision");
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for (id, label) in list {
                            if ui.selectable_label(false, label).on_hover_text("Compare the design with this revision").clicked() {
                                start = Some(id.clone());
                            }
                        }
                    });
                }
                None => {}
            }
        }
        if exit {
            self.cmp.on = None;
            self.cmp.revisions = None;
        }
        if let Some(rev) = start {
            self.compare_start(&rev);
        }
        if let Some(i) = go {
            self.compare_zoom(i);
        }
    }

    fn compare_revisions(&self) -> Result<Vec<(String, String)>, String> {
        let path = self.session.path.as_ref().ok_or("Save the project to keep revisions to compare with")?;
        let repo = coppercraft_vcs::open(path).map_err(|e| e.to_string())?;
        Ok(repo.log(50).map_err(|e| e.to_string())?.into_iter().map(|c| (c.id, format!("{}  {}  {}", c.short, c.date.chars().take(10).collect::<String>(), c.message))).collect())
    }

    /// Show change `i`: switch to its sheet or board and zoom to it.
    fn compare_zoom(&mut self, i: usize) {
        let Some(c) = &self.cmp.on else { return };
        let Some(x) = c.changes.get(i) else { return };
        let (Some(doc), Some(id)) = (x.doc.map(|d| d.0), x.id.map(|d| d.0)) else { return };
        let project = if x.change == ChangeKind::Removed { &c.from } else { &self.session.project };
        let Some(r) = object_box(project, x.on, doc, id) else { return };
        let now = &self.session.project;
        let target = match x.on {
            "sheet" => now.sheets.iter().position(|s| s.id.0 == doc).map(|i| (DocKind::Schematic, i)),
            "board" => now.boards.iter().position(|b| b.id.0 == doc).map(|i| (DocKind::Pcb, i)),
            _ => None,
        };
        let Some((kind, index)) = target else { return };
        let Some(d) = self.docs.iter().position(|d| d.kind == kind && d.index == index) else { return };
        self.active = d;
        let doc = &mut self.docs[d];
        let mil = |v: i64| v as f32 / view::NM_PER_MIL;
        let centre = r.centre();
        doc.centre = pos2(mil(centre.x), mil(centre.y));
        doc.zoom = (500.0 / mil(r.width().max(r.height())).max(100.0)).clamp(0.005, 50.0);
        doc.fit = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn show_differences_opens_a_chooser_and_compares_two_sheets() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("sch.sheet.add", json!({"name": "Second"})).unwrap();
        s.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        s.rebuild_docs();
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Schematic && d.index == 1).expect("the second sheet is open");
        s.dispatch("project.show_differences");
        let c = s.cmp.chooser.as_ref().expect("Show Differences asks what to compare");
        assert_eq!(c.mode, 1, "an unsaved project has no revisions, so the other-document choice is on");
        let before = s.session.project.clone();
        s.compare_documents(0);
        let on = s.cmp.on.as_ref().expect("comparing");
        assert!(on.changes.iter().any(|c| c.change == ChangeKind::Removed), "the first sheet's part is missing from this one: {:?}", on.changes.len());
        assert_eq!(s.session.project, before, "comparing changes nothing");
    }

    #[test]
    fn another_unsaved_project_ends_compare() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("sch.sheet.add", json!({"name": "Second"})).unwrap();
        s.rebuild_docs();
        s.compare_documents(1);
        s.compare_choose();
        assert!(s.cmp.on.is_some() && s.cmp.chooser.is_some());
        s.engine("project.new", json!({"name": "Other"})).expect("a new project");
        assert!(s.cmp.on.is_none(), "still comparing the old project's documents");
        assert!(s.cmp.chooser.is_none(), "the chooser lists the old project's documents");
    }

    #[test]
    fn undo_and_redo_keep_compare_on() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.engine("sch.sheet.add", json!({"name": "Second"})).expect("a sheet");
        s.rebuild_docs();
        s.compare_documents(1);
        s.compare_choose();
        s.engine("edit.undo", json!({})).expect("undo");
        assert!(s.cmp.on.is_some() && s.cmp.chooser.is_some(), "undo closed Compare");
        s.engine("edit.redo", json!({})).expect("redo");
        assert!(s.cmp.on.is_some() && s.cmp.chooser.is_some(), "redo closed Compare");
    }
}
