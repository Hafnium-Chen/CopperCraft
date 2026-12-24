//! Properties of one track, arc, via or pad; the Bill of Materials panel with its pick-and-place
//! tab; and the Find Similar Objects window (Shift+F). Every edit runs pcb.items.set,
//! sch.set_param or edit.find_similar.

use crate::shell::dialog::{Part, Popup, Size, button, main_button, take_enter};
use super::{cell, len_text};
use crate::shell::{DocKind, Shell, tools};
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Rect as GRect};
use coppercraft_model::pcb;
use egui::{Ui, vec2};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The open Find Similar Objects window.
pub struct Similar {
    item: Sel,
    props: Map<String, Value>,
    same: BTreeSet<String>,
    different: BTreeSet<String>,
    drafts: BTreeMap<String, String>,
    count: usize,
    /// Index into [`SCOPES`]: the reference object's sheet, the open sheets, or every sheet.
    scope: usize,
    select: bool,
    zoom: bool,
    /// Replace the selection (Altium's Clear Existing); off adds the matches to it.
    clear: bool,
    /// Fade everything that does not match (schematics).
    mask: bool,
    open_props: bool,
}

/// Find Similar's Scope choices on a schematic.
const SCOPES: [&str; 3] = ["Current Document", "Open Documents", "All Project Documents"];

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
    ("description", "Description"),
    ("rotation", "Rotation"),
    ("style", "Style"),
    ("io", "I/O Type"),
    ("font", "Font"),
    ("text_size", "Text Size"),
];

/// The sch.set_property name for a Find Similar property a schematic set can take.
fn sch_prop(key: &str) -> Option<&'static str> {
    Some(match key {
        "text" => "text",
        "value" => "value",
        "description" => "description",
        "footprint" => "footprint",
        "rotation" => "angle",
        "style" => "style",
        "io" => "io",
        "text_size" => "size",
        _ => return None,
    })
}

/// Pad shapes: the shape, its name in commands and its name on screen.
const SHAPES: [(pcb::PadShape, &str, &str); 4] = [(pcb::PadShape::Round, "round", "Round"), (pcb::PadShape::Rect, "rect", "Rectangular"), (pcb::PadShape::Octagon, "octagon", "Octagonal"), (pcb::PadShape::RoundRect(25), "roundrect", "Rounded Rectangle")];

/// A pad shape's name on screen.
pub(in crate::shell) fn shape_name(now: pcb::PadShape) -> &'static str {
    SHAPES.iter().find(|(s, ..)| std::mem::discriminant(s) == std::mem::discriminant(&now)).map_or("", |s| s.2)
}


/// A pad shape drop-down. Gives the picked shape's command name, or "" for `none`, the entry
/// that means the pad has no shape of its own here.
pub(super) fn shape_combo(ui: &mut Ui, salt: &str, now: Option<pcb::PadShape>, none: Option<&str>) -> Option<&'static str> {
    let shown = now.map_or(none.unwrap_or_default(), |s| shape_name(s));
    egui::ComboBox::from_id_salt(salt).selected_text(shown).show_ui(ui, |ui| shape_choices(ui, now, none)).inner.flatten()
}

/// The entries of [`shape_combo`]'s list.
pub(super) fn shape_choices(ui: &mut Ui, now: Option<pcb::PadShape>, none: Option<&str>) -> Option<&'static str> {
    let is = |s: pcb::PadShape| now.is_some_and(|n| std::mem::discriminant(&s) == std::mem::discriminant(&n));
    let mut picked = None;
    if let Some(label) = none
        && ui.selectable_label(now.is_none(), label).clicked()
        && now.is_some()
    {
        picked = Some("");
    }
    for (s, key, label) in SHAPES {
        if ui.selectable_label(is(s), label).clicked() && !is(s) {
            picked = Some(key);
        }
    }
    picked
}

impl Shell {
    /// Properties of one free track, arc, via or pad, editable. False when the selection is not one.
    pub(in crate::shell) fn pn_object_props(&mut self, ui: &mut Ui) -> bool {
        if self.pn_place_props(ui) {
            return true;
        }
        if self.tool != tools::Tool::Select {
            return false;
        }
        if self.pn_board_text_props(ui) {
            return true;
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
        let deg = |a: f64| format!("{}", (a * 1000.0).round() / 1000.0);
        let xy = |k: &'static str, p: coppercraft_model::geom::Point| [(k, "x", len(p.x)), (k, "y", len(p.y))];
        // Editable rows: (label, key, now). Keys ending _x/_y are halves of a point; `name` is text; the
        // angle keys are degrees; the rest are lengths.
        let mut fields: Vec<(String, String, String)> = vec![];
        type Fields = Vec<(String, String, String)>;
        fn add(f: &mut Fields, label: &str, key: &str, now: String) {
            f.push((label.into(), key.into(), now));
        }
        fn point(f: &mut Fields, label: &str, rows: [(&str, &str, String); 2]) {
            for (k, axis, now) in rows {
                f.push((format!("{label} {}", axis.to_uppercase()), format!("{k}_{axis}"), now));
            }
        }
        let mut pts: Vec<(&str, coppercraft_model::geom::Point)> = vec![];
        // (the copper layer when it can change, via layers, pad shape and plating, read-only rows)
        let mut layer = None;
        let mut via = None;
        let mut pad_shape = None;
        let mut plated = None;
        let mut info: Vec<(&str, String)> = vec![];
        let title = match &item.kind {
            pcb::Kind::Track { layer: l, a, b: e, width } => {
                point(&mut fields, "Start", xy("start", *a));
                point(&mut fields, "End", xy("end", *e));
                pts.extend([("start", *a), ("end", *e)]);
                add(&mut fields, "Width", "width", len(*width));
                (layer, info) = (Some(*l), vec![("Length", len(a.distance(*e) as Coord))]);
                "Track"
            }
            pcb::Kind::Arc { layer: l, width, arc } => {
                point(&mut fields, "Center", xy("centre", arc.centre));
                pts.push(("centre", arc.centre));
                add(&mut fields, "Radius", "radius", len(arc.radius));
                add(&mut fields, "Start Angle", "start_angle", deg(arc.start));
                add(&mut fields, "End Angle", "end_angle", deg((arc.start + arc.sweep).rem_euclid(360.0)));
                add(&mut fields, "Width", "width", len(*width));
                layer = Some(*l);
                "Arc"
            }
            pcb::Kind::Via(v) => {
                point(&mut fields, "Location", xy("at", v.at));
                pts.push(("at", v.at));
                add(&mut fields, "Diameter", "diameter", len(v.diameter));
                add(&mut fields, "Hole Size", "hole", len(v.hole));
                via = Some((v.from, v.to));
                "Via"
            }
            pcb::Kind::Pad(p) => {
                add(&mut fields, "Designator", "name", p.name.clone());
                point(&mut fields, "Location", xy("at", p.at));
                pts.push(("at", p.at));
                add(&mut fields, "Rotation", "angle", deg(p.angle));
                add(&mut fields, "Size X", "size_x", len(p.size.x));
                add(&mut fields, "Size Y", "size_y", len(p.size.y));
                pad_shape = Some(p.shape);
                match &p.hole {
                    Some(h) => {
                        add(&mut fields, "Hole Size", "hole", len(h.diameter));
                        plated = Some(h.plated);
                    }
                    None => layer = Some(p.layer),
                }
                "Pad"
            }
            pcb::Kind::Dimension(_) => return self.pn_dimension_props(ui, board, id),
            _ => return false,
        };
        let pad_size = match &item.kind {
            pcb::Kind::Pad(p) => Some((p.size.x, p.size.y)),
            _ => None,
        };
        let mut set: Option<Value> = None;
        ui.strong(title);
        let cells = &mut self.pn.cells;
        let copper_combo = |ui: &mut Ui, salt: &str, label: &str, now: pcb::Layer, key: &str, set: &mut Option<Value>| {
            ui.label(label);
            egui::ComboBox::from_id_salt(salt).selected_text(layer_name(now)).show_ui(ui, |ui| {
                for (id, name) in &copper {
                    if ui.selectable_label(*id == now, *name).clicked()
                        && *id != now
                        && let pcb::Layer::Copper(n) = id
                    {
                        *set = Some(json!({ key: n }));
                    }
                }
            });
            ui.end_row();
        };
        egui::Grid::new("pn_object").num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
            ui.label("Net");
            if let Some(n) = crate::shell::net_pick::combo(ui, "pn_object_net", now_net.as_deref(), &nets, Some("No Net")) {
                set = Some(json!({ "net": n }));
            }
            ui.end_row();
            if let Some(l) = layer {
                copper_combo(ui, "pn_object_layer", "Layer", l, "layer", &mut set);
            }
            if let Some((from, to)) = via {
                copper_combo(ui, "pn_object_from", "Start Layer", from, "from", &mut set);
                copper_combo(ui, "pn_object_to", "End Layer", to, "to", &mut set);
            }
            for (label, key, now) in &fields {
                ui.label(label);
                if let Some(t) = cell(ui, cells, format!("obj:{id}:{key}"), now, 150.0) {
                    set = Some(json!({ key.as_str(): t }));
                }
                ui.end_row();
            }
            if let Some(now) = pad_shape {
                ui.label("Shape");
                if let Some(k) = shape_combo(ui, "pn_object_shape", Some(now), None) {
                    set = Some(json!({"shape": k}));
                }
                ui.end_row();
            }
            if let Some(mut p) = plated {
                ui.label("Plated");
                if ui.checkbox(&mut p, "").changed() {
                    set = Some(json!({"plated": p}));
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
        let Some(m) = p.as_object_mut() else { return true };
        // Typed values: a bare length is in the current units, angles in degrees.
        let keys: Vec<String> = m.keys().cloned().collect();
        for key in keys {
            let Some(t) = m[&key].as_str().map(str::to_string) else { continue };
            if key == "name" || key == "net" {
                continue;
            }
            if key.ends_with("angle") {
                match t.trim().trim_end_matches('°').parse::<f64>() {
                    Ok(a) => m[&key] = json!(a),
                    Err(_) => {
                        self.messages.push(format!("`{t}` is not an angle (try 45)"));
                        return true;
                    }
                }
                continue;
            }
            match self.pn_parse(&t) {
                Some(nm) => m[&key] = json!(nm),
                None => {
                    self.messages.push(format!("`{t}` is not a length (try 0.3 or \"12mil\")"));
                    return true;
                }
            }
        }
        // One half of a point or a pad size: the other half stays as it is.
        for (k, now) in &pts {
            let (x, y) = (m.remove(&format!("{k}_x")), m.remove(&format!("{k}_y")));
            if x.is_some() || y.is_some() {
                m.insert(k.to_string(), json!([x.unwrap_or(json!(now.x)), y.unwrap_or(json!(now.y))]));
            }
        }
        if let Some((x, y)) = pad_size
            && (m.contains_key("size_x") || m.contains_key("size_y"))
        {
            let x = m.remove("size_x").unwrap_or(json!(x));
            let y = m.remove("size_y").unwrap_or(json!(y));
            m.insert("size".into(), json!([x, y]));
        }
        p["items"] = json!([{"in": "board", "board": board, "id": id}]);
        self.engine_start("pcb.items.set", p);
        true
    }

    /// Menu commands the panels carry out. True when `command` was one.
    pub(in crate::shell) fn pn_command(&mut self, command: &str) -> bool {
        match command {
            "reports.bill_of_materials" | "reports.simple_bom" => self.pn.bom_open = true,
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
                    self.pn.similar = Some(Similar {
                        item, props, same: same.iter().map(|s| s.to_string()).collect(), different: BTreeSet::new(), drafts: BTreeMap::new(),
                        count: v["count"].as_u64().unwrap_or(0) as usize, scope: 0, select: true, zoom: true, clear: true, mask: true, open_props: true,
                    });
                }
            }
            Err(e) => self.messages.push(format!("Find Similar Objects: {e}")),
        }
    }

    /// edit.find_similar's params for the open window: its reference object, tests and scope.
    fn pn_similar_params(&self, select: bool) -> Option<Value> {
        let s = self.pn.similar.as_ref()?;
        let sheets: Option<Vec<usize>> = match s.scope {
            0 => None,
            1 => Some(self.docs.iter().filter(|d| d.kind == DocKind::Schematic).map(|d| d.index).collect()),
            _ => Some((0..self.session.project.sheets.len()).collect()),
        };
        Some(json!({"item": s.item, "same": s.same, "different": s.different, "select": select, "add": !s.clear, "sheets": sheets}))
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
        let (mut cancel, mut changed, mut go, mut expression, mut apply) = (false, false, None::<bool>, false, None::<(String, String)>);
        let shown = Popup { id: "find_similar", title: "Find Similar Objects", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.weak("Choose how each property should compare with the reference object.");
                egui::Grid::new("pn_similar").num_columns(4).spacing(vec2(10.0, 3.0)).striped(true).show(ui, |ui| {
                    ui.strong("Match");
                    ui.strong("Property");
                    ui.strong("Value");
                    ui.strong("Set all to");
                    ui.end_row();
                    for (key, label) in PROPS {
                        let Some(v) = sim.props.get(*key) else { continue };
                        let mode = if sim.same.contains(*key) {
                            "Same"
                        } else if sim.different.contains(*key) {
                            "Different"
                        } else {
                            "Any"
                        };
                        let mut next = mode;
                        egui::ComboBox::from_id_salt(("similar_match", key)).selected_text(mode).show_ui(ui, |ui| {
                            for option in ["Any", "Same", "Different"] {
                                ui.selectable_value(&mut next, option, option);
                            }
                        });
                        if next != mode {
                            changed = true;
                            sim.same.remove(*key);
                            sim.different.remove(*key);
                            match next {
                                "Same" => { sim.same.insert(key.to_string()); }
                                "Different" => { sim.different.insert(key.to_string()); }
                                _ => {}
                            }
                        }
                        ui.label(*label);
                        ui.label(show_value(key, v, mm));
                        // Which properties one edit can set on the whole set.
                        let board = matches!(sim.item, Sel::Board { .. });
                        let settable = if board { matches!(*key, "net" | "layer" | "width" | "diameter" | "hole") } else { *key == "font" || sch_prop(key).is_some() };
                        if settable {
                            let draft = sim.drafts.entry(key.to_string()).or_default();
                            let id = ui.make_persistent_id(("similar_value", key));
                            let focused = ui.memory(|memory| memory.has_focus(id));
                            let edit = ui.add(egui::TextEdit::singleline(draft).desired_width(110.0).id(id));
                            if focused && take_enter(ui, &edit) {
                                apply = Some((key.to_string(), std::mem::take(draft)));
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                let sheet = matches!(sim.item, Sel::Sheet { .. });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut sim.zoom, "Zoom Matching").on_hover_text("Fit the view to the matches");
                    ui.checkbox(&mut sim.select, "Select Matching").on_hover_text("Make the matches the selection");
                    ui.checkbox(&mut sim.clear, "Clear Existing").on_hover_text("Replace the selection; off adds the matches to it");
                    if sheet {
                        ui.checkbox(&mut sim.mask, "Mask Matching").on_hover_text("Fade everything that does not match (Shift+C clears)");
                    }
                    ui.checkbox(&mut sim.open_props, "Open Properties").on_hover_text("Show the matches in Properties to edit them together");
                });
                if sheet {
                    ui.horizontal(|ui| {
                        ui.label("Scope");
                        let before = sim.scope;
                        egui::ComboBox::from_id_salt("similar_scope").selected_text(SCOPES[sim.scope]).show_ui(ui, |ui| {
                            for (i, s) in SCOPES.iter().enumerate() {
                                ui.selectable_value(&mut sim.scope, i, *s);
                            }
                        });
                        changed |= sim.scope != before;
                    });
                }
                ui.weak("Type in \"Set all to\" and press Enter to change every matching object.");
            }
            Part::Buttons => {
                if main_button(ui, "OK", true).clicked() {
                    go = Some(true);
                }
                if button(ui, "Apply").on_hover_text("Run with these settings and keep this window open").clicked() {
                    go = Some(false);
                }
                let sheet = matches!(sim.item, Sel::Sheet { .. });
                expression |= button(ui, "Create Expression").on_hover_text(if sheet { "Open these tests as a query in SCH Filter" } else { "Open these tests as a query in PCB Filter" }).clicked();
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {
                ui.label(format!("{} matching object(s)", sim.count));
            }
        });
        if shown.enter {
            go = Some(true);
        }
        if shown.close || cancel {
            self.pn.similar = None;
            return;
        }
        if changed
            && let Some(p) = self.pn_similar_params(false)
            && let Ok(v) = self.session.run("edit.find_similar", p)
            && let Some(s) = &mut self.pn.similar
        {
            s.count = v["count"].as_u64().unwrap_or(0) as usize;
        }
        if let Some(close) = go {
            self.pn_similar_go();
            if close {
                self.pn.similar = None;
            }
        }
        if expression && let Some(p) = self.pn_similar_params(false) && let Ok(v) = self.session.run("edit.find_similar", p) {
            let q = v["expression"].as_str().unwrap_or("All").to_string();
            if matches!(self.pn.similar.as_ref().map(|s| s.item), Some(Sel::Sheet { .. })) {
                self.pn.sch_query = q;
                self.show_panel("view.panel.sch_filter");
            } else {
                self.pn.query = q;
                self.show_panel("view.panel.pcb_filter");
            }
        }
        if let Some((key, text)) = apply {
            self.pn_similar_apply(&key, &text);
        }
    }

    /// Apply / OK: select, zoom to and mask the matches as the window's options say.
    fn pn_similar_go(&mut self) {
        let Some(s) = &self.pn.similar else { return };
        let (select, zoom, mask, open_props) = (s.select, s.zoom, s.mask && matches!(s.item, Sel::Sheet { .. }), s.open_props);
        let Some(p) = self.pn_similar_params(select) else { return };
        let Some(found) = self.engine("edit.find_similar", p) else { return };
        if let Some(s) = &mut self.pn.similar {
            s.count = found["count"].as_u64().unwrap_or(0) as usize;
        }
        let items: Vec<Sel> = serde_json::from_value(found["items"].clone()).unwrap_or_default();
        let Some(doc) = self.docs.get(self.active).map(|d| (d.kind, d.index)) else { return };
        let here: Vec<u64> = items.iter().filter_map(|i| match (*i, doc) {
            (Sel::Sheet { sheet, id }, (DocKind::Schematic, d)) if sheet == d => Some(id),
            (Sel::Board { board, id }, (DocKind::Pcb, d)) if board == d => Some(id),
            _ => None,
        }).collect();
        if doc.0 == DocKind::Schematic {
            self.pn.sch_mask = mask.then(|| (doc.1, here.clone()));
        }
        if zoom {
            let r = match doc {
                (DocKind::Schematic, i) => self.session.project.sheets.get(i).and_then(|sh| sh.items.iter().filter(|x| here.contains(&x.id.0)).map(|i| view::sheet_item_box(i)).reduce(GRect::union)),
                (DocKind::Pcb, i) => self.session.project.boards.get(i).and_then(|b| {
                    here.iter().filter_map(|id| view::board_item_box(b, *id).or_else(|| b.components.iter().find(|c| c.id.0 == *id).map(|c| view::footprint_box(c)))).reduce(GRect::union)
                }),
            };
            if let Some(r) = r {
                self.pn_zoom_to(r);
            }
        }
        if open_props && select {
            self.show_panel("view.panel.properties");
        }
    }

    /// Set `key` to `text` on every object the window matches.
    fn pn_similar_apply(&mut self, key: &str, text: &str) {
        let Some(item) = self.pn.similar.as_ref().map(|s| s.item) else { return };
        let Some(p) = self.pn_similar_params(true) else { return };
        let Some(found) = self.engine("edit.find_similar", p) else { return };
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
            self.engine_job("pcb.items.set", json!({ "items": items, key: value }), |shell, _| shell.pn_similar_read());
        } else {
            let props = match (key, sch_prop(key)) {
                ("font", _) => Value::Object(crate::shell::font_pick::params(&coppercraft_model::pcb::TextFont::from_label(text), "")),
                ("text_size", _) => match self.pn_parse(text) {
                    Some(nm) => json!({"size": nm}),
                    None => return self.messages.push(format!("`{text}` is not a length (try 10 or \"2.5mm\")")),
                },
                ("rotation", _) => match text.trim().trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>() {
                    Ok(a) => json!({"angle": a}),
                    Err(_) => return self.messages.push(format!("`{text}` is not an angle (try 90)")),
                },
                ("style" | "io", Some(name)) => json!({ name: text.trim().to_ascii_lowercase().replace(' ', "_") }),
                (_, Some(name)) => json!({ name: value }),
                (_, None) => return,
            };
            if items.as_array().is_some_and(|items| !items.is_empty()) {
                self.engine("sch.set_property", json!({"items": items, "props": props}));
            }
            self.pn_similar_read();
        }
    }

    /// Read the reference object's properties again so the window shows the new values.
    fn pn_similar_read(&mut self) {
        if let Some(p) = self.pn_similar_params(false)
            && let Ok(v) = self.session.run("edit.find_similar", p)
            && let Some(s) = &mut self.pn.similar
        {
            s.props = v["props"].as_object().cloned().unwrap_or_default();
            s.count = v["count"].as_u64().unwrap_or(0) as usize;
        }
    }

    /// Reports > Bill of Materials: the window, while it is open.
    pub(in crate::shell) fn bom_window(&mut self, ctx: &egui::Context) {
        if !self.pn.bom_open {
            return;
        }
        let mut close = false;
        let shown = Popup { id: "bom_window", title: "Bill of Materials", subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => self.pn_bom(ui),
            Part::Buttons => close = button(ui, "Close").clicked(),
            Part::Status => {}
        });
        self.pn.bom_open = !shown.close && !close;
    }

    /// The BOM, or the pick-and-place table, of the open (or first) board for the active variant,
    /// with its not-fitted parts and CSV and Excel export.
    fn pn_bom(&mut self, ui: &mut Ui) {
        let board = self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index).or_else(|| (!self.session.project.boards.is_empty()).then_some(0));
        let Some(board) = board else {
            ui.weak("The project has no board yet: the BOM lists the parts placed on a board (Design > Update PCB)");
            return;
        };
        let mut export = false;
        let mut export_xlsx = false;
        if self.pn.bom_cols.is_empty() {
            self.pn.bom_cols = coppercraft_outjob::BomSettings::altium_columns();
            self.pn.bom_group_by = coppercraft_outjob::BomSettings::default_group_by();
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.pn.bom_pnp, false, "Bill of Materials");
            ui.selectable_value(&mut self.pn.bom_pnp, true, "Pick and Place");
            if !self.pn.bom_pnp {
                let mut group = !self.pn.bom_flat;
                if ui.checkbox(&mut group, "Group lines (see Columns and grouping)").changed() {
                    self.pn.bom_flat = !group;
                }
            }
            export = ui.button("Export CSV...").on_hover_text("Write this table to a CSV file (reports.export_csv)").clicked();
            if !self.pn.bom_pnp {
                export_xlsx = ui.button("Export Excel...").on_hover_text("Write this table to an .xlsx workbook (reports.export_xlsx)").clicked();
            }
        });
        let variant = self.session.project.active_variant().map_or("[No Variations]: every part fitted".to_string(), |v| format!("Variant {}", v.name));
        ui.weak(format!("{}, {variant}", self.session.project.boards[board].name));
        ui.separator();
        let (cmd, params) = if self.pn.bom_pnp {
            ("reports.pick_place", json!({"board": board, "units": if self.units_mm { "mm" } else { "mil" }}))
        } else {
            ("reports.bill_of_materials", json!({"board": board, "group": !self.pn.bom_flat, "columns": self.pn.bom_cols, "group_by": self.pn.bom_group_by}))
        };
        // Worked out again when the design or the request changes, not on every frame.
        let key = (self.session.edits, self.session.project_replacement(), format!("{cmd} {params}"));
        if self.pn.bom_table.as_ref().is_none_or(|(k, _)| *k != key) {
            let r = self.session.run(cmd, params).map_err(|e| e.to_string());
            self.pn.bom_table = Some((key, r));
        }
        let v = match &self.pn.bom_table.as_ref().expect("just set").1 {
            Ok(v) => v.clone(),
            Err(e) => {
                ui.weak(e.as_str());
                return;
            }
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let columns: Vec<String> = v["columns"].as_array().into_iter().flatten().map(text).collect();
        let rows: Vec<Vec<String>> = v["rows"].as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().map(text).collect()).collect();
        // What would build the wrong board goes above the table, the rest below it.
        let wrong: Vec<&str> = v["problems"].as_array().into_iter().flatten().filter(|p| p["severity"] == "error").filter_map(|p| p["title"].as_str()).collect();
        let (errors, warnings): (Vec<String>, Vec<String>) = v["warnings"].as_array().into_iter().flatten().map(text).partition(|w| wrong.iter().any(|t| w.starts_with(t)));
        for e in &errors {
            ui.colored_label(solidcraft_theme::Tokens::get().error, e);
        }
        let dnp: Vec<String> = v["not_fitted"].as_array().into_iter().flatten().map(text).collect();
        if !dnp.is_empty() {
            ui.colored_label(solidcraft_theme::Tokens::get().error, format!("Not fitted (DNP) in this variant: {}", dnp.join(", ")));
        }
        if !self.pn.bom_pnp {
            let available: Vec<String> = v["available"].as_array().into_iter().flatten().map(text).collect();
            egui::CollapsingHeader::new("Columns and grouping").id_salt("bom_cols").show(ui, |ui| {
                ui.weak("Tick a column to show it, use the arrows to reorder; Group By picks what makes two parts one line");
                let mut swap: Option<(usize, usize)> = None;
                let n = self.pn.bom_cols.len();
                for i in 0..n {
                    ui.horizontal(|ui| {
                        ui.label(&self.pn.bom_cols[i]);
                        if ui.add_enabled(i > 0, egui::Button::new("\u{25B2}").small()).on_hover_text("Move left").clicked() {
                            swap = Some((i, i - 1));
                        }
                        if ui.add_enabled(i + 1 < n, egui::Button::new("\u{25BC}").small()).on_hover_text("Move right").clicked() {
                            swap = Some((i, i + 1));
                        }
                        let name = self.pn.bom_cols[i].clone();
                        let mut by = self.pn.bom_group_by.contains(&name);
                        if ui.checkbox(&mut by, "Group By").changed() {
                            if by { self.pn.bom_group_by.push(name.clone()) } else { self.pn.bom_group_by.retain(|g| g != &name) }
                        }
                        if ui.small_button("Hide").clicked() {
                            self.pn.bom_cols.retain(|c| c != &name);
                        }
                    });
                }
                if let Some((a, b)) = swap {
                    self.pn.bom_cols.swap(a, b);
                }
                let hidden: Vec<String> = available.into_iter().filter(|a| !self.pn.bom_cols.contains(a)).collect();
                if !hidden.is_empty() {
                    ui.separator();
                    ui.weak("Hidden columns and parameters");
                    ui.horizontal_wrapped(|ui| {
                        for h in hidden {
                            if ui.small_button(format!("+ {h}")).clicked() {
                                self.pn.bom_cols.push(h);
                            }
                        }
                    });
                }
            });
        }
        if export_xlsx
            && let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("Excel", &["xlsx"]).set_file_name(format!("{}-BOM.xlsx", self.session.project.name)).save_file()
        {
            self.engine_start("reports.export_xlsx", json!({"path": path, "board": board, "group": !self.pn.bom_flat, "columns": self.pn.bom_cols, "group_by": self.pn.bom_group_by}));
        }
        if export {
            let (report, extra) = if self.pn.bom_pnp { ("pick_place", json!({"board": board, "units": if self.units_mm { "mm" } else { "mil" }})) } else { ("bill_of_materials", json!({"board": board, "group": !self.pn.bom_flat, "columns": self.pn.bom_cols, "group_by": self.pn.bom_group_by})) };
            let name = format!("{}-{}.csv", self.session.project.name, if self.pn.bom_pnp { "Pick-Place" } else { "BOM" });
            self.export_csv(report, &name, extra);
        }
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
                        if columns.get(i).is_some_and(|h| h == "Designator") {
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
                    ui.colored_label(solidcraft_theme::Tokens::get().warning, w);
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
        ("width" | "diameter" | "hole" | "text_size", Value::Number(n)) => n.as_i64().map_or(n.to_string(), |c| len_text(c, mm)),
        ("size", Value::Array(a)) => a.iter().filter_map(Value::as_i64).map(|c| len_text(c, mm)).collect::<Vec<_>>().join(" x "),
        ("rotation", Value::Number(n)) => format!("{n} Degrees"),
        ("style" | "io", Value::String(s)) => s.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "),
        (_, Value::Null) => "None".into(),
        (_, Value::String(s)) if s.is_empty() => "(empty)".into(),
        (_, Value::String(s)) => s.clone(),
        _ => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
}
