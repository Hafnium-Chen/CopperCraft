//! Make Part's pin table: typed row by row, or pasted from the datasheet.

use crate::shell::dialog;
use crate::shell::prop_rows::{dropdown_in, text_box};
use coppercraft_parts::make::{Kind2, PinSpec, SideName, guess_kind, parse_pin_table};
use egui::{Align2, Event, FontId, Id, Key, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use solidcraft_theme::Tokens;

const HEAD: f32 = 30.0;
const ROW: f32 = 36.0;
const CELL: f32 = 26.0;
const TYPES: [(Kind2, &str); 7] = [
    (Kind2::In, "Input"),
    (Kind2::Out, "Output"),
    (Kind2::Bidir, "Bidirectional"),
    (Kind2::PowerIn, "Power in"),
    (Kind2::PowerOut, "Power out"),
    (Kind2::Passive, "Passive"),
    (Kind2::Nc, "No connect"),
];
const SIDES: [(SideName, &str); 4] = [(SideName::Left, "Left"), (SideName::Right, "Right"), (SideName::Top, "Top"), (SideName::Bottom, "Bottom")];
/// How long after Paste Table the clipboard may answer, in seconds.
const PASTE_WAIT: f64 = 2.0;

pub(super) struct PinRow {
    pub number: String,
    pub name: String,
    /// `None` until it is given: the name says what it probably is.
    pub kind: Option<Kind2>,
    /// `None` for the side its type goes on.
    pub side: Option<SideName>,
}

impl PinRow {
    fn blank(&self) -> bool {
        self.number.trim().is_empty() && self.name.trim().is_empty()
    }

    fn spec(&self) -> PinSpec {
        PinSpec { number: self.number.trim().into(), name: self.name.trim().into(), kind: self.kind.unwrap_or_else(|| guess_kind(&self.name)), side: self.side }
    }
}

#[derive(Default)]
pub(super) struct Pins {
    pub rows: Vec<PinRow>,
    /// What the last paste did, or why it was refused.
    note: Option<Result<String, String>>,
    /// When Paste Table asked for the clipboard.
    asked: Option<f64>,
    /// The cell to type in next: its row, and whether it is the name.
    focus: Option<(usize, bool)>,
}

impl Pins {
    fn filled(&self) -> impl Iterator<Item = &PinRow> {
        self.rows.iter().filter(|r| !r.blank())
    }

    pub fn specs(&self) -> Vec<PinSpec> {
        self.filled().map(PinRow::spec).collect()
    }

    /// The pins whose type is only a guess.
    pub fn guessed(&self) -> Vec<String> {
        self.filled().filter(|r| r.kind.is_none()).map(|r| r.number.trim().to_string()).collect()
    }

    /// Take every guess as right.
    pub fn accept_guesses(&mut self) {
        for r in self.rows.iter_mut().filter(|r| !r.blank() && r.kind.is_none()) {
            r.kind = Some(guess_kind(&r.name));
        }
    }

    /// The pins that need a pad of their own, without an exposed pad given as `EP`.
    pub fn count(&self) -> usize {
        self.filled().filter(|r| !r.number.trim().to_ascii_uppercase().starts_with("EP")).count()
    }

    /// The first row that is only half filled in.
    pub fn unfinished(&self) -> Option<String> {
        self.filled().find_map(|r| match (r.number.trim(), r.name.trim()) {
            ("", name) => Some(format!("Give {name} its pin number")),
            (number, "") => Some(format!("Give pin {number} a name")),
            _ => None,
        })
    }

    /// Add the rows of a datasheet's table. A pin that is already there is replaced.
    pub fn paste(&mut self, text: &str) {
        self.note = Some(parse_pin_table(text).map(|(pins, guessed)| {
            self.rows.retain(|r| !r.blank());
            let n = pins.len();
            for p in pins {
                let kind = (!guessed.contains(&p.number)).then_some(p.kind);
                let row = PinRow { number: p.number, name: p.name, kind, side: p.side };
                match self.rows.iter_mut().find(|r| r.number.trim() == row.number) {
                    Some(r) => *r = row,
                    None => self.rows.push(row),
                }
            }
            format!("Pasted {n} pin{}.", if n == 1 { "" } else { "s" })
        }));
    }

    /// Add an empty row after the last, numbered on from the highest pin.
    fn add(&mut self) {
        let next = self.rows.iter().filter_map(|r| r.number.trim().parse::<u64>().ok()).max().unwrap_or(0) + 1;
        self.rows.push(PinRow { number: next.to_string(), name: String::new(), kind: None, side: None });
        self.focus = Some((self.rows.len() - 1, true));
        self.note = None;
    }

    /// Whether what is pasted now is a pin table, not text for a box or objects for the sheet.
    pub fn takes_paste(&self, ctx: &egui::Context) -> bool {
        self.asked.is_some_and(|t| ctx.input(|i| i.time) - t < PASTE_WAIT) || !ctx.egui_wants_keyboard_input() && dialog::has_keys(ctx, super::window::ID)
    }

    /// Take a pasted table before the boxes see it: they would put it all in one cell.
    fn read_paste(&mut self, ui: &Ui) {
        let all = self.takes_paste(ui.ctx());
        let mut tables = vec![];
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Paste(t) if all || t.trim().contains('\n') => {
                    tables.push(t.clone());
                    false
                }
                _ => true,
            });
        });
        for t in tables {
            self.asked = None;
            self.paste(&t);
        }
    }

    /// The heading, the table and the line under it, `height` high in all. `side_of` gives the side
    /// a pin was drawn on, `fits` what to say of the pads. True when Enter went to the next cell.
    pub fn show(&mut self, ui: &mut Ui, height: f32, side_of: impl Fn(&str) -> Option<&'static str>, fits: Result<&str, &str>) -> bool {
        self.read_paste(ui);
        let t = Tokens::get();
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if dialog::button(ui, "Add Pin").clicked() {
                self.add();
            }
            if dialog::button(ui, "Paste Table").on_hover_text("One pin a line: number, name, type, side. The type and side can be left out.").clicked() {
                self.asked = Some(ui.input(|i| i.time));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| super::window::heading(ui, "Pins", "Paste the table from the datasheet, or type them"));
        });
        let moved = self.table(ui, height - 32.0 - 10.0 - 10.0 - 20.0, side_of);
        ui.horizontal(|ui| {
            let small = |s: &str, c| RichText::new(s).size(12.0).color(c);
            let (words, colour) = match (&self.note, fits) {
                (Some(Err(why)), _) => (why.clone(), t.error),
                (_, Err(why)) => (why.to_string(), t.warning),
                (Some(Ok(did)), Ok(ok)) => (format!("{did} {ok}"), t.text_dim),
                (None, Ok(ok)) => (ok.to_string(), t.text_dim),
            };
            let words = small(&words, colour);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.rows.is_empty() && ui.add(egui::Label::new(small("Clear Pins", t.accent)).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    (self.rows, self.note) = (vec![], None);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(words).truncate()));
            });
        });
        moved
    }

    fn table(&mut self, ui: &mut Ui, height: f32, side_of: impl Fn(&str) -> Option<&'static str>) -> bool {
        let t = Tokens::get();
        let full = height.max(HEAD + ROW);
        let body = (self.rows.len().max(2) as f32 * ROW).min(full - HEAD);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD + body), Sense::hover());
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        ui.painter().rect_filled(head, egui::CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, t.panel_header);
        for (cell, name) in columns(head).into_iter().zip(["Pin", "Name", "Type", "Side"]) {
            ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.0), t.text_dim);
        }
        let list = Rect::from_min_max(head.left_bottom(), rect.max);
        let (mut moved, mut gone) = (None, None);
        if self.rows.is_empty() {
            let words = "No pins yet. Copy the pin table in the datasheet, then press Paste Table.";
            ui.painter().text(list.center(), Align2::CENTER_CENTER, words, FontId::proportional(13.0), t.text_dim);
        } else {
            let mut ui = ui.new_child(UiBuilder::new().max_rect(list.shrink2(vec2(1.0, 0.0))));
            ui.spacing_mut().item_spacing.y = 0.0;
            let n = self.rows.len();
            let mut area = egui::ScrollArea::vertical().id_salt("pins").max_height(body).auto_shrink([false, false]);
            if self.focus.is_some_and(|(i, _)| i + 1 == n) {
                area = area.vertical_scroll_offset((n as f32 * ROW - body).max(0.0));
            }
            area.show_rows(&mut ui, ROW, n, |ui, range| {
                for i in range {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(i));
                    match self.row(&mut row, rect, i, &side_of) {
                        Some(Did::Next(name)) => moved = Some((i, name)),
                        Some(Did::Delete) => gone = Some(i),
                        None => {}
                    }
                }
            });
        }
        ui.painter().rect_stroke(rect, 7.0, Stroke::new(1.0, t.dialog_rule), StrokeKind::Inside);
        if let Some(i) = gone {
            self.rows.remove(i);
        }
        match moved {
            Some((i, false)) => self.focus = Some((i, true)),
            Some((i, true)) if i + 1 < self.rows.len() => self.focus = Some((i + 1, true)),
            Some((i, true)) if !self.rows[i].name.trim().is_empty() => self.add(),
            _ => {}
        }
        if self.focus.is_some() {
            ui.ctx().request_repaint();
        }
        moved.is_some()
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, i: usize, side_of: &impl Fn(&str) -> Option<&'static str>) -> Option<Did> {
        let t = Tokens::get();
        let r = &mut self.rows[i];
        let guess = r.kind.is_none() && !r.name.trim().is_empty();
        if guess {
            ui.painter().rect_filled(rect, 0.0, t.warning.gamma_multiply(0.15));
        } else if i % 2 == 1 {
            ui.painter().rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
        }
        let [pin, name, kind, side] = columns(rect);
        let mut did = None;
        for (is_name, cell, text) in [(false, pin, &mut r.number), (true, name, &mut r.name)] {
            let id = Id::unique(("make_part_pin", i, is_name));
            let wanted = self.focus == Some((i, is_name));
            let e = typed_cell(ui, cell, id, text, is_name);
            if wanted {
                e.request_focus();
                self.focus = None;
            }
            if e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                did = Some(Did::Next(is_name));
            }
        }
        let small = FontId::proportional(12.0);
        if guess && !ui.memory(|m| m.has_focus(Id::unique(("make_part_pin", i, true)))) {
            let after = ui.painter().layout_no_wrap(r.name.clone(), FontId::proportional(13.0), t.text).size().x;
            let words = ui.painter().layout_no_wrap("type guessed from the name".into(), small, t.warning);
            if after + 10.0 + words.size().x < name.width() - 24.0 {
                ui.painter().galley(pos2(name.left() + after + 10.0, name.center().y - words.size().y / 2.0), words, t.warning);
            }
        }
        if ui.rect_contains_pointer(rect) {
            let at = Rect::from_center_size(pos2(name.right() - 10.0, rect.center().y), vec2(20.0, 20.0));
            let bin = egui::Button::new(RichText::new("\u{d7}").size(16.0).color(t.text_dim)).frame(false);
            if ui.put(at, bin).on_hover_text("Delete this pin").clicked() {
                did = Some(Did::Delete);
            }
        }
        let shown = r.spec().kind;
        let word = TYPES.iter().find(|x| x.0 == shown).map_or("", |x| x.1);
        let mut at = |rect: Rect, salt: &str| ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
        dropdown_in(&mut at(kind, "type"), kind.size(), word, |ui| {
            for (k, name) in TYPES {
                if ui.selectable_label(k == shown, name).clicked() {
                    r.kind = Some(k);
                }
            }
        });
        let drawn = r.side.and_then(|s| SIDES.iter().find(|x| x.0 == s)).map(|x| x.1).or_else(|| side_of(r.number.trim())).unwrap_or("Automatic");
        dropdown_in(&mut at(side, "side"), side.size(), drawn, |ui| {
            ui.selectable_value(&mut r.side, None, "Automatic");
            for (s, name) in SIDES {
                ui.selectable_value(&mut r.side, Some(s), name);
            }
        });
        did
    }
}

/// What was done to a row.
enum Did {
    /// Enter in its number, or in its name when true.
    Next(bool),
    Delete,
}

/// Where the four cells of a row or of the header go.
fn columns(rect: Rect) -> [Rect; 4] {
    let (left, right) = (rect.left() + 12.0, rect.right() - 12.0);
    let cell = |a: f32, b: f32| Rect::from_center_size(pos2(f32::midpoint(a, b), rect.center().y), vec2(b - a, CELL));
    let (side, kind) = (right - 110.0, right - 110.0 - 10.0 - 150.0);
    [cell(left, left + 44.0), cell(left + 54.0, kind - 10.0), cell(kind, side - 10.0), cell(side, right)]
}

/// A cell that reads as text until it is pointed at or typed in.
fn typed_cell(ui: &mut Ui, cell: Rect, id: Id, text: &mut String, name: bool) -> egui::Response {
    let t = Tokens::get();
    let rect = Rect::from_min_max(cell.min - vec2(6.0, 0.0), cell.max);
    let typing = ui.memory(|m| m.has_focus(id));
    if typing || ui.rect_contains_pointer(rect) {
        ui.painter().rect(rect, 5.0, t.control_fill, Stroke::new(1.0, if typing { t.accent } else { t.control_border }), StrokeKind::Inside);
    }
    let edit = text_box(ui, text, if name { "name" } else { "no." }, typing, false).frame(egui::Frame::NONE).font(FontId::proportional(13.0)).id(id);
    ui.put(cell, edit.min_size(cell.size()).desired_width(cell.width()))
}
