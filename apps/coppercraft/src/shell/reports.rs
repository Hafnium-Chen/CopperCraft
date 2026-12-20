//! The Reports menu (Bill of Materials, Component Cross Reference, Report Project Hierarchy and
//! the board's Measure Distance tool), Project > Variants, the toolbar's active variant and the
//! marks on not-fitted parts. Every change goes through a project.variant command.

use super::{DocKind, Shell};
use crate::view;
use cf_model::geom::Point;
use egui::{Align2, Color32, FontId, Stroke, StrokeKind, vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct State {
    bom: bool,
    /// One BOM row per part instead of grouping by value and footprint.
    flat: bool,
    xref: bool,
    hierarchy: Option<String>,
    variants: bool,
    /// The variant shown in the Variants dialog, and the name typed for Add and Rename.
    sel: usize,
    name: String,
    filter: String,
    /// Measure Distance: the first point, and the second once it is clicked.
    measure: Option<(Option<Point>, Option<Point>)>,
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

impl Shell {
    /// The board the reports are for: the open one, else the first.
    fn report_board(&self) -> usize {
        self.board_index().or_else(|| self.docs.iter().find(|d| d.kind == DocKind::Pcb).map(|d| d.index)).unwrap_or(0)
    }

    /// Commands this file owns; false for anything else.
    pub(super) fn reports_command(&mut self, command: &str) -> bool {
        match command {
            "reports.bill_of_materials" | "reports.simple_bom" => self.rep.bom = true,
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

    /// A click while measuring: the first point, then the second (which reports the distance),
    /// then a new first point.
    pub(super) fn measure_click(&mut self, raw: Point) -> bool {
        let Some((a, b)) = self.rep.measure else { return false };
        if self.board_index().is_none() {
            self.rep.measure = None;
            return false;
        }
        let at = super::tools::snap(raw, super::prefs::board_grid());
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

    /// The Measure Distance tool on the canvas. Returns true while it is active.
    pub(super) fn measure_frame(&mut self, resp: &egui::Response, p: &egui::Painter, xf: view::Xf) -> bool {
        if self.rep.measure.is_none() {
            return false;
        }
        let raw = self.dev.cursor.or_else(|| resp.hover_pos().map(|s| xf.world(s)));
        if resp.secondary_clicked() {
            self.rep.measure = None;
            return true;
        }
        if resp.clicked()
            && let Some(raw) = raw
        {
            self.measure_click(raw);
        }
        let Some((Some(a), b)) = self.rep.measure else { return true };
        let Some(b) = b.or(raw.map(|r| super::tools::snap(r, super::prefs::board_grid()))) else { return true };
        let ink = Color32::from_rgb(0xFF, 0xE0, 0x40);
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
    pub(super) fn variant_marks(&self, p: &egui::Painter, xf: &view::Xf, kind: DocKind, index: usize) {
        let project = &self.session.project;
        if project.active_variant().is_none_or(|v| v.not_fitted.is_empty()) {
            return;
        }
        let rect = |r: cf_model::geom::Rect| egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max));
        match kind {
            DocKind::Schematic => {
                let red = Stroke::new(2.0, Color32::from_rgb(0xE0, 0x20, 0x20));
                for item in project.sheets.get(index).map(|s| s.items.as_slice()).unwrap_or_default() {
                    let cf_model::sch::Kind::Component(c) = &item.kind else { continue };
                    if project.fitted(&c.designator) {
                        continue;
                    }
                    let r = rect(view::component_box(c).inflate(1_270_000));
                    p.line_segment([r.left_top(), r.right_bottom()], red);
                    p.line_segment([r.right_top(), r.left_bottom()], red);
                }
            }
            DocKind::Pcb => {
                for c in project.boards.get(index).map(|b| b.components.as_slice()).unwrap_or_default() {
                    if project.fitted(&c.designator) {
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
        let names: Vec<String> = self.session.project.variants.iter().map(|v| v.name.clone()).collect();
        let active = self.session.project.active_variant().map(|v| v.name.clone());
        let mut pick = None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::ComboBox::from_id_salt("active_variant").selected_text(active.as_deref().unwrap_or("[No Variations]")).width(150.0).show_ui(ui, |ui| {
                if ui.selectable_label(active.is_none(), "[No Variations]").on_hover_text("The base design: every part fitted").clicked() {
                    pick = Some(None);
                }
                for n in &names {
                    if ui.selectable_label(active.as_ref() == Some(n), n).clicked() {
                        pick = Some(Some(n.clone()));
                    }
                }
                ui.separator();
                if ui.button("Variants...").clicked() {
                    pick = Some(Some(String::new()));
                }
            });
            ui.weak("Variant");
        });
        match pick {
            Some(Some(n)) if n.is_empty() => {
                self.reports_command("project.variants");
            }
            Some(n) if n != active => {
                self.engine("project.variant.set_active", json!({"variant": n}));
            }
            _ => {}
        }
    }

    /// The Reports and Variants windows.
    pub(super) fn reports_windows(&mut self, ctx: &egui::Context) {
        self.bom_window(ctx);
        self.xref_window(ctx);
        if let Some(t) = self.rep.hierarchy.clone() {
            let mut open = true;
            egui::Window::new("Project Hierarchy").open(&mut open).default_size([320.0, 240.0]).show(ctx, |ui| {
                ui.weak("Each sheet under the sheet whose sheet symbol places it");
                egui::ScrollArea::both().show(ui, |ui| ui.monospace(t));
            });
            if !open {
                self.rep.hierarchy = None;
            }
        }
        self.variants_window(ctx);
    }

    fn export_csv(&mut self, report: &str, name: &str, extra: Value) {
        if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(name).save_file() {
            let mut params = json!({"report": report, "path": path});
            if let (Some(o), Some(x)) = (params.as_object_mut(), extra.as_object()) {
                o.extend(x.clone());
            }
            self.engine("reports.export_csv", params);
        }
    }

    fn bom_window(&mut self, ctx: &egui::Context) {
        if !self.rep.bom {
            return;
        }
        let (mut open, mut export) = (true, false);
        let board = self.report_board();
        egui::Window::new("Bill of Materials").open(&mut open).default_size([640.0, 380.0]).show(ctx, |ui| {
            let v = self.session.run("reports.bill_of_materials", json!({"board": board, "group": !self.rep.flat})).unwrap_or_default();
            ui.horizontal(|ui| {
                let variant = v["variant"].as_str().map_or("[No Variations] (every part fitted)".to_string(), |n| format!("variant {n}"));
                ui.label(format!("{}: {variant}", self.session.project.boards.get(board).map_or("no board", |b| b.name.as_str())));
                let mut group = !self.rep.flat;
                if ui.checkbox(&mut group, "Group by value and footprint").changed() {
                    self.rep.flat = !group;
                }
                export = ui.button("Export CSV...").on_hover_text("Write this table to a CSV file (reports.export_csv)").clicked();
            });
            let dnp: Vec<String> = v["not_fitted"].as_array().into_iter().flatten().map(text).collect();
            if !dnp.is_empty() {
                ui.colored_label(Color32::from_rgb(0xD0, 0x50, 0x40), format!("Not fitted (DNP) in this variant: {}", dnp.join(", ")));
            }
            for w in v["warnings"].as_array().into_iter().flatten() {
                ui.weak(text(w));
            }
            ui.separator();
            if self.session.project.boards.is_empty() {
                ui.weak("The project has no board yet: the BOM lists the parts placed on a board (Design > Update PCB)");
            } else {
                table(ui, "bom_dialog", &v);
            }
        });
        if export {
            let name = format!("{}-BOM.csv", self.session.project.name);
            self.export_csv("bill_of_materials", &name, json!({"board": board, "group": !self.rep.flat}));
        }
        self.rep.bom &= open;
    }

    fn xref_window(&mut self, ctx: &egui::Context) {
        if !self.rep.xref {
            return;
        }
        let (mut open, mut export) = (true, false);
        let v = self.session.run("reports.component_cross_reference", json!({})).unwrap_or_default();
        egui::Window::new("Component Cross Reference").open(&mut open).default_size([640.0, 380.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{} components, by sheet; Fitted follows the active variant", v["rows"].as_array().map_or(0, Vec::len)));
                export = ui.button("Export CSV...").clicked();
            });
            ui.separator();
            table(ui, "xref_dialog", &v);
        });
        if export {
            let name = format!("{}-Cross-Reference.csv", self.session.project.name);
            self.export_csv("component_cross_reference", &name, json!({}));
        }
        self.rep.xref &= open;
    }

    fn variants_window(&mut self, ctx: &egui::Context) {
        if !self.rep.variants {
            return;
        }
        let mut open = true;
        let mut run: Vec<(&str, Value)> = vec![];
        let project = &self.session.project;
        let r = &mut self.rep;
        r.sel = r.sel.min(project.variants.len().saturating_sub(1));
        let xref = self.session.run("reports.component_cross_reference", json!({})).unwrap_or_default();
        let project = &self.session.project;
        egui::Window::new("Variants").open(&mut open).default_size([560.0, 420.0]).show(ctx, |ui| {
            ui.weak("A variant is one build of the design with some parts left off (not fitted). The BOM and pick and place follow the active variant.");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut r.name).hint_text("variant name").desired_width(160.0));
                let name = r.name.trim().to_string();
                if ui.add_enabled(!name.is_empty(), egui::Button::new("Add")).clicked() {
                    run.push(("project.variant.add", json!({"name": name})));
                    r.sel = project.variants.len();
                }
                let sel = project.variants.get(r.sel).map(|v| v.name.clone());
                if let Some(sel) = sel {
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Copy")).on_hover_text("Add a variant with the same not-fitted parts as the one shown").clicked() {
                        run.push(("project.variant.add", json!({"name": name, "from": sel})));
                        r.sel = project.variants.len();
                    }
                    if ui.add_enabled(!name.is_empty(), egui::Button::new("Rename")).clicked() {
                        run.push(("project.variant.rename", json!({"variant": sel, "name": name})));
                    }
                    if ui.button("Remove").clicked() {
                        run.push(("project.variant.remove", json!({"variant": sel})));
                    }
                }
            });
            ui.separator();
            if project.variants.is_empty() {
                ui.weak("No variants yet: type a name and press Add");
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for (i, v) in project.variants.iter().enumerate() {
                    let label = if v.active { format!("{} (active)", v.name) } else { v.name.clone() };
                    if ui.selectable_label(i == r.sel, label).clicked() {
                        r.sel = i;
                    }
                }
            });
            let v = &project.variants[r.sel];
            ui.horizontal(|ui| {
                if v.active {
                    if ui.button("Use [No Variations]").clicked() {
                        run.push(("project.variant.set_active", json!({"variant": null})));
                    }
                } else if ui.button("Make Active").on_hover_text("Show this variant in the editors and build it in the BOM").clicked() {
                    run.push(("project.variant.set_active", json!({"variant": v.name})));
                }
                ui.label(format!("{} of {} parts not fitted", v.not_fitted.len(), xref["rows"].as_array().map_or(0, Vec::len)));
                ui.add(egui::TextEdit::singleline(&mut r.filter).hint_text("filter").desired_width(100.0));
            });
            ui.separator();
            let filter = r.filter.to_lowercase();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("variant_fit").striped(true).num_columns(4).spacing(vec2(14.0, 2.0)).show(ui, |ui| {
                    for h in ["Fitted", "Designator", "Value", "Footprint"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for row in xref["rows"].as_array().into_iter().flatten() {
                        let (d, value, fp) = (text(&row[0]), text(&row[1]), text(&row[2]));
                        if !filter.is_empty() && ![&d, &value, &fp].iter().any(|t| t.to_lowercase().contains(&filter)) {
                            continue;
                        }
                        let mut fitted = !v.not_fitted.contains(&d);
                        if ui.checkbox(&mut fitted, "").changed() {
                            run.push(("project.variant.fit", json!({"variant": v.name, "designators": d, "fitted": fitted})));
                        }
                        if fitted { ui.label(&d) } else { ui.label(egui::RichText::new(&d).strikethrough()) };
                        ui.label(value);
                        ui.label(fp);
                        ui.end_row();
                    }
                });
            });
        });
        self.rep.variants = open;
        for (id, params) in run {
            if self.engine(id, params).is_some() && id != "project.variant.fit" && id != "project.variant.set_active" {
                self.rep.name.clear();
            }
        }
    }
}
