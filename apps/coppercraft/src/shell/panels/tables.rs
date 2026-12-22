//! PCB List, SCH List and Parameter Manager: tables of objects whose cells run engine commands
//! when edited (edit.move for X and Y, sch.set_param for designators and parameters).

use super::cell;
use crate::shell::Shell;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::{pcb, sch};
use egui::{Color32, Ui, vec2};
use serde_json::json;

/// Rows a table draws at most; the rest are counted.
const MAX_ROWS: usize = 400;
/// A Parameter Manager row: a component, or every unit of a multi-unit part (`unit`).
struct ParamRow {
    sheet: usize,
    id: u64,
    designator: String,
    unit: bool,
    params: Vec<(String, String)>,
}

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
                let (name, at, value) = match &i.kind {
                    sch::Kind::Component(c) => (c.designator.clone(), Some(c.placement.at), Some(coppercraft_model::param(&c.params, "Value").unwrap_or_default().to_string())),
                    sch::Kind::Wire { points } => (String::new(), points.first().copied(), None),
                    sch::Kind::Bus { points } => (String::new(), points.first().copied(), None),
                    sch::Kind::BusEntry { a, .. } => (String::new(), Some(*a), None),
                    sch::Kind::Junction { at } => (String::new(), Some(*at), None),
                    sch::Kind::NetLabel(l) => (l.text.clone(), Some(l.at), None),
                    sch::Kind::PowerPort(p) => (p.net.clone(), Some(p.at), None),
                    sch::Kind::Port(p) => (p.name.clone(), Some(p.at), None),
                    sch::Kind::SheetSymbol(s) => (s.name.clone(), Some(s.at), None),
                    sch::Kind::NoErc { at, .. } => (String::new(), Some(*at), None),
                    sch::Kind::HarnessConnector(c) => (c.type_name.clone(), Some(c.at), None),
                    sch::Kind::SignalHarness { points, name } => (name.clone(), points.first().copied(), None),
                    sch::Kind::Text(t) => (t.text.clone(), Some(t.at), None),
                    sch::Kind::Shape(sh) => (String::new(), Some(sh.bbox().min), None),
                    sch::Kind::TextFrame(f) => (f.text.lines().next().unwrap_or_default().to_string(), Some(f.a), None),
                    sch::Kind::ParameterSet(p) => (p.name.clone(), Some(p.at), None),
                    sch::Kind::CompileMask { a, .. } => (String::new(), Some(*a), None),
                    sch::Kind::Blanket(b) => (b.name.clone(), b.points.first().copied(), None),
                };
                Row { sel: Sel::Sheet { sheet: si, id: i.id.0 }, kind: i.kind.title(), name, layer: String::new(), at, size: String::new(), value }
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

    /// Edit > Parameter Manager: the window, while it is open.
    pub(in crate::shell) fn param_window(&mut self, ctx: &egui::Context) {
        if !self.pn.param_open {
            return;
        }
        let mut open = true;
        crate::shell::dialog::window(ctx, "Parameter Manager", crate::shell::dialog::Size::Large).id(egui::Id::unique("param_window")).open(&mut open).fade_in(false).show(ctx, |ui| self.pn_parameters(ui));
        self.pn.param_open = open;
    }

    /// Altium's Parameter Manager: one row per component (the units of a multi-unit part share
    /// one row, as they share their parameters), one column per parameter. Columns fit their
    /// text; a header click sorts, its right-click menu renames or removes the column on every
    /// part. Editing a cell runs sch.set_param.
    fn pn_parameters(&mut self, ui: &mut Ui) {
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
                    // A later unit of an annotated multi-unit part is already a row.
                    let unit = c.part_count > 1 && !c.designator.ends_with('?');
                    if unit && rows.iter().any(|r| r.unit && r.designator == c.designator) {
                        continue;
                    }
                    let params = c.params.iter().map(|x| (x.name.clone(), x.value.clone())).collect();
                    rows.push(ParamRow { sheet: si, id: i.id.0, designator: c.designator.clone(), unit, params });
                }
            }
        }
        let total = rows.len();
        let mut add_column: Option<String> = None;
        ui.horizontal(|ui| {
            super::heading(ui, "Parameters", Some(names.len()));
            ui.add(egui::TextEdit::singleline(&mut self.pn.param_filter).hint_text("Filter").desired_width(120.0));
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
        let text = |r: &ParamRow, col: usize| -> String {
            match col {
                0 => p.sheets[r.sheet].name.clone(),
                1 => r.designator.clone(),
                n => r.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(&names[n - 2])).map(|(_, v)| v.clone()).unwrap_or_default(),
            }
        };
        let filter = self.pn.param_filter.trim().to_lowercase();
        if !filter.is_empty() {
            rows.retain(|r| (0..names.len() + 2).any(|c| text(r, c).to_lowercase().contains(&filter)));
        }
        match self.pn.param_sort {
            Some((1, _)) => rows.sort_by_cached_key(|r| coppercraft_model::designator_key(&r.designator)),
            Some((col, _)) if col < names.len() + 2 => rows.sort_by_cached_key(|r| text(r, col).to_lowercase()),
            _ => {}
        }
        if let Some((_, false)) = self.pn.param_sort {
            rows.reverse();
        }
        if !filter.is_empty() {
            ui.weak(format!("{} of {total} components", rows.len()));
        }
        // Each column as wide as its longest text, within reason.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let width = |s: &str| ui.fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x);
        let heads: Vec<String> = ["Sheet".to_string(), "Designator".to_string()].into_iter().chain(names.iter().cloned()).collect();
        let widths: Vec<f32> = (0..heads.len()).map(|c| rows.iter().take(MAX_ROWS).map(|r| width(&text(r, c))).fold(width(&heads[c]) + 14.0, f32::max).clamp(50.0, 320.0) + 8.0).collect();
        let mut changes = vec![];
        let mut column: Option<(String, Option<String>)> = None;
        let mut cells = std::mem::take(&mut self.pn.cells);
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("params").striped(true).num_columns(heads.len()).spacing(vec2(10.0, 2.0)).show(ui, |ui| {
                for (c, h) in heads.iter().enumerate() {
                    let arrow = match self.pn.param_sort {
                        Some((s, up)) if s == c => if up { " ^" } else { " v" },
                        _ => "",
                    };
                    let r = ui.add_sized([widths[c], ui.spacing().interact_size.y], egui::Button::new(egui::RichText::new(format!("{h}{arrow}")).strong()).frame(false));
                    if r.clicked() {
                        self.pn.param_sort = match self.pn.param_sort {
                            Some((s, true)) if s == c => Some((c, false)),
                            Some((s, false)) if s == c => None,
                            _ => Some((c, true)),
                        };
                    }
                    if c >= 2 && !coppercraft_model::params::BUILT_IN.iter().any(|b| b.eq_ignore_ascii_case(h)) {
                        r.context_menu(|ui| {
                            let (old, typed) = self.pn.param_rename.get_or_insert_with(|| (h.clone(), h.clone()));
                            if old != h {
                                *old = h.clone();
                                *typed = h.clone();
                            }
                            ui.horizontal(|ui| {
                                let e = ui.add(egui::TextEdit::singleline(typed).desired_width(120.0));
                                let go = ui.button("Rename Column").clicked() || (e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                if go && typed.trim() != h {
                                    column = Some((h.clone(), Some(typed.trim().to_string())));
                                    ui.close();
                                }
                            });
                            if ui.button("Remove Column").clicked() {
                                column = Some((h.clone(), None));
                                ui.close();
                            }
                        });
                    }
                }
                ui.end_row();
                for r in rows.iter().take(MAX_ROWS) {
                    let (si, id) = (r.sheet, r.id);
                    ui.add_sized([widths[0], ui.spacing().interact_size.y], egui::Label::new(p.sheets[si].name.as_str()).truncate());
                    if let Some(v) = cell(ui, &mut cells, format!("p{si}.{id}.Designator"), &r.designator, widths[1]) {
                        changes.push((r, "Designator".to_string(), v));
                    }
                    for (n, name) in names.iter().enumerate() {
                        if let Some(v) = cell(ui, &mut cells, format!("p{si}.{id}.{name}"), &text(r, n + 2), widths[n + 2]) {
                            changes.push((r, name.clone(), v));
                        }
                    }
                    ui.end_row();
                }
            });
            if rows.len() > MAX_ROWS {
                ui.weak(format!("Showing {MAX_ROWS} of {} rows", rows.len()));
            }
        });
        self.pn.cells = cells;
        // A multi-unit part's parameters go to every unit; its designator renames them all anyway.
        let changes: Vec<serde_json::Value> = changes
            .into_iter()
            .map(|(r, name, value)| match r.unit && name != "Designator" {
                true => json!({"designator": r.designator, "name": name, "value": value}),
                false => json!({"sheet": r.sheet, "id": r.id, "name": name, "value": value}),
            })
            .collect();
        for c in changes {
            self.engine("sch.set_param", c);
        }
        if let Some((name, to)) = column {
            self.pn.param_rename = None;
            match to {
                Some(to) => self.engine("sch.parameters.rename_column", json!({"name": name, "to": to})),
                None => self.engine("sch.parameters.remove_column", json!({"name": name})),
            };
        }
    }
}
