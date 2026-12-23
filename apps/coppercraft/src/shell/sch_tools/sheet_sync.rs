//! Design > Synchronize Sheet Entries and Ports: a modal that lists a sheet symbol's entries
//! beside its child sheet's ports, lets the user pick an update for each line that does not
//! match, and applies them as one undoable command (sch.design.sheet_sync.apply).

use super::super::Shell;
use coppercraft_engine::commands::sheet_sync::{Action, Row, Status, preview};
use coppercraft_model::{Project, sch};
use serde_json::json;

/// Which way the "all" buttons push the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Sheet symbol and child sheet both gain what they lack; entries take the ports' directions.
    Both,
    /// Only the symbol changes, to follow its sheet.
    SymbolFromSheet,
    /// Only the sheet changes, to follow its symbol.
    SheetFromSymbol,
}

pub struct Dialog {
    pub sheet: usize,
    pub id: u64,
    pub rows: Vec<Row>,
    /// The update chosen for each row.
    pub picks: Vec<Option<Action>>,
    pub way: Way,
    /// The session's project when the dialog opened: another project closes it, since its ids
    /// can name different objects.
    replacement: u64,
}

/// Every sheet symbol in the project that has a child sheet: (sheet, id, "Symbol on Sheet").
pub fn symbols(p: &Project) -> Vec<(usize, u64, String)> {
    let mut v = vec![];
    for (si, sh) in p.sheets.iter().enumerate() {
        for it in &sh.items {
            if let sch::Kind::SheetSymbol(ss) = &it.kind
                && coppercraft_connect::child_sheet(p, ss).is_some_and(|c| c != si)
            {
                v.push((si, it.id.0, format!("{} on {}", ss.name, sh.name)));
            }
        }
    }
    v
}

/// The updates offered for a row, with their labels.
pub fn choices(r: &Row) -> Vec<(&'static str, Action)> {
    let (e, p) = (r.entry.clone(), r.port.clone());
    // An entry marked off sheet must not make a port global (the engine refuses it).
    let local = r.entry_io != Some(sch::PortIo::OffSheet);
    let mut v = vec![];
    match (e, p) {
        (Some(entry), Some(port)) => {
            if r.status == Status::Matched {
                return v;
            }
            if entry != port {
                v.push(("Rename entry to port", Action::RenameEntry { entry: entry.clone(), port: port.clone() }));
                if r.shared.is_empty() {
                    v.push(("Rename port to entry", Action::RenamePort { entry: entry.clone(), port: port.clone() }));
                }
            }
            v.push(("Entry direction from port", Action::EntryIoFromPort { entry: entry.clone(), port: port.clone() }));
            if local {
                v.push(("Port direction from entry", Action::PortIoFromEntry { entry, port }));
            }
        }
        (Some(entry), None) => {
            // A port for an entry that another symbol (or a global port) also has would join their nets.
            if r.status == Status::EntryOnly && local && r.shared.is_empty() {
                v.push(("Add port to sheet", Action::AddPort { entry: entry.clone() }));
            }
            v.push(("Remove entry", Action::RemoveEntry { entry }));
        }
        (None, Some(port)) => {
            v.push(("Add entry to symbol", Action::AddEntry { port: port.clone() }));
            if r.shared.is_empty() {
                v.push(("Remove port", Action::RemovePort { port }));
            }
        }
        (None, None) => {}
    }
    v
}

/// The update picked for a row when the user chooses `way`: never a removal, and nothing for
/// matched or ambiguous rows.
pub fn default_pick(r: &Row, way: Way) -> Option<Action> {
    let (entry, port) = (r.entry.clone().unwrap_or_default(), r.port.clone().unwrap_or_default());
    let pick = match (r.status, way) {
        (Status::PortOnly, Way::Both | Way::SymbolFromSheet) => Some(Action::AddEntry { port }),
        (Status::EntryOnly, Way::Both | Way::SheetFromSymbol) => Some(Action::AddPort { entry }),
        (Status::IoMismatch, Way::Both | Way::SymbolFromSheet) => Some(Action::EntryIoFromPort { entry, port }),
        (Status::IoMismatch, Way::SheetFromSymbol) => Some(Action::PortIoFromEntry { entry, port }),
        _ => None,
    };
    // Only ever one of the updates the row offers, so a refused action is never picked for it.
    pick.filter(|a| choices(r).iter().any(|c| c.1 == *a))
}

fn io_text(io: Option<sch::PortIo>) -> &'static str {
    match io {
        None => "",
        Some(sch::PortIo::Unspecified) => "Unspecified",
        Some(sch::PortIo::Input) => "Input",
        Some(sch::PortIo::Output) => "Output",
        Some(sch::PortIo::Bidirectional) => "Bidirectional",
        Some(sch::PortIo::OffSheet) => "Off sheet",
    }
}

fn status_text(r: &Row) -> (String, egui::Color32) {
    match r.status {
        Status::Matched => ("Matched".into(), egui::Color32::from_rgb(90, 170, 100)),
        Status::IoMismatch => ("Direction differs".into(), egui::Color32::from_rgb(220, 160, 60)),
        Status::EntryOnly => ("No port".into(), egui::Color32::from_rgb(220, 160, 60)),
        Status::PortOnly => ("No entry".into(), egui::Color32::from_rgb(220, 160, 60)),
        Status::Ambiguous => (format!("Ambiguous: {}", r.note), egui::Color32::from_rgb(220, 90, 80)),
    }
}

impl Dialog {
    fn load(p: &Project, sheet: usize, id: u64, way: Way, replacement: u64) -> Result<Self, String> {
        let (_, rows) = preview(p, sheet, id).map_err(|e| e.to_string())?;
        let picks = rows.iter().map(|r| default_pick(r, way)).collect();
        Ok(Self { sheet, id, rows, picks, way, replacement })
    }

    pub fn actions(&self) -> Vec<Action> {
        self.picks.iter().flatten().cloned().collect()
    }
}

impl Shell {
    /// Open the dialog for symbol `id` on `sheet`, or for the selected (or only) symbol on the
    /// active sheet, or for the first symbol in the project.
    pub(in crate::shell) fn sheet_sync_open(&mut self, at: Option<(usize, u64)>) {
        let all = symbols(&self.session.project);
        let pick = at.or_else(|| {
            let sheet = self.sheet_index()?;
            let here: Vec<_> = all.iter().filter(|s| s.0 == sheet).collect();
            here.iter().find(|s| self.session.selection.contains(&coppercraft_engine::Sel::Sheet { sheet, id: s.1 })).or(if here.len() == 1 { here.first() } else { None }).map(|s| (s.0, s.1))
        }).or_else(|| all.first().map(|s| (s.0, s.1)));
        let Some((sheet, id)) = pick else {
            self.messages.push("Synchronize Sheet Entries and Ports: no sheet symbol has a sheet yet (place one, or Create Sheet From Sheet Symbol)".into());
            return;
        };
        match Dialog::load(&self.session.project, sheet, id, Way::Both, self.session.project_replacement()) {
            Ok(d) => self.st.sheet_sync = Some(d),
            Err(e) => self.messages.push(format!("Synchronize Sheet Entries and Ports: {e}")),
        }
    }

    pub(in crate::shell) fn sheet_sync_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.st.sheet_sync.take() else { return };
        // Another project: its ids can name other objects, so the preview is dropped.
        if d.replacement != self.session.project_replacement() {
            return;
        }
        // Undo, redo or any other edit since the rows were read: read them again (cheap, one sheet).
        match preview(&self.session.project, d.sheet, d.id) {
            Ok((_, rows)) if rows != d.rows => d = Dialog::load(&self.session.project, d.sheet, d.id, d.way, d.replacement).unwrap_or(d),
            Ok(_) => {}
            Err(e) => {
                self.messages.push(format!("Synchronize Sheet Entries and Ports: {e}"));
                return;
            }
        }
        let all = symbols(&self.session.project);
        let mut switch_to = None;
        let mut apply = false;
        let mut close = false;
        let mut open = true;
        // Esc closes, unless it is closing a drop-down. Read before the drop-down handles it.
        let esc = !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        use crate::shell::dialog::{window, Size};
        window(ctx, "Synchronize Sheet Entries and Ports", Size::Large).max_size(Size::Large.of(ctx)).id(egui::Id::unique("sheet_sync_window")).open(&mut open).show(ctx, |ui| {
            // The buttons sit in a bottom panel and the rows fill the rest, as in the ECO.
            egui::Panel::bottom("sheet_sync_foot").frame(egui::Frame::NONE).show(ui, |ui| {
                ui.separator();
                let n = d.actions().len();
                ui.horizontal(|ui| {
                    close = ui.button("Close").clicked();
                    apply = ui.add_enabled(n > 0, egui::Button::new(format!("Apply {n} update{}", if n == 1 { "" } else { "s" }))).clicked();
                    ui.weak("Renames and direction changes keep the wiring. One undo reverts the lot.");
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Sheet symbol");
                    let current = all.iter().find(|s| s.0 == d.sheet && s.1 == d.id).map_or(String::new(), |s| s.2.clone());
                    egui::ComboBox::from_id_salt("sheet_sync_symbol").selected_text(current).width(280.0).show_ui(ui, |ui| {
                        for s in &all {
                            if ui.selectable_label(s.0 == d.sheet && s.1 == d.id, &s.2).clicked() {
                                switch_to = Some((s.0, s.1));
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Update");
                    let before = d.way;
                    ui.radio_value(&mut d.way, Way::Both, "Both ways");
                    ui.radio_value(&mut d.way, Way::SymbolFromSheet, "Sheet symbol from sheet");
                    ui.radio_value(&mut d.way, Way::SheetFromSymbol, "Sheet from sheet symbol");
                    if before != d.way {
                        d.picks = d.rows.iter().map(|r| default_pick(r, d.way)).collect();
                    }
                });
                ui.separator();
                if d.rows.is_empty() {
                    ui.label("The symbol has no entries and its sheet has no ports.");
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("sheet_sync_rows").num_columns(6).striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                        for h in ["Sheet entry", "Direction", "Port", "Direction", "Status", "Update"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for (k, r) in d.rows.iter().enumerate() {
                            ui.monospace(r.entry.as_deref().unwrap_or("-"));
                            ui.label(io_text(r.entry_io));
                            ui.monospace(match (&r.port, r.ports) {
                                (Some(n), c) if c > 1 => format!("{n} (x{c})"),
                                (Some(n), _) => n.clone(),
                                (None, _) => "-".into(),
                            });
                            ui.label(io_text(r.port_io));
                            let (text, colour) = status_text(r);
                            let status = ui.colored_label(colour, text);
                            if !r.shared.is_empty() {
                                status.on_hover_text(format!("Also used by {}: the port keeps its name", r.shared.join(", ")));
                            }
                            let options = choices(r);
                            if options.is_empty() {
                                ui.weak("Nothing to do");
                            } else {
                                let shown = options.iter().find(|o| Some(&o.1) == d.picks[k].as_ref()).map_or("No change", |o| o.0);
                                egui::ComboBox::from_id_salt(("sheet_sync_pick", k)).selected_text(shown).width(190.0).show_ui(ui, |ui| {
                                    if ui.selectable_label(d.picks[k].is_none(), "No change").clicked() {
                                        d.picks[k] = None;
                                    }
                                    for (label, action) in options {
                                        let on = d.picks[k].as_ref() == Some(&action);
                                        if ui.selectable_label(on, label).clicked() {
                                            d.picks[k] = Some(action);
                                        }
                                    }
                                });
                            }
                            ui.end_row();
                        }
                    });
                });
            });
        });
        if close || !open || esc {
            return;
        }
        if let Some((sheet, id)) = switch_to {
            match Dialog::load(&self.session.project, sheet, id, d.way, d.replacement) {
                Ok(n) => d = n,
                Err(e) => self.messages.push(format!("Synchronize Sheet Entries and Ports: {e}")),
            }
        }
        if apply {
            let actions = serde_json::to_value(d.actions()).unwrap_or_default();
            // A refusal is reported by engine() and changes nothing; the rows reload either way.
            self.engine("sch.design.sheet_sync.apply", json!({"sheet": d.sheet, "id": d.id, "actions": actions}));
        }
        self.st.sheet_sync = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Main has a symbol for Child; the entry CLK has no port and the port EN has no entry.
    fn shell() -> (Shell, u64) {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.session.run("sch.sheet.add", json!({"name": "Child"})).unwrap();
        let child = s.session.project.sheets.len() - 1;
        let id = s.session.run("sch.place.sheet_symbol", json!({"sheet": 0, "at": ["3000mil", "3000mil"], "child_sheet": "Child"})).unwrap()["id"].as_u64().unwrap();
        s.session.run("sch.place.port", json!({"sheet": child, "at": ["500mil", "2500mil"], "name": "EN", "io": "output"})).unwrap();
        s.session.run("sch.place.sheet_entry", json!({"sheet": 0, "id": id, "name": "CLK", "side": "left", "offset": "400mil", "io": "input"})).unwrap();
        (s, id)
    }

    #[test]
    fn the_design_menu_opens_the_preview_and_apply_is_one_undo() {
        let (mut s, id) = shell();
        s.dispatch("sch.design.synchronize_sheet_entries_and_ports");
        let d = s.st.sheet_sync.as_ref().expect("the menu opens the dialog");
        assert_eq!((d.sheet, d.id), (0, id));
        assert_eq!(d.rows.len(), 2);
        // Both ways by default: add the port for CLK and the entry for EN.
        assert_eq!(d.actions(), vec![Action::AddPort { entry: "CLK".into() }, Action::AddEntry { port: "EN".into() }]);
        let before = s.session.project.clone();
        let actions = serde_json::to_value(d.actions()).unwrap();
        s.engine("sch.design.sheet_sync.apply", json!({"sheet": 0, "id": id, "actions": actions})).unwrap();
        let (_, rows) = preview(&s.session.project, 0, id).unwrap();
        assert!(rows.iter().all(|r| r.status == Status::Matched), "{rows:?}");
        s.session.undo();
        assert_eq!(s.session.project, before);
    }

    #[test]
    fn one_way_picks_only_change_that_side() {
        let (s, id) = shell();
        let d = Dialog::load(&s.session.project, 0, id, Way::SymbolFromSheet, 0).unwrap();
        assert_eq!(d.actions(), vec![Action::AddEntry { port: "EN".into() }]);
        let d = Dialog::load(&s.session.project, 0, id, Way::SheetFromSymbol, 0).unwrap();
        assert_eq!(d.actions(), vec![Action::AddPort { entry: "CLK".into() }]);
    }

    #[test]
    fn defaults_only_pick_offered_updates() {
        let row = |status, entry_io, port: Option<&str>, shared: Vec<String>| Row { entry: Some("A".into()), entry_io: Some(entry_io), port: port.map(Into::into), port_io: port.map(|_| sch::PortIo::Input), ports: port.map_or(0, |_| 1), status, note: String::new(), shared };
        // An entry marked off sheet never gives a port its direction, nor a new port.
        assert_eq!(default_pick(&row(Status::IoMismatch, sch::PortIo::OffSheet, Some("A"), vec![]), Way::SheetFromSymbol), None);
        assert_eq!(default_pick(&row(Status::EntryOnly, sch::PortIo::OffSheet, None, vec![]), Way::Both), None);
        // Nor does an entry that another symbol also has (the new port would join their nets).
        assert_eq!(default_pick(&row(Status::EntryOnly, sch::PortIo::Input, None, vec!["Child on Main".into()]), Way::Both), None);
        assert_eq!(default_pick(&row(Status::EntryOnly, sch::PortIo::Input, None, vec![]), Way::Both), Some(Action::AddPort { entry: "A".into() }));
    }

    #[test]
    fn ambiguous_rows_start_unchosen() {
        let (mut s, id) = shell();
        let child = s.session.project.sheets.len() - 1;
        s.session.run("sch.place.port", json!({"sheet": child, "at": ["500mil", "2000mil"], "name": "clk", "io": "input"})).unwrap();
        let d = Dialog::load(&s.session.project, 0, id, Way::Both, 0).unwrap();
        let k = d.rows.iter().position(|r| r.entry.as_deref() == Some("CLK")).unwrap();
        assert_eq!(d.rows[k].status, Status::Ambiguous);
        assert_eq!(d.picks[k], None);
        assert!(choices(&d.rows[k]).iter().any(|c| matches!(c.1, Action::RenamePort { .. })));
    }

    #[test]
    fn replacing_the_project_closes_the_preview() {
        let (mut s, _) = shell();
        s.dispatch("sch.design.synchronize_sheet_entries_and_ports");
        assert!(s.st.sheet_sync.is_some());
        // A fresh session can carry the same replacement count, so the shell clears it itself.
        let mut fresh = coppercraft_engine::Session::default();
        fresh.project = s.session.project.clone();
        s.replace_project_session(fresh);
        assert!(s.st.sheet_sync.is_none());
    }
}
