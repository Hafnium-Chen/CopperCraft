//! SCH Filter: select, zoom to and mask schematic objects a query matches (`sch.select.query`).

use crate::shell::Shell;
use crate::view;
use coppercraft_model::geom::Rect as GRect;
use egui::Ui;
use serde_json::json;

const EXAMPLES: &[&str] = &["IsComponent and Comment = '10k'", "IsNetLabel", "IsPowerPort", "Net = 'GND'", "IsWire", "Designator Like 'U*'", "IsPort"];

impl Shell {
    pub(super) fn pn_sch_filter(&mut self, ui: &mut Ui) {
        let Some(si) = self.pn_sheet() else {
            ui.weak("Open a schematic document");
            return;
        };
        let opts = self.pn.sch_opts.get_or_insert([true, true, true, false]);
        let history = &self.pn.sch_history;
        let act = super::query::query_box(ui, &mut self.pn.sch_query, "Select schematic objects with a query.", "IsComponent and Comment = '10k'", EXAMPLES, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (o, (name, tip)) in opts.iter_mut().zip([
                    ("Select", "Make the matches the selection"),
                    ("Zoom", "Zoom to the matches"),
                    ("Mask", "Fade everything that does not match (Clear lifts it)"),
                    ("All sheets", "Search every sheet, not only this one"),
                ]) {
                    ui.checkbox(o, name).on_hover_text(tip);
                }
            });
        }, |ui, q| {
            let mut pick = false;
            if !history.is_empty() {
                egui::ComboBox::from_id_salt("sch_filter_history").selected_text("History").show_ui(ui, |ui| {
                    for h in history.iter().rev() {
                        if ui.selectable_label(false, h).clicked() {
                            *q = h.clone();
                            pick = true;
                        }
                    }
                });
            }
            pick
        });
        if act == super::query::Act::Clear {
            self.pn.sch_query_out = None;
            self.pn.sch_mask = None;
            self.pn_select(vec![]);
        }
        if std::mem::take(&mut self.pn.sch_query_go) || act == super::query::Act::Apply {
            self.sch_filter_apply(si);
        }
        super::query::query_result(ui, &self.pn.sch_query_out, |ui, v| {
            let n = v["count"].as_u64().unwrap_or(0);
            ui.label(if n == 1 { "1 object matches".into() } else { format!("{n} objects match") });
        });
    }

    /// Run the SCH Filter query on sheet `si` (or all sheets) and select, zoom and mask as ticked.
    fn sch_filter_apply(&mut self, si: usize) {
        let [select, zoom, mask, all] = self.pn.sch_opts.unwrap_or([true, true, true, false]);
        let q = self.pn.sch_query.trim().to_string();
        let mut p = json!({"query": q, "select": select});
        if !all {
            p["sheet"] = json!(si);
        }
        let out = self.session.run("sch.select.query", p).map_err(|e| e.to_string());
        if out.is_ok() && !q.is_empty() {
            self.pn.sch_history.retain(|h| *h != q);
            self.pn.sch_history.push(q);
            if self.pn.sch_history.len() > 20 {
                self.pn.sch_history.remove(0);
            }
        }
        let here: Vec<u64> = out.as_ref().ok().and_then(|v| v["items"].as_array()).into_iter().flatten()
            .filter(|i| i["sheet"].as_u64() == Some(si as u64)).filter_map(|i| i["id"].as_u64()).collect();
        self.pn.sch_mask = (mask && out.is_ok()).then(|| (si, here.clone()));
        if zoom && let Some(sheet) = self.session.project.sheets.get(si) {
            let r = sheet.items.iter().filter(|i| here.contains(&i.id.0)).map(|i| view::sheet_item_box(i)).reduce(GRect::union);
            if let Some(r) = r {
                self.pn_zoom_to(r);
            }
        }
        self.pn.sch_query_out = Some(out);
    }
}
