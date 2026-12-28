//! Preferences > Layer Colors: the board's colour set, and the layers given a colour of their own.
//! Each set keeps its own: going to another set and back changes none of them.

use super::super::Shell;
use super::{Prefs, get, store};
use crate::view::{self, ColorSet};
use coppercraft_model::pcb::Layer;
use egui::{Color32, RichText};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The colours the user gave layers of one set, by layer name ("Top Layer"), as 0xRRGGBB.
pub type Changed = BTreeMap<String, u32>;

/// What `f` reads from the preferences in use, without a copy of them: drawing asks many times a frame.
fn with<R>(f: impl FnOnce(&Prefs) -> R) -> R {
    if !cfg!(test)
        && let Ok(g) = super::PREFS.read()
        && let Some(p) = g.as_ref()
    {
        return f(p);
    }
    f(&get())
}

/// The colour set boards are drawn in.
pub fn board_colors() -> ColorSet {
    with(|p| p.board_colors)
}

pub fn set_board_colors(set: ColorSet) -> Result<(), String> {
    let mut p = get();
    p.board_colors = set;
    store(&p)
}

/// The colour the user gave the layer named `name` in the set in use, if they changed it.
pub fn layer_color(name: impl FnOnce() -> String) -> Option<u32> {
    with(|p| Some(p.changed()).filter(|c| !c.is_empty()).and_then(|c| c.get(&name()).copied()))
}

/// Draw layer `l` in `color` from now on, while the set in use is.
pub fn set_layer_color(l: Layer, copper: usize, color: Color32) -> Result<(), String> {
    let mut p = get();
    p.recolor(l, copper, color);
    store(&p)
}

impl Prefs {
    /// The layers changed by hand in the set in use.
    pub fn changed(&self) -> &Changed {
        &self.layer_colors[self.board_colors as usize]
    }

    fn changed_mut(&mut self) -> &mut Changed {
        &mut self.layer_colors[self.board_colors as usize]
    }

    /// Give layer `l` a colour in the set in use; the set's own colour is no change.
    fn recolor(&mut self, l: Layer, copper: usize, color: Color32) {
        let name = view::layer_name(l, copper);
        if color == self.board_colors.palette().layer(l, copper) {
            self.changed_mut().remove(&name);
        } else {
            self.changed_mut().insert(name, u32::from_be_bytes([0, color.r(), color.g(), color.b()]));
        }
    }
}

/// Where the changes made in `set` are saved. The Classic set has the key from before there were sets.
fn key(set: ColorSet) -> String {
    if set == ColorSet::Classic { "layer_colors".into() } else { format!("layer_colors_{}", set.id()) }
}

pub(super) fn read(v: &Value) -> [Changed; 4] {
    let color = |c: &Value| u32::from_str_radix(c.as_str()?.trim_start_matches('#'), 16).ok();
    ColorSet::ALL.map(|set| v[key(set)].as_object().map(|m| m.iter().filter_map(|(k, c)| Some((k.clone(), color(c)?))).collect()).unwrap_or_default())
}

pub(super) fn write(p: &Prefs, out: &mut Value) {
    out["board_colors"] = json!(p.board_colors.id());
    for (set, changed) in ColorSet::ALL.into_iter().zip(&p.layer_colors) {
        if set == ColorSet::Classic || !changed.is_empty() {
            out[key(set)] = changed.iter().map(|(k, c)| (k.clone(), json!(format!("#{c:06X}")))).collect::<Map<_, _>>().into();
        }
    }
}

impl Shell {
    pub(super) fn colors_page(&mut self, ui: &mut egui::Ui, p: &mut Prefs) {
        let t = solidcraft_theme::Tokens::get();
        ui.label(RichText::new("Layer Colors").size(t.font_heading).strong());
        ui.label(RichText::new("The colours a board is drawn in. They change the screen only, not exports or the 3D view.").color(t.form_dim));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Board Colors");
            egui::ComboBox::from_id_salt("prefs-board-colors").selected_text(p.board_colors.title()).show_ui(ui, |ui| {
                for set in ColorSet::ALL {
                    ui.selectable_value(&mut p.board_colors, set, set.title());
                }
            });
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Click a swatch to change one layer. Each set keeps its own changes.").color(t.form_dim));
        ui.add_space(4.0);
        // The open board's layers, else a 4-layer board's, so the mid layers are there to set.
        let copper = self.board_index().and_then(|i| self.session.project.boards.get(i)).map_or(4, |b| b.stack.copper_count()).max(2);
        let mut layers: Vec<Layer> = self.layers.iter().map(|l| l.id).collect();
        if self.board_index().is_none() {
            layers = (0..copper as u8).map(Layer::Copper).chain(layers.into_iter().filter(|l| !matches!(l, Layer::Copper(_)))).collect();
        }
        if ui.add_enabled(!p.changed().is_empty(), egui::Button::new("Reset All")).on_hover_text("Every layer back to the set's own colour").clicked() {
            p.changed_mut().clear();
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(ui.available_height() - 8.0).auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("prefs-colors").num_columns(3).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for l in layers {
                    let name = view::layer_name(l, copper);
                    let changed = p.changed().get(&name).copied();
                    let mut c = changed.map_or_else(|| p.board_colors.palette().layer(l, copper), view::rgb);
                    ui.label(&name);
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        p.recolor(l, copper, c);
                    }
                    if changed.is_none() {
                        ui.label(RichText::new("default").color(t.form_dim).small());
                    } else if ui.small_button("Reset").clicked() {
                        p.changed_mut().remove(&name);
                    }
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color32 = Color32::from_rgb(0x12, 0x34, 0x56);

    /// Colours changed by hand stay with their set: another set is drawn as it is, and going back
    /// brings them back. Both are there after a restart.
    #[test]
    fn colours_changed_by_hand_survive_going_to_another_set_and_back() {
        let top = || view::layer_color(Layer::Copper(0), 4);
        let own = ColorSet::ALL.map(|s| s.palette().layer(Layer::Copper(0), 4));
        assert_eq!((board_colors(), top()), (ColorSet::Classic, own[0]));
        set_layer_color(Layer::Copper(0), 4, RED).unwrap();
        assert_eq!(top(), RED);
        for set in &ColorSet::ALL[1..] {
            set_board_colors(*set).unwrap();
            assert_eq!(top(), own[*set as usize], "{}", set.title());
        }
        set_layer_color(Layer::Copper(0), 4, Color32::WHITE).unwrap();
        set_board_colors(ColorSet::Classic).unwrap();
        assert_eq!(top(), RED);
        let back = super::super::from_json(&super::super::to_json(&get()));
        assert!(back == get());
        set_board_colors(ColorSet::Daylight).unwrap();
        assert_eq!(top(), Color32::WHITE);
        // The set's own colour picked again is no change.
        set_layer_color(Layer::Copper(0), 4, own[3]).unwrap();
        assert!(get().changed().is_empty());
    }

    /// Preferences written before there were sets, or by a later version, open in the Classic set.
    #[test]
    fn everyone_starts_with_the_classic_set() {
        let old = super::super::from_json(&json!({"layer_colors": {"Top Layer": "#123456"}}));
        assert_eq!((old.board_colors, old.changed().get("Top Layer")), (ColorSet::Classic, Some(&0x123456)));
        assert_eq!(super::super::from_json(&json!({"board_colors": "sunset"})).board_colors, ColorSet::Classic);
    }

    /// Open boards do not wait to be drawn afresh: the next frame has the colours in use now.
    #[test]
    fn an_open_board_takes_a_new_set_at_once() {
        let daylight = ColorSet::Daylight.palette();
        let mut layers = vec![Layer::Copper(0), Layer::Copper(1), Layer::TopOverlay]
            .into_iter()
            .map(|id| super::super::super::Layer { name: "", id, color: daylight.layer(id, 2), visible: true })
            .collect::<Vec<_>>();
        super::super::super::recolor_layers(&egui::Context::default(), &mut layers, 2);
        assert!(layers.iter().all(|l| l.color == ColorSet::Classic.palette().layer(l.id, 2)));
    }
}
