//! Schematic placing tools beyond wires, parts, power ports and net labels: ports, sheet symbols
//! and entries, buses and bus entries, text and No ERC markers, as Altium's Place menu has them.
//! Each click runs the matching `sch.place.*` command.

use super::tools::{Click, SHEET_GRID, l_path, snap, tidy, xy};
use super::{DocKind, Shell};
use crate::view;
use cf_model::geom::{Coord, Point};
use cf_model::sch;
use egui::{Align2, Color32, FontId, Shape, Stroke, StrokeKind, Ui, vec2};
use serde_json::json;

#[derive(Clone, PartialEq)]
pub enum Tool {
    Port,
    SheetSymbol,
    SheetEntry,
    Bus { points: Vec<Point> },
    BusEntry,
    Text,
    NoErc,
    SignalHarness { points: Vec<Point> },
    HarnessConnector,
    HarnessEntry,
}

const DIRS: [&str; 4] = ["down_right", "up_right", "up_left", "down_left"];
const IOS: [&str; 4] = ["unspecified", "input", "output", "bidirectional"];
const SIDES: [&str; 4] = ["right", "left", "top", "bottom"];
const MIL: Coord = 25_400;

pub struct State {
    pub tool: Option<Tool>,
    port: String,
    port_io: usize,
    entry: String,
    entry_io: usize,
    /// The sheet a new sheet symbol stands for.
    child: Option<usize>,
    text: String,
    dir: usize,
    harness_type: String,
    harness_signals: String,
    harness_side: usize,
    harness_entry: String,
    harness_name: String,
}

impl Default for State {
    fn default() -> Self {
        Self { tool: None, port: "Port1".into(), port_io: 0, entry: "Entry1".into(), entry_io: 1, child: None, text: "Text".into(), dir: 0, harness_type: "SPI".into(), harness_signals: "SCK, MOSI, MISO, CS".into(), harness_side: 0, harness_entry: "SIG1".into(), harness_name: String::new() }
    }
}

/// A port just long enough for its name (about 70 mil a character at the 100 mil text size, plus
/// the ends), at least 400 mil, rounded up to 100 mil so its far end lands on the grid.
fn port_width(name: &str) -> Coord {
    ((name.chars().count() as Coord * 70 + 299) / 100 * 100).max(400) * MIL
}

/// "SIG1" -> "SIG2", "D" -> "D1": the next name after one is placed, as Altium increments them.
fn next_name(s: &str) -> String {
    let base = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let n: u64 = s[base.len()..].parse().unwrap_or(0);
    format!("{base}{}", n + 1)
}

impl Tool {
    fn name(&self) -> &'static str {
        match self {
            Tool::Port => "Port",
            Tool::SheetSymbol => "Sheet Symbol",
            Tool::SheetEntry => "Sheet Entry",
            Tool::Bus { .. } => "Bus",
            Tool::BusEntry => "Bus Entry",
            Tool::Text => "Text String",
            Tool::NoErc => "No ERC",
            Tool::SignalHarness { .. } => "Signal Harness",
            Tool::HarnessConnector => "Harness Connector",
            Tool::HarnessEntry => "Harness Entry",
        }
    }
}

impl Shell {
    /// The status bar name of the active schematic tool, if one of these is running.
    pub(super) fn sch_tool_name(&self) -> Option<&'static str> {
        self.st.tool.as_ref().map(Tool::name)
    }

    /// Menu and Active Bar commands for these tools. Esc and other tools end them.
    pub(super) fn sch_tool_command(&mut self, command: &str) -> bool {
        let sheet = self.docs.get(self.active).is_some_and(|d| d.kind == DocKind::Schematic);
        let tool = match command {
            "sch.place.port" => Tool::Port,
            "sch.place.sheet_symbol" => Tool::SheetSymbol,
            "sch.place.sheet_entry" => Tool::SheetEntry,
            "sch.place.bus" => Tool::Bus { points: vec![] },
            "sch.place.bus_entry" => Tool::BusEntry,
            "sch.place.text" => Tool::Text,
            "sch.place.signal_harness" => Tool::SignalHarness { points: vec![] },
            "sch.place.harness_connector" => Tool::HarnessConnector,
            "sch.place.harness_entry" => Tool::HarnessEntry,
            "sch.place.directives.no_erc" | "sch.place.directives.generic_no_erc" | "sch.place.no_erc" => Tool::NoErc,
            "edit.rotate" if self.st.tool == Some(Tool::BusEntry) => {
                self.st.dir = (self.st.dir + 1) % DIRS.len();
                return true;
            }
            "app.cancel" if self.st.tool.is_some() => {
                match &self.st.tool {
                    Some(Tool::Bus { points }) if !points.is_empty() => self.sch_finish_bus(),
                    Some(Tool::SignalHarness { points }) if !points.is_empty() => self.sch_finish_harness(),
                    _ => self.st.tool = None,
                }
                return true;
            }
            c => {
                // Choosing any other placing tool ends this one.
                if c.contains(".place.") || c.starts_with("pcb.route") {
                    self.st.tool = None;
                }
                return false;
            }
        };
        if !sheet {
            return false;
        }
        self.tool = super::tools::Tool::Select;
        if tool == Tool::SheetSymbol {
            let me = self.docs[self.active].index;
            let n = self.session.project.sheets.len();
            if self.st.child.is_none_or(|c| c == me || c >= n) {
                self.st.child = (0..n).find(|&i| i != me);
            }
        }
        self.st.tool = Some(tool);
        true
    }

    fn sch_finish_bus(&mut self) {
        if let Some(Tool::Bus { points }) = self.st.tool.replace(Tool::Bus { points: vec![] }) {
            let points = tidy(&points);
            if let (Some(sheet), true) = (self.sheet_index(), points.len() >= 2) {
                self.engine("sch.place.bus", json!({"sheet": sheet, "points": xy(&points)}));
            }
        }
    }

    fn sch_finish_harness(&mut self) {
        if let Some(Tool::SignalHarness { points }) = self.st.tool.replace(Tool::SignalHarness { points: vec![] }) {
            let points = tidy(&points);
            if let (Some(sheet), true) = (self.sheet_index(), points.len() >= 2) {
                let mut p = json!({"sheet": sheet, "points": xy(&points)});
                if !self.st.harness_name.trim().is_empty() {
                    p["name"] = json!(self.st.harness_name.trim());
                }
                self.engine("sch.place.signal_harness", p);
            }
        }
    }

    /// A harness connector's exit point within 100 mil of `at`, else `at`: a harness snaps to it.
    fn harness_snap(&self, sheet: usize, at: Point) -> Point {
        let Some(s) = self.session.project.sheets.get(sheet) else { return at };
        s.items
            .iter()
            .filter_map(|i| match &i.kind {
                sch::Kind::HarnessConnector(c) => Some(cf_connect::harness::exit_point(c)),
                _ => None,
            })
            .filter(|e| e.distance(at) <= (100 * MIL) as f64)
            .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
            .unwrap_or(at)
    }

    /// The harness connector under `raw` and the entry offset along its entry edge (on the grid).
    fn harness_connector_at(&self, sheet: usize, raw: Point) -> Option<(u64, Coord)> {
        let s = self.session.project.sheets.get(sheet)?;
        s.items.iter().find_map(|i| {
            let sch::Kind::HarnessConnector(c) = &i.kind else { return None };
            let (l, r, top, bottom) = (c.at.x, c.at.x + c.size.x, c.at.y, c.at.y - c.size.y);
            if raw.x < l || raw.x > r || raw.y > top || raw.y < bottom {
                return None;
            }
            let (along, limit) = if matches!(c.side, sch::Side::Left | sch::Side::Right) { (top - raw.y, c.size.y) } else { (raw.x - l, c.size.x) };
            let offset = (along as f64 / SHEET_GRID as f64).round() as Coord * SHEET_GRID;
            Some((i.id.0, offset.clamp(SHEET_GRID, (limit - SHEET_GRID).max(SHEET_GRID))))
        })
    }

    /// A click for these tools. Returns false when none is active, so the normal tools get it.
    pub(super) fn sch_tool_click(&mut self, raw: Point, click: Click) -> bool {
        let Some(tool) = self.st.tool.clone() else { return false };
        let Some(sheet) = self.sheet_index() else {
            self.st.tool = None;
            return false;
        };
        let at = snap(raw, super::prefs::sheet_grid());
        if click == Click::Right || click == Click::Double {
            match tool {
                Tool::Bus { points } if !points.is_empty() => {
                    if click == Click::Double
                        && let Some(Tool::Bus { points }) = &mut self.st.tool
                        && points.last() != Some(&at)
                    {
                        let last = *points.last().unwrap_or(&at);
                        points.extend(l_path(last, at));
                    }
                    self.sch_finish_bus();
                }
                Tool::SignalHarness { points } if !points.is_empty() => {
                    let at = self.harness_snap(sheet, at);
                    if click == Click::Double
                        && let Some(Tool::SignalHarness { points }) = &mut self.st.tool
                    {
                        if points.last() != Some(&at) {
                            let last = *points.last().unwrap_or(&at);
                            points.extend(l_path(last, at));
                        }
                    }
                    self.sch_finish_harness();
                }
                _ if click == Click::Right => self.st.tool = None,
                _ => {}
            }
            return true;
        }
        if click != Click::Left {
            return true;
        }
        match tool {
            Tool::Port => {
                let p = json!({"sheet": sheet, "at": [at.x, at.y], "name": self.st.port, "io": IOS[self.st.port_io], "width": port_width(&self.st.port)});
                if self.engine("sch.place.port", p).is_some() {
                    self.st.port = next_name(&self.st.port);
                }
            }
            Tool::SheetSymbol => match self.st.child {
                Some(child) => {
                    self.engine("sch.place.sheet_symbol", json!({"sheet": sheet, "at": [at.x, at.y], "child_sheet": child}));
                }
                None => self.messages.push("a sheet symbol stands for another sheet: add one first (Projects, right click the project, Add New to Project > Schematic)".into()),
            },
            Tool::SheetEntry => match self.sch_symbol_at(sheet, raw) {
                Some((id, side, offset)) => {
                    let p = json!({"sheet": sheet, "id": id, "name": self.st.entry, "io": IOS[self.st.entry_io], "side": side, "offset": offset});
                    if self.engine("sch.place.sheet_entry", p).is_some() {
                        self.st.entry = next_name(&self.st.entry);
                    }
                }
                None => self.messages.push("click on the left or right edge of a sheet symbol to add an entry there".into()),
            },
            Tool::Bus { mut points } => {
                match points.last() {
                    None => points.push(at),
                    Some(&last) => points.extend(l_path(last, at)),
                }
                self.st.tool = Some(Tool::Bus { points });
            }
            Tool::BusEntry => {
                self.engine("sch.place.bus_entry", json!({"sheet": sheet, "at": [at.x, at.y], "dir": DIRS[self.st.dir]}));
            }
            Tool::Text => {
                self.engine("sch.place.text", json!({"sheet": sheet, "at": [at.x, at.y], "text": self.st.text, "size": "100mil"}));
            }
            Tool::SignalHarness { mut points } => {
                let at = self.harness_snap(sheet, at);
                match points.last() {
                    None => points.push(at),
                    Some(&last) => points.extend(l_path(last, at)),
                }
                self.st.tool = Some(Tool::SignalHarness { points });
            }
            Tool::HarnessConnector => {
                let known = self.session.project.harness_types.iter().any(|t| t.name == self.st.harness_type);
                let mut p = json!({"sheet": sheet, "at": [at.x, at.y], "type": self.st.harness_type, "side": SIDES[self.st.harness_side]});
                if !known {
                    let names: Vec<String> = self.st.harness_signals.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
                    p["entries"] = json!(names);
                }
                self.engine("sch.place.harness_connector", p);
            }
            Tool::HarnessEntry => match self.harness_connector_at(sheet, raw) {
                Some((id, offset)) => {
                    let p = json!({"sheet": sheet, "id": id, "name": self.st.harness_entry, "offset": offset});
                    if self.engine("sch.place.harness_entry", p).is_some() {
                        self.st.harness_entry = next_name(&self.st.harness_entry);
                    }
                }
                None => self.messages.push("click inside a harness connector to add an entry at that height".into()),
            },
            Tool::NoErc => {
                self.engine("sch.place.no_erc", json!({"sheet": sheet, "at": [at.x, at.y]}));
            }
        }
        true
    }

    /// The sheet symbol under `raw`, which side the click is nearer, and the entry offset from the
    /// symbol's top (snapped to the grid).
    fn sch_symbol_at(&self, sheet: usize, raw: Point) -> Option<(u64, &'static str, Coord)> {
        let s = self.session.project.sheets.get(sheet)?;
        s.items.iter().find_map(|i| {
            let sch::Kind::SheetSymbol(sym) = &i.kind else { return None };
            let (l, r, top, bottom) = (sym.at.x, sym.at.x + sym.size.x, sym.at.y, sym.at.y - sym.size.y);
            let slack = 50 * MIL;
            if raw.x < l - slack || raw.x > r + slack || raw.y > top || raw.y < bottom {
                return None;
            }
            let side = if raw.x - l <= r - raw.x { "left" } else { "right" };
            let offset = ((top - raw.y) as f64 / SHEET_GRID as f64).round() as Coord * SHEET_GRID;
            Some((i.id.0, side, offset.clamp(SHEET_GRID, (sym.size.y - SHEET_GRID).max(SHEET_GRID))))
        })
    }

    /// Canvas input and preview while one of these tools is active. Returns false when none is,
    /// so the normal tools run instead.
    pub(super) fn sch_tool_frame(&mut self, resp: &egui::Response, p: &egui::Painter, xf: view::Xf) -> bool {
        // A part dragged from the Components panel and let go over the canvas goes down where it lands.
        if let Some(drag) = resp.dnd_release_payload::<super::panels::PartDrag>()
            && let Some(at) = resp.hover_pos().or(resp.interact_pointer_pos())
        {
            if !matches!(&self.tool, super::tools::Tool::PlacePart { part, .. } if *part == drag.0) {
                self.pick_part(drag.0.clone());
            }
            let tol = (8.0 / xf.zoom * view::NM_PER_MIL) as cf_model::geom::Coord;
            self.tool_click(xf.world(at), super::tools::Click::Left, tol);
        }
        if self.st.tool.is_none() {
            return false;
        }
        if self.sheet_index().is_none() {
            self.st.tool = None;
            return false;
        }
        let raw = self.dev.cursor.or_else(|| resp.hover_pos().map(|s| xf.world(s)));
        if let Some(raw) = raw {
            let click = if resp.double_clicked() {
                Some(Click::Double)
            } else if resp.clicked() {
                Some(Click::Left)
            } else if resp.secondary_clicked() {
                Some(Click::Right)
            } else {
                None
            };
            if let Some(c) = click {
                self.sch_tool_click(raw, c);
            }
        }
        if let (Some(raw), Some(tool)) = (raw, &self.st.tool) {
            self.sch_tool_draw(p, &xf, tool, snap(raw, super::prefs::sheet_grid()));
        }
        true
    }

    fn sch_tool_draw(&self, p: &egui::Painter, xf: &view::Xf, tool: &Tool, at: Point) {
        let navy = Color32::from_rgb(0x00, 0x00, 0x80);
        let c = xf.p(at);
        let thin = Stroke::new(1.0, navy);
        let cross = || {
            p.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], thin);
            p.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], thin);
        };
        let font = FontId::proportional(xf.len(100 * MIL).max(9.0));
        match tool {
            Tool::Port => {
                let (w, h) = (xf.len(port_width(&self.st.port)), xf.len(100 * MIL));
                let pts = vec![c + vec2(0.0, -h / 2.0), c + vec2(w - h / 2.0, -h / 2.0), c + vec2(w, 0.0), c + vec2(w - h / 2.0, h / 2.0), c + vec2(0.0, h / 2.0)];
                p.add(Shape::convex_polygon(pts, Color32::from_rgb(0xFF, 0xFF, 0xB0), thin));
                p.text(c + vec2(h / 2.0, 0.0), Align2::LEFT_CENTER, &self.st.port, font, navy);
            }
            Tool::SheetSymbol => {
                let r = egui::Rect::from_min_size(c, vec2(xf.len(1500 * MIL), xf.len(1000 * MIL)));
                p.rect(r, 0.0, Color32::from_rgba_unmultiplied(0x80, 0xC0, 0x80, 0x50), Stroke::new(1.5, navy), StrokeKind::Inside);
                let child = self.st.child.and_then(|i| self.session.project.sheets.get(i)).map_or("(no other sheet)", |s| s.name.as_str());
                p.text(r.min - vec2(0.0, 2.0), Align2::LEFT_BOTTOM, child, font, navy);
            }
            Tool::SheetEntry => {
                cross();
                p.text(c + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, &self.st.entry, font, navy);
            }
            Tool::Bus { points } => {
                let mut all = points.clone();
                if let Some(&last) = points.last() {
                    all.extend(l_path(last, at));
                }
                cross();
                if all.len() >= 2 {
                    p.add(Shape::line(all.iter().map(|q| xf.p(*q)).collect(), Stroke::new(xf.len(30 * MIL).max(3.0), navy)));
                }
            }
            Tool::BusEntry => {
                let d = xf.len(100 * MIL);
                let (dx, dy) = match DIRS[self.st.dir] {
                    "down_right" => (d, d),
                    "up_right" => (d, -d),
                    "up_left" => (-d, -d),
                    _ => (-d, d),
                };
                p.line_segment([c, c + vec2(dx, dy)], Stroke::new(xf.len(10 * MIL).max(1.5), navy));
            }
            Tool::SignalHarness { points } => {
                let at = self.sheet_index().map_or(at, |sh| self.harness_snap(sh, at));
                let mut all = points.clone();
                if let Some(&last) = points.last() {
                    all.extend(l_path(last, at));
                }
                let teal = Color32::from_rgb(0x00, 0x77, 0x6B);
                let c = xf.p(at);
                p.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(1.0, teal));
                p.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], Stroke::new(1.0, teal));
                if all.len() >= 2 {
                    p.add(Shape::line(all.iter().map(|q| xf.p(*q)).collect(), Stroke::new(xf.len(60 * MIL).max(4.0), teal)));
                }
            }
            Tool::HarnessConnector => {
                let n = self.st.harness_signals.split(',').filter(|n| !n.trim().is_empty()).count().max(1) as Coord;
                let r = egui::Rect::from_min_size(c, vec2(xf.len(1000 * MIL), xf.len(200 * MIL * (n + 1))));
                let teal = Color32::from_rgb(0x00, 0x77, 0x6B);
                p.rect(r, 0.0, Color32::from_rgba_unmultiplied(0x00, 0x77, 0x6B, 0x30), Stroke::new(1.5, teal), StrokeKind::Inside);
                p.text(r.min - vec2(0.0, 2.0), Align2::LEFT_BOTTOM, &self.st.harness_type, font, teal);
            }
            Tool::HarnessEntry => {
                cross();
                p.text(c + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, &self.st.harness_entry, font, navy);
            }
            Tool::Text => {
                cross();
                p.text(c, Align2::LEFT_BOTTOM, &self.st.text, font, Color32::BLACK);
            }
            Tool::NoErc => {
                let s = xf.len(40 * MIL).max(4.0);
                let red = Stroke::new(2.0, Color32::RED);
                p.line_segment([c - vec2(s, s), c + vec2(s, s)], red);
                p.line_segment([c - vec2(s, -s), c + vec2(s, -s)], red);
            }
        }
    }

    /// The active tool's options in the Properties panel. Returns false when none is active.
    pub(super) fn sch_tool_props(&mut self, ui: &mut Ui) -> bool {
        let Some(tool) = self.st.tool.clone() else { return false };
        ui.strong(tool.name());
        let sheets: Vec<(usize, String)> = self.session.project.sheets.iter().enumerate().map(|(i, s)| (i, s.name.clone())).collect();
        let me = self.sheet_index();
        let st = &mut self.st;
        egui::Grid::new("sch_tool_props").num_columns(2).show(ui, |ui| {
            let io = |ui: &mut Ui, id: &str, v: &mut usize| {
                egui::ComboBox::from_id_salt(id).selected_text(IOS[*v]).show_ui(ui, |ui| {
                    for (i, name) in IOS.iter().enumerate() {
                        ui.selectable_value(v, i, *name);
                    }
                });
            };
            match tool {
                Tool::Port => {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut st.port);
                    ui.end_row();
                    ui.label("I/O Type");
                    io(ui, "sch_port_io", &mut st.port_io);
                }
                Tool::SheetEntry => {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut st.entry);
                    ui.end_row();
                    ui.label("I/O Type");
                    io(ui, "sch_entry_io", &mut st.entry_io);
                }
                Tool::SheetSymbol => {
                    ui.label("Sheet");
                    let now = st.child.and_then(|c| sheets.iter().find(|s| s.0 == c)).map_or("(none)", |s| s.1.as_str());
                    egui::ComboBox::from_id_salt("sch_child").selected_text(now).show_ui(ui, |ui| {
                        for (i, name) in sheets.iter().filter(|s| Some(s.0) != me) {
                            ui.selectable_value(&mut st.child, Some(*i), name);
                        }
                    });
                }
                Tool::BusEntry => {
                    ui.label("Direction");
                    ui.label(format!("{} (Space)", DIRS[st.dir].replace('_', " ")));
                }
                Tool::Text => {
                    ui.label("Text");
                    ui.text_edit_singleline(&mut st.text);
                }
                Tool::Bus { .. } => {
                    ui.weak("Click corners, right click to finish. Name it with a net label like D[0..7]");
                }
                Tool::SignalHarness { .. } => {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut st.harness_name);
                    ui.end_row();
                    ui.weak("Click corners from one harness connector's exit square to another's, right click to finish");
                }
                Tool::HarnessConnector => {
                    ui.label("Harness type");
                    ui.text_edit_singleline(&mut st.harness_type);
                    ui.end_row();
                    ui.label("Signals");
                    ui.text_edit_singleline(&mut st.harness_signals);
                    ui.end_row();
                    ui.label("Exit side");
                    egui::ComboBox::from_id_salt("harness_side").selected_text(SIDES[st.harness_side]).show_ui(ui, |ui| {
                        for (i, name) in SIDES.iter().enumerate() {
                            ui.selectable_value(&mut st.harness_side, i, *name);
                        }
                    });
                }
                Tool::HarnessEntry => {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut st.harness_entry);
                    ui.end_row();
                    ui.weak("Click inside a harness connector, at the height of the new entry");
                }
                Tool::NoErc => {
                    ui.weak("Click a pin end so ERC does not report it");
                }
            }
            ui.end_row();
        });
        ui.add_space(8.0);
        true
    }

    /// A canvas click from anywhere (the canvas or the dev hook): these tools first, then the rest.
    pub(super) fn any_click(&mut self, raw: Point, click: Click, tol: Coord) {
        if matches!(click, Click::Left | Click::Right) && self.pe_click(raw, click == Click::Left, tol) {
            return;
        }
        if click != Click::Ctrl && self.sch_tool_click(raw, click) {
            return;
        }
        self.tool_click(raw, click, tol);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ports_fit_their_names() {
        use super::{MIL, port_width};
        assert_eq!(port_width("A"), 400 * MIL);
        assert_eq!(port_width("Port1"), 600 * MIL);
        assert_eq!(port_width("SPI_CLOCK_OUT"), 1200 * MIL);
    }

    #[test]
    fn names_count_up() {
        assert_eq!(super::next_name("SIG1"), "SIG2");
        assert_eq!(super::next_name("D"), "D1");
        assert_eq!(super::next_name("A9"), "A10");
    }
}
