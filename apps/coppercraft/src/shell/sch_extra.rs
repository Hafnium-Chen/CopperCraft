//! Schematic Tools and Design menu items that ask a question or show a table: Find Component,
//! Footprint Manager, Swap Parts, Set Net Class, the component rule check, netlist files and the
//! design rules editor. The work itself is engine commands (`sch_audit.rs`, `sch_design.rs`).

use super::{DocKind, Shell};
use crate::view;
use egui::pos2;
use serde_json::json;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Find,
    Swap,
    NetClass,
    NetColor,
}

struct Sx {
    ask: Option<Ask>,
    a: String,
    b: String,
    /// Footprint Manager: open, and its rows (designator, part, value, footprint on file, footprint being typed).
    fp_open: bool,
    fp_rows: Vec<[String; 5]>,
}

static SX: Mutex<Sx> = Mutex::new(Sx { ask: None, a: String::new(), b: String::new(), fp_open: false, fp_rows: vec![] });

const NETLISTS: &[(&str, &str, &str, bool)] = &[
    ("sch.design.netlist_for_project.protel", "protel", "NET", false),
    ("sch.design.netlist_for_document.protel", "protel", "NET", true),
    ("sch.design.simulate.generate_netlist", "json", "json", false),
];

impl Shell {
    /// Commands this file owns; false for anything else.
    pub(super) fn sx_command(&mut self, command: &str) -> bool {
        match command {
            "sch.tools.find_component" => self.sx_ask(Ask::Find, ""),
            "sch.tools.swap_parts" => self.sx_ask(Ask::Swap, ""),
            "sch.tools.set_net_class" => self.sx_ask(Ask::NetClass, ""),
            "sch.tools.net_color_override" => {
                use std::sync::atomic::Ordering::Relaxed;
                let on = !view::NET_OVERRIDE.fetch_xor(true, Relaxed);
                self.messages.push(format!("Net Color Override: {}", if on { "on" } else { "off" }));
                if on && view::NET_COLOR_MAP.lock().unwrap().is_empty() {
                    self.sx_ask(Ask::NetColor, "");
                }
            }
            "sch.tools.set_net_color" => self.sx_ask(Ask::NetColor, ""),
            "sch.tools.footprint_manager" => {
                self.sx_refresh_footprints();
                SX.lock().unwrap().fp_open = true;
            }
            "sch.tools.annotation.number_schematic_sheets" | "sch.tools.reset_unique_identifiers" | "sch.design.make_schematic_library" | "sch.tools.mark_differential_pair_nets" => {
                self.engine(command, json!({}));
            }
            "sch.tools.component_rule_check" => match self.session.run(command, json!({})) {
                Ok(v) => {
                    let list = v["findings"].as_array().cloned().unwrap_or_default();
                    self.messages.push(format!("Component Rule Check: {} finding(s) in {} component(s)", list.len(), self.session.project.sch_components().count()));
                    self.messages.extend(list.iter().map(|f| format!("  {} ({})  fix: {}", f["message"].as_str().unwrap_or(""), f["rule"].as_str().unwrap_or(""), f["fix"].as_str().unwrap_or(""))).collect::<Vec<_>>());
                }
                Err(e) => self.messages.push(format!("Component Rule Check: {e}")),
            },
            "sch.design.design_rules" => match self.session.project.boards.len() {
                0 => self.messages.push("Design Rules: the project has no board yet (Design > Update PCB Document makes one); rules live on the board".into()),
                _ => {
                    let board = self.docs.iter().find(|d| d.kind == DocKind::Pcb).map_or(0, |d| d.index);
                    self.open_rules_editor(board);
                }
            },
            c if NETLISTS.iter().any(|n| n.0 == c) => {
                let Some(&(_, format, ext, document)) = NETLISTS.iter().find(|n| n.0 == c) else { return false };
                let name = self.session.project.name.clone();
                let mut p = json!({"format": format});
                if document && let Some(i) = self.sheet_index() { p["sheet"] = json!(i) }
                if self.session.path.is_some() {
                    p["path"] = json!(format!("Project Outputs/{}.{ext}", if name.is_empty() { "netlist" } else { &name }));
                }
                match self.session.run("sch.design.generate_netlist", p) {
                    Ok(v) => match v["path"].as_str() {
                        Some(path) => self.messages.push(format!("Netlist: wrote {} ({} parts, {} nets) to {path}", format, v["components"], v["nets"])),
                        None => self.messages.push(format!("Netlist: {} parts, {} nets; save the project to write it to a file", v["components"], v["nets"])),
                    },
                    Err(e) => self.messages.push(format!("Netlist: {e}")),
                }
            }
            _ => return false,
        }
        true
    }

    fn sx_ask(&mut self, ask: Ask, text: &str) {
        let mut g = SX.lock().unwrap();
        g.ask = Some(ask);
        g.a = text.into();
        g.b.clear();
    }

    fn sx_refresh_footprints(&mut self) {
        let rows: Vec<[String; 5]> = match self.session.run("sch.tools.footprint_manager", json!({})) {
            Ok(v) => v["rows"].as_array().map(|a| a.iter().map(|r| {
                let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                [s("designator"), s("part"), s("value"), s("footprint"), s("footprint")]
            }).collect()).unwrap_or_default(),
            Err(_) => vec![],
        };
        SX.lock().unwrap().fp_rows = rows;
    }

    /// The question windows and the Footprint Manager table.
    pub(super) fn sx_windows(&mut self, ctx: &egui::Context) {
        let (ask, mut a, mut b, fp_open) = {
            let g = SX.lock().unwrap();
            (g.ask, g.a.clone(), g.b.clone(), g.fp_open)
        };
        if let Some(kind) = ask {
            let (mut go, mut open) = (false, true);
            let (title, hint, button) = match kind {
                Ask::Find => ("Find Component", "part of a designator, value, MPN or part name; * is a wildcard", "Find"),
                Ask::Swap => ("Swap Parts", "library part id for the selected components (same pin numbers), such as RES-0805", "Swap"),
                Ask::NetClass => ("Set Net Class", "net name, then the class", "Set"),
                Ask::NetColor => ("Net Color Override", "net name, then a colour (#rrggbb or red, green, blue, yellow, orange, purple, cyan, magenta, grey, black); an empty colour clears the net", "Set"),
            };
            super::dialog::window(ctx, title, super::dialog::Size::Small).open(&mut open).show(ctx, |ui| {
                ui.weak(hint);
                let r = ui.text_edit_singleline(&mut a);
                r.request_focus();
                let mut entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if matches!(kind, Ask::NetClass | Ask::NetColor) {
                    let r2 = ui.text_edit_singleline(&mut b);
                    entered = entered || (r2.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                }
                go = ui.button(button).clicked() || entered;
            });
            {
                let mut g = SX.lock().unwrap();
                g.a = a.clone();
                g.b = b.clone();
                if !open || go {
                    g.ask = None;
                }
            }
            if go {
                self.sx_run(kind, a.trim(), b.trim());
            }
        }
        if fp_open {
            let mut open = true;
            let mut rows = SX.lock().unwrap().fp_rows.clone();
            let mut set: Option<(String, String)> = None;
            super::dialog::window(ctx, "Footprint Manager", super::dialog::Size::Large).open(&mut open).show(ctx, |ui| {
                ui.weak("Type a footprint name from a library and press Set; parts already on a board take it there too.");
                egui::ScrollArea::vertical().max_height((ui.available_height() - 40.0).max(80.0)).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("footprint_manager").striped(true).show(ui, |ui| {
                        for h in ["Designator", "Part", "Value", "Footprint", ""] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for r in rows.iter_mut() {
                            ui.label(&r[0]);
                            ui.label(&r[1]);
                            ui.label(&r[2]);
                            ui.text_edit_singleline(&mut r[4]);
                            if r[4] != r[3] && ui.button("Set").clicked() {
                                set = Some((r[0].clone(), r[4].clone()));
                            }
                            ui.end_row();
                        }
                    });
                });
            });
            SX.lock().unwrap().fp_rows = rows;
            if !open {
                SX.lock().unwrap().fp_open = false;
            }
            if let Some((d, f)) = set {
                self.engine("sch.tools.footprint_manager.set", json!({"designators": [d], "footprint": f}));
                self.sx_refresh_footprints();
            }
        }
    }

    fn sx_run(&mut self, kind: Ask, a: &str, b: &str) {
        match kind {
            Ask::Find => match self.session.run("sch.tools.find_component", json!({"query": a})) {
                Ok(v) => {
                    let n = v["count"].as_u64().unwrap_or(0);
                    self.messages.push(format!("Find Component: {n} match(es) for `{a}`{}", if n > 0 { ", selected" } else { "" }));
                    if let (Some(sheet), Some(at)) = (v["focus"]["sheet"].as_u64(), v["focus"]["at"].as_array()) {
                        let (x, y) = (at[0].as_f64().unwrap_or(0.0), at[1].as_f64().unwrap_or(0.0));
                        self.sx_show(sheet as usize, x, y);
                    }
                }
                Err(e) => self.messages.push(format!("Find Component: {e}")),
            },
            Ask::Swap => {
                let ds: Vec<String> = self.session.selection.iter().filter_map(|s| match s {
                    coppercraft_engine::Sel::Sheet { sheet, id } => self.session.project.sheets.get(*sheet).and_then(|sh| sh.items.iter().find(|i| i.id.0 == *id)).and_then(|i| match &i.kind {
                        coppercraft_model::sch::Kind::Component(c) => Some(c.designator.clone()),
                        _ => None,
                    }),
                    _ => None,
                }).collect();
                if ds.is_empty() {
                    self.messages.push("Swap Parts: select the components to swap first".into());
                } else {
                    self.engine("sch.tools.swap_parts", json!({"designators": ds, "part": a}));
                }
            }
            Ask::NetClass => {
                self.engine("sch.tools.set_net_class", json!({"net": a, "class": b}));
            }
            Ask::NetColor => {
                if a.is_empty() {
                    self.messages.push("Net Color Override: give the net name".into());
                } else if b.is_empty() {
                    view::NET_COLOR_MAP.lock().unwrap().remove(a);
                    self.messages.push(format!("Net Color Override: cleared the colour of {a}"));
                } else if let Some(c) = view::parse_colour(b) {
                    view::NET_COLOR_MAP.lock().unwrap().insert(a.to_string(), c);
                    view::NET_OVERRIDE.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.messages.push(format!("Net Color Override: {a} is #{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
                } else {
                    self.messages.push(format!("Net Color Override: `{b}` is not a colour (#rrggbb or a basic name)"));
                }
            }
        }
    }

    /// Show sheet `sheet` centred on (x, y) nanometres, at a zoom that shows detail.
    fn sx_show(&mut self, sheet: usize, x: f64, y: f64) {
        let Some(i) = self.docs.iter().position(|d| d.kind == DocKind::Schematic && d.index == sheet) else { return };
        let d = &mut self.docs[i];
        d.centre = pos2(x as f32 / view::NM_PER_MIL, y as f32 / view::NM_PER_MIL);
        d.zoom = d.zoom.max(0.5);
        d.fit = None;
        self.active = i;
    }
}
