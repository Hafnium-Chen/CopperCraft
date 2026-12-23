//! Manufacturer Part Search: look a part up at the JLC/LCSC catalogue, then put its MPN and LCSC
//! number on the selected component or make a part from the result. The download runs as a
//! background job so a slow network never freezes the app; the Manufacturer Part Search panel
//! and the "From supplier" section of the Components panel share this code and state.

use super::super::Shell;
use super::super::jobs::Job;
use coppercraft_engine::Sel;
use egui::{RichText, Ui};
use serde_json::{Value, json};

const LIMIT: usize = 25;

/// A catalogue download on its way.
pub(in crate::shell) type SupplierJob = Job<Result<(), String>>;

impl Shell {
    /// The placed component picked in the schematic, as (sheet, id).
    fn selected_component(&self) -> Option<(usize, u64)> {
        self.session.selection.iter().find_map(|s| match s {
            Sel::Sheet { sheet, id } => Some((*sheet, *id)),
            _ => None,
        })
    }

    /// Download a catalogue search into the supplier cache as a background job, so a slow
    /// network never freezes the window; [`Shell::supplier_found`] reads the answer.
    pub(in crate::shell) fn supplier_fetch(&self, ctx: &egui::Context, title: &str, query: &str, limit: usize) -> SupplierJob {
        let (dir, fixture, q) = (self.session.supplier_cache.clone(), self.session.supplier_fixture.clone(), query.to_string());
        Job::start(title, ctx, move |_| coppercraft_engine::commands::supplier::warm(dir, fixture, &q, limit))
    }

    /// The results of a finished [`Shell::supplier_fetch`], read from the cache by the command.
    pub(in crate::shell) fn supplier_found(&mut self, fetched: Result<Result<(), String>, String>, query: &str, limit: usize) -> Result<Value, String> {
        fetched.and_then(|r| r)?;
        self.session.run("part.search.supplier", json!({"query": query, "limit": limit, "cache_only": true})).map_err(|e| e.to_string())
    }

    /// Start a search in the background; [`Shell::supplier_poll`] picks up the answer.
    pub(in crate::shell) fn supplier_start(&mut self, ctx: &egui::Context, query: &str) {
        let q = query.trim().to_string();
        if q.is_empty() || self.pn.sup_job.is_some() {
            return;
        }
        self.pn.sup_pick = None;
        self.pn.sup_out = None;
        self.pn.sup_job = Some(self.supplier_fetch(ctx, &format!("Searching for {q}"), &q, LIMIT));
        self.pn.sup_asked = q;
    }

    /// Collect a finished background search (cheap; call every frame the panels draw).
    pub(in crate::shell) fn supplier_poll(&mut self) {
        let Some(done) = self.pn.sup_job.as_mut().and_then(Job::poll_done) else { return };
        self.pn.sup_job = None;
        let q = self.pn.sup_asked.clone();
        self.pn.sup_result = Some(self.supplier_found(done, &q, LIMIT));
    }

    /// Spinner while searching, else the results with their actions. `height` limits the list.
    pub(in crate::shell) fn supplier_results(&mut self, ui: &mut Ui, height: f32) {
        self.supplier_poll();
        if self.pn.sup_job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(format!("Searching for {}...", self.pn.sup_asked));
            });
            return;
        }
        let comp = self.selected_component();
        let mut run: Option<(&str, Value)> = None;
        let mut pick = None;
        match &self.pn.sup_result {
            None => drop(ui.weak("Type a manufacturer part number or a keyword and press Enter.")),
            Some(Err(e)) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
            Some(Ok(v)) => {
                let rows = v["results"].as_array().cloned().unwrap_or_default();
                ui.weak(format!("{} result(s), {}", rows.len(), v["source"].as_str().unwrap_or("")));
                egui::ScrollArea::vertical().id_salt("sup_rows").max_height(height).show(ui, |ui| {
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
                                Some(id) => drop(ui.colored_label(solidcraft_theme::Tokens::get().form_success, format!("in library: {id}"))),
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
                    let makes = r["in_library"].is_null() && r["can_create"].as_bool() == Some(true);
                    if makes && r["needs_pins"].as_bool() == Some(true) {
                        ui.weak("To create this part, paste its pin table from the datasheet: number, name, type.");
                        ui.add(egui::TextEdit::multiline(&mut self.pn.sup_pins).hint_text("1, GND, power_in\n2, VOUT, power_out").desired_rows(3).desired_width(f32::INFINITY));
                    }
                    let why = match (r["in_library"].is_null(), makes) {
                        (false, _) => "The library already has this part",
                        (true, false) => "No footprint generator fits this package; use New Part",
                        (true, true) => "Paste the pin table from the datasheet first",
                    };
                    ui.horizontal(|ui| {
                        let b = ui.add_enabled(comp.is_some(), egui::Button::new("Use for selected part"));
                        if b.on_hover_text("Set MPN, LCSC and Manufacturer on the selected schematic component").on_disabled_hover_text("Select a placed component in the schematic first").clicked() {
                            if let Some((sheet, id)) = comp {
                                run = Some(("part.supplier.attach", json!({"sheet": sheet, "id": id, "mpn": s("mpn"), "lcsc": s("lcsc"), "manufacturer": s("manufacturer"), "datasheet": s("datasheet")})));
                            }
                        }
                        let needs = r["needs_pins"].as_bool() == Some(true);
                        let can = makes && (!needs || !self.pn.sup_pins.trim().is_empty());
                        if ui.add_enabled(can, egui::Button::new("Create part")).on_hover_text("Generate symbol and footprint from the package; comes in Unverified").on_disabled_hover_text(why).clicked() {
                            let mut p = json!({"mpn": s("mpn"), "manufacturer": s("manufacturer"), "package": s("package"), "category": s("category"), "description": s("description"), "lcsc": s("lcsc"), "datasheet": s("datasheet")});
                            if needs {
                                p["pins_csv"] = json!(self.pn.sup_pins);
                            }
                            run = Some(("part.supplier.create", p));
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
            self.pn.sup_pins.clear();
        }
        if let Some((id, params)) = run {
            self.pn.sup_out = Some(self.session.run(id, params).map(|v| v.to_string()).map_err(|e| e.to_string()));
        }
        match &self.pn.sup_out {
            Some(Ok(t)) => drop(ui.weak(t)),
            Some(Err(e)) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
            None => {}
        }
    }

    pub(in crate::shell) fn pn_supplier(&mut self, ui: &mut Ui) {
        let mut search = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.sup_query).hint_text("MPN or keyword (AMS1117)").desired_width(ui.available_width() - 64.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(self.pn.sup_job.is_none(), egui::Button::new("Search")).on_hover_text("Search the JLC/LCSC catalogue. Only the search text is sent.").clicked() || enter {
                search = true;
            }
        });
        if search {
            let q = self.pn.sup_query.clone();
            self.supplier_start(ui.ctx(), &q);
        }
        let h = ui.available_height() - 90.0;
        self.supplier_results(ui, h);
    }
}
