//! How Choose Footprint looks: the search, the filters and the table on the left; the footprint,
//! its match with the pins and who uses it on the right.

use super::list::{Only, Row};
use super::{Asked, Chooser, Target, land, names};
use crate::shell::dialog::{Mark, Part, Popup, Size, button, chip, main_button, mark};
use egui::{Align, Align2, Color32, Key, Label, Layout, Modifiers, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use solidcraft_theme::Tokens;

const ROW: f32 = 30.0;
/// From the right edge of the table: where Used by and Pads end, and Library begins.
const COLUMNS: [f32; 3] = [12.0, 96.0, 270.0];

pub(super) fn show(ctx: &egui::Context, c: &mut Chooser) -> Asked {
    let mut asked = Asked::default();
    let n = c.pins.len();
    let subtitle = format!("for {}, {}", c.target.name(), if n == 1 { "1 pin".into() } else { format!("{n} pins") });
    let (main, ready) = c.action();
    let popup = Popup { id: "choose_footprint", title: "Choose Footprint", subtitle: &subtitle, size: Size::Large };
    let shown = popup.show(ctx, |ui, part| match part {
        Part::Body => body(ui, c, &mut asked),
        Part::Buttons => {
            asked.link |= main_button(ui, &main, ready).clicked();
            if matches!(c.target, Target::Part(_)) {
                asked.none |= button(ui, "No Footprint").on_hover_text("The part links to none: it can be placed, and stays off the board").clicked();
            }
            asked.close |= button(ui, "Cancel").clicked();
        }
        Part::Status => drop(ui.add(Label::new(c.status()).truncate())),
    });
    asked.close |= shown.close;
    asked.link |= shown.enter;
    asked
}

fn body(ui: &mut Ui, c: &mut Chooser, asked: &mut Asked) {
    // The popup's body scrolls, so its own height is what can be seen of it.
    let seen = ui.clip_rect();
    let all = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), (seen.bottom() - ui.cursor().top() - 4.0).max(300.0)));
    let half = (all.width() * 0.52).round();
    let (left, right) = (Rect::from_min_size(all.min, vec2(half, all.height())), Rect::from_min_max(pos2(all.left() + half + 18.0, all.top()), all.max));
    ui.allocate_rect(all, Sense::hover());
    ui.scope_builder(UiBuilder::new().max_rect(left), |ui| choices(ui, c, asked));
    ui.scope_builder(UiBuilder::new().max_rect(right), |ui| result(ui, c));
}

fn choices(ui: &mut Ui, c: &mut Chooser, asked: &mut Asked) {
    let t = Tokens::get();
    let step = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) as isize;
    let by = step(ui, Key::ArrowDown) - step(ui, Key::ArrowUp) + 10 * (step(ui, Key::PageDown) - step(ui, Key::PageUp));
    if by != 0 { c.step(by) }
    let edge = Stroke::new(1.0, t.control_border);
    let r = ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke = edge;
        ui.add(egui::TextEdit::singleline(&mut c.search).hint_text("Name, package or part").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 7)))
    }).inner;
    if std::mem::take(&mut c.focus) { r.request_focus() }
    if r.changed() { c.reveal = true }
    ui.add_space(2.0);
    filters(ui, c);
    ui.add_space(2.0);
    let foot = 44.0;
    let table = Rect::from_min_max(ui.cursor().min, pos2(ui.max_rect().right(), ui.max_rect().bottom() - foot));
    ui.allocate_rect(table, Sense::hover());
    ui.painter().rect_stroke(table, 8.0, Stroke::new(1.0, t.dialog_rule), StrokeKind::Inside);
    ui.scope_builder(UiBuilder::new().max_rect(table.shrink(1.0)), |ui| rows(ui, c));
    ui.with_layout(Layout::left_to_right(Align::BOTTOM), |ui| {
        asked.draw |= button(ui, "New Footprint...").on_hover_text("Draw one that belongs to no part, and link to it when it is saved").clicked();
        asked.sizes |= button(ui, "From Datasheet Sizes...").on_hover_text("Work the pads out from the package drawing's numbers").clicked();
        if matches!(c.target, Target::Part(_)) {
            asked.file |= button(ui, "From File...").on_hover_text("A KiCad footprint (.kicad_mod)").clicked();
        }
    });
}

fn filters(ui: &mut Ui, c: &mut Chooser) {
    let Some(list) = c.list.clone() else { return drop(ui.weak("Reading the libraries")) };
    ui.horizontal_wrapped(|ui| {
        let n = c.pins.len();
        let fits = (n > 0).then(|| (format!("Fits {n} pin{}", if n == 1 { "" } else { "s" }), c.found.fits, Only::Fits));
        let libraries = list.libraries.iter().enumerate().map(|(i, l)| (l.clone(), c.found.libraries.get(i).copied().unwrap_or(0), Only::Library(i)));
        let every: Vec<_> = fits.into_iter().chain([("All".into(), c.found.all, Only::All)]).chain(libraries).collect();
        for (name, count, only) in every {
            if chip(ui, &name, count, c.only() == only, None).clicked() {
                (c.only, c.reveal) = (Some(only), true);
            }
        }
    });
}

/// The table: only the rows in sight are drawn, however many there are.
fn rows(ui: &mut Ui, c: &mut Chooser) {
    let t = Tokens::get();
    ui.spacing_mut().item_spacing.y = 0.0;
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    cells(ui, head, [("Footprint", t.text_dim), ("Library", t.text_dim), ("Pads", t.text_dim), ("Used by", t.text_dim)]);
    let Some(list) = c.list.clone() else { return };
    if c.found.shown.is_empty() {
        ui.add_space(12.0);
        let text = if c.found.all > 0 && c.only() == Only::Fits { format!("None that fits. {} without that filter: press All.", c.found.all) } else { "No footprint has these words in its name, or in the parts that use it.".into() };
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(Label::new(RichText::new(text).color(t.text_dim)).wrap());
        });
        return;
    }
    let mut area = egui::ScrollArea::vertical().id_salt("choose_footprint_rows").auto_shrink([false, false]);
    if std::mem::take(&mut c.reveal) && let Some(at) = c.sel.and_then(|s| c.found.shown.iter().position(|&i| i == s)) {
        area = area.vertical_scroll_offset((at as f32 * ROW - ui.available_height() / 2.0).max(0.0));
    }
    let mut picked = None;
    area.show_rows(ui, ROW, c.found.shown.len(), |ui, range| {
        for at in range {
            let i = c.found.shown[at];
            let r: &Row = &list.rows[i as usize];
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let on = c.sel == Some(i);
            response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &r.name));
            let fill = if on { t.accent_soft } else if response.hovered() { t.hover } else if at % 2 == 1 { t.text.gamma_multiply(0.04) } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, 0.0, fill);
            if r.fits {
                let sign = Rect::from_center_size(pos2(rect.left() + 19.0, rect.center().y), vec2(16.0, 16.0));
                mark(&mut ui.new_child(UiBuilder::new().max_rect(sign)), Mark::Checked, 16.0);
            }
            let users = match r.users { 0 => "none".into(), 1 => "1 part".into(), n => format!("{n} parts") };
            cells(ui, rect, [(&r.name, t.text), (&r.library, t.text_dim), (&r.pads.to_string(), t.text), (&users, t.text_dim)]);
            if response.clicked() { picked = Some(i) }
        }
    });
    if picked.is_some() { c.sel = picked }
}

/// The words of one row, each cut to its column.
fn cells(ui: &Ui, rect: Rect, words: [(&str, Color32); 4]) {
    let library = rect.right() - COLUMNS[2];
    let spans = [(rect.left() + 38.0, library - 8.0), (library, rect.right() - COLUMNS[1] - 50.0), (library, rect.right() - COLUMNS[1]), (library, rect.right() - COLUMNS[0])];
    for (i, ((text, colour), (from, to))) in words.into_iter().zip(spans).enumerate() {
        let p = ui.painter().with_clip_rect(Rect::from_x_y_ranges(from..=to, rect.y_range()).intersect(ui.clip_rect()));
        let (x, align) = if i < 2 { (from, Align2::LEFT_CENTER) } else { (to, Align2::RIGHT_CENTER) };
        p.text(pos2(x, rect.center().y), align, text, egui::FontId::proportional(13.5), colour);
    }
}

/// "3 pins have", "1 pin has".
fn have(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what} has") } else { format!("{n} {what}s have") }
}

/// A sign, then what it is about.
fn said(ui: &mut Ui, kind: Mark, text: &str, link: Option<&str>) -> bool {
    ui.horizontal_top(|ui| {
        mark(ui, kind, 18.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(text);
            link.is_some_and(|l| ui.link(l).clicked())
        }).inner
    }).inner
}

fn result(ui: &mut Ui, c: &mut Chooser) {
    let t = Tokens::get();
    let Some(d) = &c.detail else {
        ui.weak(if c.list.is_some() { "Pick a footprint to see it." } else { "" });
        return;
    };
    ui.horizontal(|ui| {
        ui.add(Label::new(RichText::new(&d.footprint.name).size(15.0).strong()).truncate());
        ui.label(RichText::new(format!("{} library", d.library)).color(t.text_dim));
    });
    let height = (ui.available_height() - 176.0).clamp(140.0, 380.0);
    land::draw(ui, height, &d.footprint, &d.dims, d.twin.as_ref().filter(|_| c.compare).map(|t| &t.0));
    ui.add_space(2.0);
    land::legend(ui, &d.footprint);
    let few = |v: &[String]| if v.len() > 8 { format!("{} and {} more", v[..8].join(", "), v.len() - 8) } else { v.join(", ") };
    if d.no_pad.is_empty() && d.no_pin.is_empty() {
        let n = c.pins.len();
        said(ui, Mark::Checked, &if n == 1 { "The pin has a pad, and every pad has a pin.".into() } else { format!("All {n} pins have a pad, and every pad has a pin.") }, None);
    }
    if !d.no_pad.is_empty() {
        said(ui, Mark::Warning, &format!("{} no pad: {}.", have(d.no_pad.len(), "pin"), few(&d.no_pad)), None);
    }
    if !d.no_pin.is_empty() {
        said(ui, Mark::Warning, &format!("{} no pin: {}.", have(d.no_pin.len(), "pad"), few(&d.no_pin)), None);
    }
    if let Some((_, text)) = &d.twin {
        c.compare ^= said(ui, Mark::Warning, text, Some(if c.compare { "Hide" } else { "Compare" }));
    }
    let users = match (d.parts.len(), matches!(c.target, Target::Part(_))) {
        (0, _) => "No other part uses it.".to_string(),
        (_, true) => format!("Also used by {}.", names(&d.parts)),
        (_, false) => format!("Used by {}.", names(&d.parts)),
    };
    ui.add(Label::new(RichText::new(users).color(t.text_dim)).wrap());
}
