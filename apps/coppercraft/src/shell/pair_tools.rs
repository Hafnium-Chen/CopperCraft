//! Differential pair routing: click a pad of the pair, then a pad of the pair on the other part.
//! It runs `pcb.route.diff_pair`; length tuning is shell/tune_tool.rs.

use super::Shell;
use super::tools::{Click, Tool};
use crate::view;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::pcb;
use egui::{Color32, Shape, Stroke};
use serde_json::json;

const PAIR: Color32 = Color32::from_rgb(0x40, 0xE0, 0xFF);

/// A pad: (designator, its centre, its net).
type PadHit = (String, Point, Option<pcb::NetId>);

/// The component pad under a point.
pub(super) fn pad_under(b: &pcb::Board, at: Point, tol: Coord) -> Option<PadHit> {
    let mut best: Option<(f64, PadHit)> = None;
    for c in &b.components {
        for i in &c.footprint.items {
            let pcb::Kind::Pad(p) = &i.kind else { continue };
            let centre = c.placement.apply(p.at);
            let d = at.distance(centre);
            if d <= (p.size.x.max(p.size.y) / 2).max(tol) as f64 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                best = Some((d, (c.designator.clone(), centre, p.net.or(i.net))));
            }
        }
    }
    best.map(|(_, x)| x)
}

impl Shell {
    /// Start a pair tool from a menu or key. False for any other command.
    pub(super) fn pair_tool(&mut self, command: &str) -> bool {
        if self.board_index().is_none() {
            return false;
        }
        match command {
            "pcb.route.diff_pair"
            | "pcb.route.differential_pair"
            | "pcb.place.interactive_differential_pair_routing"
            | "pcb.tools.interactive_differential_pair_routing" => {
                self.tool = Tool::DiffPair { from: None };
                true
            }
            _ => false,
        }
    }

    /// A click with the pair tool. False when the tool is not this one.
    pub(super) fn pair_tool_click(&mut self, at: Point, click: Click, tol: Coord) -> bool {
        let Tool::DiffPair { from } = self.tool.clone() else { return false };
        let Some(board) = self.board_index() else { return false };
        if click != Click::Left {
            self.tool = if from.is_some() { Tool::DiffPair { from: None } } else { Tool::Select };
            return true;
        }
        let Some(b) = self.session.project.boards.get(board) else { return true };
        let Some((des, centre, net)) = pad_under(b, at, tol) else {
            self.messages.push("Differential Pair Routing: click a pad of the pair (D+ or D-)".into());
            return true;
        };
        let pair = net.and_then(|n| {
            coppercraft_route::pairs(b).into_iter().filter(|p| p.pos == n || p.neg == n)
                .min_by_key(|p| from.as_ref().is_some_and(|(_, name, _)| p.name != *name))
        });
        let Some(pair) = pair else {
            let n = net.and_then(|n| b.net_name(n)).unwrap_or("no net");
            self.messages.push(format!("Differential Pair Routing: {des}'s pad is on {n}, which is not in a pair (name the nets D+/D-, X_P/X_N or XP/XN)"));
            return true;
        };
        match from {
            None => {
                let on = self.route_from(at, tol).and_then(|s| s.2);
                self.route_layer_current(on);
                self.tool = Tool::DiffPair { from: Some((des, pair.name, centre)) };
            }
            Some((d0, _, _)) if d0 == des => {
                self.messages.push(format!("Differential Pair Routing: click the pair's pads on the other part, not {des} again"));
            }
            Some((_, name, _)) if name != pair.name => {
                self.messages.push(format!("Differential Pair Routing: {des} is on pair {}, click a pad of {name}", pair.name));
            }
            Some((d0, p0, _)) => {
                let mut p = json!({"board": board, "from": d0, "to": des, "pair": p0});
                // Between through-hole pads only, the pair goes on the current layer; else on its pads'.
                let ends = b.components.iter().filter(|c| c.designator == d0 || c.designator == des).flat_map(|c| &c.footprint.items);
                let through = ends.filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some((p.layer, p.net.or(i.net)?)) } else { None })
                    .all(|(l, n)| l == pcb::Layer::MultiLayer || n != pair.pos && n != pair.neg);
                let now = self.layers.get(self.active_layer).map(|l| l.id);
                if let Some(pcb::Layer::Copper(n)) = now.filter(|l| through && coppercraft_model::copper::plane(b, *l).is_none()) {
                    p["layer"] = json!(n);
                }
                self.engine_job("pcb.route.diff_pair", p, |shell, routed| {
                    if routed.is_some() {
                        shell.tool = Tool::DiffPair { from: None };
                    }
                });
            }
        }
        true
    }

    /// Preview: a line from the start pad to the cursor.
    pub(super) fn pair_tool_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let Tool::DiffPair { from } = &self.tool else { return false };
        let (c, ink) = (xf.p(at), view::on_board(PAIR));
        let hint = if let Some((_, pair, start)) = from {
            p.extend(Shape::dashed_line(&[xf.p(*start), c], Stroke::new(1.5, ink), 6.0, 4.0));
            format!("Click a pad of {pair} on the destination component")
        } else {
            "Click a pad of the differential pair to start".into()
        };
        let galley = p.layout_no_wrap(hint, egui::FontId::proportional(11.0), ink);
        let size = galley.size();
        let clip = p.clip_rect();
        let x = if c.x + 12.0 + size.x <= clip.right() { c.x + 12.0 } else { c.x - 12.0 - size.x };
        let y = if c.y - 10.0 - size.y >= clip.top() { c.y - 10.0 - size.y } else { c.y + 10.0 };
        p.galley(egui::pos2(x.max(clip.left()), y), galley, ink);
        p.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], Stroke::new(1.0, ink));
        p.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], Stroke::new(1.0, ink));
        true
    }

    /// Properties for the pair tool. False when the tool is not this one.
    pub(super) fn pair_tool_props(&mut self, ui: &mut egui::Ui) -> bool {
        let Tool::DiffPair { from } = &self.tool else { return false };
        ui.strong("Differential Pair Routing");
        match from {
            None => ui.weak("Click a pad of the pair (D+ or D-)"),
            Some((d, pair, _)) => ui.weak(format!("Pair {pair} from {d}: click the pair's pad on the other part")),
        };
        let hint = from.as_ref().and_then(|(_, pair, _)| self.pair_hint(pair));
        match hint {
            Some(h) => ui.weak(h),
            None => ui.weak("Width and gap come from the DiffPairsRouting rule; Design > Rules changes them."),
        };
        ui.add_space(8.0);
        true
    }
}
