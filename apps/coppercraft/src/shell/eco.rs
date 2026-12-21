//! Design > Update PCB Document: the Engineering Change Order dialog. It previews what
//! `pcb.update_from_schematic` would change on a copy of the project, lets the user validate
//! the list, then executes the real command (undoable as one step). Design > Update Schematics
//! in Project uses the same dialog the other way, with `sch.update_from_pcb`.

use super::{DocKind, Fit, Shell};
use coppercraft_engine::Session;
use coppercraft_model::pcb;
use egui::RichText;
use serde_json::json;

/// One line of the change list: action, object, detail.
type Change = (String, String, String);

#[derive(Default)]
pub struct Eco {
    pub open: bool,
    board: usize,
    /// Board to schematic (back annotation) rather than schematic to board.
    back: bool,
    changes: Vec<Change>,
    /// Why the update cannot run, in the engine's words.
    error: Option<String>,
    validated: bool,
    done: bool,
}

/// What running the update would change, found by running it on a copy of the project.
fn preview(s: &Session, board: usize, back: bool) -> Result<Vec<Change>, String> {
    let mut copy = Session::new(s.project.clone());
    copy.library = s.library.clone();
    if back {
        let r = copy.run("sch.update_from_pcb", json!({"board": board})).map_err(|e| e.to_string())?;
        let field = |c: &serde_json::Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
        return Ok(r["changes"].as_array().into_iter().flatten().map(|c| (field(c, "action"), field(c, "object"), field(c, "detail"))).collect());
    }
    copy.run("pcb.update_from_schematic", json!({"board": board})).map_err(|e| e.to_string())?;
    let (Some(old), Some(new)) = (s.project.boards.get(board), copy.project.boards.get(board)) else { return Ok(vec![]) };
    let mut out: Vec<Change> = vec![];
    for c in &new.components {
        if !old.components.iter().any(|o| o.designator == c.designator) {
            out.push(("Add Component".into(), c.designator.clone(), c.footprint.name.clone()));
        }
    }
    for c in &old.components {
        if !new.components.iter().any(|n| n.designator == c.designator) {
            out.push(("Remove Component".into(), c.designator.clone(), c.footprint.name.clone()));
        }
    }
    for n in &new.nets {
        if old.net(&n.name).is_none() {
            out.push(("Add Net".into(), n.name.clone(), String::new()));
        }
    }
    let pads = |b: &pcb::Board, c: &pcb::Component| -> Vec<(String, String)> {
        c.footprint.items.iter().filter_map(|i| match &i.kind {
            pcb::Kind::Pad(p) => Some((p.name.clone(), p.net.and_then(|n| b.net_name(n)).unwrap_or("No Net").to_string())),
            _ => None,
        }).collect()
    };
    for c in &new.components {
        let Some(o) = old.components.iter().find(|o| o.designator == c.designator) else { continue };
        let before = pads(old, o);
        for (pad, net) in pads(new, c) {
            match before.iter().find(|b| b.0 == pad) {
                Some((_, was)) if *was != net => out.push(("Change Pad Net".into(), format!("{}.{pad}", c.designator), format!("{was} to {net}"))),
                _ => {}
            }
        }
    }
    for (before, after, action) in [
        (old, new, "Remove Differential Pair"),
        (new, old, "Add Differential Pair"),
    ] {
        for pair in before.pairs.iter().filter(|pair| !after.pairs.contains(pair)) {
            out.push((action.into(), pair.name.clone(), format!("{} / {}", pair.positive, pair.negative)));
        }
    }
    for (before, after, action) in [
        (old, new, "Remove Net from Class"),
        (new, old, "Add Net to Class"),
    ] {
        for class in &before.classes {
            let other = after.classes.iter().find(|c| c.name == class.name);
            for net in class.nets.iter().filter(|net| other.is_none_or(|c| !c.nets.contains(net))) {
                out.push((action.into(), class.name.clone(), net.clone()));
            }
        }
    }
    for rule in &new.rules {
        let before = old.rules.iter().find(|r| r.name() == rule.name());
        if before != Some(rule) {
            let action = if before.is_some() { "Update Rule" } else { "Add Rule" };
            out.push((action.into(), rule.name().into(), rule.scope1().into()));
        }
    }
    for profile in &new.impedance {
        if !old.impedance.contains(profile) {
            out.push(("Add Impedance Profile".into(), profile.name.clone(), format!("{} Ω", profile.target)));
        }
    }
    let order = |a: &str| ["Remove Component", "Add Component", "Add Net", "Change Pad Net"].iter().position(|x| *x == a).unwrap_or(9);
    out.sort_by(|a, b| order(&a.0).cmp(&order(&b.0)).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    Ok(out)
}

impl Shell {
    /// Open the change order for `board`, filled with a fresh preview.
    pub(super) fn open_eco(&mut self, board: usize) {
        self.open_eco_dir(board, false);
    }

    /// The change order from the board back to the schematic.
    pub(super) fn open_eco_back(&mut self, board: usize) {
        self.open_eco_dir(board, true);
    }

    fn open_eco_dir(&mut self, board: usize, back: bool) {
        if self.session.project.boards.get(board).is_none() {
            self.messages.push("there is no PCB in this project yet: add one with File > New > PCB first".into());
            return;
        }
        let (changes, error) = match preview(&self.session, board, back) {
            Ok(c) => (c, None),
            Err(e) => (vec![], Some(e)),
        };
        self.eco = Eco { open: true, board, back, changes, error, validated: false, done: false };
    }

    /// Draw the dialog and act on its buttons.
    pub(super) fn eco_window(&mut self, ctx: &egui::Context) {
        if !self.eco.open {
            return;
        }
        let (mut open, mut validate, mut execute, mut close, mut annotate) = (true, false, false, false, false);
        let e = &self.eco;
        super::dialog::window(ctx, "Engineering Change Order", super::dialog::Size::Large).max_size(super::dialog::Size::Large.of(ctx)).id(egui::Id::unique("eco")).open(&mut open).fade_in(false).show(ctx, |ui| {
            // The buttons, the error line and its Annotate button sit in a bottom panel and the
            // table fills the central panel above them. Panels take exactly the space the window
            // gives, so the dialog keeps its size class whether it lists two changes or two
            // hundred (a table sized from available_height minus a guessed footer grew the
            // window a few points every frame until the screen edge stopped it). Panels in a
            // window still fill all it offers, so the window is also capped at its size class.
            egui::Panel::bottom("eco_foot").frame(egui::Frame::NONE).show(ui, |ui| {
                if let Some(err) = &e.error {
                    ui.colored_label(solidcraft_theme::Tokens::get().error, err);
                    if err.starts_with("annotate first") {
                        annotate = ui.button("Annotate").on_hover_text("Number the parts (Tools > Annotate), then refresh this list").clicked();
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let can = e.error.is_none() && !e.changes.is_empty() && !e.done;
                    validate = ui.add_enabled(can, egui::Button::new("Validate Changes")).clicked();
                    execute = ui.add_enabled(can, egui::Button::new("Execute Changes")).clicked();
                    close = ui.button("Close").clicked();
                    if e.done {
                        ui.label(if e.back { "Changes executed. The schematic now matches the board." } else { "Changes executed. New footprints are packed to the right of the board." });
                    }
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label(RichText::new("Modifications").strong());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("eco_grid").striped(true).num_columns(5).min_col_width(60.0).show(ui, |ui| {
                        for h in ["Action", "Affected Object", "Detail", "Check", "Done"] {
                            ui.label(RichText::new(h).strong());
                        }
                        ui.end_row();
                        for (action, object, detail) in &e.changes {
                            ui.label(action);
                            ui.label(object);
                            ui.label(detail);
                            let tick = |ui: &mut egui::Ui, on: bool| {
                                ui.label(if on { RichText::new("OK").color(solidcraft_theme::Tokens::get().form_success) } else { RichText::new("") })
                            };
                            tick(ui, e.validated || e.done);
                            tick(ui, e.done);
                            ui.end_row();
                        }
                    });
                    if e.changes.is_empty() && e.error.is_none() {
                        ui.label(if e.back { "The schematic already matches the PCB: nothing to change." } else { "The PCB already matches the schematic: nothing to change." });
                    }
                });
            });
        });
        if annotate {
            if self.engine("sch.tools.annotate", json!({})).is_some() {
                self.open_eco_dir(self.eco.board, self.eco.back);
            }
        }
        if validate {
            self.eco_validate();
        }
        if execute {
            self.eco_execute();
        }
        if close || !open {
            self.eco.open = false;
        }
    }

    pub(super) fn eco_validate(&mut self) {
        let board = self.eco.board;
        match preview(&self.session, board, self.eco.back) {
            Ok(c) => (self.eco.changes, self.eco.validated) = (c, true),
            Err(err) => self.eco.error = Some(err),
        }
    }

    pub(super) fn eco_execute(&mut self) {
        let board = self.eco.board;
        let id = if self.eco.back { "sch.update_from_pcb" } else { "pcb.update_from_schematic" };
        if self.engine(id, json!({"board": board})).is_some() {
            self.eco.done = true;
            if self.eco.back {
                return;
            }
            if let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Pcb && d.index == board) {
                self.active = i;
                self.docs[i].fit = Some(Fit::Objects);
            }
        }
    }
}
