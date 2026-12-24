//! The window that writes the bill of materials to a file, laid out as Altium's Report Manager: what
//! goes in at the left, the rows as the file will hold them at the right.

use super::bom_doc::Report;
use super::bom_table::{Bill, Col, Filter, Table, count, square};
use super::dialog::{FileDialog, Part, Popup, Size, button, main_button};
use super::reports::{VariantPick, variant_choice};
use super::{Shell, msgs, prefs};
use coppercraft_outjob::BomSettings;
use egui::{Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use serde_json::{Value, json};
use solidcraft_theme::Tokens;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Excel,
    Csv,
    Pdf,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Excel, Format::Csv, Format::Pdf];

    fn label(self) -> &'static str {
        match self {
            Format::Excel => "MS-Excel",
            Format::Csv => "CSV",
            Format::Pdf => "PDF",
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Format::Excel => "xlsx",
            Format::Csv => "csv",
            Format::Pdf => "pdf",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Format::Excel => "reports.export_xlsx",
            Format::Csv => "reports.export_csv",
            Format::Pdf => "export.pdf.bom",
        }
    }
}

pub struct State {
    pub open: bool,
    /// The variant to write, the active one when the window opens.
    pub variant: Option<String>,
    pub format: Format,
    /// The columns and lines of the BOM tab, not the nine Altium starts with.
    pub as_tab: bool,
    pub not_fitted: bool,
    /// Write into the project's output folder without asking where.
    pub add: bool,
    pub launch: bool,
    pub report: Report,
    table: Table,
}

impl Default for State {
    fn default() -> Self {
        State { open: false, variant: None, format: Format::Excel, as_tab: false, not_fitted: false, add: true, launch: true, report: Default::default(), table: Default::default() }
    }
}

/// `name` as a file name: no character that a file system takes for something else.
fn file_name(name: &str) -> String {
    name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

/// The preview's columns, and those of the file it has no room for.
fn preview(bill: &Bill, as_tab: bool) -> (Vec<Col>, Vec<String>) {
    const SHORT: [(&str, &str); 5] = [("Quantity", "Qty"), ("Designator", "Designator"), ("Comment", "Comment"), ("MPN", "MPN"), ("Supplier PN", "Supplier PN")];
    let at = |name: &str| bill.columns.iter().position(|c| c == name);
    let mut cols = vec![Col::Number];
    if as_tab {
        cols.extend(bill.columns.iter().enumerate().map(|(i, c)| Col::Cell(i, c.clone())));
        return (cols, vec![]);
    }
    cols.extend(SHORT.iter().filter_map(|(name, short)| Some(Col::Cell(at(name)?, short.to_string()))));
    (cols, bill.columns.iter().filter(|c| !SHORT.iter().any(|s| s.0 == *c)).cloned().collect())
}

impl Shell {
    pub(super) fn bom_export_open(&mut self) {
        self.bom.export.variant = self.session.project.active_variant().map(|v| v.name.clone());
        self.bom.export.open = true;
    }

    /// What the file is made from, as the params of `reports.bill_of_materials`.
    pub(super) fn bom_export_params(&self) -> Value {
        let (tab, x) = (&self.bom, &self.bom.export);
        let (columns, group_by) = if x.as_tab { (tab.columns.clone(), tab.group_by.clone()) } else { (BomSettings::altium_columns(), BomSettings::default_group_by()) };
        json!({"board": self.bom_board(), "variant": x.variant.as_deref().unwrap_or(""), "group": !(x.as_tab && tab.flat), "columns": columns, "group_by": group_by, "include_not_fitted": x.not_fitted})
    }

    pub(super) fn bom_export_name(&self) -> String {
        let p = &self.session.project;
        let board = (p.boards.len() > 1).then(|| p.boards[self.bom_board()].name.as_str());
        let parts: Vec<&str> = [Some(p.name.as_str()), board, self.bom.export.variant.as_deref(), Some("BOM")].into_iter().flatten().collect();
        format!("{}.{}", file_name(&parts.join("-")), self.bom.export.format.ext())
    }

    pub(super) fn bom_export_window(&mut self, ctx: &egui::Context) {
        // What does not match is asked about first.
        if !self.bom.export.open || self.stopped.is_some() {
            return;
        }
        if self.session.project.boards.is_empty() {
            self.bom.export.open = false;
            return;
        }
        // A variant that is gone meanwhile is not written.
        let gone = self.bom.export.variant.as_ref().is_some_and(|v| !self.session.project.variants.iter().any(|x| x.name == *v));
        if gone {
            self.bom.export.variant = None;
        }
        let params = self.bom_export_params();
        let bill = self.bom.export.report.get(&mut self.session, &params);
        let (file, project) = (self.bom_export_name(), &self.session.project);
        let subtitle = self.session.path.as_deref().and_then(|p| p.file_name()).map_or_else(|| project.name.clone(), |n| n.to_string_lossy().into_owned());
        let (mut write, mut close, mut show) = (false, false, false);
        let x = &mut self.bom.export;
        let shown = Popup { id: "bom_export", title: "Bill of Materials", subtitle: &subtitle, size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                let all = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), (ui.clip_rect().height() - 16.0).max(240.0)));
                let left = Rect::from_min_size(all.min, vec2((all.width() * 0.3).clamp(200.0, 250.0), all.height()));
                let right = Rect::from_min_max(pos2(left.right() + 33.0, all.top()), all.max);
                ui.painter().vline(left.right() + 16.0, all.y_range(), Stroke::new(1.0, Tokens::get().dialog_rule));
                let mut side = ui.new_child(UiBuilder::new().max_rect(left).id_salt("choices"));
                x.choices(&mut side, project, bill.as_deref().ok(), &mut show);
                let mut side = ui.new_child(UiBuilder::new().max_rect(right).id_salt("preview"));
                match &bill {
                    Ok(b) => x.preview(&mut side, b),
                    Err(e) => {
                        side.add(egui::Label::new(e).wrap());
                    }
                }
                ui.allocate_rect(all, Sense::hover());
            }
            Part::Buttons => {
                write |= main_button(ui, "Export...", bill.is_ok()).clicked();
                close |= button(ui, "Cancel").clicked();
            }
            Part::Status => {
                ui.add(egui::Label::new(&file).truncate());
            }
        });
        if show {
            let picked = self.bom.export.variant.clone();
            self.bom_show(self.bom_board(), picked, bill.ok().as_deref());
        } else if write || shown.enter && bill.is_ok() {
            self.bom_export_write(params, &file);
        } else if close || shown.close {
            self.bom.export.open = false;
        }
    }

    /// Show the BOM tab with this variant of the board, and the lines that fail the worst check.
    pub(super) fn bom_show(&mut self, board: usize, variant: Option<String>, bill: Option<&Bill>) {
        let id = self.session.project.boards.get(board).map(|b| b.id.0);
        self.variant_picked(VariantPick::Named(variant));
        self.bom_open();
        self.bom.board = id;
        self.bom.export.open = false;
        self.bom.filter.search.clear();
        let worst = bill.and_then(|b| b.problems.iter().find(|p| p.error).or(b.problems.first()));
        self.bom.filter.check = worst.map(|p| p.kind.clone());
        self.bom.line = worst.and_then(|p| p.parts.first().cloned());
    }

    pub(super) fn bom_export_write(&mut self, mut params: Value, file: &str) {
        let x = &self.bom.export;
        let folder = self.session.path.as_deref().filter(|_| x.add).map(prefs::output_dir);
        let asked = || FileDialog::new().set_title("Export the bill of materials").add_filter(x.format.label(), &[x.format.ext()]).set_file_name(file).save_file();
        let Some(path) = folder.map(|d| d.join(file)).or_else(asked) else { return };
        let (command, launch) = (x.format.command(), x.launch);
        params["path"] = json!(path);
        self.engine_job(command, params, move |shell, done| {
            // Refused, the window stays: Messages says why.
            if done.is_none() {
                return;
            }
            shell.bom.export.open = false;
            shell.messages.note(msgs::Sev::Info, msgs::Kind::Output, "", format!("Wrote {}", path.display()));
            if launch
                && !super::dialog::automated()
                && let Err(e) = super::dialog::launch(&path)
            {
                shell.messages.note(msgs::Sev::Warning, msgs::Kind::Output, "", format!("{} is written, but nothing opened it: {e}", path.display()));
            }
        });
    }
}

impl State {
    fn choices(&mut self, ui: &mut Ui, project: &coppercraft_model::Project, bill: Option<&Bill>, show: &mut bool) {
        let t = Tokens::get();
        let w = ui.available_width();
        ui.label("Variant");
        ui.spacing_mut().combo_width = w - 2.0 * ui.spacing().button_padding.x;
        if let Some(VariantPick::Named(v)) = variant_choice(ui, "bom_export_variant", project, self.variant.as_deref(), false) {
            self.variant = v;
        }
        ui.add_space(4.0);
        ui.label("File Format");
        egui::ComboBox::from_id_salt("bom_export_format").selected_text(self.format.label()).show_ui(ui, |ui| {
            for f in Format::ALL {
                ui.selectable_value(&mut self.format, f, f.label());
            }
        });
        ui.add_space(4.0);
        ui.label("Columns");
        let sets = [(false, "Default", "The nine columns every BOM starts with"), (true, "As In the BOM Tab", "The columns, order and lines the BOM tab shows")];
        egui::ComboBox::from_id_salt("bom_export_columns").selected_text(sets[self.as_tab as usize].1).show_ui(ui, |ui| {
            for (v, name, tip) in sets {
                ui.selectable_value(&mut self.as_tab, v, name).on_hover_text(tip);
            }
        });
        ui.add_space(8.0);
        ui.checkbox(&mut self.not_fitted, "Show Not Fitted").on_hover_text("List the parts the variant leaves off too, marked in a Fitted column");
        ui.checkbox(&mut self.add, "Add to Project").on_hover_text("Write into the project's output folder, which the Projects panel lists. Off, or with the project not saved yet, you choose where.");
        ui.checkbox(&mut self.launch, "Open Exported").on_hover_text("Open the file once it is written");
        let Some(bill) = bill else { return };
        let (errors, warnings) = bill.wrong();
        if errors + warnings == 0 {
            return;
        }
        ui.add_space(12.0);
        for (n, what, color) in [(errors, "error", t.error), (warnings, "warning", t.warning)] {
            if n > 0 {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    square(ui, r.center(), color);
                    ui.label(count(n, what));
                });
            }
        }
        *show |= ui.link("Show").on_hover_text("Close this window and show them in the BOM tab").clicked();
    }

    fn preview(&mut self, ui: &mut Ui, bill: &Rc<Bill>) {
        let t = Tokens::get();
        let (cols, more) = preview(bill, self.as_tab);
        let mut said = format!("{}, {}. CSV, Excel and PDF all hold these rows.", count(bill.lines.len(), "line"), count(bill.parts().0, "part"));
        if let Some((last, rest)) = more.split_last() {
            said += &format!(" The file also has {}{}{last}.", rest.join(", "), if rest.is_empty() { "" } else { " and " });
        }
        let all = ui.available_rect_before_wrap();
        let note = ui.painter().layout(said, egui::TextStyle::Body.resolve(ui.style()), t.text_dim, all.width());
        let frame = Rect::from_min_max(all.min, pos2(all.right(), all.bottom() - note.size().y - 8.0));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(frame.shrink(1.0)).id_salt("rows"));
        inner.set_clip_rect(frame.shrink(1.0).intersect(ui.clip_rect()));
        self.table.show(&mut inner, bill, &Filter { not_fitted: true, ..Default::default() }, &cols, None);
        ui.painter().rect_stroke(frame, 4.0, Stroke::new(1.0, t.dialog_border), egui::StrokeKind::Inside);
        ui.painter().galley(pos2(all.left(), frame.bottom() + 8.0), note, t.text_dim);
    }
}
