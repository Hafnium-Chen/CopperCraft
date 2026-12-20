//! Interactive Length Tuning (T,R) and Interactive Diff Pair Length Tuning (T,I): click a track,
//! move the mouse along it and an accordion grows from the click towards the cursor, on the side
//! the cursor is; a second click commits it through `pcb.route.tune_length`. The target is the
//! longest net under the net's MatchedLengths rule, else its pair partner, unless one is typed in
//! Properties. A gauge by the cursor and in Properties shows length, target and difference, green
//! within the tolerance.

use super::Shell;
use super::tools::{Click, Tool, len};
use crate::view;
use cf_model::geom::{Coord, Point};
use cf_model::pcb::{self, Board, NetId};
use egui::{Align2, Color32, FontId, Stroke, vec2};
use serde_json::json;
use std::cell::RefCell;

const OK: Color32 = Color32::from_rgb(0x3C, 0xD0, 0x60);
const SHORT: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x30);
const MEANDER: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);

/// The tool's state: its settings (kept while it is active) and the track being tuned.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Tune {
    /// Interactive Diff Pair Length Tuning: only nets of a differential pair.
    pub pair: bool,
    pub start: Option<Start>,
    /// Typed target length; empty takes it from the rules.
    pub target: String,
    /// How far a bump stands out; empty is four track widths.
    pub amplitude: String,
    /// Space between a bump's legs; empty is three track widths.
    pub gap: String,
    /// The last preview: the cursor it was made for and what it gave.
    pub(super) preview: RefCell<Option<(Point, Preview)>>,
}

/// The track clicked and what it is tuned to.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub board: usize,
    pub track: u64,
    pub net: NetId,
    pub at: Point,
    pub target: Coord,
    pub tolerance: Option<Coord>,
    /// Where the target came from ("MatchedLengths USB", "partner D-", "typed").
    pub source: String,
    pub before: Coord,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct Preview {
    path: Vec<Point>,
    width: Coord,
    after: Coord,
    side: Option<i8>,
    error: Option<String>,
}

impl Tune {
    pub fn new(pair: bool) -> Self {
        Self { pair, ..Default::default() }
    }
    /// The same settings with no track clicked (Esc or right-click mid-tune).
    pub fn dropped(&self) -> Self {
        Self { pair: self.pair, target: self.target.clone(), amplitude: self.amplitude.clone(), gap: self.gap.clone(), ..Default::default() }
    }
    pub fn name(&self) -> &'static str {
        if self.pair { "Interactive Diff Pair Length Tuning" } else { "Interactive Length Tuning" }
    }
}

/// The length a net is tuned to: typed, else the longest under its MatchedLengths rule, else its
/// pair partner's. With its tolerance and where it came from.
fn target_for(b: &Board, net: NetId, typed: &str, pair_only: bool) -> Result<(Coord, Option<Coord>, String), String> {
    let name = b.net_name(net).unwrap_or("?");
    let pair = cf_route::pairs(b).into_iter().find(|p| p.pos == net || p.neg == net);
    if pair_only && pair.is_none() {
        return Err(format!("{name} is not in a differential pair; Interactive Length Tuning (T,R) tunes a single net"));
    }
    let group = cf_drc::length_groups(b).into_iter().find(|g| g.nets.iter().any(|n| n.0 == net));
    let pair_tol = pair.as_ref().and_then(|p| cf_route::pair_rules(b, p, None).tolerance);
    if !typed.trim().is_empty() {
        let t = len(typed).ok_or_else(|| format!("target {typed} is not a length (type 25mm or 1000mil)"))?;
        return Ok((t, group.and_then(|g| g.tolerance).or(pair_tol), "typed".into()));
    }
    if let Some(g) = group {
        return Ok((g.target(), g.tolerance, format!("MatchedLengths {}", g.rule)));
    }
    match pair {
        Some(p) => {
            let other = if p.pos == net { p.neg } else { p.pos };
            Ok((cf_route::net_length(b, other), pair_tol, format!("partner {}", b.net_name(other).unwrap_or("?"))))
        }
        None => Err(format!("no MatchedLengths rule covers {name} and it has no pair partner: type a Target in Properties (Tab)")),
    }
}

/// The routed track nearest `at` within `tol` of its edge: (id, ends, width, net).
fn track_at(b: &Board, at: Point, tol: Coord) -> Option<(u64, Point, Point, Coord, NetId)> {
    let mut best: Option<(f64, (u64, Point, Point, Coord, NetId))> = None;
    for i in &b.items {
        let (pcb::Kind::Track { a, b: e, width, .. }, Some(net)) = (&i.kind, i.net) else { continue };
        let d = view::seg_dist(at, *a, *e) - (*width / 2) as f64;
        if d <= tol as f64 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, (i.id.0, *a, *e, *width, net)));
        }
    }
    best.map(|x| x.1)
}

fn mm(c: Coord) -> String {
    format!("{:.3}", c as f64 / 1e6)
}

impl Shell {
    /// Start a tuning tool from a menu or key. False for any other command.
    pub(super) fn tune_tool(&mut self, command: &str) -> bool {
        let pair = match command {
            "pcb.route.tune_length" | "pcb.route.length_tuning" | "pcb.tools.interactive_length_tuning" => false,
            "pcb.route.diff_pair_length_tuning" | "pcb.route.interactive_diff_pair_length_tuning" | "pcb.tools.interactive_diff_pair_length_tuning" => true,
            _ => return false,
        };
        if self.board_index().is_none() {
            return false;
        }
        let t = Tune::new(pair);
        self.messages.push(format!("{}: click a track of the net to lengthen, move along it, click again to keep the bumps (Tab for settings)", t.name()));
        self.tool = Tool::Tune(Box::new(t));
        true
    }

    /// A click with a tuning tool. False when the tool is not one.
    pub(super) fn tune_click(&mut self, at: Point, click: Click, tol: Coord) -> bool {
        let Tool::Tune(t) = &self.tool else { return false };
        let Some(board) = self.board_index() else { return true };
        if click != Click::Left {
            return true;
        }
        let mut t = (**t).clone();
        let b = &self.session.project.boards[board];
        match t.start.clone() {
            None => {
                let Some((track, _, _, _, net)) = track_at(b, at, tol) else {
                    self.messages.push(format!("{}: click a track of the net to tune", t.name()));
                    return true;
                };
                match target_for(b, net, &t.target, t.pair) {
                    Err(e) => self.messages.push(format!("{}: {e}", t.name())),
                    Ok((target, tolerance, source)) => {
                        let before = cf_route::net_length(b, net);
                        let name = b.net_name(net).unwrap_or("?").to_string();
                        if before >= target {
                            self.messages.push(format!("{}: {name} is already {} mm, not shorter than its {} mm target ({source}); click the shorter net", t.name(), mm(before), mm(target)));
                            return true;
                        }
                        t.start = Some(Start { board, track, net, at, target, tolerance, source, before });
                        *t.preview.borrow_mut() = None;
                    }
                }
            }
            Some(s) => {
                let side = self.tune_preview(&t, at).and_then(|p| p.side);
                let mut params = json!({"board": s.board, "net": b.net_name(s.net), "target": s.target, "item": s.track, "from": [s.at.x, s.at.y], "to": [at.x, at.y], "style": "accordion"});
                if let Some(side) = side {
                    params["side"] = json!(if side > 0 { "left" } else { "right" });
                }
                for (k, v) in [("amplitude", &t.amplitude), ("spacing", &t.gap)] {
                    if let Some(x) = len(v).filter(|_| !v.trim().is_empty()) {
                        params[k] = json!(x);
                    }
                }
                if let Some(r) = self.engine("pcb.route.tune_length", params) {
                    let d = &r["tuned"][0];
                    let (after, target) = (d["after"].as_i64().unwrap_or(0), d["target"].as_i64().unwrap_or(0));
                    let within = s.tolerance.map_or(after == target, |tol| (target - after).abs() <= tol);
                    self.messages.push(format!("{}: {} is {} mm, {} the {} mm target", t.name(), d["net"].as_str().unwrap_or("?"), mm(after), if within { "on" } else { "short of" }, mm(target)));
                }
                t.start = None;
                *t.preview.borrow_mut() = None;
            }
        }
        self.tool = Tool::Tune(Box::new(t));
        true
    }

    /// The accordion for the cursor at `at` (cached per cursor point).
    fn tune_preview(&self, t: &Tune, at: Point) -> Option<Preview> {
        let s = t.start.as_ref()?;
        if let Some((p, v)) = &*t.preview.borrow()
            && *p == at
        {
            return Some(v.clone());
        }
        let b = self.session.project.boards.get(s.board)?;
        let (a, e, width) = b.items.iter().find(|i| i.id.0 == s.track).and_then(|i| if let pcb::Kind::Track { a, b, width, .. } = i.kind { Some((a, b, width)) } else { None })?;
        // The side of the track the cursor is on, once it is clearly off the centreline.
        let cross = (e.x - a.x) as f64 * (at.y - a.y) as f64 - (e.y - a.y) as f64 * (at.x - a.x) as f64;
        let off = cross / a.distance(e).max(1.0);
        let side = (off.abs() > width as f64).then_some(if off > 0.0 { 1 } else { -1 });
        let opt = |v: &str| len(v).filter(|_| !v.trim().is_empty());
        let opts = cf_route::TuneOptions { target: s.target, amplitude: opt(&t.amplitude), spacing: opt(&t.gap), along: Some(cf_route::Along { track: cf_model::Id(s.track), from: s.at, to: at, side }) };
        let v = match cf_route::tune_length(b, s.net, &opts) {
            Ok(r) => Preview { path: r.replace.first().map(|x| x.1.clone()).unwrap_or_default(), width, after: r.after, side, error: None },
            Err(e) => Preview { width, after: s.before, side, error: Some(e), ..Default::default() },
        };
        *t.preview.borrow_mut() = Some((at, v.clone()));
        Some(v)
    }

    /// Preview: the track under the cursor, or the growing accordion and the length gauge.
    pub(super) fn tune_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let Tool::Tune(t) = &self.tool else { return false };
        let c = xf.p(at);
        p.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(1.0, Color32::WHITE));
        p.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], Stroke::new(1.0, Color32::WHITE));
        let Some(board) = self.board_index() else { return true };
        let Some(b) = self.session.project.boards.get(board) else { return true };
        let Some(s) = &t.start else {
            if let Some((_, a, e, w, _)) = track_at(b, at, (6.0 / xf.zoom * view::NM_PER_MIL) as Coord) {
                p.line_segment([xf.p(a), xf.p(e)], Stroke::new(xf.len(w).max(2.0), Color32::from_rgba_unmultiplied(0xF0, 0xF0, 0xF0, 90)));
            }
            return true;
        };
        let Some(v) = self.tune_preview(t, at) else { return true };
        if v.path.len() > 1 {
            p.add(egui::Shape::line(v.path.iter().map(|q| xf.p(*q)).collect(), Stroke::new(xf.len(v.width).max(1.5), MEANDER)));
        }
        p.circle_stroke(xf.p(s.at), 4.0, Stroke::new(1.5, MEANDER));
        let diff = v.after - s.target;
        let ok = s.tolerance.map_or(diff == 0, |tol| diff.abs() <= tol);
        let col = if ok { OK } else { SHORT };
        let name = b.net_name(s.net).unwrap_or("?");
        let text = format!("{name}  {} / {} mm  {}{}", mm(v.after), mm(s.target), if diff >= 0 { "+" } else { "" }, mm(diff));
        let font = FontId::monospace(12.0);
        let galley = p.layout_no_wrap(text, font, col);
        let at_px = c + vec2(16.0, 14.0);
        let rect = egui::Rect::from_min_size(at_px, galley.size() + vec2(10.0, 6.0));
        p.rect_filled(rect, 3.0, Color32::from_black_alpha(200));
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
        p.galley(at_px + vec2(5.0, 3.0), galley, col);
        if let Some(e) = &v.error {
            p.text(rect.left_bottom() + vec2(0.0, 4.0), Align2::LEFT_TOP, e, FontId::proportional(11.0), SHORT);
        }
        true
    }

    /// Properties for a tuning tool: the gauge, the target and the pattern. False when the tool
    /// is not one.
    pub(super) fn tune_props(&mut self, ui: &mut egui::Ui) -> bool {
        let Tool::Tune(t) = &self.tool else { return false };
        let mut t = (**t).clone();
        let focus = std::mem::take(&mut self.opts.focus);
        ui.strong(t.name());
        let b = t.start.as_ref().and_then(|s| self.session.project.boards.get(s.board));
        match (&t.start, b) {
            (Some(s), Some(b)) => {
                let after = t.preview.borrow().as_ref().map_or(s.before, |(_, v)| v.after);
                let diff = after - s.target;
                let ok = s.tolerance.map_or(diff == 0, |tol| diff.abs() <= tol);
                egui::Grid::new("tune_gauge").num_columns(2).show(ui, |ui| {
                    ui.label("Net");
                    ui.label(b.net_name(s.net).unwrap_or("?"));
                    ui.end_row();
                    ui.label("Length");
                    ui.label(format!("{} mm", mm(after)));
                    ui.end_row();
                    ui.label("Target");
                    ui.label(format!("{} mm ({})", mm(s.target), s.source));
                    ui.end_row();
                    ui.label("Difference");
                    ui.colored_label(if ok { OK } else { SHORT }, format!("{}{} mm", if diff >= 0 { "+" } else { "" }, mm(diff)));
                    ui.end_row();
                    ui.label("Tolerance");
                    ui.label(s.tolerance.map_or("none (exact)".to_string(), |x| format!("{} mm", mm(x))));
                    ui.end_row();
                });
                ui.weak("Move along the track to grow the accordion; click to keep it, right-click to drop it.");
            }
            _ => {
                ui.weak("Click a track of the net to lengthen.");
            }
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Target").strong());
        egui::Grid::new("tune_target").num_columns(2).show(ui, |ui| {
            ui.label("Target length");
            let r = ui.add(egui::TextEdit::singleline(&mut t.target).hint_text("from rules").desired_width(90.0));
            if focus {
                r.request_focus();
            }
            ui.end_row();
        });
        ui.weak("Empty: the longest net under its MatchedLengths rule, else its pair partner.");
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Pattern").strong());
        egui::Grid::new("tune_pattern").num_columns(2).show(ui, |ui| {
            ui.label("Style");
            ui.horizontal(|ui| {
                ui.label("Accordion");
                for s in ["Trombone", "Sawtooth"] {
                    ui.weak(s);
                    let (r, _) = ui.allocate_exact_size(vec2(40.0, 16.0), egui::Sense::hover());
                    super::soon::pill(ui, r.right(), r.center().y);
                }
            });
            ui.end_row();
            ui.label("Amplitude");
            ui.add(egui::TextEdit::singleline(&mut t.amplitude).hint_text("4 x width").desired_width(90.0));
            ui.end_row();
            ui.label("Gap");
            ui.add(egui::TextEdit::singleline(&mut t.gap).hint_text("3 x width").desired_width(90.0));
            ui.end_row();
        });
        let Tool::Tune(cur) = &self.tool else { return true };
        if (cur.target.as_str(), cur.amplitude.as_str(), cur.gap.as_str()) != (t.target.as_str(), t.amplitude.as_str(), t.gap.as_str()) {
            *t.preview.borrow_mut() = None;
            if cur.target != t.target {
                // A new typed target applies to the track already clicked.
                if let Some(s) = t.start.as_mut()
                    && let Some(b) = self.session.project.boards.get(s.board)
                    && let Ok((target, tolerance, source)) = target_for(b, s.net, &t.target, t.pair)
                {
                    (s.target, s.tolerance, s.source) = (target, tolerance, source);
                }
            }
        }
        self.tool = Tool::Tune(Box::new(t));
        ui.add_space(8.0);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cf_model::geom::{mm as nm, pt};

    #[test]
    fn the_track_under_the_cursor_is_found_by_its_edge() {
        let mut b = Board { nets: vec![pcb::Net { name: "D+".into() }], ..Default::default() };
        b.items.push(pcb::Item { id: cf_model::Id(7), origin: None, net: Some(NetId(0)), kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(0, 0), b: pt(nm(10.0), 0), width: nm(0.2) } });
        assert_eq!(track_at(&b, pt(nm(5.0), nm(0.15)), nm(0.1)).map(|x| x.0), Some(7));
        assert!(track_at(&b, pt(nm(5.0), nm(0.5)), nm(0.1)).is_none());
        let e = target_for(&b, NetId(0), "", false).unwrap_err();
        assert!(e.contains("type a Target"), "{e}");
        assert_eq!(target_for(&b, NetId(0), "12mm", false).unwrap().0, nm(12.0));
        assert!(target_for(&b, NetId(0), "", true).unwrap_err().contains("not in a differential pair"));
    }
}
