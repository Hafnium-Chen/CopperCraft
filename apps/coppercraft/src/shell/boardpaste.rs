//! The board clipboard: Copy and Cut ask for a reference point (the point that lands under the
//! cursor when pasting), Paste Special (keep nets, keep designators, paste on the active layer)
//! and Paste Array (linear or circular). Each paste is one engine command.

use super::tools::{Click, Tool, len};
use super::{DocKind, Shell};
use crate::view;
use coppercraft_model::geom::{Coord, Point, pt};
use coppercraft_model::pcb;
use egui::{Color32, Stroke};
use serde_json::{Value, json};

/// Where a board paste clicked at grid point `at` goes so that its first part's origin is on the
/// grid too. A click on a pad or via (off the grid) keeps the reference point there.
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
    ghost: Option<(Value, bool, view::BoardGhost)>,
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

    /// Draw the board copy faintly where a click at `at` puts it.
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

    /// A paste click: Paste Special's options if it started the paste, else a plain paste. On a
    /// sheet the copy moves by whole grid steps (as the ghost shows), so its objects stay on the grid.
    pub(super) fn paste_at(&mut self, clip: Value, at: Point, sheet: usize, board: usize) {
        let keep = self.paste_keeps_designators(&clip);
        let at = if clip["kind"] == "sheet" { super::sch_tools::paste::grid_paste_point(&clip, at) } else { board_paste_point(&clip, at) };
        match self.bpaste.special.take() {
            Some(mut opts) => {
                opts["clipboard"] = clip;
                opts["at"] = json!([at.x, at.y]);
                opts["board"] = json!(board);
                self.engine_start("edit.paste_special", opts);
            }
            None if keep => {
                self.engine_start("edit.paste_special", json!({"clipboard": clip, "at": [at.x, at.y], "sheet": sheet, "keep_designators": true}));
            }
            None => {
                self.engine_start("edit.paste", json!({"clipboard": clip, "at": [at.x, at.y], "sheet": sheet, "board": board}));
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
        let (mut open, mut go) = (true, None);
        let b = &mut self.bpaste;
        let title = if win == Win::Special { "Paste Special" } else { "Paste Array" };
        super::dialog::window(ctx, title, super::dialog::Size::Small).id(egui::Id::unique("board_paste")).open(&mut open).show(ctx, |ui| match win {
            Win::Special => {
                ui.checkbox(&mut b.on_layer, format!("Paste on the current layer ({})", layer.map_or("none", |l| l.0)));
                ui.checkbox(&mut b.keep_nets, "Keep net names");
                ui.checkbox(&mut b.keep_designators, "Duplicate designators (keep R7 instead of R?)");
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Paste").clicked() {
                        go = Some(Win::Special);
                    }
                    if ui.button("Paste Array...").clicked() {
                        b.win = Some(Win::Array);
                    }
                });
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
                let n = b.count();
                if !(1..=500).contains(&n) {
                    ui.colored_label(Color32::LIGHT_RED, "Copies must be 1 to 500");
                }
                ui.separator();
                if ui.add_enabled((1..=500).contains(&n), egui::Button::new("OK")).clicked() {
                    go = Some(Win::Array);
                }
            }
        });
        if !open {
            self.bpaste.win = None;
        }
        if let Some(w) = go {
            self.bpaste_go(w);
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
                    opts["layer"] = super::areas::layer_arg(l.id);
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
}
