//! The Components panel: search the library, preview a part's symbol and footprint, drag it onto
//! a sheet or double-click it to place, and the value a passive is placed with.

use super::super::{Shell, tools::Tool};
use super::libfilter::{folders, repeats_mpn};
use crate::view;
use coppercraft_model::geom::{Placement, Point, Rect as GRect};
use coppercraft_model::{pcb, sch};
use egui::{Color32, RichText, Sense, Ui, vec2};

/// The payload of a part dragged out of the Components panel.
#[derive(Clone)]
pub(in crate::shell) struct PartDrag(pub String);

/// The value a part is placed with when none is typed: its Value parameter (10k, 100n...).
fn default_value(part: &coppercraft_parts::Part) -> String {
    coppercraft_model::param(&part.params, "Value").unwrap_or_default().to_string()
}

/// Resistors, capacitors, inductors and ferrites: parts whose value is chosen when placing.
fn passive(prefix: &str) -> bool {
    coppercraft_parts::kind_of_prefix(prefix).passive
}

/// Verified, Reference-checked or Unverified, from the part's trust fields.
fn trust(part: &coppercraft_parts::Part) -> (&'static str, Color32, &'static str) {
    super::project::trust_badge(Some(if part.verified.is_some() {
        "yes"
    } else if !part.checked_against.is_empty() {
        "reference-checked"
    } else {
        ""
    }))
}

pub(super) fn symbol_extent(s: &sch::Symbol) -> GRect {
    let mut r = GRect::new(Point::default(), Point::default());
    for pin in s.pins.iter().filter(|p| !p.hidden && p.part <= 1) {
        r.add(pin.at);
        r.add(pin.hot());
    }
    for sh in &s.shapes {
        match sh {
            sch::Shape::Rect { a, b, .. } | sch::Shape::Line { a, b, .. } | sch::Shape::RoundRect { a, b, .. } => r = r.union(GRect::new(*a, *b)),
            sch::Shape::Polyline { points, .. } | sch::Shape::Polygon { points, .. } | sch::Shape::Bezier { points, .. } => r = r.union(points.iter().copied().collect()),
            sch::Shape::Arc { arc, .. } => r = r.union(arc.bbox()),
            sch::Shape::Ellipse { centre, radius, .. } => r = r.union(GRect::new(*centre - *radius, *centre + *radius)),
            // The preview leaves the designator and value texts out.
            sch::Shape::Text(_) => {}
        }
    }
    r.inflate(1_270_000)
}

pub(super) fn footprint_extent(f: &pcb::Footprint) -> GRect {
    let mut r = GRect::new(Point::default(), Point::default());
    for i in &f.items {
        match &i.kind {
            pcb::Kind::Pad(p) => r = r.union(GRect::new(p.at, p.at).inflate(p.size.x.max(p.size.y) / 2)),
            pcb::Kind::Track { a, b, .. } => {
                r.add(*a);
                r.add(*b);
            }
            pcb::Kind::Arc { arc, .. } => r = r.union(arc.bbox()),
            pcb::Kind::Fill { a, b, angle, .. } => r = r.union(coppercraft_model::outline::fill_ring(*a, *b, *angle).into_iter().collect()),
            pcb::Kind::Region { polygon, .. } => r = r.union(polygon.outline.iter().copied().collect()),
            _ => {}
        }
    }
    r.inflate(500_000)
}

/// A footprint drawn to fit a box of `size`, on the board colour, as the Components panel and
/// the Footprint Manager show one.
pub(in crate::shell) fn footprint_preview(ui: &mut Ui, fp: &pcb::Footprint, size: egui::Vec2) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_rgb(0x10, 0x14, 0x1c));
    view::footprint_ghost(&p, &fit(rect, footprint_extent(fp)), fp, &Placement::default(), "");
    r
}

/// A view transform that fits `ext` (nm) into `rect`.
fn fit(rect: egui::Rect, ext: GRect) -> view::Xf {
    let mil = |c: i64| c as f32 / view::NM_PER_MIL;
    let (w, h) = (mil(ext.width()).max(1.0), mil(ext.height()).max(1.0));
    let c = ext.centre();
    view::Xf { screen: rect.center(), centre: egui::pos2(mil(c.x), mil(c.y)), zoom: (rect.width() / w).min(rect.height() / h) * 0.9 }
}

impl Shell {
    /// The Components panel.
    pub(in crate::shell) fn pn_components(&mut self, ui: &mut Ui) {
        let mut ask_supplier = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.opts.search).hint_text("Search library; Enter also searches suppliers").desired_width(ui.available_width() - 70.0));
            // Focus the search when the panel comes into view (opened, or its tab picked), so
            // typing searches straight away. Not at startup, where keys belong to the canvas.
            let (seen, now) = (egui::Id::unique("components-search-seen"), ui.ctx().cumulative_frame_nr());
            let last = ui.data(|d| d.get_temp::<u64>(seen));
            if std::mem::take(&mut self.opts.search_focus) || last.map_or(now > 30, |l| now > l + 1) {
                r.request_focus();
            }
            ui.data_mut(|d| d.insert_temp(seen, now));
            ask_supplier = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(self.pn.sup_job.is_none(), egui::Button::new("Supplier")).on_hover_text("Also search the JLC/LCSC catalogue for this text (only the text is sent)").clicked() {
                ask_supplier = true;
            }
        });
        ui.menu_button("New Part", |ui| {
            for (label, id, hint) in [
                ("Draw it", "app.new.library.schematic_library", "A new part: place pins and a body, then draw its footprint"),
                ("From a pin table...", "design.make_part", "Paste the datasheet's pin table and pick a footprint"),
                ("Import KiCad Library...", "app.import.kicad_library", "Symbols and footprints from KiCad files"),
                ("Add Existing Library...", "app.library.add_existing", "A .cclib file on this computer"),
            ] {
                if ui.button(label).on_hover_text(hint).clicked() {
                    self.dispatch(id);
                    ui.close();
                }
            }
        });
        self.pn_filters(ui);
        if ask_supplier && !self.opts.search.trim().is_empty() {
            let q = self.opts.search.clone();
            self.pn.sup_query = q.clone();
            self.supplier_start(ui.ctx(), &q);
        }
        let placing = match &self.tool {
            Tool::PlacePart { part, .. } => Some(part.clone()),
            _ => None,
        };
        // The search runs when the text or the library changes, not every frame (the library can hold tens of thousands of parts).
        let lib = &self.session.library;
        let key = format!("{}\u{1}{:?}", self.opts.search, self.pn.lib_filter);
        if self.pn.lib_hits.as_ref().is_none_or(|(q, n, _)| *q != key || *n != lib.parts.len()) {
            self.pn.lib_hits = Some((key, lib.parts.len(), lib.hits_filtered(&self.opts.search, &self.pn.lib_filter)));
        }
        if self.pn.lib_dups.as_ref().is_none_or(|(n, _)| *n != lib.parts.len()) {
            self.pn.lib_dups = Some((lib.parts.len(), lib.duplicate_mpns()));
        }
        const SHOWN: usize = 300;
        let hits = self.pn.lib_hits.as_ref().map(|h| h.2.as_slice()).unwrap_or_default();
        let scope = self.pn.lib_scope.clone();
        let in_scope: Vec<usize> = hits.iter().copied().filter(|&i| scope.is_empty() || self.session.part_source(&lib.parts[i].id) == scope).collect();
        let total = in_scope.len();
        let found: Vec<coppercraft_parts::Part> = in_scope.iter().take(SHOWN).map(|&i| lib.parts[i].clone()).collect();
        // One unnamed folder holds the lot when the list is not in folders.
        let tree = self.pn.lib_tree;
        let first = found.first().map(|p| p.id.clone());
        let listed: std::collections::HashSet<String> = found.iter().map(|p| p.id.clone()).collect();
        let found = folders(found, |p| if tree { format!("{} / {}", self.session.part_source(&p.id), p.category()) } else { String::new() });
        let more = if total > SHOWN { format!(" Showing the first {SHOWN}; type more to narrow.") } else { String::new() };
        let mut sources: Vec<String> = vec!["Built-in".into(), "Project".into()];
        sources.extend(self.session.pinned.values().map(|(l, _)| l.clone()));
        sources.sort();
        sources.dedup();
        ui.horizontal(|ui| {
            ui.label("Library");
            egui::ComboBox::from_id_salt("lib_scope").selected_text(if scope.is_empty() { "All libraries" } else { scope.as_str() }).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.pn.lib_scope, String::new(), "All libraries");
                for s in &sources {
                    ui.selectable_value(&mut self.pn.lib_scope, s.clone(), s);
                }
            });
        });
        ui.weak(format!("{total} of {} parts.{more} Double-click or drag onto the sheet to place.", lib.parts.len()));
        if self.pn.lib_pick.as_ref().is_none_or(|id| !listed.contains(id)) {
            self.pn.lib_pick = first;
        }
        let (mut place, mut dragging, mut edit_fp, mut similar) = (None, None, None, None);
        let list_h = (ui.available_height() - 330.0).max(220.0);
        egui::ScrollArea::vertical().id_salt("lib_list").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            for (folder, parts) in &found {
                if tree {
                    // The arrow is painted: the font has no triangle glyph.
                    let open = if self.pn.lib_closed.contains(folder) { 0.0 } else { 1.0 };
                    let toggled = ui.horizontal(|ui| {
                        let arrow = ui.allocate_response(vec2(12.0, 12.0), Sense::click());
                        egui::collapsing_header::paint_default_icon(ui, open, &arrow);
                        ui.selectable_label(false, RichText::new(format!("{folder} ({})", parts.len())).strong()).clicked() || arrow.clicked()
                    });
                    if toggled.inner && !self.pn.lib_closed.remove(folder) {
                        self.pn.lib_closed.insert(folder.clone());
                    }
                    if self.pn.lib_closed.contains(folder) {
                        continue;
                    }
                }
                for part in parts {
                    let (badge, colour, why) = trust(part);
                    let on = self.pn.lib_pick.as_deref() == Some(part.id.as_str()) || placing.as_deref() == Some(part.id.as_str());
                    let r = ui
                        .horizontal(|ui| {
                            let r = ui.selectable_label(on, RichText::new(&part.id).strong());
                            let (dot, resp) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, colour);
                            resp.on_hover_text(format!("{badge}: {why}"));
                            // The tags keep the right edge, and a long footprint name is cut before them.
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(self.session.part_source(&part.id)).small().weak());
                                if self.pn.lib_dups.as_ref().is_some_and(|d| repeats_mpn(part, &d.1)) {
                                    ui.label(RichText::new("dup MPN").small().color(Color32::from_rgb(0xe0, 0x90, 0x30))).on_hover_text("Another part with a different id has this MPN");
                                }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    let name = egui::Label::new(RichText::new(&part.footprint.name).weak()).truncate().sense(Sense::click());
                                    if ui.add(name).on_hover_text("Double-click to edit this footprint").double_clicked() {
                                        edit_fp = Some(part.id.clone());
                                    }
                                });
                            });
                            r
                        })
                        .inner
                        .on_hover_text(&part.description);
                    ui.add(egui::Label::new(RichText::new(&part.description).small().weak()).truncate());
                    let r = r.interact(Sense::click_and_drag());
                    r.context_menu(|ui| {
                        if ui.button("Place").clicked() {
                            place = Some(part.id.clone());
                            ui.close();
                        }
                        if ui.button("Find Similar").on_hover_text("List the parts of the same kind in the same package").clicked() {
                            similar = Some(part.id.clone());
                            ui.close();
                        }
                    });
                    if r.clicked() || r.secondary_clicked() {
                        self.pn.lib_pick = Some(part.id.clone());
                    }
                    if r.double_clicked() {
                        place = Some(part.id.clone());
                    }
                    if r.drag_started() {
                        egui::DragAndDrop::set_payload(ui.ctx(), PartDrag(part.id.clone()));
                        place = Some(part.id.clone());
                    }
                    if r.dragged() {
                        dragging = Some(part.id.clone());
                    }
                }
            }
        });
        if let (Some(id), Some(at)) = (dragging, ui.ctx().pointer_latest_pos()) {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("part_drag")));
            p.text(at + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, format!("Place {id}"), egui::FontId::proportional(12.0), ui.visuals().strong_text_color());
        }
        if let Some(id) = similar {
            self.lib_find_similar(&id);
        }
        if let Some(id) = edit_fp {
            self.lib_edit_footprint(&id);
        } else if let Some(id) = place {
            ui.ctx().memory_mut(|memory| memory.stop_text_input());
            self.pn_place(id);
        }
        if self.pn.sup_job.is_some() || self.pn.sup_result.is_some() {
            ui.separator();
            egui::CollapsingHeader::new("From supplier").id_salt("lib_supplier").default_open(true).show(ui, |ui| self.supplier_results(ui, 220.0));
        }
        ui.separator();
        self.pn_libraries(ui);
        let Some(part) = self.pn.lib_pick.as_ref().and_then(|id| self.session.library.get(id)).cloned() else {
            ui.weak("No part matches. Try fewer words, or a value such as 10k.");
            return;
        };
        self.pn_part_details(ui, &part);
    }

    /// Narrow the list to parts of `id`'s kind in its package. The filters show why, and Clear undoes it.
    fn lib_find_similar(&mut self, id: &str) {
        let Some(part) = self.session.library.get(id) else { return };
        self.pn.lib_filter = coppercraft_parts::Filter { category: part.category().to_string(), package: part.footprint.name.clone(), ..Default::default() };
        self.pn.lib_scope.clear();
        self.opts.search.clear();
        self.pn.lib_pick = Some(id.to_string());
    }

    /// The Libraries section: pinned git libraries, with Add, Update (shows the change first, then Apply) and Remove.
    fn pn_libraries(&mut self, ui: &mut Ui) {
        let pins: Vec<coppercraft_model::LibraryPin> = self.session.project.libraries.iter().filter(|l| !l.url.is_empty()).cloned().collect();
        let head = format!("Libraries ({})", pins.len());
        let mut run: Option<(&str, serde_json::Value)> = None;
        let mut import: Option<&str> = None;
        egui::CollapsingHeader::new(head).id_salt("lib_libs").default_open(self.pn.lib_open).show(ui, |ui| {
            for l in &pins {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&l.name).strong());
                    ui.weak(&l.rev[..l.rev.len().min(8)]);
                    if ui.small_button("Update").on_hover_text("Fetch and show what changed; nothing moves until you Apply").clicked() {
                        run = Some(("library.update", serde_json::json!({"name": l.name})));
                    }
                    if ui.small_button("Apply").on_hover_text("Move the pin to the latest commit").clicked() {
                        run = Some(("library.update", serde_json::json!({"name": l.name, "apply": true})));
                    }
                    if ui.small_button("Commit").on_hover_text("Commit the parts you made or edited in this library, push them and move the pin").clicked() {
                        run = Some(("library.commit", serde_json::json!({"name": l.name})));
                    }
                    if ui.small_button("Remove").on_hover_text("Unpin; the parts the design uses stay in the project").clicked() {
                        run = Some(("library.remove", serde_json::json!({"name": l.name})));
                    }
                });
            }
            if pins.is_empty() {
                ui.weak("None. Add a git repository that holds a .cclib file.");
            }
            for (i, hint) in ["Name", "Git url or path", "File or folder in repo (parts.cclib, passives, .)"].into_iter().enumerate() {
                ui.add(egui::TextEdit::singleline(&mut self.pn.lib_form[i]).hint_text(hint).desired_width(f32::INFINITY));
            }
            if ui.button("Add Library").clicked() {
                let f = &self.pn.lib_form;
                run = Some(("library.add", serde_json::json!({"name": f[0], "url": f[1], "path": f[2]})));
            }
            ui.horizontal(|ui| {
                if ui.button("Import KiCad library...").on_hover_text("One symbol file (.kicad_sym) and footprint folders (.pretty) into the project's library, Unverified").clicked() {
                    import = Some("app.import.kicad_library");
                }
                if ui.button("KiCad folders...").on_hover_text("KiCad's whole symbols and footprints folders (about 18000 parts, takes half a minute)").clicked() {
                    import = Some("app.import.kicad_folders");
                }
            });
            match &self.pn.lib_out {
                Some(Ok(t)) => drop(ui.weak(t)),
                Some(Err(e)) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
                None => {}
            }
        });
        if let Some(c) = import {
            self.file_command(c);
        }
        if let Some((id, params)) = run {
            self.pn.lib_open = true;
            let r = self.session.run(id, params).map(|v| v.to_string()).map_err(|e| e.to_string());
            if r.is_ok() && id != "library.update" {
                self.pn.lib_form = Default::default();
            }
            self.pn.lib_out = Some(r);
        }
    }

    /// The highlighted part: its fields, trust, datasheet and symbol and footprint previews.
    fn pn_part_details(&mut self, ui: &mut Ui, part: &coppercraft_parts::Part) {
        let (badge, colour, why) = trust(part);
        egui::Grid::new("lib_details").num_columns(2).striped(true).show(ui, |ui| {
            let mut row = |k: &str, v: &str| {
                ui.label(k);
                ui.add(egui::Label::new(v).truncate());
                ui.end_row();
            };
            row("Part", &part.id);
            row("Designator", &format!("{}?", part.prefix));
            row("Value", &default_value(part));
            row("MPN", &part.mpn);
            row("Manufacturer", &part.manufacturer);
            row("Footprint", &part.footprint.name);
            row("Description", &part.description);
            ui.label("Status");
            ui.label(RichText::new(badge).color(colour).strong()).on_hover_text(why);
            ui.end_row();
            ui.label("Datasheet");
            if part.datasheet.is_empty() {
                ui.weak("none");
            } else {
                ui.hyperlink_to(if part.datasheet_rev.is_empty() { "Open".to_string() } else { format!("Open (rev {})", part.datasheet_rev) }, &part.datasheet).on_hover_text(&part.datasheet);
            }
            ui.end_row();
        });
        if ui.button("Edit Part").on_hover_text("Open its symbol and footprint in the part editor (a built-in part opens as an unverified copy)").clicked() {
            self.pe_open(serde_json::json!({"part": part.id}));
        }
        ui.add_space(4.0);
        let w = ui.available_width();
        let size = vec2(((w - 8.0) / 2.0).max(60.0), 120.0);
        let mut open = None;
        ui.horizontal(|ui| {
            for symbol in [true, false] {
                ui.vertical(|ui| {
                    ui.weak(if symbol { "Symbol" } else { "Footprint" });
                    let r = if symbol {
                        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                        let p = ui.painter_at(rect);
                        p.rect_filled(rect, 4.0, Color32::from_rgb(0xff, 0xfc, 0xf0));
                        view::symbol_ghost(&p, &fit(rect, symbol_extent(&part.symbol)), &part.symbol, &Placement::default(), false);
                        r
                    } else {
                        footprint_preview(ui, &part.footprint, size)
                    };
                    if r.on_hover_text(if symbol { "Double-click to edit the symbol" } else { "Double-click to edit the footprint" }).double_clicked() {
                        open = Some(symbol);
                    }
                });
            }
        });
        match open {
            Some(true) => self.pe_open(serde_json::json!({"part": part.id})),
            Some(false) => self.lib_edit_footprint(&part.id),
            None => {}
        }
    }

    /// Start placing `id`. The part is in hand, so Properties comes forward with its placement
    /// fields. Tab gives the Properties editor the keyboard while placement is paused.
    pub(in crate::shell) fn pn_place(&mut self, id: String) {
        self.pn.lib_pick = Some(id.clone());
        self.pick_part(id);
        self.pn_place_sync();
        if matches!(self.tool, Tool::PlacePart { .. }) {
            self.show_panel("view.panel.properties");
        }
    }

    /// Reset the value to the part's default when the part being placed changes. True for a passive.
    fn pn_place_sync(&mut self) -> bool {
        let Tool::PlacePart { part, .. } = &self.tool else { return false };
        let Some(lib) = self.session.library.get(part) else { return false };
        if self.pn.place_value.0 != lib.id {
            self.pn.place_value = (lib.id.clone(), default_value(lib));
            self.pn.place_des.clear();
        }
        passive(&lib.prefix)
    }

    /// The part being placed on a sheet as it will land, for the ghost under the cursor: the
    /// designator and value typed while placing (Tab), or `R?` and the library's value.
    pub(in crate::shell) fn pn_place_ghost(&self, part: &coppercraft_parts::Part, placement: Placement) -> Option<sch::Component> {
        let typed = self.pn.place_value.0 == part.id;
        let designator = self.preview_designator(part);
        let unit = coppercraft_engine::commands::next_unit(&self.session.project, part, &designator).ok()?;
        let value = Some(self.pn.place_value.1.trim()).filter(|v| typed && !v.is_empty()).map(str::to_string);
        let params = coppercraft_engine::commands::schematic_part_params(part, value, vec![], None, None);
        Some(sch::Component { designator, part: unit, part_count: part.unit_count(), placement, symbol: part.unit(unit), lib_ref: part.id.clone(), description: part.description.clone(), params, footprints: Some(part.footprint.name.clone()).filter(|f| !f.is_empty()).into_iter().collect(), unique_id: String::new(), shown: None, attrs: Default::default() })
    }

    fn preview_designator(&self, part: &coppercraft_parts::Part) -> String {
        let typed = self.pn.place_des.trim();
        if self.pn.place_value.0 == part.id && !typed.is_empty() {
            typed.to_string()
        } else {
            format!("{}?", part.prefix)
        }
    }

    /// The value the part being placed on a sheet gets (None keeps the library's).
    pub(in crate::shell) fn pn_place_value(&mut self) -> Option<String> {
        self.pn_place_sync();
        let v = self.pn.place_value.1.trim();
        (!v.is_empty()).then(|| v.to_string())
    }

    /// The designator the next part is placed with, if one was typed (Tab while placing).
    pub(in crate::shell) fn pn_place_designator(&mut self) -> Option<String> {
        self.pn_place_sync();
        let d = self.pn.place_des.trim();
        (!d.is_empty()).then(|| d.to_string())
    }

    /// A part went down with the typed designator: the next one counts up from it (R10, R11).
    /// A multi-unit part keeps it until every unit is down (U1A, U1B, then U2).
    pub(in crate::shell) fn pn_placed(&mut self) {
        let des = self.pn.place_des.trim().to_string();
        if let Tool::PlacePart { part, .. } = &self.tool
            && let Some(lib) = self.session.library.get(part)
            && lib.unit_count() > 1
            && !des.is_empty()
            && coppercraft_engine::commands::next_unit(&self.session.project, lib, &des).is_ok()
        {
            return;
        }
        self.pn.place_des = next_designator(&self.pn.place_des, crate::shell::prefs::auto_increment().0);
    }

    /// The unit of `part` the next click puts down (1 for an ordinary part), as sch.place.part picks it.
    pub(in crate::shell) fn pn_place_unit(&self, part: &str) -> u32 {
        let Some(lib) = self.session.library.get(part).filter(|l| l.unit_count() > 1) else { return 1 };
        let des = self.preview_designator(lib);
        coppercraft_engine::commands::next_unit(&self.session.project, lib, &des).unwrap_or(1)
    }

    /// Edit > Part Actions > Next Part / Previous Part changes the selected multi-unit component.
    pub(in crate::shell) fn part_action(&mut self, command: &str) -> bool {
        let which = match command {
            "edit.part_actions.next_part" => "next",
            "edit.part_actions.previous_part" => "previous",
            _ => return false,
        };
        let Some(si) = self.sheet_index() else { return false };
        let ids: Vec<u64> = self.session.selection.iter().filter_map(|s| match *s {
            coppercraft_engine::Sel::Sheet { sheet, id } if sheet == si => Some(id),
            _ => None,
        }).filter(|id| self.session.project.sheets[si].items.iter().any(|it| it.id.0 == *id && matches!(&it.kind, sch::Kind::Component(c) if c.part_count > 1))).collect();
        let [id] = ids.as_slice() else {
            self.messages.push("Part Actions: select one multi-unit component on this sheet (such as U1A of a dual op-amp)".into());
            return true;
        };
        self.engine("sch.part.switch", serde_json::json!({"sheet": si, "id": id, "unit": which}));
        true
    }

    /// Properties while placing a part on a sheet: the part, its designator, value and rotation.
    pub(in crate::shell) fn pn_place_props(&mut self, ui: &mut Ui) -> bool {
        if self.sheet_index().is_none() {
            return false;
        }
        let Tool::PlacePart { part, rotation } = &self.tool else { return false };
        let (part, rotation) = (part.clone(), *rotation);
        let is_passive = self.pn_place_sync();
        let prefix = self.session.library.get(&part).map(|p| format!("{}?", p.prefix)).unwrap_or_default();
        // Tab gives the paused placement's designator the keyboard.
        let focus = std::mem::take(&mut self.opts.focus);
        ui.strong("Place Part");
        let units = self.session.library.get(&part).map(|l| l.unit_count()).unwrap_or(1);
        let unit = self.pn_place_unit(&part);
        egui::Grid::new("place_props").num_columns(2).show(ui, |ui| {
            ui.label("Part");
            ui.label(&part);
            ui.end_row();
            if units > 1 {
                ui.label("Unit");
                ui.label(format!("{} of {units} (each click places the next)", (b'A' + (unit.clamp(1, 26) - 1) as u8) as char));
                ui.end_row();
            }
            ui.label("Designator");
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.place_des).desired_width(120.0).hint_text(prefix));
            if focus && self.opts.paused {
                r.request_focus();
            }
            ui.end_row();
            ui.label("Value");
            ui.add(egui::TextEdit::singleline(&mut self.pn.place_value.1).desired_width(120.0).hint_text(if is_passive { "10k, 100n, 4.7u" } else { "" }));
            ui.end_row();
            ui.label("Rotation");
            ui.label(format!("{rotation:.0} (Space)"));
            ui.end_row();
            let (mx, my) = self.opts.mirror;
            ui.label("Mirror");
            ui.label(match (mx, my) { (false, false) => "None (X, Y)".to_string(), (true, false) => "X (X, Y)".into(), (false, true) => "Y (X, Y)".into(), _ => "X and Y (X, Y)".into() });
            ui.end_row();
        });
        ui.weak("Click the sheet to place. Press Tab to edit placement properties.");
        true
    }
}

/// The designator after `d`, `step` further on (Preferences, Auto-Increment, Primary): R10 to R11.
/// One with no number stays as it is.
fn next_designator(d: &str, step: i64) -> String {
    if d.ends_with(|c: char| c.is_ascii_digit()) { crate::shell::sch_tools::next_name_by(d, step) } else { d.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passives_default_to_their_library_value_and_previews_have_size() {
        let lib = coppercraft_parts::Library::default();
        let r = lib.get("RES-0603").unwrap();
        assert_eq!(default_value(r), "10k");
        assert!(passive(&r.prefix));
        assert_eq!(trust(r).0, if r.verified.is_some() { "Verified" } else if r.checked_against.is_empty() { "Unverified" } else { "Reference-checked" });
        assert!(symbol_extent(&r.symbol).width() > 0 && footprint_extent(&r.footprint).width() > 1_000_000);
    }

    #[test]
    fn a_preview_fits_round_and_curved_shapes_not_only_boxes() {
        use coppercraft_model::geom::{Arc, pt};
        let has = |shape: sch::Shape, x: i64| {
            let e = symbol_extent(&sch::Symbol { shapes: vec![shape], ..Default::default() });
            assert!(e.max.x >= x, "{} does not reach {x}", e.max.x);
        };
        const X: i64 = 9_000_000;
        has(sch::Shape::Ellipse { centre: pt(0, 0), radius: pt(X, X), width: 0, filled: false }, X);
        has(sch::Shape::Arc { arc: Arc::from_angles(pt(0, 0), X, 0.0, 360.0), width: 0 }, X);
        has(sch::Shape::Polygon { points: vec![pt(0, 0), pt(X, 0), pt(0, X)], width: 0, filled: true }, X);
        let region = pcb::Kind::Arc { layer: pcb::Layer::TopOverlay, arc: Arc::from_angles(pt(0, 0), X, 0.0, 360.0), width: 0 };
        let f = pcb::Footprint { items: vec![pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind: region }], ..Default::default() };
        assert!(footprint_extent(&f).max.x >= X);
    }

    #[test]
    fn space_rotates_a_passive_started_from_the_components_panel() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == crate::shell::DocKind::Schematic).unwrap();
        shell.set_keymap(crate::shell::presets::builtin(crate::shell::presets::Preset::Altium));
        shell.pn_place("RES-0603".into());
        ctx.run_ui(Default::default(), |ui| { shell.pn_place_props(ui); }).drop_without_applying_deltas();

        let event = egui::Event::Key { key: egui::Key::Space, physical_key: Some(egui::Key::Space),
            pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        ctx.run_ui(egui::RawInput { events: vec![event], ..Default::default() }, |ui| {
            shell.handle_keys(ui.ctx());
        }).drop_without_applying_deltas();
        assert!(matches!(shell.tool, Tool::PlacePart { rotation, .. } if rotation == 90.0));
        shell.tool_click(coppercraft_model::geom::pt(50_800_000, 50_800_000), crate::shell::tools::Click::Left, 100_000);
        let placed = shell.session.project.sch_components().last().unwrap().1;
        assert_eq!(placed.placement.rotation, 90.0);
    }

    #[test]
    fn a_dual_op_amp_places_its_units_under_one_designator_then_counts_up() {
        use crate::shell::tools::Click;
        use coppercraft_model::geom::pt;
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).expect("the new project has a sheet");
        let si = s.sheet_index().unwrap();
        s.pn_place("OPAMP-DUAL-SOIC8".into());
        s.pn.place_des = "U1".into();
        assert_eq!(s.pn_place_unit("OPAMP-DUAL-SOIC8"), 1);
        let g = 2_540_000;
        for (i, want) in [(0, "U1A"), (1, "U1B"), (2, "U2A")] {
            s.tool_click(pt((10 + 20 * i) * g, 10 * g), Click::Left, 100_000);
            let last = s.session.project.sheets[si].items.iter().rev().find_map(|it| match &it.kind { sch::Kind::Component(c) => Some(sch::part_designator(c)), _ => None }).unwrap();
            assert_eq!(last, want);
        }
        assert_eq!(s.pn.place_des, "U2", "U2 has a unit left");
        assert_eq!(s.pn_place_unit("OPAMP-DUAL-SOIC8"), 2, "the ghost shows unit B next");
        // Part Actions on the selection: U1A shows unit B and U1B takes A.
        let u1a = s.session.project.sheets[si].items.iter().find(|it| matches!(&it.kind, sch::Kind::Component(c) if sch::part_designator(c) == "U1A")).unwrap().id.0;
        s.tool = Tool::Select;
        s.session.selection = vec![coppercraft_engine::Sel::Sheet { sheet: si, id: u1a }];
        assert!(s.part_action("edit.part_actions.next_part"));
        let now = s.session.project.sheets[si].items.iter().find(|it| it.id.0 == u1a).and_then(|it| match &it.kind { sch::Kind::Component(c) => Some(sch::part_designator(c)), _ => None }).unwrap();
        assert_eq!(now, "U1B");
    }

    #[test]
    fn place_part_puts_the_keyboard_in_the_components_search() {
        // The panel is already on screen (the default layout), so only P,P's request focuses it.
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).expect("the new project has a sheet");
        let frame = |s: &mut Shell| {
            let mut focused = false;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                s.pn_components(ui);
                focused = ui.ctx().memory(|m| m.focused().is_some());
            })
            .textures_delta
            .clear();
            focused
        };
        for _ in 0..40 {
            frame(&mut s);
        }
        assert!(!frame(&mut s), "nothing takes the keyboard by itself");
        s.dispatch("sch.place.part");
        assert!(matches!(s.tool, Tool::Select));
        frame(&mut s);
        assert!(frame(&mut s), "the search has the keyboard after P,P");
    }

    #[test]
    fn tab_pauses_placing_and_the_typed_designator_counts_up() {
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).expect("the new project has a sheet");
        let props = |s: &mut Shell, events: Vec<egui::Event>| {
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                s.pn_place_props(ui);
            })
            .textures_delta
            .clear();
        };
        // Tab with no tool does nothing.
        s.key_command("edit.properties");
        assert!(!s.opts.paused);
        s.pick_part("RES-0603".into());
        // The part under the cursor shows the designator and value it will land with.
        let ghost = |s: &Shell| {
            let c = s.pn_place_ghost(s.session.library.get("RES-0603").unwrap(), Default::default()).unwrap();
            let (d, v) = sch::component_labels(&c);
            (d.text, v.map(|v| v.text).unwrap_or_default())
        };
        assert_eq!(ghost(&s), ("R?".to_string(), "10k".to_string()));
        s.key_command("edit.properties");
        assert!(s.opts.paused, "Tab pauses the placing tool");
        props(&mut s, vec![]);
        props(&mut s, vec![egui::Event::Text("R10".into())]);
        assert_eq!(s.pn.place_des, "R10", "the designator field has the keyboard");
        let mm = |m: i64| coppercraft_model::geom::pt(m * 1_000_000, 50_000_000);
        let tol = 250_000;
        // The first click on the canvas carries on without placing; then R10 and R11 go down.
        s.tool_click(mm(20), crate::shell::tools::Click::Left, tol);
        assert!(!s.opts.paused);
        let des = |s: &Shell| s.session.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.designator.clone()) } else { None }).collect::<Vec<_>>();
        let before = des(&s).len();
        s.tool_click(mm(20), crate::shell::tools::Click::Left, tol);
        s.tool_click(mm(40), crate::shell::tools::Click::Left, tol);
        let d = des(&s);
        assert_eq!(d.len(), before + 2);
        assert!(d.contains(&"R10".to_string()) && d.contains(&"R11".to_string()), "{d:?}");
        assert_eq!(ghost(&s).0, "R12", "the next one is shown before it goes down");
        assert_eq!(next_designator("C9", 1), "C10");
        assert_eq!(next_designator("C9", 10), "C19", "the Primary increment");
        assert_eq!(next_designator("C9", -2), "C7");
        assert_eq!((next_designator("R?", 1), next_designator("", 1)), ("R?".into(), String::new()));
    }

    #[test]
    fn second_unit_preview_matches_placed_unit_and_library_comment() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).unwrap();
        let mut part = s.session.library.get("OPAMP-DUAL-SOIC8").unwrap().clone();
        part.id = "PREVIEW-DUAL".into();
        part.params.retain(|p| !p.name.eq_ignore_ascii_case("Comment"));
        part.params.push(coppercraft_model::Param { name: "Comment".into(), value: "=RefNote".into() });
        part.params.push(coppercraft_model::Param { name: "RefNote".into(), value: "Low noise input".into() });
        s.session.library.add([part.clone()]);
        s.pn_place(part.id.clone());
        s.pn.place_des = "U1".into();
        let mm = |m: i64| coppercraft_model::geom::pt(m * 1_000_000, 50_000_000);
        s.tool_click(mm(30), crate::shell::tools::Click::Left, 250_000);
        let ghost = s.pn_place_ghost(&part, Placement { at: mm(50), ..Default::default() }).unwrap();
        assert_eq!(ghost.part, 2);
        assert_eq!(coppercraft_model::params::comment(&ghost).as_deref(), Some("Low noise input"));
        assert_eq!(s.pn_place_unit(&part.id), 2);
        s.pn.place_value.0 = "RES-0603".into();
        assert_eq!(s.pn_place_unit(&part.id), 1, "dragging a different part must ignore the old designator");
        s.pn.place_value.0 = part.id.clone();
        s.tool_click(mm(50), crate::shell::tools::Click::Left, 250_000);
        let placed = s.session.project.sch_components().last().unwrap().1;
        assert_eq!((placed.part, &placed.symbol), (ghost.part, &ghost.symbol));
        assert_eq!(coppercraft_model::params::comment(placed), coppercraft_model::params::comment(&ghost));

        let sheet = s.sheet_index().unwrap();
        s.session.selection = s.session.project.sheets[sheet].items.iter().filter_map(|item| {
            matches!(&item.kind, sch::Kind::Component(_)).then_some(coppercraft_engine::Sel::Sheet { sheet, id: item.id.0 })
        }).collect();
        assert_eq!(s.session.selection.len(), 2);
        let edits = s.session.edits;
        assert!(s.part_action("edit.part_actions.next_part"));
        assert_eq!(s.session.edits, edits, "a two-unit selection must not swap twice");
    }
}

#[cfg(test)]
mod similar_tests {
    use super::super::super::Shell;

    #[test]
    fn find_similar_keeps_the_kind_and_package() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.opts.search = "10k".into();
        s.lib_find_similar("RES-0603");
        let lib = &s.session.library;
        let hits = lib.hits_filtered(&s.opts.search, &s.pn.lib_filter);
        assert!(hits.iter().any(|&i| lib.parts[i].id == "RES-0603"));
        assert!(hits.len() < lib.parts.len());
        let want = lib.get("RES-0603").unwrap();
        assert!(hits.iter().all(|&i| lib.parts[i].category() == want.category() && lib.parts[i].footprint.name.contains(&want.footprint.name)));
    }
}
