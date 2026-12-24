//! What the Components panel lists: its filters, its Source / Kind folders and its duplicate tag.

use crate::shell::Shell;
use crate::shell::prop_rows as rows;
use coppercraft_parts::{Filter, Part, Trust};
use egui::{Ui, vec2};

/// `parts` in folders, sorted by name, with the parts of each in the order they came.
pub(super) fn folders<T>(parts: impl IntoIterator<Item = T>, name: impl Fn(&T) -> String) -> Vec<(String, Vec<T>)> {
    let mut v: std::collections::BTreeMap<String, Vec<T>> = Default::default();
    for p in parts {
        v.entry(name(&p)).or_default().push(p);
    }
    v.into_iter().collect()
}

/// Whether `part` gets the "dup MPN" tag: another part with a different id has its MPN.
pub(super) fn repeats_mpn(part: &Part, shared: &std::collections::HashSet<String>) -> bool {
    let m = part.mpn.trim();
    !m.is_empty() && shared.contains(&m.to_lowercase())
}

const KINDS: [&str; 11] = ["Resistor", "Capacitor", "Inductor", "Ferrite", "Diode", "Transistor", "IC", "Crystal", "Connector", "Switch", "Fuse"];
const TRUST: [(Option<Trust>, &str); 4] = [(None, "Any status"), (Some(Trust::Verified), "Verified"), (Some(Trust::ReferenceChecked), "Reference-checked"), (Some(Trust::Unverified), "Not verified")];

/// How many things `f` asks for, for the Filter button.
pub(super) fn asks(f: &Filter) -> usize {
    [!f.category.is_empty(), !f.package.is_empty(), f.trust.is_some(), f.has_mpn.is_some()].into_iter().filter(|on| *on).count() + f.params.len()
}

impl Shell {
    /// What the list is narrowed to: kind, status, package, part number and parameters.
    pub(super) fn pn_filters(&mut self, ui: &mut Ui) {
        let n = self.session.library.parts.len();
        if self.pn.lib_params.as_ref().is_none_or(|(m, _)| *m != n) {
            self.pn.lib_params = Some((n, self.session.library.param_names()));
        }
        let names = self.pn.lib_params.as_ref().map(|p| p.1.as_slice()).unwrap_or_default();
        let f = &mut self.pn.lib_filter;
        let half = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            rows::dropdown(ui, half, &(if f.category.is_empty() { "Any kind".to_string() } else { f.category.clone() }), |ui| {
                ui.selectable_value(&mut f.category, String::new(), "Any kind");
                KINDS.iter().for_each(|k| drop(ui.selectable_value(&mut f.category, k.to_string(), *k)));
            });
            let status = TRUST.iter().find(|t| t.0 == f.trust).map_or("", |t| t.1);
            rows::dropdown(ui, half, status, |ui| TRUST.iter().for_each(|(t, name)| drop(ui.selectable_value(&mut f.trust, *t, *name))));
        });
        let wide = ui.available_width();
        rows::entry(ui, vec2(wide, 34.0), &mut f.package, "Package, such as 0603 or SOIC", false);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if rows::chip(ui, "Has a part number", "Only parts with a manufacturer part number (MPN)", f.has_mpn == Some(true)) {
                f.has_mpn = if f.has_mpn.is_some() { None } else { Some(true) };
            }
            if rows::chip(ui, "In folders", "Group the list by library and kind", self.pn.lib_tree) {
                self.pn.lib_tree ^= true;
            }
        });
        let mut drop = None;
        for (i, (name, value)) in f.params.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let each = (ui.available_width() - 48.0) / 2.0;
                rows::dropdown(ui, each, &(if name.is_empty() { "Any parameter".to_string() } else { name.clone() }), |ui| {
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        ui.selectable_value(name, String::new(), "Any parameter");
                        for n in names {
                            ui.selectable_value(name, n.clone(), n);
                        }
                    });
                });
                rows::entry(ui, vec2(each, 34.0), value, "Value contains", false).on_hover_text("Part of the value: 1%, 50V, X7R. Blank lists the parts that have the parameter");
                if rows::button(ui, "\u{d7}", 14.0).on_hover_text("Remove this filter").clicked() {
                    drop = Some(i);
                }
            });
        }
        if let Some(i) = drop {
            f.params.remove(i);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if rows::link(ui, "Add a parameter") {
                f.params.push(Default::default());
            }
            if !f.is_empty() && rows::link(ui, "Clear") {
                *f = Default::default();
            }
        });
    }

    /// Work out again what the Components panel shows of the library, after a command that may
    /// have changed a part without changing how many there are.
    pub(in crate::shell) fn pn_library_changed(&mut self) {
        self.pn.comps.changed += 1;
        self.pn.lib_params = None;
        self.sheet_marks.stale();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, prefix: &str, mpn: &str) -> Part {
        Part { id: id.into(), prefix: prefix.into(), mpn: mpn.into(), ..coppercraft_parts::Library::default().get("RES-0603").unwrap().clone() }
    }

    #[test]
    fn folders_are_sorted_and_keep_the_search_order_inside() {
        let list = vec![part("R9", "R", ""), part("U1", "U", ""), part("C1", "C", ""), part("R1", "R", "")];
        let got = folders(list, |p| format!("Project / {}", p.category()));
        let got: Vec<(&str, Vec<&str>)> = got.iter().map(|(f, v)| (f.as_str(), v.iter().map(|p| p.id.as_str()).collect())).collect();
        assert_eq!(got, [("Project / Capacitor", vec!["C1"]), ("Project / IC", vec!["U1"]), ("Project / Resistor", vec!["R9", "R1"])]);
    }

    #[test]
    fn the_duplicate_tag_goes_on_every_part_that_shares_an_mpn() {
        let mut lib = coppercraft_parts::Library { parts: vec![], base: 0 };
        lib.add([part("A", "R", "RC0603-10K"), part("B", "R", " rc0603-10k "), part("C", "R", "OTHER"), part("D", "R", ""), part("E", "R", "")]);
        let shared = lib.duplicate_mpns();
        let tagged: Vec<&str> = lib.parts.iter().filter(|p| repeats_mpn(p, &shared)).map(|p| p.id.as_str()).collect();
        assert_eq!(tagged, ["A", "B"], "whatever the case or spaces, and never for a blank MPN");
    }
}
