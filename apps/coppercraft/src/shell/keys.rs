//! Keyboard: egui key events become `cf_keymap` strokes; chords resolve to commands, and while a
//! chord is half typed its next keys show in a hint popup, like Altium's accelerator menus.

use super::{DocKind, Shell};
use cf_keymap::{ChordState, Context, Keymap, Outcome, Stroke};

pub const ALTIUM: &str = include_str!("../../keymap/altium.toml");

pub struct Keys {
    pub map: Keymap,
    chord: ChordState,
    /// The typed prefix and the keys that may follow it.
    pub pending: Option<(String, Vec<String>)>,
    typed: Vec<String>,
    /// Menu paths and their labels, from `accel::labels`.
    pub labels: Vec<(Context, String, String)>,
}

impl Keys {
    pub fn altium() -> Self {
        let map = Keymap::from_toml(ALTIUM).expect("the shipped keymap parses (tested in cf-keymap)");
        Self { map, chord: ChordState::default(), pending: None, typed: Vec::new(), labels: Vec::new() }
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
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut strokes = Vec::new();
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => {
                        let mut s = Stroke::new(key_name(*key));
                        s.ctrl = modifiers.command;
                        s.shift = modifiers.shift;
                        s.alt = modifiers.alt;
                        strokes.push(s);
                    }
                    // Keys with no egui::Key of their own, such as `*` for the next signal layer.
                    egui::Event::Text(t) if t == "*" => strokes.push(Stroke::new("*")),
                    _ => {}
                }
            }
        });
        let context = self.context();
        for s in strokes {
            let label = s.to_string();
            match self.keys.chord.press(&self.keys.map, s, context) {
                Outcome::Command(c) => {
                    self.keys.typed.clear();
                    self.keys.pending = None;
                    self.dispatch(&c);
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
