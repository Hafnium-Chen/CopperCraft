//! The board clipboard: Copy and Cut ask for a reference point (the point that lands under the
//! cursor when pasting), Paste Special (keep nets, keep designators, paste on the active layer)
//! and Paste Array (linear or circular). Each paste is one engine command.

use super::dialog::{Part, Popup, Size, button, main_button, problem};
use super::tools::{Click, Tool, len};
use super::{DocKind, Shell};
use crate::view;
use coppercraft_model::geom::{Coord, Point, pt};
use coppercraft_model::pcb;
use egui::{Color32, Stroke};
use serde_json::{Value, json};

/// Where a board paste clicked at grid point `at` goes so that its first part's origin is on the
/// grid too. A point off the grid keeps the reference point there.
fn board_paste_point(clip: &Value, at: Point) -> Point {
    use coppercraft_engine::sch_snap::{land, on_grid};
    let (step, part) = (super::board_props::step(), &clip["components"][0]["placement"]);
    if part.is_null() || !on_grid(at, step) {
        return at;
    }
    let was = super::sch_tools::paste::clip_at(clip);
    was + land(super::sch_tools::paste::clip_at(part), at - was, step)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Win {
    Special,
    Array,
}

/// Paste Special and Paste Array settings, kept between uses like Altium's dialogs.
pub struct BoardPaste {
    pub win: Option<Win>,
    pub keep_nets: bool,
    pub keep_designators: bool,
    pub on_layer: bool,
    /// Paste Special options for the next paste click.
    pub special: Option<Value>,
    pub count: String,
    pub increment: String,
    pub circular: bool,
    pub dx: String,
    pub dy: String,
    pub angle: String,
    pub rotate: bool,
    /// The board copy in hand as it will land, with the clipboard it was drawn from and whether
    /// its parts keep their designators.
    pub(super) ghost: Option<(Value, bool, view::BoardGhost)>,
}

impl Default for BoardPaste {
    fn default() -> Self {
        Self { win: None, keep_nets: true, keep_designators: false, on_layer: false, special: None, count: "4".into(), increment: "1".into(), circular: false, dx: "2.54mm".into(), dy: "0".into(), angle: String::new(), rotate: true, ghost: None }
    }
}

impl BoardPaste {
    #[cfg(test)]
    pub fn has_ghost(&self) -> bool {
        self.ghost.is_some()
    }

    fn count(&self) -> usize {
        self.count.trim().parse().unwrap_or(0)
    }

    /// Degrees between copies of a circular array: blank shares the full circle.
    fn step_angle(&self) -> f64 {
        self.angle.trim().trim_end_matches('°').parse().unwrap_or(360.0 / self.count().max(1) as f64)
    }

    /// Where each copy's reference point lands, for the preview.
    fn spots(&self, first: Point, center: Option<Point>) -> Vec<Point> {
        let n = self.count().min(500);
        match center {
            Some(c) => (0..n).map(|k| c + (first - c).rotated(self.step_angle() * k as f64)).collect(),
            None => {
                let (dx, dy) = (len(&self.dx).unwrap_or(0), len(&self.dy).unwrap_or(0));
                (0..n).map(|k| first + pt(dx * k as Coord, dy * k as Coord)).collect()
            }
        }
    }
}

impl Shell {
    /// Build the ghost of the board copy in hand, or drop it when there is none.
    pub(super) fn board_ghost_sync(&mut self) {
        let clip = match &self.tool {
            Tool::Paste { clip } | Tool::Array { clip, .. } if self.kind() == DocKind::Pcb && clip["kind"] == "board" => clip,
            _ => return self.bpaste.ghost = None,
        };
        let keep = self.paste_keeps_designators(clip);
        if self.bpaste.ghost.as_ref().is_some_and(|g| g.0 == *clip && g.1 == keep) {
            return;
        }
        let items: Vec<pcb::Item> = serde_json::from_value(clip["board_items"].clone()).unwrap_or_default();
        let mut components: Vec<pcb::Component> = serde_json::from_value(clip["components"].clone()).unwrap_or_default();
        if !keep {
            components.iter_mut().for_each(|c| c.designator = coppercraft_engine::commands::unannotated(&c.designator));
        }
        let stack = self.board_index().and_then(|i| self.session.project.boards.get(i)).map(|b| b.stack.clone()).unwrap_or_default();
        let b = pcb::Board { stack, items: items.into_iter().map(Into::into).collect(), components: components.into_iter().map(Into::into).collect(), ..Default::default() };
        self.bpaste.ghost = Some((clip.clone(), keep, view::BoardGhost::new(&b)));
    }

    /// Draw the board copy faintly with its reference point at `at`.
    pub(super) fn board_ghost_draw(&self, p: &egui::Painter, xf: &view::Xf, clip: &Value, at: Point) {
        if let Some((_, _, ghost)) = self.bpaste.ghost.as_ref().filter(|g| g.0 == *clip) {
            ghost.draw(p, xf, at - super::sch_tools::paste::clip_at(clip));
        }
    }

    fn board_clip(&self) -> Option<Value> {
        self.keys.clip.clone().filter(|c| c["kind"] == "board")
    }

    /// Copy, Cut, Paste Special and Paste Array on a board. False elsewhere, so the schematic
    /// keeps its own clipboard handling.
    pub(super) fn board_clip_command(&mut self, command: &str) -> bool {
        if self.kind() != DocKind::Pcb {
            return false;
        }
        match command {
            "edit.copy" | "edit.cut" => match self.session.run("edit.copy", json!({})) {
                Ok(v) => {
                    self.keys.to_system = Some(v["clipboard"].to_string());
                    self.keys.clip = Some(v["clipboard"].clone());
                    self.tool = Tool::Reference { cut: command == "edit.cut" };
                    self.messages.push(format!("Copy: {} objects. Click the reference point (Esc uses the middle)", v["count"]));
                }
                Err(e) => self.messages.push(format!("edit.copy: {e}")),
            },
            "edit.paste_special" | "edit.paste_array" => match self.board_clip() {
                Some(_) => self.bpaste.win = Some(if command == "edit.paste_special" { Win::Special } else { Win::Array }),
                None => self.messages.push("Paste: copy something on the board first (select it and press Ctrl+C)".into()),
            },
            _ => return false,
        }
        true
    }

    /// The reference point is chosen (or Esc took the middle): finish the copy or cut.
    pub(super) fn reference_done(&mut self, at: Option<Point>) {
        let Tool::Reference { cut } = std::mem::replace(&mut self.tool, Tool::Select) else { return };
        if let (Some(at), Some(clip)) = (at, self.keys.clip.as_mut()) {
            clip["at"] = json!([at.x, at.y]);
            self.keys.to_system = Some(clip.to_string());
        }
        if cut {
            self.engine_start("edit.delete", json!({}));
        }
    }

    /// Whether a paste of `clip` keeps part designators: Paste Special's choice if it started the
    /// paste, else on a sheet unless Reset Parts Designators On Paste is on. The ghost and the
    /// paste both ask this, so the preview shows what the click commits.
    pub(super) fn paste_keeps_designators(&self, clip: &Value) -> bool {
        match &self.bpaste.special {
            Some(o) => o["keep_designators"] == true,
            None => clip["kind"] != "board" && !super::prefs::reset_designators(),
        }
    }

    /// Where a paste clicked at `at` puts the reference point; the ghost is drawn there too. On a
    /// sheet the copy moves by whole grid steps, so its objects stay on the grid. On a board a click
    /// on a pad, via or track end puts the reference point exactly there.
    pub(super) fn paste_point(&self, clip: &Value, at: Point) -> Point {
        if clip["kind"] == "sheet" {
            super::sch_tools::paste::grid_paste_point(clip, at)
        } else if self.board_snap(at, 0).1.is_some() {
            at
        } else {
            board_paste_point(clip, at)
        }
    }

    /// A paste click: Paste Special's options if it started the paste, else a plain paste.
    pub(super) fn paste_at(&mut self, clip: Value, at: Point, sheet: usize, board: usize) {
        let keep = self.paste_keeps_designators(&clip);
        let at = self.paste_point(&clip, at);
        match self.bpaste.special.take() {
            Some(mut opts) => {
                opts["clipboard"] = clip;
                opts["at"] = json!([at.x, at.y]);
                opts["board"] = json!(board);
                self.engine_start("edit.paste_special", opts);
            }
            None if keep => {
                self.engine_start("edit.paste_special", json!({"clipboard": clip, "at": [at.x, at.y], "sheet": sheet, "keep_designators": true, "inline": true}));
            }
            None => {
                self.engine_start("edit.paste", json!({"clipboard": clip, "at": [at.x, at.y], "sheet": sheet, "board": board, "inline": true}));
            }
        }
    }

    pub(super) fn bpaste_click(&mut self, at: Point, click: Click) -> bool {
        // A right click leaves the array tool, as Esc does.
        if matches!(click, Click::Right) && matches!(self.tool, Tool::Array { .. }) {
            self.tool = Tool::Select;
            return true;
        }
        match &mut self.tool {
            Tool::Reference { .. } => self.reference_done(Some(at)),
            Tool::Array { center, .. } if self.bpaste.circular && center.is_none() => {
                *center = Some(at);
                self.messages.push("Paste Array: now click where the first copy goes".into());
            }
            Tool::Array { clip, center } => {
                let (clip, center) = (clip.clone(), *center);
                let b = &self.bpaste;
                let mut p = json!({"clipboard": clip, "at": [at.x, at.y], "count": b.count(), "increment": b.increment.trim().parse::<i64>().unwrap_or(1), "board": self.board_index()});
                match center {
                    Some(c) => {
                        p["center"] = json!([c.x, c.y]);
                        p["angle"] = json!(b.step_angle());
                        p["rotate"] = json!(b.rotate);
                    }
                    None => p["step"] = json!([b.dx, b.dy]),
                }
                self.engine_start("edit.paste_array", p);
                self.tool = Tool::Select;
            }
            _ => return false,
        }
        true
    }

    /// The reference cross, or the array's copies following the cursor.
    pub(super) fn bpaste_draw(&self, p: &egui::Painter, xf: &view::Xf, at: Point) -> bool {
        let navy = Color32::from_rgb(120, 170, 255);
        let mark = |q: Point, r: f32| {
            let c = xf.p(q);
            p.line_segment([c - egui::vec2(r, 0.0), c + egui::vec2(r, 0.0)], Stroke::new(1.5, navy));
            p.line_segment([c - egui::vec2(0.0, r), c + egui::vec2(0.0, r)], Stroke::new(1.5, navy));
        };
        let font = egui::FontId::proportional(11.0);
        match &self.tool {
            Tool::Reference { cut } => {
                mark(at, 10.0);
                p.text(xf.p(at) + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, if *cut { "Cut: reference point" } else { "Copy: reference point" }, font, navy);
            }
            Tool::Array { center, clip } => {
                if self.bpaste.circular && center.is_none() {
                    mark(at, 10.0);
                    p.text(xf.p(at) + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, "Array centre", font, navy);
                    return true;
                }
                if let Some(c) = center {
                    mark(*c, 6.0);
                    p.circle_stroke(xf.p(*c), xf.p(*c).distance(xf.p(at)), Stroke::new(1.0, navy.gamma_multiply(0.5)));
                }
                self.board_ghost_draw(p, xf, clip, at);
                for (k, q) in self.bpaste.spots(at, *center).into_iter().enumerate() {
                    mark(q, if k == 0 { 10.0 } else { 6.0 });
                }
                p.text(xf.p(at) + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, format!("Paste Array x{}", self.bpaste.count()), font, navy);
            }
            _ => return false,
        }
        true
    }

    /// Screenshot hooks: `paste:circular`, `paste:linear`, `paste:count=N`, `paste:ok` (the open dialog's button).
    pub(super) fn bpaste_dev(&mut self, c: &str) -> bool {
        let Some(c) = c.strip_prefix("paste:") else { return false };
        match c {
            "circular" | "linear" => self.bpaste.circular = c == "circular",
            "ok" => {
                if let Some(w) = self.bpaste.win {
                    self.bpaste_go(w);
                }
            }
            c => {
                if let Some(n) = c.strip_prefix("count=") {
                    self.bpaste.count = n.into();
                }
            }
        }
        true
    }

    /// The Paste Special and Paste Array dialogs.
    pub(super) fn bpaste_window(&mut self, ctx: &egui::Context) {
        let Some(win) = self.bpaste.win else { return };
        if self.board_clip().is_none() {
            self.bpaste.win = None;
            return;
        }
        let layer = self.layers.get(self.active_layer).map(|l| (l.name, l.id));
        let (mut go, mut cancel) = (false, false);
        let b = &mut self.bpaste;
        let can = win == Win::Special || (1..=500).contains(&b.count());
        let title = if win == Win::Special { "Paste Special" } else { "Paste Array" };
        let shown = Popup { id: "board_paste", title, subtitle: "", size: Size::Small }.show(ctx, |ui, part| match part {
            Part::Body => match win {
                Win::Special => {
                    ui.checkbox(&mut b.on_layer, format!("Paste on the current layer ({})", layer.map_or("none", |l| l.0)));
                    ui.checkbox(&mut b.keep_nets, "Keep net names");
                    ui.checkbox(&mut b.keep_designators, "Duplicate designators (keep R7 instead of R?)");
                }
                Win::Array => {
                    egui::Grid::new("paste_array").num_columns(2).show(ui, |ui| {
                        ui.label("Copies");
                        ui.add(egui::TextEdit::singleline(&mut b.count).desired_width(80.0));
                        ui.end_row();
                        ui.label("Text increment");
                        ui.add(egui::TextEdit::singleline(&mut b.increment).desired_width(80.0));
                        ui.end_row();
                        ui.label("Type");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut b.circular, false, "Linear");
                            ui.radio_value(&mut b.circular, true, "Circular");
                        });
                        ui.end_row();
                        if b.circular {
                            ui.label("Spacing (degrees)");
                            let hint = format!("{:.4}", 360.0 / b.count().max(1) as f64);
                            ui.add(egui::TextEdit::singleline(&mut b.angle).hint_text(hint).desired_width(80.0));
                            ui.end_row();
                            ui.label("Rotate copies");
                            ui.checkbox(&mut b.rotate, "");
                        } else {
                            ui.label("X spacing");
                            ui.add(egui::TextEdit::singleline(&mut b.dx).desired_width(80.0));
                            ui.end_row();
                            ui.label("Y spacing");
                            ui.add(egui::TextEdit::singleline(&mut b.dy).desired_width(80.0));
                        }
                        ui.end_row();
                    });
                }
            },
            Part::Buttons => {
                go |= main_button(ui, if win == Win::Special { "Paste" } else { "OK" }, can).clicked();
                if win == Win::Special && button(ui, "Paste Array...").clicked() {
                    b.win = Some(Win::Array);
                }
                cancel |= button(ui, "Cancel").clicked();
            }
            Part::Status => {
                if win == Win::Array && !can {
                    problem(ui, "Copies must be 1 to 500");
                }
            }
        });
        if shown.close || cancel {
            self.bpaste.win = None;
        }
        if go || shown.enter && can {
            self.bpaste_go(win);
        }
    }

    /// The dialog's Paste or OK: start the paste tool with these settings.
    fn bpaste_go(&mut self, win: Win) {
        let Some(clip) = self.board_clip() else { return };
        self.bpaste.win = None;
        match win {
            Win::Special => {
                let b = &self.bpaste;
                let mut opts = json!({"keep_nets": b.keep_nets, "keep_designators": b.keep_designators});
                if let (true, Some(l)) = (b.on_layer, self.layers.get(self.active_layer)) {
                    opts["layer"] = self.layer_arg(l.id);
                }
                self.bpaste.special = Some(opts);
                self.tool = Tool::Paste { clip };
            }
            Win::Array => {
                self.messages.push(if self.bpaste.circular { "Paste Array: click the centre of the circle" } else { "Paste Array: click where the first copy goes" }.into());
                self.tool = Tool::Array { clip, center: None };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DocKind, Shell};
    use coppercraft_model::{geom::pt, sch};
    use serde_json::json;

    fn designators(shell: &Shell) -> Vec<String> {
        shell.session.project.sheets[0].items.iter().filter_map(|i| match &i.kind { sch::Kind::Component(c) => Some(c.designator.clone()), _ => None }).collect()
    }

    #[test]
    fn pasted_parts_keep_their_designators_unless_the_preference_resets_them() {
        use super::super::tools::Tool;
        let mut shell = Shell::new(&egui::Context::default(), None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let id = shell.session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R7"})).unwrap()["id"].clone();
        let clip = shell.session.run("edit.copy", json!({"items": [{"in": "sheet", "sheet": 0, "id": id}]})).unwrap()["clipboard"].clone();
        let at = |shell: &Shell, i: usize| match &shell.session.project.sheets[0].items[i].kind { sch::Kind::Component(c) => c.placement.at, _ => unreachable!() };
        let step = super::super::viewcmds::sheet_step();
        let original = at(&shell, 0);
        assert!(!super::super::prefs::reset_designators(), "designators are kept on paste by default");
        // For each preference value the ghost shows what the click commits, and an off-grid click
        // lands the copy whole grid steps from the original, as the ghost draws it.
        for (reset, want) in [(false, "R7"), (true, "R?")] {
            super::super::prefs::set_reset_designators(reset).unwrap();
            shell.tool = Tool::Paste { clip: clip.clone() };
            shell.paste_ghost_sync();
            assert_eq!(shell.paste_ghost_designators(), [want], "reset {reset}");
            shell.paste_at(clip.clone(), pt(2_013 * 25_400, 1_007 * 25_400), 0, 0);
            let n = shell.session.project.sheets[0].items.len();
            assert_eq!(designators(&shell).last().map(String::as_str), Some(want), "reset {reset}");
            let moved = at(&shell, n - 1) - original;
            assert!(moved.x % step == 0 && moved.y % step == 0 && moved.x != 0, "reset {reset}: moved {moved:?} is not whole grid steps of {step}");
        }
        super::super::prefs::set_reset_designators(false).unwrap();
    }

    fn board_shell() -> Shell {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|doc| doc.kind == DocKind::Pcb).unwrap();
        s
    }

    /// #797: whatever a box takes, Copy takes and Paste gives back, vias and all.
    #[test]
    fn a_box_copies_and_pastes_every_kind_of_object() {
        use super::super::tools::{Click, Tool};
        let mut s = board_shell();
        for (cmd, mut v) in [
            ("pcb.place.via", json!({"at": ["10mm", "10mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"})),
            ("pcb.place.via", json!({"at": ["13mm", "10mm"], "diameter": "0.6mm", "hole": "0.3mm"})),
            ("pcb.place.line", json!({"layer": 0, "points": [["10mm", "10mm"], ["13mm", "10mm"]], "width": "0.25mm"})),
            ("pcb.place.footprint", json!({"part": "RES-0603", "at": ["11mm", "14mm"], "designator": "R1"})),
            ("pcb.place.pad", json!({"at": ["15mm", "10mm"], "size": ["1mm", "1mm"]})),
            ("pcb.place.arc", json!({"layer": 0, "centre": ["15mm", "13mm"], "radius": "1mm", "start": 0, "end": 90, "width": "0.25mm"})),
            ("pcb.place.text", json!({"at": ["7mm", "7mm"], "text": "A", "height": "1mm"})),
            ("pcb.place.fill", json!({"layer": 0, "a": ["7mm", "9mm"], "b": ["8mm", "10mm"]})),
            ("pcb.place.region", json!({"layer": 0, "points": [["7mm", "11mm"], ["8mm", "11mm"], ["8mm", "12mm"]]})),
            ("pcb.pour.add", json!({"layer": 1, "net": "GND", "points": [["6mm", "6mm"], ["17mm", "6mm"], ["17mm", "17mm"], ["6mm", "17mm"]]})),
        ] {
            v["board"] = json!(0);
            s.session.run(cmd, v).unwrap();
        }
        let kinds = |s: &Shell| {
            let b = &s.session.project.boards[0];
            let mut v: Vec<String> = b.items.iter().map(|i| format!("{:?}", i.kind).split(['(', ' ']).next().unwrap().to_string()).collect();
            v.extend(b.components.iter().map(|_| "part".into()));
            v.sort();
            v
        };
        let before = kinds(&s);
        assert_eq!(before.len(), 10);
        for (from, to) in [(pt(5_000_000, 5_000_000), pt(18_000_000, 18_000_000)), (pt(18_000_000, 18_000_000), pt(5_000_000, 5_000_000))] {
            s.drag_begin(from, 1_000);
            s.drag_end(to);
            assert_eq!(s.session.selection.len(), 10, "the box takes them all");
            s.dispatch("edit.copy");
            s.tool_click(pt(10_000_000, 10_000_000), Click::Left, 1_000);
            s.dispatch("edit.paste");
            assert!(matches!(s.tool, Tool::Paste { .. }));
            s.tool_click(pt(40_000_000, 40_000_000), Click::Left, 1_000);
            let mut twice = [before.clone(), before.clone()].concat();
            twice.sort();
            assert_eq!(kinds(&s), twice);
            assert!(s.session.project.boards[0].items.iter().any(|i| matches!(&i.kind, coppercraft_model::pcb::Kind::Via(v) if v.at == pt(40_000_000, 40_000_000))));
            s.dispatch("edit.undo");
        }
    }

    /// #797: a via is drawn on Multi-Layer, so a box takes it with its copper layers hidden.
    #[test]
    fn a_box_takes_a_via_that_shows_with_its_copper_layers_hidden() {
        use coppercraft_model::pcb::Layer;
        let mut s = board_shell();
        s.session.run("pcb.place.via", json!({"board": 0, "at": ["10mm", "10mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        let mut boxed = |hidden: fn(Layer) -> bool| {
            s.layers.iter_mut().for_each(|l| l.visible = !hidden(l.id));
            s.session.selection.clear();
            s.drag_begin(pt(5_000_000, 5_000_000), 1_000);
            s.drag_end(pt(18_000_000, 18_000_000));
            s.session.selection.len()
        };
        assert_eq!(boxed(|l| matches!(l, Layer::Copper(_))), 1);
        assert_eq!(boxed(|l| l == Layer::MultiLayer), 0, "a hidden via stays out");
    }

    /// #797: the reference and paste points go to pad and via centres and track ends under the
    /// pointer, off the grid as they are, and the marker is drawn there; elsewhere to the grid.
    #[test]
    fn copy_reference_and_paste_points_snap_to_objects() {
        use super::super::tools::{Click, Tool};
        let mut s = board_shell();
        let g = super::super::board_props::step();
        let (via, end, pad) = (pt(10_012_345, 10_023_456), pt(20_034_567, 10_045_678), pt(30 * g, 40 * g));
        s.session.run("pcb.place.via", json!({"board": 0, "at": [via.x, via.y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        s.session.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[end.x, end.y], [end.x + 5_000_000, end.y]], "width": "0.25mm"})).unwrap();
        s.session.run("pcb.place.pad", json!({"board": 0, "at": [pad.x, pad.y], "size": ["1mm", "1mm"]})).unwrap();
        // R1 is off the grid, so its copy would be nudged onto it unless the click was on an object.
        let part = s.session.run("pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": [40_011_111, 40_022_222], "designator": "R1"})).unwrap()["id"].clone();
        let off = pt(90_000, -80_000);
        for tool in [Tool::Reference { cut: false }, Tool::Array { clip: json!({}), center: None }, Tool::Paste { clip: json!({}) }] {
            s.tool = tool;
            for at in [via, end, pad] {
                assert_eq!(s.tool_point(at + off, 1_000), at, "{:?}", s.tool);
            }
            let free = s.tool_point(pt(50_034_567, 50_045_678), 1_000);
            assert!(free.x % g == 0 && free.y % g == 0);
        }
        s.session.run("edit.select", json!({"items": [{"in": "board", "board": 0, "id": part}]})).unwrap();
        s.tool = Tool::Select;
        s.dispatch("edit.copy");
        s.tool_click(via + off, Click::Left, 1_000);
        assert_eq!(super::super::sch_tools::paste::clip_at(s.keys.clip.as_ref().unwrap()), via);
        for at in [end, pad] {
            s.dispatch("edit.paste");
            s.tool_click(at + off, Click::Left, 1_000);
            let c = s.session.project.boards[0].components.iter().last().unwrap().placement.at;
            assert_eq!(c - at, pt(40_011_111, 40_022_222) - via, "the reference point lands on the object");
        }
    }
}
