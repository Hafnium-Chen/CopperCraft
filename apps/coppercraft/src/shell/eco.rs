//! Design > Update PCB Document: the Engineering Change Order dialog. It previews what
//! `pcb.update_from_schematic` would change on a copy of the project, lets the user validate
//! the list, then executes the real command (undoable as one step). Design > Update Schematics
//! in Project uses the same dialog the other way, with `sch.update_from_pcb`, and so do the
//! commands that update placed parts from a library (update_symbols.rs).

use super::update_symbols::{self, LibraryUpdate};
use super::{DocKind, Fit, Shell};
use coppercraft_engine::Session;
use coppercraft_model::pcb;
use egui::RichText;
use serde_json::json;

/// One line of the change list: action, object, detail.
pub(super) type Change = (String, String, String);

#[derive(Default)]
pub struct Eco {
    pub open: bool,
    board: usize,
    /// Board to schematic (back annotation) rather than schematic to board.
    back: bool,
    /// Placed parts from their library, not schematic to board or back.
    pub(super) library: Option<LibraryUpdate>,
    pub(super) changes: Vec<Change>,
    /// The command's warnings, and the parts it leaves off the board.
    notes: Vec<String>,
    /// Why the update cannot run, in the engine's words.
    error: Option<String>,
    validated: bool,
    pub(super) done: bool,
}

#[derive(Default)]
struct Preview {
    changes: Vec<Change>,
    notes: Vec<String>,
}

/// The command's `warnings`, and the parts it cannot put on the board.
fn notes(r: &serde_json::Value) -> Vec<String> {
    let list = |k: &str| r[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>();
    let mut out = list("warnings");
    let none = list("no_footprint");
    if !none.is_empty() {
        out.push(format!("No footprint, so not added to the board: {}. To choose one: {}", none.join(", "), r["no_footprint_fix"].as_str().unwrap_or("Tools > Footprint Manager")));
    }
    out
}

/// Name, parameter and footprint changes to the parts that stay on the board.
fn component_changes(old: &pcb::Board, new: &pcb::Board) -> Vec<Change> {
    // Pad nets are listed on their own, and so is the name the silkscreen shows.
    let shape = |c: &pcb::Component| {
        let mut f = c.footprint.clone();
        for item in &mut f.items {
            item.net = None;
            if let pcb::Kind::Pad(p) = &mut item.kind {
                p.net = None;
            }
            if let pcb::Kind::Text(t) = &mut item.kind
                && t.text == c.designator
            {
                t.text.clear();
            }
        }
        f
    };
    let mut out = vec![];
    for c in &new.components {
        let Some(o) = old.components.iter().find(|o| o.id == c.id) else { continue };
        if o.designator != c.designator {
            out.push(("Change Designator".into(), o.designator.clone(), format!("{} to {}", o.designator, c.designator)));
        }
        let (mut internal, mut listed) = (false, false);
        for p in &c.params {
            let was = o.params.iter().find(|q| q.name.eq_ignore_ascii_case(&p.name)).map(|q| q.value.as_str());
            if was == Some(p.value.as_str()) {
                continue;
            }
            if p.name.starts_with('_') {
                internal = true;
                continue;
            }
            listed = true;
            let shown = |v: &str| if v.is_empty() { "(empty)".to_string() } else { v.to_string() };
            out.push(("Change Parameter".into(), format!("{}.{}", c.designator, p.name), format!("{} to {}", was.map_or("(none)".into(), shown), shown(&p.value))));
        }
        // Execute must stay possible when nothing with a name to show changed.
        if internal && !listed {
            out.push(("Change Parameter".into(), c.designator.clone(), "internal data".into()));
        }
        if shape(o) != shape(c) {
            let (was, now) = (&o.footprint.name, &c.footprint.name);
            let detail = if was == now { format!("{now}: pads or artwork") } else { format!("{was} to {now}") };
            out.push(("Change Footprint".into(), c.designator.clone(), detail));
        }
    }
    out
}

impl Eco {
    /// Whether the Validate and Execute buttons are live.
    fn can_execute(&self) -> bool {
        self.error.is_none() && !self.changes.is_empty() && !self.done && self.library.as_ref().is_none_or(LibraryUpdate::ready)
    }

    /// What to say when the changes have been made.
    fn done_text(&self) -> &'static str {
        match (&self.library, self.back) {
            (Some(_), _) => "Changes executed. One Undo takes them all back.",
            (None, true) => "Changes executed. The schematic now matches the board.",
            (None, false) => "Changes executed. New footprints are packed to the right of the board.",
        }
    }

    /// The table of changes, with a tick for each part when it updates parts from a library.
    fn table(&mut self, ui: &mut egui::Ui) {
        let ticks = self.library.is_some();
        egui::Grid::new("eco_grid").striped(true).num_columns(5 + usize::from(ticks)).min_col_width(60.0).show(ui, |ui| {
            for h in ["Enable", "Action", "Affected Object", "Detail", "Check", "Done"].iter().skip(usize::from(!ticks)) {
                ui.label(RichText::new(*h).strong());
            }
            ui.end_row();
            for (i, (action, object, detail)) in self.changes.iter().enumerate() {
                if let Some(l) = &mut self.library {
                    // One tick for a part, on its first line: its changes go together.
                    if i == 0 || l.of[i] != l.of[i - 1] {
                        ui.add_enabled(!self.done, egui::Checkbox::without_text(&mut l.targets[l.of[i]].on)).on_hover_text("Untick to leave this part as it is");
                    } else {
                        ui.label("");
                    }
                }
                let on = self.library.as_ref().is_none_or(|l| l.targets[l.of[i]].on);
                for text in [action, object, detail] {
                    ui.add_enabled(on, egui::Label::new(text));
                }
                for ok in [self.validated || self.done, self.done] {
                    ui.label(if ok && on { RichText::new("OK").color(solidcraft_theme::Tokens::get().form_success) } else { RichText::new("") });
                }
                ui.end_row();
            }
        });
    }
}

/// What running the update would change, found by running it on a copy of the project.
fn preview(s: &Session, board: usize, back: bool) -> Result<Preview, String> {
    let mut copy = coppercraft_engine::session_with(s.project.clone());
    copy.library = s.library.clone();
    if back {
        let r = copy.run("sch.update_from_pcb", json!({"board": board})).map_err(|e| e.to_string())?;
        let field = |c: &serde_json::Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
        let changes = r["changes"].as_array().into_iter().flatten().map(|c| (field(c, "action"), field(c, "object"), field(c, "detail"))).collect();
        return Ok(Preview { changes, notes: notes(&r) });
    }
    let r = copy.run("pcb.update_from_schematic", json!({"board": board})).map_err(|e| e.to_string())?;
    let (Some(old), Some(new)) = (s.project.boards.get(board), copy.project.boards.get(board)) else { return Ok(Preview::default()) };
    let mut out = component_changes(old, new);
    for c in &new.components {
        if !old.components.iter().any(|o| o.id == c.id) {
            out.push(("Add Component".into(), c.designator.clone(), c.footprint.name.clone()));
        }
    }
    for c in &old.components {
        if !new.components.iter().any(|n| n.id == c.id) {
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
        let Some(o) = old.components.iter().find(|o| o.id == c.id) else { continue };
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
    Ok(Preview { changes: out, notes: notes(&r) })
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
        self.eco_preview(board, back, move |shell, found| {
            let (Preview { changes, notes }, error) = match found {
                Ok(p) => (p, None),
                Err(e) => (Preview::default(), Some(e)),
            };
            shell.eco = Eco { open: true, board, back, changes, notes, error, ..Eco::default() };
        });
    }

    /// Work out what the update would change, off the window's thread: it is the whole update, on a copy.
    fn eco_preview(&mut self, board: usize, back: bool, then: impl FnOnce(&mut Shell, Result<Preview, String>) + 'static) {
        let session = self.session.clone();
        self.run_job("Comparing Schematic and Board", true, move |worker| worker.watch(|| preview(&session, board, back)), move |shell, found| then(shell, found.and_then(|p| p)));
    }

    /// The change order for placed parts and their library, from `update_symbols::preview`.
    pub(super) fn eco_show_library(&mut self, found: update_symbols::Found) {
        self.eco = match found {
            Ok((changes, notes, library)) => Eco { open: true, library: Some(library), changes, notes, ..Eco::default() },
            Err(e) => Eco { open: true, error: Some(e), ..Eco::default() },
        };
    }

    /// Draw the dialog and act on its buttons.
    pub(super) fn eco_window(&mut self, ctx: &egui::Context) {
        // Another project was opened behind the list of this one.
        self.eco.open &= self.eco.library.as_ref().is_none_or(|l| l.project_replacement == self.session.project_replacement());
        if !self.eco.open {
            return;
        }
        let (mut open, mut validate, mut execute, mut close, mut annotate) = (true, false, false, false, false);
        let e = &mut self.eco;
        super::dialog::window(ctx, "Engineering Change Order", super::dialog::Size::Large).with(|w| w.max_size(super::dialog::Size::Large.of(ctx)).fade_in(false)).id(egui::Id::unique("eco")).open(&mut open).show(ctx, |ui| {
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
                let wiring = e.library.as_ref().filter(|_| !e.done).map(|l| l.wiring().join(", ")).unwrap_or_default();
                if let Some(l) = e.library.as_mut().filter(|_| !wiring.is_empty()) {
                    ui.colored_label(solidcraft_theme::Tokens::get().error, format!("Pins move, go or swap on {wiring}. Wires stay where they are and may no longer connect."));
                    ui.checkbox(&mut l.allow, "Change these pins anyway");
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let can = e.can_execute();
                    validate = ui.add_enabled(can, egui::Button::new("Validate Changes")).clicked();
                    execute = ui.add_enabled(can, egui::Button::new("Execute Changes")).clicked();
                    close = ui.button("Close").clicked();
                    if e.done {
                        ui.label(e.done_text());
                    }
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                ui.label(RichText::new("Modifications").strong());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    e.table(ui);
                    if e.changes.is_empty() && e.error.is_none() {
                        ui.label(if e.library.is_some() { "The placed parts already match the library: nothing to change." } else if e.back { "The schematic already matches the PCB: nothing to change." } else { "The PCB already matches the schematic: nothing to change." });
                    }
                    if !e.notes.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new("Warnings").strong());
                        for note in &e.notes {
                            ui.add(egui::Label::new(note).wrap());
                        }
                    }
                });
            });
        });
        if annotate {
            self.engine_job("sch.tools.annotate", json!({}), |shell, done| {
                if done.is_some() {
                    shell.open_eco_dir(shell.eco.board, shell.eco.back);
                }
            });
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
        if let Some(library) = &self.eco.library {
            return self.eco_validate_library(library.job.clone(), |_| {});
        }
        self.eco_preview(self.eco.board, self.eco.back, |shell, found| match found {
            Ok(p) => (shell.eco.changes, shell.eco.notes, shell.eco.validated) = (p.changes, p.notes, true),
            Err(err) => shell.eco.error = Some(err),
        });
    }

    /// Make the library list again, keeping what is ticked.
    fn eco_validate_library(&mut self, job: update_symbols::Job, then: impl FnOnce(&mut Shell) + 'static) {
        self.usym_preview(job, |shell, found| {
            match found {
                Ok((changes, notes, mut library)) => {
                    if let Some(old) = &shell.eco.library {
                        library.keep(old);
                    }
                    shell.eco = Eco { open: true, library: Some(library), changes, notes, validated: true, ..Eco::default() };
                }
                Err(err) => shell.eco.error = Some(err),
            }
            then(shell);
        });
    }

    pub(super) fn eco_execute(&mut self) {
        // A scripted run can only do what a click could.
        if !self.eco.can_execute() {
            return;
        }
        if self.eco.library.is_some() {
            return self.eco_execute_library();
        }
        let board = self.eco.board;
        let id = if self.eco.back { "sch.update_from_pcb" } else { "pcb.update_from_schematic" };
        let mut params = json!({"board": board});
        if !self.eco.back {
            // New parts wait beside the board with their origins on the grid in use.
            params["grid"] = json!(super::prefs::board_grid());
        }
        self.engine_job(id, params, move |shell, done| {
            if done.is_none() {
                return;
            }
            shell.eco.done = true;
            if shell.eco.back {
                return;
            }
            if let Some(i) = shell.docs.iter().position(|d| d.kind == DocKind::Pcb && d.index == board) {
                shell.active = i;
                shell.docs[i].fit = Some(Fit::Objects);
            }
        });
    }

    /// Execute exactly what the list shows: when the design or the library has moved on since it
    /// was made, show the new list instead and wait for another Execute Changes.
    fn eco_execute_library(&mut self) {
        let Some(job) = self.eco.library.as_ref().map(|l| l.job.clone()) else { return };
        let shown = self.eco.changes.clone();
        self.eco_validate_library(job, move |shell| {
            if shell.eco.changes != shown {
                shell.eco.notes.insert(0, "The design or the library changed after this list was made, so nothing was executed. This is the new list: check it, then execute it.".into());
                return;
            }
            if !shell.eco.can_execute() {
                return;
            }
            if let Some(library) = shell.eco.library.take() {
                shell.usym_execute(&library, |shell, done| {
                    shell.eco.done = done;
                    if !done {
                        shell.eco.error = shell.messages.last().cloned();
                    }
                });
                shell.eco.library = Some(library);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10k resistor on a sheet and, updated from it, on a board.
    fn placed() -> Session {
        let mut s = coppercraft_engine::session();
        // A symbol with no footprint, for the parts the board never gets.
        let mut tie = s.library.get("RES-0603").unwrap().clone();
        (tie.id, tie.footprint, tie.mpn) = ("NET-TIE".into(), Default::default(), String::new());
        s.library.add([tie]);
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R1", "value": "10k", "mpn": "OLD-MPN"})).unwrap();
        s.run("pcb.board.add", json!({"name": "PCB1"})).unwrap();
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        s
    }

    /// Change one parameter on the sheet, check the change order lists it, execute, read the BOM.
    fn follows(name: &str, was: &str, now: &str, column: &str) {
        let mut s = placed();
        s.run("sch.set_param", json!({"designator": "R1", "name": name, "value": now})).unwrap();
        let p = preview(&s, 0, false).unwrap();
        assert_eq!(p.changes, vec![("Change Parameter".to_string(), format!("R1.{name}"), format!("{was} to {now}"))]);
        assert!(Eco { changes: p.changes, ..Eco::default() }.can_execute(), "the Execute button is live");
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let bom = s.run("reports.bill_of_materials", json!({"columns": [column]})).unwrap();
        assert_eq!(bom["rows"][0][0], now, "{bom}");
        assert!(preview(&s, 0, false).unwrap().changes.is_empty());
    }

    #[test]
    fn a_changed_value_is_listed_and_reaches_the_bom() {
        follows("Value", "10k", "47k", "Comment");
    }

    #[test]
    fn a_changed_mpn_is_listed_and_reaches_the_bom() {
        follows("MPN", "OLD-MPN", "NEW-MPN", "MPN");
    }

    #[test]
    fn a_board_that_matches_lists_nothing() {
        let p = preview(&placed(), 0, false).unwrap();
        assert!(p.changes.is_empty() && p.notes.is_empty(), "{:?} {:?}", p.changes, p.notes);
    }

    #[test]
    fn a_renamed_part_is_listed_as_renamed_not_removed_and_added() {
        let mut s = placed();
        s.run("sch.set_param", json!({"designator": "R1", "name": "Designator", "value": "R7"})).unwrap();
        let changes = preview(&s, 0, false).unwrap().changes;
        assert!(changes.contains(&("Change Designator".into(), "R1".into(), "R1 to R7".into())), "{changes:?}");
        assert!(!changes.iter().any(|c| ["Add Component", "Remove Component", "Change Footprint", "Change Parameter"].contains(&c.0.as_str())), "{changes:?}");
    }

    #[test]
    fn a_footprint_the_update_changes_is_listed() {
        let s = placed();
        let old = &s.project.boards[0];
        let mut new = old.clone();
        new.components[0].footprint.items.pop();
        let lines = component_changes(old, &new);
        assert_eq!(lines.iter().map(|l| (l.0.as_str(), l.1.as_str())).collect::<Vec<_>>(), [("Change Footprint", "R1")]);
    }

    #[test]
    fn a_part_with_no_footprint_is_said_even_with_nothing_to_change() {
        let mut s = placed();
        s.run("sch.place.part", json!({"sheet": 0, "part": "NET-TIE", "at": ["3000mil", "1000mil"], "designator": "NT1"})).unwrap();
        let p = preview(&s, 0, false).unwrap();
        assert!(p.notes.iter().any(|n| n.contains("NT1")), "{:?}", p.notes);
    }

    #[test]
    fn an_edited_copy_chosen_as_footprint_lists_what_the_update_does() {
        let mut s = placed();
        let mut edited = s.library.get("RES-0603").unwrap().clone();
        edited.id = "RES-0603-EDIT".into();
        for item in &mut edited.footprint.items {
            if let pcb::Kind::Pad(p) = &mut item.kind {
                p.size.x += 100_000;
            }
        }
        s.library.add([edited]);
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["3000mil", "1000mil"], "designator": "R2"})).unwrap();
        s.run("sch.tools.footprint_manager.set", json!({"designators": ["R1", "R2"], "footprint": "RES-0603-EDIT"})).unwrap();
        let p = preview(&s, 0, false).unwrap();
        let before = s.project.boards[0].clone();
        s.run("pcb.update_from_schematic", json!({"board": 0})).unwrap();
        let did = component_changes(&before, &s.project.boards[0]);
        let listed: Vec<Change> = p.changes.iter().filter(|c| c.0.starts_with("Change P") || c.0 == "Change Footprint").filter(|c| c.0 != "Change Pad Net").cloned().collect();
        assert_eq!(listed, did);
        assert!(p.changes.iter().any(|c| c.0 == "Add Component" && c.1 == "R2"), "{:?}", p.changes);
        println!("changes {:?}\nnotes {:?}", p.changes, p.notes);
    }
}
