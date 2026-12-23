//! Schematic preferences that live outside the big dialog file: the editing settings kept in
//! [`SchEdit`], and the pages drawn field by field from panel_fields.txt.

use super::super::{panel_fields, soon};
#[cfg(test)]
use super::store;
use super::{ELEC_RANGES, Prefs, SHEET_GRIDS, choose, get};
use coppercraft_model::geom::Coord;
use serde_json::{Value, json};

/// Schematic editing settings.
#[derive(Clone, PartialEq)]
pub struct SchEdit {
    /// Reset Parts Designators On Paste: parts pasted on a sheet get `R?` (else they keep R7).
    /// Default off, unverified against Altium: its docs give no default.
    pub reset_designators: bool,
    /// Break Wire's Cutting Length: the whole segment, `break_multiple` times the sheet grid, or
    /// `break_fixed` units of 10 mil.
    pub break_length: Cut,
    pub break_multiple: u32,
    pub break_fixed: u32,
    /// Show Cutter Box and Show Extremity Markers. The Break Wire defaults (Snap Grid Size
    /// Multiple x2, both On Wire) are unverified against Altium: its docs give none.
    pub break_box: Show,
    pub break_ends: Show,
}

/// Break Wire's Cutting Length choices.
#[derive(Clone, Copy, PartialEq)]
pub enum Cut {
    Segment,
    Grid,
    Fixed,
}

/// When Break Wire shows its cutter box or extremity markers.
#[derive(Clone, Copy, PartialEq)]
pub enum Show {
    Never,
    Always,
    OnWire,
}

const CUTS: [(Cut, &str); 3] = [(Cut::Segment, "segment"), (Cut::Grid, "grid"), (Cut::Fixed, "fixed")];
const SHOWS: [(Show, &str); 3] = [(Show::Never, "never"), (Show::Always, "always"), (Show::OnWire, "on_wire")];
const SHOW_LABELS: [(Show, &str); 3] = [(Show::Never, "Never"), (Show::Always, "Always"), (Show::OnWire, "On Wire")];

impl Default for SchEdit {
    fn default() -> Self {
        Self { reset_designators: false, break_length: Cut::Grid, break_multiple: 2, break_fixed: 10, break_box: Show::OnWire, break_ends: Show::OnWire }
    }
}

/// The value stored under `key`, if it is one of `names`.
fn named<T: Copy>(v: &Value, key: &str, names: &[(T, &str)], default: T) -> T {
    v[key].as_str().and_then(|s| names.iter().find(|n| n.1 == s)).map_or(default, |n| n.0)
}

fn name_of<T: PartialEq + Copy>(value: T, names: &[(T, &'static str)]) -> &'static str {
    names.iter().find(|n| n.0 == value).map_or("", |n| n.1)
}

pub(super) fn read(v: &Value) -> SchEdit {
    let d = SchEdit::default();
    let count = |key: &str, range: std::ops::RangeInclusive<u64>, default: u32| v[key].as_u64().filter(|m| range.contains(m)).map_or(default, |m| m as u32);
    SchEdit {
        reset_designators: v["reset_parts_designators_on_paste"].as_bool().unwrap_or(d.reset_designators),
        break_length: named(v, "break_wire_cutting_length", &CUTS, d.break_length),
        break_multiple: count("break_wire_grid_multiple", 2..=10, d.break_multiple),
        break_fixed: count("break_wire_fixed_length", 1..=1000, d.break_fixed),
        break_box: named(v, "break_wire_show_cutter_box", &SHOWS, d.break_box),
        break_ends: named(v, "break_wire_show_extremity_markers", &SHOWS, d.break_ends),
    }
}

pub(super) fn write(p: &SchEdit, out: &mut Value) {
    out["reset_parts_designators_on_paste"] = json!(p.reset_designators);
    out["break_wire_cutting_length"] = json!(name_of(p.break_length, &CUTS));
    out["break_wire_grid_multiple"] = json!(p.break_multiple);
    out["break_wire_fixed_length"] = json!(p.break_fixed);
    out["break_wire_show_cutter_box"] = json!(name_of(p.break_box, &SHOWS));
    out["break_wire_show_extremity_markers"] = json!(name_of(p.break_ends, &SHOWS));
}

/// How much Break Wire cuts out: None for the whole segment under the cursor, else a length.
pub fn break_gap() -> Option<Coord> {
    let p = get();
    match p.sch.break_length {
        Cut::Segment => None,
        Cut::Fixed => Some(p.sch.break_fixed as Coord * 254_000),
        Cut::Grid => Some(p.sch.break_multiple as Coord * super::sheet_grid()),
    }
}

/// Break Wire's Show Cutter Box and Show Extremity Markers.
pub fn break_show() -> (Show, Show) {
    let p = get();
    (p.sch.break_box, p.sch.break_ends)
}

#[cfg(test)]
pub fn set_break_wire(length: Cut, show: (Show, Show)) {
    let mut p = get();
    (p.sch.break_length, p.sch.break_box, p.sch.break_ends) = (length, show.0, show.1);
    let _ = store(&p);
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

/// A Schematic preferences page (`grids`, `break_wire`): every field of its panel_fields.txt kind in Altium's
/// order, the built ones as controls and the rest greyed.
pub(super) fn controls(ui: &mut egui::Ui, p: &mut Prefs, page: &str) {
    let Some(kind) = panel_fields::kind(&format!("prefs.schematic.{page}")) else { return };
    for (title, fields) in &kind.sections {
        if !title.is_empty() {
            soon::section(ui, title);
        }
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
                    "Snap To Segment" => {
                        ui.radio_value(&mut p.sch.break_length, Cut::Segment, "Cut the whole segment under the cursor");
                    }
                    "Snap Grid Size Multiple" => {
                        ui.radio_value(&mut p.sch.break_length, Cut::Grid, "");
                        ui.add(egui::DragValue::new(&mut p.sch.break_multiple).range(2..=10).prefix("x "));
                        ui.label(format!("the snap grid ({} mil)", p.sch.break_multiple as Coord * p.sheet_grid / 25_400));
                    }
                    "Fixed Length" => {
                        ui.radio_value(&mut p.sch.break_length, Cut::Fixed, "");
                        ui.add(egui::DragValue::new(&mut p.sch.break_fixed).range(1..=1000));
                        ui.label(format!("units of 10 mil ({} mil)", p.sch.break_fixed * 10));
                    }
                    "Show Cutter Box" => choose(ui, "prefs-break-box", &mut p.sch.break_box, &SHOW_LABELS),
                    "Show Extremity Markers" => choose(ui, "prefs-break-ends", &mut p.sch.break_ends, &SHOW_LABELS),
                    _ => {}
                }
            });
        }
    }
}
