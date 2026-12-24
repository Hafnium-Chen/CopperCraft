//! Choose Footprint: pick a footprint from the library for the part open in the editor
//! (part.footprint.use) or for a placed component (sch.tools.footprint_manager.set). Pins and pads
//! are compared before OK.

use super::dialog::{Part, Popup, Size, button, main_button};
use super::Shell;
use coppercraft_engine::commands::choosefp::{mismatch_text, pairing};
use coppercraft_model::pcb;
use coppercraft_parts::Trust;
use serde_json::json;

/// Rows drawn at most; the search narrows a longer list.
const ROWS: usize = 200;

#[derive(Debug, PartialEq)]
pub enum Target {
    /// A part open in the symbol and footprint editor.
    Part(String),
    /// A placed component, by designator.
    Component(String),
    /// A part on this board, by designator.
    Placed(usize, String),
}

struct Row {
    part: String,
    name: String,
    pads: usize,
    trust: &'static str,
    /// What the search looks in, lower case.
    text: String,
}

pub struct Chooser {
    target: Target,
    search: String,
    sel: Option<String>,
    rows: Vec<Row>,
    /// Set by the `fpc:ok` screenshot hook: press OK on the next frame.
    ok: bool,
}

fn trust_name(t: Trust) -> &'static str {
    match t {
        Trust::Verified => "Verified",
        Trust::ReferenceChecked => "Reference-checked",
        Trust::Unverified => "Unverified",
    }
}

fn pads(f: &pcb::Footprint) -> impl Iterator<Item = &pcb::Pad> {
    f.items.iter().filter_map(|i| if let pcb::Kind::Pad(p) = &i.kind { Some(p) } else { None })
}

fn mismatch_text_of(pins: &[String], fp: &pcb::Footprint) -> Option<String> {
    let (no_pad, no_pin) = pairing(pins.iter().map(String::as_str), fp);
    mismatch_text(&no_pad, &no_pin)
}

impl Shell {
    #[cfg(test)]
    pub(super) fn fp_choose_target(&self) -> Option<&Target> {
        self.align.footprint.as_ref().map(|c| &c.target)
    }

    pub(super) fn choose_footprint(&mut self, target: Target) {
        // One row for each distinct footprint: many parts share one.
        let mut seen: Vec<(&str, Vec<pcb::Pad>)> = vec![];
        let mut rows = vec![];
        for p in &self.session.library.parts {
            if p.symbol_only() {
                continue;
            }
            let land: Vec<pcb::Pad> = pads(&p.footprint).cloned().collect();
            if seen.iter().any(|(n, l)| *n == p.footprint.name && *l == land) {
                continue;
            }
            let package = coppercraft_model::param(&p.params, "Package").unwrap_or_default();
            rows.push(Row {
                part: p.id.clone(),
                name: p.footprint.name.clone(),
                pads: land.len(),
                trust: trust_name(p.trust()),
                text: format!("{} {} {package} {}", p.footprint.name, p.id, p.description).to_lowercase(),
            });
            seen.push((&p.footprint.name, land));
        }
        rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.align.footprint = Some(Chooser { target, search: String::new(), sel: None, rows, ok: false });
    }

    fn placed(&self, board: usize, d: &str) -> Option<&pcb::Component> {
        self.session.project.boards.get(board)?.components.iter().map(|c| &**c).find(|c| c.designator == d)
    }

    /// The pin numbers the chosen footprint has to serve.
    fn chooser_pins(&self, target: &Target) -> Vec<String> {
        match target {
            Target::Part(id) => self.session.editing.iter().find(|p| p.id == *id).map(|p| p.pins().map(|p| p.number.clone()).collect()),
            Target::Component(d) => self.session.project.sch_components().map(|(_, c)| c).find(|c| c.designator == *d).map(|c| match self.session.library.get(&c.lib_ref) {
                Some(p) => p.pins().map(|p| p.number.clone()).collect(),
                None => c.symbol.pins.iter().map(|p| p.number.clone()).collect(),
            }),
            Target::Placed(board, d) => self.placed(*board, d).map(|c| pads(&c.footprint).map(|p| p.name.clone()).collect()),
        }
        .unwrap_or_default()
    }

    pub(super) fn footprint_window(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.align.footprint.take() else { return };
        let pins = self.chooser_pins(&c.target);
        let title = match &c.target {
            Target::Part(id) => format!("Choose Footprint: {id}"),
            Target::Component(d) | Target::Placed(_, d) => format!("Choose Footprint: {d}"),
        };
        let (mut ok, mut cancel, mut file) = (std::mem::take(&mut c.ok), false, None);
        // A part being made may be unfinished; a placed component must match to stay wired.
        let fits = c.sel.as_deref().and_then(|id| self.session.library.get(id)).is_some_and(|p| matches!(c.target, Target::Part(_)) || mismatch_text_of(&pins, &p.footprint).is_none());
        let words: Vec<String> = c.search.split_whitespace().map(str::to_lowercase).collect();
        let shown = Popup { id: "fp_choose", title: &title, subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.horizontal(|ui| {
                    ui.label("Search");
                    ui.add(egui::TextEdit::singleline(&mut c.search).hint_text("name or package, such as 0805 or SOT-23").desired_width(280.0));
                });
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(440.0);
                        let found: Vec<&Row> = c.rows.iter().filter(|r| words.iter().all(|w| r.text.contains(w))).collect();
                        egui::ScrollArea::vertical().max_height((ui.available_height() - 28.0).max(80.0)).auto_shrink([false, false]).show(ui, |ui| {
                            egui::Grid::new("fp_choose_rows").striped(true).num_columns(3).show(ui, |ui| {
                                for r in found.iter().take(ROWS) {
                                    if ui.selectable_label(c.sel.as_ref() == Some(&r.part), &r.name).on_hover_text(format!("From {}", r.part)).clicked() {
                                        c.sel = Some(r.part.clone());
                                    }
                                    ui.weak(format!("{} pads", r.pads));
                                    ui.weak(r.trust);
                                    ui.end_row();
                                }
                            });
                        });
                        ui.weak(if found.len() > ROWS { format!("{} footprints, the first {ROWS} shown: search to narrow", found.len()) } else { format!("{} footprints", found.len()) });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(260.0);
                        let Some(part) = c.sel.as_deref().and_then(|id| self.session.library.get(id)) else {
                            ui.weak("Pick a footprint to see it.");
                            return;
                        };
                        super::panels::footprint_preview(ui, &part.footprint, egui::vec2(260.0, 180.0));
                        ui.strong(&part.footprint.name);
                        ui.label(format!("{} pads, {}, from {}", pads(&part.footprint).count(), trust_name(part.trust()), part.id));
                        match mismatch_text_of(&pins, &part.footprint) {
                            Some(w) => ui.colored_label(solidcraft_theme::Tokens::get().error, format!("Does not match: {w}")),
                            None => ui.label("Every pin has a pad and every pad a pin. Check the numbering against the datasheet."),
                        };
                    });
                });
            }
            Part::Buttons => {
                ok |= main_button(ui, "OK", fits).clicked();
                cancel |= button(ui, "Cancel").clicked();
                if matches!(c.target, Target::Part(_)) && button(ui, "From a .kicad_mod file...").clicked() {
                    file = super::dialog::FileDialog::new().set_title("Choose a footprint").add_filter("KiCad footprint", &["kicad_mod"]).pick_file();
                }
            }
            Part::Status => {}
        });
        ok |= shown.enter && fits;
        let from = file.map(|f| f.to_string_lossy().into_owned()).or_else(|| c.sel.clone().filter(|_| ok));
        if let Some(from) = from {
            let done = match &c.target {
                Target::Part(id) => self.engine("part.footprint.use", json!({"part": id, "from": from})),
                Target::Component(d) => self.engine("sch.tools.footprint_manager.set", json!({"designators": [d], "footprint": from})),
                Target::Placed(board, d) => self.engine("pcb.component.set", json!({"board": board, "designator": d, "footprint": from})),
            };
            if let Some(out) = done {
                for w in out["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()) {
                    self.messages.push(w.to_string());
                }
                return;
            }
        }
        if !shown.close && !cancel {
            self.align.footprint = Some(c);
        }
    }

    /// Screenshot hooks: `fpc:open=R1` (a component) or `fpc:open` (the part being edited),
    /// `fpc:search=TEXT`, `fpc:sel=PARTID`, `fpc:ok`.
    pub(super) fn footprint_dev(&mut self, c: &str) -> bool {
        if c == "fpc:open" {
            if let Some(part) = self.session.editing.last().map(|p| p.id.clone()) {
                self.choose_footprint(Target::Part(part));
            }
        } else if let Some(d) = c.strip_prefix("fpc:open=") {
            self.choose_footprint(Target::Component(d.to_string()));
        } else if let Some(d) = self.align.footprint.as_mut() {
            if let Some(v) = c.strip_prefix("fpc:search=") {
                d.search = v.to_string();
            } else if let Some(v) = c.strip_prefix("fpc:sel=") {
                d.sel = Some(v.to_string());
            } else if c == "fpc:ok" {
                d.ok = true;
            } else {
                return false;
            }
        } else {
            return false;
        }
        true
    }
}
