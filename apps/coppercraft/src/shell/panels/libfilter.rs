//! What the Components panel lists: its filters, its Source / Kind folders and its duplicate tag.

use crate::shell::Shell;
use coppercraft_parts::Part;
use egui::Ui;

/// `parts` in folders, sorted by name, with the parts of each in the order they came.
pub(super) fn folders(parts: Vec<Part>, name: impl Fn(&Part) -> String) -> Vec<(String, Vec<Part>)> {
    let mut v: std::collections::BTreeMap<String, Vec<Part>> = Default::default();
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

impl Shell {
    /// Category, package, trust, MPN and parameter filters under the search box.
    pub(super) fn pn_filters(&mut self, ui: &mut Ui) {
        use coppercraft_parts::Trust;
        const CATS: [&str; 11] = ["Resistor", "Capacitor", "Inductor", "Ferrite", "Diode", "Transistor", "IC", "Crystal", "Connector", "Switch", "Fuse"];
        let n = self.session.library.parts.len();
        if self.pn.lib_params.as_ref().is_none_or(|(m, _)| *m != n) {
            self.pn.lib_params = Some((n, self.session.library.param_names()));
        }
        let names = self.pn.lib_params.as_ref().map(|p| p.1.as_slice()).unwrap_or_default();
        let f = &mut self.pn.lib_filter;
        ui.horizontal_wrapped(|ui| {
            let cat = if f.category.is_empty() { "Any kind".to_string() } else { f.category.clone() };
            egui::ComboBox::from_id_salt("lib-filter-cat").selected_text(cat).show_ui(ui, |ui| {
                ui.selectable_value(&mut f.category, String::new(), "Any kind");
                for c in CATS {
                    ui.selectable_value(&mut f.category, c.to_string(), c);
                }
            });
            ui.add(egui::TextEdit::singleline(&mut f.package).hint_text("Package").desired_width(70.0)).on_hover_text("A word of the footprint name: 0603, SOIC, QFN");
            let t = match f.trust {
                None => "Any status",
                Some(Trust::Verified) => "Verified",
                Some(Trust::ReferenceChecked) => "Reference-checked",
                Some(Trust::Unverified) => "Unverified",
            };
            egui::ComboBox::from_id_salt("lib-filter-trust").selected_text(t).show_ui(ui, |ui| {
                ui.selectable_value(&mut f.trust, None, "Any status");
                ui.selectable_value(&mut f.trust, Some(Trust::Verified), "Verified");
                ui.selectable_value(&mut f.trust, Some(Trust::ReferenceChecked), "Reference-checked");
                ui.selectable_value(&mut f.trust, Some(Trust::Unverified), "Unverified");
            });
            let mut m = f.has_mpn == Some(true);
            if ui.checkbox(&mut m, "Has MPN").changed() {
                f.has_mpn = m.then_some(true);
            }
            ui.checkbox(&mut self.pn.lib_tree, "Folders").on_hover_text("Group the list into Source / Kind folders");
            if ui.small_button("+ Parameter").on_hover_text("Only parts whose parameter has this value, such as Tolerance 1%").clicked() {
                f.params.push(Default::default());
            }
            if !f.is_empty() && ui.small_button("Clear").clicked() {
                *f = Default::default();
            }
        });
        let mut drop = None;
        for (i, (name, value)) in f.params.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("lib-filter-param", i)).selected_text(if name.is_empty() { "Any parameter" } else { name.as_str() }).show_ui(ui, |ui| {
                    ui.selectable_value(name, String::new(), "Any parameter");
                    for n in names {
                        ui.selectable_value(name, n.clone(), n);
                    }
                });
                ui.add(egui::TextEdit::singleline(value).hint_text("Value contains").desired_width(100.0)).on_hover_text("Part of the value: 1%, 50V, X7R. Blank lists the parts that have the parameter");
                if ui.small_button("x").on_hover_text("Remove this filter").clicked() {
                    drop = Some(i);
                }
            });
        }
        if let Some(i) = drop {
            f.params.remove(i);
        }
    }

    /// Forget what the Components panel worked out from the library, after a command that may
    /// have changed a part without changing how many there are.
    pub(in crate::shell) fn pn_library_changed(&mut self) {
        (self.pn.lib_hits, self.pn.lib_dups, self.pn.lib_params) = (None, None, None);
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

    #[test]
    fn saving_a_part_drops_the_cached_list_so_its_new_mpn_is_tagged() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.pn.lib_hits = Some((String::new(), 0, vec![]));
        s.pn.lib_dups = Some((0, Default::default()));
        s.pe_open(serde_json::json!({"part": "RES-0603", "as": "MINE"}));
        s.engine("part.set", serde_json::json!({"part": "MINE", "mpn": "X1"}));
        assert!(s.pn.lib_hits.is_none() && s.pn.lib_dups.is_none());
    }
}
