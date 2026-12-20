//! Edit > Jump (Origin, Location, Net, Previous and Next Position) and the report menu entries that
//! print their engine result into Messages (Board Information, Net Status List, Routing Status,
//! Measure Selected Objects, Report Single Pin Nets, Report Duplicate Net Names, Report Project
//! Statistics). Jumps only move the view; they never change the design.

use super::Shell;
use crate::view;
use cf_model::geom::Point;
use egui::pos2;
use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Default)]
struct Jumps {
    /// Where the view was before each jump, newest last, and the positions undone by Previous.
    back: Vec<(usize, Point)>,
    forward: Vec<(usize, Point)>,
    /// Open prompt: "location" or "net", with its text.
    ask: Option<&'static str>,
    text: String,
}

static JUMPS: Mutex<Jumps> = Mutex::new(Jumps { back: vec![], forward: vec![], ask: None, text: String::new() });

const REPORTS: &[&str] = &["board_information", "net_status_list", "routing_status", "measure_selected_objects", "report_single_pin_nets", "report_duplicate_net_names", "report_project_statistics"];

/// A result as readable lines: scalars `key: value`, arrays of objects one line per entry.
fn lines(v: &Value, indent: usize, out: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    let scalar = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => "-".into(),
        o => o.to_string(),
    };
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match x {
                    Value::Object(_) | Value::Array(_) if !matches!(x, Value::Array(a) if a.is_empty()) => {
                        out.push(format!("{pad}{}:", k.replace('_', " ")));
                        lines(x, indent + 2, out);
                    }
                    Value::Array(_) => out.push(format!("{pad}{}: none", k.replace('_', " "))),
                    _ => out.push(format!("{pad}{}: {}", k.replace('_', " "), scalar(x))),
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                match x {
                    Value::Object(m) => out.push(format!("{pad}{}", m.iter().map(|(k, v)| format!("{k} {}", scalar(v))).collect::<Vec<_>>().join(", "))),
                    Value::Array(_) => lines(x, indent, out),
                    _ => out.push(format!("{pad}{}", scalar(x))),
                }
            }
        }
        _ => out.push(format!("{pad}{}", scalar(v))),
    }
}

impl Shell {
    /// Commands this file owns; false for anything else.
    pub(super) fn jump_command(&mut self, command: &str) -> bool {
        if let Some(r) = command.strip_prefix("reports.").filter(|r| REPORTS.contains(r)) {
            let board = self.board_index().unwrap_or(0);
            match self.session.run(command, json!({"board": board})) {
                Ok(v) => {
                    self.messages.push(format!("{}:", self.session.command(command).map_or(r, |c| c.title)));
                    let mut out = vec![];
                    lines(&v, 2, &mut out);
                    self.messages.extend(out);
                }
                Err(e) => self.messages.push(format!("{r}: {e}")),
            }
            return true;
        }
        let Some(kind) = command.strip_prefix("edit.jump.") else { return false };
        let Some(board) = self.board_index() else {
            if matches!(kind, "jump_to_origin" | "jump_to_location" | "jump_to_net" | "jump_to_previous_position" | "jump_to_next_position") {
                self.messages.push("Jump: open a PCB document first (these jumps move the board view)".into());
                return true;
            }
            return false;
        };
        let here = self.view_point();
        let mut j = JUMPS.lock().unwrap();
        match kind {
            "jump_to_origin" => {
                let at = self.session.project.boards.get(board).and_then(|b| b.options.as_ref()).map_or(Point { x: 0, y: 0 }, |o| o.origin);
                j.back.push((board, here));
                j.forward.clear();
                drop(j);
                self.go_to(board, at);
            }
            "jump_to_location" => {
                j.ask = Some("location");
                j.text.clear();
            }
            "jump_to_net" => {
                j.ask = Some("net");
                j.text.clear();
            }
            "jump_to_previous_position" => match j.back.pop() {
                Some((b, p)) => {
                    j.forward.push((board, here));
                    drop(j);
                    self.go_to(b, p);
                }
                None => self.messages.push("Jump to Previous Position: there is no earlier position yet".into()),
            },
            "jump_to_next_position" => match j.forward.pop() {
                Some((b, p)) => {
                    j.back.push((board, here));
                    drop(j);
                    self.go_to(b, p);
                }
                None => self.messages.push("Jump to Next Position: there is no later position (use Jump to Previous Position first)".into()),
            },
            _ => return false,
        }
        true
    }

    /// Where the active view is centred, in nanometres.
    fn view_point(&self) -> Point {
        let c = self.docs.get(self.active).map_or(pos2(0.0, 0.0), |d| d.centre);
        Point { x: (c.x * view::NM_PER_MIL) as i64, y: (c.y * view::NM_PER_MIL) as i64 }
    }

    /// The Jump to Location and Jump to Net prompt.
    pub(super) fn jump_window(&mut self, ctx: &egui::Context) {
        let (kind, mut text) = {
            let j = JUMPS.lock().unwrap();
            let Some(k) = j.ask else { return };
            (k, j.text.clone())
        };
        let (mut go, mut open) = (false, true);
        let hint = if kind == "location" { "x, y such as 10mm, 5mm (units: mm, mil, in)" } else { "net name, such as GND" };
        egui::Window::new(if kind == "location" { "Jump to Location" } else { "Jump to Net" }).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.weak(hint);
            let r = ui.text_edit_singleline(&mut text);
            r.request_focus();
            go = ui.button("Jump").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        });
        let mut j = JUMPS.lock().unwrap();
        j.text = text.clone();
        if !open {
            j.ask = None;
        }
        if !go {
            return;
        }
        j.ask = None;
        drop(j);
        let Some(board) = self.board_index() else { return };
        let target = if kind == "location" { self.parse_location(&text) } else { self.net_point(board, text.trim()) };
        match target {
            Ok(p) => {
                let here = self.view_point();
                let mut j = JUMPS.lock().unwrap();
                j.back.push((board, here));
                j.forward.clear();
                drop(j);
                self.go_to(board, p);
            }
            Err(e) => self.messages.push(format!("Jump: {e}")),
        }
    }

    fn parse_location(&self, text: &str) -> Result<Point, String> {
        let bad = || format!("type the place as x, y with units, such as 10mm, 5mm (not `{}`)", text.trim());
        let (x, y) = text.split_once(',').ok_or_else(bad)?;
        let len = |s: &str| { let t = s.trim(); cf_model::rules::parse_length(&if t.ends_with(|c: char| c.is_ascii_alphabetic()) { t.to_string() } else { format!("{t}mm") }).ok_or_else(bad) };
        Ok(Point { x: len(x)?, y: len(y)? })
    }

    /// The first pad of net `name`.
    fn net_point(&self, board: usize, name: &str) -> Result<Point, String> {
        let b = self.session.project.boards.get(board).ok_or("no such board")?;
        let ix = b.nets.iter().position(|n| n.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("no net `{name}` on this board (try the Navigator for the net names)"))?;
        b.components.iter().flat_map(|c| &c.footprint.items).chain(&b.items).find_map(|i| match &i.kind {
            cf_model::pcb::Kind::Pad(p) if p.net.or(i.net).is_some_and(|n| n.0 as usize == ix) => Some(p.at),
            _ => None,
        }).ok_or_else(|| format!("net `{name}` has no pads to jump to"))
    }
}
