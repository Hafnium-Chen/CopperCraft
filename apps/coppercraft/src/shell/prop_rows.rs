//! The rows and sections Properties is drawn with: a header, ruled sections, a label beside its
//! control, folds with a summary at the right, switches, either/or and chips. A panel starts with
//! [`body`] and draws everything else inside it.

use egui::{Align2, Color32, CursorIcon, FontId, Id, Margin, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Role as WidgetType, WidgetInfo, pos2, vec2};
use solidcraft_theme::Tokens;

/// The gap from the panel's edge to its contents.
const PAD: f32 = 16.0;
const LABEL: f32 = 84.0;
const GAP: f32 = 10.0;
const CONTROL: f32 = 34.0;
const FOLD: f32 = 44.0;
/// Under this width a label goes above its control instead of beside it.
const NARROW: f32 = 210.0;

/// The whole panel. The dock keeps 12 at the left and 8 at the right, and this adds the rest of [`PAD`].
pub fn body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .inner_margin(Margin { left: 4, right: 8, top: 0, bottom: 8 })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
            add(ui)
        })
        .inner
}

/// A line across the panel, edge to edge.
fn rule(ui: &Ui) {
    let (x, clip) = (ui.max_rect().x_range().expand(PAD), ui.clip_rect());
    let p = ui.painter().with_clip_rect(Rect::from_x_y_ranges(x, clip.y_range()));
    p.hline(x, ui.cursor().top() + 0.5, Stroke::new(1.0, Tokens::get().dialog_rule));
}

fn dim(text: &str, size: f32) -> RichText {
    RichText::new(text).size(size).color(Tokens::get().text_dim)
}

fn elided(ui: &Ui, text: &str, size: f32, colour: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(size), colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    ui.painter().layout_job(job)
}

/// `text` from `left`, centred on the height of `rect`, cut with an ellipsis at `width`.
fn write(ui: &Ui, rect: Rect, left: f32, text: &str, size: f32, colour: Color32, width: f32) {
    let galley = elided(ui, text, size, colour, width);
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, colour);
}

/// What the panel is about, a line under it, and an optional button. True when the button was clicked.
pub fn header(ui: &mut Ui, title: &str, under: &str, action: Option<(&str, &str)>) -> bool {
    ui.add_space(12.0);
    let words = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.add(egui::Label::new(RichText::new(title).size(20.0).strong()).truncate());
            ui.add(egui::Label::new(dim(under, 13.0)).truncate());
        });
    };
    let press = |ui: &mut Ui, (text, tip): (&str, &str)| button(ui, text, 13.0).on_hover_text(tip).clicked();
    let mut clicked = false;
    match action {
        Some(action) if ui.available_width() >= NARROW => {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clicked = press(ui, action);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), words);
                });
            });
        }
        _ => {
            words(ui);
            if let Some(action) = action {
                ui.add_space(GAP);
                clicked = press(ui, action);
            }
        }
    }
    ui.add_space(14.0);
    clicked
}

/// An edged button as high as the row's other controls (32 with small text).
pub fn button(ui: &mut Ui, text: &str, size: f32) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(if size < 14.0 { 10.0 } else { 12.0 }, 0.0);
        let edge = Stroke::new(1.0, Tokens::get().control_border);
        ui.add(egui::Button::new(RichText::new(text).size(size)).fill(Color32::TRANSPARENT).stroke(edge).corner_radius(6).min_size(vec2(0.0, if size < 14.0 { 32.0 } else { CONTROL })))
    })
    .inner
}

/// A group of rows under a line.
pub fn section(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    rule(ui);
    rows(ui, 14.0, 14.0, GAP, add);
}

/// The rows of an open [`fold`].
pub fn fold_body(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    rows(ui, 2.0, 16.0, 8.0, add);
}

fn rows(ui: &mut Ui, above: f32, below: f32, gap: f32, add: impl FnOnce(&mut Ui)) {
    ui.add_space(above);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, gap);
        add(ui);
    });
    ui.add_space(below);
}

/// A small heading inside a section.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(dim(text, 14.0).strong());
}

/// A label and its control. The control gets what is left of the width.
pub fn row<R>(ui: &mut Ui, label: &str, tip: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let hover = |r: Response| if tip.is_empty() { r } else { r.on_hover_text(tip) };
    if ui.available_width() < NARROW {
        return ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                hover(ui.label(dim(label, 14.0)));
                ui.horizontal(add).inner
            })
            .inner;
    }
    ui.horizontal(|ui| {
        let (rect, r) = ui.allocate_exact_size(vec2(LABEL, CONTROL), Sense::hover());
        write(ui, rect, rect.left(), label, 14.0, Tokens::get().text_dim, LABEL);
        hover(r);
        add(ui)
    })
    .inner
}

/// A small arrow: down when open, right when not.
pub fn chevron(ui: &Ui, at: egui::Pos2, open: bool, colour: Color32) {
    let points = if open { [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)] } else { [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)] };
    ui.painter().line(points.iter().map(|v| at + *v).collect(), Stroke::new(1.5, colour));
}

/// A line of the panel that opens and closes, with a summary at the right while it is closed.
pub fn fold(ui: &mut Ui, title: &str, summary: &str, open: bool) -> Response {
    let t = Tokens::get();
    rule(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), FOLD), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, open, title));
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, -4.0)), 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    chevron(ui, pos2(rect.left() + 6.0, rect.center().y), open, t.text);
    let name = elided(ui, title, 14.0, t.text, rect.width() - 22.0);
    let left = rect.left() + 22.0;
    let end = left + name.size().x + GAP;
    ui.painter().galley(pos2(left, rect.center().y - name.size().y / 2.0), name, t.text);
    if !open && rect.right() - end > 24.0 {
        let galley = elided(ui, summary, 13.0, t.text_dim, rect.right() - end);
        ui.painter().galley(pos2(rect.right() - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, t.text_dim);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// An action at the right of an open [`fold`]. True when it was clicked.
pub fn fold_link(ui: &Ui, fold: &Response, text: &str) -> bool {
    let galley = elided(ui, text, 13.0, Tokens::get().accent, fold.rect.width());
    let at = Rect::from_min_size(pos2(fold.rect.right() - galley.size().x, fold.rect.center().y - galley.size().y / 2.0), galley.size());
    let r = ui.interact(at.expand(6.0), fold.id.with("link"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, text));
    ui.painter().galley(at.min, galley, Tokens::get().accent);
    r.clicked()
}

fn box_frame(focused: bool, wrong: bool, right: i8) -> egui::Frame {
    let t = Tokens::get();
    let edge = if wrong { t.error } else if focused { t.accent } else { t.control_border };
    egui::Frame::NONE.fill(t.control_fill).stroke(Stroke::new(1.0, edge)).corner_radius(6).inner_margin(Margin { left: 10, right, top: 0, bottom: 0 })
}

/// A dark one-line box, with the edge lit while it is typed in and red while it is wrong.
pub fn text_box<'a>(text: &'a mut String, hint: &str, focused: bool, wrong: bool) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text).hint_text(hint.to_string()).font(FontId::proportional(14.0)).align(Align2::LEFT_CENTER).frame(box_frame(focused, wrong, 10))
}

/// What a [`field`] shows: its value, the grey hint of an empty one, and the unit at its right.
#[derive(Clone, Copy, Default)]
pub struct Shown<'a> {
    pub value: &'a str,
    pub hint: &'a str,
    pub unit: &'a str,
}

/// A one-line box `width` wide that returns the new text once typing ends with a change.
pub fn field(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, shown: Shown) -> Option<String> {
    let id = Id::unique(("prop-field", id));
    let edit = id.with("edit");
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| shown.value.to_string());
    let focused = ui.memory(|m| m.has_focus(edit));
    let t = Tokens::get();
    let unit = elided(ui, shown.unit, 13.0, t.text_dim, width);
    let right = if shown.unit.is_empty() { 10.0 } else { 16.0 + unit.size().x };
    let size = vec2(width, CONTROL);
    let r = ui.add_sized(size, text_box(&mut text, shown.hint, focused, false).frame(box_frame(focused, false, right as i8)).id(edit).min_size(size).desired_width(width - 10.0 - right));
    ui.painter().galley(pos2(r.rect.right() - 10.0 - unit.size().x, r.rect.center().y - unit.size().y / 2.0), unit, t.text_dim);
    if r.has_focus() || r.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        return (text != shown.value).then_some(text);
    }
    None
}

/// A box that opens a menu of choices.
pub fn dropdown(ui: &mut Ui, width: f32, now: &str, menu: impl FnOnce(&mut Ui)) {
    let t = Tokens::get();
    let (rect, r) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, now));
    let edge = if r.hovered() || r.has_focus() { t.accent } else { t.control_border };
    ui.painter().rect(rect, 6.0, t.control_fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    write(ui, rect, rect.left() + 11.0, now, 14.0, t.text, width - 36.0);
    chevron(ui, pos2(rect.right() - 16.0, rect.center().y), true, t.text);
    egui::Popup::menu(&r.on_hover_cursor(CursorIcon::PointingHand)).show(|ui| {
        ui.set_min_width(width);
        menu(ui);
    });
}

/// Either/or in one box, the chosen one filled. Each choice is its value, name and hover text.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, width: f32, now: T, choices: &[(T, &str, &str)]) -> Option<T> {
    let t = Tokens::get();
    let (rect, base) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::hover());
    ui.painter().rect(rect, 6.0, t.control_fill, Stroke::new(1.0, t.control_border), StrokeKind::Inside);
    let inner = rect.shrink(3.0);
    let each = (inner.width() - 2.0 * (choices.len() as f32 - 1.0)) / choices.len() as f32;
    let mut out = None;
    for (i, (value, name, tip)) in choices.iter().enumerate() {
        let at = Rect::from_min_size(inner.min + vec2(i as f32 * (each + 2.0), 0.0), vec2(each, inner.height()));
        let r = ui.interact(at, base.id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(*tip);
        let on = *value == now;
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, *name));
        if on {
            ui.painter().rect_filled(at, 4.0, t.accent_soft);
        }
        if r.has_focus() {
            ui.painter().rect_stroke(at, 4.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        }
        let c = if on || r.hovered() { t.text } else { t.text.lerp_to_gamma(t.text_dim, 0.4) };
        ui.painter().text(at.center(), Align2::CENTER_CENTER, name, FontId::proportional(14.0), c);
        if r.clicked() && !on {
            out = Some(*value);
        }
    }
    out
}

/// A switch across the row. The whole row takes the click, and it returns the new state.
pub fn toggle(ui: &mut Ui, label: &str, tip: &str, on: bool) -> Option<bool> {
    let t = Tokens::get();
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::CheckBox, true, on, label));
    write(ui, rect, rect.left(), label, 14.0, t.text, rect.width() - 46.0);
    let track = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(36.0, 20.0));
    ui.painter().rect_filled(track, 10.0, if on { t.accent } else { t.text_dim.gamma_multiply(0.5) });
    if r.has_focus() || r.hovered() {
        ui.painter().rect_stroke(track, 10.0, Stroke::new(1.0, t.accent), StrokeKind::Outside);
    }
    let x = if on { track.right() - 10.0 } else { track.left() + 10.0 };
    ui.painter().circle_filled(pos2(x, track.center().y), 8.0, Color32::WHITE);
    r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked().then_some(!on)
}

/// A pill that is lit while it is on. Put them in `horizontal_wrapped`.
pub fn chip(ui: &mut Ui, label: &str, tip: &str, on: bool) -> bool {
    let t = Tokens::get();
    let c = if on { t.text } else { t.text_dim };
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(13.0), c);
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 28.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::CheckBox, true, on, label));
    let edge = if on || r.hovered() || r.has_focus() { t.accent } else { t.control_border };
    ui.painter().rect(rect, 14.0, if on { t.accent_soft } else { Color32::TRANSPARENT }, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, c);
    r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}
