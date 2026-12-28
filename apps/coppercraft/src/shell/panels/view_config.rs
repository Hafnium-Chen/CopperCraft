//! View Configuration as in Altium: a Layers & Colors tab (layer sets, layers by group with an eye
//! and a colour each, system colours) and a View Options tab (single layer mode, object visibility
//! and transparency, net names). On a schematic, what the sheet shows.

use super::SINGLE_MODES;
use super::params::eye;
use crate::shell::eco::view::bold;
use crate::shell::panel_parts::{CONTROL, empty, field, fold, section};
use crate::shell::panel_rows::{ROW, TEXT, line_text};
use crate::shell::prop_rows::{dropdown_in, segmented_in, toggle_in};
use crate::shell::soon::field_row;
use crate::shell::{DocKind, Shell, prefs};
use crate::view;
use coppercraft_model::pcb;
use egui::{Align, Color32, FontId, Sense, Stroke, StrokeKind, Ui, vec2};
use solidcraft_theme::Tokens;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The layer groups, in Altium's order.
pub(super) const LAYER_GROUPS: [&str; 6] = ["Signal Layers", "Plane Layers", "Mechanical Layers", "Overlay Layers", "Mask and Paste Layers", "Other Layers"];

/// The slot of layer `l` in [`LAYER_GROUPS`].
pub(super) fn layer_group(l: pcb::Layer) -> usize {
    use pcb::Layer::*;
    match l {
        Copper(_) => 0,
        Plane(_) => 1,
        Mechanical(_) => 2,
        TopOverlay | BottomOverlay => 3,
        TopPaste | BottomPaste | TopSolder | BottomSolder => 4,
        KeepOut | DrillGuide | DrillDrawing | MultiLayer => 5,
    }
}

/// Altium's built-in layer sets.
const LAYER_SETS: [&str; 5] = ["All Layers", "Signal Layers", "Plane Layers", "Non-Signal Layers", "Mechanical Layers"];

/// Whether layer set `set` (by [`LAYER_SETS`]) shows layer `l`. Copper sets keep the
/// multi-layer pads and vias.
pub(super) fn in_set(set: usize, l: pcb::Layer) -> bool {
    use pcb::Layer::*;
    match set {
        0 => true,
        1 => matches!(l, Copper(_) | MultiLayer),
        2 => matches!(l, Plane(_) | MultiLayer),
        3 => !matches!(l, Copper(_) | Plane(_)),
        _ => matches!(l, Mechanical(_)),
    }
}

/// One row of controls, each centred on the height of a list row.
fn line<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(Align::Center)));
    child.spacing_mut().item_spacing.x = 6.0;
    add(&mut child)
}

/// A layer's colour, small as in the layer tabs; a click opens the picker. True when it changed.
fn colour(ui: &mut Ui, now: &mut Color32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Layer colour"));
    let t = Tokens::get();
    ui.painter().rect(r.shrink(1.0), 2.0, *now, Stroke::new(1.0, if resp.hovered() || resp.has_focus() { t.accent } else { t.control_border }), StrokeKind::Outside);
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Change the colour");
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| egui::color_picker::color_picker_color32(ui, now, egui::color_picker::Alpha::Opaque)).is_some_and(|r| r.inner)
}

fn switches(ui: &mut Ui, flags: &[(&AtomicBool, &str, &str)]) {
    for (flag, label, tip) in flags {
        if let Some(on) = toggle_in(ui, ROW, label, tip, flag.load(Relaxed)) {
            flag.store(on, Relaxed);
        }
    }
}

/// One of a few choices in a menu; gives the one picked.
fn choice(ui: &mut Ui, width: f32, now: Option<usize>, names: &[&str]) -> Option<usize> {
    let mut pick = None;
    dropdown_in(ui, vec2(width, CONTROL), now.map_or("Custom", |i| names[i]), |ui| {
        for (i, name) in names.iter().enumerate() {
            if ui.selectable_label(now == Some(i), *name).clicked() {
                pick = Some(i);
                ui.close();
            }
        }
    });
    pick
}

impl Shell {
    pub(super) fn pn_view_config(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        if self.kind() == DocKind::Schematic {
            return self.vc_sheet(ui);
        }
        if self.kind() != DocKind::Pcb {
            return empty(ui, "", "Open a schematic or PCB document", |_| {});
        }
        let tabs = [(0, "Layers & Colors", "Which layers show, and in what colour"), (1, "View Options", "Single layer mode, objects and net names")];
        if let Some(tab) = segmented_in(ui, vec2(ui.available_width(), CONTROL), self.pn.show.tab, &tabs) {
            self.pn.show.tab = tab;
        }
        ui.add_space(4.0);
        if self.pn.show.tab == 1 { self.vc_options(ui) } else { self.vc_layers(ui) }
    }

    /// On a schematic: show or hide what is on the sheet.
    fn vc_sheet(&mut self, ui: &mut Ui) {
        section(ui, "View Options", None, None);
        if let Some(grid) = toggle_in(ui, ROW, "Visible Grid", "The sheet's grid", prefs::sheet_grid_visible())
            && let Err(e) = prefs::set_sheet_grid_visible(grid)
        {
            self.messages.push(e);
        }
        switches(ui, &[
            (&view::SHOW_PIN_NUMBERS, "Pin Numbers", "The number beside each pin"),
            (&view::SHOW_PIN_NAMES, "Pin Names", "The name inside the part body"),
            (&view::SHOW_HIDDEN_PINS, "Hidden Pins", "Pins a part normally does not draw, such as some power pins"),
            (&view::SHOW_PARAMETERS, "Parameters", "The parameters written beside parts and directives (designators and comments stay)"),
            (&view::SHOW_HIDDEN_FIELDS, "Hidden Parameters", "Every parameter of each part, under it"),
            (&view::SHOW_NO_ERC, "No ERC Markers", "The crosses that silence the electrical rules check"),
            (&view::SHOW_DIRECTIVES, "Directives", "Parameter sets, blankets and compile masks"),
            (&view::SHOW_COMPILE_MASKS, "Compile Masks", "The boxes that keep part of a sheet out of the netlist, with Directives on"),
            (&view::SHOW_DIFF_PAIRS, "Differential Pairs", "The marks that make two nets a differential pair, with Directives on"),
            (&view::SHOW_NET_COLORS, "Net Colors", "Colour each net's wires"),
        ]);
        ui.weak("This changes the screen only, not exports or checks.");
    }

    fn vc_layers(&mut self, ui: &mut Ui) {
        let sets = view::ColorSet::ALL;
        let now = sets.iter().position(|s| *s == prefs::board_colors());
        if let Some(i) = field(ui, "Board Colors", "The colours boards are drawn in, on this computer only", |ui, width| choice(ui, width, now, &sets.map(view::ColorSet::title)))
            && let Err(e) = prefs::set_board_colors(sets[i])
        {
            self.messages.push(e);
        }
        let current = (0..LAYER_SETS.len()).find(|&i| self.layers.iter().all(|l| l.visible == in_set(i, l.id)));
        if let Some(i) = field(ui, "Layer Sets", "Show the layers of one kind", |ui, width| choice(ui, width, current, &LAYER_SETS)) {
            self.layers.iter_mut().for_each(|l| l.visible = in_set(i, l.id));
        }
        if let Some(on) = toggle_in(ui, ROW, "Used layers only", "List only the layers that have objects on them, and the current layer", self.pn.show.used_only) {
            self.pn.show.used_only = on;
        }
        let active = self.active_layer;
        let used = self.pn.show.used_only.then(|| self.board_cache.used_layers());
        let mut make_current = None;
        let copper = self.copper_count();
        for (g, title) in LAYER_GROUPS.iter().enumerate() {
            let listed = |i: usize, id| i == active || id == pcb::Layer::MultiLayer || used.as_ref().is_none_or(|u| u.contains(&id));
            let rows: Vec<usize> = (0..self.layers.len()).filter(|&i| layer_group(self.layers[i].id) == g && listed(i, self.layers[i].id)).collect();
            if rows.is_empty() {
                continue;
            }
            let all_on = rows.iter().all(|&i| self.layers[i].visible);
            let mut turn = false;
            fold(ui, ("vc_group", g), title, Some(rows.len()), true, |ui| turn = eye(ui, all_on, "Show or hide every layer in the group"), |ui| {
                for &i in &rows {
                    let (clicked, recoloured) = layer_row(ui, &mut self.layers[i], i == active);
                    if clicked {
                        make_current = Some(i);
                    }
                    if recoloured && let Err(e) = prefs::set_layer_color(self.layers[i].id, copper, self.layers[i].color) {
                        self.messages.push(e);
                    }
                }
            });
            if turn {
                rows.iter().for_each(|&i| self.layers[i].visible = !all_on);
            }
        }
        if let Some(i) = make_current {
            self.active_layer = i;
        }
        if crate::shell::soon::shown() {
            section(ui, "System Colors", None, None);
        }
        ["Connection Lines", "Selections", "Default Grid Color", "Board Line Color", "Board Area Color", "Workspace Color"].iter().for_each(|name| field_row(ui, name));
    }

    fn vc_options(&mut self, ui: &mut Ui) {
        let s = &mut self.pn.show;
        section(ui, "General Settings", None, None);
        if let Some(i) = field(ui, "Single Layer Mode", "Shift+S goes to the next mode", |ui, width| choice(ui, width, Some(s.single_mode()), &SINGLE_MODES)) {
            s.set_single_mode(i);
        }
        if let Some(on) = toggle_in(ui, ROW, &format!("Dim inactive layers ({:.0}%)", super::DIM * 100.0), "Draw every other copper, mask and paste layer faintly so the current one stands out", s.dim) {
            s.dim = on;
        }
        section(ui, "Object Visibility", None, None);
        for (i, name) in view::OBJECT_KINDS.iter().enumerate() {
            object_row(ui, &mut s.kinds[i], name, Some(i));
        }
        object_row(ui, &mut s.rats, "Connection Lines", None);
        let mut bodies = view::SHOW_BODIES.load(Relaxed);
        object_row(ui, &mut bodies, "3D Bodies", None);
        view::SHOW_BODIES.store(bodies, Relaxed);
        ["Rooms", "Coordinates", "Points"].iter().for_each(|name| field_row(ui, name));
        section(ui, "Additional Options", None, None);
        switches(ui, &[
            (&view::SHOW_PAD_NETS, "Show Pad Nets", "The net on each pad"),
            (&view::SHOW_PAD_NUMBERS, "Show Pad Numbers", "The number on each pad"),
            (&view::SHOW_VIA_NETS, "Show Via Nets", "The net on each via"),
            (&view::SHOW_TRACK_NETS, "Net Names on Tracks", "The net along each track"),
            (&view::SHOW_SPECIAL, "Special Strings", "Text such as .Layer_Name as what it stands for"),
        ]);
        ["Test Point Markers", "Status Info"].iter().for_each(|name| field_row(ui, name));
    }
}

/// An eye, the colour and the name of a layer. Whether the name was clicked, to make it current, and
/// whether it was given another colour.
fn layer_row(ui: &mut Ui, l: &mut crate::shell::Layer, current: bool) -> (bool, bool) {
    line(ui, |ui| {
        let t = Tokens::get();
        let row = ui.max_rect();
        let resp = ui.interact(row, ui.scope_id().with(("layer", l.name)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, current, l.name));
        if current || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(row, 0.0, if current { t.accent_soft } else { t.hover });
        }
        ui.add_space(14.0);
        if eye(ui, l.visible, "Show or hide the layer") {
            l.visible = !l.visible;
        }
        let recoloured = colour(ui, &mut l.color);
        let font = if current { bold(ui, TEXT) } else { FontId::proportional(TEXT) };
        line_text(ui, ui.available_rect_before_wrap(), Align::Min, l.name, font, t.form_ink);
        (resp.on_hover_text("Make current").clicked(), recoloured)
    })
}

/// An eye, a kind of object, then its transparency over the rest of the width.
fn object_row(ui: &mut Ui, on: &mut bool, name: &str, slot: Option<usize>) {
    line(ui, |ui| {
        if eye(ui, *on, "Show or hide them") {
            *on = !*on;
        }
        let (r, _) = ui.allocate_exact_size(vec2(if slot.is_some() { 84.0 } else { ui.available_width() }, ROW), Sense::hover());
        line_text(ui, r, Align::Min, name, FontId::proportional(TEXT), Tokens::get().form_ink);
        let Some(i) = slot else { return };
        ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(40.0);
        ui.spacing_mut().interact_size.y = ROW - 2.0;
        ui.style_mut().override_font_id = Some(FontId::proportional(TEXT));
        let mut v = view::OPACITY[i].load(Relaxed);
        if ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%")).on_hover_text("Transparency: how strongly they are drawn").changed() {
            view::OPACITY[i].store(v, Relaxed);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{LAYER_GROUPS, in_set, layer_group};
    use coppercraft_model::pcb::Layer::*;

    /// Every layer sits in one of View Configuration's groups, and the layer sets pick the
    /// layers Altium's do.
    #[test]
    fn layers_group_and_sets_choose_like_altium() {
        let layers = crate::shell::default_layers();
        assert!(layers.iter().all(|l| layer_group(l.id) < LAYER_GROUPS.len()));
        assert_eq!(LAYER_GROUPS[layer_group(Copper(1))], "Signal Layers");
        assert_eq!(LAYER_GROUPS[layer_group(Plane(1))], "Plane Layers");
        assert_eq!(LAYER_GROUPS[layer_group(BottomOverlay)], "Overlay Layers");
        assert_eq!(LAYER_GROUPS[layer_group(TopSolder)], "Mask and Paste Layers");
        assert_eq!(LAYER_GROUPS[layer_group(KeepOut)], "Other Layers");
        assert!(layers.iter().all(|l| in_set(0, l.id)));
        assert!(in_set(1, Copper(0)) && in_set(1, MultiLayer) && !in_set(1, TopOverlay));
        assert!(in_set(3, TopOverlay) && !in_set(3, Copper(1)));
        assert!(in_set(4, Mechanical(1)) && !in_set(4, KeepOut));
    }
}
