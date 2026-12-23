//! Properties > Parameters for one schematic part, laid out as Altium's: a filter (All,
//! Footprints, Models, Parameters, Links), then Designator and Comment, then a Name | Value
//! table with an eye per row to show the parameter on the sheet, add (+) and delete. Every
//! change runs sch.component.set_param or sch.component.remove_param.

use super::cell;
use crate::shell::Shell;
use crate::shell::fp_choose::{Target, Then};
use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT};
use egui::{Color32, Sense, Stroke, Ui, vec2};
use serde_json::{Value, json};

/// The filter tabs: label and whether it is built.
const FILTERS: [(&str, bool); 5] = [("All", true), ("Footprints", true), ("Models", false), ("Parameters", true), ("Links", true)];

/// An eye: open when the parameter shows on the sheet, struck through when hidden. Click toggles.
pub(super) fn eye(ui: &mut Ui, on: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::click());
    let ink = if resp.hovered() { ui.visuals().strong_text_color() } else if on { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let p = ui.painter();
    let c = r.center();
    let pts: Vec<egui::Pos2> = (0..=16).map(|i| {
        let t = i as f32 / 16.0 * std::f32::consts::TAU;
        c + vec2(7.0 * t.cos(), 4.0 * t.sin())
    }).collect();
    p.add(egui::Shape::closed_line(pts, Stroke::new(1.2, ink)));
    if on {
        p.circle_filled(c, 2.2, ink);
    } else {
        p.line_segment([c + vec2(-7.0, 5.0), c + vec2(7.0, -5.0)], Stroke::new(1.2, ink));
    }
    resp.on_hover_text(tip).clicked()
}

/// What one row of the table needs.
struct Row {
    name: String,
    value: String,
    shown: bool,
    show_name: bool,
}

/// The sch.label.set parameters that lock or free a part's designator or comment text.
fn lock_text(c: &coppercraft_model::sch::Component, name: &str, locked: bool) -> Value {
    json!({"designator": c.designator, "unit": c.part.max(1), "which": name.to_ascii_lowercase(), "locked": locked})
}

impl Shell {
    /// Parameters of the schematic part `id` on `sheet`, under its other properties.
    pub(in crate::shell) fn pn_sch_params(&mut self, ui: &mut Ui, sheet: usize, id: u64) {
        let Some(c) = self.session.project.sheets.get(sheet).and_then(|s| s.items.iter().find(|i| i.id.0 == id)).and_then(|i| match &i.kind {
            coppercraft_model::sch::Kind::Component(c) => Some(c.clone()),
            _ => None,
        }) else { return };
        let shown = |n: &str| match &c.shown {
            Some(l) => l.iter().find(|t| t.name.eq_ignore_ascii_case(n)).map(|t| t.show_name),
            None => (n == "Designator" || (n == "Comment" && coppercraft_model::params::comment(&c).is_some_and(|v| !v.is_empty()))).then_some(false),
        };
        // The comment as typed: `=Value` when the part only has a Value, as Altium shows it.
        let comment = coppercraft_model::param(&c.params, "Comment").map(str::to_string).or_else(|| coppercraft_model::param(&c.params, "Value").map(|_| "=Value".to_string())).unwrap_or_default();
        let rows: Vec<Row> = c.params.iter().filter(|p| !p.name.starts_with('_') && !p.name.eq_ignore_ascii_case("Comment")).map(|p| Row {
            name: p.name.clone(),
            value: p.value.clone(),
            shown: shown(&p.name).is_some(),
            show_name: shown(&p.name).unwrap_or(false),
        }).collect();
        let fid = egui::Id::unique("pn_param_filter");
        let mut filter: usize = ui.data(|d| d.get_temp(fid)).unwrap_or(0);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (i, (label, built)) in FILTERS.iter().enumerate() {
                if !built {
                    ui.add_enabled(false, egui::Button::new(*label).frame(false)).on_disabled_hover_text("Coming soon");
                    continue;
                }
                if ui.selectable_label(filter == i, *label).clicked() {
                    filter = i;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(fid, filter));
        let mut out: Vec<(&str, Value)> = vec![];
        let base = json!({"sheet": sheet, "id": id});
        let with = |mut v: Value, extra: Value| {
            for (k, x) in extra.as_object().into_iter().flatten() {
                v[k] = x.clone();
            }
            v
        };
        let mut choose = false;
        let cells = &mut self.pn.cells;
        if filter == 0 || filter == 1 {
            ui.add_space(4.0);
            ui.strong("Footprints");
            if c.footprints.is_empty() {
                ui.weak("No footprint");
            }
            for (i, f) in c.footprints.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(f);
                    if i == 0 {
                        ui.weak("current");
                    }
                });
            }
            if ui.button(if c.footprints.is_empty() { "Add..." } else { "Change..." }).on_hover_text("Choose a footprint from the library (sch.tools.footprint_manager.set)").clicked() {
                choose = true;
            }
        }
        if filter == 0 || filter == 3 {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("Parameters");
                ui.weak(format!("({})", rows.len()));
                if ui.small_button("+").on_hover_text("Add a parameter").clicked() {
                    let n = (1..).find(|k| coppercraft_model::param(&c.params, &format!("Parameter{k}")).is_none()).unwrap_or(1);
                    out.push(("sch.component.set_param", with(base.clone(), json!({"name": format!("Parameter{n}"), "value": ""}))));
                }
            });
            let mut locked = coppercraft_model::param(&c.params, "DesignatorLocked").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "T");
            if ui.checkbox(&mut locked, "Lock designator").on_hover_text("Annotate keeps this part's designator, even when every part is numbered again").changed() {
                out.push(("sch.set_param", lock_designator(sheet, id, locked)));
            }
            egui::Grid::new(("pn_params", sheet, id)).num_columns(4).striped(true).spacing(vec2(6.0, 3.0)).show(ui, |ui| {
                ui.label("");
                ui.weak("Name");
                ui.weak("Value");
                ui.label("");
                ui.end_row();
                // Designator and Comment first: built in, not deleted, not renamed.
                for (name, now, text) in [("Designator", c.designator.clone(), DESIGNATOR_TEXT), ("Comment", comment.clone(), COMMENT_TEXT)] {
                    let on = shown(name).is_some();
                    if eye(ui, on, if on { "Shown on the sheet: click to hide" } else { "Hidden: click to show on the sheet" }) {
                        out.push(("sch.component.set_param", with(base.clone(), json!({"name": name, "visible": !on}))));
                    }
                    ui.label(name);
                    if let Some(v) = cell(ui, cells, format!("prm:{id}:{name}"), &now, 140.0) {
                        out.push(("sch.component.set_param", with(base.clone(), json!({"name": name, "value": v}))));
                    }
                    let mut held = part_text::get(&c, text).locked;
                    if ui.toggle_value(&mut held, "lock").on_hover_text("Keep this text where it is: it cannot be dragged, and moves only with its part").clicked() {
                        out.push(("sch.label.set", lock_text(&c, name, held)));
                    }
                    ui.end_row();
                }
                for r in &rows {
                    if eye(ui, r.shown, if r.shown { "Shown on the sheet: click to hide" } else { "Hidden: click to show on the sheet" }) {
                        out.push(("sch.component.set_param", with(base.clone(), json!({"name": r.name, "visible": !r.shown}))));
                    }
                    if let Some(n) = cell(ui, cells, format!("prm:{id}:{}:name", r.name), &r.name, 90.0) {
                        out.push(("sch.component.set_param", with(base.clone(), json!({"name": r.name, "new_name": n}))));
                    }
                    if let Some(v) = cell(ui, cells, format!("prm:{id}:{}", r.name), &r.value, 140.0) {
                        out.push(("sch.component.set_param", with(base.clone(), json!({"name": r.name, "value": v}))));
                    }
                    ui.horizontal(|ui| {
                        if r.shown {
                            let mut sn = r.show_name;
                            if ui.toggle_value(&mut sn, "N").on_hover_text("Show the name too (Name: value)").clicked() {
                                out.push(("sch.component.set_param", with(base.clone(), json!({"name": r.name, "show_name": sn}))));
                            }
                        }
                        if ui.small_button("x").on_hover_text("Delete this parameter").clicked() {
                            out.push(("sch.component.remove_param", with(base.clone(), json!({"name": r.name}))));
                        }
                    });
                    ui.end_row();
                }
            });
        }
        if filter == 0 || filter == 4 {
            let links: Vec<&Row> = rows.iter().filter(|r| r.value.starts_with("http://") || r.value.starts_with("https://")).collect();
            if filter == 4 || !links.is_empty() {
                ui.add_space(4.0);
                ui.strong("Links");
                if links.is_empty() {
                    ui.weak("No links (a parameter whose value is a web address, like Datasheet)");
                }
                for r in links {
                    ui.hyperlink_to(&r.name, &r.value);
                }
            }
        }
        if filter == 2 {
            ui.add_space(4.0);
            ui.colored_label(Color32::GRAY, "Models (simulation, signal integrity) are coming soon");
        }
        for (cmd, v) in out {
            self.engine(cmd, v);
        }
        if choose {
            self.choose_footprint(Target::Component(c.designator.clone()), Then::Link);
        }
    }
}

/// `sch.set_param` arguments that lock or free the designator of the part `id` (every unit of it).
fn lock_designator(sheet: usize, id: u64, locked: bool) -> Value {
    json!({"sheet": sheet, "id": id, "name": "DesignatorLocked", "value": if locked { "true" } else { "" }})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_designator_survives_reannotating() {
        let mut session = coppercraft_engine::session();
        session.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let id = session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"], "designator": "R7"})).unwrap()["id"].as_u64().unwrap();
        session.run("sch.set_param", lock_designator(0, id, true)).unwrap();
        session.run("sch.tools.annotation.force_annotate_all_schematics", json!({})).unwrap();
        let name = |s: &coppercraft_engine::Session| s.project.sch_components().map(|(_, c)| c.designator.clone()).collect::<Vec<_>>();
        assert_eq!(name(&session), ["R7"]);
        session.run("sch.set_param", lock_designator(0, id, false)).unwrap();
        session.run("sch.tools.annotation.force_annotate_all_schematics", json!({})).unwrap();
        assert_eq!(name(&session), ["R1"]);
    }

    #[test]
    fn the_lock_beside_the_designator_and_comment_holds_that_text_only() {
        let mut session = coppercraft_engine::session();
        session.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["2000mil", "2000mil"], "designator": "R1"})).unwrap();
        let part = |s: &coppercraft_engine::Session| s.project.sch_components().next().unwrap().1.clone();
        let locks = |s: &coppercraft_engine::Session| [DESIGNATOR_TEXT, COMMENT_TEXT].map(|t| part_text::get(&part(s), t).locked);
        session.run("sch.label.set", lock_text(&part(&session), "Comment", true)).unwrap();
        assert_eq!(locks(&session), [false, true]);
        session.run("sch.label.set", lock_text(&part(&session), "Designator", true)).unwrap();
        session.run("sch.label.set", lock_text(&part(&session), "Comment", false)).unwrap();
        assert_eq!(locks(&session), [true, false]);
    }
}
