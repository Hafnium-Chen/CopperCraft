//! The Reports menu (Bill of Materials, Component Cross Reference, Report Project Hierarchy and
//! the board's Measure Distance tool), Project > Variants, the toolbar's active variant and the
//! marks on not-fitted parts. Every change goes through a project.variant command.

use super::dialog::{Kept, Part, Popup, Size, button};
use super::{DocKind, Shell};
use crate::view;
use coppercraft_connect::channels::{LeftOff, left_off};
use coppercraft_connect::variants;
use coppercraft_model::Variant;
use coppercraft_model::geom::{Coord, Point};
use egui::{Align2, Color32, FontId, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(super) struct State {
    xref: bool,
    /// View > Show Variants off: the editors draw every part as fitted.
    hide_variants: bool,
    hierarchy: Option<String>,
    variants: bool,
    /// The variant shown in the Variants dialog, and the name typed for Add and Rename.
    sel: usize,
    name: String,
    filter: String,
    /// Variant Management: the part whose parameters are edited (variant, designator), the
    /// override being typed per parameter, and the alternate part's library id.
    cell: Option<(usize, String)>,
    edits: HashMap<String, String>,
    alt: String,
    /// The Variant Management rows, with the edit count they were worked out at.
    rows: Option<(u64, Value)>,
    /// Its columns, by edits and project.
    views: Kept<(u64, u64), Vec<Variant>>,
    /// The active variant by the designators of the sheets (None) and of each board drawn, with
    /// the edit count they were worked out at.
    marks: (u64, HashMap<Option<usize>, Variant>),
    /// Measure Distance: the first point, and the second once it is clicked.
    pub measure: Option<(Option<Point>, Option<Point>)>,
    /// Design > Templates: the sheet template picker is open.
    templates: bool,
    /// What it lists, by edits and project.
    template_list: Kept<(u64, u64), Value>,
}

fn text(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() })
}

fn table(ui: &mut egui::Ui, id: &str, v: &Value) {
    let columns: Vec<String> = v["columns"].as_array().into_iter().flatten().map(text).collect();
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new(id).striped(true).num_columns(columns.len()).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
            for c in &columns {
                ui.strong(c);
            }
            ui.end_row();
            for r in v["rows"].as_array().into_iter().flatten() {
                for c in r.as_array().into_iter().flatten() {
                    let t = text(c);
                    if t == "no" { ui.colored_label(Color32::from_rgb(0xD0, 0x50, 0x40), t) } else { ui.label(t) };
                }
                ui.end_row();
            }
        });
    });
}

/// The mark of every drawn part with channels. `drawn` gives the drawn part (R1) of each channel's
/// part (R1.2).
fn channel_marks(not_fitted: &[String], drawn: &BTreeMap<String, String>) -> HashMap<String, LeftOff> {
    let mut names: HashMap<&String, Vec<String>> = HashMap::new();
    for (n, of) in drawn {
        names.entry(of).or_default().push(n.clone());
    }
    names.into_iter().map(|(of, mut names)| {
        names.sort_by_cached_key(|n| coppercraft_model::designator_key(n));
        (of.clone(), left_off(&names, |n| not_fitted.iter().any(|d| d == n)))
    }).collect()
}

/// What was picked in a [`variant_choice`].
pub enum VariantPick {
    /// The base design is `None`.
    Named(Option<String>),
    /// Variant Management.
    Manage,
}

/// The project's variants as a drop-down with `now` picked, and with `manage` the way to change them.
pub fn variant_choice(ui: &mut egui::Ui, id: &str, project: &coppercraft_model::Project, now: Option<&str>, manage: bool) -> Option<VariantPick> {
    let mut pick = None;
    let width = ui.spacing().combo_width.max(150.0);
    egui::ComboBox::from_id_salt(id).selected_text(now.unwrap_or("[No Variations]")).width(width).truncate().show_ui(ui, |ui| {
        if ui.selectable_label(now.is_none(), "[No Variations]").on_hover_text("The base design: every part fitted").clicked() {
            pick = Some(VariantPick::Named(None));
        }
        for v in &project.variants {
            if ui.selectable_label(now == Some(v.name.as_str()), &v.name).clicked() {
                pick = Some(VariantPick::Named(Some(v.name.clone())));
            }
        }
        if manage {
            ui.separator();
            if ui.button("Variants...").clicked() {
                pick = Some(VariantPick::Manage);
            }
        }
    });
    pick
}

impl Shell {
    /// Commands this file owns; false for anything else.
    pub(super) fn reports_command(&mut self, command: &str) -> bool {
        match command {
            "view.show_variants" => {
                self.rep.hide_variants = !self.rep.hide_variants;
                self.messages.push(format!("Show Variants {}", if self.rep.hide_variants { "off: every part is drawn as fitted" } else { "on: parts the active variant does not fit are crossed out" }));
            }
            "edit.make_excluded_from_variants" => {
                let p = &self.session.project;
                let mut ds: Vec<String> = self.session.selection.iter().filter_map(|s| match *s {
                    coppercraft_engine::Sel::Sheet { sheet, id } => p.sheets.get(sheet)?.items.iter().find(|i| i.id.0 == id).and_then(|i| match &i.kind {
                        coppercraft_model::sch::Kind::Component(c) => Some(c.designator.clone()),
                        _ => None,
                    }),
                    coppercraft_engine::Sel::Board { board, id } | coppercraft_engine::Sel::Part { board, id, .. } => p.boards.get(board)?.components.iter().find(|c| c.id.0 == id).map(|c| c.designator.clone()),
                }).collect();
                ds.dedup();
                if ds.is_empty() {
                    self.messages.push("Make Excluded From Variants: select the parts every variant fits first".into());
                } else if let Some(r) = self.engine("project.variant.exclude", json!({"designators": ds})) {
                    self.messages.push(format!("{} fitted in every variant", ds.join(", ")) + &r["changed"].as_array().filter(|c| !c.is_empty()).map_or(String::new(), |c| format!(" (changed {})", c.iter().map(text).collect::<Vec<_>>().join(", "))));
                }
            }
            // Design > Templates, as Altium's, on the sheet templates (border and title block).
            "sch.design.template.general_template" | "sch.design.template.set_template_file_name" => self.rep.templates = true,
            "sch.design.template.update_template" | "sch.design.template.remove_current_template" | "sch.design.template.remove_template" => {
                let Some(si) = self.sheet_index() else {
                    self.messages.push("Templates work on a schematic: open a sheet first".into());
                    return true;
                };
                let current = self.session.project.sheets[si].template.clone();
                let (id, params) = match command {
                    "sch.design.template.update_template" => ("sch.sheet.template.apply", json!({"template": if current.is_empty() { coppercraft_model::frame::DEFAULT } else { current.as_str() }})),
                    "sch.design.template.remove_current_template" => ("sch.sheet.set", json!({"sheet": si, "template": "None"})),
                    _ => ("sch.sheet.template.apply", json!({"template": "None"})),
                };
                self.engine(id, params);
            }
            "reports.component_cross_reference" => self.rep.xref = true,
            "reports.report_project_hierarchy" => match self.session.run("reports.report_project_hierarchy", json!({})) {
                Ok(v) => self.rep.hierarchy = Some(text(&v["text"])),
                Err(e) => self.messages.push(format!("Report Project Hierarchy: {e}")),
            },
            "project.variants" | "pcb.design.variants" | "reports.project_variants" => {
                self.rep.variants = true;
                self.rep.sel = self.session.project.variants.iter().position(|v| v.active).unwrap_or(0);
            }
            "reports.measure_distance" | "pcb.reports.measure_distance" if self.board_index().is_some() => {
                self.rep.measure = Some((None, None));
                self.messages.push("Measure Distance: click the first point, then the second (Esc ends)".into());
            }
            "reports.measure_distance" | "pcb.reports.measure_distance" => self.messages.push("Measure Distance works on a board: open the PCB document first".into()),
            "app.cancel" if self.rep.measure.is_some() => self.rep.measure = None,
            _ => return false,
        }
        true
    }

    /// The status bar's name for a mode this file runs, which takes over from the tool's.
    pub(super) fn mode_name(&self) -> Option<&'static str> {
        self.rep.measure.map(|_| "Measure Distance")
    }

    /// A click while measuring: the first point, then the second (which reports the distance),
    /// then a new first point.
    pub(super) fn measure_click(&mut self, raw: Point, tol: Coord) -> bool {
        let Some((a, b)) = self.rep.measure else { return false };
        if self.board_index().is_none() {
            self.rep.measure = None;
            return false;
        }
        let at = self.measure_snap(raw, tol).0;
        match (a, b) {
            (Some(a), None) => {
                self.rep.measure = Some((Some(a), Some(at)));
                if let Ok(v) = self.session.run("reports.measure_distance", json!({"a": [a.x, a.y], "b": [at.x, at.y]})) {
                    let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
                    self.messages.push(format!(
                        "Measure Distance: {:.3}mm ({:.1}mil), X {:.3}mm ({:.1}mil), Y {:.3}mm ({:.1}mil)",
                        f("distance_mm"), f("distance_mil"), f("dx_mm"), f("dx_mil"), f("dy_mm"), f("dy_mil")
                    ));
                }
            }
            _ => self.rep.measure = Some((Some(at), None)),
        }
        true
    }

    /// Where a measuring point goes for a raw cursor point, and what it snapped to: an object
    /// (Snap To Objects), else the grid and axes as the placement tools have them.
    pub(super) fn measure_snap(&self, raw: Point, tol: Coord) -> (Point, Option<String>) {
        let Some(b) = self.board_index().and_then(|i| self.session.project.boards.get(i)) else { return (raw, None) };
        let o = super::board_props::snap();
        let seen = |l| self.layers.iter().find(|x| x.id == l).is_none_or(|x| x.visible);
        match super::measure_snap::find(b, raw, tol, &o, &seen) {
            Some(hit) => (hit.at, Some(hit.what)),
            None => (o.free(Some(b), raw, super::prefs::board_grid()), None),
        }
    }

    /// Both measured points, once both are clicked.
    #[cfg(test)]
    pub(super) fn measured(&self) -> Option<(Point, Point)> {
        match self.rep.measure {
            Some((Some(a), Some(b))) => Some((a, b)),
            _ => None,
        }
    }

    /// The Measure Distance tool on the canvas. Returns true while it is active.
    pub(super) fn measure_frame(&mut self, resp: &egui::Response, p: &egui::Painter, xf: view::Xf) -> bool {
        if self.rep.measure.is_none() {
            return false;
        }
        let raw = self.dev.cursor.or_else(|| resp.hover_pos().map(|s| xf.world(s)));
        let tol = (super::tools::PICK_PX / xf.zoom * view::NM_PER_MIL) as Coord;
        self.canvas_drag(resp, &xf, raw, tol);
        if self.right_clicked(resp) {
            self.rep.measure = None;
            return true;
        }
        if resp.clicked()
            && let Some(raw) = raw
        {
            self.measure_click(raw, tol);
        }
        let ink = Color32::from_rgb(0xFF, 0xE0, 0x40);
        // What the next click would take, marked and named beside the cursor.
        let next = raw.map(|r| self.measure_snap(r, tol));
        if let Some((at, Some(what))) = &next {
            let q = xf.p(*at);
            p.rect_stroke(egui::Rect::from_center_size(q, vec2(11.0, 11.0)), 0.0, Stroke::new(1.5, ink), egui::StrokeKind::Middle);
            let g = p.layout_no_wrap(what.clone(), FontId::proportional(12.0), ink);
            let at = q + vec2(10.0, 10.0);
            p.rect_filled(egui::Rect::from_min_size(at - vec2(3.0, 2.0), g.size() + vec2(6.0, 4.0)), 3.0, Color32::from_black_alpha(200));
            p.galley(at, g, ink);
        }
        let Some((Some(a), b)) = self.rep.measure else { return true };
        let Some(b) = b.or(next.map(|n| n.0)) else { return true };
        let (pa, pb) = (xf.p(a), xf.p(b));
        p.line_segment([pa, pb], Stroke::new(1.5, ink));
        for q in [pa, pb] {
            p.circle_stroke(q, 4.0, Stroke::new(1.5, ink));
        }
        let (dx, dy) = ((b.x - a.x) as f64 / 1e6, (b.y - a.y) as f64 / 1e6);
        let d = dx.hypot(dy);
        let label = format!("{d:.3}mm ({:.1}mil)\nX {dx:.3}mm  Y {dy:.3}mm", d / 0.0254);
        let at = pa + (pb - pa) / 2.0 + vec2(8.0, -8.0);
        let g = p.layout_no_wrap(label, FontId::monospace(12.0), ink);
        p.rect_filled(egui::Rect::from_min_size(at - vec2(3.0, g.size().y + 3.0), g.size() + vec2(6.0, 6.0)), 3.0, Color32::from_black_alpha(200));
        p.galley(at - vec2(0.0, g.size().y), g, ink);
        true
    }

    /// Not-fitted parts of the active variant: crossed out on the sheet, greyed on the board.
    pub(super) fn variant_marks(&mut self, p: &egui::Painter, xf: &view::Xf, kind: DocKind, index: usize) {
        if self.rep.hide_variants || self.session.project.active_variant().is_none_or(|v| v.not_fitted.is_empty()) {
            return;
        }
        // A board's parts are matched by the part they are, so each board has its own names.
        let board = (kind == DocKind::Pcb).then_some(index);
        if self.rep.marks.0 != self.session.edits {
            self.rep.marks = (self.session.edits, HashMap::new());
        }
        let project = &self.session.project;
        let view = self.rep.marks.1.entry(board).or_insert_with(|| variants::view(project, None, board.and_then(|i| project.boards.get(i)).map(|b| &**b)).unwrap_or_default());
        let not_fitted = view.not_fitted.clone();
        // The sheet has one R1 for its channels R1.1 and R1.2.
        let off = if kind == DocKind::Schematic { channel_marks(&not_fitted, &self.sheet_netlist().drawn_names) } else { Default::default() };
        let project = &self.session.project;
        let rect = |r: coppercraft_model::geom::Rect| egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max));
        match kind {
            DocKind::Schematic => {
                let red = Stroke::new(2.0, Color32::from_rgb(0xE0, 0x20, 0x20));
                for item in project.sheets.get(index).map(|s| s.items.as_slice()).unwrap_or_default() {
                    let coppercraft_model::sch::Kind::Component(c) = &item.kind else { continue };
                    let mark = match off.get(&c.designator) {
                        Some(mark) => mark,
                        None if !not_fitted.contains(&c.designator) => &LeftOff::None,
                        None => &LeftOff::All,
                    };
                    let r = rect(view::component_box(c).inflate(1_270_000));
                    match mark {
                        LeftOff::None => {}
                        // Only some channels leave it out: name them, below the value, instead of crossing it out.
                        LeftOff::Some(names) => {
                            p.text(r.center_bottom() + vec2(0.0, xf.len(2_000_000)), Align2::CENTER_TOP, format!("not fitted: {names}"), FontId::proportional(xf.len(1_270_000).clamp(8.0, 14.0)), red.color);
                        }
                        LeftOff::All => {
                            p.line_segment([r.left_top(), r.right_bottom()], red);
                            p.line_segment([r.right_top(), r.left_bottom()], red);
                        }
                    }
                }
            }
            DocKind::Pcb => {
                for c in project.boards.get(index).map(|b| b.components.as_slice()).unwrap_or_default() {
                    if !not_fitted.contains(&c.designator) {
                        continue;
                    }
                    let r = rect(view::footprint_box(c).inflate(254_000));
                    p.rect(r, 2.0, Color32::from_rgba_unmultiplied(0x1C, 0x1C, 0x1C, 200), Stroke::new(1.0, Color32::from_gray(0x70)), StrokeKind::Inside);
                    p.text(r.center(), Align2::CENTER_CENTER, format!("{} not fitted", c.designator), FontId::proportional(xf.len(1_000_000).clamp(8.0, 14.0)), Color32::from_gray(0x90));
                }
            }
        }
    }

    /// The toolbar's variant chooser, at the right of the document tabs.
    pub(super) fn variant_combo(&mut self, ui: &mut egui::Ui) {
        let p = &self.session.project;
        let pick = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let pick = variant_choice(ui, "active_variant", p, p.active_variant().map(|v| v.name.as_str()), true);
            ui.weak("Variant");
            pick
        });
        if let Some(pick) = pick.inner {
            self.variant_picked(pick);
        }
    }

    /// Make the picked variant the project's active one, or open Variant Management.
    pub(super) fn variant_picked(&mut self, pick: VariantPick) {
        match pick {
            VariantPick::Manage => {
                self.reports_command("project.variants");
            }
            VariantPick::Named(n) if n.as_deref() != self.session.project.active_variant().map(|v| v.name.as_str()) => {
                self.engine("project.variant.set_active", json!({"variant": n}));
            }
            VariantPick::Named(_) => {}
        }
    }

    /// The Reports and Variants windows.
    pub(super) fn reports_windows(&mut self, ctx: &egui::Context) {
        self.xref_window(ctx);
        if let Some(t) = self.rep.hierarchy.clone() {
            let mut close = false;
            let shown = Popup { id: "project_hierarchy", title: "Project Hierarchy", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
                Part::Body => {
                    ui.weak("Each sheet under the sheet whose sheet symbol places it");
                    egui::ScrollArea::both().show(ui, |ui| ui.monospace(t.as_str()));
                }
                Part::Buttons => {
                    close = button(ui, "Close").clicked();
                }
                Part::Status => {}
            });
            if shown.close || close {
                self.rep.hierarchy = None;
            }
        }
        self.variants_window(ctx);
        self.templates_window(ctx);
    }

    /// Design > Templates > General Templates: pick a sheet template for this sheet or every sheet.
    fn templates_window(&mut self, ctx: &egui::Context) {
        if !self.rep.templates {
            // The project's own templates are files: look again the next time it opens.
            self.rep.template_list = Kept::default();
            return;
        }
        let (mut close, mut run) = (false, None);
        let si = self.sheet_index();
        let key = (self.session.edits, self.session.project_generation());
        let list = self.rep.template_list.get(key, || self.session.run("sch.sheet.template.list", json!({})).unwrap_or_default());
        let current = si.and_then(|i| self.session.project.sheets.get(i)).map(|s| if s.template.is_empty() { coppercraft_model::frame::DEFAULT.to_string() } else { s.template.clone() });
        let shown = Popup { id: "sheet_templates", title: "Sheet Templates", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.weak("The border and title block a sheet is drawn with. A project's own templates/*.ccsheet come first.");
                ui.separator();
                // Long descriptions wrap: the name and the two buttons take the rest of the row.
                let wide = (ui.available_width() - 260.0).max(120.0);
                egui::Grid::new("sheet-templates").striped(true).num_columns(4).max_col_width(wide).show(ui, |ui| {
                    for tp in list["templates"].as_array().into_iter().flatten() {
                        let name = text(&tp["name"]);
                        if current.as_deref() == Some(name.as_str()) { ui.strong(&name) } else { ui.label(&name) };
                        ui.weak(text(&tp["description"]));
                        if ui.add_enabled(si.is_some(), egui::Button::new("This Sheet")).on_hover_text("Use it on the open sheet").clicked() {
                            run = Some(("sch.sheet.set", json!({"sheet": si, "template": name})));
                        }
                        if ui.button("All Sheets").on_hover_text("Use it on every sheet of the project").clicked() {
                            run = Some(("sch.sheet.template.apply", json!({"template": name})));
                        }
                        ui.end_row();
                    }
                });
            }
            Part::Buttons => {
                close = button(ui, "Close").clicked();
            }
            Part::Status => {}
        });
        if let Some((id, params)) = run {
            self.engine(id, params);
        }
        self.rep.templates &= !shown.close && !close;
    }

    pub(super) fn export_csv(&mut self, report: &str, name: &str, extra: Value) {
        if let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(name).save_file() {
            let mut params = json!({"report": report, "path": path});
            if let (Some(o), Some(x)) = (params.as_object_mut(), extra.as_object()) {
                o.extend(x.clone());
            }
            self.engine_start("reports.export_csv", params);
        }
    }

    fn xref_window(&mut self, ctx: &egui::Context) {
        if !self.rep.xref {
            return;
        }
        let (mut close, mut export) = (false, false);
        let v = self.variant_rows();
        let shown = Popup { id: "cross_reference", title: "Component Cross Reference", subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                table(ui, "xref_dialog", &v);
            }
            Part::Buttons => {
                close |= button(ui, "Close").clicked();
                export |= button(ui, "Export CSV...").clicked();
            }
            Part::Status => {
                ui.label(format!("{} components, by sheet; Fitted follows the active variant", v["rows"].as_array().map_or(0, Vec::len)));
            }
        });
        if export {
            let name = format!("{}-Cross-Reference.csv", self.session.project.name);
            self.export_csv("component_cross_reference", &name, json!({}));
        }
        self.rep.xref &= !shown.close && !close;
    }

    /// Drop the rows of the project as it was.
    pub(super) fn forget_variant_rows(&mut self) {
        self.rep.rows = None;
        self.rep.marks = Default::default();
    }

    /// Another project is open: drop the part picked in the old one and what was typed for it.
    pub(super) fn forget_variant_part(&mut self) {
        self.rep.cell = None;
        self.rep.edits.clear();
    }

    /// The parts Variant Management lists, worked out once per edit: a design with repeated sheets
    /// is compiled for it.
    pub(super) fn variant_rows(&mut self) -> Value {
        let edits = self.session.edits;
        if self.rep.rows.as_ref().is_none_or(|x| x.0 != edits) {
            self.rep.rows = Some((edits, self.session.run("reports.component_cross_reference", json!({})).unwrap_or_default()));
        }
        self.rep.rows.as_ref().map(|x| x.1.clone()).unwrap_or_default()
    }

    /// Variant Management, as Altium's: parts as rows, variants as columns, each cell Fitted,
    /// Not Fitted or Alternate; the part picked below edits its parameters in that variant.
    fn variants_window(&mut self, ctx: &egui::Context) {
        if !self.rep.variants {
            return;
        }
        let mut close = false;
        let mut run: Vec<(&str, Value)> = vec![];
        let xref = self.variant_rows();
        let picked = self.rep.cell.as_ref().map(|x| x.1.clone()).map(|d| (self.sheet_netlist().drawn_names.get(&d).unwrap_or(&d).clone(), d));
        let key = (self.session.edits, self.session.project_generation());
        let project = &self.session.project;
        let r = &mut self.rep;
        r.sel = r.sel.min(project.variants.len().saturating_sub(1));
        let views = r.views.get(key, || {
            let parts = coppercraft_connect::channels::parts(project);
            let index = variants::Index::new(&parts);
            project.variants.iter().map(|v| index.view(project, v, None)).collect()
        });
        let shown = Popup { id: "variant_management", title: "Variant Management", subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.weak("Each column is a variant: one build of the design. Set each part Fitted, Not Fitted (DNP) or Alternate (other parameters or another part). The BOM, pick and place and assembly drawing build the active variant unless an output job names another.");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut r.name).hint_text("variant name").desired_width(160.0));
                    let name = r.name.trim().to_string();
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Add Variant")).clicked() {
                        run.push(("project.variant.add", json!({"name": name})));
                        r.sel = project.variants.len();
                    }
                    if let Some(sel) = project.variants.get(r.sel).map(|v| v.name.clone()) {
                        if ui.add_enabled(!name.is_empty(), egui::Button::new("Copy")).on_hover_text(format!("Add a variant fitted like {sel}")).clicked() {
                            run.push(("project.variant.add", json!({"name": name, "from": sel})));
                            r.sel = project.variants.len();
                        }
                        if ui.add_enabled(!name.is_empty(), egui::Button::new("Rename")).on_hover_text(format!("Rename {sel}")).clicked() {
                            run.push(("project.variant.rename", json!({"variant": sel, "name": name})));
                        }
                        if ui.button("Remove").on_hover_text(format!("Remove {sel}")).clicked() {
                            run.push(("project.variant.remove", json!({"variant": sel})));
                        }
                        if project.variants[r.sel].active {
                            if ui.button("Use [No Variations]").clicked() {
                                run.push(("project.variant.set_active", json!({"variant": null})));
                            }
                        } else if ui.button("Make Active").on_hover_text(format!("Show {sel} in the editors and build it in the BOM")).clicked() {
                            run.push(("project.variant.set_active", json!({"variant": sel})));
                        }
                    }
                    ui.add(egui::TextEdit::singleline(&mut r.filter).hint_text("filter parts").desired_width(100.0));
                });
                ui.separator();
                if project.variants.is_empty() {
                    ui.weak("No variants yet: type a name and press Add Variant");
                    return;
                }
                let rows: Vec<(String, String, String)> = xref["rows"].as_array().into_iter().flatten().map(|row| (text(&row[0]), text(&row[1]), text(&row[2]))).collect();
                let filter = r.filter.to_lowercase();
                let red = Color32::from_rgb(0xD0, 0x50, 0x40);
                let alt = Color32::from_rgb(0xD8, 0xA0, 0x30);
                egui::ScrollArea::both().id_salt("vm_grid").max_height(ui.available_height() * 0.6).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("variant_matrix").striped(true).num_columns(3 + project.variants.len()).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
                        for h in ["Designator", "Value", "Footprint"] {
                            ui.strong(h);
                        }
                        for (i, v) in views.iter().enumerate() {
                            let t = egui::RichText::new(if v.active { format!("{} *", v.name) } else { v.name.clone() }).strong();
                            if ui.selectable_label(i == r.sel, t).on_hover_text(format!("{} not fitted{}", v.not_fitted.len(), if v.active { ", active" } else { "" })).clicked() {
                                r.sel = i;
                                r.edits.clear();
                            }
                        }
                        ui.end_row();
                        for (d, value, fp) in &rows {
                            if !filter.is_empty() && ![d, value, fp].iter().any(|t| t.to_lowercase().contains(&filter)) {
                                continue;
                            }
                            let picked = r.cell.as_ref().is_some_and(|(_, x)| x == d);
                            if ui.selectable_label(picked, d.as_str()).on_hover_text("Edit this part's parameters in the selected variant").clicked() {
                                r.cell = Some((r.sel, d.clone()));
                                r.edits.clear();
                            }
                            ui.label(value.as_str());
                            ui.label(fp.as_str());
                            for (i, v) in views.iter().enumerate() {
                                let dnp = v.not_fitted.contains(d);
                                let overrides: Vec<&str> = v.overrides.iter().filter(|(x, _)| x == d).map(|(_, q)| q.name.as_str()).collect();
                                let (now, color) = if dnp { ("Not Fitted", red) } else if overrides.is_empty() { ("Fitted", ui.visuals().text_color()) } else { ("Alternate", alt) };
                                let mut pick = now;
                                egui::ComboBox::from_id_salt(("vm_cell", i, d.as_str())).width(90.0).selected_text(egui::RichText::new(now).color(color)).show_ui(ui, |ui| {
                                    for o in ["Fitted", "Not Fitted", "Alternate"] {
                                        ui.selectable_value(&mut pick, o, o);
                                    }
                                });
                                if pick == now {
                                    continue;
                                }
                                match pick {
                                    "Not Fitted" => run.push(("project.variant.fit", json!({"variant": v.name, "designators": d, "fitted": false}))),
                                    "Fitted" => {
                                        if dnp {
                                            run.push(("project.variant.fit", json!({"variant": v.name, "designators": d, "fitted": true})));
                                        }
                                        for n in &overrides {
                                            run.push(("project.variant.set_param", json!({"variant": v.name, "designator": d, "name": n, "value": ""})));
                                        }
                                    }
                                    _ => {
                                        if dnp {
                                            run.push(("project.variant.fit", json!({"variant": v.name, "designators": d, "fitted": true})));
                                        }
                                        r.sel = i;
                                        r.cell = Some((i, d.clone()));
                                        r.edits.clear();
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
                // The picked part in the selected variant: its own parameters beside the variant's.
                let Some((_, d)) = r.cell.clone() else {
                    ui.separator();
                    ui.weak("Click a designator to edit its parameters in the selected variant (Alternate)");
                    return;
                };
                let v = &views[r.sel];
                // The drawn part has the parameters of each channel's part. One picked this frame shows on the next.
                let Some(c) = project.sch_components().map(|(_, c)| c).find(|c| picked.as_ref().is_some_and(|(drawn, of)| *of == d && c.designator == *drawn)) else { return };
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(format!("{d} in {}", v.name));
                    if v.not_fitted.contains(&d) {
                        ui.colored_label(red, "Not Fitted");
                    }
                    ui.add(egui::TextEdit::singleline(&mut r.alt).hint_text("alternate library part").desired_width(140.0));
                    if ui.add_enabled(!r.alt.trim().is_empty(), egui::Button::new("Use Alternate Part")).on_hover_text("Fit this library part instead (same footprint), with its value and order numbers").clicked() {
                        run.push(("project.variant.alternate", json!({"variant": v.name, "designator": d, "part": r.alt.trim()})));
                    }
                });
                if let Some(alt) = v.unorderable(&d) {
                    ui.colored_label(red, format!("{alt} has no order number, so {d} has none in the BOM of {} (its own is for another part): type an MPN or LCSC number below", v.name));
                }
                let mut names: Vec<String> = c.params.iter().map(|p| p.name.clone()).filter(|n| !n.starts_with('_')).collect();
                for (x, q) in &v.overrides {
                    if *x == d && !names.iter().any(|n| n.eq_ignore_ascii_case(&q.name)) {
                        names.push(q.name.clone());
                    }
                }
                let has_alternate = v.alternate(&d).is_some();
                if has_alternate {
                    for n in ["MPN", "LCSC"] {
                        if !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                            names.push(n.into());
                        }
                    }
                }
                egui::ScrollArea::vertical().id_salt("vm_params").auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("variant_params").striped(true).num_columns(3).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
                        ui.strong("Parameter");
                        ui.strong("Part value");
                        ui.strong(format!("Value in {}", v.name));
                        ui.end_row();
                        for n in &names {
                            let own = coppercraft_model::param(&c.params, n).unwrap_or("").to_string();
                            let over = v.overrides.iter().find(|(x, q)| *x == d && q.name.eq_ignore_ascii_case(n)).map(|(_, q)| q.value.clone());
                            ui.label(n.as_str());
                            ui.weak(own.as_str());
                            let buf = r.edits.entry(n.clone()).or_insert_with(|| over.clone().unwrap_or_default());
                            let its_own = has_alternate && coppercraft_model::ORDER_FIELDS.iter().chain(&["Description", "Verified"]).any(|f| f.eq_ignore_ascii_case(n));
                            let shown = v.shown_value(&d, &c.params).filter(|_| ["Value", "Comment"].iter().any(|f| f.eq_ignore_ascii_case(n)));
                            let hint = shown.unwrap_or(if its_own { "none for the alternate" } else { "same as the part" });
                            let e = ui.add(egui::TextEdit::singleline(buf).hint_text(hint).desired_width(160.0));
                            if e.lost_focus() && *buf != over.clone().unwrap_or_default() {
                                run.push(("project.variant.set_param", json!({"variant": v.name, "designator": d, "name": n, "value": buf.trim()})));
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            Part::Buttons => {
                close = button(ui, "Close").clicked();
            }
            Part::Status => {}
        });
        self.rep.variants = !shown.close && !close;
        for (id, params) in run {
            let ok = self.engine(id, params).is_some();
            if ok && matches!(id, "project.variant.add" | "project.variant.rename" | "project.variant.remove") {
                self.rep.name.clear();
            }
            if ok && id == "project.variant.alternate" {
                self.rep.alt.clear();
                self.rep.edits.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LeftOff, channel_marks};

    /// Sheet Templates keeps its size: a long description wraps rather than widening it.
    #[test]
    fn sheet_templates_wraps_long_descriptions() {
        use crate::shell::popout::fake;
        let ctx = fake::context();
        let mut s = crate::shell::Shell::new(&ctx, None);
        s.rep.templates = true;
        let text = (0..4).map(|_| fake::pass(&ctx, vec![], |ui| s.templates_window(ui.ctx())).0).last().unwrap();
        let x = |what: &str| text.iter().find(|t| t.0 == what).expect(what).1;
        let wide = x("Close").right() - x("Sheet Templates").left();
        assert!(wide < crate::shell::dialog::Size::Medium.of(&ctx).x, "{wide} wide");
    }

    #[test]
    fn another_project_does_not_keep_the_marks_of_the_last() {
        let mut shell = crate::shell::Shell::new(&egui::Context::default(), None);
        shell.rep.marks = (shell.session.edits, [(None, Default::default())].into());
        shell.replace_project_session(coppercraft_engine::session());
        assert!(shell.rep.marks.1.is_empty());
    }

    #[test]
    fn a_drawn_part_is_crossed_out_when_every_channel_leaves_it_out() {
        let drawn = [("R1.1", "R1"), ("R1.2", "R1"), ("R2.1", "R2"), ("R2.2", "R2"), ("R3.1", "R3")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        let off = channel_marks(&["R1.1", "R1.2", "R2.2", "C7"].map(String::from), &drawn);
        assert_eq!((&off["R1"], &off["R2"], &off["R3"]), (&LeftOff::All, &LeftOff::Some("R2.2".into()), &LeftOff::None));
    }
}
