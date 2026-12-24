//! The Layer Stack Manager's Impedance tab: named profiles, each solved live from the stack to a
//! width (and gap) per signal layer. Every change runs a `pcb.impedance.*` command.

use super::{cell, len_text};
use crate::shell::Shell;
use coppercraft_model::impedance::{self as imp, Structure};
use coppercraft_model::pcb::{self, StackKind};
use egui::{Color32, Ui, vec2};
use serde_json::{Value, json};

/// A profile name not yet on the board: `base`, then `base 2`, `base 3`...
fn fresh(b: &pcb::Board, base: &str) -> String {
    (1..).map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") }).find(|n| !b.impedance.iter().any(|p| p.name.eq_ignore_ascii_case(n))).unwrap_or_default()
}

impl Shell {
    pub(super) fn pn_impedance(&mut self, ui: &mut Ui, bi: usize) {
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let mm = self.units_mm;
        let len = move |t: String| if t.trim().parse::<f64>().is_ok() { format!("{}{}", t.trim(), if mm { "mm" } else { "mil" }) } else { t };
        let sel_id = egui::Id::unique(("impedance_profile", bi));
        let mut sel: usize = ui.data(|d| d.get_temp(sel_id)).unwrap_or(0).min(b.impedance.len().saturating_sub(1));
        let mut ops: Vec<(&'static str, Value)> = vec![];
        let cells = &mut self.pn.cells;
        ui.horizontal_wrapped(|ui| {
            ui.weak("Profiles");
            for (i, p) in b.impedance.iter().enumerate() {
                let kind = if p.differential { "differential" } else { "single ended" };
                if ui.selectable_label(sel == i, &p.name).on_hover_text(format!("{} ohm {kind}", p.target)).clicked() {
                    sel = i;
                }
            }
            ui.separator();
            if ui.button("+ Single Ended").on_hover_text("Add a 50 ohm single-ended profile").clicked() {
                ops.push(("pcb.impedance.profile", json!({"board": bi, "name": fresh(b, "50R"), "target": 50})));
                sel = b.impedance.len();
            }
            if ui.button("+ Differential").on_hover_text("Add a 90 ohm differential pair profile (USB)").clicked() {
                ops.push(("pcb.impedance.profile", json!({"board": bi, "name": fresh(b, "90R Diff"), "target": 90, "differential": true})));
                sel = b.impedance.len();
            }
            if let Some(p) = b.impedance.get(sel)
                && ui.button("Delete").on_hover_text(format!("Remove profile {}", p.name)).clicked()
            {
                ops.push(("pcb.impedance.delete", json!({"board": bi, "name": p.name})));
                sel = sel.saturating_sub(1);
            }
        });
        let Some(p) = b.impedance.get(sel) else {
            ui.weak("No impedance profiles yet. Add one, and Width or Differential Pairs Routing rules can take their widths from it.");
            ui.data_mut(|d| d.insert_temp(sel_id, sel));
            self.engine_each(ops);
            return;
        };
        let set = |k: &str, v: Value| ("pcb.impedance.profile", json!({"board": bi, "name": p.name, k: v}));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.weak("Name");
            if let Some(t) = cell(ui, cells, format!("imp:{sel}:name"), &p.name, 110.0) {
                ops.push(set("rename", t.into()));
            }
            ui.weak("Type");
            let mut diff = p.differential;
            egui::ComboBox::from_id_salt(("imp_kind", sel)).selected_text(if diff { "Differential" } else { "Single ended" }).width(100.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut diff, false, "Single ended");
                ui.selectable_value(&mut diff, true, "Differential");
            });
            if diff != p.differential {
                // A single-ended profile has no gap.
                ops.push(("pcb.impedance.profile", json!({"board": bi, "name": p.name, "differential": diff, "gap": null, "gap_ratio": null})));
            }
            ui.weak("Target");
            if let Some(t) = cell(ui, cells, format!("imp:{sel}:z"), &format!("{}", p.target), 50.0) {
                ops.push(set("target", t.into()));
            }
            ui.weak("ohm");
            let mut mask = p.solder_mask;
            if ui.checkbox(&mut mask, "Solder mask").on_hover_text("Off: bare copper. On: outer tracks are under the stack's solder mask, with its thickness and Dk (10 um and 3.5 where the stack does not say). Mask lowers the impedance by a few ohms").changed() {
                ops.push(set("solder_mask", mask.into()));
            }
            if p.differential {
                ui.weak("Gap");
                // A length fixes the gap, "1.5w" makes it a multiple of the width, empty is the default.
                let now = match (p.gap, p.gap_ratio) {
                    (Some(g), _) => len_text(g, mm),
                    (None, Some(r)) => format!("{r}w"),
                    _ => "default".into(),
                };
                let edited = cell(ui, cells, format!("imp:{sel}:gap"), &now, 70.0);
                ui.weak("(a length, 1.5w for a multiple of the width, or empty for 0.15 mm)");
                if let Some(t) = edited {
                    let t = t.trim().to_string();
                    let ratio = t.strip_suffix(['w', 'W']).and_then(|r| r.trim().parse::<f64>().ok());
                    ops.push(match ratio {
                        Some(r) => set("gap_ratio", r.into()),
                        None if t.is_empty() || t.eq_ignore_ascii_case("default") || t.eq_ignore_ascii_case("auto") => set("gap", Value::Null),
                        None => set("gap", len(t).into()),
                    });
                }
            }
        });
        ui.add_space(4.0);
        let stack = &b.stack;
        let name_of = |l: Option<pcb::Layer>| l.and_then(|l| stack.layers.iter().find(|x| x.layer == Some(l))).map_or("None".to_string(), |x| x.name.clone());
        let solved = imp::solve(stack, p);
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new(("impedance", sel)).striped(true).num_columns(11).spacing(vec2(12.0, 3.0)).show(ui, |ui| {
                for h in ["Use", "Layer", "Structure", "Top Ref", "Bottom Ref", "Height", "Dk", "Copper", "Width", "Gap", "Impedance"] {
                    ui.strong(h);
                }
                ui.end_row();
                for (si, l) in stack.layers.iter().enumerate() {
                    let (Some(layer), StackKind::Signal) = (l.layer, l.kind) else { continue };
                    let row = solved.iter().find(|r| match r {
                        Ok(x) => x.layer == layer,
                        Err(e) => e.layer == layer,
                    });
                    let lset = |k: &str, v: Value| ("pcb.impedance.profile", json!({"board": bi, "name": p.name, "layer": l.name, k: v}));
                    let mut on = row.is_some();
                    if ui.checkbox(&mut on, "").on_hover_text("Route this profile on this layer").changed() {
                        ops.push(lset("off", (!on).into()));
                    }
                    ui.label(&l.name);
                    let Some(row) = row else {
                        ui.weak("not used");
                        ui.end_row();
                        continue;
                    };
                    let refs = match row {
                        Ok(x) => (x.top_ref, x.bottom_ref),
                        Err(_) => p.layers.iter().find(|x| x.layer == layer).map_or_else(|| imp::default_refs(stack, si), |x| (x.top_ref, x.bottom_ref)),
                    };
                    ui.label(match row {
                        Ok(x) if x.structure == Structure::Microstrip => "Microstrip",
                        Ok(_) => "Stripline",
                        Err(_) => "",
                    });
                    // Reference pickers: copper above for the top, below for the bottom.
                    for (above, now, key) in [(true, refs.0, "top_ref"), (false, refs.1, "bottom_ref")] {
                        let mut pick = now;
                        egui::ComboBox::from_id_salt(("imp_ref", sel, si, above)).selected_text(name_of(now)).width(90.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut pick, None, "None");
                            let range = if above { 0..si } else { si + 1..stack.layers.len() };
                            for x in &stack.layers[range] {
                                if matches!(x.kind, StackKind::Signal | StackKind::Plane) && x.layer.is_some() {
                                    ui.selectable_value(&mut pick, x.layer, &x.name);
                                }
                            }
                        });
                        if pick != now {
                            ops.push(lset(key, name_of(pick).into()));
                        }
                    }
                    match row {
                        Ok(x) => {
                            let h = match (x.h_top, x.h_bottom) {
                                (0, h) | (h, 0) => len_text(h, mm),
                                (a, b) => format!("{} / {}", len_text(a, mm), len_text(b, mm)),
                            };
                            ui.label(h);
                            ui.label(format!("{:.2}", x.dk));
                            ui.label(format!("{}oz", ((x.copper as f64 / 35_000.0) * 100.0).round() / 100.0));
                            ui.strong(len_text(x.width, mm));
                            ui.label(x.gap.map_or(String::new(), |g| len_text(g, mm)));
                            let off = (x.z - p.target).abs() / p.target;
                            let c = if off < 0.01 { Color32::from_rgb(0x4c, 0xb0, 0x50) } else { Color32::from_rgb(0xe0, 0xa0, 0x30) };
                            let z = ui.colored_label(c, format!("{:.1} ohm", x.z));
                            if p.differential {
                                z.on_hover_text(format!("Each track alone: {:.1} ohm", x.z_single));
                            }
                        }
                        Err(e) => {
                            ui.colored_label(Color32::from_rgb(0xe0, 0x60, 0x50), &e.error);
                        }
                    }
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            for w in solved.iter().flatten().filter_map(|x| x.warning.as_ref()) {
                ui.colored_label(Color32::from_rgb(0xe0, 0xa0, 0x30), format!("{}{}", w[..1].to_uppercase(), &w[1..]));
            }
            ui.weak(format!("Worked out from the electric field of the cross-section, to {} for the heights, Dk and copper of the stack. Those vary more than that at the fab, so ask yours to confirm the width. Outer layers are bare copper unless Solder mask is ticked. Widths follow the stack as it changes.", imp::ACCURACY));
        });
        ui.data_mut(|d| d.insert_temp(sel_id, sel));
        self.engine_each(ops);
    }
}

