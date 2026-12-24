//! Design > Netlist > Edit Nets and Netlist Manager: the board's nets with their pad counts, to
//! add, rename and delete them (pcb.design.netlist.edit_nets).

use super::dialog::{Part, Popup, Size, button};
use super::Shell;
use coppercraft_model::pcb;
use serde_json::{Value, json};

#[derive(Default)]
pub struct NetDlg {
    pub(super) open: bool,
    sel: Option<String>,
    name: String,
    filter: String,
}

impl Shell {
    pub(super) fn nets_window(&mut self, ctx: &egui::Context) {
        if !self.align.nets.open {
            return;
        }
        let Some(bi) = self.board_index() else {
            self.align.nets.open = false;
            return;
        };
        let b = &self.session.project.boards[bi];
        let mut count = vec![0usize; b.nets.len()];
        for i in b.components.iter().flat_map(|c| &c.footprint.items).chain(b.items.iter().map(|i| &**i)) {
            if let pcb::Kind::Pad(p) = &i.kind
                && let Some(c) = p.net.or(i.net).and_then(|n| count.get_mut(n.0 as usize))
            {
                *c += 1;
            }
        }
        let nets: Vec<(String, usize)> = b.nets.iter().map(|n| n.name.clone()).zip(count).collect();
        let (mut close, mut act): (bool, Option<Value>) = (false, None);
        let d = &mut self.align.nets;
        let shown = Popup { id: "netlist_manager", title: "Netlist Manager", subtitle: "", size: Size::Medium }.show(ctx, |ui, part| match part {
            Part::Body => {
                ui.horizontal(|ui| {
                    ui.label("Filter");
                    ui.text_edit_singleline(&mut d.filter);
                });
                let f = d.filter.to_lowercase();
                egui::ScrollArea::vertical().max_height((ui.available_height() - 110.0).max(80.0)).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("net_dlg_grid").striped(true).num_columns(2).show(ui, |ui| {
                        for (n, c) in nets.iter().filter(|(n, _)| f.is_empty() || n.to_lowercase().contains(&f)) {
                            if ui.selectable_label(d.sel.as_deref() == Some(n.as_str()), n).clicked() {
                                d.sel = Some(n.clone());
                                d.name = n.clone();
                            }
                            ui.weak(if *c == 1 { "1 pad".to_string() } else { format!("{c} pads") });
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut d.name);
                });
                let name = d.name.trim().to_string();
                let sel = d.sel.clone().filter(|s| nets.iter().any(|(n, _)| n == s));
                let free = !name.is_empty() && !nets.iter().any(|(n, _)| *n == name);
                ui.horizontal(|ui| {
                    if ui.add_enabled(free, egui::Button::new("Add")).clicked() {
                        act = Some(json!({"add": [&name]}));
                    }
                    if let Some(s) = sel.as_ref().filter(|_| free)
                        && ui.button(format!("Rename {s}")).clicked()
                    {
                        let mut m = serde_json::Map::new();
                        m.insert(s.clone(), json!(&name));
                        act = Some(json!({"rename": m}));
                    }
                    if let Some(s) = &sel
                        && ui.button(format!("Delete {s}")).clicked()
                    {
                        act = Some(json!({"delete": [s]}));
                    }
                });
                ui.weak("These change the board only: Update PCB puts pads back on the schematic's nets.");
            }
            Part::Buttons => {
                close = button(ui, "Close").clicked();
            }
            Part::Status => {}
        });
        if shown.close || close {
            self.align.nets.open = false;
        }
        let Some(mut p) = act else { return };
        p["board"] = json!(bi);
        let renamed = p.get("rename").is_some() || p.get("add").is_some();
        self.engine_job("pcb.design.netlist.edit_nets", p, move |shell, done| {
            if done.is_some() {
                let d = &mut shell.align.nets;
                d.sel = if renamed { Some(d.name.trim().to_string()) } else { None };
            }
        });
    }

    /// Screenshot hooks: `nets:open`, `nets:sel=NAME`, `nets:name=TEXT`.
    pub(super) fn nets_dev(&mut self, c: &str) -> bool {
        let d = &mut self.align.nets;
        if c == "nets:open" {
            d.open = true;
        } else if let Some(v) = c.strip_prefix("nets:sel=") {
            d.sel = Some(v.to_string());
            d.name = v.to_string();
        } else if let Some(v) = c.strip_prefix("nets:name=") {
            d.name = v.to_string();
        } else {
            return false;
        }
        true
    }
}
