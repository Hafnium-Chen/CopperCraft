//! The Design Rule Verification Report as a document tab, as Altium opens it after Tools > Design
//! Rule Check: the board and date, a table of rules with their violation counts, then each rule's
//! violations. Click a violation to go to it on the board with its objects selected. It is drawn
//! here from the same rows the HTML report (`pcb.drc.report`) is written from.

use super::{DocKind, Shell, panels::PART_DOC};
use coppercraft_engine::commands::drc_report::{Obj, Row, erc_rows, evaluated, full_summary, rows};
use coppercraft_engine::Sel;
use coppercraft_model::geom::Point;
use egui::{Color32, RichText, Sense, Ui, vec2};
use serde_json::{Value, json};
use std::sync::Mutex;

/// Report tabs use indices from here up: above the part editor's, below the Gerber preview's.
pub(super) const DRC_DOC: usize = PART_DOC + PART_DOC / 8;
const _: () = assert!(DRC_DOC > PART_DOC && DRC_DOC + 1_000_000 < super::gerber_doc::GERBER_DOC);

/// One open report: the board it covers and what the last run found.
#[derive(Clone)]
pub(super) struct Report {
    pub board: usize,
    pub board_name: String,
    pub date: String,
    pub rows: Vec<Row>,
    /// An Electrical Rules Check report of the project, not a board's DRC one.
    pub erc: bool,
    /// The rules the run checked (empty for ERC, and when a run checked none).
    pub evaluated: Vec<String>,
}

static OPEN: Mutex<Vec<Report>> = Mutex::new(vec![]);

fn open<R>(f: impl FnOnce(&mut Vec<Report>) -> R) -> R {
    f(&mut OPEN.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The tabs of the open reports.
pub(super) fn docs() -> Vec<(String, DocKind, usize)> {
    open(|o| o.iter().enumerate().map(|(i, r)| (if r.erc { format!("ERC Report ({})", r.board_name) } else { format!("DRC Report ({})", r.board_name) }, DocKind::Pcb, DRC_DOC + i)).collect())
}

/// Window > Close All Documents.
pub(super) fn close_all() {
    open(|o| o.clear());
}

/// The reports open now, for tests and the project panel.
#[cfg(test)]
pub(super) fn reports() -> Vec<Report> {
    open(|o| o.clone())
}

/// The objects of a violation as selections on board `board`.
fn selection(s: &Shell, board: usize, row: &Row) -> Vec<Sel> {
    let mut out: Vec<Sel> = row.objs.iter().filter_map(|o| match o {
        Obj::Sheet { sheet, id } => Some(Sel::Sheet { sheet: *sheet, id: *id }),
        _ => None,
    }).collect();
    let Some(b) = s.session.project.boards.get(board) else { return out };
    for o in &row.objs {
        let id = match o {
            Obj::Item(id) => Some(*id),
            Obj::Part(d) => b.components.iter().find(|c| &c.designator == d).map(|c| c.id.0),
            Obj::Sheet { .. } => None,
        };
        if let Some(id) = id {
            let sel = Sel::Board { board, id };
            if !out.contains(&sel) {
                out.push(sel);
            }
        }
    }
    out
}

impl Shell {
    /// Show the report of the check `drc` (a `pcb.drc` result) on `board` in its tab, opening the
    /// tab or refreshing it.
    pub(super) fn dr_open(&mut self, board: usize, drc: &Value) {
        let report = Report {
            board,
            board_name: self.session.project.boards.get(board).map(|b| b.name.clone()).unwrap_or_default(),
            date: coppercraft_outjob::today(),
            rows: rows(drc),
            erc: false,
            evaluated: evaluated(drc).unwrap_or_default(),
        };
        let i = open(|o| match o.iter().position(|r| r.board == board && !r.erc) {
            Some(i) => {
                o[i] = report;
                i
            }
            None => {
                o.push(report);
                o.len() - 1
            }
        });
        self.dr_show(i);
    }

    /// Tools > ERC: show the result `erc` (a `sch.erc` result) of the project in its tab.
    pub(super) fn er_open(&mut self, erc: &Value) {
        let report = Report { board: 0, board_name: self.session.project.name.clone(), date: coppercraft_outjob::today(), rows: erc_rows(erc), erc: true, evaluated: vec![] };
        let i = open(|o| match o.iter().position(|r| r.erc) {
            Some(i) => {
                o[i] = report;
                i
            }
            None => {
                o.push(report);
                o.len() - 1
            }
        });
        self.dr_show(i);
    }

    fn dr_show(&mut self, i: usize) {
        self.rebuild_docs();
        if let Some(d) = self.docs.iter().position(|d| d.index == DRC_DOC + i) {
            self.active = d;
            self.home.active = false;
            self.tool = super::tools::Tool::Select;
        }
    }

    /// The status bar's check results: "DRC 6" and "ERC 0" for the open reports, red when they
    /// hold violations. A click shows the report tab.
    pub(super) fn dr_badges(&mut self, ui: &mut Ui) {
        let t = solidcraft_theme::Tokens::get();
        let list: Vec<(usize, String, usize)> = open(|o| o.iter().enumerate().map(|(i, r)| (i, if r.erc { "ERC" } else { "DRC" }.to_string(), r.rows.len())).collect());
        let mut show = None;
        for (i, name, n) in list {
            ui.separator();
            let colour = if n == 0 { Color32::from_rgb(0x2E, 0x9E, 0x4F) } else { t.error };
            let resp = ui.add(egui::Label::new(RichText::new(format!("{name}: {n}")).monospace().color(colour)).sense(Sense::click())).on_hover_text(format!("{n} violation(s) in the last {name} run. Click to open the report"));
            if resp.clicked() {
                show = Some(i);
            }
        }
        if let Some(i) = show {
            self.dr_show(i);
        }
    }

    /// Whether the tab at `i` is a report.
    pub(super) fn dr_is(&self, i: usize) -> bool {
        self.docs.get(i).is_some_and(|d| d.index >= DRC_DOC && d.index - DRC_DOC < open(|o| o.len()))
    }

    /// Close the report tab at `i`.
    pub(super) fn dr_close(&mut self, i: usize) {
        if let Some(k) = self.docs.get(i).and_then(|d| d.index.checked_sub(DRC_DOC)) {
            open(|o| (k < o.len()).then(|| o.remove(k)));
            self.rebuild_docs();
        }
    }

    /// Go to a violation: its board's tab, centred on it, with its objects selected.
    pub(super) fn dr_jump(&mut self, board: usize, row: &Row, erc: bool) {
        let items = selection(self, board, row);
        if erc {
            // The sheet of its first object, centred on the violation when it has a place.
            let Some(Obj::Sheet { sheet, .. }) = row.objs.first() else { return };
            let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Schematic && d.index == *sheet) else { return };
            self.active = i;
            self.home.active = false;
            if row.located {
                let d = &mut self.docs[i];
                d.centre = egui::pos2(row.x as f32 / crate::view::NM_PER_MIL, row.y as f32 / crate::view::NM_PER_MIL);
                d.zoom = d.zoom.max(3.0);
                d.fit = None;
            }
            self.engine("edit.select", json!({"items": items}));
            return;
        }
        self.go_to(board, Point { x: row.x, y: row.y });
        self.engine("edit.select", json!({"items": items}));
    }

    /// The canvas of a report tab. False when the active tab is not one.
    pub(super) fn dr_canvas(&mut self, ui: &mut Ui) -> bool {
        if !self.dr_is(self.active) {
            return false;
        }
        let Some(report) = open(|o| o.get(self.docs[self.active].index - DRC_DOC).cloned()) else { return false };
        let t = solidcraft_theme::Tokens::get();
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, t.file_background);
        let area = super::docking::uncovered().map(|f| f.intersect(full)).filter(|r| r.width() > 300.0 && r.height() > 200.0).unwrap_or(full).shrink(t.space_16);
        ui.allocate_rect(full, Sense::hover());
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        let warn = Color32::from_rgb(0xB5, 0x7F, 0x00);
        let pass = Color32::from_rgb(0x2E, 0x9E, 0x4F);
        let total = report.rows.len();
        let rules = full_summary(&report.rows, &report.evaluated);
        let mut jump = None;
        egui::ScrollArea::vertical().id_salt("drc-report").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(t.space_8, t.space_6);
            let w = ui.available_width();
            egui::Frame::NONE.fill(t.file_surface).stroke(egui::Stroke::new(1.0, t.file_border)).corner_radius(t.radius_md).inner_margin(t.space_16).show(ui, |ui| {
                ui.set_width(w - 2.0 * t.space_16 - 2.0);
                ui.label(RichText::new(if report.erc { "Electrical Rules Check Report" } else { "Design Rule Verification Report" }).size(t.font_heading).strong().color(t.text));
                ui.label(RichText::new(format!("{}  ·  {}  ·  {} rule{}", report.board_name, report.date, rules.len(), if rules.len() == 1 { "" } else { "s" })).size(t.font_small).color(t.text_dim));
                if total == 0 && !report.erc && rules.is_empty() {
                    ui.label(RichText::new("No rules were checked: every design rule is turned off, so nothing was verified").strong().color(t.error));
                } else if total == 0 {
                    ui.label(RichText::new(if report.erc { "ERC passed: 0 violations".to_string() } else { format!("DRC passed: {} rule(s) checked, 0 violations", rules.len()) }).strong().color(pass));
                } else {
                    ui.label(RichText::new(format!("{} finished: {total} violation(s) in {} rule(s)", if report.erc { "ERC" } else { "DRC" }, rules.len())).strong().color(t.error));
                }
            });
            ui.add_space(t.space_8);
            ui.label(RichText::new("Summary").strong().color(t.text));
            egui::Grid::new("drc-summary").striped(true).num_columns(3).min_col_width(120.0).spacing(vec2(24.0, 4.0)).show(ui, |ui| {
                for h in ["Rule", "Scope", "Violations"] {
                    ui.label(RichText::new(h).strong().color(t.text_dim));
                }
                ui.end_row();
                for (rule, n) in &rules {
                    ui.label(RichText::new(rule).color(t.text));
                    ui.label(RichText::new("Whole board").color(t.text_dim));
                    ui.label(RichText::new(n.to_string()).color(if *n == 0 { pass } else { t.error }));
                    ui.end_row();
                }
                ui.label(RichText::new("Total").strong().color(t.text));
                ui.label("");
                ui.label(RichText::new(total.to_string()).strong().color(if total == 0 { pass } else { t.error }));
                ui.end_row();
            });
            for (rule, n) in rules.iter().filter(|r| r.1 > 0) {
                ui.add_space(t.space_8);
                egui::CollapsingHeader::new(RichText::new(format!("{rule}  ({n})")).strong().color(t.text)).id_salt(("drc-rule", report.board, rule)).default_open(true).show(ui, |ui| {
                    for (i, row) in report.rows.iter().enumerate().filter(|(_, r)| &r.rule == rule) {
                        let at = format!("{:.3}, {:.3} mm", row.x as f64 / 1e6, row.y as f64 / 1e6);
                        let line = if row.objects.is_empty() { format!("{}   [{at}]", row.message) } else { format!("{}   [{}  at {at}]", row.message, row.objects) };
                        let colour = if row.warning { warn } else { t.text };
                        let resp = ui.selectable_label(false, RichText::new(line).color(colour)).on_hover_text(if report.erc { "Click to go to it on the sheet" } else { "Click to go to it on the board" });
                        if resp.clicked() {
                            jump = Some(i);
                        }
                    }
                });
            }
        });
        if let Some(i) = jump {
            self.dr_jump(report.board, &report.rows[i], report.erc);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::DocKind;

    #[test]
    fn running_the_check_opens_the_report_tab_with_pcb_drc_counts_and_a_click_selects_the_objects() {
        close_all();
        let mut s = Shell::new(&egui::Context::default(), None);
        let script: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/usb_led_board.json")).unwrap()).unwrap();
        // Up to the save: the rest writes the project and its outputs into the working folder.
        let end = script.iter().position(|c| c["command"] == "project.save").unwrap_or(script.len());
        s.session.run_script(&Value::Array(script[..end].to_vec())).unwrap();
        // Two tracks of different nets 0.1 mm apart: violations to list.
        s.session.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["30mm", "30mm"], ["35mm", "30mm"]], "width": "0.25mm", "net": "GND"})).unwrap();
        s.session.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["30mm", "30.35mm"], ["35mm", "30.35mm"]], "width": "0.25mm", "net": "VBUS"})).unwrap();
        s.rebuild_docs();
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("the board has a tab");
        let want = s.session.run("pcb.drc", json!({"board": 0})).unwrap();
        let n = want["count"].as_u64().unwrap() as usize;
        assert!(n > 0, "the fixture must have violations: {want}");
        s.dispatch("pcb.drc.run");
        let tab = s.docs.iter().position(|d| d.index >= DRC_DOC && d.index < DRC_DOC + 10).expect("a report tab opened");
        assert_eq!(s.active, tab, "the report is the active document");
        assert!(s.dr_is(tab) && s.docs[tab].name.starts_with("DRC Report"));
        let r = &reports()[0];
        assert_eq!(r.rows.len(), n, "the tab lists what pcb.drc found");
        assert_eq!(full_summary(&r.rows, &r.evaluated).iter().map(|x| x.1).sum::<usize>(), n);
        assert!(r.evaluated.len() >= 3, "the report lists every rule checked, clean ones too: {:?}", r.evaluated);
        // Running it again refreshes the one tab.
        s.dispatch("pcb.drc.run");
        assert_eq!(s.docs.iter().filter(|d| d.index >= DRC_DOC && d.index < DRC_DOC + 10).count(), 1);
        // Tools > Reset Error Markers clears the marks on the board; the report stays.
        assert!(s.drc.is_some(), "the run marked the board");
        s.dispatch("pcb.tools.reset_error_markers");
        assert!(s.drc.is_none() && s.dr_is(tab), "marks gone, report kept");
        // Clicking a violation goes to the board and selects what it names.
        let row = r.rows.iter().find(|x| !x.objs.is_empty()).expect("a violation names objects").clone();
        s.dr_jump(0, &row, false);
        assert!(s.docs[s.active].kind == DocKind::Pcb && !s.dr_is(s.active), "back on the board");
        assert!(!s.session.selection.is_empty(), "its objects are selected");
        // Closing the tab releases the report.
        let tab = s.docs.iter().position(|d| d.index >= DRC_DOC && d.index < DRC_DOC + 10).unwrap();
        s.active = tab;
        s.dt_command("window.close_document");
        assert!(reports().is_empty());
    }

    #[test]
    fn running_erc_opens_a_report_tab_with_named_objects_and_a_click_selects_them() {
        close_all();
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        s.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1"})).unwrap();
        s.session.run("sch.place.part", json!({"sheet": 0, "part": "CAP-0603", "at": ["1000mil", "2000mil"]})).unwrap();
        s.rebuild_docs();
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Schematic).expect("the sheet has a tab");
        let want = s.session.run("sch.erc", json!({})).unwrap();
        let n = want["count"].as_u64().unwrap() as usize;
        assert!(n > 0, "the fixture must have violations: {want}");
        assert!(want["violations"].as_array().unwrap().iter().all(|v| !v["objects"].as_array().unwrap().is_empty() || v["items"].as_array().unwrap().is_empty()), "every violation names its objects");
        let words = want["violations"].as_array().unwrap().iter().flat_map(|v| v["objects"].as_array().unwrap().iter().filter_map(|o| o.as_str())).collect::<Vec<_>>().join(" ");
        assert!(!words.contains("item "), "objects are named, not numbered: {words}");
        s.dispatch("sch.tools.erc");
        let tab = s.docs.iter().position(|d| d.index >= DRC_DOC && d.index < DRC_DOC + 10).expect("a report tab opened");
        assert_eq!(s.active, tab);
        assert!(s.docs[tab].name.starts_with("ERC Report"));
        let r = reports()[0].clone();
        assert!(r.erc && r.rows.len() == n, "the tab lists what sch.erc found");
        let row = r.rows.iter().find(|x| !x.objs.is_empty()).expect("a violation names objects").clone();
        s.dr_jump(0, &row, true);
        assert!(s.docs[s.active].kind == DocKind::Schematic, "back on the sheet");
        assert!(!s.session.selection.is_empty(), "its objects are selected");
    }
}
