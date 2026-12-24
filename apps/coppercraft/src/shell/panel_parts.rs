//! The parts the side panels are made of, at the Projects panel's size: text 12, rows 20. A list
//! row is [`super::panel_rows::Row`]; the bigger header, boxes and folds of Properties are in
//! [`super::prop_rows`].

use super::eco::view::bold;
use super::panel_rows::{ROW, TEXT, line_text};
use super::{prop_rows, soon};
use egui::{Align, CursorIcon, FontId, Id, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use solidcraft_theme::Tokens;

/// The height of a section's heading and of a box, button or row of choices in a panel.
pub const CONTROL: f32 = 24.0;
/// What a panel whose list fills it leaves under the list for the closed [`coming_soon`].
pub const SOON: f32 = CONTROL + 14.0;
const CHIP: f32 = 22.0;
/// What a field's label takes, and the least its control is left with beside it.
const LABEL: f32 = 104.0;
const LEAST: f32 = 90.0;

/// A heading's line: a rule above it unless it is the first thing in the panel, its title in bold
/// from `left`, and a dim count. Gives where the count ends.
fn title(ui: &Ui, r: Rect, left: f32, text: &str, count: Option<usize>) -> f32 {
    let t = Tokens::get();
    if r.top() > ui.max_rect().top() + 1.0 {
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, t.dialog_rule));
    }
    let from = |x: f32| Rect::from_min_max(pos2(x, r.top()), pos2(r.right(), r.bottom()));
    let end = left + line_text(ui, from(left), Align::Min, text, bold(ui, TEXT), t.form_ink);
    match count {
        Some(n) => end + 6.0 + line_text(ui, from(end + 6.0), Align::Min, &n.to_string(), FontId::proportional(TEXT), t.form_dim),
        None => end,
    }
}

/// The heading of a part of a panel, with how many things are in it. `action` is a link at the
/// right: its text and what it does. True when that was clicked.
pub fn section(ui: &mut Ui, text: &str, count: Option<usize>, action: Option<(&str, &str)>) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL), Sense::hover());
    title(ui, r, r.left(), text, count);
    let Some((name, tip)) = action else { return false };
    let t = Tokens::get();
    let wide = ui.painter().layout_no_wrap(name.into(), FontId::proportional(TEXT), t.accent).size().x;
    let at = Rect::from_min_max(pos2(r.right() - wide - 4.0, r.top()), r.max);
    let link = ui.interact(at, resp.id.with("action"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    link.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    line_text(ui, at, Align::Max, name, FontId::proportional(TEXT), if link.hovered() || link.has_focus() { t.form_ink } else { t.accent });
    link.clicked()
}

/// A [`section`] that folds. `open` is how it starts, and `end` draws what is at its right.
pub fn fold(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, text: &str, count: Option<usize>, open: bool, end: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) {
    let id = Id::unique(("panel fold", id));
    let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(open);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL), Sense::hover());
    let resp = ui.interact(r, id.with("line"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, text));
    let t = Tokens::get();
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, t.radius_sm, t.hover);
    }
    super::panel_rows::arrow(ui.painter(), pos2(r.left() + 5.0, r.center().y), open, t.form_dim);
    title(ui, r, r.left() + 14.0, text, count);
    end(&mut ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(Align::Center))));
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if open {
        body(ui);
        ui.add_space(4.0);
    }
}

/// What a panel does not do yet, folded away at its end: Altium's sections and their fields.
pub fn coming_soon<'a>(ui: &mut Ui, id: &str, parts: &[(&'a str, Vec<&'a str>)]) {
    let count: usize = parts.iter().map(|p| p.1.len()).sum();
    if count == 0 {
        return;
    }
    ui.add_space(6.0);
    fold(ui, ("coming soon", id), "Coming soon", Some(count), false, |_| {}, |ui| {
        for (name, fields) in parts {
            if !name.is_empty() {
                super::panel_rows::heading(ui, name, 0);
            }
            fields.iter().for_each(|f| soon::field_row(ui, f));
        }
    });
}

/// A dim label with its control beside it, or under it when the panel is too narrow for both. The
/// control gets the width that is left.
pub fn field<R>(ui: &mut Ui, label: &str, tip: &str, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let name = |ui: &mut Ui, wide: f32| {
        let (r, resp) = ui.allocate_exact_size(vec2(wide, CONTROL), Sense::hover());
        line_text(ui, r, Align::Min, label, FontId::proportional(TEXT), Tokens::get().form_dim);
        if !tip.is_empty() {
            resp.on_hover_text(tip);
        }
    };
    let all = ui.available_width();
    if all < LABEL + LEAST {
        name(ui, all);
        return add(ui, all);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        name(ui, LABEL);
        add(ui, all - LABEL)
    })
    .inner
}

/// A pill that is lit while it is on, with how many things it stands for. Put them in
/// `horizontal_wrapped`. True when it was clicked.
pub fn chip(ui: &mut Ui, label: &str, count: Option<usize>, tip: &str, on: bool) -> bool {
    let t = Tokens::get();
    let ink = if on { t.form_ink } else { t.form_dim };
    let lay = |text: String, ink| ui.painter().layout_no_wrap(text, FontId::proportional(TEXT), ink);
    let (name, count) = (lay(label.into(), ink), lay(count.map(|n| format!(" {n}")).unwrap_or_default(), t.form_dim));
    let text = name.size().x + count.size().x;
    let (r, resp) = ui.allocate_exact_size(vec2(text + 18.0, CHIP), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("{label}{}", count.text())));
    let edge = if on || resp.hovered() || resp.has_focus() { t.accent } else { t.control_border };
    ui.painter().rect(r, CHIP / 2.0, if on { t.accent_soft } else { egui::Color32::TRANSPARENT }, Stroke::new(1.0, edge), StrokeKind::Inside);
    let at = pos2(r.center().x - text / 2.0, r.center().y - name.size().y / 2.0);
    let wide = name.size().x;
    ui.painter().galley(at, name, ink);
    ui.painter().galley(at + vec2(wide, 0.0), count, t.form_dim);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if tip.is_empty() { resp.clicked() } else { resp.on_hover_text(tip).clicked() }
}

/// `count` rows of [`ROW`] height, of which only those in view are drawn: `add` gets the number of
/// each. It scrolls with the panel around it.
pub fn list(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), count as f32 * ROW), Sense::hover());
    let row = |y: f32| (((y - all.top()) / ROW).max(0.0) as usize).min(count);
    let clip = ui.clip_rect();
    let seen = row(clip.top())..row(clip.bottom() + ROW);
    let at = Rect::from_min_max(pos2(all.left(), all.top() + seen.start as f32 * ROW), all.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = 0.0;
    seen.for_each(|i| add(&mut child, i));
}

/// A [`table`]'s column. One of width 0 shares what the others leave; numbers go to the `right`.
pub struct Col<'a> {
    pub title: &'a str,
    pub width: f32,
    pub right: bool,
}

/// A table that draws only the rows in view. `cell` gives the text at (row, column), and the row
/// that was clicked comes back.
pub fn table(ui: &mut Ui, id: &str, cols: &[Col], rows: usize, selected: impl Fn(usize) -> bool, tip: &str, cell: impl Fn(usize, usize) -> String) -> Option<usize> {
    const GAP: f32 = 8.0;
    let t = Tokens::get();
    let left = ui.available_width() - cols.iter().map(|c| c.width + GAP).sum::<f32>();
    let share = (left / cols.iter().filter(|c| c.width == 0.0).count().max(1) as f32).max(30.0);
    let line = |ui: &Ui, r: Rect, ink, text: &dyn Fn(usize) -> String| {
        let mut x = r.left() + GAP / 2.0;
        for (i, c) in cols.iter().enumerate() {
            let wide = if c.width == 0.0 { share } else { c.width };
            line_text(ui, Rect::from_x_y_ranges(x..=x + wide, r.y_range()), if c.right { Align::Max } else { Align::Min }, &text(i), FontId::proportional(TEXT), ink);
            x += wide + GAP;
        }
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.dialog_rule));
    };
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    line(ui, head, t.form_dim, &|i| cols[i].title.into());
    ui.add_space(-ui.spacing().item_spacing.y);
    let mut clicked = None;
    list(ui, rows, |ui, row| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let resp = ui.interact(r, Id::unique(("panel table", id, row)), Sense::click());
        let on = selected(row);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, (0..cols.len()).map(|c| cell(row, c)).collect::<Vec<_>>().join(", ")));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 0.0, if on { t.accent_soft } else { t.hover });
        }
        line(ui, r, t.form_ink, &|i| cell(row, i));
        let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
        if resp.clicked() {
            clicked = Some(row);
        }
    });
    clicked
}

/// A panel with nothing in it: what it is for or why it is empty, and in `add` what to do about it.
pub fn empty<R>(ui: &mut Ui, title: &str, text: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = Tokens::get();
    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width().min(300.0));
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add_space(20.0);
        if !title.is_empty() {
            let font = bold(ui, 13.0);
            ui.add(egui::Label::new(RichText::new(title).font(font).color(t.form_ink)).wrap());
        }
        ui.add(egui::Label::new(RichText::new(text).size(TEXT).color(t.form_dim)).wrap());
        add(ui)
    })
    .inner
}

/// A panel that is not built yet, with what it will be for.
pub fn unbuilt(ui: &mut Ui, title: &str, text: &str) {
    empty(ui, title, text, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(36.0, 18.0), Sense::hover());
        soon::pill(ui, r.right(), r.center().y);
    });
}

/// An edged button as high as a panel's other controls.
pub fn button(ui: &mut Ui, text: &str, tip: &str) -> Response {
    prop_rows::button_in(ui, text, TEXT, CONTROL).on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_long_table_draws_only_the_rows_in_view() {
        let ctx = egui::Context::default();
        let read = Cell::new(0);
        for scrolled in [0.0, 60_000.0, 199_600.0] {
            read.set(0);
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 400.0)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| {
                egui::ScrollArea::vertical().vertical_scroll_offset(scrolled).show(ui, |ui| {
                    let cols = [Col { title: "Name", width: 0.0, right: false }];
                    table(ui, "long", &cols, 10_000, |_| false, "", |row, _| {
                        read.set(read.get() + 1);
                        format!("row {row}")
                    });
                });
            });
            out.textures_delta.clear();
            let rows = super::super::popout::fake::text(&out.shapes).iter().filter(|t| t.0.starts_with("row ")).count();
            assert!((18..=24).contains(&rows), "{rows} rows at {scrolled}");
            assert!(read.get() <= 2 * rows, "{} cells read", read.get());
        }
    }
}
