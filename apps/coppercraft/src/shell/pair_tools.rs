//! Differential pair routing (click a pad of the pair, then a pad of the pair on the other part)
//! and length tuning of the selected pair. Both run engine commands.

use super::Shell;
use super::tools::{Click, Tool};
use crate::view;
use cf_engine::Sel;
use cf_model::geom::{Coord, Point};
use cf_model::pcb;
use egui::{Color32, Shape, Stroke};
use serde_json::json;

const PAIR: Color32 = Color32::from_rgb(0x40, 0xE0, 0xFF);

/// The component pad under a point: (designator, its centre, its net).
fn pad_under(b: &pcb::Board, at: Point, tol: Coord) -> Option<(String, Point, Option<pcb::NetId>)> {
    let mut best: Option<(f64, (String, Point, Option<pcb::NetId>))> = None;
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
        let Some(board) = self.board_index() else { return false };
        match command {
            "pcb.route.diff_pair"
            | "pcb.route.differential_pair"
            | "pcb.route.interactive_differential_pair_routing"
            | "pcb.place.interactive_differential_pair_routing"
            | "pcb.tools.interactive_differential_pair_routing" => {
                self.tool = Tool::DiffPair { from: None };
                true
            }
            "pcb.route.tune_length"
            | "pcb.route.length_tuning"
            | "pcb.route.interactive_length_tuning"
            | "pcb.tools.interactive_length_tuning"
            | "pcb.route.diff_pair_length_tuning"
            | "pcb.route.interactive_diff_pair_length_tuning"
            | "pcb.tools.interactive_diff_pair_length_tuning" => {
                self.tune_selected(board);
                true
            }
            _ => false,
        }
    }

    /// Tune the pair of the selected (or highlighted) net so both sides match.
    fn tune_selected(&mut self, board: usize) {
        let Some(b) = self.session.project.boards.get(board) else { return };
        let picked = self.session.selection.iter().find_map(|s| match s {
            Sel::Board { board: bi, id } if *bi == board => b.items.iter().find(|i| i.id.0 == *id).and_then(|i| i.net),
            _ => None,
        });
        let net = picked.or(self.net_hl.filter(|h| h.0 == board).map(|h| h.1));
        let Some(net) = net else {
            self.messages.push("Interactive Length Tuning: select a track of the net to tune (Ctrl+click highlights a net) and run it again".into());
            return;
        };
        let name = b.net_name(net).unwrap_or("?").to_string();
        match cf_route::pairs(b).into_iter().find(|p| p.pos == net || p.neg == net) {
            Some(p) => {
                self.engine("pcb.route.tune_length", json!({"board": board, "pair": p.name, "style": "accordion"}));
            }
            None => self.messages.push(format!("Interactive Length Tuning: {name} is not in a differential pair, so there is nothing to match it to here; run pcb.route.tune_length with a `target` length")),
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
        let pair = net.and_then(|n| cf_route::pairs(b).into_iter().find(|p| p.pos == n || p.neg == n));
        let Some(pair) = pair else {
            let n = net.and_then(|n| b.net_name(n)).unwrap_or("no net");
            self.messages.push(format!("Differential Pair Routing: {des}'s pad is on {n}, which is not in a pair (name the nets D+/D-, X_P/X_N or XP/XN)"));
            return true;
        };
        match from {
            None => self.tool = Tool::DiffPair { from: Some((des, pair.name, centre)) },
            Some((d0, p0, _)) if d0 == des => {
                let _ = p0;
                self.messages.push(format!("Differential Pair Routing: click the pair's pads on the other part, not {des} again"));
            }
            Some((d0, p0, _)) => {
                let ok = self.engine("pcb.route.diff_pair", json!({"board": board, "from": d0, "to": des, "pair": p0})).is_some();
                self.tool = if ok { Tool::DiffPair { from: None } } else { Tool::DiffPair { from: Some((d0, p0, at)) } };
            }
        }
        true
    }

    /// Preview: a line from the start pad to the cursor.
    pub(super) fn pair_tool_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let Tool::DiffPair { from } = &self.tool else { return false };
        let c = xf.p(at);
        if let Some((_, _, start)) = from {
            p.extend(Shape::dashed_line(&[xf.p(*start), c], Stroke::new(1.5, PAIR), 6.0, 4.0));
        }
        p.line_segment([c - egui::vec2(6.0, 0.0), c + egui::vec2(6.0, 0.0)], Stroke::new(1.0, PAIR));
        p.line_segment([c - egui::vec2(0.0, 6.0), c + egui::vec2(0.0, 6.0)], Stroke::new(1.0, PAIR));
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
        ui.weak("Width and gap come from the DiffPairsRouting rule; Design > Rules changes them.");
        ui.add_space(8.0);
        true
    }
}
