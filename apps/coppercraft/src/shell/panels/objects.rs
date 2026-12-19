//! Properties of one track, arc, via or pad; the Bill of Materials panel with its pick-and-place
//! tab; and the Find Similar Objects window (Shift+F). Every edit runs pcb.items.set,
//! sch.set_param or edit.find_similar.

use super::{cell, len_text};
use crate::shell::{DocKind, Shell, tools};
use cf_engine::Sel;
use cf_model::geom::Coord;
use cf_model::pcb;
use egui::{Ui, vec2};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// The open Find Similar Objects window.
pub struct Similar {
    item: Sel,
    props: Map<String, Value>,
    same: BTreeSet<String>,
    count: usize,
}

/// Property order and labels in the Find Similar window.
const PROPS: &[(&str, &str)] = &[
    ("kind", "Object Kind"),
    ("net", "Net"),
    ("layer", "Layer"),
    ("width", "Width"),
    ("diameter", "Via Diameter"),
    ("hole", "Hole Size"),
    ("size", "Pad Size"),
    ("footprint", "Footprint"),
    ("comment", "Comment"),
    ("side", "Side"),
    ("lib_ref", "Library Reference"),
    ("value", "Value"),
    ("text", "Text"),
];

impl Shell {
    /// Properties of one free track, arc, via or pad, editable. False when the selection is not one.
    pub(in crate::shell) fn pn_object_props(&mut self, ui: &mut Ui) -> bool {
        if self.pe_props(ui) || self.pn_place_props(ui) {
            return true;
        }
        if self.tool != tools::Tool::Select {
            return false;
        }
        let [Sel::Board { board, id }] = self.session.selection.as_slice() else { return false };
        let (board, id) = (*board, *id);
        let Some(b) = self.session.project.boards.get(board) else { return false };
        let Some(item) = b.items.iter().find(|i| i.id.0 == id) else { return false };
        let mm = self.units_mm;
        let len = |c: Coord| len_text(c, mm);
        let net = match &item.kind {
            pcb::Kind::Pad(p) => p.net.or(item.net),
            _ => item.net,
        };
        let now_net = net.and_then(|n| b.net_name(n)).map(str::to_string);
        let nets: Vec<String> = b.nets.iter().map(|n| n.name.clone()).collect();
        let copper: Vec<(pcb::Layer, &str)> = self.layers.iter().filter(|l| matches!(l.id, pcb::Layer::Copper(_))).map(|l| (l.id, l.name)).collect();
        let layer_name = |l: pcb::Layer| self.layers.iter().find(|x| x.id == l).map_or(format!("{l:?}"), |x| x.name.to_string());
        // (title, editable length fields, the layer when it can change, read-only rows)
        type Rows<'a> = (&'a str, Vec<(&'a str, &'a str, String)>, Option<pcb::Layer>, Vec<(&'a str, String)>);
        let (title, fields, layer, info): Rows = match &item.kind {
            pcb::Kind::Track { layer, a, b: e, width } => ("Track", vec![("Width", "width", len(*width))], Some(*layer), vec![("Length", len(a.distance(*e) as Coord))]),
            pcb::Kind::Arc { layer, width, .. } => ("Arc", vec![("Width", "width", len(*width))], Some(*layer), vec![]),
            pcb::Kind::Via(v) => ("Via", vec![("Diameter", "diameter", len(v.diameter)), ("Hole Size", "hole", len(v.hole))], None, vec![("Layers", format!("{} to {}", layer_name(v.from), layer_name(v.to)))]),
            pcb::Kind::Pad(p) => (
                "Pad",
                vec![("Size X", "size_x", len(p.size.x)), ("Size Y", "size_y", len(p.size.y))],
                None,
                vec![("Designator", p.name.clone()), ("Layer", layer_name(p.layer)), ("Hole Size", p.hole.as_ref().map_or("None".into(), |h| len(h.diameter)))],
            ),
            _ => return false,
        };
        let pad_size = match &item.kind {
            pcb::Kind::Pad(p) => Some((p.size.x, p.size.y)),
            _ => None,
        };
        let mut set: Option<Value> = None;
        ui.strong(title);
        let cells = &mut self.pn.cells;
        egui::Grid::new("pn_object").num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            ui.label("Net");
            egui::ComboBox::from_id_salt("pn_object_net").selected_text(now_net.as_deref().unwrap_or("No Net")).show_ui(ui, |ui| {
                if ui.selectable_label(now_net.is_none(), "No Net").clicked() {
                    set = Some(json!({"net": null}));
                }
                for n in &nets {
                    if ui.selectable_label(now_net.as_ref() == Some(n), n).clicked() {
                        set = Some(json!({"net": n}));
                    }
                }
            });
            ui.end_row();
            if let Some(l) = layer {
                ui.label("Layer");
                egui::ComboBox::from_id_salt("pn_object_layer").selected_text(layer_name(l)).show_ui(ui, |ui| {
                    for (id, name) in &copper {
                        if ui.selectable_label(*id == l, *name).clicked()
                            && *id != l
                            && let pcb::Layer::Copper(n) = id
                        {
                            set = Some(json!({"layer": n}));
                        }
                    }
                });
                ui.end_row();
            }
            for (label, key, now) in &fields {
                ui.label(*label);
                if let Some(t) = cell(ui, cells, format!("obj:{id}:{key}"), now, 150.0) {
                    set = Some(json!({ *key: t }));
                }
                ui.end_row();
            }
            for (label, v) in &info {
                ui.label(*label);
                ui.label(v);
                ui.end_row();
            }
        });
        if ui.small_button("Find Similar...").on_hover_text("Shift+F: select every object like this one").clicked() {
            self.pn_find_similar();
        }
        ui.add_space(8.0);
        let Some(mut p) = set else { return true };
        // Typed lengths: a bare number is in the current units.
        for key in ["width", "diameter", "hole", "size_x", "size_y"] {
            if let Some(t) = p.get(key).and_then(Value::as_str).map(str::to_string) {
                match self.pn_parse(&t) {
                    Some(nm) => p[key] = json!(nm),
                    None => {
                        self.messages.push(format!("`{t}` is not a length (try 0.3 or \"12mil\")"));
                        return true;
                    }
                }
            }
        }
        if let (Some((x, y)), Some(m)) = (pad_size, p.as_object_mut())
            && (m.contains_key("size_x") || m.contains_key("size_y"))
        {
            let x = m.remove("size_x").unwrap_or(json!(x));
            let y = m.remove("size_y").unwrap_or(json!(y));
            m.insert("size".into(), json!([x, y]));
        }
        p["items"] = json!([{"in": "board", "board": board, "id": id}]);
        self.engine("pcb.items.set", p);
        true
    }

    /// Menu commands the panels carry out. True when `command` was one.
    pub(in crate::shell) fn pn_command(&mut self, command: &str) -> bool {
        match command {
            "reports.bill_of_materials" | "reports.simple_bom" => self.show_panel("view.panel.bill_of_materials"),
            "pcb.view.single_layer_mode" => {
                self.pn.show.single = !self.pn.show.single;
                self.messages.push(format!("Single layer mode {}", if self.pn.show.single { "on (Shift+S again to leave)" } else { "off" }));
            }
            "edit.find_similar" => self.pn_find_similar(),
            _ => return false,
        }
        true
    }

    /// Open Find Similar Objects for the one selected object.
    fn pn_find_similar(&mut self) {
        let same = ["kind"];
        match self.session.run("edit.find_similar", json!({"same": same, "select": false})) {
            Ok(v) => {
                let item = self.session.selection.first().copied();
                let props = v["props"].as_object().cloned().unwrap_or_default();
                if let Some(item) = item {
                    self.pn.similar = Some(Similar { item, props, same: same.iter().map(|s| s.to_string()).collect(), count: v["count"].as_u64().unwrap_or(0) as usize });
                }
            }
            Err(e) => self.messages.push(format!("Find Similar Objects: {e}")),
        }
    }

    /// The Find Similar Objects window, when open (once a frame).
    pub(in crate::shell) fn pn_similar_window(&mut self, ctx: &egui::Context) {
        if self.dev.frame == 6 {
            for c in std::mem::take(&mut self.pn.later) {
                self.dispatch(&c);
            }
        }
        let Some(sim) = &mut self.pn.similar else { return };
        let mm = self.units_mm;
        let (mut open, mut changed, mut select, mut apply) = (true, false, false, None::<(String, String)>);
        let cells = &mut self.pn.cells;
        egui::Window::new("Find Similar Objects").id(egui::Id::unique("pn_find_similar")).default_pos([360.0, 120.0]).open(&mut open).collapsible(false).resizable(false).default_width(360.0).show(ctx, |ui| {
            ui.weak("Tick the properties the other objects must share.");
            egui::Grid::new("pn_similar").num_columns(4).spacing(vec2(10.0, 3.0)).striped(true).show(ui, |ui| {
                ui.strong("Same");
                ui.strong("Property");
                ui.strong("Value");
                ui.strong("Set all to");
                ui.end_row();
                for (key, label) in PROPS {
                    let Some(v) = sim.props.get(*key) else { continue };
                    let mut on = sim.same.contains(*key);
                    if ui.checkbox(&mut on, "").changed() {
                        changed = true;
                        if on {
                            sim.same.insert(key.to_string());
                        } else {
                            sim.same.remove(*key);
                        }
                    }
                    ui.label(*label);
                    ui.label(show_value(key, v, mm));
                    // Which properties one edit can set on the whole set.
                    let board = matches!(sim.item, Sel::Board { .. });
                    let settable = if board { matches!(*key, "net" | "layer" | "width" | "diameter" | "hole") } else { *key == "value" };
                    if settable {
                        let now = show_value(key, v, mm);
                        if let Some(t) = cell(ui, cells, format!("similar:{key}"), &now, 110.0) {
                            apply = Some((key.to_string(), t));
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(format!("{} matching object(s)", sim.count));
                if ui.button("Select Matching").clicked() {
                    select = true;
                }
            });
            ui.weak("Type in \"Set all to\" and press Enter to change every matching object.");
        });
        let (item, same) = (sim.item, sim.same.iter().cloned().collect::<Vec<_>>());
        if !open {
            self.pn.similar = None;
            return;
        }
        if changed
            && let Ok(v) = self.session.run("edit.find_similar", json!({"item": item, "same": same, "select": false}))
            && let Some(s) = &mut self.pn.similar
        {
            s.count = v["count"].as_u64().unwrap_or(0) as usize;
        }
        if select {
            self.engine("edit.find_similar", json!({"item": item, "same": same, "select": true}));
        }
        if let Some((key, text)) = apply {
            self.pn_similar_apply(item, &same, &key, &text);
        }
    }

    /// Set `key` to `text` on every object matching `item` in `same`.
    fn pn_similar_apply(&mut self, item: Sel, same: &[String], key: &str, text: &str) {
        let Some(found) = self.engine("edit.find_similar", json!({"item": item, "same": same, "select": true})) else { return };
        let items = found["items"].clone();
        let value = match key {
            "width" | "diameter" | "hole" => match self.pn_parse(text) {
                Some(nm) => json!(nm),
                None => return self.messages.push(format!("`{text}` is not a length (try 0.3 or \"12mil\")")),
            },
            "layer" => {
                let t = text.trim().to_ascii_lowercase();
                match self.layers.iter().find(|l| l.name.to_ascii_lowercase() == t).map(|l| l.id) {
                    Some(pcb::Layer::Copper(n)) => json!(n),
                    _ => json!(text.trim()),
                }
            }
            "net" if text.trim().is_empty() || text.trim() == "No Net" => Value::Null,
            _ => json!(text.trim()),
        };
        if matches!(item, Sel::Board { .. }) {
            self.engine("pcb.items.set", json!({ "items": items, key: value }));
        } else {
            for s in items.as_array().into_iter().flatten() {
                if s["in"] == "sheet" {
                    self.engine("sch.set_param", json!({"sheet": s["sheet"], "id": s["id"], "name": "Value", "value": value}));
                }
            }
        }
        // Read the reference object's properties again so the window shows the new values.
        if let Ok(v) = self.session.run("edit.find_similar", json!({"item": item, "same": same, "select": false}))
            && let Some(s) = &mut self.pn.similar
        {
            s.props = v["props"].as_object().cloned().unwrap_or_default();
            s.count = v["count"].as_u64().unwrap_or(0) as usize;
        }
    }

    /// The Bill of Materials panel: the BOM, or the pick-and-place table, of the open (or first) board.
    pub(in crate::shell) fn pn_bom(&mut self, ui: &mut Ui) {
        let board = self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index).or_else(|| (!self.session.project.boards.is_empty()).then_some(0));
        let Some(board) = board else {
            ui.weak("The project has no board yet: the BOM lists the parts placed on a board (Design > Update PCB)");
            return;
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.pn.bom_pnp, false, "Bill of Materials");
            ui.selectable_value(&mut self.pn.bom_pnp, true, "Pick and Place");
            if !self.pn.bom_pnp {
                let mut group = !self.pn.bom_flat;
                if ui.checkbox(&mut group, "Group by value and footprint").changed() {
                    self.pn.bom_flat = !group;
                }
            }
        });
        ui.separator();
        let r = if self.pn.bom_pnp {
            self.session.run("reports.pick_place", json!({"board": board, "units": if self.units_mm { "mm" } else { "mil" }}))
        } else {
            self.session.run("reports.bill_of_materials", json!({"board": board, "group": !self.pn.bom_flat}))
        };
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                ui.weak(e.to_string());
                return;
            }
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let columns: Vec<String> = v["columns"].as_array().into_iter().flatten().map(text).collect();
        let rows: Vec<Vec<String>> = v["rows"].as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().map(text).collect()).collect();
        let warnings: Vec<String> = v["warnings"].as_array().into_iter().flatten().map(text).collect();
        let mut pick: Option<Vec<String>> = None;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.weak(if self.pn.bom_pnp { format!("{} placements, as Output Jobs writes them for assembly", rows.len()) } else { format!("{} lines; click one to select its parts", rows.len()) });
            egui::Grid::new("pn_bom").striped(true).num_columns(columns.len()).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
                for c in &columns {
                    ui.strong(c);
                }
                ui.end_row();
                for r in &rows {
                    for (i, c) in r.iter().enumerate() {
                        if i == 0 {
                            if ui.selectable_label(false, c).on_hover_text("Select on the board").clicked() {
                                pick = Some(c.split(',').map(|d| d.trim().to_string()).collect());
                            }
                        } else if columns.get(i).is_some_and(|h| h.eq_ignore_ascii_case("Verified")) {
                            let (t, color, tip) = super::project::trust_badge(Some(c));
                            ui.label(egui::RichText::new(t).color(color)).on_hover_text(tip);
                        } else {
                            ui.label(c);
                        }
                    }
                    ui.end_row();
                }
            });
            if !warnings.is_empty() {
                ui.add_space(6.0);
                for w in &warnings {
                    ui.colored_label(egui::Color32::from_rgb(0xe0, 0xb0, 0x40), w);
                }
            }
        });
        if let Some(ds) = pick
            && let Some(b) = self.session.project.boards.get(board)
        {
            let items: Vec<Sel> = b.components.iter().filter(|c| ds.contains(&c.designator)).map(|c| Sel::Board { board, id: c.id.0 }).collect();
            self.pn_select(items);
        }
    }
}

/// A Find Similar value as text: lengths in the current units.
fn show_value(key: &str, v: &Value, mm: bool) -> String {
    match (key, v) {
        ("width" | "diameter" | "hole", Value::Number(n)) => n.as_i64().map_or(n.to_string(), |c| len_text(c, mm)),
        ("size", Value::Array(a)) => a.iter().filter_map(Value::as_i64).map(|c| len_text(c, mm)).collect::<Vec<_>>().join(" x "),
        (_, Value::Null) => "None".into(),
        (_, Value::String(s)) if s.is_empty() => "(empty)".into(),
        (_, Value::String(s)) => s.clone(),
        _ => v.to_string(),
    }
}
