//! The symbol and footprint editor. A part open for editing (`part.open`, `part.new`) shows as two
//! document tabs: its symbol on a schematic canvas and its footprint on a PCB canvas. Their doc
//! index is [`PART_DOC`] plus the part's place in `Session::editing`, so nothing that reads sheets
//! or boards by index finds them. Every change runs a `part.*` command.

use super::super::{Doc, DocKind, Shell, grid};
use super::library::{footprint_extent, symbol_extent};
use crate::view;
use coppercraft_model::geom::{Arc, Coord, Placement, Point, pt};
use coppercraft_model::{pcb, sch};
use egui::{Align2, Color32, FontId, Pos2, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

/// Doc indexes from here up are parts in the editor, not sheets or boards.
pub(in crate::shell) const PART_DOC: usize = usize::MAX / 2;
const MIL: Coord = 25_400;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(in crate::shell) enum PeTool {
    #[default]
    Select,
    Pin,
    Line,
    Rect,
    RoundRect,
    Polygon,
    Ellipse,
    Bezier,
    Arc,
    Text,
    Pad,
    ThPad,
    Silk,
    Courtyard,
    Fill,
    Region,
    Keepout,
}

impl PeTool {
    fn name(self) -> &'static str {
        match self {
            PeTool::Select => "Select",
            PeTool::Pin => "Pin",
            PeTool::Line => "Line",
            PeTool::Rect => "Rectangle",
            PeTool::RoundRect => "Rounded Rectangle",
            PeTool::Polygon => "Polygon",
            PeTool::Ellipse => "Ellipse",
            PeTool::Bezier => "Bezier",
            PeTool::Arc => "Arc",
            PeTool::Text => "Text",
            PeTool::Pad => "SMD Pad",
            PeTool::ThPad => "Through-Hole Pad",
            PeTool::Silk => "Silk Line",
            PeTool::Courtyard => "Courtyard Line",
            PeTool::Fill => "Fill",
            PeTool::Region => "Solid Region",
            PeTool::Keepout => "Keepout Region",
        }
    }
    fn command(self) -> &'static str {
        match self {
            PeTool::Select => "part.tool.select",
            PeTool::Pin => "part.tool.pin",
            PeTool::Line => "part.tool.line",
            PeTool::Rect => "part.tool.rect",
            // The Schematic Library editor's Place menu items (ui/menus/schlib.txt).
            PeTool::RoundRect => "schlib.place.rounded_rectangle",
            PeTool::Polygon => "schlib.place.polygon",
            PeTool::Ellipse => "schlib.place.ellipse",
            PeTool::Bezier => "schlib.place.bezier",
            PeTool::Arc => "part.tool.arc",
            PeTool::Text => "part.tool.text",
            PeTool::Pad => "part.tool.pad",
            PeTool::ThPad => "part.tool.th_pad",
            PeTool::Silk => "part.tool.silk",
            PeTool::Courtyard => "part.tool.courtyard",
            PeTool::Fill => "part.tool.fill",
            PeTool::Region => "part.tool.region",
            PeTool::Keepout => "part.tool.keepout",
        }
    }
    const SYMBOL: [PeTool; 10] = [PeTool::Select, PeTool::Pin, PeTool::Line, PeTool::Rect, PeTool::RoundRect, PeTool::Polygon, PeTool::Ellipse, PeTool::Bezier, PeTool::Arc, PeTool::Text];
    /// Tools that take any number of points and finish on a right click: the fewest they need.
    fn open_points(self) -> Option<usize> {
        match self {
            PeTool::Polygon | PeTool::Region | PeTool::Keepout => Some(3),
            PeTool::Bezier => Some(4),
            _ => None,
        }
    }
    const FOOTPRINT: [PeTool; 10] = [PeTool::Select, PeTool::Pad, PeTool::ThPad, PeTool::Silk, PeTool::Courtyard, PeTool::Arc, PeTool::Text, PeTool::Fill, PeTool::Region, PeTool::Keepout];
}

/// What is selected in the part editor.
#[derive(Clone, PartialEq, Debug)]
pub(in crate::shell) enum PeSel {
    Pin { part: String, unit: u32, index: usize, number: String },
    Shape(usize),
    Pad(String),
    Item(u64),
}

impl PeSel {
    fn added_pin(part: &str, value: &Value) -> Option<Self> {
        Some(Self::Pin {
            part: part.into(),
            unit: value["unit"].as_u64()? as u32,
            index: value["index"].as_u64()? as usize,
            number: value["pin"].as_str()?.to_string(),
        })
    }
}

pub(in crate::shell) struct PeState {
    pub tool: PeTool,
    /// Points clicked so far by a line, rectangle or arc tool.
    points: Vec<Point>,
    pub sel: Option<PeSel>,
    /// Direction new pins point out of the body (Space turns it).
    pin_angle: f64,
    pin_type: String,
    pad_w: String,
    pad_h: String,
    hole: String,
    /// Pads per click and their pitch along X, for headers and IC rows.
    count: String,
    pitch: String,
    /// Text being typed in a Properties field, by field key.
    cells: std::collections::HashMap<String, String>,
    /// The Footprint Wizard, while it is open.
    pub wizard: Option<Wizard>,
    /// The pasted pin table of Symbol From Pins, while its window is open.
    pub pin_table: Option<String>,
    /// The Component Pin Editor window is open.
    pub pin_editor: bool,
    /// Draw the datasheet land pattern over the footprint (part.compare_land_pattern).
    pub land: bool,
    /// The unit (from 1) of a multi-unit part shown in the symbol tab, as Altium's Part A, Part B.
    pub unit: u32,
    /// What the Text tool writes.
    text: String,
}

/// The Footprint Wizard's form: a package kind and its datasheet numbers as typed.
pub(in crate::shell) struct Wizard {
    kind: String,
    cells: Vec<(&'static str, String)>,
    density: coppercraft_parts::ipc::Density,
}

impl Wizard {
    /// The form for `kind`, filled with its example numbers.
    fn new(kind: &str) -> Wizard {
        let ex: Value = coppercraft_parts::ipc::KINDS.iter().find(|k| k.0 == kind).and_then(|k| serde_json::from_str(k.2).ok()).unwrap_or(json!({}));
        let text = |v: &Value| match v {
            Value::Array(a) => a.iter().map(Value::to_string).collect::<Vec<_>>().join(", "),
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        use crate::shell::part_wizard::{EP_FIELDS, ep_axis_text};
        let mut cells = Vec::new();
        for &key in coppercraft_parts::ipc::fields(kind) {
            if key == "ep" {
                cells.extend(EP_FIELDS.iter().enumerate().map(|(axis, &(key, _))| {
                    (key, ep_axis_text(ex.get("ep"), axis))
                }));
            } else {
                cells.push((key, ex.get(key).map(text).unwrap_or_default()));
            }
        }
        Wizard { kind: kind.into(), cells, density: Default::default() }
    }

    /// The typed numbers as `dims`: "0.4, 1.27" is a range, one number a basic size, blank left out.
    fn dims(&self) -> Value {
        let mut m = serde_json::Map::new();
        for (k, t) in &self.cells {
            let t = t.trim();
            if t.is_empty() || matches!(*k, "ep_w" | "ep_h") {
                continue;
            }
            let num = |x: f64| if x.fract() == 0.0 && x.abs() < 1e9 { json!(x as i64) } else { json!(x) };
            let nums: Option<Vec<f64>> = t.split([',', ' ']).filter(|x| !x.is_empty()).map(|x| x.parse().ok()).collect();
            m.insert(k.to_string(), match nums.as_deref() {
                _ if *k == "size" => json!(t),
                Some([x]) => num(*x),
                Some(v @ [_, ..]) => json!(v.iter().map(|x| num(*x)).collect::<Vec<_>>()),
                _ => json!(t),
            });
        }
        let text = |key| self.cells.iter().find(|(k, _)| *k == key).map(|(_, t)| t.as_str()).unwrap_or_default();
        if let Some(ep) = crate::shell::part_wizard::exposed_pad(text("ep_w"), text("ep_h")) {
            m.insert("ep".into(), ep);
        }
        Value::Object(m)
    }
}

impl Default for PeState {
    fn default() -> Self {
        Self {
            tool: PeTool::Select,
            points: vec![],
            sel: None,
            pin_angle: 180.0,
            pin_type: "passive".into(),
            pad_w: "1.5".into(),
            pad_h: "0.6".into(),
            hole: "1.0".into(),
            count: "1".into(),
            pitch: "2.54".into(),
            cells: Default::default(),
            wizard: None,
            pin_table: None,
            pin_editor: false,
            land: false,
            unit: 1,
            text: "Text".into(),
        }
    }
}

fn snap(p: Point, g: Coord) -> Point {
    pt((p.x as f64 / g as f64).round() as Coord * g, (p.y as f64 / g as f64).round() as Coord * g)
}
fn mils(c: Coord) -> String {
    format!("{}mil", (c as f64 / MIL as f64 * 100.0).round() / 100.0)
}
fn mms(c: Coord) -> String {
    format!("{}mm", (c as f64 / 1e4).round() / 100.0)
}
fn mm_num(c: Coord) -> String {
    format!("{}", (c as f64 / 1e4).round() / 100.0)
}
fn mil_num(c: Coord) -> String {
    format!("{}", (c as f64 / MIL as f64 * 100.0).round() / 100.0)
}

/// Distance from `q` to the segment ab.
fn seg_dist(q: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((q.x - a.x) as f64 * dx + (q.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0) };
    ((q.x as f64 - a.x as f64 - t * dx).powi(2) + (q.y as f64 - a.y as f64 - t * dy).powi(2)).sqrt()
}

/// Unit `unit` (from 1) of a part's symbol: the one symbol of an ordinary part.
fn unit_symbol(part: &coppercraft_parts::Part, unit: u32) -> &sch::Symbol {
    part.units.get(unit.max(1) as usize - 1).unwrap_or(&part.symbol)
}

/// The pin types part.pin.add and part.pin.set take, as the Type lists offer them.
const PIN_TYPES: [&str; 9] = ["in", "out", "bidir", "power", "power_out", "passive", "open_collector", "open_emitter", "hiz"];

/// A unit's letter, as in U1A: 1 is A.
fn unit_letter(unit: u32) -> char {
    (b'A' + (unit.clamp(1, 26) - 1) as u8) as char
}

/// The pin, shape, pad or footprint item under `q` (within `tol`), pins and pads first.
fn pick(part: &coppercraft_parts::Part, symbol: bool, q: Point, tol: Coord, unit: u32) -> Option<PeSel> {
    let tol = tol as f64;
    if symbol {
        let sym = unit_symbol(part, unit);
        if let Some(index) = sym.pins.iter().position(|p| seg_dist(q, p.at, p.hot()) <= tol) {
            return Some(PeSel::Pin { part: part.id.clone(), unit, index, number: sym.pins[index].number.clone() });
        }
        return sym.shapes.iter().position(|s| match s {
            sch::Shape::Line { a, b, .. } => seg_dist(q, *a, *b) <= tol,
            sch::Shape::Rect { a, b, .. } | sch::Shape::RoundRect { a, b, .. } => {
                let c = [*a, pt(b.x, a.y), *b, pt(a.x, b.y)];
                (0..4).any(|k| seg_dist(q, c[k], c[(k + 1) % 4]) <= tol)
            }
            sch::Shape::Arc { arc, .. } => (((q.x - arc.centre.x) as f64).hypot((q.y - arc.centre.y) as f64) - arc.radius as f64).abs() <= tol,
            sch::Shape::Polyline { points, .. } => points.windows(2).any(|w| seg_dist(q, w[0], w[1]) <= tol),
            sch::Shape::Polygon { points, .. } => (0..points.len()).any(|k| seg_dist(q, points[k], points[(k + 1) % points.len()]) <= tol),
            sch::Shape::Bezier { points, .. } => sch::bezier(points).windows(2).any(|w| seg_dist(q, w[0], w[1]) <= tol),
            sch::Shape::Ellipse { centre, radius, .. } => {
                // Near the outline: the point's distance in radii from the centre is about 1.
                let (dx, dy) = ((q.x - centre.x) as f64, (q.y - centre.y) as f64);
                let k = (dx / radius.x.max(1) as f64).hypot(dy / radius.y.max(1) as f64);
                (k - 1.0).abs() * (radius.x.min(radius.y).max(1) as f64) <= tol
            }
            sch::Shape::Text(t) => seg_dist(q, t.at, t.at) <= tol.max(t.size as f64),
        }).map(PeSel::Shape);
    }
    for i in &part.footprint.items {
        if let pcb::Kind::Pad(p) = &i.kind
            && coppercraft_parts::tidy::pad_rect(p).inflate(tol as Coord).contains(q)
        {
            return Some(PeSel::Pad(p.name.clone()));
        }
    }
    part.footprint.items.iter().find(|i| match &i.kind {
        pcb::Kind::Track { a, b, width, .. } => seg_dist(q, *a, *b) <= tol + *width as f64 / 2.0,
        pcb::Kind::Arc { arc, .. } => (((q.x - arc.centre.x) as f64).hypot((q.y - arc.centre.y) as f64) - arc.radius as f64).abs() <= tol,
        pcb::Kind::Text(t) => seg_dist(q, t.at, t.at) <= tol * 3.0,
        pcb::Kind::Fill { a, b, angle, .. } => view::inside(&coppercraft_model::outline::fill_ring(*a, *b, *angle), q),
        pcb::Kind::Region { polygon, .. } => polygon.contains(q),
        _ => false,
    }).map(|i| PeSel::Item(i.id.0))
}

impl Shell {
    /// The open part and whether its symbol (not its footprint) is the active document.
    pub(in crate::shell) fn pe_active(&self) -> Option<(coppercraft_parts::Part, bool)> {
        let d = self.docs.get(self.active).filter(|d| d.index >= PART_DOC)?;
        Some((self.session.editing.get(d.index - PART_DOC)?.clone(), d.kind == DocKind::Schematic))
    }

    /// Whether a part's symbol or footprint tab is the active document.
    pub(in crate::shell) fn in_part_tab(&self) -> bool {
        self.docs.get(self.active).is_some_and(|d| d.index >= PART_DOC)
    }

    /// A part's symbol tab is the active document (its chords replace the schematic's).
    pub(in crate::shell) fn pe_symbol_active(&self) -> bool {
        self.docs.get(self.active).is_some_and(|d| d.index >= PART_DOC && d.kind == DocKind::Schematic)
    }

    /// `params` with the unit being drawn, for a multi-unit part.
    fn pe_unit(&self, part: &coppercraft_parts::Part, mut params: Value) -> Value {
        if !part.units.is_empty() {
            params["unit"] = json!(self.pn.pe.unit.min(part.unit_count()));
        }
        params
    }

    /// Document tabs for the parts open in the editor: symbol and footprint each.
    pub(in crate::shell) fn pe_docs(&self) -> Vec<(String, DocKind, usize)> {
        self.session.editing.iter().enumerate().flat_map(|(i, p)| {
            [(DocKind::Schematic, "Symbol"), (DocKind::Pcb, "Footprint")].into_iter()
                .filter(move |(kind, _)| !self.closed_part_tabs.iter().any(|(id, k)| id == &p.id && k == kind))
                .map(move |(kind, suffix)| (format!("{} {suffix}", p.id), kind, PART_DOC + i))
        }).collect()
    }

    /// Open a part for editing (`part.open` params) and show its symbol.
    pub(in crate::shell) fn pe_open(&mut self, params: Value) {
        match self.session.run("part.open", params) {
            Ok(v) => {
                let Some(id) = v["part"].as_str() else { return };
                self.closed_part_tabs.retain(|(hidden, _)| hidden != id);
                self.rebuild_docs();
                // Messages names the part and its tabs, not the command's raw result.
                let m = self.messages.note(super::super::msgs::Sev::Info, super::super::msgs::Kind::General, "", format!("opened {id} (its Symbol and Footprint tabs)"));
                m.source = "Edit Component".into();
                if let Some(note) = v["note"].as_str() {
                    self.messages.push(note.to_string());
                }
                self.pe_show(id, DocKind::Schematic);
            }
            Err(e) => {
                let m = self.messages.note(super::super::msgs::Sev::Error, super::super::msgs::Kind::General, "", e.to_string());
                m.source = "Edit Component".into();
            }
        }
    }

    fn pe_show(&mut self, id: &str, kind: DocKind) {
        let was_hidden = self.closed_part_tabs.iter().any(|(hidden, k)| hidden == id && *k == kind);
        if was_hidden {
            self.closed_part_tabs.retain(|(hidden, k)| hidden != id || *k != kind);
            self.rebuild_docs();
        }
        if let Some(i) = self.session.editing.iter().position(|p| p.id == id)
            && let Some(d) = self.docs.iter().position(|d| d.index == PART_DOC + i && d.kind == kind)
        {
            self.active = d;
            self.home.active = false;
            self.tool = super::super::tools::Tool::Select;
            self.pn.pe = PeState::default();
            self.show_panel("view.panel.properties");
        }
    }

    /// Run a part command on the active part, adding its id.
    fn pe_run(&mut self, id: &str, mut params: Value) -> Option<Value> {
        let (part, _) = self.pe_active()?;
        params["part"] = json!(part.id);
        self.engine(id, params)
    }

    /// Commands while a part document is active: its tools, Esc, Delete, Space and Save.
    pub(in crate::shell) fn pe_command(&mut self, command: &str) -> bool {
        if self.lib_command(command) {
            return true;
        }
        if let Some(id) = command.strip_prefix("part.edit:") {
            self.pe_open(json!({"part": id}));
            return true;
        }
        // File > New > Library > Schematic Library: a new part in the project's .cclib, shown as
        // its symbol, named Component_1 (then _2...) as Altium names a new library component.
        if matches!(command, "app.new.library.schematic_library" | "project.add_new_to_project.schematic_library") {
            let taken = |id: &str| self.session.library.get(id).is_some() || self.session.editing.iter().any(|p| p.id.eq_ignore_ascii_case(id));
            let id = (1..).map(|n| format!("Component_{n}")).find(|id| !taken(id)).expect("a free name");
            if self.engine("part.new", json!({"id": id, "prefix": "U"})).is_some() {
                self.pe_show(&id, DocKind::Schematic);
                self.pn.pe.tool = PeTool::Pin;
                self.messages.push(format!("New component {id}: place pins (P,P), body (P,R), lines (P,L) and text (P,T), then Save to the project library"));
            }
            return true;
        }
        // Datasheet land pattern review: `part.compare_land_pattern` (the open part) or `:ID`.
        if command == "part.compare_land_pattern" || command.starts_with("part.compare_land_pattern:") {
            let Some(id) = command.split_once(':').map(|x| x.1.to_string()).or_else(|| self.pe_active().map(|a| a.0.id)) else { return false };
            if let Some(v) = self.engine("part.compare_land_pattern", json!({"part": id})) {
                let id = v["part"].as_str().unwrap_or(&id).to_string();
                self.pe_show(&id, DocKind::Pcb);
                self.pn.pe.land = true;
                self.messages.push(format!("{id} against {} ({}); worst difference {} mm, ours minus the datasheet's", v["document"].as_str().unwrap_or(""), v["revision"].as_str().unwrap_or(""), v["worst_delta_mm"]));
                for l in v["table"].as_str().unwrap_or("").lines() {
                    self.messages.push(l.to_string());
                }
            }
            return true;
        }
        let Some((part, symbol)) = self.pe_active() else { return false };
        // Dev hook for the Pads per click field: `part.tool.count:4`.
        if let Some(n) = command.strip_prefix("part.tool.count:") {
            self.pn.pe.count = n.into();
            return true;
        }
        // Symbol From Pins: `part.pins.text:1,OUT,out|2,IN,in` (| for a new line).
        if let Some(t) = command.strip_prefix("part.pins.text:") {
            self.pn.pe.pin_table = Some(t.replace('|', "\n"));
            return true;
        }
        // The Footprint Wizard: `part.wizard`, `part.wizard:qfn`, `part.wizard.set:pins=32`, `part.wizard.generate`.
        if let Some(k) = command.strip_prefix("part.wizard:") {
            self.pn.pe.wizard = Some(Wizard::new(k));
            return true;
        }
        if let Some(kv) = command.strip_prefix("part.wizard.set:")
            && let (Some((k, v)), Some(w)) = (kv.split_once('='), self.pn.pe.wizard.as_mut())
        {
            if k == "density" {
                w.density = coppercraft_parts::ipc::Density::parse(v).unwrap_or_default();
            } else if let Some(c) = w.cells.iter_mut().find(|c| c.0 == k) {
                c.1 = v.into();
            }
            return true;
        }
        if let Some(t) = PeTool::SYMBOL.iter().chain(&PeTool::FOOTPRINT).find(|t| t.command() == command) {
            let st = &mut self.pn.pe;
            // Each pad tool starts from a size that suits it: a 0805-ish SMD pad, a header pad.
            match (st.tool == *t, t) {
                (false, PeTool::Pad) => (st.pad_w, st.pad_h) = ("1.5".into(), "0.6".into()),
                (false, PeTool::ThPad) => (st.pad_w, st.pad_h) = ("1.7".into(), "1.7".into()),
                _ => {}
            }
            st.tool = *t;
            st.points.clear();
            return true;
        }
        // Part A, Part B: `part.unit:2` shows unit 2 of the symbol.
        if let Some(n) = command.strip_prefix("part.unit:").and_then(|n| n.parse::<u32>().ok()) {
            self.pn.pe.unit = n.clamp(1, part.unit_count());
            self.pn.pe.sel = None;
            return true;
        }
        match command {
            "part.unit.add" => {
                if let Some(v) = self.pe_run("part.unit.add", json!({"copy": self.pn.pe.unit.min(part.unit_count())})) {
                    self.pn.pe.unit = v["unit"].as_u64().unwrap_or(1) as u32;
                    self.pn.pe.sel = None;
                }
            }
            "part.unit.remove" => {
                if self.pe_run("part.unit.remove", json!({"unit": self.pn.pe.unit})).is_some() {
                    self.pn.pe.unit = self.pn.pe.unit.saturating_sub(1).max(1);
                    self.pn.pe.sel = None;
                }
            }
            "app.cancel" => {
                if self.pn.pe.points.is_empty() {
                    self.pn.pe.tool = PeTool::Select;
                    self.pn.pe.sel = None;
                }
                self.pn.pe.points.clear();
            }
            "edit.rotate" => self.pn.pe.pin_angle = (self.pn.pe.pin_angle + 90.0) % 360.0,
            "edit.delete" | "edit.clear" => match self.pn.pe.sel.take() {
                Some(PeSel::Pin { part: owner, unit, index, number }) if owner == part.id => drop(self.pe_run("part.pin.remove", json!({"pin": number, "unit": unit, "index": index}))),
                Some(PeSel::Pin { .. }) => {}
                Some(PeSel::Shape(i)) => drop(self.pe_run("part.shape.remove", self.pe_unit(&part, json!({"index": i})))),
                Some(PeSel::Pad(n)) => drop(self.pe_run("part.pad.remove", json!({"pad": n}))),
                Some(PeSel::Item(id)) => drop(self.pe_run("part.item.remove", json!({"ids": [id]}))),
                None => {}
            },
            "app.save" | "app.save_as" | "part.save" => drop(self.pe_run("part.save", json!({}))),
            "part.courtyard.fit" => drop(self.pe_run("part.courtyard.fit", json!({}))),
            "part.wizard" => self.pn.pe.wizard = Some(Wizard::new("soic")),
            // The wizard starts from the part's own pins, as a table to edit, or empty.
            "part.pins" => {
                let sym = self.pe_active().map(|(p, _)| p.symbol.clone()).unwrap_or_default();
                self.pn.pe.pin_table = Some(if sym.pins.is_empty() { String::new() } else { coppercraft_parts::pintable::table_of(&sym) });
            }
            "part.pin_editor" => self.pn.pe.pin_editor = true,
            // Add in the Component Pin Editor: a passive pin on the shown unit, on the left
            // below its lowest left pin (or at the left of an empty symbol).
            "part.pin_editor.add" => {
                let unit = self.pn.pe.unit.min(part.unit_count());
                let left: Vec<Point> = unit_symbol(&part, unit).pins.iter().filter(|p| p.angle == 180.0).map(|p| p.hot()).collect();
                let at = left.iter().min_by_key(|p| p.y).map_or(pt(-400 * MIL, 0), |p| pt(p.x, p.y - 100 * MIL));
                let params = self.pe_unit(&part, json!({"at": [mils(at.x), mils(at.y)], "side": "left", "type": "passive", "increment": super::super::prefs::auto_increment().1}));
                if let Some(v) = self.pe_run("part.pin.add", params) {
                    self.pn.pe.sel = PeSel::added_pin(&part.id, &v);
                }
            }
            "part.pins.apply" => {
                if let Some(t) = self.pn.pe.pin_table.clone()
                    && self.pe_run("part.symbol.from_pins", json!({"table": t})).is_some()
                {
                    self.pn.pe.pin_table = None;
                    if let Some(d) = self.docs.get_mut(self.active) {
                        d.fit = Some(super::super::Fit::Objects);
                    }
                }
            }
            "part.wizard.generate" => {
                if let Some(w) = &self.pn.pe.wizard {
                    let params = json!({"kind": w.kind, "density": w.density.letter(), "dims": w.dims()});
                    if self.pe_run("part.footprint.generate", params).is_some() {
                        self.pn.pe.wizard = None;
                        if let Some(d) = self.docs.get_mut(self.active) {
                            d.fit = Some(super::super::Fit::Objects);
                        }
                    }
                }
            }
            "view.zoom_fit" | "view.fit_document" | "view.fit_all" => {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.fit = Some(super::super::Fit::Objects);
                }
            }
            "part.close" => {
                self.closed_part_tabs.retain(|(id, _)| id != &part.id);
                self.pe_run("part.close", json!({}));
                self.active = self.docs.iter().position(|d| d.index < PART_DOC).unwrap_or(0);
            }
            _ => {
                let _ = symbol;
                return false;
            }
        }
        true
    }

    /// A click on a part canvas at `raw` (document nm). False when no part document is active.
    pub(in crate::shell) fn pe_click(&mut self, raw: Point, left: bool, tol: Coord) -> bool {
        if self.lib_click(raw, left) {
            return true;
        }
        let Some((part, symbol)) = self.pe_active() else { return false };
        if !left {
            // Right click ends the shape being drawn (a polygon or bezier is made from its points), then the tool.
            if let Some(least) = self.pn.pe.tool.open_points()
                && self.pn.pe.points.len() >= least
            {
                let tool = self.pn.pe.tool;
                if !symbol {
                    // A footprint's solid region or keepout, as a polygon through the points.
                    let pts: Vec<Value> = self.pn.pe.points.iter().map(|q| json!([mms(q.x), mms(q.y)])).collect();
                    let shape = if tool == PeTool::Keepout { "keepout" } else { "region" };
                    if let Some(v) = self.pe_run("part.graphic.add", json!({"shape": shape, "points": pts})) {
                        self.pn.pe.sel = v["ids"][0].as_u64().map(PeSel::Item);
                    }
                    self.pn.pe.points.clear();
                    return true;
                }
                let pts: Vec<Value> = self.pn.pe.points.iter().map(|q| json!([mils(q.x), mils(q.y)])).collect();
                let kind = if tool == PeTool::Polygon { "polygon" } else { "bezier" };
                // A bezier keeps whole curves: 4, 7, 10... points.
                let keep = if kind == "bezier" { 1 + (pts.len() - 1) / 3 * 3 } else { pts.len() };
                let p = self.pe_unit(&part, json!({"shape": kind, "points": &pts[..keep], "filled": kind == "polygon"}));
                if let Some(v) = self.pe_run("part.shape.add", p) {
                    self.pn.pe.sel = v["index"].as_u64().map(|i| PeSel::Shape(i as usize));
                }
                self.pn.pe.points.clear();
                return true;
            }
            if self.pn.pe.points.is_empty() {
                self.pn.pe.tool = PeTool::Select;
            }
            self.pn.pe.points.clear();
            return true;
        }
        let at = snap(raw, if symbol { 50 * MIL } else { 50_000 });
        let st = &mut self.pn.pe;
        match st.tool {
            PeTool::Select => st.sel = pick(&part, symbol, raw, tol, st.unit),
            PeTool::Pin => {
                let p = json!({"at": [mils(at.x), mils(at.y)], "angle": st.pin_angle, "type": st.pin_type, "increment": super::super::prefs::auto_increment().1});
                let p = self.pe_unit(&part, p);
                if let Some(v) = self.pe_run("part.pin.add", p) {
                    self.pn.pe.sel = PeSel::added_pin(&part.id, &v);
                }
            }
            PeTool::Line | PeTool::Rect | PeTool::Silk | PeTool::Courtyard => {
                st.points.push(at);
                if st.points.len() == 2 {
                    let (a, b) = (st.points[0], st.points[1]);
                    st.points.clear();
                    if a != b {
                        let shape = if st.tool == PeTool::Rect { "rect" } else { "line" };
                        let (ab, cmd) = if symbol { (json!([[mils(a.x), mils(a.y)], [mils(b.x), mils(b.y)]]), "part.shape.add") } else { (json!([[mms(a.x), mms(a.y)], [mms(b.x), mms(b.y)]]), "part.graphic.add") };
                        let mut p = json!({"shape": shape, "a": ab[0], "b": ab[1]});
                        if !symbol {
                            p["layer"] = json!(if st.tool == PeTool::Courtyard { "courtyard" } else { "silk" });
                        }
                        let line = st.tool == PeTool::Line || !symbol;
                        let p = if symbol { self.pe_unit(&part, p) } else { p };
                        self.pe_run(cmd, p);
                        // Lines chain on from where the last one ended, as Altium's do.
                        if line {
                            self.pn.pe.points.push(b);
                        }
                    }
                }
            }
            PeTool::Polygon | PeTool::Bezier | PeTool::Region | PeTool::Keepout => st.points.push(at),
            PeTool::Fill => {
                st.points.push(at);
                if let [a, b] = st.points[..] {
                    st.points.clear();
                    if a.x != b.x && a.y != b.y
                        && let Some(v) = self.pe_run("part.graphic.add", json!({"shape": "fill", "a": [mms(a.x), mms(a.y)], "b": [mms(b.x), mms(b.y)]}))
                    {
                        self.pn.pe.sel = v["ids"][0].as_u64().map(PeSel::Item);
                    }
                }
            }
            PeTool::RoundRect | PeTool::Ellipse => {
                st.points.push(at);
                if let [a, b] = st.points[..] {
                    st.points.clear();
                    let p = if st.tool == PeTool::Ellipse {
                        json!({"shape": "ellipse", "centre": [mils(a.x), mils(a.y)], "radius": [mils((b.x - a.x).abs().max(MIL)), mils((b.y - a.y).abs().max(MIL))]})
                    } else {
                        json!({"shape": "round_rect", "a": [mils(a.x), mils(a.y)], "b": [mils(b.x), mils(b.y)]})
                    };
                    if a != b {
                        let p = self.pe_unit(&part, p);
                        if let Some(v) = self.pe_run("part.shape.add", p) {
                            self.pn.pe.sel = v["index"].as_u64().map(|i| PeSel::Shape(i as usize));
                        }
                    }
                }
            }
            PeTool::Arc => {
                st.points.push(at);
                if st.points.len() == 3 {
                    let (c, s, e) = (st.points[0], st.points[1], st.points[2]);
                    st.points.clear();
                    let r = ((s.x - c.x) as f64).hypot((s.y - c.y) as f64) as Coord;
                    let ang = |q: Point| ((q.y - c.y) as f64).atan2((q.x - c.x) as f64).to_degrees().rem_euclid(360.0).round();
                    if r > 0 {
                        let end = if s == e { ang(s) + 360.0 } else { ang(e) };
                        if !symbol {
                            self.pe_run("part.graphic.add", json!({"shape": "arc", "centre": [mms(c.x), mms(c.y)], "radius": mms(r), "start": ang(s), "end": end, "layer": "silk"}));
                        } else {
                            let p = self.pe_unit(&part, json!({"shape": "arc", "centre": [mils(c.x), mils(c.y)], "radius": mils(r), "start": ang(s), "end": end}));
                            self.pe_run("part.shape.add", p);
                        }
                    }
                }
            }
            PeTool::Text if !symbol => {
                // Footprint text goes on the top overlay, 1 mm high.
                let p = json!({"shape": "text", "at": [mms(at.x), mms(at.y)], "text": st.text, "angle": (st.pin_angle + 180.0) % 180.0, "layer": "silk"});
                if let Some(v) = self.pe_run("part.graphic.add", p) {
                    self.pn.pe.sel = v["ids"][0].as_u64().map(PeSel::Item);
                }
            }
            PeTool::Text => {
                // Space turns text between across and up the page.
                let p = json!({"shape": "text", "at": [mils(at.x), mils(at.y)], "text": st.text, "angle": (st.pin_angle + 180.0) % 180.0});
                let p = self.pe_unit(&part, p);
                if let Some(v) = self.pe_run("part.shape.add", p) {
                    self.pn.pe.sel = v["index"].as_u64().map(|i| PeSel::Shape(i as usize));
                }
            }
            PeTool::Pad | PeTool::ThPad => {
                let num = |s: &str| s.trim().parse::<f64>().ok().filter(|v| *v > 0.0);
                let (Some(w), Some(h)) = (num(&st.pad_w), num(&st.pad_h)) else {
                    self.messages.push("Pad size must be numbers in mm, such as 1.5 and 0.6".into());
                    return true;
                };
                let count = st.count.trim().parse::<usize>().unwrap_or(1).max(1);
                let mut p = json!({"at": [mms(at.x), mms(at.y)], "size": [format!("{w}mm"), format!("{h}mm")]});
                if st.tool == PeTool::ThPad {
                    p["hole"] = json!(format!("{}mm", num(&st.hole).unwrap_or(1.0)));
                }
                if count > 1 {
                    p["count"] = json!(count);
                    p["pitch"] = json!([format!("{}mm", num(&st.pitch).unwrap_or(2.54)), "0mm"]);
                    self.pe_run("part.pad.array", p);
                } else if let Some(v) = self.pe_run("part.pad.add", p) {
                    self.pn.pe.sel = v["pad"].as_str().map(|n| PeSel::Pad(n.into()));
                }
            }
        }
        true
    }

    /// The canvas of a part document. False when the active document is not a part.
    pub(in crate::shell) fn pe_canvas(&mut self, ui: &mut Ui, wheel_over_panel: bool) -> bool {
        let Some((part, symbol)) = self.pe_active() else { return false };
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let doc = &mut self.docs[self.active];
        if doc.fit.take().is_some() {
            let sym = unit_symbol(&part, self.pn.pe.unit);
            let ext = if symbol { symbol_extent(sym) } else { footprint_extent(&part.footprint) };
            // An empty or tiny part still shows a useful area round the origin.
            let (w, h) = if symbol { (300 * MIL, 200 * MIL) } else { (3_000_000, 2_000_000) };
            let ext = ext.union(coppercraft_model::geom::Rect::new(pt(-w, -h), pt(w, h)));
            // A symbol's body fills about 60% of the free canvas, with its pins and text still in view.
            let body = if symbol { symbol_extent(&sch::Symbol { pins: vec![], ..sym.clone() }) } else { ext };
            let free = super::super::docking::uncovered().map(|f| f.intersect(rect)).filter(|f| f.width() > 100.0 && f.height() > 100.0).unwrap_or(rect);
            let mil = |c: i64| c as f32 / view::NM_PER_MIL;
            let fill = |r: coppercraft_model::geom::Rect, part: f32| (free.width() * part / mil(r.width()).max(1.0)).min(free.height() * part / mil(r.height()).max(1.0));
            doc.zoom = if symbol { fill(body, 0.6).min(fill(ext, 0.9)) } else { fill(ext, 1.0 / 1.3) };
            let off = (free.center() - rect.center()) / doc.zoom;
            doc.centre = pos2(mil(ext.centre().x) - off.x, mil(ext.centre().y) + off.y);
        }
        if resp.dragged_by(egui::PointerButton::Secondary) {
            doc.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / doc.zoom;
        }
        let xf = view::Xf { screen: rect.center(), centre: doc.centre, zoom: doc.zoom };
        if !wheel_over_panel && let Some(hover) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let before = xf.world(hover);
                doc.zoom = (doc.zoom * (1.0 + scroll * 0.002)).clamp(0.005, 50.0);
                let after = view::Xf { zoom: doc.zoom, ..xf }.world(hover);
                doc.centre += vec2((before.x - after.x) as f32, (before.y - after.y) as f32) / view::NM_PER_MIL;
            }
        }
        let xf = view::Xf { screen: rect.center(), centre: doc.centre, zoom: doc.zoom };
        let doc: &Doc = &self.docs[self.active];
        let to_screen = |d: &Doc, w: Pos2| rect.center() + vec2(w.x - d.centre.x, d.centre.y - w.y) * d.zoom;
        let p = ui.painter_at(rect);
        let (bg, line) = if symbol { (Color32::from_rgb(0xFF, 0xFC, 0xF8), Color32::from_gray(0xE4)) } else { (Color32::from_gray(0x1C), Color32::from_gray(0x30)) };
        p.rect_filled(rect, 0.0, bg);
        grid(&p, rect, doc, if symbol { 100.0 } else { 1000.0 / 25.4 }, line, &to_screen);
        // The origin, which becomes the part's handle when it is placed.
        let o = xf.p(Point::default());
        let oc = if symbol { Color32::from_rgb(0x80, 0x00, 0x00) } else { Color32::WHITE };
        p.line_segment([o - vec2(10.0, 0.0), o + vec2(10.0, 0.0)], Stroke::new(1.0, oc));
        p.line_segment([o - vec2(0.0, 10.0), o + vec2(0.0, 10.0)], Stroke::new(1.0, oc));
        let hl = Stroke::new(2.0, Color32::from_rgb(0x30, 0xA0, 0xFF));
        let sel = self.pn.pe.sel.clone();
        if symbol {
            let sym = unit_symbol(&part, self.pn.pe.unit);
            view::symbol_ghost(&p, &xf, sym, &Placement::default());
            for s in &sym.shapes {
                if let sch::Shape::Text(t) = s {
                    sym_text(&p, &xf, t, Color32::from_rgb(0x00, 0x00, 0x80));
                }
            }
            for (index, pin) in sym.pins.iter().enumerate() {
                // Hidden pins are drawn faintly so they can still be picked and edited.
                if pin.hidden {
                    p.line_segment([xf.p(pin.at), xf.p(pin.hot())], Stroke::new(1.0, Color32::from_gray(0xB0)));
                }
                // The number above the middle of the pin line, and a mark on the electrical end.
                let mid = xf.p(Point { x: (pin.at.x + pin.hot().x) / 2, y: (pin.at.y + pin.hot().y) / 2 });
                // The same size and place as on a sheet: 60 mil, above a horizontal pin, left of a vertical one.
                let (off, align) = if (pin.angle - 90.0).abs() % 180.0 < 1.0 { (vec2(-xf.len(20 * MIL), 0.0), Align2::RIGHT_CENTER) } else { (vec2(0.0, 0.0), Align2::CENTER_BOTTOM) };
                p.text(mid + off, align, &pin.number, FontId::proportional(xf.len(60 * MIL).max(6.0)), Color32::from_gray(0x20));
                let h = xf.p(pin.hot());
                p.circle_stroke(h, 3.0, Stroke::new(1.0, Color32::from_rgb(0x00, 0x60, 0xC0)));
                if matches!(&sel, Some(PeSel::Pin { part: owner, unit, index: selected, number }) if *owner == part.id && *unit == self.pn.pe.unit && *selected == index && *number == pin.number) {
                    p.line_segment([xf.p(pin.at), h], hl);
                }
            }
            if let Some(PeSel::Shape(i)) = &sel
                && let Some(s) = sym.shapes.get(*i)
            {
                match s {
                    sch::Shape::Text(t) => drop(p.circle_stroke(xf.p(t.at), 4.0, hl)),
                    sch::Shape::Line { a, b, .. } => drop(p.line_segment([xf.p(*a), xf.p(*b)], hl)),
                    sch::Shape::Rect { a, b, .. } | sch::Shape::RoundRect { a, b, .. } => drop(p.rect_stroke(egui::Rect::from_two_pos(xf.p(*a), xf.p(*b)), 0.0, hl, egui::StrokeKind::Middle)),
                    sch::Shape::Arc { arc, .. } => drop(p.circle_stroke(xf.p(arc.centre), xf.len(arc.radius), hl)),
                    sch::Shape::Polyline { points, .. } => drop(p.add(egui::Shape::line(points.iter().map(|q| xf.p(*q)).collect(), hl))),
                    sch::Shape::Polygon { points, .. } => drop(p.add(egui::Shape::closed_line(points.iter().map(|q| xf.p(*q)).collect(), hl))),
                    sch::Shape::Bezier { points, .. } => drop(p.add(egui::Shape::line(sch::bezier(points).into_iter().map(|q| xf.p(q)).collect(), hl))),
                    sch::Shape::Ellipse { centre, radius, .. } => drop(p.add(egui::Shape::ellipse_stroke(xf.p(*centre), vec2(xf.len(radius.x), xf.len(radius.y)), hl))),
                }
            }
        } else {
            let c = pcb::Component { part: Default::default(), id: coppercraft_model::Id(0), origin: None, designator: format!("{}?", part.prefix), placement: Default::default(), footprint: part.footprint.clone(), params: vec![], unique_id: String::new(), locked: false };
            let b = pcb::Board { components: vec![c].into_iter().map(Into::into).collect(), ..Default::default() };
            // Drawn in this order: mask and paste, copper, then silk and courtyard on top.
            let layers = [pcb::Layer::TopSolder, pcb::Layer::TopPaste, pcb::Layer::Mechanical(13), pcb::Layer::KeepOut, pcb::Layer::Copper(0), pcb::Layer::MultiLayer, pcb::Layer::TopOverlay, pcb::Layer::COURTYARD];
            let looks: Vec<view::LayerLook> = layers.iter().map(|l| view::LayerLook { layer: *l, color: view::layer_color(*l, 2), visible: !matches!(l, pcb::Layer::TopSolder | pcb::Layer::TopPaste) }).collect();
            view::board(&p, &xf, &b, &looks, pcb::Layer::Copper(0), None);
            // The datasheet's recommended pads as outlines over ours, to see the difference.
            if self.pn.pe.land {
                let ds = Color32::from_rgb(0xFF, 0xB0, 0x20);
                for q in coppercraft_parts::datasheet::recorded_pads(&part) {
                    let nm = |v: f64| (v * 1e6) as Coord;
                    let r = egui::Rect::from_two_pos(xf.p(pt(nm(q.x - q.w / 2.0), nm(q.y - q.h / 2.0))), xf.p(pt(nm(q.x + q.w / 2.0), nm(q.y + q.h / 2.0))));
                    p.rect_stroke(r, 0.0, Stroke::new(1.5, ds), egui::StrokeKind::Middle);
                    p.text(r.center_top() - vec2(0.0, 2.0), Align2::CENTER_BOTTOM, format!("DS {}", q.name), FontId::proportional(11.0), ds);
                }
            }
            for i in &part.footprint.items {
                let on = match (&sel, &i.kind) {
                    (Some(PeSel::Pad(n)), pcb::Kind::Pad(q)) => q.name == *n,
                    (Some(PeSel::Item(id)), _) => i.id.0 == *id,
                    _ => false,
                };
                if !on {
                    continue;
                }
                match &i.kind {
                    pcb::Kind::Pad(q) => {
                        let r = coppercraft_parts::tidy::pad_rect(q);
                        p.rect_stroke(egui::Rect::from_two_pos(xf.p(r.min), xf.p(r.max)), 0.0, hl, egui::StrokeKind::Outside);
                    }
                    pcb::Kind::Track { a, b, .. } => drop(p.line_segment([xf.p(*a), xf.p(*b)], hl)),
                    pcb::Kind::Arc { arc, .. } => drop(p.circle_stroke(xf.p(arc.centre), xf.len(arc.radius), hl)),
                    pcb::Kind::Fill { a, b, angle, .. } => drop(p.add(egui::Shape::closed_line(coppercraft_model::outline::fill_ring(*a, *b, *angle).into_iter().map(|q| xf.p(q)).collect(), hl))),
                    pcb::Kind::Region { polygon, .. } => drop(p.add(egui::Shape::closed_line(polygon.outline.iter().map(|q| xf.p(*q)).collect(), hl))),
                    pcb::Kind::Text(t) => drop(p.circle_stroke(xf.p(t.at), 4.0, hl)),
                    _ => {}
                }
            }
        }
        // Clicks, and a preview of what the next click makes.
        let hover = self.dev.cursor.or_else(|| resp.hover_pos().map(|s| xf.world(s)));
        self.cursor_mils = hover.map(|h| pos2(h.x as f32 / view::NM_PER_MIL, h.y as f32 / view::NM_PER_MIL));
        let tol = (6.0 / xf.zoom * view::NM_PER_MIL) as Coord;
        if let Some(h) = resp.interact_pointer_pos().map(|s| xf.world(s)) {
            if resp.clicked() {
                self.pe_click(h, true, tol);
            } else if resp.secondary_clicked() {
                self.pe_click(h, false, tol);
            }
        }
        if let Some(h) = hover {
            self.pe_preview(&p, &xf, symbol, snap(h, if symbol { 50 * MIL } else { 50_000 }));
        }
        self.pe_toolbar(ui, rect, symbol, &part);
        if symbol {
            self.pe_pin_table(ui.ctx(), rect);
            self.pe_pin_editor(ui.ctx(), &part);
        } else {
            self.pe_wizard(ui.ctx(), rect);
        }
        self.lib_overlay(ui, rect, &part, symbol);
        true
    }

    /// The Component Pin Editor: every pin of every unit in one table, as Altium's. A cell
    /// applies on Enter or when it loses focus (part.pin.set), so each change is one undo step.
    fn pe_pin_editor(&mut self, ctx: &egui::Context, part: &coppercraft_parts::Part) {
        if !self.pn.pe.pin_editor {
            return;
        }
        let mut open = true;
        let (mut set, mut remove, mut add, mut pick) = (None, None, false, None);
        crate::shell::dialog::window(ctx, "Component Pin Editor", crate::shell::dialog::Size::Medium).open(&mut open).show(ctx, |ui| {
            let units = part.unit_count();
            let pins: Vec<_> = (1..=units).flat_map(|u| unit_symbol(part, u).pins.iter().enumerate().map(move |(index, pin)| (u, index, pin))).collect();
            egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("pe_pin_editor").striped(true).num_columns(9).show(ui, |ui| {
                    for h in ["Designator", "Name", "Type", "Owner", "Show", "Length (mil)", "Points", "Pad", ""] {
                        ui.weak(h);
                    }
                    ui.end_row();
                    for (u, index, pin) in &pins {
                        let n = &pin.number;
                        for (key, now, w) in [("number", n.clone(), 60.0), ("name", pin.name.clone(), 110.0)] {
                            if let Some(v) = super::cell(ui, &mut self.pn.pe.cells, format!("pins.{u}.{index}.{key}"), &now, w) {
                                set = Some((*u, *index, n.clone(), json!({key: v})));
                            }
                        }
                        let now = coppercraft_parts::pin_type_name(pin.electrical);
                        egui::ComboBox::from_id_salt(("pe_pins_type", u, index)).width(90.0).selected_text(now).show_ui(ui, |ui| {
                            for t in PIN_TYPES {
                                if ui.selectable_label(now == t, t).clicked() {
                                    set = Some((*u, *index, n.clone(), json!({"type": t})));
                                }
                            }
                        });
                        ui.label(if units > 1 { unit_letter(*u).to_string() } else { String::new() });
                        let mut show = !pin.hidden;
                        if ui.checkbox(&mut show, "").changed() {
                            set = Some((*u, *index, n.clone(), json!({"hidden": !show})));
                        }
                        if let Some(v) = super::cell(ui, &mut self.pn.pe.cells, format!("pins.{u}.{index}.length"), &mil_num(pin.length), 50.0) {
                            set = Some((*u, *index, n.clone(), json!({"length": format!("{v}mil")})));
                        }
                        egui::ComboBox::from_id_salt(("pe_pins_side", u, index)).width(60.0).selected_text(side(pin.angle)).show_ui(ui, |ui| {
                            for a in [0.0, 90.0, 180.0, 270.0] {
                                if ui.selectable_label(pin.angle == a, side(a)).clicked() {
                                    set = Some((*u, *index, n.clone(), json!({"angle": a})));
                                }
                            }
                        });
                        // The footprint pad this pin lands on, by name, as Altium's pin-to-pad map.
                        if pad(part, n).is_some() { ui.label("yes") } else { ui.colored_label(solidcraft_theme::Tokens::get().error, "none") }.on_hover_text("A pad of the same name in the footprint");
                        ui.horizontal(|ui| {
                            if ui.small_button("Select").on_hover_text("Select it on the symbol").clicked() {
                                pick = Some((*u, *index, n.clone()));
                            }
                            if ui.small_button("Remove").clicked() {
                                remove = Some((*u, *index, n.clone()));
                            }
                        });
                        ui.end_row();
                    }
                });
            });
            ui.horizontal(|ui| {
                if ui.button("Add").on_hover_text("A new pin on the shown part, below the lowest left pin (part.pin.add)").clicked() {
                    add = true;
                }
                ui.weak(format!("{} pins. Each change applies at once and undoes with Ctrl+Z.", pins.len()));
            });
        });
        self.pn.pe.pin_editor = open;
        if let Some((u, index, n, mut p)) = set {
            p["pin"] = json!(n);
            p["unit"] = json!(u);
            p["index"] = json!(index);
            let new = p["number"].as_str().map(str::to_string);
            if self.pe_run("part.pin.set", p).is_some()
                && let Some(m) = new
                && self.pn.pe.sel == Some(PeSel::Pin { part: part.id.clone(), unit: u, index, number: n })
            {
                self.pn.pe.sel = Some(PeSel::Pin { part: part.id.clone(), unit: u, index, number: m });
            }
        }
        if let Some((u, index, n)) = remove
            && self.pe_run("part.pin.remove", json!({"pin": n, "unit": u, "index": index})).is_some()
            && let Some(PeSel::Pin { part: owner, unit, index: selected, .. }) = &mut self.pn.pe.sel
            && *owner == part.id && *unit == u
        {
            match (*selected).cmp(&index) {
                std::cmp::Ordering::Equal => self.pn.pe.sel = None,
                std::cmp::Ordering::Greater => *selected -= 1,
                std::cmp::Ordering::Less => {}
            }
        }
        if add {
            self.pe_command("part.pin_editor.add");
        }
        if let Some((unit, index, number)) = pick {
            self.pe_select_pin_row(&part.id, unit, index, number);
        }
    }

    fn pe_select_pin_row(&mut self, part: &str, unit: u32, index: usize, number: String) {
        self.pn.pe.unit = unit;
        self.pn.pe.sel = Some(PeSel::Pin { part: part.into(), unit, index, number });
    }

    /// The Symbol From Pins window: paste a datasheet pin table, see the box symbol, apply it.
    fn pe_pin_table(&mut self, ctx: &egui::Context, _canvas: egui::Rect) {
        use coppercraft_parts::pintable::{self as pt, side_of, side_word, type_word};
        let Some(text) = self.pn.pe.pin_table.as_mut() else { return };
        let (mut open, mut apply) = (true, false);
        let rows = pt::parse_table(text);
        let made = rows.clone().and_then(|rows| pt::symbol(&rows));
        crate::shell::dialog::window(ctx, "Symbol From Pins", crate::shell::dialog::Size::Medium).open(&mut open).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(380.0);
                    ui.label("Paste the pin table as CSV or TSV, one pin a line:\nnumber, name, type, side. Type is in, out, bidir, power,\npassive, oc or hiz; side (left, right, top, bottom) is\noptional. A header row and quoted cells are fine.");
                    ui.add(egui::TextEdit::multiline(text).code_editor().desired_rows(12).desired_width(380.0).hint_text("number, name, type, side\n1,OUT,out\n2,V-,power\n3,IN+,in\n4,IN-,in\n5,V+,power"));
                    ui.add_space(4.0);
                    ui.strong("Pins");
                    egui::ScrollArea::vertical().max_height(190.0).auto_shrink([false, true]).show(ui, |ui| match (&rows, &made) {
                        (Ok(rows), Ok(sym)) => {
                            egui::Grid::new("pe_pin_rows").striped(true).num_columns(4).min_col_width(50.0).show(ui, |ui| {
                                for h in ["Pin", "Name", "Type", "Side"] {
                                    ui.weak(h);
                                }
                                ui.end_row();
                                for r in rows {
                                    // The side the layout chose, marked when the table gave none.
                                    let at = sym.pins.iter().find(|p| p.number == r.number).map(|p| side_word(side_of(p.angle))).unwrap_or("");
                                    ui.label(&r.number);
                                    ui.label(&r.name);
                                    ui.label(type_word(r.kind));
                                    if r.side.is_some() { ui.label(at) } else { ui.weak(format!("{at} (auto)")) };
                                    ui.end_row();
                                }
                            });
                        }
                        _ => drop(ui.weak("The pins appear here as the table reads.")),
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(400.0, 460.0), Sense::hover());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 4.0, Color32::from_rgb(0xFF, 0xFC, 0xF8));
                    match &made {
                        Ok(sym) => {
                            let ext = symbol_extent(sym);
                            let mil = |c: i64| c as f32 / view::NM_PER_MIL;
                            let zoom = (rect.width() / (mil(ext.width()) * 1.15)).min(rect.height() / (mil(ext.height()) * 1.15));
                            let xf = view::Xf { screen: rect.center(), centre: pos2(mil(ext.centre().x), mil(ext.centre().y)), zoom };
                            view::symbol_ghost(&p, &xf, sym, &Placement::default());
                            let side = |a: f64| sym.pins.iter().filter(|x| x.angle == a).count();
                            ui.label(format!("{} pins: {} left, {} right, {} top, {} bottom", sym.pins.len(), side(180.0), side(0.0), side(90.0), side(270.0)));
                            ui.weak("300 mil pins on the 100 mil grid, grouped by type.");
                        }
                        Err(e) if text.trim().is_empty() => drop(ui.weak(e)),
                        Err(e) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(made.is_ok(), egui::Button::new("Replace Symbol")).on_hover_text("Replace this part's symbol (part.symbol.from_pins)").clicked() {
                            apply = true;
                        }
                        if ui.button("Clear").clicked() {
                            text.clear();
                        }
                    });
                });
            });
        });
        if !open {
            self.pn.pe.pin_table = None;
        } else if apply {
            self.pe_command("part.pins.apply");
        }
    }

    /// The Footprint Wizard window: a package kind, its datasheet numbers and a live preview.
    fn pe_wizard(&mut self, ctx: &egui::Context, canvas: egui::Rect) {
        let Some(w) = self.pn.pe.wizard.as_mut() else { return };
        let (mut open, mut generate, mut kind) = (true, false, None);
        let dims = w.dims();
        let made = coppercraft_parts::ipc::generate_at(&w.kind, &dims, w.density);
        crate::shell::dialog::window(ctx, "Footprint Wizard", crate::shell::dialog::Size::Medium).open(&mut open).show(ctx, |ui| {
            ui.label("Numbers from the datasheet's package drawing, in mm.\nA range is min, max. Blank uses the JEDEC outline.");
            egui::ComboBox::from_label("Package").selected_text(w.kind.to_uppercase()).show_ui(ui, |ui| {
                for (k, help, _) in coppercraft_parts::ipc::KINDS {
                    if ui.selectable_label(w.kind == *k, k.to_uppercase()).on_hover_text(*help).clicked() {
                        kind = Some(*k);
                    }
                }
            });
            use coppercraft_parts::ipc::Density;
            ui.horizontal(|ui| {
                ui.label("Density").on_hover_text(coppercraft_parts::ipc::describe("density"));
                for (d, tip) in [(Density::Most, "Most copper: hand soldering, wave, rework"), (Density::Nominal, "Nominal: reflow on most boards"), (Density::Least, "Least copper: dense boards")] {
                    ui.selectable_value(&mut w.density, d, format!("{} {}", d.letter(), d.name())).on_hover_text(tip);
                }
            });
            egui::Grid::new("wizard_dims").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                for (k, t) in &mut w.cells {
                    if let Some((_, label)) = crate::shell::part_wizard::EP_FIELDS.iter().find(|(key, _)| key == k) {
                        ui.label(*label);
                    } else {
                        ui.label(*k).on_hover_text(coppercraft_parts::ipc::describe(k));
                    }
                    ui.add(egui::TextEdit::singleline(t).desired_width(140.0).hint_text("default"));
                    ui.end_row();
                }
            });
            let (rect, _) = ui.allocate_exact_size(vec2(340.0, 220.0), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 4.0, Color32::from_gray(0x1C));
            match &made {
                Ok((fp, rec)) => {
                    let ext = footprint_extent(fp);
                    let mil = |c: i64| c as f32 / view::NM_PER_MIL;
                    let zoom = (rect.width() / (mil(ext.width()) * 1.2)).min(rect.height() / (mil(ext.height()) * 1.2));
                    let xf = view::Xf { screen: rect.center(), centre: pos2(mil(ext.centre().x), mil(ext.centre().y)), zoom };
                    let c = pcb::Component { part: Default::default(), id: coppercraft_model::Id(0), origin: None, designator: "U?".into(), placement: Default::default(), footprint: fp.clone(), params: vec![], unique_id: String::new(), locked: false };
                    let b = pcb::Board { components: vec![c].into_iter().map(Into::into).collect(), ..Default::default() };
                    let layers = [pcb::Layer::Copper(0), pcb::Layer::MultiLayer, pcb::Layer::TopPaste, pcb::Layer::TopOverlay, pcb::Layer::COURTYARD];
                    let looks: Vec<view::LayerLook> = layers.iter().map(|l| view::LayerLook { layer: *l, color: view::layer_color(*l, 2), visible: true }).collect();
                    view::board(&p, &xf, &b, &looks, pcb::Layer::Copper(0), None);
                    // Paste windows over an exposed pad, outlined so they show on the copper.
                    for i in &fp.items {
                        if let pcb::Kind::Fill { layer: pcb::Layer::TopPaste, a, b, .. } = &i.kind {
                            p.rect_stroke(egui::Rect::from_two_pos(xf.p(*a), xf.p(*b)), 0.0, Stroke::new(1.0, Color32::from_gray(0xE0)), egui::StrokeKind::Inside);
                        }
                    }
                    let pads = fp.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).count();
                    ui.strong(format!("{} ({pads} pads)", fp.name));
                    ui.small(format!("Used: {}", rec["dims"]));
                    ui.small(rec["standard"].as_str().unwrap_or_default());
                }
                Err(e) => drop(ui.colored_label(solidcraft_theme::Tokens::get().error, e)),
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(made.is_ok(), egui::Button::new("Generate")).on_hover_text("Replace this footprint (part.footprint.generate); the numbers are kept in the part for review").clicked() {
                    generate = true;
                }
            });
        });
        if let Some(k) = kind {
            let density = w.density;
            *w = Wizard { density, ..Wizard::new(k) };
        }
        if !open {
            self.pn.pe.wizard = None;
        } else if generate {
            self.pe_command("part.wizard.generate");
        }
    }

    fn pe_preview(&self, p: &egui::Painter, xf: &view::Xf, symbol: bool, at: Point) {
        let st = &self.pn.pe;
        let ink = if symbol { Color32::from_rgb(0x00, 0x00, 0x80) } else { Color32::WHITE };
        let s = Stroke::new(1.0, ink);
        match st.tool {
            PeTool::Select => {}
            PeTool::Pin => {
                let body = Point::polar(at, 200 * MIL, st.pin_angle + 180.0);
                p.line_segment([xf.p(body), xf.p(at)], Stroke::new(2.0, ink));
                p.circle_stroke(xf.p(at), 3.0, s);
            }
            PeTool::Line | PeTool::Silk | PeTool::Courtyard => {
                if let Some(a) = st.points.first() {
                    p.line_segment([xf.p(*a), xf.p(at)], s);
                }
            }
            PeTool::Rect | PeTool::RoundRect | PeTool::Fill => {
                if let Some(a) = st.points.first() {
                    let round = if st.tool == PeTool::RoundRect { xf.len(20 * MIL) } else { 0.0 };
                    p.rect_stroke(egui::Rect::from_two_pos(xf.p(*a), xf.p(at)), round, s, egui::StrokeKind::Middle);
                }
            }
            PeTool::Ellipse => {
                if let Some(c) = st.points.first() {
                    p.add(egui::Shape::ellipse_stroke(xf.p(*c), vec2(xf.len((at.x - c.x).abs()), xf.len((at.y - c.y).abs())), s));
                }
            }
            PeTool::Polygon | PeTool::Bezier | PeTool::Region | PeTool::Keepout => {
                let mut pts: Vec<Pos2> = st.points.iter().chain([&at]).map(|q| xf.p(*q)).collect();
                if st.tool != PeTool::Bezier && pts.len() > 2 {
                    pts.push(pts[0]);
                }
                if pts.len() > 1 {
                    p.extend(egui::Shape::dashed_line(&pts, s, 6.0, 3.0));
                }
                for q in &st.points {
                    p.circle_stroke(xf.p(*q), 3.0, s);
                }
            }
            PeTool::Arc => match st.points.as_slice() {
                [c] => drop(p.circle_stroke(xf.p(*c), xf.p(*c).distance(xf.p(at)), s)),
                [c, a] => {
                    let r = ((a.x - c.x) as f64).hypot((a.y - c.y) as f64) as Coord;
                    let ang = |q: Point| ((q.y - c.y) as f64).atan2((q.x - c.x) as f64).to_degrees();
                    let arc = Arc::from_angles(*c, r, ang(*a), ang(at));
                    let pts: Vec<Pos2> = (0..=32).map(|k| xf.p(Point::polar(arc.centre, r, arc.start + arc.sweep * k as f64 / 32.0))).collect();
                    p.add(egui::Shape::line(pts, s));
                }
                _ => {}
            },
            PeTool::Text => {
                let t = sch::Text { at, text: st.text.clone(), size: if symbol { 50 * MIL } else { 1_000_000 }, angle: (st.pin_angle + 180.0) % 180.0, justify: sch::Justify::BottomLeft, font: Default::default() };
                sym_text(p, xf, &t, ink);
            }
            PeTool::Pad | PeTool::ThPad => {
                let num = |v: &str| v.trim().parse::<f64>().unwrap_or(1.0);
                let (w, h) = ((num(&st.pad_w) * 1e6) as Coord, (num(&st.pad_h) * 1e6) as Coord);
                let n = st.count.trim().parse::<i64>().unwrap_or(1).clamp(1, 200);
                let pitch = (num(&st.pitch) * 1e6) as Coord;
                for k in 0..n {
                    let c = at + pt(pitch * k, 0);
                    p.rect_stroke(egui::Rect::from_two_pos(xf.p(c - pt(w / 2, h / 2)), xf.p(c + pt(w / 2, h / 2))), 2.0, s, egui::StrokeKind::Middle);
                    if st.tool == PeTool::ThPad {
                        p.circle_stroke(xf.p(c), xf.len((num(&st.hole) * 5e5) as Coord), s);
                    }
                }
            }
        }
    }

    /// The editor's tool strip across the top of the canvas.
    fn pe_toolbar(&mut self, ui: &mut Ui, canvas: egui::Rect, symbol: bool, part: &coppercraft_parts::Part) {
        let tools: &[PeTool] = if symbol { &PeTool::SYMBOL } else { &PeTool::FOOTPRINT };
        let (mut chosen, mut switch) = (None, None);
        // The editor's Active Bar: floating, centred at the top of the canvas, as on a sheet or board.
        egui::Area::new(egui::Id::unique("part_tools"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(canvas.center().x, canvas.top() + 6.0))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for &t in tools {
                            let keys = match t {
                                PeTool::Pin => " (P, P)",
                                PeTool::Line => " (P, L)",
                                PeTool::Rect => " (P, R)",
                                PeTool::Text => if symbol { " (P, T)" } else { " (P, S)" },
                                PeTool::Arc => " (P, A)",
                                PeTool::RoundRect => " (P, O)",
                                PeTool::Polygon => " (P, Y); right click to finish",
                                PeTool::Ellipse => " (P, E)",
                                PeTool::Bezier => " (P, B); 4, 7, 10... points, right click to finish",
                                PeTool::Fill => " (P, F)",
                                PeTool::Region => " (P, R); right click to finish",
                                PeTool::Keepout => "; no copper may enter it; right click to finish",
                                _ => "",
                            };
                            if tool_button(ui, t, self.pn.pe.tool == t).on_hover_text(format!("{}{keys}", t.name())).clicked() {
                                chosen = Some(t.command());
                            }
                        }
                        ui.separator();
                        if symbol && ui.button("Pins").on_hover_text("Component Pin Editor: every pin in a table to edit").clicked() {
                            chosen = Some("part.pin_editor");
                        }
                        if symbol && ui.button("From Pins").on_hover_text("Lay out a box symbol from a pasted pin table").clicked() {
                            chosen = Some("part.pins");
                        }
                        if symbol {
                            // Part A, Part B: the units of a multi-unit part, each drawn on its own.
                            ui.separator();
                            for n in 1..=part.unit_count() {
                                if ui.selectable_label(self.pn.pe.unit.min(part.unit_count()) == n, unit_letter(n).to_string()).on_hover_text(format!("Part {}", unit_letter(n))).clicked() {
                                    switch = Some(n);
                                }
                            }
                            if ui.button("+").on_hover_text("Add a part (unit) drawn on its own, as one gate of a dual op-amp, starting from this one's body (part.unit.add)").clicked() {
                                chosen = Some("part.unit.add");
                            }
                            if part.unit_count() > 1 && ui.button("-").on_hover_text("Remove this part (unit) with its pins (part.unit.remove)").clicked() {
                                chosen = Some("part.unit.remove");
                            }
                        }
                        if !symbol && ui.button("Wizard").on_hover_text("Work the footprint out from the datasheet's package numbers (IPC-7351B)").clicked() {
                            chosen = Some("part.wizard");
                        }
                        if !symbol && ui.button("Fit Courtyard").on_hover_text("A courtyard 0.25 mm around the pads and silk (part.courtyard.fit)").clicked() {
                            chosen = Some("part.courtyard.fit");
                        }
                        if !symbol && !coppercraft_parts::datasheet::recorded_pads(part).is_empty() {
                            let on = self.pn.pe.land;
                            if ui.selectable_label(on, "Datasheet").on_hover_text("Outline the manufacturer's recommended land pattern over the pads and list the differences in Messages (part.compare_land_pattern)").clicked() {
                                if on { self.pn.pe.land = false } else { chosen = Some("part.compare_land_pattern") }
                            }
                        }
                        ui.separator();
                        if ui.button("Save").on_hover_text("Write the part into its .cclib library; placing the part then uses this version (Ctrl+S)").clicked() {
                            chosen = Some("part.save");
                        }
                    });
                });
            });
        if let Some(n) = switch {
            self.pe_command(&format!("part.unit:{n}"));
        }
        if let Some(c) = chosen {
            self.pe_command(c);
        }
    }

    /// A text field that gives the new text on Enter or when it loses focus (panels::cell).
    fn pe_field(&mut self, ui: &mut Ui, key: &str, now: &str) -> Option<String> {
        super::cell(ui, &mut self.pn.pe.cells, key.to_string(), now, 110.0)
    }

    /// Properties for the part editor: the selected pin, shape or pad, else the part and the tool.
    pub(in crate::shell) fn pe_props(&mut self, ui: &mut Ui) -> bool {
        let Some((part, symbol)) = self.pe_active() else { return false };
        // The part being edited heads the panel in both its tabs, in place of the sheet or board.
        ui.label(format!("Part ({})", if symbol { "symbol" } else { "footprint" }));
        egui::Grid::new("pe_head").num_columns(2).show(ui, |ui| {
            ui.label("ID");
            ui.strong(&part.id);
            ui.end_row();
            ui.label("MPN");
            ui.label(if part.mpn.is_empty() { "none" } else { &part.mpn });
            ui.end_row();
            let (badge, colour, why) = super::project::trust_badge(Some(part.trust().label()));
            ui.label("Status");
            ui.label(egui::RichText::new(badge).color(colour).strong()).on_hover_text(why);
            ui.end_row();
            ui.label("Snap Grid");
            ui.label(if symbol { "50mil" } else { "0.05mm" });
            ui.end_row();
        });
        ui.add_space(8.0);
        match self.pn.pe.sel.clone() {
            Some(PeSel::Pin { part: owner, unit, index, number: n })
                if owner == part.id && let Some(pin) = unit_symbol(&part, unit).pins.get(index).filter(|pin| pin.number == n) => {
                ui.strong(format!("Pin {n}"));
                let mut set = None;
                let hot = pin.hot();
                egui::Grid::new("pe_pin").num_columns(2).show(ui, |ui| {
                    for (label, key, now) in [("Number", "number", pin.number.clone()), ("Name", "name", pin.name.clone()), ("X (mil)", "x", mil_num(hot.x)), ("Y (mil)", "y", mil_num(hot.y)), ("Length (mil)", "length", mil_num(pin.length))] {
                        ui.label(label);
                        if let Some(v) = self.pe_field(ui, &format!("pin.{unit}.{index}.{key}"), &now) {
                            set = Some(match key {
                                "x" => json!({"at": [format!("{v}mil"), mils(hot.y)]}),
                                "y" => json!({"at": [mils(hot.x), format!("{v}mil")]}),
                                "length" => json!({"length": format!("{v}mil")}),
                                k => json!({k: v}),
                            });
                        }
                        ui.end_row();
                    }
                    ui.label("Type");
                    let now = coppercraft_parts::pin_type_name(pin.electrical);
                    egui::ComboBox::from_id_salt("pe_pin_type").selected_text(now).show_ui(ui, |ui| {
                        for t in PIN_TYPES {
                            if ui.selectable_label(now == t, t).clicked() {
                                set = Some(json!({"type": t}));
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Points");
                    egui::ComboBox::from_id_salt("pe_pin_angle").selected_text(side(pin.angle)).show_ui(ui, |ui| {
                        for a in [0.0, 90.0, 180.0, 270.0] {
                            if ui.selectable_label(pin.angle == a, side(a)).clicked() {
                                set = Some(json!({"angle": a}));
                            }
                        }
                    });
                    ui.end_row();
                    let mut hidden = pin.hidden;
                    ui.label("Hidden");
                    if ui.checkbox(&mut hidden, "").changed() {
                        set = Some(json!({"hidden": hidden}));
                    }
                    ui.end_row();
                });
                if let Some(mut p) = set {
                    p["pin"] = json!(n);
                    let new = p["number"].as_str().map(str::to_string);
                    p["unit"] = json!(unit);
                    p["index"] = json!(index);
                    if self.pe_run("part.pin.set", p).is_some()
                        && let Some(number) = new
                    {
                        self.pn.pe.sel = Some(PeSel::Pin { part: owner, unit, index, number });
                    }
                }
                if ui.button("Delete pin").clicked() {
                    self.pe_command("edit.delete");
                }
            }
            Some(PeSel::Pad(n)) if let Some(pad) = super::super::panels::partedit::pad(&part, &n) => {
                ui.strong(format!("Pad {n}"));
                let mut set = None;
                egui::Grid::new("pe_pad").num_columns(2).show(ui, |ui| {
                    let hole = pad.hole.as_ref().map_or("0".to_string(), |h| mm_num(h.diameter));
                    for (label, key, now) in [("Name", "name", pad.name.clone()), ("X (mm)", "x", mm_num(pad.at.x)), ("Y (mm)", "y", mm_num(pad.at.y)), ("Width (mm)", "w", mm_num(pad.size.x)), ("Height (mm)", "h", mm_num(pad.size.y)), ("Hole (mm, 0 = SMD)", "hole", hole), ("Angle", "angle", format!("{}", pad.angle))] {
                        ui.label(label);
                        if let Some(v) = self.pe_field(ui, &format!("pad.{n}.{key}"), &now) {
                            set = Some(match key {
                                "x" => json!({"at": [format!("{v}mm"), mms(pad.at.y)]}),
                                "y" => json!({"at": [mms(pad.at.x), format!("{v}mm")]}),
                                "w" => json!({"size": [format!("{v}mm"), mms(pad.size.y)]}),
                                "h" => json!({"size": [mms(pad.size.x), format!("{v}mm")]}),
                                "hole" => json!({"hole": format!("{v}mm")}),
                                "angle" => json!({"angle": v.trim().parse::<f64>().unwrap_or(0.0)}),
                                k => json!({k: v}),
                            });
                        }
                        ui.end_row();
                    }
                    ui.label("Shape");
                    let now = match pad.shape {
                        pcb::PadShape::Rect => "rect",
                        pcb::PadShape::Round => "round",
                        pcb::PadShape::Octagon => "octagon",
                        pcb::PadShape::RoundRect(_) => "roundrect",
                    };
                    egui::ComboBox::from_id_salt("pe_pad_shape").selected_text(now).show_ui(ui, |ui| {
                        for t in ["rect", "round", "roundrect", "octagon"] {
                            if ui.selectable_label(now == t, t).clicked() {
                                set = Some(json!({"shape": t}));
                            }
                        }
                    });
                    ui.end_row();
                });
                if let Some(mut p) = set {
                    p["pad"] = json!(n);
                    let new = p["name"].as_str().map(str::to_string);
                    if self.pe_run("part.pad.set", p).is_some()
                        && let Some(m) = new
                    {
                        self.pn.pe.sel = Some(PeSel::Pad(m));
                    }
                }
                if ui.button("Delete pad").clicked() {
                    self.pe_command("edit.delete");
                }
            }
            Some(sel @ (PeSel::Shape(_) | PeSel::Item(_))) => {
                ui.strong(match sel {
                    PeSel::Shape(i) => format!("Symbol graphic {i}"),
                    _ => "Footprint graphic".into(),
                });
                ui.weak("Delete removes it.");
                if ui.button("Delete").clicked() {
                    self.pe_command("edit.delete");
                }
            }
            _ => self.pe_part_props(ui, &part, symbol),
        }
        true
    }

    /// The part's own fields, its trust, the active tool's options and Save.
    fn pe_part_props(&mut self, ui: &mut Ui, part: &coppercraft_parts::Part, symbol: bool) {
        ui.strong("Component");
        let value = coppercraft_model::param(&part.params, "Value").unwrap_or_default().to_string();
        let mut set = None;
        egui::Grid::new("pe_part").num_columns(2).show(ui, |ui| {
            for (label, key, now) in [("ID", "id", part.id.clone()), ("Designator", "prefix", part.prefix.clone()), ("Value", "value", value), ("Description", "description", part.description.clone()), ("MPN", "mpn", part.mpn.clone()), ("Manufacturer", "manufacturer", part.manufacturer.clone()), ("Datasheet", "datasheet", part.datasheet.clone())] {
                ui.label(label);
                if let Some(v) = self.pe_field(ui, &format!("part.{key}"), &now) {
                    set = Some(json!({key: v}));
                }
                ui.end_row();
            }
            ui.label("Footprint");
            ui.horizontal(|ui| {
                if ui.button("Choose...").on_hover_text("Use an existing footprint from the library or a .kicad_mod file (part.footprint.use)").clicked() {
                    self.choose_footprint(crate::shell::fp_choose::Target::Part(part.id.clone()));
                }
                if part.symbol_only() {
                    ui.weak("None").on_hover_text("Choose one, or draw one on the footprint tab. Update PCB leaves a part with no footprint off the board.");
                } else {
                    ui.label(&part.footprint.name);
                }
            });
            ui.end_row();
            if !part.symbol_only() {
                ui.label("Rename footprint").on_hover_text("Changes this footprint's name only, not its pads");
                if let Some(v) = self.pe_field(ui, "part.footprint", &part.footprint.name) {
                    set = Some(json!({"footprint": v}));
                }
                ui.end_row();
            }
            ui.label("Contents");
            let pins = part.pins().count();
            ui.label(format!("{} pins in {} part{}, {} pads", pins, part.unit_count(), if part.unit_count() == 1 { "" } else { "s" }, part.footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).count()));
            ui.end_row();
        });
        if let Some(p) = set {
            self.pe_run("part.set", p);
        }
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                self.pe_command("part.save");
            }
            if ui.button("Close").on_hover_text("Close without saving").clicked() {
                self.pe_command("part.close");
            }
        });
        if !symbol {
            self.lib_fp_info(ui, part);
        }
        ui.add_space(8.0);
        // Tab while placing puts the keyboard in the tool's first field.
        let focus = self.lib_take_focus();
        let st = &mut self.pn.pe;
        ui.strong(format!("Tool: {}", st.tool.name()));
        egui::Grid::new("pe_tool").num_columns(2).show(ui, |ui| match st.tool {
            PeTool::Pin => {
                ui.label("Points");
                ui.label(format!("{} (Space turns)", side(st.pin_angle)));
                ui.end_row();
                ui.label("Type");
                egui::ComboBox::from_id_salt("pe_new_pin_type").selected_text(st.pin_type.clone()).show_ui(ui, |ui| {
                    for t in PIN_TYPES {
                        ui.selectable_value(&mut st.pin_type, t.to_string(), t);
                    }
                });
                ui.end_row();
            }
            PeTool::Pad | PeTool::ThPad => {
                for (label, v) in [("Width (mm)", &mut st.pad_w), ("Height (mm)", &mut st.pad_h)] {
                    ui.label(label);
                    let r = ui.add(egui::TextEdit::singleline(v).desired_width(80.0));
                    if focus && label.starts_with("Width") {
                        r.request_focus();
                    }
                    ui.end_row();
                }
                if st.tool == PeTool::ThPad {
                    ui.label("Hole (mm)");
                    ui.add(egui::TextEdit::singleline(&mut st.hole).desired_width(80.0));
                    ui.end_row();
                }
                ui.label("Pads per click");
                ui.add(egui::TextEdit::singleline(&mut st.count).desired_width(80.0));
                ui.end_row();
                ui.label("Pitch X (mm)");
                ui.add(egui::TextEdit::singleline(&mut st.pitch).desired_width(80.0));
                ui.end_row();
            }
            PeTool::Select => {
                ui.weak(if symbol { "Click a pin or graphic to edit it." } else { "Click a pad or graphic to edit it." });
                ui.end_row();
            }
            PeTool::Arc => {
                ui.weak("Click the centre, the start, then the end.");
                ui.end_row();
            }
            PeTool::Ellipse => {
                ui.weak("Click the centre, then a corner of the box it fits.");
                ui.end_row();
            }
            PeTool::RoundRect => {
                ui.weak("Click two corners; the corners round by 20 mil.");
                ui.end_row();
            }
            PeTool::Fill => {
                ui.weak("Click two corners of a solid copper rectangle.");
                ui.end_row();
            }
            PeTool::Polygon | PeTool::Bezier | PeTool::Region | PeTool::Keepout => {
                ui.weak(if st.tool != PeTool::Bezier { "Click the corners, then right click to close it." } else { "Click a start, then two control points and an end for each curve; right click to finish." });
                ui.end_row();
            }
            PeTool::Text => {
                ui.label("Text");
                ui.add(egui::TextEdit::singleline(&mut st.text).desired_width(110.0));
                ui.end_row();
                ui.weak("Click to place it; Space turns it.");
                ui.end_row();
            }
            _ => {
                ui.weak("Click the start, then the end. Right click stops.");
                ui.end_row();
            }
        });
    }
}

/// A part editor tool as an Active Bar icon, lit while it is the current tool.
fn tool_button(ui: &mut Ui, t: PeTool, on: bool) -> egui::Response {
    let size = 26.0;
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click());
    let v = ui.style().interact(&resp);
    if on {
        ui.painter().rect_filled(r, 3.0, ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, v.bg_fill);
    }
    let ink = if on { ui.visuals().selection.stroke.color } else { v.fg_stroke.color };
    let b = r.shrink(size * 0.18);
    let p = ui.painter();
    // Points on a 16 by 16 grid across the icon, as in the shared icons.
    let at = |x: f32, y: f32| b.min + vec2(x, y) * (b.width() / 16.0);
    let thin = Stroke::new(1.3, ink);
    match t {
        PeTool::Select => super::super::icons::paint(p, b, "select", ink),
        PeTool::Text => super::super::icons::paint(p, b, "text", ink),
        PeTool::Pad => super::super::icons::paint(p, b, "pad", ink),
        PeTool::Pin => {
            // A body edge, the pin line and its electrical end.
            p.line_segment([at(3.0, 3.0), at(3.0, 13.0)], thin);
            p.line_segment([at(3.0, 8.0), at(12.0, 8.0)], Stroke::new(2.0, ink));
            p.circle_stroke(at(13.5, 8.0), b.width() / 16.0 * 1.5, thin);
        }
        PeTool::Line | PeTool::Silk => drop(p.line_segment([at(2.0, 13.0), at(14.0, 3.0)], if t == PeTool::Silk { Stroke::new(2.0, ink) } else { thin })),
        PeTool::Rect => drop(p.rect_stroke(egui::Rect::from_min_max(at(2.0, 4.0), at(14.0, 12.0)), 0.0, thin, egui::StrokeKind::Middle)),
        PeTool::RoundRect => drop(p.rect_stroke(egui::Rect::from_min_max(at(2.0, 4.0), at(14.0, 12.0)), b.width() / 16.0 * 3.0, thin, egui::StrokeKind::Middle)),
        PeTool::Polygon => drop(p.add(egui::Shape::closed_line(vec![at(2.0, 13.0), at(6.0, 3.0), at(14.0, 6.0), at(11.0, 13.0)], thin))),
        PeTool::Ellipse => drop(p.add(egui::Shape::ellipse_stroke(at(8.0, 8.0), vec2(6.0, 4.0) * (b.width() / 16.0), thin))),
        PeTool::Bezier => {
            let curve = sch::bezier(&[pt(2, 13), pt(4, 1), pt(12, 15), pt(14, 3)]);
            p.add(egui::Shape::line(curve.into_iter().map(|q| at(q.x as f32, q.y as f32)).collect(), thin));
        }
        PeTool::Arc => {
            let pts = (0..=12).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                at(8.0 - 6.0 * a.cos(), 12.0 - 7.0 * a.sin())
            });
            p.add(egui::Shape::line(pts.collect(), thin));
        }
        PeTool::ThPad => {
            p.circle_filled(at(8.0, 8.0), b.width() / 16.0 * 6.0, ink);
            p.circle_filled(at(8.0, 8.0), b.width() / 16.0 * 2.5, ui.visuals().window_fill);
        }
        PeTool::Fill => drop(p.rect_filled(egui::Rect::from_min_max(at(2.0, 4.0), at(14.0, 12.0)), 0.0, ink)),
        PeTool::Region => drop(p.add(egui::Shape::convex_polygon(vec![at(2.0, 13.0), at(5.0, 3.0), at(14.0, 5.0), at(12.0, 13.0)], ink, Stroke::NONE))),
        PeTool::Keepout => {
            // A hatched outline: the area copper stays out of.
            let ring = vec![at(2.0, 3.0), at(14.0, 3.0), at(14.0, 13.0), at(2.0, 13.0)];
            p.add(egui::Shape::closed_line(ring, thin));
            for k in [5.0, 9.0, 13.0] {
                p.line_segment([at(k - 3.0, 13.0), at(k + 1.0, 3.0)], Stroke::new(1.0, ink));
            }
        }
        PeTool::Courtyard => {
            let dash = Stroke::new(1.0, ink);
            p.extend(egui::Shape::dashed_line(&[at(2.0, 3.0), at(14.0, 3.0), at(14.0, 13.0), at(2.0, 13.0), at(2.0, 3.0)], dash, 2.0, 1.5));
        }
    }
    resp
}

/// A symbol's text string, anchored by its justification and turned by its angle.
fn sym_text(p: &egui::Painter, xf: &view::Xf, t: &sch::Text, colour: Color32) {
    use sch::Justify::*;
    let align = match t.justify {
        BottomLeft => Align2::LEFT_BOTTOM,
        BottomCentre => Align2::CENTER_BOTTOM,
        BottomRight => Align2::RIGHT_BOTTOM,
        MiddleLeft => Align2::LEFT_CENTER,
        MiddleCentre => Align2::CENTER_CENTER,
        MiddleRight => Align2::RIGHT_CENTER,
        TopLeft => Align2::LEFT_TOP,
        TopCentre => Align2::CENTER_TOP,
        TopRight => Align2::RIGHT_TOP,
    };
    let galley = p.layout_no_wrap(t.text.clone(), FontId::proportional(xf.len(t.size).max(6.0)), colour);
    let anchor = xf.p(t.at);
    let d = align.anchor_size(anchor, galley.size()).min - anchor;
    // Screen Y points down, so a counter-clockwise turn on the sheet is a negative angle here.
    let a = -(t.angle.to_radians() as f32);
    let pos = anchor + vec2(d.x * a.cos() - d.y * a.sin(), d.x * a.sin() + d.y * a.cos());
    p.add(egui::epaint::TextShape::new(pos, galley, colour).with_angle(a));
}

fn side(angle: f64) -> &'static str {
    match angle.rem_euclid(360.0) as i64 {
        0 => "Right",
        90 => "Up",
        180 => "Left",
        _ => "Down",
    }
}

fn pad<'a>(part: &'a coppercraft_parts::Part, name: &str) -> Option<&'a pcb::Pad> {
    part.footprint.items.iter().find_map(|i| if let pcb::Kind::Pad(p) = &i.kind { (p.name == name).then_some(p) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposed_pad_axes_accept_independent_ranges() {
        let mut wizard = Wizard::new("dfn");
        assert_eq!(wizard.dims()["ep"], json!([0.9, 1.6]));
        for (key, text) in &mut wizard.cells {
            match *key {
                "ep_w" => *text = "0.8, 1.0".into(),
                "ep_h" => *text = "1.4, 1.6".into(),
                _ => {}
            }
        }
        assert_eq!(wizard.dims()["ep"], json!([0.9, 1.5]));
    }

    #[test]
    fn picking_finds_pins_shapes_and_pads() {
        let lib = coppercraft_parts::Library::default();
        let r = lib.get("RES-0603").unwrap();
        let pin = &r.symbol.pins[0];
        assert_eq!(pick(r, true, pin.hot(), 10 * MIL, 1), Some(PeSel::Pin { part: r.id.clone(), unit: 1, index: 0, number: pin.number.clone() }));
        let p1 = pad(r, "1").unwrap();
        assert_eq!(pick(r, false, p1.at, 10_000, 1), Some(PeSel::Pad("1".into())));
        assert_eq!(pick(r, true, pt(5000 * MIL, 0), 10 * MIL, 1), None);
        // On a dual op-amp, unit B's output pin is picked only while unit B is shown.
        let amp = lib.get("OPAMP-DUAL-SOIC8").unwrap();
        let index = amp.units[1].pins.iter().position(|p| p.number == "7").unwrap();
        let out_b = amp.units[1].pins[index].hot();
        assert_eq!(pick(amp, true, out_b, 10 * MIL, 2), Some(PeSel::Pin { part: amp.id.clone(), unit: 2, index, number: "7".into() }));
        assert_ne!(pick(amp, true, out_b, 10 * MIL, 1), Some(PeSel::Pin { part: amp.id.clone(), unit: 2, index, number: "7".into() }));
        assert_eq!((unit_letter(1), unit_letter(2)), ('A', 'B'));
        assert_eq!(snap(pt(74 * MIL, -26 * MIL), 50 * MIL), pt(50 * MIL, -50 * MIL));
    }

    #[test]
    fn the_component_pin_editor_adds_pins_down_the_left_and_removes_them() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.schematic_library");
        s.dispatch("part.pin_editor");
        assert!(s.pn.pe.pin_editor);
        s.dispatch("part.pin_editor.add");
        s.dispatch("part.pin_editor.add");
        let pins = |s: &Shell| s.pe_active().unwrap().0.symbol.pins.iter().map(|p| (p.number.clone(), p.hot(), p.angle)).collect::<Vec<_>>();
        let got = pins(&s);
        assert_eq!(got.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!((got[0].1, got[1].1), (pt(-400 * MIL, 0), pt(-400 * MIL, -100 * MIL)), "the second goes below the first");
        assert!(got.iter().all(|p| p.2 == 180.0), "both point left");
        assert_eq!(s.pn.pe.sel, Some(PeSel::Pin { part: s.pe_active().unwrap().0.id, unit: 1, index: 1, number: "2".into() }), "the new pin is selected");
        s.dispatch("edit.delete");
        assert_eq!(pins(&s).len(), 1);
    }

    #[test]
    fn selecting_a_duplicate_pin_row_deletes_only_that_pin() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.schematic_library");
        s.dispatch("part.pin_editor.add");
        let part = s.session.editing.last_mut().unwrap();
        let mut duplicate = part.symbol.pins[0].clone();
        duplicate.name = "Second row".into();
        part.symbol.pins.push(duplicate);

        let owner = part.id.clone();
        s.pe_select_pin_row(&owner, 1, 1, "1".into());
        s.dispatch("edit.delete");
        let pins = s.pe_active().unwrap().0.symbol.pins;
        assert_eq!(pins.len(), 1);
        assert_ne!(pins[0].name, "Second row");
    }

    #[test]
    fn undo_clears_pin_selection_and_deleting_on_another_part_ignores_it() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.dispatch("app.new.library.schematic_library");
        s.dispatch("part.pin_editor.add");
        let first = s.pe_active().unwrap().0.id;
        s.pe_open(json!({"part": "RES-0603", "as": "OTHER"}));
        let second = s.pe_active().unwrap().0.id;
        assert_ne!(first, second);
        s.pe_select_pin_row(&first, 1, 0, "1".into());
        let before = s.pe_active().unwrap().0.symbol;
        s.dispatch("edit.delete");
        assert_eq!(s.pe_active().unwrap().0.symbol, before);
        s.pe_select_pin_row(&second, 1, 0, "1".into());
        s.dispatch("edit.undo");
        assert!(s.pn.pe.sel.is_none());
    }

}
