//! Keyboard: egui key events become `cf_keymap` strokes; chords resolve to commands, and while a
//! chord is half typed its next keys show in a hint popup, like Altium's accelerator menus.

use super::{DocKind, Shell};
use serde_json::json;
use cf_keymap::{ChordState, Context, Keymap, Outcome, Stroke};

pub const ALTIUM: &str = include_str!("../../keymap/altium.toml");

pub struct Keys {
    pub map: Keymap,
    chord: ChordState,
    /// The typed prefix and the keys that may follow it.
    pub pending: Option<(String, Vec<String>)>,
    typed: Vec<String>,
    /// The last copy (engine clipboard JSON), kept here and on the system clipboard.
    pub clip: Option<serde_json::Value>,
    /// Text waiting to go to the system clipboard on the next frame.
    to_system: Option<String>,
    /// Menu paths and their labels, from `accel::labels`.
    pub labels: Vec<(Context, String, String)>,
}

impl Keys {
    pub fn altium() -> Self {
        let map = Keymap::from_toml(ALTIUM).expect("the shipped keymap parses (tested in cf-keymap)");
        Self { map, chord: ChordState::default(), pending: None, typed: Vec::new(), clip: None, to_system: None, labels: Vec::new() }
    }

    /// Feed one stroke given as text (dev hook and tests); returns a resolved command.
    pub fn press_text(&mut self, stroke: &str, ctx: Context) -> Option<String> {
        let s: Stroke = stroke.parse().ok()?;
        let label = s.to_string();
        match self.chord.press(&self.map, s, ctx) {
            Outcome::Command(c) => {
                self.typed.clear();
                self.pending = None;
                Some(c)
            }
            Outcome::Pending(next) => {
                self.typed.push(label);
                self.pending = Some((self.typed.join(","), next));
                None
            }
            Outcome::NoMatch => {
                self.typed.clear();
                self.pending = None;
                None
            }
        }
    }

    /// What a typed chord prefix leads to: the command it runs, or "..." for a deeper menu.
    pub fn describe(&self, prefix: &str, ctx: Context) -> String {
        if let Some((_, _, l)) = self.labels.iter().find(|(c, p, _)| *c == ctx && p == prefix) {
            return l.clone();
        }
        let keys = |b: &cf_keymap::Binding| b.keys.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",");
        let ok = |b: &&cf_keymap::Binding| b.context == ctx || b.context == Context::Any;
        if let Some(b) = self.map.bindings.iter().filter(ok).find(|b| keys(b) == prefix) {
            return humanize(&b.command);
        }
        "...".into()
    }

    /// The right-hand column of a menu row: a direct shortcut (Ctrl+S, Q), or a chord that is not
    /// already the item's underlined path.
    pub fn column(&self, command: &str, ctx: Context, path: Option<&str>) -> Option<String> {
        let mut all: Vec<String> = self
            .map
            .bindings
            .iter()
            .filter(|b| b.command == command && (b.context == ctx || b.context == Context::Any))
            .map(|b| b.keys.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(","))
            .filter(|k| Some(k.as_str()) != path)
            .collect();
        all.sort_by_key(|k| k.contains(','));
        all.into_iter().next()
    }

    /// The shortcut text a menu shows for a command in a context, e.g. "P,W".
    pub fn shortcut(&self, command: &str, ctx: Context) -> Option<String> {
        self.map
            .bindings
            .iter()
            .filter(|b| b.command == command && (b.context == ctx || b.context == Context::Any))
            .max_by_key(|b| b.context != Context::Any)
            .map(|b| b.keys.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(","))
    }
}

fn command_stroke(key: &str) -> Stroke {
    let mut s = Stroke::new(key);
    s.ctrl = true;
    s
}

/// egui's key name for a key, in the keymap's spelling.
fn key_name(key: egui::Key) -> &'static str {
    match key {
        egui::Key::Escape => "Esc",
        other => other.name(),
    }
}

impl Shell {
    pub(super) fn context(&self) -> Context {
        match self.kind() {
            DocKind::Schematic => Context::Schematic,
            DocKind::Pcb => Context::Pcb,
        }
    }

    pub(super) fn handle_keys(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.keys.to_system.take() {
            ctx.copy_text(text);
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut strokes = Vec::new();
        let mut pasted = None;
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => {
                        let mut s = Stroke::new(key_name(*key));
                        // Cmd+Tab belongs to the OS on macOS, so Tab chords use the physical Ctrl key.
                        // Elsewhere the physical Ctrl key and Cmd both count as Ctrl, so Altium users' Ctrl+W works on a Mac.
                        s.ctrl = if *key == egui::Key::Tab { modifiers.ctrl } else { modifiers.command || modifiers.ctrl };
                        s.shift = modifiers.shift;
                        s.alt = modifiers.alt;
                        strokes.push(s);
                    }
                    // Keys with no egui::Key of their own, such as `*` for the next signal layer.
                    egui::Event::Text(t) if t == "*" => strokes.push(Stroke::new("*")),
                    // egui turns Ctrl/Cmd+C/X/V into these events and sends no key event for them.
                    egui::Event::Copy => strokes.push(command_stroke("C")),
                    egui::Event::Cut => strokes.push(command_stroke("X")),
                    egui::Event::Paste(text) => {
                        // Another Coppercraft window's copy arrives as JSON text.
                        if let Some(v) = serde_json::from_str::<serde_json::Value>(text).ok().filter(|v| v["kind"].is_string() && v["at"].is_array()) {
                            pasted = Some(v);
                        }
                        strokes.push(command_stroke("V"));
                    }
                    _ => {}
                }
            }
        });
        if pasted.is_some() {
            self.keys.clip = pasted;
        }
        let context = self.context();
        for s in strokes {
            let label = s.to_string();
            match self.keys.chord.press(&self.keys.map, s, context) {
                Outcome::Command(c) => {
                    self.keys.typed.clear();
                    self.keys.pending = None;
                    if c == "place.backspace" {
                        self.place_backspace();
                    } else {
                        self.dispatch(&c);
                    }
                }
                Outcome::Pending(next) => {
                    self.keys.typed.push(label);
                    self.keys.pending = Some((self.keys.typed.join(","), next));
                }
                Outcome::NoMatch => {
                    self.keys.typed.clear();
                    self.keys.pending = None;
                }
            }
        }
    }

    /// Clipboard and arrange commands that need the shell (the clipboard, the paste tool). False for others.
    pub(super) fn clip_command(&mut self, command: &str) -> bool {
        let align = |mode: &str| json!({"mode": mode});
        match command {
            "edit.copy" | "edit.cut" | "edit.rubber_stamp" => {
                match self.session.run("edit.copy", json!({})) {
                    Ok(v) => {
                        self.keys.to_system = Some(v["clipboard"].to_string());
                        self.keys.clip = Some(v["clipboard"].clone());
                        self.messages.push(format!("Copy: {} objects", v["count"]));
                        match command {
                            "edit.cut" => {
                                self.engine("edit.delete", json!({}));
                            }
                            "edit.rubber_stamp" => self.paste_tool(),
                            _ => {}
                        }
                    }
                    Err(e) => self.messages.push(format!("edit.copy: {e}")),
                }
            }
            "edit.move.move_selection" | "edit.move.move" => {
                let plain = command == "edit.move.move_selection";
                (self.opts.plain_move, self.opts.carry) = (plain, 1);
                self.messages.push(if plain { "Move Selection: click the object, move, click to put it down; wires stay where they are (Esc cancels)" } else { "Move: click the object, move, click to put it down; wires follow (Esc cancels)" }.into());
            }
            "edit.paste" => self.paste_tool(),
            "edit.duplicate" => {
                self.engine("edit.duplicate", json!({}));
            }
            "edit.mirror_x" | "edit.mirror_y" => {
                self.engine("edit.mirror", json!({"axis": &command[command.len() - 1..]}));
            }
            "edit.select.connected_copper" => {
                self.engine("pcb.select_connected", json!({}));
            }
            "edit.align.align_left" => { self.engine("edit.align", align("left")); }
            "edit.align.align_right" => { self.engine("edit.align", align("right")); }
            "edit.align.align_top" => { self.engine("edit.align", align("top")); }
            "edit.align.align_bottom" => { self.engine("edit.align", align("bottom")); }
            "edit.align.align_horizontal_centers" => { self.engine("edit.align", align("hcenter")); }
            "edit.align.align_vertical_centers" => { self.engine("edit.align", align("vcenter")); }
            "edit.align.distribute_horizontally" => { self.engine("edit.align", align("distribute_h")); }
            "edit.align.distribute_vertically" => { self.engine("edit.align", align("distribute_v")); }
            "pcb.tools.component_placement.arrange_within_rectangle" => { self.engine("pcb.arrange.within_rectangle", json!({})); }
            "pcb.tools.component_placement.lock" => { self.engine("pcb.lock", json!({})); }
            "pcb.tools.component_placement.unlock" => { self.engine("pcb.unlock", json!({})); }
            _ => return false,
        }
        true
    }

    /// Start pasting: the clipboard follows the cursor until a click, if it fits this editor.
    fn paste_tool(&mut self) {
        let want = match self.kind() {
            DocKind::Schematic => "sheet",
            DocKind::Pcb => "board",
        };
        match self.keys.clip.clone() {
            Some(clip) if clip["kind"] == want => self.tool = super::tools::Tool::Paste { clip },
            Some(_) => self.messages.push(format!("Paste: the clipboard holds objects from the other editor, not a {want}")),
            None => self.messages.push("Paste: nothing copied yet (select objects and press Ctrl+C)".into()),
        }
    }

    /// Backspace: drop the last wire or route point while placing, otherwise delete the selection.
    fn place_backspace(&mut self) {
        if self.tool_key("place.backspace") {
            return;
        }
        match &mut self.tool {
            super::tools::Tool::Wire { points } | super::tools::Tool::Route { points, .. } if !points.is_empty() => {
                points.pop();
            }
            _ => self.dispatch("edit.delete"),
        }
    }

    pub(super) fn chord_hint(&self, ctx: &egui::Context, at: egui::Pos2) {
        let Some((typed, next)) = &self.keys.pending else { return };
        let ctx_kind = self.context();
        egui::Area::new(egui::Id::unique("chord_hint")).fixed_pos(at).order(egui::Order::Tooltip).fade_in(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(220.0);
                ui.strong(format!("{typed} ..."));
                ui.separator();
                egui::Grid::new("chord_rows").num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
                    for k in next {
                        ui.monospace(k);
                        ui.label(self.keys.describe(&format!("{typed},{k}"), ctx_kind));
                        ui.end_row();
                    }
                });
            });
        });
    }
}

/// "sch.place.net_label" -> "Net Label".
pub fn humanize(command: &str) -> String {
    let last = command.rsplit('.').next().unwrap_or(command);
    last.split('_').map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    }).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolves(k: &mut Keys, stroke: &str, ctx: Context) -> Option<String> {
        k.press_text(stroke, ctx)
    }

    #[test]
    fn ctrl_w_is_context_sensitive() {
        let mut k = Keys::altium();
        assert_eq!(resolves(&mut k, "Ctrl+W", Context::Schematic).as_deref(), Some("sch.place.wire"));
        assert_eq!(resolves(&mut k, "Ctrl+W", Context::Pcb).as_deref(), Some("pcb.route.interactive"));
        assert_eq!(resolves(&mut k, "Ctrl+Shift+L", Context::Pcb).as_deref(), Some("edit.align.align_left"));
    }

    /// Every bound command is a menu command or a built one, so it either runs or shows the Soon toast.
    #[test]
    fn every_binding_resolves_to_a_known_command() {
        let mut known: std::collections::HashSet<String> = super::super::soon::BUILT.iter().map(|s| s.to_string()).collect();
        known.insert("place.backspace".into());
        for src in [include_str!("../../ui/menus/schematic.txt"), include_str!("../../ui/menus/pcb.txt"), include_str!("../../ui/activebar/schematic.txt"), include_str!("../../ui/activebar/pcb.txt")] {
            for line in src.lines().filter(|l| !l.trim_start().starts_with('#')) {
                if let Some(id) = line.split_whitespace().last() {
                    known.insert(id.to_string());
                }
            }
        }
        let map = Keymap::from_toml(ALTIUM).unwrap();
        let unknown: Vec<_> = map.bindings.iter().filter(|b| !known.contains(&b.command)).map(|b| b.command.clone()).collect();
        assert!(unknown.is_empty(), "unknown command ids: {unknown:?}");
    }
}
