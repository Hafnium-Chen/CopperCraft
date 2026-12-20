//! Interactive routing on cf-route: the track follows the cursor around other copper (or pushes
//! it aside), each click keeps what is shown, and finishing replays the clicks through the
//! `pcb.route.interactive` engine command as one undo step.

use super::Shell;
use super::tools::{Tool, len};
use crate::view;
use cf_model::geom::Point;
use cf_model::pcb;
use cf_route::{Corner, InteractiveRoute, Mode, Moved, Options, Proposal, Start};
use egui::{Color32, Stroke};
use serde_json::{Value, json};

/// Conflict modes, cycled with Shift+R as Altium does: (mode, command value, status bar name).
/// Push walks around what cannot move (pads, locked parts, the board edge) and pushes the rest.
pub const MODES: [(Mode, &str, &str); 4] = [(Mode::Walkaround, "walkaround", "Walkaround"), (Mode::Shove, "shove", "Push Obstacles"), (Mode::Stop, "stop", "Stop At First Obstacle"), (Mode::Ignore, "ignore", "Ignore Obstacles")];

/// Corner styles in boardtools::CORNERS order, with their command values.
const CORNER_IDS: [(Corner, &str); 4] = [(Corner::D45, "45"), (Corner::D90, "90"), (Corner::Arc45, "arc45"), (Corner::Any, "any")];

/// A route in progress.
pub struct Live {
    r: InteractiveRoute,
    board: usize,
    from: Point,
    /// The copper layer it started on.
    layer: u8,
    /// Each kept click ([x, y]) or layer change ("via:<n>"), replayed by the engine on finish.
    stops: Vec<Value>,
    prop: Proposal,
    cursor: Option<Point>,
}

impl Shell {
    fn route_options(&self) -> Options {
        let width = if self.opts.width_set { len(&self.opts.width) } else { None };
        Options { mode: MODES[self.opts.route_mode as usize].0, corner: CORNER_IDS[self.opts.corner as usize % 4].0, width, ..Default::default() }
    }

    fn live_begin(&mut self, board: usize, from: Point, layer: u8) -> Option<Live> {
        let b = self.session.project.boards.get(board)?;
        match InteractiveRoute::start(b, Start::Point(from), Some(pcb::Layer::Copper(layer)), self.route_options()) {
            Ok(r) => Some(Live { prop: r.proposal(), r, board, from, layer, stops: vec![], cursor: None }),
            Err(e) => {
                self.messages.push(e);
                None
            }
        }
    }

    /// The status bar's routing mode, while the route tool is active.
    pub(super) fn route_mode_name(&self) -> Option<&'static str> {
        matches!(self.tool, Tool::Route { .. }).then(|| MODES[self.opts.route_mode as usize].2)
    }

    /// A left click with the route tool at a snapped point; `copper` is the net of the pad, via
    /// or track end under it (Some(None) for copper on no net).
    pub(super) fn live_click(&mut self, at: Point, copper: Option<Option<String>>) {
        let Some(board) = self.board_index() else { return };
        let Some(l) = &mut self.live else {
            let layer = match self.layers[self.active_layer].id {
                pcb::Layer::Copper(n) => n,
                _ => 0,
            };
            self.live = self.live_begin(board, at, layer);
            if let Some(l) = &self.live {
                // The width follows the Width rule (or the last width typed in).
                if !self.opts.width_set {
                    self.opts.width = format!("{}mm", (l.r.width() as f64 / 1e3).round() / 1e3);
                }
                self.tool = Tool::Route { points: vec![at], net: None, layer };
            }
            return;
        };
        let prop = l.r.move_to(at);
        let b = &self.session.project.boards[board];
        // Ending on copper of another net would short them: refuse, and say how.
        if let (Some(Some(there)), Some(here)) = (&copper, prop.net.and_then(|n| b.net_name(n))) && there != here {
            self.messages.push(format!("that copper is on {there} and this track is on {here}: end on {here} copper or in empty space (right click)"));
            return;
        }
        l.r.fix();
        l.stops.push(json!([prop.end.x, prop.end.y]));
        l.prop = l.r.proposal();
        if copper.is_some() && prop.reached {
            self.live_finish();
        }
    }

    /// Follow the cursor (call every frame before drawing).
    pub(super) fn live_move(&mut self, at: Point) {
        if let Some(l) = &mut self.live && l.cursor != Some(at) {
            l.cursor = Some(at);
            l.prop = l.r.move_to(at);
        }
    }

    /// Commit what was kept as one engine command and wait for the next start.
    pub(super) fn live_finish(&mut self) {
        if let Some(l) = self.live.take() && !l.stops.is_empty() {
            let mut p = json!({"board": l.board, "from": [l.from.x, l.from.y], "layer": l.layer, "to_points": l.stops, "mode": MODES[self.opts.route_mode as usize].1, "corner": CORNER_IDS[self.opts.corner as usize % 4].1, "partial": true});
            if self.opts.width_set {
                p["width"] = json!(self.opts.width);
            }
            self.engine("pcb.route.interactive", p);
        }
        self.tool = Tool::Route { points: vec![], net: None, layer: 0 };
    }

    /// `*` or Ctrl+Shift+wheel: keep the track to the cursor, drop a via and carry on one layer down.
    pub(super) fn route_layer_switch(&mut self) {
        let n = self.copper_count() as u8;
        let Some(l) = &mut self.live else { return };
        let (end, anchor) = (l.prop.end, l.r.anchor());
        if end != anchor {
            l.r.fix();
            l.stops.push(json!([end.x, end.y]));
        }
        let pcb::Layer::Copper(now) = l.r.layer() else { return };
        let next = (now + 1) % n;
        match l.r.switch_to(pcb::Layer::Copper(next)) {
            Ok(_) => l.stops.push(json!(format!("via:{next}"))),
            Err(e) => {
                self.messages.push(e);
                return;
            }
        }
        l.prop = l.r.proposal();
        l.cursor = None;
        if let Some(i) = self.layers.iter().position(|x| x.id == pcb::Layer::Copper(next)) {
            self.active_layer = i;
        }
    }

    /// Rebuild the route from its start with `stops` (Backspace, or a new mode or corner style).
    fn live_replay(&mut self, stops: Vec<Value>) {
        let Some(old) = self.live.take() else { return };
        let Some(mut l) = self.live_begin(old.board, old.from, old.layer) else { return };
        for s in stops {
            match s.as_str().and_then(|v| v.strip_prefix("via:")).and_then(|n| n.parse::<u8>().ok()) {
                Some(n) => {
                    if l.r.switch_to(pcb::Layer::Copper(n)).is_err() {
                        break;
                    }
                }
                None => {
                    let Some([x, y]) = s.as_array().and_then(|a| Some([a.first()?.as_i64()?, a.get(1)?.as_i64()?])) else { continue };
                    l.r.move_to(Point { x, y });
                    l.r.fix();
                }
            }
            l.stops.push(s);
        }
        l.prop = l.r.proposal();
        if let Some(i) = self.layers.iter().position(|x| x.id == l.r.layer()) {
            self.active_layer = i;
        }
        self.live = Some(l);
    }

    /// Backspace while routing: take back the last click (or via).
    pub(super) fn live_back(&mut self) {
        let Some(l) = &self.live else { return };
        let mut stops = l.stops.clone();
        if stops.pop().is_none() {
            self.live = None;
            self.tool = Tool::Route { points: vec![], net: None, layer: 0 };
            return;
        }
        self.live_replay(stops);
    }

    /// Shift+R: walkaround, push obstacles, stop at the first obstacle, ignore obstacles.
    pub(super) fn cycle_route_mode(&mut self) {
        self.opts.route_mode = (self.opts.route_mode + 1) % MODES.len() as u8;
        self.messages.push(format!("Routing conflict mode: {}", MODES[self.opts.route_mode as usize].2));
        self.live_restyle();
    }

    /// The mode, corner style or width changed: route again from the start with the new options.
    pub(super) fn live_restyle(&mut self) {
        if let Some(l) = &self.live {
            let stops = l.stops.clone();
            self.live_replay(stops);
        }
    }

    /// The route so far and the head to the cursor, plus what it pushes aside.
    pub(super) fn live_draw(&self, p: &egui::Painter, xf: &view::Xf) {
        let Some(l) = &self.live else { return };
        let n = self.copper_count();
        let seg = |a: Point, b: Point, w: f32, c: Color32| {
            p.line_segment([xf.p(a), xf.p(b)], Stroke::new(w, c));
            p.circle_filled(xf.p(a), w / 2.0, c);
            p.circle_filled(xf.p(b), w / 2.0, c);
        };
        for t in &l.prop.tracks {
            seg(t.a, t.b, xf.len(t.width).max(1.5), view::layer_color(t.layer, n).gamma_multiply(0.85));
        }
        for a in &l.prop.arcs {
            let pts: Vec<egui::Pos2> = a.arc.flatten(5_000).into_iter().map(|q| xf.p(q)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(xf.len(a.width).max(1.5), view::layer_color(a.layer, n).gamma_multiply(0.85))));
        }
        for v in &l.prop.vias {
            p.circle_filled(xf.p(v.at), xf.len(v.diameter / 2).max(3.0), Color32::from_gray(190));
            p.circle_filled(xf.p(v.at), xf.len(v.hole / 2).max(1.5), Color32::from_gray(40));
        }
        // Pushed copper: its new place, outlined.
        let pushed = Color32::from_rgb(0xFF, 0xFF, 0xFF).gamma_multiply(0.6);
        for m in &l.prop.moved {
            match m {
                Moved::Line { path, width, .. } => {
                    for w in path.windows(2) {
                        seg(w[0], w[1], xf.len(*width).max(1.5), pushed);
                    }
                }
                Moved::Via { at, .. } => {
                    p.circle_stroke(xf.p(*at), 6.0, Stroke::new(1.5, pushed));
                }
            }
        }
        if !l.prop.reached {
            let c = xf.p(l.prop.end);
            let red = Stroke::new(2.0, Color32::from_rgb(0xFF, 0x40, 0x40));
            p.line_segment([c + egui::vec2(-6.0, -6.0), c + egui::vec2(6.0, 6.0)], red);
            p.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(6.0, -6.0)], red);
        }
    }
}
