//! Interactive tools: parts, wires, power ports, net labels and junctions on sheets; routing and
//! vias on boards; select, move, rotate and delete on both. Every change is an engine command.

use super::{DocKind, Shell};
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Placement, Point, pt};
use coppercraft_model::{pcb, sch};
use egui::{Align2, Color32, FontId, Shape, Stroke};
use serde_json::{Value, json};

/// 100 mil, the schematic snap grid.
#[cfg(test)]
const SHEET_GRID: Coord = 2_540_000;
/// 0.25 mm, the board snap grid.
#[cfg(test)]
const BOARD_GRID: Coord = 250_000;
/// How near (in screen pixels) the cursor must be to pick an object or snap to a pad.
pub(super) const PICK_PX: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Tool {
    Select,
    PlacePart { part: String, rotation: f64 },
    Wire { points: Vec<Point> },
    Power { net: String, style: Option<sch::PowerStyle> },
    Label { text: String },
    Junction,
    /// No ERC: a click on a pin marks it as deliberately unconnected.
    NoErc,
    Route { points: Vec<Point>, net: Option<String>, layer: u8 },
    Via,
    /// Pasting: the clipboard JSON follows the cursor until a click drops it.
    Paste { clip: Value },
    /// Board shape: two corners of a rectangle, or the corners of a polygon.
    Shape { points: Vec<Point>, rect: bool },
    /// Polygon pour: its corners so far.
    Pour { points: Vec<Point> },
    /// A silkscreen string.
    Text,
    /// A mounting hole.
    Hole,
    /// Differential pair routing: the first part, pair name and pad clicked.
    DiffPair { from: Option<(String, String, Point)> },
    /// Arrange Within Rectangle: the first corner once clicked.
    Arrange { corner: Option<Point> },
    /// Fill, Solid Region, cutouts and keepouts (shell/areas.rs): the corners so far.
    Area { kind: super::areas::Area, points: Vec<Point> },
    /// Board Copy or Cut waiting for its reference point (shell/boardpaste.rs).
    Reference { cut: bool },
    /// Board Paste Array: the circle's centre once clicked (circular arrays).
    Array { clip: Value, center: Option<Point> },
    /// Via stitching's area: the first corner once clicked (shell/stitching.rs).
    StitchArea { first: Option<Point> },
    /// Place > Pad Array on a board: the click puts the array down (shell/pad_array.rs).
    PadArray,
    /// Place > Dimension: the points clicked so far (shell/dimtool.rs).
    Dimension { points: Vec<Point> },
    /// Pads, arcs, origin, Select Net, Unroute and Edit Board Shape (shell/board_edit.rs).
    Edit(super::board_edit::Edit),
    /// Break Track, Drag Track End, Slice Tracks and Move Component: the first pick (shell/trackedit.rs).
    Track { op: super::trackedit::Op, from: Option<(Point, u64)> },
    /// Lasso Select: the corners clicked so far (shell/selmore.rs).
    Lasso { points: Vec<Point> },
    /// Inside Area, Outside Area and Toggle Selection on a board: which of `AREAS`, and the first corner (shell/selmore.rs).
    Pick { area: usize, corner: Option<Point> },
    /// Interactive (Diff Pair) Length Tuning (shell/tune_tool.rs).
    Tune(Box<super::tune_tool::Tune>),
    /// Board Planning Mode's split line and move board shape tools (shell/planning.rs).
    Plan(super::planning::PlanTool),
}

/// Tool options the Properties panel edits, kept between uses.
pub struct Opts {
    pub power_net: String,
    pub label: String,
    increment_label: bool,
    /// Font and justification for the next net labels.
    label_font: coppercraft_model::pcb::TextFont,
    label_justify: sch::Justify,
    /// Width and colour for the next wires, from the Tab-pause Properties (Small and the theme colour by default).
    wire_width: String,
    wire_color: String,
    pub width: String,
    pub via_diameter: String,
    pub via_hole: String,
    pub search: String,
    /// The route width was typed in, so it no longer follows the Width rule.
    pub width_set: bool,
    /// Via (diameter, hole) chosen while routing (Shift+V); None follows the Routing Via rule.
    pub route_via: Option<(Coord, Coord)>,
    /// Routing corner style, an index into boardtools::CORNERS.
    pub corner: u8,
    /// Space while routing: the other leg of each corner comes first.
    pub route_flip: bool,
    /// Routing arc radius (comma and period); None is four track widths.
    pub arc_radius: Option<coppercraft_model::geom::Coord>,
    /// The part being placed goes on the bottom side (L) / is mirrored in x, y (X, Y).
    pub bottom: bool,
    pub mirror: (bool, bool),
    pub corner_radius: String,
    pub pour_net: Option<String>,
    pub text: String,
    pub text_height: String,
    pub text_rotation: f64,
    pub hole: String,
    /// The designator being dragged on its own (instead of the selection).
    pub drag_text: Option<String>,
    /// Where the last plain click was and what it picked: a second click there takes the next object.
    pub last_pick: Option<(Point, Sel)>,
    /// Tab was pressed while placing: put the cursor in the tool's name field.
    pub focus: bool,
    /// P,P: the Components search takes the keyboard on its next draw.
    pub search_focus: bool,
    /// Tab paused the tool to edit its Properties (pause.rs).
    pub paused: bool,
    /// Where the pointer was last on the drawing: the tool stays there while paused.
    pub pointer: Option<Point>,
    /// The copper layer picked for the track while paused.
    pub paused_layer: Option<u8>,
    /// Routing conflict mode, an index into live_route::MODES.
    pub route_mode: u8,
    /// Move Selection (M,S) is armed: the next drag moves objects without dragging their wires along.
    pub plain_move: bool,
    /// Move or Move Selection (M,M and M,S): 1 waits for the click that picks what to move, 2 carries it until the next click.
    pub carry: u8,
    /// Whether the live drag preview was drawn as a plain move.
    pub preview_plain: bool,
    /// A drag offset whose push was refused: the preview keeps the last offset that worked.
    pub drag_refused: Option<Point>,
    /// Shift is held over the canvas.
    pub shift: bool,
    /// Where a box selection on the board started (a drag that began on nothing).
    pub boxsel: Option<super::boxsel::BoxSel>,
    /// Ctrl (Cmd on a Mac) held, set each frame: a box toggles what it takes.
    pub ctrl: bool,
    /// The list of what the last click could have meant.
    pub pick_list: Option<super::pick_list::PickList>,
}

impl Default for Opts {
    fn default() -> Self {
        Self { power_net: "GND".into(), label: "NET1".into(), increment_label: false, label_font: Default::default(), label_justify: Default::default(), wire_width: "Small".into(), wire_color: String::new(), width: "0.25mm".into(), via_diameter: "0.6mm".into(), via_hole: "0.3mm".into(), search: String::new(), width_set: false, route_via: None, corner: 0, route_flip: false, arc_radius: None, bottom: false, mirror: (false, false), corner_radius: "0mm".into(), pour_net: None, text: "TEXT".into(), text_height: "1mm".into(), text_rotation: 0.0, hole: "3.2mm".into(), drag_text: None, last_pick: None, focus: false, search_focus: false, paused: false, pointer: None, paused_layer: None, route_mode: 0 , plain_move: false, shift: false, carry: 0, preview_plain: false, drag_refused: None, boxsel: None, ctrl: false, pick_list: None }
    }
}

impl Opts {
    /// Leave the Tab pause and discard any focus request the Properties panel has yet to consume.
    pub(super) fn resume(&mut self) -> bool {
        let was_paused = std::mem::take(&mut self.paused);
        self.paused_layer = None;
        if was_paused {
            self.focus = false;
        }
        was_paused
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Click {
    Left,
    Right,
    Double,
    /// Ctrl+click: highlight the net under the cursor.
    Ctrl,
}

// ---- pure geometry, unit tested below

pub use coppercraft_engine::sch_snap::snap;

/// The points after `a` of a wire to `b`: horizontal first, then vertical.
#[cfg(test)]
pub fn l_path(a: Point, b: Point) -> Vec<Point> {
    if a.x == b.x || a.y == b.y { vec![b] } else { vec![pt(b.x, a.y), b] }
}

/// Drop repeated points and the middle of straight runs.
pub fn tidy(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    for &q in points {
        if out.last() == Some(&q) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            if (b - a).cross(q - b) == 0 && (b - a).dot(q - b) > 0 {
                out.pop();
            }
        }
        out.push(q);
    }
    out
}

pub(super) fn xy(points: &[Point]) -> Value {
    json!(points.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>())
}

pub(super) fn len(s: &str) -> Option<Coord> {
    serde_json::from_value::<coppercraft_engine::commands::Len>(json!(s)).ok().map(|l| l.0)
}

impl Tool {
    pub fn name(&self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::PlacePart { .. } => "Place Part",
            Tool::Wire { .. } => "Wire",
            Tool::Power { .. } => "Power Port",
            Tool::Label { .. } => "Net Label",
            Tool::Junction => "Junction",
            Tool::NoErc => "No ERC",
            Tool::Route { .. } => "Interactive Routing",
            Tool::Via => "Via",
            Tool::Paste { .. } => "Paste",
            Tool::Shape { .. } => "Board Shape",
            Tool::Pour { .. } => "Polygon Pour",
            Tool::Text => "String",
            Tool::Hole => "Hole",
            Tool::DiffPair { .. } => "Interactive Differential Pair Routing",
            Tool::Arrange { .. } => "Arrange Within Rectangle",
            Tool::Area { kind, .. } => kind.name(),
            Tool::Edit(e) => e.name(),
            Tool::Reference { .. } => "Copy Reference",
            Tool::Array { .. } => "Paste Array",
            Tool::StitchArea { .. } => "Stitching Area",
            Tool::PadArray => "Pad Array",
            Tool::Dimension { .. } => "Dimension",
            Tool::Track { op, .. } => op.name(),
            Tool::Lasso { .. } => "Lasso Select",
            Tool::Pick { area, .. } => super::selmore::AREAS[*area].1,
            Tool::Tune(t) => t.name(),
            Tool::Plan(t) => t.name(),
        }
    }
}

fn power_style(net: &str, style: Option<sch::PowerStyle>) -> sch::PowerStyle {
    style.unwrap_or_else(|| {
        if net.to_ascii_uppercase().contains("GND") { sch::PowerStyle::PowerGround } else { sch::PowerStyle::Bar }
    })
}


impl Shell {
    pub(super) fn sheet_index(&self) -> Option<usize> {
        self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic && d.index < super::panels::PART_DOC).map(|d| d.index)
    }

    pub(super) fn board_index(&self) -> Option<usize> {
        self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb && d.index < super::panels::PART_DOC).map(|d| d.index)
    }

    /// Commands the tools own. Returns false for anything else (and for a tool in the wrong editor).
    pub(super) fn tool_command(&mut self, command: &str) -> bool {
        if self.edit_tool(command) {
            return true;
        }
        if self.tool_key(command) || self.board_tool(command) || self.pair_tool(command) || self.tune_tool(command) || self.area_tool(command) || self.stitch_command(command) || self.pad_array_command(command) || self.dim_tool(command) || self.align_command(command) || self.panelize_command(command) || self.outputs_command(command) || self.track_command(command) || self.selmore_command(command) || self.part_action(command) {
            return true;
        }
        let (sheet, board) = (self.sheet_index().is_some(), self.board_index().is_some());
        let tool = match command {
            "sch.place.wire" if sheet => Tool::Wire { points: vec![] },
            "sch.place.power_port" if sheet => Tool::Power { net: self.opts.power_net.clone(), style: None },
            "sch.place.power.gnd" if sheet => Tool::Power { net: "GND".into(), style: Some(sch::PowerStyle::PowerGround) },
            "sch.place.power.vcc" if sheet => Tool::Power { net: "VCC".into(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.plus_12" if sheet => Tool::Power { net: "+12".into(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.plus_5" if sheet => Tool::Power { net: "+5".into(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.plus_3v3" if sheet => Tool::Power { net: "+3.3".into(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.minus_5" if sheet => Tool::Power { net: "-5".into(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.arrow" if sheet => Tool::Power { net: self.opts.power_net.clone(), style: Some(sch::PowerStyle::Arrow) },
            "sch.place.power.bar" if sheet => Tool::Power { net: self.opts.power_net.clone(), style: Some(sch::PowerStyle::Bar) },
            "sch.place.power.wave" if sheet => Tool::Power { net: self.opts.power_net.clone(), style: Some(sch::PowerStyle::Wave) },
            "sch.place.power.circle" if sheet => Tool::Power { net: self.opts.power_net.clone(), style: Some(sch::PowerStyle::Circle) },
            "sch.place.power.signal_ground" if sheet => Tool::Power { net: "GND".into(), style: Some(sch::PowerStyle::SignalGround) },
            "sch.place.power.earth" if sheet => Tool::Power { net: "GND".into(), style: Some(sch::PowerStyle::Earth) },
            "sch.place.net_label" if sheet => Tool::Label { text: self.opts.label.clone() },
            "sch.place.manual_junction" if sheet => Tool::Junction,
            "sch.place.directives.no_erc" | "sch.place.directives.generic_no_erc" if sheet => Tool::NoErc,
            "sch.place.part" | "pcb.place.component" if sheet || board => {
                self.show_panel("view.panel.components");
                self.opts.search_focus = true;
                (self.opts.bottom, self.opts.mirror) = (false, (false, false));
                Tool::Select
            }
            "pcb.route.interactive" | "pcb.place.interactive_routing" if board => Tool::Route { points: vec![], net: None, layer: 0 },
            "pcb.place.via" if board => Tool::Via,
            "edit.rotate" => {
                if !self.session.selection.is_empty() {
                    self.engine_start("edit.rotate", json!({}));
                }
                return true;
            }
            "edit.delete" => {
                if !self.session.selection.is_empty() {
                    self.engine_start("edit.delete", json!({}));
                }
                return true;
            }
            "app.cancel" => {
                self.cancel();
                return true;
            }
            _ => return false,
        };
        self.opts.resume();
        self.tool = tool;
        true
    }

    pub(super) fn show_panel(&mut self, panel: &str) {
        self.dock_show(panel);
    }

    /// Esc, and a right click in a tool, as in Altium: the first ends what is in progress (the
    /// track or wire chain, a shape's corners, a half-drawn arc or dimension) and keeps the tool;
    /// the next leaves the tool. With the select tool Esc clears the selection.
    pub(super) fn cancel(&mut self) {
        if self.poly_drop() {
            return;
        }
        self.st.selected_entry = None;
        self.st.part_text = None;
        use super::board_edit::Edit;
        self.opts.resume();
        if self.opts.carry != 0 {
            self.opts.carry = 0;
            self.opts.plain_move = false;
            (self.drag, self.drag_view) = (None, None);
            return;
        }
        match self.tool.clone() {
            Tool::Wire { points, .. } | Tool::Route { points, .. } if !points.is_empty() => self.finish(),
            Tool::Shape { points, rect: false } | Tool::Pour { points } if !points.is_empty() => self.board_finish(),
            Tool::Shape { points, rect: true } if !points.is_empty() => self.tool = Tool::Shape { points: vec![], rect: true },
            Tool::Arrange { corner: Some(_) } => self.tool = Tool::Arrange { corner: None },
            Tool::DiffPair { from: Some(_) } => self.tool = Tool::DiffPair { from: None },
            Tool::Tune(t) if t.start.is_some() => self.tool = Tool::Tune(Box::new(t.dropped())),
            Tool::Plan(super::planning::PlanTool::Split { a: Some(_) }) => self.tool = Tool::Plan(super::planning::PlanTool::Split { a: None }),
            Tool::Plan(super::planning::PlanTool::Move { from: Some(_) }) => self.tool = Tool::Plan(super::planning::PlanTool::Move { from: None }),
            Tool::StitchArea { first: Some(_) } => self.tool = Tool::StitchArea { first: None },
            Tool::Track { op, from: Some(_) } => self.tool = Tool::Track { op, from: None },
            Tool::Lasso { points } if !points.is_empty() => self.lasso_finish(),
            Tool::Pick { area, corner: Some(_) } => self.tool = Tool::Pick { area, corner: None },
            Tool::Dimension { points } if !points.is_empty() => {
                self.dim_click(points[0], Click::Right);
            }
            Tool::Area { points, .. } if !points.is_empty() => self.area_finish(),
            Tool::Reference { .. } => self.reference_done(None),
            Tool::Edit(Edit::Arc { centre: Some(_), .. }) => self.tool = Tool::Edit(Edit::Arc { centre: None, start: None }),
            Tool::Edit(Edit::Draw { kind, pts }) if !pts.is_empty() => self.tool = Tool::Edit(Edit::Draw { kind, pts: vec![] }),
            Tool::Edit(Edit::Shape { held: Some(_) }) => self.tool = Tool::Edit(Edit::Shape { held: None }),
            Tool::Select => {
                self.set_net_hl(None);
                let _ = self.session.run("edit.select", json!({"items": []}));
            }
            _ => self.tool = Tool::Select,
        }
    }

    /// Commit the wire or track in progress (if it has a length) and start the next one.
    fn finish(&mut self) {
        match std::mem::replace(&mut self.tool, Tool::Select) {
            Tool::Wire { points, .. } => {
                let points = tidy(&points);
                if let (Some(sheet), true) = (self.sheet_index(), points.len() >= 2) {
                    let mut p = json!({"sheet": sheet, "points": xy(&points), "inline": true});
                    if self.opts.wire_width != "Small" { p["width"] = json!(self.opts.wire_width); }
                    if !self.opts.wire_color.trim().is_empty() { p["color"] = json!(self.opts.wire_color.trim()); }
                    self.engine("sch.place.wire", p);
                }
                self.tool = Tool::Wire { points: vec![] };
            }
            Tool::Route { .. } => self.live_finish(),
            other => self.tool = other,
        }
    }

    /// A snapped board point and, when it lands on a pad, via or track end, that object's net
    /// (None for no net).
    pub(super) fn board_snap(&self, raw: Point, tol: Coord) -> (Point, Option<Option<String>>) {
        let (at, copper, _) = self.board_line(raw, tol);
        (at, copper)
    }

    /// Where the active tool would put something for a raw cursor point.
    pub(super) fn tool_point(&self, raw: Point, tol: Coord) -> Point {
        self.tool_line(raw, tol).0
    }

    /// One click on the canvas at a raw document point.
    pub(super) fn tool_click(&mut self, raw: Point, click: Click, tol: Coord) {
        let list = self.opts.pick_list.take();
        // Paused by Tab: of the clicks, only one on the overlay's button carries on.
        if self.opts.paused {
            return;
        }
        if click == Click::Ctrl && !self.plan_on() {
            // Highlight the net under the cursor on every document; on nothing, or copper on no
            // net, clear it.
            let name = self.net_at(raw, tol);
            self.set_net_hl(name);
            return;
        }
        // A right click is Esc in every tool but the select tool (where it is the context menu),
        // and the array and stitching tools, which go back to their dialogs.
        if click == Click::Right && (self.tool != Tool::Select || self.opts.carry != 0) && !matches!(self.tool, Tool::Array { .. } | Tool::StitchArea { first: None } | Tool::PadArray) {
            self.cancel();
            return;
        }
        // A pour with no net chosen takes the net of the copper under its first click (Altium's
        // default); after that the last-used net stays.
        if click == Click::Left && self.opts.pour_net.is_none() && matches!(&self.tool, Tool::Pour { points } if points.is_empty()) {
            self.opts.pour_net = self.copper_net(raw, tol).flatten();
        }
        // Picking uses the raw pointer. Placement tools share one snap result for the click.
        let at = if self.tool == Tool::Select { raw } else { self.tool_point(raw, tol) };
        if self.edit_tool_click(raw, at, click, tol)
            || self.plan_click(raw, at, click)
            || self.board_tool_click(at, click)
            || self.pair_tool_click(at, click, tol)
            || self.tune_click(at, click, tol)
            || self.area_tool_click(at, click)
            || self.bpaste_click(at, click)
            || self.stitch_click(at, click)
            || self.pad_array_click(at, click)
            || self.dim_click(at, click)
            || self.track_click(raw, at, click, tol)
            || self.lasso_click(raw, click)
            || self.area_pick_click(raw, at, click, tol)
        {
            return;
        }
        if click == Click::Double && self.tool == Tool::Select && self.opts.carry == 0 && !self.opts.shift {
            if self.select_sheet_entry(raw, tol) {
                self.dispatch("edit.properties");
            } else if let Some(hit) = self.held_pick(raw, tol).or_else(|| self.pick_at(raw, tol)) {
                self.sch_double_click(hit);
            }
            return;
        }
        let selection_click = self.tool == Tool::Select && self.opts.carry == 0;
        if click != Click::Left && !(selection_click && self.opts.shift && click == Click::Double) {
            if matches!(self.tool, Tool::Wire { .. } | Tool::Route { .. }) {
                self.finish();
            }
            return;
        }
        if self.tool == Tool::Select && self.carry_click(raw, tol) {
            return;
        }
        let (sheet, board) = (self.sheet_index().unwrap_or(0), self.board_index().unwrap_or(0));
        match self.tool.clone() {
            Tool::Edit(_) => {}
            Tool::Shape { .. } | Tool::Pour { .. } | Tool::Text | Tool::Hole | Tool::DiffPair { .. } | Tool::Arrange { .. } | Tool::Area { .. } | Tool::Reference { .. } | Tool::Array { .. } | Tool::StitchArea { .. } | Tool::PadArray | Tool::Dimension { .. } | Tool::Track { .. } | Tool::Lasso { .. } | Tool::Pick { .. } | Tool::Tune(_) | Tool::Plan(_) => {}
            Tool::Select => {
                if self.opts.shift {
                    if self.toggle_part_text(raw, tol) {
                        return;
                    }
                    let all = self.choices_at(raw, tol);
                    if let Some(&hit) = all.first() {
                        self.st.selected_entry = None;
                        let before = self.session.selection.clone();
                        self.toggle_clicked_selection(hit);
                        if !before.contains(&hit) && self.pick_in_doubt(&all) {
                            self.pick_list_open(raw, all, 0, before);
                        }
                    }
                    return;
                }
                if self.select_part_text(raw, tol) || self.select_sheet_entry(raw, tol) {
                    return;
                }
                let again = self.held_pick(raw, tol).is_some();
                let (all, next) = self.next_picks(raw, tol);
                let hit = all.get(next).copied();
                self.opts.last_pick = hit.map(|h| (raw, h));
                if hit.is_none() {
                    self.set_net_hl(None);
                }
                let _ = self.session.run("edit.select", json!({"items": hit.into_iter().collect::<Vec<_>>()}));
                // A click again in the same spot leaves the list where it was.
                let at = list.filter(|l| l.is_at(raw, tol)).map_or(raw, |l| l.at);
                if again || self.pick_in_doubt(&all) {
                    self.pick_list_open(at, all, next, vec![]);
                }
            }
            Tool::Wire { mut points } => {
                // A second click on the last point ends the wire there, as in Altium.
                let again = points.len() >= 2 && points.last() == Some(&at);
                self.sch_wire_click(&mut points, at);
                // A wire ends on the pin end, wire or port it reaches, as in Altium.
                let done = again || self.sch_wire_lands(&points, at);
                self.tool = Tool::Wire { points };
                if done {
                    self.finish();
                }
            }
            Tool::Route { .. } => {
                let start = if self.live.is_none() { self.route_from(raw, tol) } else { None };
                let (snapped, copper, on) = start.unwrap_or_else(|| {
                    let (at, copper) = self.board_snap(raw, tol);
                    (at, copper, None)
                });
                // Started on copper of another layer: route there, as Altium does.
                self.route_layer_current(on);
                if copper.is_none() && self.live.is_none() && self.layers[self.active_layer].id.is_copper() {
                    self.messages.push("No copper here: starting a free track on no net (start on a pad, via or track to route a net)".into());
                }
                // A start on a net of a differential pair offers Route as pair (pair_offer.rs).
                if self.live.is_some() || !self.pair_offer_start(snapped, &copper, tol) {
                    self.live_click(if copper.is_some() { snapped } else { at }, copper);
                }
            }
            // On a board the part's footprint goes on alone (designator R? and so on).
            Tool::PlacePart { part, rotation } if self.board_index().is_some() => {
                let at = self.board_part_origin(&part, rotation, at);
                self.engine_start("pcb.place.footprint", json!({"board": board, "part": part, "at": [at.x, at.y], "rotation": rotation, "bottom": self.opts.bottom}));
            }
            Tool::PlacePart { part, rotation } => {
                // The pins, not the origin, land on the grid; X and Y mirror in place.
                let pl = self.sch_part_placement(&part, rotation, at);
                let p = json!({"sheet": sheet, "part": part, "at": [pl.at.x, pl.at.y], "rotation": pl.rotation, "mirror": pl.mirror, "value": self.pn_place_value(), "designator": self.pn_place_designator(), "inline": true});
                if self.engine("sch.place.part", p).is_some() {
                    self.pn_placed();
                }
            }
            Tool::Power { net, style } => {
                let style = power_style(&net, style);
                let ground = style.is_ground();
                let p = json!({"sheet": sheet, "at": [at.x, at.y], "net": net, "style": style, "angle": self.sch_power_angle(ground)});
                self.engine("sch.place.power_port", p);
            }
            Tool::Label { text } => {
                let mut p = super::font_pick::params(&self.opts.label_font, "");
                p.extend([("sheet", json!(sheet)), ("at", json!([at.x, at.y])), ("text", json!(text)), ("angle", json!(self.sch_label_angle())), ("justify", json!(self.opts.label_justify))].map(|(k, v)| (k.to_string(), v)));
                let p = serde_json::Value::Object(p);
                if self.engine("sch.place.net_label", p).is_some() && self.opts.increment_label && text.ends_with(|c: char| c.is_ascii_digit()) {
                    let next = super::sch_tools::next_name_by(&text, super::prefs::auto_increment().0);
                    (self.tool, self.opts.label) = (Tool::Label { text: next.clone() }, next);
                }
            }
            Tool::Junction => {
                self.engine("sch.place.manual_junction", json!({"sheet": sheet, "at": [at.x, at.y]}));
            }
            Tool::NoErc => {
                self.engine("sch.place.no_erc", json!({"sheet": sheet, "at": [at.x, at.y]}));
            }
            Tool::Paste { clip } => {
                self.paste_at(clip, at, sheet, board);
                self.tool = Tool::Select;
            }
            Tool::Via => {
                // A via on copper of one net takes it, in the open none; on two or more nets a list asks.
                self.via_place(board, at);
            }
        }
    }

    /// Keep Shift and Ctrl (Cmd on a Mac) as held over a canvas. Returns whether the real Ctrl is.
    pub(super) fn read_modifiers(&mut self, resp: &egui::Response) -> bool {
        let held = resp.ctx.input(|i| i.modifiers);
        let ctrl = held.command || held.ctrl;
        (self.opts.shift, self.opts.ctrl) = (held.shift || self.dev.shift, ctrl || self.dev.ctrl);
        ctrl
    }

    /// A drag on a sheet, a board or a part: the select tool moves what is under the press, or draws
    /// a selection box from empty canvas; a two-point tool places its shape.
    pub(super) fn canvas_drag(&mut self, resp: &egui::Response, xf: &view::Xf, raw: Option<Point>, tol: Coord) {
        if self.opts.carry != 0 {
            return;
        }
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(start) = resp.ctx.input(|i| i.pointer.press_origin()).map(|s| xf.world(s))
        {
            self.drag_begin(start, tol);
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            match raw {
                Some(end) => self.drag_end(end),
                None => {
                    (self.drag, self.drag_view, self.opts.boxsel) = (None, None, None);
                    (self.opts.drag_text, self.opts.drag_refused) = (None, None);
                    self.pn.pe.drop_drag();
                    self.two_drop();
                }
            }
        }
        self.drag_right_press(&resp.ctx);
    }

    /// Canvas input and the tool overlay, after the document is drawn.
    pub(super) fn tool_frame(&mut self, resp: &egui::Response, p: &egui::Painter, xf: view::Xf) {
        self.plan_guard();
        self.lining_zoom(&xf);
        let tol = (PICK_PX / xf.zoom * view::NM_PER_MIL) as Coord;
        let raw = self.pointer(resp, &xf);
        // Read before the click: the right click that ends a tool must not also open the menu.
        let busy = self.tool != Tool::Select || self.opts.carry != 0;
        let two = self.two_points();
        if two {
            self.canvas_drag(resp, &xf, raw, tol);
        }
        let right = self.right_clicked(resp);
        if let Some(raw) = raw {
            let ctrl = self.read_modifiers(resp);
            if resp.double_clicked() {
                self.cross.centre |= self.tool == Tool::Select && self.st.tool.is_none();
                self.tool_click(raw, Click::Double, tol);
            } else if resp.clicked() {
                self.tool_click(raw, if ctrl && self.tool == Tool::Select { Click::Ctrl } else { Click::Left }, tol);
            } else if right {
                self.tool_click(raw, Click::Right, tol);
            }
        }
        if self.tool == Tool::Select && !two {
            self.canvas_drag(resp, &xf, raw, tol);
        }
        // The net under the cursor, for the status bar.
        self.lib_board_menu(resp, raw, tol);
        self.sch_menu(resp, raw, tol, busy);
        self.hover_net = raw.filter(|_| !self.plan_on()).and_then(|q| Some(self.copper_net(q, tol)?.unwrap_or_else(|| "No Net".into())));
        if let (Some(_), Some(now)) = (self.drag, raw) {
            self.drag_preview(now);
            if let Some(start) = self.drag.filter(|_| self.drag_view.is_some()) {
                self.draw_lines_up(p, &xf, &self.drag_line(start, now).1);
            }
        }
        if let Some(cur) = raw.filter(|_| self.opts.boxsel.is_some()) {
            self.box_frame(p, &xf, cur);
        }
        // Hover highlight, as Altium's: the object the select tool would pick, when nothing is
        // being dragged or boxed.
        let hover = raw.filter(|_| self.tool == Tool::Select && self.drag.is_none() && self.opts.boxsel.is_none() && self.opts.carry == 0 && (resp.hovered() || self.dev.cursor.is_some()));
        self.pick_list_frame(&resp.ctx, p.clip_rect(), &xf, tol);
        self.draw_selection(p, &xf, hover, tol);
        self.poly_draw(p, &xf, hover, tol);
        self.edit_overlay(p, &xf);
        self.via_pick_popup(&resp.ctx, p, &xf);
        self.pair_offer_popup(&resp.ctx, p, &xf);
        self.size_pick_popup(&resp.ctx, &xf);
        if let (Some(raw), Tool::Route { .. }, false) = (raw, &self.tool, self.opts.paused) {
            self.live_move(self.tool_point(raw, tol));
        }
        self.paste_ghost_sync();
        self.board_ghost_sync();
        if let Some(raw) = raw {
            if self.tool != Tool::Select {
                let (at, guides) = self.tool_line(raw, tol);
                self.draw_tool(p, &xf, at);
                self.draw_lines_up(p, &xf, &guides);
                self.draw_edge_size(p, &xf, at);
            }
            if self.kind() == DocKind::Schematic {
                self.snap_marker(p, &xf, raw);
            } else if let Some(at) = self.route_target(raw, tol) {
                super::sch_snap::draw_marker(p, xf.p(at), 7.0);
            }
        }
    }

    fn grid(&self) -> Coord {
        if self.kind() == DocKind::Schematic { super::viewcmds::sheet_step() } else { super::board_props::step() }
    }

    /// Move and Move Selection, as in Altium: the first click picks the object (or, with something
    /// already selected and nothing under the click, uses the click as the reference point), the
    /// object then follows the cursor, and the second click puts it down.
    fn carry_click(&mut self, raw: Point, tol: Coord) -> bool {
        match self.opts.carry {
            1 => {
                let hit = self.pick_at(raw, tol);
                if let Some(h) = hit.filter(|h| !self.session.selection.contains(h)) {
                    let _ = self.session.run("edit.select", json!({"items": [h]}));
                }
                self.grab_parts();
                if !self.session.selection.is_empty() {
                    (self.drag, self.drag_view, self.opts.carry) = (Some(raw), None, 2);
                }
                true
            }
            2 => {
                self.opts.carry = 0;
                self.drag_end(raw);
                true
            }
            _ => false,
        }
    }

    /// Toggle the picked object, respecting PCB unions just as ordinary selection does.
    pub(super) fn toggle_clicked_selection(&mut self, picked: Sel) {
        let mut items = self.session.selection.clone();
        if items.contains(&picked) {
            let union = match picked {
                Sel::Board { board, id } => self.session.project.boards.get(board)
                    .and_then(|b| b.unions.iter().find(|u| u.members.iter().any(|m| m.0 == id)))
                    .map(|u| (board, &u.members)),
                Sel::Sheet { .. } | Sel::Part { .. } => None,
            };
            items.retain(|sel| *sel != picked && !matches!(
                (union, sel),
                (Some((board, members)), Sel::Board { board: b, id }) if *b == board && members.iter().any(|m| m.0 == *id)
            ));
        } else {
            items.push(picked);
        }
        let _ = self.session.run("edit.select", json!({"items": items}));
    }

    /// What is under a raw point in the active document, in the order clicks take it.
    pub(super) fn picks_at(&self, raw: Point, tol: Coord) -> Vec<Sel> {
        if self.plan_on() {
            return vec![];
        }
        match (self.sheet_index(), self.board_index()) {
            (Some(sheet), _) => self.session.project.sheets.get(sheet).and_then(|s| super::sch_filter::pick(s, raw, tol, super::sch_filter::filter())).map(|id| Sel::Sheet { sheet, id }).into_iter().collect(),
            (_, Some(board)) => self.board_under(raw, tol, super::board_props::filter()).into_iter().map(|u| match u.item {
                Some(item) => Sel::Part { board, id: u.id, item },
                None => Sel::Board { board, id: u.id },
            }).chain(self.arrays_under(raw, tol)).collect(),
            _ => vec![],
        }
    }

    /// What a press at `raw` takes hold of: what is selected there, otherwise the first thing.
    /// Inside a pour or region, away from its edge, is open canvas for a box (as for a click on empty space).
    pub(super) fn press_hit(&self, raw: Point, tol: Coord) -> Option<Sel> {
        self.selected_under(raw, tol).or_else(|| self.pick_at(raw, tol).filter(|h| !self.in_area(*h, raw, tol)))
    }

    fn selected_under(&self, raw: Point, tol: Coord) -> Option<Sel> {
        self.picks_at(raw, tol).into_iter().find(|s| self.session.selection.contains(s) && !self.in_area(*s, raw, tol))
    }

    /// The first thing under a raw point.
    pub(super) fn pick_at(&self, raw: Point, tol: Coord) -> Option<Sel> {
        self.picks_at(raw, tol).into_iter().next()
    }

    /// What the last click picked, when `raw` is in the same spot and it is still selected.
    fn held_pick(&self, raw: Point, tol: Coord) -> Option<Sel> {
        self.opts.last_pick.filter(|(at, s)| at.distance(raw) <= (tol / 2) as f64 && self.session.selection.contains(s)).map(|p| p.1)
    }

    /// What clicks at `raw` go through: [`Shell::picks_at`] without the pours and copper regions that
    /// lie hidden there behind something else. Such an area is still picked by its edge, where
    /// nothing covers it, or with its own layer active. Of areas alone, those on the layer of the first stay.
    pub(super) fn choices_at(&self, raw: Point, tol: Coord) -> Vec<Sel> {
        let mut all = self.picks_at(raw, tol);
        let Some(&first) = all.first() else { return all };
        let top = self.copper_area(first);
        all.retain(|s| *s == first || !self.in_area(*s, raw, tol) || self.copper_area(*s).is_none_or(|l| Some(l) == top));
        all
    }

    /// The layer of a pour or copper region of the board.
    fn copper_area(&self, sel: Sel) -> Option<pcb::Layer> {
        let Sel::Board { board, id } = sel else { return None };
        match &self.board_item(board, id)?.kind {
            pcb::Kind::Pour(p) => Some(p.layer),
            pcb::Kind::Region { layer, kind: pcb::RegionKind::Copper, .. } => Some(*layer),
            _ => None,
        }
    }

    /// What is under `raw`, and which of it a click there selects: the first thing, and on a second
    /// click in the same spot the one after what is selected.
    fn next_picks(&self, raw: Point, tol: Coord) -> (Vec<Sel>, usize) {
        let all = self.choices_at(raw, tol);
        let held = self.held_pick(raw, tol).and_then(|h| all.iter().position(|s| *s == h));
        let next = held.map_or(0, |i| (i + 1) % all.len());
        (all, next)
    }

    /// Press on an object to drag it (and the rest of the selection, if it was selected).
    pub(super) fn drag_begin(&mut self, start: Point, tol: Coord) {
        if self.pe_drag_begin(start, tol) || self.two_begin(start, tol) || self.plan_on() || self.poly_begin(start, tol) {
            return;
        }
        self.st.selected_entry = None;
        self.opts.drag_refused = None;
        // What is selected under the press drags (`press_hit`); otherwise the first thing there.
        // A selected wire's vertex grip drags that vertex alone.
        self.opts.drag_text = self.grip_at(start, tol).or_else(|| self.segment_at(start, tol));
        if self.opts.drag_text.is_none() && let Some(sh) = self.sheet_index().and_then(|i| self.session.project.sheets.get(i)) {
            self.opts.drag_text = view::sch_label_at(sh, start, tol);
        }
        if let Some(label) = &self.opts.drag_text {
            // A part text that is not selected is selected alone; one that is takes the others along.
            if label.starts_with("D:") || label.starts_with("C:") {
                self.pick_texts(self.held_labels(label));
            }
            (self.drag, self.drag_view) = (Some(start), None);
            return;
        }
        if self.select_sheet_entry(start, tol) {
            return;
        }
        let hit = self.press_hit(start, tol);
        if hit.is_none() {
            self.box_begin(start);
            return;
        }
        if hit.is_none_or(|h| !self.session.selection.contains(&h)) {
            let _ = self.session.run("edit.select", json!({"items": hit.into_iter().collect::<Vec<_>>()}));
        }
        self.grab_parts();
        self.drag = (!self.session.selection.is_empty()).then_some(start);
        self.drag_view = None;
        // Ctrl+drag keeps a part's wires on its pins; a plain drag moves it alone, as in Altium.
        self.ssnap.keep = self.opts.ctrl || self.dev.ctrl;
    }

    fn in_area(&self, sel: Sel, q: Point, tol: Coord) -> bool {
        matches!(sel, Sel::Board { board, id } if self.session.project.boards.get(board).is_some_and(|b| super::boxsel::area_inside(b, id, q, tol)))
    }

    /// The command and params that move what is being dragged by `d`.
    fn drag_command(&self, d: Point) -> (&'static str, Value) {
        if let Some((id, index)) = self.held_grip() {
            return ("sch.wire.vertex", json!({"sheet": self.sheet_index().unwrap_or(0), "id": id, "index": index, "by": [d.x, d.y]}));
        }
        if let Some((id, handle)) = self.held_handle() {
            return ("sch.resize", json!({"sheet": self.sheet_index().unwrap_or(0), "id": id, "handle": handle.1, "by": [d.x, d.y]}));
        }
        if let Some((id, index)) = self.held_segment() {
            return ("sch.wire.vertex", json!({"sheet": self.sheet_index().unwrap_or(0), "id": id, "index": index, "segment": true, "by": [d.x, d.y]}));
        }
        match &self.opts.drag_text {
            Some(l) if self.kind() == DocKind::Schematic && l.starts_with("P:") => {
                let (id, name) = l[2..].split_once('|').unwrap_or_default();
                ("sch.component.set_param", json!({"sheet": self.sheet_index().unwrap_or(0), "id": id.parse::<u64>().unwrap_or(0), "name": name, "by": [d.x, d.y]}))
            },
            Some(l) => self.move_texts(l, d),
            // A plain move leaves the wires behind; Ctrl+drag and Move > Drag keep them on.
            None if self.kind() == DocKind::Schematic && !self.ssnap.keep => ("edit.move", json!({"dx": d.x, "dy": d.y, "inline": true})),
            None if self.kind() == DocKind::Schematic => ("sch.drag", json!({"dx": d.x, "dy": d.y, "inline": true})),
            // Push Obstacles (Shift+R) also pushes other nets' copper aside while dragging.
            None => ("pcb.drag", json!({"dx": d.x, "dy": d.y, "mode": super::live_route::MODES[self.opts.route_mode as usize % 4].1})),
        }
    }

    /// The offset of a drag from `start` to `now`: the grabbed pin end or part origin lands on the
    /// grid, or on a board with a pad, via or track end under the pointer, the grabbed centre, pad
    /// or track end lands on that (pointer size does not count, so preview and drop agree); a dragged designator moves by whole grid steps.
    /// With Ctrl held it goes exactly as far as the pointer (`drag_unsnapped`).
    fn drag_delta(&self, start: Point, now: Point) -> Point {
        self.drag_line(start, now).0
    }

    /// [`Shell::drag_delta`], with what the drag lined up with.
    fn drag_line(&self, start: Point, now: Point) -> super::lining::Lined {
        use coppercraft_engine::pcb_snap::{drag_offset, hot_spot};
        let free = || match self.board_index().filter(|_| self.opts.drag_text.is_none()).and_then(|i| self.session.project.boards.get(i)) {
            Some(b) => {
                let ids = self.board_ids();
                let under = |p| super::board_props::snap().object_but(b, p, 0, &ids, &|l| self.can_pick(l)).map(|o| o.0);
                let spot = hot_spot(b, &ids, start);
                // What was under the press already does not pull, unless the held point was on it and
                // has moved less than a grid step.
                let home = start.distance(now) < self.grid() as f64;
                let onto = under(now).filter(|to| (home && spot == Some(*to)) || under(start) != Some(*to));
                let held = onto.and_then(|to| Some(to - spot?));
                match held {
                    Some(d) => (d, vec![]),
                    None => self.board_drag_line(&ids, start, now, drag_offset(b, &ids, start, now, self.grid())),
                }
            }
            None => (snap(now - start, self.grid()), vec![]),
        };
        // A press and release without a move is a click, which moves nothing.
        if start == now { (Point::ZERO, vec![]) } else if self.drag_unsnapped() { (now - start, vec![]) } else { self.sch_drag_delta(start, now).unwrap_or_else(free) }
    }

    /// Whether Ctrl is held in a drag that may leave the grid: anything on a board, and text on a
    /// sheet. A sheet's pins and wires only connect on the grid, and Ctrl keeps their wires on.
    fn drag_unsnapped(&self) -> bool {
        let on_wire = self.held_grip().is_some() || self.held_segment().is_some();
        (self.opts.ctrl || self.dev.ctrl) && !on_wire && (self.board_index().is_some() || self.opts.drag_text.is_some())
    }

    /// Release: one undoable drag that keeps wires and tracks connected.
    pub(super) fn drag_end(&mut self, end: Point) {
        if self.pe_drag_end(end) || self.two_end(end) || self.poly_end(end) {
            return;
        }
        let view = self.drag_view.take();
        let good = view.as_ref().map(|v| v.0);
        if let Some(b) = self.opts.boxsel.take() {
            self.box_end(b, end);
            return;
        }
        let Some(start) = self.drag.take() else { return };
        let mut d = self.drag_delta(start, end);
        // A push that could not be made: drop where the preview last worked.
        if self.opts.drag_refused.take() == Some(d) {
            d = good.unwrap_or(Point::ZERO);
        }
        if d != Point::ZERO {
            let (cmd, params) = self.drag_command(d);
            // What was dragged stays where it was dropped until the design has it there (`job_poll`).
            self.drag_view = view.filter(|v| v.0 == d);
            self.engine_start(cmd, params);
        }
        self.opts.drag_text = None;
        self.opts.plain_move = false;
        self.ssnap.keep = false;
    }

    /// While dragging, the document as it would be after the drag, drawn instead of the real one.
    pub(super) fn drag_preview(&mut self, now: Point) {
        if self.poly_move(now) {
            return;
        }
        let Some(start) = self.drag else { return };
        let d = self.drag_delta(start, now);
        let plain = !self.ssnap.keep;
        if (self.drag_view.as_ref().is_some_and(|v| v.0 == d) || self.opts.drag_refused == Some(d)) && self.opts.preview_plain == plain {
            return;
        }
        self.opts.preview_plain = plain;
        if d == Point::ZERO {
            (self.drag_view, self.opts.drag_refused) = (None, None);
            return;
        }
        let (cmd, params) = self.drag_command(d);
        match self.session.preview(cmd, params) {
            Ok(p) => (self.drag_view, self.opts.drag_refused) = (Some((d, p)), None),
            // Keep showing the last offset that worked (Push Obstacles met a pad or the edge).
            Err(_) => self.opts.drag_refused = Some(d),
        }
    }

    /// The board object to light up, and its line: the row in use of the list of what is under a
    /// click, or else what a click at `hover` would take.
    fn hot_pick(&self, hover: Option<Point>, tol: Coord, colour: Color32) -> Option<(Sel, Stroke)> {
        if let Some(row) = self.pick_list_row() {
            return Some((row, Stroke::new(2.0, Color32::WHITE)));
        }
        let (all, next) = self.next_picks(hover?, tol);
        all.get(next).map(|s| (*s, Stroke::new(1.0, colour.gamma_multiply(0.5))))
    }

    fn draw_selection(&mut self, p: &egui::Painter, xf: &view::Xf, hover: Option<Point>, tol: Coord) {
        if !self.session.selection.is_empty() {
            self.st.part_text = None;
        }
        let (sheet, board) = (self.sheet_index(), self.board_index());
        let project = self.drag_view.as_ref().map_or(&self.session.project, |v| &v.1);
        if let Some((index, sheet)) = sheet.and_then(|index| project.sheets.get(index).map(|sheet| (index, sheet))) {
            let preview = self.drag_view.as_ref().map(|(delta, _)| (*delta, self.opts.preview_plain));
            let key = Self::sheet_cache_key(self.session.edits, index, sheet, preview);
            let committed = self.cross.netlist.as_ref()
                .filter(|(edits, _)| *edits == self.session.edits && self.drag_view.is_none())
                .map(|(_, nets)| nets);
            self.sheet_cache.update(key, project, index, committed, self.rep.marks.built());
        }
        let selection = self.box_live().unwrap_or(&self.session.selection);
        // Sheet objects light up along their own lines, text and bodies; wires show a grip at
        // each vertex.
        if let Some(sh) = sheet.and_then(|s| project.sheets.get(s)) {
            let s = sheet.unwrap_or_default();
            let ids: Vec<u64> = selection.iter().filter_map(|q| match *q {
                Sel::Sheet { sheet: k, id } if k == s => Some(id),
                _ => None,
            }).collect();
            let entry_hover = hover.and_then(|q| view::pick_sheet_entry(sh, q, tol));
            let faint = Color32::from_rgba_unmultiplied(0x00, 0xB4, 0xFF, 60);
            if let Some(r) = hover.and_then(|q| view::hovered_label(&self.sheet_cache, sh, q, tol)) {
                view::text_mark(p, xf, r, faint);
            } else if entry_hover.is_none()
                && let Some(h) = hover.and_then(|q| view::pick_sheet(sh, q, tol)).filter(|h| !ids.contains(h))
            {
                view::sheet_glow(p, xf, &self.sheet_cache, sh, &[h], faint, 2.0);
            }
            if let Some((symbol, entry)) = entry_hover.and_then(|(id, index)| view::sheet_entry_ref(sh, id, index)) {
                view::sheet_entry(p, xf, symbol, entry, true);
            }
            if self.tool == Tool::Select
                && let Some((_, _, _, symbol, entry)) = self.selected_sheet_entry()
            {
                view::sheet_entry(p, xf, symbol, entry, true);
            }
            for r in if self.tool == Tool::Select { self.text_marks(sh) } else { vec![] } {
                view::text_mark(p, xf, r, Color32::from_rgba_unmultiplied(0x00, 0xB4, 0xFF, 130));
            }
            view::sheet_glow(p, xf, &self.sheet_cache, sh, &ids, Color32::from_rgba_unmultiplied(0x00, 0xB4, 0xFF, 130), 2.5);
            // The part a text picked alone belongs to.
            let whole: Vec<u64> = self.cross.whole.iter().filter_map(|q| match *q {
                Sel::Sheet { sheet: k, id } if k == s => Some(id),
                _ => None,
            }).collect();
            view::sheet_glow(p, xf, &self.sheet_cache, sh, &whole, faint, 2.5);
            for q in view::label_marks(sh, s, self.cross.netlist.as_ref().map(|(_, n)| n), &ids) {
                view::label_mark(p, xf, q);
            }
            let hot = hover.and_then(|q| view::grip_at(sh, &ids, q, tol));
            for g in view::sheet_grips(sh, &ids) {
                view::draw_grip(p, xf, g.at, hot == Some(g));
            }
        }
        if let Some(index) = board {
            let stroke = Stroke::new(1.5, view::SELECTED);
            let grips = self.poly_shown();
            view::board_selected(p, xf, index, project, selection.iter().filter(|s| Some(**s) != grips), stroke, 40);
            view::board_selected(p, xf, index, project, &self.cross.whole, stroke, 15);
            if let Some(b) = project.boards.get(index).filter(|_| !selection.is_empty()) {
                self.blocked.say_again(p, xf, b, &self.layers);
            }
            if let Some((sel, stroke)) = self.hot_pick(hover, tol, stroke.color).filter(|(s, _)| !selection.contains(s)) {
                view::board_selected(p, xf, index, project, [&sel], stroke, 15);
            }
        }
    }

    /// The live preview of the item under construction, at the snapped cursor.
    fn draw_tool(&self, p: &egui::Painter, xf: &view::Xf, at: Point) {
        let c = xf.p(at);
        let navy = Color32::from_rgb(0x00, 0x00, 0x80);
        let cross = |col: Color32| {
            p.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], Stroke::new(1.0, col));
            p.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], Stroke::new(1.0, col));
        };
        match &self.tool {
            Tool::Select => {}
            Tool::Wire { points, .. } => {
                cross(navy);
                if let Some(&last) = points.last() {
                    let mut all = points.clone();
                    all.extend(self.sch_wire_path(last, at));
                    p.add(Shape::line(all.iter().map(|q| xf.p(*q)).collect(), Stroke::new(xf.len(254_000).max(1.5), navy)));
                }
            }
            Tool::Shape { .. } | Tool::Pour { .. } | Tool::Text | Tool::Hole | Tool::Arrange { .. } => {
                self.board_tool_draw(p, xf, at);
            }
            Tool::DiffPair { .. } => {
                self.pair_tool_draw(p, xf, at);
            }
            Tool::Area { .. } => {
                self.area_tool_draw(p, xf, at);
            }
            Tool::Edit(_) => self.edit_tool_draw(p, xf, at),
            Tool::Reference { .. } | Tool::Array { .. } => {
                self.bpaste_draw(p, xf, at);
            }
            Tool::PadArray => {
                self.pad_array_draw(p, xf, at);
            }
            Tool::StitchArea { .. } => {
                self.stitch_draw(p, xf, at);
            }
            Tool::Dimension { .. } => {
                self.dim_draw(p, xf, at);
            }
            Tool::Track { .. } => self.track_draw(p, xf, at),
            Tool::Lasso { .. } => self.lasso_draw(p, xf, at),
            Tool::Pick { corner, .. } => {
                if let Some(a) = *corner {
                    p.rect_stroke(egui::Rect::from_two_pos(xf.p(a), xf.p(at)), 0.0, Stroke::new(1.0, super::selmore::LINE), egui::StrokeKind::Middle);
                }
            }
            Tool::Tune(_) => {
                self.tune_draw(p, xf, at);
            }
            Tool::Plan(_) => {
                self.plan_draw(p, xf, at);
            }
            Tool::Route { .. } => {
                self.live_draw(p, xf);
                cross(Color32::WHITE);
            }
            Tool::PlacePart { part: id, rotation } => {
                match self.session.library.get(id) {
                    Some(part) if self.board_index().is_some() => view::footprint_ghost(p, xf, &part.footprint, &Placement { at: self.board_part_origin(id, *rotation, at), rotation: *rotation, mirror: self.opts.bottom }, &format!("{}?", part.prefix)),
                    Some(part) => {
                        if let Some(ghost) = self.pn_place_ghost(part, self.sch_part_placement(id, *rotation, at)) {
                            let fallback = sch::Font::default();
                            let pins = self.sheet_index().and_then(|i| self.session.project.sheets.get(i))
                                .map_or(&fallback, |sheet| &sheet.system_font);
                            view::component_ghost(p, xf, &ghost, pins);
                        }
                    }
                    None => {}
                }
                cross(if self.board_index().is_some() { Color32::WHITE } else { navy });
            }
            Tool::Power { net, style } => {
                let style = power_style(net, *style);
                let ground = style.is_ground();
                view::power_port(p, xf, &sch::PowerPort { at, net: net.clone(), style, angle: self.sch_power_angle(ground), show_net: true, label: Default::default(), ..Default::default() });
            }
            Tool::Label { text } => {
                cross(navy);
                view::net_label(p, xf, &coppercraft_model::sch::Label { at, text: text.clone(), angle: self.sch_label_angle(), size: 0, justify: self.opts.label_justify, font: self.opts.label_font.clone() });
                view::label_mark(p, xf, at);
            }
            Tool::Paste { clip } => {
                if !self.paste_ghost_draw(p, xf, clip, at) {
                    self.board_ghost_draw(p, xf, clip, self.paste_point(clip, at));
                }
                cross(navy);
                let n = ["sheet_items", "board_items", "components"].iter().filter_map(|k| clip[k].as_array()).map(Vec::len).sum::<usize>();
                p.text(c + egui::vec2(8.0, 8.0), Align2::LEFT_TOP, format!("Paste {n}"), FontId::proportional(11.0), navy);
            }
            Tool::Junction => {
                p.circle_filled(c, xf.len(crate::view::JUNCTION_R).max(2.5), navy);
            }
            Tool::NoErc => {
                let (r, stroke) = (xf.len(1_016_000).max(4.0), egui::Stroke::new(2.0, Color32::RED));
                p.line_segment([c - egui::vec2(r, r), c + egui::vec2(r, r)], stroke);
                p.line_segment([c + egui::vec2(-r, r), c + egui::vec2(r, -r)], stroke);
            }
            Tool::Via => {
                let d = len(&self.opts.via_diameter).unwrap_or(600_000);
                let h = len(&self.opts.via_hole).unwrap_or(300_000);
                p.circle_filled(c, xf.len(d / 2).max(2.0), Color32::from_gray(0xC0));
                p.circle_filled(c, xf.len(h / 2).max(1.0), Color32::from_gray(0x40));
            }
        }
    }

    /// Start placing library part `id` (the Components panel, or `part:<id>` in dev clicks).
    pub(super) fn pick_part(&mut self, id: String) {
        if self.replace_take(&id) {
            return;
        }
        self.opts.resume();
        self.st.tool = None;
        {
            // A board takes the footprint alone; anywhere else the part goes on a sheet.
            if self.sheet_index().is_none()
                && self.board_index().is_none()
                && let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Schematic)
            {
                self.active = i;
            }
            (self.opts.bottom, self.opts.mirror) = (false, (false, false));
            self.tool = Tool::PlacePart { part: id, rotation: 0.0 };
        }
    }

    /// Properties for the active tool, or for one selected schematic part.
    pub(super) fn tool_properties(&mut self, ui: &mut egui::Ui) {
        if self.edit_tool_props(ui) {
            return;
        }
        if self.board_tool_props(ui) || self.pair_tool_props(ui) || self.tune_props(ui) || self.area_tool_props(ui) || self.dim_props(ui) {
            return;
        }
        if self.tool != Tool::Select {
            ui.strong(self.tool.name());
            let (mut typed_width, mut layer) = (false, None);
            let layers = self.route_layers();
            let mut via = self.size_rows(true);
            let posture = self.route_posture();
            egui::Grid::new("tool_props").num_columns(2).show(ui, |ui| {
                match &mut self.tool {
                    Tool::Power { net, style } => {
                        ui.label("Net");
                        if net_name(ui, net, std::mem::take(&mut self.opts.focus)) {
                            self.opts.power_net = net.clone();
                        }
                        ui.end_row();
                        ui.label("Style");
                        let styles: Vec<(Option<sch::PowerStyle>, &str)> = std::iter::once((None, "Automatic")).chain(sch::PowerStyle::ALL.iter().map(|s| (Some(*s), s.label()))).collect();
                        let name = styles.iter().find(|(candidate, _)| *candidate == *style).map_or("Automatic", |(_, name)| *name);
                        egui::ComboBox::from_id_salt("power_port_style").selected_text(name).show_ui(ui, |ui| {
                            for (value, label) in styles {
                                ui.selectable_value(style, value, label);
                            }
                        });
                    }
                    Tool::Label { text } => {
                        ui.label("Net Name");
                        if net_name(ui, text, std::mem::take(&mut self.opts.focus)) {
                            self.opts.label = text.clone();
                        }
                        ui.end_row();
                        ui.label("Numbering");
                        ui.checkbox(&mut self.opts.increment_label, "Increment numeric suffix");
                        ui.end_row();
                        ui.label("Rotation");
                        let turn = &mut self.ssnap.turn;
                        egui::ComboBox::from_id_salt("label_rotation").selected_text(format!("{:.0} degrees", turn.rem_euclid(360.0))).show_ui(ui, |ui| {
                            for a in [0.0, 90.0, 180.0, 270.0] {
                                ui.selectable_value(turn, a, format!("{a:.0} degrees"));
                            }
                        });
                        ui.end_row();
                        ui.label("Justification");
                        super::panels::justify_pick(ui, "label_justify", &mut self.opts.label_justify);
                        ui.end_row();
                        ui.label("");
                        ui.vertical(|ui| {
                            if let Some(f) = super::font_pick::picker_as(ui, "label_font", &self.opts.label_font, "Default") {
                                self.opts.label_font = f;
                            }
                        });
                    }
                    Tool::PlacePart { part, rotation } => {
                        ui.label("Part");
                        ui.label(part.as_str());
                        ui.end_row();
                        ui.label("Rotation");
                        ui.label(format!("{rotation:.0} (Space)"));
                    }
                    Tool::Route { net, .. } => {
                        ui.label("Width");
                        if ui.text_edit_singleline(&mut self.opts.width).lost_focus() {
                            typed_width = true;
                        }
                        ui.end_row();
                        ui.label("Corners");
                        ui.label(format!("{posture} (Shift+Space, Space)"));
                        ui.end_row();
                        ui.label("Mode");
                        ui.label(format!("{} (Shift+R)", super::live_route::MODES[self.opts.route_mode as usize].2));
                        ui.end_row();
                        ui.label("Layer");
                        let name = layers.1.iter().find(|l| Some(l.0) == layers.0).map_or("", |l| l.1);
                        egui::ComboBox::from_id_salt("route_layer").selected_text(name).show_ui(ui, |ui| {
                            for (n, name) in &layers.1 {
                                if ui.selectable_label(Some(*n) == layers.0, *name).clicked() {
                                    layer = Some(*n);
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Via");
                        ui.horizontal(|ui| {
                            if let Some((now, rows)) = &mut via {
                                super::size_pick::size_combo(ui, now, rows, self.units_mm);
                            } else if let Some(v) = self.opts.route_via {
                                ui.weak(super::size_pick::via_text(v, self.units_mm));
                            } else {
                                ui.weak("Routing Via rule");
                            }
                            ui.weak("(Shift+V; * drops one)");
                        });
                        ui.end_row();
                        ui.label("Net");
                        ui.label(net.as_deref().unwrap_or("(from start pad)"));
                    }
                    Tool::Via => {
                        ui.label("Diameter");
                        ui.text_edit_singleline(&mut self.opts.via_diameter);
                        ui.end_row();
                        ui.label("Hole");
                        ui.text_edit_singleline(&mut self.opts.via_hole);
                    }
                    Tool::Track { op, from } => {
                        ui.weak(op.prompt(from.is_some()));
                    }
                    Tool::Lasso { points } => {
                        ui.weak(if points.len() < 3 { "Click around the objects" } else { "Click to add a corner, right-click to close the lasso" });
                    }
                    Tool::Pick { area, corner } => {
                        ui.weak(match (super::selmore::AREAS[*area].2, corner.is_some()) {
                            (false, _) => "Click an object to select it or take it out of the selection",
                            (true, false) => "Click two opposite corners, or drag from one to the other",
                            (true, true) => "Click the opposite corner",
                        });
                    }
                    Tool::Wire { .. } => {
                        ui.label("Width");
                        egui::ComboBox::from_id_salt("wire_width").selected_text(self.opts.wire_width.clone()).show_ui(ui, |ui| {
                            for w in coppercraft_model::sch::LineWidth::ALL {
                                ui.selectable_value(&mut self.opts.wire_width, w.label().to_string(), w.label());
                            }
                        });
                        ui.end_row();
                        ui.label("Colour");
                        let ok = self.opts.wire_color.trim().is_empty() || coppercraft_model::sch_look::parse_hex6(&self.opts.wire_color).is_some();
                        let edit = egui::TextEdit::singleline(&mut self.opts.wire_color).hint_text("#000080 (theme)").desired_width(90.0);
                        ui.add(if ok { edit } else { edit.text_color(egui::Color32::LIGHT_RED) });
                    }
                    _ => {
                        ui.weak("Click to place, Esc to finish");
                    }
                }
                ui.end_row();
            });
            ui.add_space(8.0);
            if typed_width {
                self.route_width_typed();
            }
            if let Some(n) = layer {
                self.route_layer_picked(n);
            }
            if let Some((now, _)) = via {
                self.route_via_picked(now);
            }
        }
    }
}

/// The pad, via or track end under `raw` (within `tol` or the pad's half size), or the grid point.
/// The inner option is the copper's net. Only the layers `seen` lets through pull.
fn board_snap(b: &pcb::Board, raw: Point, tol: Coord, grid: Coord, seen: &dyn Fn(pcb::Layer) -> bool) -> (Point, Option<Option<String>>) {
    // Snap Options and Snapping Distance from the board's Properties (board_props).
    let o = super::board_props::snap();
    match o.object(b, raw, tol, seen) {
        Some((c, net)) => (c, Some(net.and_then(|n| b.net_name(n)).map(str::to_string))),
        None => (o.free(raw, grid), None),
    }
}

/// Where a route starts: on a pad, via or track end under the cursor, else anywhere along a track
/// or arc under it (its centre line, on its layer, which comes back too), else on the nearest
/// pad, via or track end within three grid steps; with none, a free track on no net starts at the
/// grid point.
pub(super) fn route_start(b: &pcb::Board, raw: Point, tol: Coord, grid: Coord, seen: &dyn Fn(pcb::Layer) -> bool) -> (Point, Option<Option<String>>, Option<pcb::Layer>) {
    match board_snap(b, raw, tol, grid, seen) {
        (_, None) => match track_under(b, raw, tol, &|l, _| seen(l)) {
            Some((at, layer, net)) => (at, Some(net), Some(layer)),
            None => {
                let (at, copper) = board_snap(b, raw, tol.max(3 * grid), grid, seen);
                (at, copper, None)
            }
        },
        (at, copper) => (at, copper, None),
    }
}

/// The free track or arc under `q` (nearest first) of those `of` lets through by layer and net: the
/// closest point on its centre line, its layer and its net.
pub(super) fn track_under(b: &pcb::Board, q: Point, tol: Coord, of: &dyn Fn(pcb::Layer, Option<pcb::NetId>) -> bool) -> Option<(Point, pcb::Layer, Option<String>)> {
    let foot = |a: Point, c: Point| {
        let (dx, dy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
        let l2 = dx * dx + dy * dy;
        let t = if l2 == 0.0 { 0.0 } else { (((q.x - a.x) as f64 * dx + (q.y - a.y) as f64 * dy) / l2).clamp(0.0, 1.0) };
        let p = pt(a.x + (dx * t).round() as Coord, a.y + (dy * t).round() as Coord);
        (p, q.distance(p))
    };
    let mut best: Option<(f64, Point, pcb::Layer, Option<pcb::NetId>)> = None;
    for it in &b.items {
        let layer = view::layer_of(&it.kind);
        if !matches!(layer, pcb::Layer::Copper(_)) || !of(layer, it.net) {
            continue;
        }
        let (width, pts) = match &it.kind {
            pcb::Kind::Track { a, b, width, .. } => (*width, vec![*a, *b]),
            pcb::Kind::Arc { arc, width, .. } => (*width, arc.flatten(1_000)),
            _ => continue,
        };
        for w in pts.windows(2) {
            let (p, d) = foot(w[0], w[1]);
            if d <= (width / 2 + tol) as f64 && best.as_ref().is_none_or(|x| d < x.0) {
                best = Some((d, p, layer, it.net));
            }
        }
    }
    best.map(|(_, p, l, n)| (p, l, n.and_then(|n| b.net_name(n)).map(str::to_string)))
}

#[cfg(test)]
mod tests {
    use super::super::part_item::tests::{board_with_covered_designator, designator};
    use super::*;

    #[test]
    fn shift_click_toggles_items_on_schematics_and_boards() {
        use coppercraft_model::geom::mil;
        let mut session = coppercraft_engine::session();
        session.run("sch.sheet.add", json!({"name": "Test Sheet"})).unwrap();
        session.run("pcb.board.add", json!({"name": "Test Board"})).unwrap();
        let x = [mil(1000.0), mil(2000.0)];
        let y = mil(1000.0);
        for x in x {
            session.run("sch.place.net_label", json!({"sheet": 0, "at": [x, y], "text": "NET"})).unwrap();
            session.run("pcb.place.via", json!({"board": 0, "at": [x, y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        }
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.np_use(session, String::new());
        for kind in [DocKind::Schematic, DocKind::Pcb] {
            shell.pn_open_doc(kind, 0);
            shell.opts.shift = false;
            shell.tool_click(pt(x[0], y), Click::Left, mil(5.0));
            let first = shell.session.selection[0];
            shell.opts.shift = true;
            shell.tool_click(pt(x[1], y), Click::Left, mil(5.0));
            assert_eq!(shell.session.selection.len(), 2);
            let second = shell.session.selection[1];
            shell.tool_click(pt(x[1], y), Click::Double, mil(5.0));
            shell.tool_click(pt(0, 0), Click::Left, mil(5.0));
            assert_eq!(shell.session.selection, [first]);
            shell.opts.shift = false;
            shell.tool_click(pt(x[1], y), Click::Left, mil(5.0));
            assert_eq!(shell.session.selection, [second]);
        }
    }

    #[test]
    fn place_part_waits_for_an_explicit_component_choice() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        // Reopening search also puts down a previously chosen part.
        for _ in 0..2 {
            shell.dispatch("sch.place.part");
            assert_eq!(shell.tool, Tool::Select);
            assert!(shell.opts.search_focus);
            shell.pick_part("RES-0603".into());
            assert!(matches!(&shell.tool, Tool::PlacePart { part, rotation } if part == "RES-0603" && *rotation == 0.0));
        }
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        shell.dispatch("pcb.place.component");
        assert_eq!(shell.tool, Tool::Select);
        assert!(shell.opts.search_focus);
        shell.pick_part("RES-0603".into());
        assert!(matches!(shell.tool, Tool::PlacePart { .. }));
    }

    /// #128: a resistor put down or dropped on a wire sits in line with it, and one undo puts
    /// the wire back. A wire drawn through a resistor stops at its pins the same way.
    #[test]
    fn a_resistor_lands_in_line_with_the_wire_under_it() {
        use coppercraft_model::{geom::mil, sch};
        let at = |x: f64, y: f64| pt(mil(x), mil(y));
        let wires = |s: &Shell| s.session.project.sheets[0].items.iter().filter(|i| matches!(i.kind, sch::Kind::Wire { .. })).count();
        let parts = |s: &Shell| s.session.project.sheets[0].items.iter().filter(|i| matches!(i.kind, sch::Kind::Component(_))).count();
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let line = |y: f64| json!({"sheet": 0, "points": [[mil(1000.0), mil(y)], [mil(4000.0), mil(y)]]});
        s.session.run("sch.place.wire", line(3000.0)).unwrap();
        // Put down.
        s.tool = Tool::PlacePart { part: "RES-0603".into(), rotation: 0.0 };
        s.tool_click(at(2500.0, 3000.0), Click::Left, mil(5.0));
        assert_eq!((parts(&s), wires(&s)), (1, 2));
        s.dispatch("edit.undo");
        assert_eq!((parts(&s), wires(&s)), (0, 1), "one undo step");
        // Dropped, with its wires left behind and with them kept on.
        let id = s.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [mil(2500.0), mil(2000.0)]})).unwrap()["id"].as_u64().unwrap();
        s.tool = Tool::Select;
        for keep in [false, true] {
            s.ssnap.keep = keep;
            s.session.run("edit.select", json!({"items": [Sel::Sheet { sheet: 0, id }]})).unwrap();
            s.drag_begin(at(2500.0, 2000.0), mil(5.0));
            s.drag_end(at(2500.0, 3000.0));
            assert_eq!(wires(&s), 2, "keep {keep}");
            s.dispatch("edit.undo");
            assert_eq!(wires(&s), 1, "keep {keep}");
        }
        // Drawn through it.
        s.tool = Tool::Wire { points: vec![at(1000.0, 2000.0), at(4000.0, 2000.0)] };
        s.finish();
        assert_eq!(wires(&s), 3);
        s.dispatch("edit.undo");
        assert_eq!(wires(&s), 1);
    }

    /// #791: a part that starts off the grid lands on it, where the preview showed it; the rest of
    /// a group keeps its place beside the part that was grabbed. So does a part placed or pasted.
    #[test]
    fn a_dragged_part_lands_its_origin_on_the_board_grid() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        let g = s.grid();
        let on = |p: Point| p.x % g == 0 && p.y % g == 0;
        let (a, b) = (pt(20_033_000, 20_041_000), pt(30_012_345, 20_054_321));
        let ids = [("R1", a), ("R2", b)].map(|(d, at)| s.session.run("pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": [at.x, at.y], "designator": d})).unwrap()["id"].as_u64().unwrap());
        let at = |s: &Shell, i: usize| s.session.project.boards[0].components[i].placement.at;
        // Grabbed off its middle, and dropped anywhere.
        let (press, end) = (a + pt(120_000, 90_000), a + pt(3_141_592, -2_718_281));
        s.drag_begin(press, 1_000);
        s.drag_preview(end);
        let shown = s.drag_view.as_ref().expect("a preview").1.boards[0].components[0].placement.at;
        s.drag_end(end);
        assert_eq!(at(&s, 0), shown, "it lands where the preview was");
        assert!(on(shown) && shown.distance(a + (end - press)) <= g as f64, "{shown:?}");
        assert_eq!(at(&s, 1), b, "the other part stays");
        // Both, grabbed by R2: R2 lands on the grid and R1 keeps its place beside it.
        s.session.run("edit.select", json!({"items": ids.map(|id| Sel::Board { board: 0, id })})).unwrap();
        let apart = b - at(&s, 0);
        s.drag_begin(b, 1_000);
        s.drag_end(b + pt(1_234_567, 987_654));
        assert!(on(at(&s, 1)), "{:?}", at(&s, 1));
        assert_eq!(at(&s, 1) - at(&s, 0), apart);
        // The command itself stays exact.
        s.session.run("pcb.drag", json!({"items": [Sel::Board { board: 0, id: ids[1] }], "dx": 7, "dy": 11})).unwrap();
        assert!(!on(at(&s, 1)));
        // Placing, and pasting a copy whose reference point is not on the grid.
        s.pick_part("RES-0603".into());
        s.tool_click(pt(5_017_000, 6_029_000), Click::Left, 1_000);
        assert!(on(at(&s, 2)), "placed at {:?}", at(&s, 2));
        let clip = s.session.run("edit.copy", json!({"items": [Sel::Board { board: 0, id: ids[1] }]})).unwrap()["clipboard"].clone();
        s.tool = Tool::Paste { clip };
        s.tool_click(pt(8_017_000, 6_029_000), Click::Left, 1_000);
        assert!(on(at(&s, 3)), "pasted at {:?}", at(&s, 3));
    }

    #[test]
    fn a_board_paste_lands_where_its_ghost_is_drawn() {
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        let g = s.grid();
        // R1's pad is not whole grid steps from its middle, so a copy held by the pad is nudged
        // onto the grid, except on the via, where the pad goes exactly.
        let (part, held, via) = (pt(20_000_000, 20_000_000), pt(20_812_345, 20_023_456), pt(30_012_345, 30_023_456));
        s.session.run("pcb.place.via", json!({"board": 0, "at": [via.x, via.y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        let id = s.session.run("pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": [part.x, part.y], "designator": "R1"})).unwrap()["id"].as_u64().unwrap();
        let mut clip = s.session.run("edit.copy", json!({"items": [Sel::Board { board: 0, id }]})).unwrap()["clipboard"].clone();
        clip["at"] = json!([held.x, held.y]);
        // The boxes round what `draw` paints, in pixels, with 1 mil as 10 of them.
        let xf = view::Xf { screen: egui::pos2(500.0, 500.0), centre: egui::pos2(1000.0, 1000.0), zoom: 10.0 };
        let boxes = |draw: &dyn Fn(&egui::Painter)| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| draw(&ui.ctx().layer_painter(egui::LayerId::background()).with_clip_rect(egui::Rect::EVERYTHING)));
            out.textures_delta.clear();
            out.shapes.iter().map(|c| c.shape.visual_bounding_rect()).collect::<Vec<_>>()
        };
        for (click, nudged) in [(pt(200 * g, 150 * g), true), (via, false)] {
            s.tool = Tool::Paste { clip: clip.clone() };
            s.board_ghost_sync();
            let at = s.tool_point(click, 1_000);
            assert_eq!(at, click);
            let shown = boxes(&|p| s.draw_tool(p, &xf, at));
            let ghost = s.bpaste.ghost.take().unwrap().2;
            s.tool_click(click, Click::Left, 1_000);
            let by = s.session.project.boards[0].components.iter().last().unwrap().placement.at - part;
            assert_eq!(by != click - held, nudged);
            let landed = boxes(&|p| ghost.draw(p, &xf, by));
            assert!(!landed.is_empty() && shown.len() > landed.len());
            for (a, b) in shown.iter().zip(&landed) {
                assert!((a.min - b.min).length() < 0.5 && (a.max - b.max).length() < 0.5, "click {click:?}: drawn at {a:?}, landed at {b:?}");
            }
        }
    }

    /// #801: what is dragged goes onto the pad, via or track end under the pointer by its own
    /// centre, end or nearest pad, as the preview shows, and never onto what comes along with it.
    #[test]
    fn a_drag_lands_on_the_pad_or_via_under_the_pointer() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        let mut run = |cmd: &str, v: serde_json::Value| s.session.run(cmd, v).unwrap();
        let mut via = |at: Point| run("pcb.place.via", json!({"board": 0, "at": [at.x, at.y], "diameter": "0.6mm", "hole": "0.3mm"}))["id"].as_u64().unwrap();
        let (from, fixed) = (pt(10_000_000, 10_000_000), pt(20_012_345, 20_023_456));
        let (moved, _) = (via(from), via(fixed));
        let pad = pt(30_011_111, 10_022_222);
        run("pcb.place.pad", json!({"board": 0, "at": [pad.x, pad.y], "size": ["1mm", "1mm"]}));
        run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[from.x, from.y], [from.x, from.y - 5_000_000]], "width": "0.25mm"}));
        let lone = run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[25_000_000, 30_000_000], [35_000_000, 30_000_000]], "width": "0.25mm"}))["ids"][0].as_u64().unwrap();
        let part = run("pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": [50_000_000, 50_000_000], "designator": "R1"}))["id"].as_u64().unwrap();
        let off = pt(120_000, -90_000);
        let mut drag = |id: u64, start: Point, end: Point| {
            s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id }]})).unwrap();
            s.drag_begin(start, 1_000);
            s.drag_preview(end);
            let shown = s.drag_view.as_ref().map(|v| v.0);
            s.drag_end(end);
            let b = s.session.project.boards[0].clone();
            s.dispatch("edit.undo");
            (shown, b)
        };
        let end_of = |b: &pcb::Board, id: u64| b.items.iter().find_map(|i| match &i.kind {
            pcb::Kind::Track { a, .. } if i.id.0 == id => Some(*a),
            pcb::Kind::Via(v) if i.id.0 == id => Some(v.at),
            _ => None,
        }).unwrap();
        // A via, pressed off its middle, onto another via and onto a pad; its track still
        // reaches it, in pieces at multiples of 45 degrees.
        for to in [fixed, pad] {
            let (shown, b) = drag(moved, from + pt(50_000, 60_000), to + off);
            assert_eq!((shown, end_of(&b, moved)), (Some(to - from), to));
            let tracks: Vec<_> = b.items.iter().filter_map(|i| if let pcb::Kind::Track { a, b, .. } = i.kind { Some((a, b)) } else { None }).collect();
            assert!(tracks.iter().any(|(a, b)| *a == to || *b == to), "no track reaches {to:?}");
            assert!(tracks.iter().map(|(a, b)| *b - *a).all(|d| d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs()), "{tracks:?}");
        }
        // A short way: neither the via itself nor the end of its track holds it back.
        let g = super::super::board_props::step();
        let near = pt((from.x / g + 1) * g, (from.y / g + 1) * g);
        assert_eq!(end_of(&drag(moved, from, near).1, moved), near);
        // A track slides until it runs through the pad.
        assert_eq!(end_of(&drag(lone, pt(28_000_000, 30_000_000), pad + off).1, lone).y, pad.y);
        // A part puts the pad it was held by there.
        let pad_at = |b: &pcb::Board| view::pads(b, &|id| id.0 == part, &|_| true)[1].0;
        let held = pad_at(&s.session.project.boards[0]);
        s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id: part }]})).unwrap();
        s.drag_begin(held + pt(40_000, 30_000), 1_000);
        s.drag_end(fixed + off);
        assert_eq!(pad_at(&s.session.project.boards[0]), fixed);
        // Pressed where it lies over a via, a part does not jump onto that via.
        let origin = |s: &Shell| s.session.project.boards[0].components.iter().find(|c| c.id.0 == part).unwrap().placement.at;
        let before = origin(&s);
        let over = before + pt(300_000, 0);
        s.session.run("pcb.place.via", json!({"board": 0, "at": [over.x, over.y], "diameter": "0.4mm", "hole": "0.2mm"})).unwrap();
        s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id: part }]})).unwrap();
        for nudge in [Point::ZERO, pt(1, 0)] {
            s.drag_begin(over, 1_000);
            s.drag_end(over + nudge);
            assert_ne!(origin(&s), over, "{nudge:?}");
            assert!(nudge != Point::ZERO || origin(&s) == before);
        }
        // A via that sat on an off-grid centre goes back to it when dropped near it.
        let centre = pt(90_012_345, 90_023_456);
        let mut via = || s.session.run("pcb.place.via", json!({"board": 0, "at": [centre.x, centre.y], "diameter": "0.8mm", "hole": "0.4mm"})).unwrap()["id"].as_u64().unwrap();
        let (_, top) = (via(), via());
        s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id: top }]})).unwrap();
        s.drag_begin(centre, 1_000);
        s.drag_end(centre + pt(50_000, 0));
        let at = s.session.project.boards[0].items.iter().find_map(|i| if let coppercraft_model::pcb::Kind::Via(v) = &i.kind { (i.id.0 == top).then_some(v.at) } else { None });
        assert_eq!(at, Some(centre));
        // A thermal via in the middle of a large pad still moves about inside that pad.
        let mid = pt(110_000_000, 90_000_000);
        s.session.run("pcb.place.pad", json!({"board": 0, "at": [mid.x, mid.y], "size": ["5mm", "5mm"]})).unwrap();
        let thermal = s.session.run("pcb.place.via", json!({"board": 0, "at": [mid.x, mid.y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap()["id"].as_u64().unwrap();
        s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id: thermal }]})).unwrap();
        s.drag_begin(mid, 1_000);
        s.drag_end(mid + pt(1_000_000, 0));
        assert!((end_of(&s.session.project.boards[0], thermal).x - mid.x - 1_000_000).abs() <= g);
        // Away from any object, the grid as before.
        let c = s.session.project.boards[0].components[0].placement.at;
        s.drag_begin(c, 1_000);
        s.drag_end(pt(60_123_456, 60_234_567));
        let c = s.session.project.boards[0].components[0].placement.at;
        assert_eq!((c.x % g, c.y % g), (0, 0));
    }

    #[test]
    fn dragging_a_via_picks_it_over_a_newer_track() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        let board = s.board_index().unwrap();
        let start = pt(10_000_000, 10_000_000);
        let delta = pt(0, s.grid() * 2);
        let via = s.session.run("pcb.place.via", json!({"board": board, "at": [start.x, start.y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap()["id"].as_u64().unwrap();
        let track = s.session.run("pcb.place.line", json!({"board": board, "layer": 0, "points": [[start.x, start.y], ["15mm", start.y]], "width": "0.25mm"})).unwrap()["ids"][0].as_u64().unwrap();

        assert_eq!(s.pick_at(start + pt(400_000, 0), 150_000), Some(Sel::Board { board, id: track }));
        s.drag_begin(start, 150_000);
        assert_eq!(s.session.selection, [Sel::Board { board, id: via }]);
        s.drag_preview(start + delta);
        s.drag_end(start + delta);

        let b = &s.session.project.boards[board];
        assert!(b.items.iter().any(|i| i.id.0 == via && matches!(&i.kind, pcb::Kind::Via(v) if v.at == start + delta)));
        // The track stays level, and a short piece joins it to the via's new centre.
        assert!(b.items.iter().any(|i| i.id.0 == track && matches!(i.kind, pcb::Kind::Track { a, b, .. } if a.y == start.y && b.y == start.y)));
        assert!(b.items.iter().any(|i| matches!(i.kind, pcb::Kind::Track { a, b, .. } if a == start + delta || b == start + delta)));
    }

    /// Push Obstacles: a via pushed on the way is back in its place when the pointer goes back, and
    /// the drop is the same whichever way the pointer came.
    #[test]
    fn a_pushed_via_comes_back_when_the_pointer_does() {
        let mm = |x: i64, y: i64| pt(x * 1_000_000, y * 1_000_000);
        let drop_by = |way: &[Point]| {
            let mut s = Shell::new(&egui::Context::default(), None);
            s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
            s.opts.route_mode = 1;
            let board = s.board_index().unwrap();
            for (at, net) in [(mm(10, 10), "A"), (mm(12, 10), "B")] {
                s.session.run("pcb.place.via", json!({"board": board, "at": [at.x, at.y], "diameter": "0.6mm", "hole": "0.3mm", "net": net})).unwrap();
            }
            let vias = |p: &coppercraft_model::Project| p.boards[board].items.iter().filter_map(|i| if let pcb::Kind::Via(v) = &i.kind { Some(v.at) } else { None }).collect::<Vec<_>>();
            s.drag_begin(mm(10, 10), 150_000);
            let seen: Vec<_> = way.iter().map(|&q| {
                s.drag_preview(q);
                vias(s.drag_view.as_ref().map_or(&s.session.project, |v| &v.1))
            }).collect();
            s.drag_end(way[way.len() - 1]);
            (seen, vias(&s.session.project))
        };
        let (seen, end) = drop_by(&[mm(12, 10), mm(10, 10), mm(10, 12)]);
        assert_ne!(seen[0][1], mm(12, 10), "pushed out of the way");
        assert_eq!(seen[1], [mm(10, 10), mm(12, 10)], "back at the start");
        assert_eq!(end, [mm(10, 12), mm(12, 10)], "dropped clear of it");
        assert_eq!(end, drop_by(&[mm(10, 12)]).1);
        // Right past it: it was never in the way of where the drag ended.
        assert_eq!(drop_by(&[mm(12, 10), mm(14, 10)]).1, [mm(14, 10), mm(12, 10)]);
    }

    /// Two vias dragged together, one coming down on the loose end of the other's track: the picture
    /// waits at the last good place, goes on past the bad one, and a drop there lands where it waits.
    #[test]
    fn a_group_drag_passes_a_place_where_it_would_short_itself() {
        let mm = |x: i64, y: i64| pt(x * 1_000_000, y * 1_000_000);
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        s.opts.route_mode = 1;
        let board = s.board_index().unwrap();
        let mut ids = vec![];
        for (at, net) in [(mm(10, 20), "A"), (mm(14, 20), "B")] {
            s.session.run("pcb.place.via", json!({"board": board, "at": [at.x, at.y], "diameter": "0.6mm", "hole": "0.3mm", "net": net})).unwrap();
            ids.push(s.session.project.boards[board].items.last().unwrap().id);
        }
        s.session.run("pcb.place.line", json!({"board": board, "layer": 0, "points": [["14mm", "20mm"], ["12mm", "16mm"]], "width": "0.25mm", "net": "B"})).unwrap();
        let start = s.session.project.clone();
        s.session.run("edit.select", json!({"items": ids.iter().map(|&id| Sel::Board { board, id: id.0 }).collect::<Vec<_>>()})).unwrap();
        s.drag_begin(mm(10, 20), 150_000);
        let mut shown = |q: Point| {
            s.drag_preview(q);
            (s.drag_view.as_ref().map(|v| v.0), s.opts.drag_refused)
        };
        assert_eq!(shown(mm(10, 19)), (Some(mm(0, -1)), None));
        assert_eq!(shown(mm(12, 16)), (Some(mm(0, -1)), Some(mm(2, -4))), "A would be on B's track");
        assert_eq!(shown(mm(13, 14)), (Some(mm(3, -6)), None), "past it");
        assert_eq!(shown(mm(12, 16)), (Some(mm(3, -6)), Some(mm(2, -4))));
        s.drag_end(mm(12, 16));
        let at = |p: &coppercraft_model::Project, id| p.boards[board].items.iter().find_map(|i| if let pcb::Kind::Via(v) = &i.kind && i.id == id { Some(v.at) } else { None });
        assert_eq!(at(&s.session.project, ids[0]), Some(mm(13, 14)), "dropped where it was shown");
        s.session.undo();
        assert!(s.session.project.boards[board] == start.boards[board], "undo is exact");
    }

    #[test]
    fn a_designator_over_its_part_drags_alone_until_the_part_is_selected() {
        let (mut s, board, part) = board_with_covered_designator();
        let on_text = pt(10_000_000, 9_900_000);
        let places = |s: &Shell| {
            let c = &s.session.project.boards[board].components[0];
            (c.placement.at, view::part_item(&s.session.project.boards[board], c.id.0, designator(s, 0).2).map(|k| if let pcb::Kind::Text(t) = k.1 { t.at } else { unreachable!() }).unwrap())
        };
        let (at, text) = places(&s);
        let d = pt(2_000_000, 0);
        s.drag_begin(on_text, 50_000);
        assert!(s.part_text(&s.session.selection[0]));
        s.drag_end(on_text + d);
        assert_eq!(places(&s), (at, text + d));
        s.dispatch("edit.undo");
        s.session.run("edit.select", json!({"items": [part]})).unwrap();
        s.drag_begin(on_text, 50_000);
        s.drag_end(on_text + d);
        assert_eq!(places(&s), (at + d, text + d), "a selected part is what drags");
    }

    #[test]
    fn a_second_click_in_the_same_spot_takes_the_next_object() {
        let (mut s, board, part) = board_with_covered_designator();
        let track = s.session.run("pcb.place.line", json!({"board": board, "layer": 0, "points": [["8mm", "10mm"], ["12mm", "10mm"]], "width": "0.25mm"})).unwrap()["ids"][0].as_u64().unwrap();
        let track = Sel::Board { board, id: track };
        let q = pt(10_000_000, 10_000_000);
        let (_, id, item) = designator(&s, 0);
        let text = Sel::Part { board, id, item };
        assert_eq!(s.picks_at(q, 50_000), [track, text, part]);
        for want in [track, text, part, track] {
            s.tool_click(q, Click::Left, 50_000);
            assert_eq!(s.session.selection, [want]);
        }
        // A double-click keeps what its first click took, and a click elsewhere starts again.
        s.tool_click(q, Click::Double, 50_000);
        assert_eq!(s.session.selection, [track]);
        s.tool_click(q + pt(500_000, 0), Click::Left, 50_000);
        assert_eq!(s.session.selection, [track]);
        // Hidden things are never picked.
        let top = s.layers.iter().position(|l| l.id == pcb::Layer::Copper(0)).unwrap();
        s.layers[top].visible = false;
        assert_eq!(s.picks_at(q, 50_000), [text, part]);
    }

    #[test]
    fn power_presets_place_with_the_chosen_net_and_style() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let sheet = shell.sheet_index().unwrap();
        for (command, net, style) in [
            ("sch.place.power.plus_12", "+12", sch::PowerStyle::Bar),
            ("sch.place.power.earth", "GND", sch::PowerStyle::Earth),
            ("sch.place.power.arrow", "GND", sch::PowerStyle::Arrow),
        ] {
            shell.opts.power_net = "GND".into();
            shell.dispatch(command);
            shell.tool_click(pt(5 * SHEET_GRID, 5 * SHEET_GRID), Click::Left, 100_000);
            assert!(shell.session.project.sheets[sheet].items.iter().any(|item| {
                matches!(&item.kind, sch::Kind::PowerPort(port) if port.net == net && port.style == style)
            }), "{command}");
            shell.dispatch("edit.undo");
            assert!(!shell.session.project.sheets[sheet].items.iter().any(|item| matches!(item.kind, sch::Kind::PowerPort(_))));
        }
    }

    #[test]
    fn net_labels_count_up_only_when_enabled() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let sheet = shell.sheet_index().unwrap();
        let labels = |shell: &Shell| shell.session.project.sheets[sheet].items.iter().filter_map(|i| if let sch::Kind::NetLabel(l) = &i.kind { Some(l.text.clone()) } else { None }).collect::<Vec<_>>();
        assert!(!shell.opts.increment_label);
        for (increment, first, want) in [(false, "D01", ["D01", "D01", "D01"]), (true, "D01", ["D01", "D02", "D03"]), (true, "VCC", ["VCC", "VCC", "VCC"])] {
            shell.opts.label = first.into();
            shell.opts.increment_label = increment;
            shell.dispatch("sch.place.net_label");
            for y in 1..=3 {
                shell.tool_click(pt(5 * SHEET_GRID, y * 4 * SHEET_GRID), Click::Left, 100_000);
            }
            assert_eq!(labels(&shell), want);
            for _ in 0..3 {
                shell.dispatch("edit.undo");
            }
        }
    }

    #[test]
    fn a_route_started_near_copper_snaps_to_it() {
        let mut b = pcb::Board { nets: vec![pcb::Net { name: "GND".into() }], ..Default::default() };
        let via = pcb::Via { at: pt(0, 0), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() };
        b.items.push(pcb::Item { id: coppercraft_model::Id(1), origin: None, net: Some(pcb::NetId(0)), kind: pcb::Kind::Via(via) }.into());
        // Two grid steps off the via: past the pick tolerance, but it still starts on GND.
        let near = pt(2 * BOARD_GRID, 0);
        assert_eq!(board_snap(&b, near, 100_000, BOARD_GRID, &|_| true).1, None);
        assert_eq!(route_start(&b, near, 100_000, BOARD_GRID, &|_| true), (pt(0, 0), Some(Some("GND".into())), None));
        // Far from any copper it is a free track at the grid point.
        assert_eq!(route_start(&b, pt(5_000_000, 260_000), 100_000, BOARD_GRID, &|_| true), (pt(5_000_000, 250_000), None, None));
    }

    #[test]
    fn a_route_starts_anywhere_along_a_track() {
        let mut b = pcb::Board { nets: vec![pcb::Net { name: "SDA".into() }], ..Default::default() };
        let track = pcb::Kind::Track { layer: pcb::Layer::Copper(1), a: pt(0, 0), b: pt(20_000_000, 0), width: 250_000 };
        b.items.push(pcb::Item { id: coppercraft_model::Id(1), origin: None, net: Some(pcb::NetId(0)), kind: track }.into());
        // Mid-track, a little off its centre line: it starts on the centre line, on SDA, on the
        // track's layer (as in Altium), not as a free track on no net.
        let (at, copper, layer) = route_start(&b, pt(7_333_000, 90_000), 100_000, BOARD_GRID, &|_| true);
        assert_eq!((at, copper, layer), (pt(7_333_000, 0), Some(Some("SDA".into())), Some(pcb::Layer::Copper(1))));
    }

    #[test]
    fn snaps_to_grid() {
        assert_eq!(snap(pt(2_600_000, -1_300_000), SHEET_GRID), pt(2_540_000, -2_540_000));
        assert_eq!(snap(pt(124_999, 125_000), BOARD_GRID), pt(0, 250_000));
    }

    #[test]
    fn wire_corners_are_horizontal_first() {
        assert_eq!(l_path(pt(0, 0), pt(10, 5)), vec![pt(10, 0), pt(10, 5)]);
        assert_eq!(l_path(pt(0, 0), pt(0, 5)), vec![pt(0, 5)]);
    }

    #[test]
    fn tidy_drops_repeats_and_straight_middles() {
        let t = tidy(&[pt(0, 0), pt(0, 0), pt(5, 0), pt(10, 0), pt(10, 5), pt(10, 5)]);
        assert_eq!(t, vec![pt(0, 0), pt(10, 0), pt(10, 5)]);
        // A path that doubles back keeps its turn.
        assert_eq!(tidy(&[pt(0, 0), pt(10, 0), pt(5, 0)]).len(), 3);
    }
}

impl Shell {
    /// Name the net of the power port or net label being placed (the dropdown's pick).
    pub(super) fn pick_net(&mut self, name: &str) {
        match &mut self.tool {
            Tool::Power { net, .. } => (*net, self.opts.power_net) = (name.into(), name.into()),
            Tool::Label { text } => (*text, self.opts.label) = (name.into(), name.into()),
            _ => {}
        }
    }
}

/// The usual supply and ground names, offered beside a net name field.
const COMMON_NETS: &[&str] = &["GND", "VBUS", "+3V3", "+5V", "+12V", "VCC", "AGND", "PGND"];

/// A net name field with the common names in a dropdown; `focus` puts the cursor in it (Tab while
/// placing). Returns true when the name changed.
fn net_name(ui: &mut egui::Ui, name: &mut String, focus: bool) -> bool {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(name).desired_width(110.0));
        if focus {
            r.request_focus();
        }
        let mut changed = r.changed();
        egui::ComboBox::from_id_salt("common_nets").selected_text("").width(24.0).show_ui(ui, |ui| {
            for n in COMMON_NETS {
                if ui.selectable_label(name == n, *n).clicked() {
                    *name = n.to_string();
                    changed = true;
                }
            }
        });
        if let Some(n) = super::net_pick::button(ui, "sch_net_name") {
            *name = n;
            changed = true;
        }
        changed
    })
    .inner
}
