//! The Manufacturer Part Search panel: look a part up at the JLC/LCSC catalogue, then put its
//! MPN and LCSC number on the selected component or make a part from the result.

use super::super::Shell;
use cf_engine::Sel;
use egui::{Color32, RichText, Ui};
use serde_json::{Value, json};

impl Shell {
    /// The placed component picked in the schematic, as (sheet, id).
    fn selected_component(&self) -> Option<(usize, u64)> {
        self.session.selection.iter().find_map(|s| match s {
            Sel::Sheet { sheet, id } => Some((*sheet, *id)),
            _ => None,
        })
    }

    pub(in crate::shell) fn pn_supplier(&mut self, ui: &mut Ui) {
        let mut search = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.sup_query).hint_text("MPN or keyword (AMS1117)").desired_width(ui.available_width() - 64.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Search").on_hover_text("Search the JLC/LCSC catalogue. Only the search text is sent.").clicked() || enter {
                search = true;
            }
        });
        if search && !self.pn.sup_query.trim().is_empty() {
            let q = self.pn.sup_query.trim().to_string();
            self.pn.sup_pick = None;
            self.pn.sup_result = Some(self.session.run("part.search.supplier", json!({"query": q, "limit": 25})).map_err(|e| e.to_string()));
        }
        let comp = self.selected_component();
        let mut run: Option<(&str, Value)> = None;
        let mut pick = None;
        match &self.pn.sup_result {
            None => drop(ui.weak("Type a manufacturer part number or a keyword and press Enter.")),
            Some(Err(e)) => drop(ui.colored_label(Color32::LIGHT_RED, e)),
            Some(Ok(v)) => {
                let rows = v["results"].as_array().cloned().unwrap_or_default();
                ui.weak(format!("{} result(s), {}", rows.len(), v["source"].as_str().unwrap_or("")));
                egui::ScrollArea::vertical().id_salt("sup_rows").max_height(ui.available_height() - 90.0).show(ui, |ui| {
                    for (i, r) in rows.iter().enumerate() {
                        let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                        let price = r["prices"][0]["usd"].as_f64().map(|p| format!("  ${p:.4}")).unwrap_or_default();
                        let head = format!("{}  {}  {}{}", s("mpn"), s("lcsc"), s("package"), price);
                        if ui.selectable_label(self.pn.sup_pick == Some(i), RichText::new(head).strong()).clicked() {
                            pick = Some(i);
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!("{}  stock {}  {}", s("manufacturer"), r["stock"], s("library")));
                            match r["in_library"].as_str() {
                                Some(id) => drop(ui.colored_label(Color32::LIGHT_GREEN, format!("in library: {id}"))),
                                None if r["can_create"].as_bool() == Some(true) => drop(ui.weak("can create part")),
                                None => drop(ui.weak("no generator for this package")),
                            }
                        });
                        ui.weak(s("description"));
                        ui.separator();
                    }
                });
                if let Some(r) = self.pn.sup_pick.and_then(|i| rows.get(i)) {
                    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                    ui.horizontal(|ui| {
                        let b = ui.add_enabled(comp.is_some(), egui::Button::new("Use for selected part"));
                        if b.on_hover_text("Set MPN, LCSC and Manufacturer on the selected schematic component").on_disabled_hover_text("Select a placed component in the schematic first").clicked() {
                            if let Some((sheet, id)) = comp {
                                run = Some(("part.supplier.attach", json!({"sheet": sheet, "id": id, "mpn": s("mpn"), "lcsc": s("lcsc"), "manufacturer": s("manufacturer"), "datasheet": s("datasheet")})));
                            }
                        }
                        let can = r["in_library"].is_null() && r["can_create"].as_bool() == Some(true);
                        if ui.add_enabled(can, egui::Button::new("Create part")).on_hover_text("Generate symbol and footprint from the package; comes in Unverified").clicked() {
                            run = Some(("part.supplier.create", json!({"mpn": s("mpn"), "manufacturer": s("manufacturer"), "package": s("package"), "category": s("category"), "description": s("description"), "lcsc": s("lcsc"), "datasheet": s("datasheet")})));
                        }
                    });
                    if let Some(u) = r["datasheet"].as_str().filter(|u| !u.is_empty()) {
                        ui.hyperlink_to("Datasheet", u);
                    }
                }
            }
        }
        if let Some(i) = pick {
            self.pn.sup_pick = Some(i);
        }
        if let Some((id, params)) = run {
            self.pn.sup_out = Some(self.session.run(id, params).map(|v| v.to_string()).map_err(|e| e.to_string()));
        }
        match &self.pn.sup_out {
            Some(Ok(t)) => drop(ui.weak(t)),
            Some(Err(e)) => drop(ui.colored_label(Color32::LIGHT_RED, e)),
            None => {}
        }
    }
}
