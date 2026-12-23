//! The schematic Properties panel with nothing selected, as in Altium: the Selection Filter and
//! Snap Options with Snap Distance. The filter is read by clicks and box selection; Grids is View >
//! Grids > Toggle Snap Grid, and Objects and Snap Distance are the electrical grid of Preferences.

use super::sel_filter::{self, on};
use super::{Shell, prefs, viewcmds};
use crate::view;
use coppercraft_model::geom::{Coord, Point};
use coppercraft_model::sch;
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};

/// The Selection Filter buttons, in Altium's order. A bit of [`filter`] per button.
pub const OBJECTS: [&str; 12] = ["Components", "Wires", "Buses", "Sheet Symbols", "Sheet Entries", "Net Labels", "Parameters", "Ports", "Power Ports", "Texts", "Drawing Objects", "Other"];
pub const ALL: u16 = sel_filter::all(OBJECTS.len());
/// The "Sheet Entries" button.
const ENTRIES: usize = 4;
static FILTER: AtomicU16 = AtomicU16::new(ALL);

/// The Selection Filter: bit `i` on means objects of `OBJECTS[i]` can be picked.
pub fn filter() -> u16 {
    FILTER.load(Relaxed)
}

/// Whether sheet entries can be picked.
pub fn entries_pickable() -> bool {
    on(filter(), ENTRIES)
}

/// The Selection Filter button a schematic item belongs to (an index into [`OBJECTS`]).
pub fn object_of(k: &sch::Kind) -> usize {
    use sch::Kind::*;
    match k {
        Component(_) => 0,
        Wire { .. } => 1,
        Bus { .. } | BusEntry { .. } => 2,
        SheetSymbol(_) => 3,
        NetLabel(_) => 5,
        ParameterSet(_) => 6,
        Port(_) => 7,
        PowerPort(_) => 8,
        Text(_) | TextFrame(_) => 9,
        Shape(_) | Image(_) => 10,
        Junction { .. } | NoErc { .. } | HarnessConnector(_) | SignalHarness { .. } | CompileMask { .. } | Blanket(_) => 11,
    }
}

/// The item at `q` that the filter `f` lets through.
pub fn pick(s: &sch::Sheet, q: Point, tol: Coord, f: u16) -> Option<u64> {
    view::pick_sheet_where(s, q, tol, &|i| f == ALL || on(f, object_of(&i.kind)))
}

/// Keep the ids of `ids` that the filter `f` lets through.
pub fn retain(s: &sch::Sheet, ids: &mut Vec<u64>, f: u16) {
    if f != ALL {
        ids.retain(|id| s.items.iter().find(|i| i.id.0 == *id).is_none_or(|i| on(f, object_of(&i.kind))));
    }
}

const RANGES: [(Coord, &str); 5] = [(254_000, "10 mil"), (508_000, "20 mil"), (1_016_000, "40 mil"), (1_524_000, "60 mil"), (2_032_000, "80 mil")];

impl Shell {
    /// Dev hook from COPPERCRAFT_PANELS: `sf:off=Components+Ports` turns Selection Filter buttons off.
    pub(super) fn sf_dev(&mut self, arg: &str) {
        match arg.split_once('=') {
            Some(("off", list)) => {
                for name in list.split('+') {
                    if let Err(e) = sel_filter::turn_off(&OBJECTS, &FILTER, name) {
                        self.messages.push(format!("sf: {e}"));
                    }
                }
            }
            _ => self.messages.push(format!("sf: unknown dev hook {arg}")),
        }
    }

    /// Selection Filter and Snap Options, under the sheet's Document Options.
    pub(super) fn sch_doc_props(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Selection Filter").default_open(true).show(ui, |ui| sel_filter::buttons(ui, &OBJECTS, &FILTER));
        egui::CollapsingHeader::new("Snap Options").default_open(true).show(ui, |ui| {
            let mut grids = viewcmds::sheet_snap_on();
            if ui.checkbox(&mut grids, "Grids").on_hover_text("Points land on the snap grid").changed() {
                viewcmds::set_sheet_snap(grids);
            }
            let range = prefs::elec_range_setting();
            let mut objects = prefs::elec_range() > 0;
            if ui.checkbox(&mut objects, "Objects hotspots").on_hover_text("Jump onto a nearby pin end, wire or port").changed() {
                let _ = prefs::set_elec_grid(objects);
            }
            ui.horizontal(|ui| {
                ui.label("Snap Distance");
                let name = RANGES.iter().find(|r| r.0 == range).map_or("40 mil", |r| r.1);
                egui::ComboBox::from_id_salt("sch-snap-distance").selected_text(name).show_ui(ui, |ui| {
                    for (v, label) in RANGES {
                        if ui.selectable_label(v == range, label).clicked() {
                            let _ = prefs::set_elec_range(v);
                        }
                    }
                });
            });
            ui.checkbox(&mut self.ssnap.guides, "Guides").on_hover_text("Jump onto the sheet's guide lines (add one with sch.guide.add)");
            ui.checkbox(&mut self.ssnap.axes, "Axes").on_hover_text("Line up with a nearby pin end, wire end or port along x or y");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::geom::pt;

    #[test]
    fn the_filter_decides_what_a_click_or_box_can_pick() {
        let wire = sch::Item { id: coppercraft_model::Id(1), origin: None, style: Default::default(), kind: sch::Kind::Wire { points: vec![pt(0, 0), pt(10_000_000, 0)], style: Default::default() } };
        let junction = sch::Item { id: coppercraft_model::Id(2), origin: None, style: Default::default(), kind: sch::Kind::Junction { at: pt(5_000_000, 0) } };
        let sheet = sch::Sheet { items: vec![wire.into(), junction.into()], ..Default::default() };
        let q = pt(5_000_000, 0);
        // Everything on: the junction wins on top of the wire.
        assert_eq!(pick(&sheet, q, 100_000, ALL), Some(2));
        let only = |name: &str| 1u16 << OBJECTS.iter().position(|o| *o == name).unwrap();
        assert_eq!(pick(&sheet, q, 100_000, only("Wires")), Some(1));
        assert_eq!(pick(&sheet, q, 100_000, only("Components")), None);
        let mut ids = vec![1, 2];
        retain(&sheet, &mut ids, only("Other"));
        assert_eq!(ids, vec![2]);
    }
}
