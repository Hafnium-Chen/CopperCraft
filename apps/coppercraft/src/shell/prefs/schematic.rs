//! Schematic preferences that live outside the big dialog file: the editing settings kept in
//! [`SchEdit`], and the pages drawn field by field from panel_fields.txt.

use super::super::{panel_fields, soon};
#[cfg(test)]
use super::store;
use super::{ELEC_RANGES, Prefs, SHEET_GRIDS, choose, get};
use serde_json::{Value, json};

/// Schematic editing settings.
#[derive(Clone, PartialEq, Default)]
pub struct SchEdit {
    /// Reset Parts Designators On Paste: parts pasted on a sheet get `R?` (else they keep R7).
    /// Default off, unverified against Altium: its docs give no default.
    pub reset_designators: bool,
}

pub(super) fn read(v: &Value) -> SchEdit {
    let d = SchEdit::default();
    SchEdit { reset_designators: v["reset_parts_designators_on_paste"].as_bool().unwrap_or(d.reset_designators) }
}

pub(super) fn write(p: &SchEdit, out: &mut Value) {
    out["reset_parts_designators_on_paste"] = json!(p.reset_designators);
}

/// Whether parts pasted on a sheet get `R?` (Reset Parts Designators On Paste).
pub fn reset_designators() -> bool {
    get().sch.reset_designators
}

/// Turn Reset Parts Designators On Paste on or off, and remember it.
#[cfg(test)]
pub fn set_reset_designators(on: bool) -> Result<(), String> {
    let mut p = get();
    p.sch.reset_designators = on;
    store(&p)
}

/// A Schematic preferences page (`grids`): every field of its panel_fields.txt kind in Altium's
/// order, the built ones as controls and the rest greyed.
pub(super) fn controls(ui: &mut egui::Ui, p: &mut Prefs, page: &str) {
    let Some(kind) = panel_fields::kind(&format!("prefs.schematic.{page}")) else { return };
    for (title, fields) in &kind.sections {
        soon::section(ui, title);
        for (label, built) in fields {
            if !built {
                soon::field_row(ui, label);
                continue;
            }
            ui.horizontal(|ui| {
                ui.add_sized([135.0, ui.spacing().interact_size.y], egui::Label::new(label.as_str()));
                match label.as_str() {
                    "Visible Grid" => {
                        ui.checkbox(&mut p.sheet_grid_visible, "Draw the grid lines on sheets");
                    }
                    "Snap Grid" => choose(ui, "prefs-sheet-grid", &mut p.sheet_grid, &SHEET_GRIDS),
                    "Electrical Grid" => {
                        ui.checkbox(&mut p.elec_grid, "Jump to pin ends and wires nearby (Shift+E)");
                    }
                    "Electrical Grid Range" => choose(ui, "prefs-elec-range", &mut p.elec_range, &ELEC_RANGES),
                    "Primary" => {
                        ui.add(egui::DragValue::new(&mut p.auto_primary).range(-1000..=1000));
                        ui.weak("net labels, ports, sheet entries; negative counts down");
                    }
                    "Secondary" => {
                        ui.add(egui::DragValue::new(&mut p.auto_secondary).range(-1000..=1000));
                        ui.weak("pin numbers in the part editor");
                    }
                    _ => {}
                }
            });
        }
    }
}
