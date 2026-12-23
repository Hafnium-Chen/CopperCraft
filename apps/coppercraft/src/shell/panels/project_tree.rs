//! The Projects panel: the project's name with Save all, a search field, then Schematics (nested as
//! the sheet symbols nest them), Boards and the project's own parts. Variants, Other libraries and
//! Output files stay at the bottom, folded until clicked. Altium's right-click menus are on the
//! project name and on each row.

use super::project_find::{Hit, holds};
use super::project_libs::{self, Lib, LibDo, PartRow};
use super::PART_DOC;
use crate::shell::{DocKind, Shell, outjob_doc, panel_fields, soon};
use egui::{Align, Align2, Color32, FontId, Id, Layout, Rect, Response, RichText, Role, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::type_face;
use std::path::PathBuf;

const ROW: f32 = 34.0;
const HEADING: f32 = 32.0;
const FOOT_ROW: f32 = 44.0;
const TEXT: f32 = 14.0;
const NOTE: f32 = 13.0;
/// The space left and right of the rows.
const SIDE: i8 = 8;
/// A card shorter than this scrolls the bottom rows with the list instead of keeping them in place.
const SHORT: f32 = 360.0;

/// What a click asked for, run after the panel is drawn.
enum Do {
    Open(DocKind, usize),
    Rename(DocKind, usize, String),
    Close(DocKind, usize),
    Remove(DocKind, usize),
    SaveAll,
    OutJob(PathBuf),
    Command(&'static str),
    /// Make a variant active (None: the base design, every part fitted).
    Variant(Option<String>),
    Lib(LibDo),
    /// Go to what the search found, by its place in the list.
    Found(usize),
}

struct Doc {
    kind: DocKind,
    index: usize,
    name: String,
    file: String,
    depth: usize,
    /// Its tab is open.
    open: bool,
    active: bool,
    dirty: bool,
    /// A board that holds other boards.
    panel: bool,
}

/// What the panel shows, taken from the project before anything is drawn.
struct Shown {
    name: String,
    status: String,
    can_save: bool,
    docs: Vec<Doc>,
    /// The project's own library, then the libraries added to it.
    libs: Vec<Lib>,
    active_part: Option<String>,
    /// Name, active, and how many parts it leaves off.
    variants: Vec<(String, bool, usize)>,
    jobs: Vec<PathBuf>,
}

/// The small drawings in front of the rows, on a 16 x 16 grid.
#[derive(Clone, Copy)]
enum Glyph {
    Sheet,
    Board,
    Part,
    Net,
    Job,
}

fn glyph(ui: &Ui, r: Rect, what: Glyph) {
    let t = Tokens::get();
    let ink = match what {
        Glyph::Sheet => t.accent,
        Glyph::Board => t.sketch_ink,
        Glyph::Part => t.form_tab_ink,
        Glyph::Net | Glyph::Job => t.form_dim,
    };
    let s = r.width() / 16.0;
    let stroke = Stroke::new(1.3 * s, ink);
    let at = |&(x, y): &(f32, f32)| r.min + vec2(x * s, y * s);
    let line = |pts: &[(f32, f32)]| {
        ui.painter().add(Shape::line(pts.iter().map(at).collect(), stroke));
    };
    let frame = |a: (f32, f32), b: (f32, f32), round: f32| {
        ui.painter().rect_stroke(Rect::from_min_max(at(&a), at(&b)), round * s, stroke, egui::StrokeKind::Middle);
    };
    match what {
        Glyph::Sheet => line(&[(2., 8.), (5., 8.), (6.5, 5.), (9.5, 11.), (11., 8.), (14., 8.)]),
        Glyph::Board => {
            frame((2., 3.), (14., 13.), 1.5);
            line(&[(5., 10.), (5., 8.), (7., 6.), (11., 6.)]);
        }
        Glyph::Part => {
            frame((4.5, 3.), (11.5, 13.), 0.0);
            for y in [5.5, 10.5] {
                line(&[(2., y), (4.5, y)]);
                line(&[(11.5, y), (14., y)]);
            }
        }
        Glyph::Net => {
            line(&[(2., 12.), (8., 12.), (8., 4.), (14., 4.)]);
        }
        Glyph::Job => {
            frame((3., 2.), (13., 14.), 1.0);
            for y in [5.5, 8., 10.5] {
                line(&[(5.5, y), (10.5, y)]);
            }
        }
    }
}

/// Text on one line in `r`, cut with an ellipsis if it does not fit; returns the width it took.
fn line_text(ui: &Ui, r: Rect, align: Align, text: &str, font: FontId, ink: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(0.0));
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    let x = if align == Align::Max { r.right() - size.x } else { r.left() };
    ui.painter().galley(pos2(x, r.center().y - size.y / 2.0), galley, ink);
    size.x
}

struct Row<'a> {
    glyph: Option<Glyph>,
    label: &'a str,
    depth: usize,
    selected: bool,
    dirty: bool,
    note: &'a str,
    /// The note is something to fix.
    warn: bool,
}

impl<'a> Row<'a> {
    fn new(glyph: impl Into<Option<Glyph>>, label: &'a str) -> Self {
        Row { glyph: glyph.into(), label, depth: 0, selected: false, dirty: false, note: "", warn: false }
    }

    fn show(&self, ui: &mut Ui) -> Response {
        let t = Tokens::get();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, self.selected, self.label));
        if self.selected || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, t.control_radius, if self.selected { t.accent_soft } else { t.hover });
        }
        let left = r.left() + 10.0 + 20.0 * self.depth.min(5) as f32;
        // A row with no drawing lines up with the title of the bottom row it is under.
        let (left, mut right) = (left + if self.glyph.is_some() { 28.0 } else { 20.0 }, r.right() - 10.0);
        if let Some(what) = self.glyph {
            glyph(ui, Rect::from_center_size(pos2(left - 19.0, r.center().y), vec2(18.0, 18.0)), what);
        }
        if self.dirty {
            ui.painter().circle_filled(pos2(right - 3.5, r.center().y), 3.5, t.accent);
            right -= 17.0;
        }
        if !self.note.is_empty() {
            // The name comes first: the note gets what it leaves, or a third of the row.
            let name = ui.painter().layout_no_wrap(self.label.into(), FontId::proportional(TEXT), t.form_ink).size().x;
            let room = Rect::from_min_max(pos2((left + name + 10.0).min(right - (right - left) / 3.0), r.top()), pos2(right, r.bottom()));
            let ink = if self.warn { warn_ink(&t) } else { t.form_dim };
            right -= line_text(ui, room, Align::Max, self.note, FontId::proportional(NOTE), ink) + 10.0;
        }
        line_text(ui, Rect::from_min_max(pos2(left, r.top()), pos2(right, r.bottom())), Align::Min, self.label, FontId::proportional(TEXT), t.form_ink);
        resp
    }
}

/// Amber that reads as text on the card in both themes.
fn warn_ink(t: &Tokens) -> Color32 {
    if solidcraft_theme::is_dark() { t.warning } else { t.pref_note }
}

/// A section's title with a + button that adds to it.
fn heading(ui: &mut Ui, title: &str, add: &str) -> (Response, bool) {
    let t = Tokens::get();
    ui.add_space(8.0);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEADING), Sense::click());
    let plus = Rect::from_min_max(pos2(r.right() - 2.0 - HEADING, r.top()), pos2(r.right() - 2.0, r.bottom()));
    line_text(ui, Rect::from_min_max(pos2(r.left() + 10.0, r.top()), pos2(plus.left(), r.bottom())), Align::Min, title, type_face::medium(TEXT), t.form_dim);
    let button = ui.interact(plus, ui.scope_id().with(("add", title)), Sense::click()).on_hover_text(add);
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, add));
    if button.hovered() || button.has_focus() {
        ui.painter().rect_filled(plus, t.control_radius, t.hover);
    }
    let c = plus.center();
    for d in [vec2(4.5, 0.0), vec2(0.0, 4.5)] {
        ui.painter().line_segment([c - d, c + d], Stroke::new(1.5, t.form_dim));
    }
    (resp, button.clicked())
}

/// One of the rows at the bottom: a rule above it, a chevron, its name and what it holds.
fn foot_row(ui: &mut Ui, title: &str, note: &str, unfolded: &mut bool) -> Response {
    let t = Tokens::get();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), FOOT_ROW), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, *unfolded, title));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 0.0, t.hover);
    }
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, t.border));
    if resp.clicked() {
        *unfolded = !*unfolded;
    }
    let c = pos2(r.left() + 22.0, r.center().y);
    let chevron = if *unfolded { [vec2(-3.5, -1.75), vec2(0.0, 1.75), vec2(3.5, -1.75)] } else { [vec2(-1.75, -3.5), vec2(1.75, 0.0), vec2(-1.75, 3.5)] };
    ui.painter().add(Shape::line(chevron.iter().map(|&d| c + d).collect(), Stroke::new(1.5, t.form_ink)));
    let text = Rect::from_min_max(pos2(r.left() + 38.0, r.top()), pos2(r.right() - 16.0, r.bottom()));
    let used = line_text(ui, Rect::from_min_max(pos2(text.center().x, r.top()), text.max), Align::Max, note, FontId::proportional(NOTE), t.form_dim);
    line_text(ui, Rect::from_min_max(text.min, pos2(text.right() - used - 10.0, r.bottom())), Align::Min, title, FontId::proportional(TEXT), t.form_ink);
    resp
}

/// The line under the project's name.
fn save_status(unsaved: usize, saved_before: bool) -> String {
    match unsaved {
        0 if saved_before => "All files saved".into(),
        0 => "Not saved yet".into(),
        1 => "1 file not saved".into(),
        n => format!("{n} files not saved"),
    }
}

impl Shell {
    /// Each sheet and how deep it sits in the hierarchy, worked out once per edit.
    fn pt_sheets(&mut self) -> Vec<(usize, usize)> {
        let (edits, n) = (self.session.edits, self.session.project.sheets.len());
        if self.pn.sheet_tree.as_ref().is_none_or(|(e, v)| *e != edits || v.len() != n) {
            self.pn.sheet_tree = Some((edits, coppercraft_model::frame::sheet_tree(&self.session.project)));
        }
        self.pn.sheet_tree.as_ref().map(|s| s.1.clone()).unwrap_or_default()
    }

    fn pt_shown(&mut self) -> Shown {
        let names = self.pn_names();
        let order = self.pt_sheets();
        let p = &self.session.project;
        let front = self.docs.get(self.active).filter(|_| !self.home.active);
        let doc = |kind, index, depth, name: &str, file: Option<&String>, panel| {
            let file = file.cloned().unwrap_or_default();
            let open = self.pn_doc_id(kind, index).is_some_and(|id| !self.pn.closed.contains(&id));
            Doc {
                kind,
                index,
                name: if name.trim().is_empty() { file.clone() } else { name.to_string() },
                file,
                depth,
                open,
                active: open && front.is_some_and(|d| d.kind == kind && d.index == index),
                dirty: self.document_changed(kind, index),
                panel,
            }
        };
        let sheets = order.iter().filter_map(|&(i, depth)| p.sheets.get(i).map(|s| doc(DocKind::Schematic, i, depth, &s.name, names.sheets.get(i), false)));
        let docs: Vec<Doc> = sheets.chain(p.boards.iter().enumerate().map(|(i, b)| doc(DocKind::Pcb, i, 0, &b.name, names.boards.get(i), !b.arrays.is_empty()))).collect();
        let libs = self.pn_libs();
        let saved_before = self.session.path.is_some();
        let unsaved = docs.iter().filter(|d| d.dirty).count() + libs.iter().filter(|l| l.parts.iter().any(|p| p.dirty)).count();
        // A change to neither, such as a variant, is in the project file itself.
        let unsaved = if unsaved == 0 && self.session.dirty && saved_before { 1 } else { unsaved };
        Shown {
            name: names.project.rsplit_once('.').map_or(names.project.as_str(), |n| n.0).to_string(),
            status: save_status(unsaved, saved_before),
            can_save: unsaved > 0 || !saved_before,
            docs,
            libs,
            active_part: front.and_then(|d| d.index.checked_sub(PART_DOC)).and_then(|i| self.session.editing.get(i)).map(|p| p.id.clone()),
            variants: p.variants.iter().map(|v| (v.name.clone(), v.active, v.not_fitted.len())).collect(),
            jobs: outjob_doc::list(outjob_doc::project_dir(self.session.path.as_deref()).as_deref()),
        }
    }

    pub(in crate::shell) fn pn_projects(&mut self, ui: &mut Ui) {
        let shown = self.pt_shown();
        let mut todo = None;
        ui.spacing_mut().item_spacing.y = 1.0;
        header(ui, &shown, &mut todo);
        search(ui, &mut self.pn.find);
        let want = self.pn.find.trim().to_lowercase();
        self.pn_find(&want);
        let found = self.pn.found.as_ref().map(|f| f.1.as_slice()).unwrap_or_default();
        let (folds, renaming) = (&mut self.pn.folds, &mut self.pn.renaming);
        let short = ui.available_height() < SHORT;
        if !short {
            egui::Panel::bottom("pn_project_foot").frame(egui::Frame::NONE).resizable(false).show_separator_line(false).show(ui, |ui| foot(ui, &shown, folds, &mut todo));
        }
        egui::ScrollArea::vertical().id_salt("pn_project_list").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(SIDE, 0)).show(ui, |ui| {
                let top = ui.cursor().top();
                documents(ui, &shown, DocKind::Schematic, &want, renaming, &mut todo);
                documents(ui, &shown, DocKind::Pcb, &want, renaming, &mut todo);
                own_parts(ui, &shown, &want, &mut todo);
                if !want.is_empty() {
                    results(ui, found, &mut todo);
                }
                if ui.cursor().top() == top {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW * 2.0), Sense::hover());
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, "Nothing found", FontId::proportional(TEXT), Tokens::get().form_dim);
                }
            });
            if short {
                ui.add_space(8.0);
                foot(ui, &shown, folds, &mut todo);
            }
        });
        if let Some(what) = todo {
            self.pt_do(what);
        }
    }

    fn pt_do(&mut self, what: Do) {
        match what {
            Do::Open(kind, i) => self.pn_open_doc(kind, i),
            Do::Rename(DocKind::Schematic, i, name) => drop(self.engine("sch.sheet.set", json!({"sheet": i, "name": name}))),
            Do::Rename(DocKind::Pcb, i, name) => drop(self.engine("pcb.board.set", json!({"board": i, "name": name}))),
            Do::Close(kind, i) => {
                if let Some(tab) = self.docs.iter().position(|d| d.kind == kind && d.index == i) {
                    self.dt_request_single_close(tab);
                }
                if self.pn_none_open() {
                    self.home_show();
                }
            }
            Do::Remove(DocKind::Schematic, i) => drop(self.engine("sch.sheet.remove", json!({"sheet": i}))),
            Do::Remove(DocKind::Pcb, i) => drop(self.engine("pcb.board.remove", json!({"board": i}))),
            Do::SaveAll => drop(self.save_all()),
            Do::OutJob(job) => self.open_outjob(job),
            Do::Command(id) => self.dispatch(id),
            Do::Variant(v) => drop(self.engine("project.variant.set_active", json!({"variant": v}))),
            Do::Lib(what) => self.pn_lib_do(what),
            Do::Found(i) => {
                if let Some(go) = self.pn.found.as_ref().and_then(|f| f.1.get(i)).map(|h| h.go.clone()) {
                    self.pn_find_go(go);
                }
            }
        }
    }
}

/// The project's name, how much is not saved, and Save all.
fn header(ui: &mut Ui, shown: &Shown, todo: &mut Option<Do>) {
    let t = Tokens::get();
    egui::Frame::NONE.inner_margin(egui::Margin { left: 18, right: 12, top: 14, bottom: 12 }).show(ui, |ui| {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 42.0), Layout::right_to_left(Align::Center), |ui| {
            let save = egui::Button::new(RichText::new("Save all").font(type_face::medium(TEXT))).fill(Color32::TRANSPARENT).corner_radius(t.control_radius).stroke(Stroke::new(1.0, t.control_border)).min_size(vec2(0.0, 32.0));
            if ui.add_enabled(shown.can_save, save).on_hover_text("Save every changed sheet, board and part").on_disabled_hover_text("Everything is saved").clicked() {
                *todo = Some(Do::SaveAll);
            }
            ui.add_space(4.0);
            let r = ui.available_rect_before_wrap();
            let name = Rect::from_min_max(r.min, pos2(r.right(), r.top() + 23.0));
            let status = Rect::from_min_max(pos2(r.left(), r.top() + 25.0), r.max);
            line_text(ui, name, Align::Min, &shown.name, type_face::medium(18.0), t.form_ink);
            line_text(ui, status, Align::Min, &shown.status, FontId::proportional(NOTE), t.form_dim);
            let title = ui.interact(r, Id::unique("pn_project_name"), Sense::click()).on_hover_text("Right-click for the project's menu");
            title.widget_info(|| WidgetInfo::labeled(Role::Button, true, &shown.name));
            title.context_menu(|ui| project_menu(ui, todo));
        });
    });
}

/// Altium's right-click menu of a project.
fn project_menu(ui: &mut Ui, todo: &mut Option<Do>) {
    let mut entry = |ui: &mut Ui, label: &str, tip: &str, id: &'static str| {
        let r = ui.button(label);
        let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
        if r.clicked() {
            *todo = Some(Do::Command(id));
            ui.close();
        }
    };
    entry(ui, "Compile PCB Project", "", "project.compile_pcb_project");
    ui.menu_button("Add New to Project", |ui| {
        entry(ui, "Schematic", "", "app.new.schematic");
        entry(ui, "PCB", "", "app.new.pcb");
        entry(ui, "Schematic Library", "A new part in the project's library, opened in the symbol editor", "project.add_new_to_project.schematic_library");
        entry(ui, "PCB Library", "A new part in the project's library, opened at its footprint", "project.add_new_to_project.pcb_library");
        ui.menu_button("Output Job File", |ui| {
            for (label, id) in [("JLCPCB", "template.outjob.jlcpcb"), ("PCBWay", "template.outjob.pcbway"), ("Custom...", "template.outjob.custom")] {
                entry(ui, label, "", id);
            }
        });
    });
    entry(ui, "Add Existing to Project...", "A sheet, a board or a .cclib library from disk", "project.add_existing_to_project");
    entry(ui, "Save Project", "", "app.save_project");
    entry(ui, "Project Options...", "", "project.project_options");
    // What is not built yet sits below the built actions, so the top of the menu always works.
    let soon = panel_fields::soon_entries("panel.projects", "Project Tree");
    if !soon.is_empty() {
        ui.separator();
    }
    let w = soon.iter().map(|l| soon::row_width(ui, l, None, false)).fold(180.0, f32::max);
    for l in &soon {
        soon::menu_row(ui, w, None, l, None, None, false);
    }
}

fn search(ui: &mut Ui, text: &mut String) {
    let t = Tokens::get();
    egui::Frame::NONE.inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 6 }).show(ui, |ui| {
        let looks = &mut ui.visuals_mut().widgets;
        for w in [&mut looks.inactive, &mut looks.hovered, &mut looks.active, &mut looks.open] {
            w.corner_radius = egui::CornerRadius::same(t.control_radius);
        }
        let edit = egui::TextEdit::singleline(text)
            .hint_text("Search files, parts and nets")
            .font(FontId::proportional(TEXT))
            .align(Align2::LEFT_CENTER)
            .margin(vec2(10.0, 0.0))
            .min_size(vec2(0.0, ROW))
            .desired_width(f32::INFINITY);
        let r = ui.add(edit);
        if !r.has_focus() {
            ui.painter().rect_stroke(r.rect, t.control_radius, Stroke::new(1.0, t.control_border), egui::StrokeKind::Inside);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            text.clear();
        }
    });
}

type Renaming = Option<(DocKind, usize, String)>;

/// The Schematics or the Boards.
fn documents(ui: &mut Ui, shown: &Shown, kind: DocKind, want: &str, renaming: &mut Renaming, todo: &mut Option<Do>) {
    let (title, add, new, icon) = match kind {
        DocKind::Schematic => ("Schematics", "Add a sheet", "app.new.schematic", Glyph::Sheet),
        DocKind::Pcb => ("Boards", "Add a board", "app.new.pcb", Glyph::Board),
    };
    let docs: Vec<&Doc> = shown.docs.iter().filter(|d| d.kind == kind && (holds(&d.name, want) || holds(&d.file, want))).collect();
    if docs.is_empty() && !want.is_empty() {
        return;
    }
    if heading(ui, title, add).1 {
        *todo = Some(Do::Command(new));
    }
    for d in docs {
        if renaming.as_ref().is_some_and(|r| r.0 == kind && r.1 == d.index) {
            rename_row(ui, d, renaming, todo);
            continue;
        }
        let row = Row { depth: if want.is_empty() { d.depth } else { 0 }, selected: d.active, dirty: d.dirty, note: if d.panel { "Panel" } else { "" }, ..Row::new(icon, &d.name) };
        let r = row.show(ui).on_hover_text(format!("{}{}{}", d.file, if d.dirty { " (not saved)" } else { "" }, if d.open { "" } else { " (closed: click to open)" }));
        if r.clicked() {
            *todo = Some(Do::Open(kind, d.index));
        }
        r.context_menu(|ui| {
            if ui.button("Rename").clicked() {
                *renaming = Some((kind, d.index, d.name.clone()));
                ui.close();
            }
            if ui.add_enabled(d.open, egui::Button::new("Close")).clicked() {
                *todo = Some(Do::Close(kind, d.index));
                ui.close();
            }
            if ui.add_enabled(shown.docs.len() > 1, egui::Button::new("Remove from Project")).on_disabled_hover_text("A project keeps at least one document").clicked() {
                *todo = Some(Do::Remove(kind, d.index));
                ui.close();
            }
        });
    }
}

fn rename_row(ui: &mut Ui, d: &Doc, renaming: &mut Renaming, todo: &mut Option<Do>) {
    let Some((_, _, text)) = renaming else { return };
    let r = ui.add(egui::TextEdit::singleline(text).font(FontId::proportional(TEXT)).align(Align2::LEFT_CENTER).min_size(vec2(0.0, ROW)).desired_width(f32::INFINITY));
    // Read Enter before asking for focus again: the request would hide that it was lost.
    if r.lost_focus() {
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !text.trim().is_empty() && text.trim() != d.name {
            *todo = Some(Do::Rename(d.kind, d.index, text.trim().to_string()));
        }
        *renaming = None;
    } else {
        r.request_focus();
    }
}

/// The parts in the project's own library.
fn own_parts(ui: &mut Ui, shown: &Shown, want: &str, todo: &mut Option<Do>) {
    let Some(lib) = shown.libs.first() else { return };
    let parts: Vec<&PartRow> = lib.parts.iter().filter(|p| holds(&p.id, want) || holds(&p.footprint, want)).collect();
    if parts.is_empty() && !want.is_empty() {
        return;
    }
    let mut ask = None;
    let (title, add) = heading(ui, "Parts in this project", "Add a part");
    title.on_hover_text(&lib.title).context_menu(|ui| project_libs::library_menu(ui, &mut ask));
    if add {
        ask = Some(LibDo::Command("app.new.library.schematic_library"));
    }
    for part in &parts {
        let note = if part.symbol_only { "No footprint" } else { &part.footprint };
        let row = Row { selected: shown.active_part.as_ref() == Some(&part.id), dirty: part.dirty, note, warn: part.symbol_only, ..Row::new(Glyph::Part, &part.id) };
        let r = row.show(ui).on_hover_text(format!("{}{}\nClick to edit its symbol; right-click for its footprint", if note.is_empty() { &part.id } else { note }, if part.dirty { " (not saved)" } else { "" }));
        if r.clicked() {
            ask = Some(LibDo::Open(part.id.clone(), DocKind::Schematic));
        }
        r.context_menu(|ui| project_libs::part_menu(ui, part, &mut ask));
    }
    if parts.is_empty() || lib.more > 0 {
        let text = if parts.is_empty() { "None yet".to_string() } else { format!("{} more: search them in the Components panel", lib.more) };
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| ui.label(RichText::new(text).size(NOTE).color(Tokens::get().form_dim)));
    }
    if let Some(what) = ask {
        *todo = Some(Do::Lib(what));
    }
}

/// The placed parts and nets the search found.
fn results(ui: &mut Ui, found: &[Hit], todo: &mut Option<Do>) {
    for (net, title) in [(false, "Placed parts"), (true, "Nets")] {
        let mut hits = found.iter().enumerate().filter(|h| h.1.net == net).peekable();
        if hits.peek().is_none() {
            continue;
        }
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADING), Sense::hover());
        line_text(ui, r.shrink2(vec2(10.0, 0.0)), Align::Min, title, type_face::medium(TEXT), Tokens::get().form_dim);
        for (i, h) in hits {
            let row = Row { note: &h.note, ..Row::new(if net { Glyph::Net } else { Glyph::Part }, &h.name) };
            if row.show(ui).on_hover_text("Click to select it and zoom to it").clicked() {
                *todo = Some(Do::Found(i));
            }
        }
    }
}

/// Variants, Other libraries and Output files.
fn foot(ui: &mut Ui, shown: &Shown, folds: &mut [bool; 3], todo: &mut Option<Do>) {
    let room = (ui.ctx().content_rect().height() * 0.25).max(120.0);
    let body = |ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)| {
        egui::ScrollArea::vertical().id_salt(id).max_height(room).auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin { left: SIDE, right: SIDE, top: 0, bottom: 8 }).show(ui, |ui| add(ui));
        });
    };
    let active = shown.variants.iter().find(|v| v.1).map(|v| v.0.as_str());
    let note = active.unwrap_or(if shown.variants.is_empty() { "None" } else { "[No Variations]" });
    foot_row(ui, "Variants", note, &mut folds[0]).context_menu(|ui| {
        if ui.button("Variant Management...").clicked() {
            *todo = Some(Do::Command("project.variants"));
            ui.close();
        }
    });
    if folds[0] {
        body(ui, "pn_variants", &mut |ui| variants(ui, shown, todo));
    }
    let others = shown.libs.get(1..).unwrap_or_default();
    foot_row(ui, "Other libraries", &others.len().to_string(), &mut folds[1]);
    if folds[1] {
        body(ui, "pn_other_libs", &mut |ui| {
            let mut ask = None;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                project_libs::tree(ui, others, &mut ask);
            });
            if foot_button(ui, "Add Existing Library...").on_hover_text("A .cclib file on this computer").clicked() {
                ask = Some(LibDo::Command("app.library.add_existing"));
            }
            if let Some(what) = ask {
                *todo = Some(Do::Lib(what));
            }
        });
    }
    foot_row(ui, "Output files", &shown.jobs.len().to_string(), &mut folds[2]).on_hover_text("The project's Output Job files, which write the Gerber, drill and assembly files");
    if folds[2] {
        body(ui, "pn_output_files", &mut |ui| {
            for j in &shown.jobs {
                let name = j.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if Row::new(Glyph::Job, &name).show(ui).on_hover_text("Open in its own tab, where Run All writes the fab files").clicked() {
                    *todo = Some(Do::OutJob(j.clone()));
                }
            }
            if foot_button(ui, "New Output Job File").clicked() {
                *todo = Some(Do::Command("app.new.output_job_file"));
            }
        });
    }
}

/// A button under what a bottom row unfolds to, in line with its rows.
fn foot_button(ui: &mut Ui, label: &str) -> Response {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        ui.button(label)
    })
    .inner
}

/// As Altium lists them: a click makes one active.
fn variants(ui: &mut Ui, shown: &Shown, todo: &mut Option<Do>) {
    let none = !shown.variants.iter().any(|v| v.1);
    if (Row { selected: none, ..Row::new(None, "[No Variations]") }).show(ui).on_hover_text("The base design: every part fitted").clicked() && !none {
        *todo = Some(Do::Variant(None));
    }
    for (name, active, off) in &shown.variants {
        let tip = format!("{off} parts not fitted{}", if *active { " (active)" } else { ": click to make active" });
        if (Row { selected: *active, ..Row::new(None, name) }).show(ui).on_hover_text(tip).clicked() && !*active {
            *todo = Some(Do::Variant(Some(name.clone())));
        }
    }
    if foot_button(ui, "Variant Management...").clicked() {
        *todo = Some(Do::Command("project.variants"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{home, new_project};

    #[test]
    fn the_status_counts_the_files_to_save() {
        assert_eq!(save_status(0, true), "All files saved");
        assert_eq!(save_status(0, false), "Not saved yet");
        assert_eq!(save_status(1, true), "1 file not saved");
        assert_eq!(save_status(2, false), "2 files not saved");
    }

    #[test]
    fn sheets_nest_under_the_sheet_that_uses_them() {
        let mut s = Shell::new(&egui::Context::default(), None);
        let example = home::EXAMPLES.iter().find(|e| e.path.contains("rp2040-hierarchy")).unwrap();
        s.session = new_project::session_from(&new_project::script(example.source)).unwrap();
        s.rebuild_docs();
        let shown = s.pt_shown();
        let sheets: Vec<&Doc> = shown.docs.iter().filter(|d| d.kind == DocKind::Schematic).collect();
        assert_eq!(sheets.len(), s.session.project.sheets.len());
        assert_eq!(sheets[0].depth, 0);
        assert!(sheets[1..].iter().all(|d| d.depth == 1));
        assert_eq!(shown.docs.last().unwrap().kind, DocKind::Pcb);
    }
}
