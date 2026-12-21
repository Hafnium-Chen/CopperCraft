//! PCB List, SCH List and Parameter Manager: tables of objects whose cells run engine commands
//! when edited (edit.move for X and Y, sch.set_param for designators and parameters).

use super::cell;
use crate::shell::Shell;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{pcb, sch};
use egui::{Ui, vec2};
use serde_json::json;

/// Rows a table draws at most; the rest are counted.
const MAX_ROWS: usize = 400;
/// Sheet index, component id, designator and its parameters.
type ParamRow = (usize, u64, String, Vec<(String, String)>);

/// One table row: what it is, and the values the columns show.
struct Row {
    sel: Sel,
    kind: &'static str,
    name: String,
    layer: String,
    at: Option<Point>,
    size: String,
    /// The schematic component's Value, editable in SCH List.
    value: Option<String>,
}

/// An edit a table cell asks for.
enum Change {
    Move(Sel, Coord, Coord),
    Param(usize, u64, &'static str, String),
    /// pcb.component.set on a board component by designator.
    Component(usize, String, serde_json::Value),
}

fn layer_name(l: pcb::Layer) -> String {
    match l {
        pcb::Layer::Copper(0) => "Top Layer".into(),
        pcb::Layer::Copper(n) => format!("Copper {}", n + 1),
        pcb::Layer::Plane(n) => format!("Plane {}", n + 1),
        pcb::Layer::Mechanical(n) => format!("Mechanical {n}"),
        other => format!("{other:?}"),
    }
}

impl Shell {
    fn pn_board_rows(&self, bi: usize) -> Vec<Row> {
        let Some(b) = self.session.project.boards.get(bi) else { return vec![] };
        let net = |n: Option<pcb::NetId>| n.and_then(|n| b.net_name(n)).unwrap_or("").to_string();
        let mut rows: Vec<Row> = b
            .components
            .iter()
            .map(|c| Row {
                sel: Sel::Board { board: bi, id: c.id.0 },
                kind: "Component",
                name: c.designator.clone(),
                layer: if c.bottom() { "Bottom Layer".into() } else { "Top Layer".into() },
                at: Some(c.placement.at),
                size: format!("{}  {:.0}deg", c.footprint.name, c.placement.rotation),
                value: None,
            })
            .collect();
        for i in &b.items {
            let sel = Sel::Board { board: bi, id: i.id.0 };
            let (kind, layer, at, size) = match &i.kind {
                pcb::Kind::Track { layer, a, width, .. } => ("Track", layer_name(*layer), Some(*a), self.pn_len(*width)),
                pcb::Kind::Arc { layer, arc, width } => ("Arc", layer_name(*layer), Some(arc.centre), self.pn_len(*width)),
                pcb::Kind::Via(v) => ("Via", "Multi-Layer".into(), Some(v.at), format!("{} / {}", self.pn_len(v.diameter), self.pn_len(v.hole))),
                pcb::Kind::Pad(p) => ("Pad", layer_name(p.layer), Some(p.at), format!("{} x {}", self.pn_len(p.size.x), self.pn_len(p.size.y))),
                pcb::Kind::Fill { layer, a, .. } => ("Fill", layer_name(*layer), Some(*a), String::new()),
                pcb::Kind::Region { layer, .. } => ("Region", layer_name(*layer), None, String::new()),
                pcb::Kind::Text(t) => ("Text", layer_name(t.layer), Some(t.at), t.text.clone()),
                pcb::Kind::Pour(p) => ("Polygon", layer_name(p.layer), None, p.name.clone()),
                pcb::Kind::Dimension(d) => ("Dimension", layer_name(d.layer), Some(d.anchor()), d.label()),
            };
            rows.push(Row { sel, kind, name: net(i.net), layer, at, size, value: None });
        }
        rows
    }

    fn pn_sheet_rows(&self, si: usize) -> Vec<Row> {
        let Some(sheet) = self.session.project.sheets.get(si) else { return vec![] };
        sheet
            .items
            .iter()
            .map(|i| {
                let (kind, name, at, value) = match &i.kind {
                    sch::Kind::Component(c) => ("Component", c.designator.clone(), Some(c.placement.at), Some(coppercraft_model::param(&c.params, "Value").unwrap_or_default().to_string())),
                    sch::Kind::Wire { points } => ("Wire", String::new(), points.first().copied(), None),
                    sch::Kind::Bus { points } => ("Bus", String::new(), points.first().copied(), None),
                    sch::Kind::BusEntry { a, .. } => ("Bus Entry", String::new(), Some(*a), None),
                    sch::Kind::Junction { at } => ("Junction", String::new(), Some(*at), None),
                    sch::Kind::NetLabel(l) => ("Net Label", l.text.clone(), Some(l.at), None),
                    sch::Kind::PowerPort(p) => ("Power Port", p.net.clone(), Some(p.at), None),
                    sch::Kind::Port(p) => ("Port", p.name.clone(), Some(p.at), None),
                    sch::Kind::SheetSymbol(s) => ("Sheet Symbol", s.name.clone(), Some(s.at), None),
                    sch::Kind::NoErc { at } => ("No ERC", String::new(), Some(*at), None),
                    sch::Kind::HarnessConnector(c) => ("Harness Connector", c.type_name.clone(), Some(c.at), None),
                    sch::Kind::SignalHarness { points, name } => ("Signal Harness", name.clone(), points.first().copied(), None),
                    sch::Kind::Text(t) => ("Text", t.text.clone(), Some(t.at), None),
                    sch::Kind::Shape(sh) => ("Graphic", String::new(), Some(sh.bbox().min), None),
                    sch::Kind::TextFrame(f) => (if f.note { "Note" } else { "Text Frame" }, f.text.lines().next().unwrap_or_default().to_string(), Some(f.a), None),
                    sch::Kind::ParameterSet(p) => ("Parameter Set", p.name.clone(), Some(p.at), None),
                    sch::Kind::CompileMask { a, .. } => ("Compile Mask", String::new(), Some(*a), None),
                    sch::Kind::Blanket(b) => ("Blanket", b.name.clone(), b.points.first().copied(), None),
                };
                Row { sel: Sel::Sheet { sheet: si, id: i.id.0 }, kind, name, layer: String::new(), at, size: String::new(), value }
            })
            .collect()
    }

    pub(super) fn pn_pcb_list(&mut self, ui: &mut Ui) {
        match self.pn_board() {
            Some(bi) => {
                let rows = self.pn_board_rows(bi);
                self.pn_table(ui, rows, false);
            }
            None => {
                ui.weak("Open a PCB document");
            }
        }
    }

    pub(super) fn pn_sch_list(&mut self, ui: &mut Ui) {
        match self.pn_sheet() {
            Some(si) => {
                let rows = self.pn_sheet_rows(si);
                self.pn_table(ui, rows, true);
            }
            None => {
                ui.weak("Open a schematic document");
            }
        }
    }

    /// The list table. X and Y move the object; in a schematic, Designator and Value set the part's
    /// parameters, and on a board a component's designator, X and Y go through pcb.component.set.
    /// Other columns are read-only until a command edits them.
    fn pn_table(&mut self, ui: &mut Ui, rows: Vec<Row>, sch: bool) {
        let all = rows.len();
        let selection = self.session.selection.clone();
        let rows: Vec<Row> = if self.pn.list_selected { rows.into_iter().filter(|r| selection.contains(&r.sel)).collect() } else { rows };
        ui.horizontal(|ui| {
            ui.label("Show");
            ui.selectable_value(&mut self.pn.list_selected, false, format!("All ({all})"));
            ui.selectable_value(&mut self.pn.list_selected, true, format!("Selected ({})", selection.len()));
        });
        ui.separator();
        let mut changes = vec![];
        let mut pick = None;
        let units = if self.units_mm { "mm" } else { "mil" };
        let fmt = |c: Coord| super::len_number(c, self.units_mm);
        let mut cells = std::mem::take(&mut self.pn.cells);
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let heads: &[&str] = if sch { &["Kind", "Designator / Name", "Value", "X", "Y"] } else { &["Kind", "Designator / Net", "Layer", "X", "Y", "Size"] };
            egui::Grid::new("list_table").striped(true).num_columns(heads.len()).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
                for h in heads {
                    let h = if *h == "X" || *h == "Y" { format!("{h} ({units})") } else { h.to_string() };
                    ui.strong(h);
                }
                ui.end_row();
                for r in rows.iter().take(MAX_ROWS) {
                    let key = format!("{:?}", r.sel);
                    if ui.selectable_label(selection.contains(&r.sel), r.kind).clicked() {
                        pick = Some(r.sel);
                    }
                    match (sch, &r.sel, &r.value) {
                        (true, Sel::Sheet { sheet, id }, Some(value)) => {
                            if let Some(v) = cell(ui, &mut cells, format!("{key}d"), &r.name, 90.0) {
                                changes.push(Change::Param(*sheet, *id, "Designator", v));
                            }
                            if let Some(v) = cell(ui, &mut cells, format!("{key}v"), value, 90.0) {
                                changes.push(Change::Param(*sheet, *id, "Value", v));
                            }
                        }
                        (false, Sel::Board { board, .. }, _) if r.kind == "Component" => {
                            if let Some(v) = cell(ui, &mut cells, format!("{key}d"), &r.name, 90.0) {
                                changes.push(Change::Component(*board, r.name.clone(), json!({"new_designator": v})));
                            }
                            ui.label(&r.layer);
                        }
                        _ => {
                            ui.label(&r.name);
                            ui.label(&r.layer);
                        }
                    }
                    let component = match r.sel {
                        Sel::Board { board, .. } if r.kind == "Component" => Some(board),
                        _ => None,
                    };
                    match r.at {
                        Some(at) => {
                            if let Some(v) = cell(ui, &mut cells, format!("{key}x"), &fmt(at.x), 84.0).and_then(|v| self.pn_parse(&v)) {
                                changes.push(match component {
                                    Some(b) => Change::Component(b, r.name.clone(), json!({"x": v})),
                                    None => Change::Move(r.sel, v - at.x, 0),
                                });
                            }
                            if let Some(v) = cell(ui, &mut cells, format!("{key}y"), &fmt(at.y), 84.0).and_then(|v| self.pn_parse(&v)) {
                                changes.push(match component {
                                    Some(b) => Change::Component(b, r.name.clone(), json!({"y": v})),
                                    None => Change::Move(r.sel, 0, v - at.y),
                                });
                            }
                        }
                        None => {
                            ui.label("");
                            ui.label("");
                        }
                    }
                    if !sch {
                        ui.label(&r.size);
                    }
                    ui.end_row();
                }
            });
            if rows.len() > MAX_ROWS {
                ui.weak(format!("Showing {MAX_ROWS} of {} rows", rows.len()));
            }
        });
        self.pn.cells = cells;
        if let Some(sel) = pick {
            self.pn_select(vec![sel]);
        }
        for c in changes {
            match c {
                Change::Move(sel, dx, dy) => self.engine("edit.move", json!({"items": [sel], "dx": dx, "dy": dy})),
                Change::Param(sheet, id, name, value) => self.engine("sch.set_param", json!({"sheet": sheet, "id": id, "name": name, "value": value})),
                Change::Component(board, designator, mut v) => {
                    v["board"] = json!(board);
                    v["designator"] = json!(designator);
                    self.engine("pcb.component.set", v)
                }
            };
        }
    }

    /// Components by parameters, across every sheet. Editing a cell runs sch.set_param.
    pub(super) fn pn_parameters(&mut self, ui: &mut Ui) {
        let p = &self.session.project;
        let mut names: Vec<String> = vec![];
        let mut rows: Vec<ParamRow> = vec![];
        for (si, sheet) in p.sheets.iter().enumerate() {
            for i in &sheet.items {
                if let sch::Kind::Component(c) = &i.kind {
                    for prm in c.params.iter().filter(|x| !x.name.starts_with('_')) {
                        if !names.iter().any(|n| n.eq_ignore_ascii_case(&prm.name)) {
                            names.push(prm.name.clone());
                        }
                    }
                    rows.push((si, i.id.0, c.designator.clone(), c.params.iter().map(|x| (x.name.clone(), x.value.clone())).collect()));
                }
            }
        }
        let mut add_column: Option<String> = None;
        ui.horizontal(|ui| {
            super::heading(ui, "Parameters", Some(names.len()));
            ui.weak(format!("{} components", rows.len()));
            // Add Column: give every part a new parameter in one undo step.
            let key = egui::Id::unique("pn_param_new_column");
            let mut new: String = ui.data_mut(|d| d.get_temp(key)).unwrap_or_default();
            let edit = ui.add(egui::TextEdit::singleline(&mut new).hint_text("New column").desired_width(90.0));
            let go = ui.add_enabled(!new.trim().is_empty(), egui::Button::new("Add Column")).clicked()
                || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !new.trim().is_empty());
            if go {
                add_column = Some(std::mem::take(&mut new));
            }
            ui.data_mut(|d| d.insert_temp(key, new));
        });
        if let Some(name) = add_column.take() {
            self.engine("sch.parameters.add_column", json!({"name": name.trim()}));
            return;
        }
        if rows.is_empty() {
            ui.weak("No components on the schematics yet");
            return;
        }
        let mut changes = vec![];
        let mut cells = std::mem::take(&mut self.pn.cells);
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("params").striped(true).num_columns(names.len() + 2).spacing(vec2(10.0, 2.0)).show(ui, |ui| {
                ui.strong("Sheet");
                ui.strong("Designator");
                for n in &names {
                    ui.strong(n);
                }
                ui.end_row();
                for (si, id, des, params) in rows.iter().take(MAX_ROWS) {
                    ui.label(p.sheets[*si].name.as_str());
                    if let Some(v) = cell(ui, &mut cells, format!("p{si}.{id}.Designator"), des, 70.0) {
                        changes.push((*si, *id, "Designator".to_string(), v));
                    }
                    for n in &names {
                        let now = params.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.as_str()).unwrap_or("");
                        if let Some(v) = cell(ui, &mut cells, format!("p{si}.{id}.{n}"), now, 90.0) {
                            changes.push((*si, *id, n.clone(), v));
                        }
                    }
                    ui.end_row();
                }
            });
        });
        self.pn.cells = cells;
        for (sheet, id, name, value) in changes {
            self.engine("sch.set_param", json!({"sheet": sheet, "id": id, "name": name, "value": value}));
        }
    }
}
