//! View Configuration and Layers, Layer Stack Manager, Net Classes, and PCB Rules
//! and Violations.

use crate::shell::dialog::{Part, Popup, Size, button, take_enter};
use super::Found;
use crate::shell::panel_parts::section;
use crate::shell::Shell;
use crate::view;
use coppercraft_model::geom::{Coord, Point, Rect as GRect};
use coppercraft_model::pcb;
use egui::{Ui, vec2};
use serde_json::{Value, json};

/// Net classes and their nets; clicking a net highlights it. Classes can be renamed and deleted
/// and nets added and removed, as engine commands in `ops`.
fn class_list(ui: &mut Ui, b: &pcb::Board, bi: usize, lit: Option<(usize, pcb::NetId)>, picked: &mut Option<pcb::NetId>, cells: &mut std::collections::HashMap<String, String>, ops: &mut Vec<(&'static str, Value)>) {
    let mut net = |ui: &mut Ui, name: &str| {
        let Some(id) = b.net(name) else {
            ui.weak(format!("{name} (not on the board)"));
            return false;
        };
        if ui.selectable_label(lit == Some((bi, id)), name).on_hover_text("Select, zoom to and highlight this net").clicked() {
            *picked = Some(id);
        }
        true
    };
    egui::CollapsingHeader::new(format!("All Nets ({})", b.nets.len())).show(ui, |ui| {
        for n in &b.nets {
            net(ui, &n.name);
        }
    });
    if b.classes.is_empty() {
        ui.weak("No net classes yet: name one above, then add its nets. Rules use them with InNetClass('Power').");
    }
    for c in &b.classes {
        egui::CollapsingHeader::new(format!("{} ({})", c.name, c.nets.len())).id_salt(("class", &c.name)).default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.weak("Name");
                if let Some(t) = super::cell(ui, cells, format!("class:{}", c.name), &c.name, 110.0) {
                    ops.push(("pcb.class.set", json!({"board": bi, "name": c.name, "rename": t})));
                }
                let mut pick = None;
                egui::ComboBox::from_id_salt(("class_add", &c.name)).selected_text("Add net").width(110.0).show_ui(ui, |ui| {
                    for n in b.nets.iter().filter(|n| !c.nets.contains(&n.name)) {
                        if ui.selectable_label(false, &n.name).clicked() {
                            pick = Some(n.name.clone());
                        }
                    }
                });
                if let Some(n) = crate::shell::net_pick::button(ui, ("class_add", c.name.as_str())).filter(|n| !c.nets.contains(n)) {
                    pick = Some(n);
                }
                if let Some(n) = pick {
                    ops.push(("pcb.class.set", json!({"board": bi, "name": c.name, "add": [n]})));
                }
                if ui.small_button("Delete").on_hover_text("Delete this class; its nets stay").clicked() {
                    ops.push(("pcb.class.delete", json!({"board": bi, "name": c.name})));
                }
            });
            for n in &c.nets {
                ui.horizontal(|ui| {
                    net(ui, n);
                    if ui.small_button("x").on_hover_text("Take this net out of the class").clicked() {
                        ops.push(("pcb.class.set", json!({"board": bi, "name": c.name, "remove": [n]})));
                    }
                });
            }
        });
    }
}

impl Shell {
    /// Design > Classes: the Object Class Explorer window, while it is open.
    pub(in crate::shell) fn class_window(&mut self, ctx: &egui::Context) {
        if !self.pn.classes_open {
            return;
        }
        let mut close = false;
        let shown = Popup { id: "class_window", title: "Object Class Explorer", subtitle: "", size: Size::Large }.show(ctx, |ui, part| match part {
            Part::Body => {
                let kinds = ["Net Classes", "Differential Pair Classes", "Component Classes", "Design Channel Classes", "From-To Classes", "Layer Classes", "Pad Classes", "Polygon Classes", "Structure Classes"];
                // The model has net classes and differential pairs; the rest are listed as Soon.
                let built = 2;
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        for (i, k) in kinds.iter().enumerate() {
                            let r = ui.add_enabled(i < built, egui::Button::selectable(self.pn.class_kind == i, *k).min_size(vec2(ui.available_width(), 0.0)));
                            if i >= built {
                                crate::shell::soon::pill(ui, r.rect.right() - 4.0, r.rect.center().y);
                            } else if r.clicked() {
                                self.pn.class_kind = i;
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| match self.pn.class_kind {
                        1 => self.pair_classes(ui),
                        _ => self.pn_classes(ui),
                    });
                });
            }
            Part::Buttons => {
                close = button(ui, "Close").clicked();
            }
            Part::Status => {}
        });
        self.pn.classes_open = !shown.close && !close;
    }

    /// The pairs of the Differential Pairs Editor, as the Object Class Explorer lists them.
    fn pair_classes(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        let Some(b) = self.session.project.boards.get(bi) else { return };
        section(ui, "Differential Pair Classes", Some(b.pairs.len()), None);
        if b.pairs.is_empty() {
            ui.weak("No differential pairs yet. Define them in Design > Differential Pairs Editor.");
        }
        for p in &b.pairs {
            ui.label(format!("{}: {} / {}", p.name, p.positive, p.negative));
        }
    }

    /// Make, rename and delete net classes and move nets in and out of them.
    fn pn_classes(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let mut picked = None;
        let mut ops: Vec<(&'static str, Value)> = vec![];
        ui.horizontal(|ui| {
            section(ui, "Net Classes", Some(b.classes.len()), None);
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.class_new).hint_text("New class name").desired_width(120.0));
            let enter = take_enter(ui, &r);
            if (ui.button("Add Class").clicked() || enter) && !self.pn.class_new.trim().is_empty() {
                ops.push(("pcb.class.set", json!({"board": bi, "name": self.pn.class_new.trim()})));
                self.pn.class_new.clear();
            }
        });
        let hl_now = self.net_hl;
        let cells = &mut self.pn.cells;
        egui::ScrollArea::vertical().show(ui, |ui| class_list(ui, b, bi, hl_now, &mut picked, cells, &mut ops));
        self.engine_each(ops);
        if let Some(net) = picked {
            self.pcb_pick_net(bi, net);
        }
    }

    pub(super) fn pn_run_drc(&mut self, board: usize) {
        let seen = super::Seen::of(&self.session);
        self.engine_job("pcb.drc", json!({"board": board}), move |shell, v| {
            if let Some(v) = v {
                shell.keep_check(Some(board), seen, &v);
                shell.pn_drc_done(board, &v);
            }
        });
    }

    fn pn_drc_done(&mut self, board: usize, v: &Value) {
        let found = v.get("violations").and_then(Value::as_array).cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
        self.pn.drc = Some((
            (board, self.session.edits),
            found
                .iter()
                .map(|f| Found {
                    kind: f.get("kind").map(text).unwrap_or_default(),
                    message: f.get("message").map(text).unwrap_or_default(),
                    at: f.get("at").and_then(|a| serde_json::from_value::<Point>(a.clone()).ok()).unwrap_or_default(),
                })
                .collect(),
            v["count"].as_u64().unwrap_or(found.len() as u64) as usize,
        ));
        // The same markers Tools > Design Rule Check leaves on the board.
        self.drc = Some((board, super::super::checks::drc_markers(v)));
    }

    pub(super) fn pn_rules(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let mut zoom = None;
        let mut run = false;
        let mut editor = false;
        let mut sets: Vec<Value> = vec![];
        let mut delete = None;
        let mm = self.units_mm;
        let edits = self.session.edits;
        let cells = &mut self.pn.cells;
        egui::ScrollArea::vertical().show(ui, |ui| {
            section(ui, "Rules", Some(b.rules.len()), None);
            if b.rules.is_empty() {
                ui.weak("No rules on this board: the checker uses its defaults");
            }
            egui::Grid::new("rules").striped(true).num_columns(7).spacing(vec2(14.0, 2.0)).show(ui, |ui| {
                for h in ["On", "Name", "Kind", "Priority", "Scope", "Values", ""] {
                    ui.strong(h);
                }
                ui.end_row();
                for r in &b.rules {
                    let name = r.name().to_string();
                    let mut on = r.enabled();
                    if ui.checkbox(&mut on, "").changed() {
                        sets.push(json!({ "board": bi, "name": name, "enabled": on }));
                    }
                    ui.label(&name);
                    ui.label(r.kind().to_string());
                    if let Some(t) = super::cell(ui, cells, format!("rule:{name}:priority"), &r.priority().to_string(), 36.0) {
                        match t.trim().parse::<u32>() {
                            Ok(n) => sets.push(json!({ "board": bi, "name": name, "priority": n })),
                            Err(_) => sets.push(json!({ "board": bi, "name": name, "priority": t })),
                        }
                    }
                    ui.horizontal(|ui| {
                        if let Some(t) = super::cell(ui, cells, format!("rule:{name}:scope1"), r.scope1(), 120.0) {
                            sets.push(json!({ "board": bi, "name": name, "scope1": t }));
                        }
                        if r.kind().is_binary() {
                            ui.label("/");
                            if let Some(t) = super::cell(ui, cells, format!("rule:{name}:scope2"), r.scope2(), 120.0) {
                                sets.push(json!({ "board": bi, "name": name, "scope2": t }));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        for (k, v) in own_values(r) {
                            ui.weak(k);
                            // Lengths show in the current units; a bare number typed into one is in them too.
                            let len = rule_length(v);
                            let shown = len.map_or_else(|| v.to_string(), |nm| super::len_text(nm, mm));
                            if let Some(t) = super::cell(ui, cells, format!("rule:{name}:{k}"), &shown, 84.0) {
                                let t = if len.is_some() && t.trim().parse::<f64>().is_ok() { format!("{}{}", t.trim(), if mm { "mm" } else { "mil" }) } else { t };
                                sets.push(json!({ "board": bi, "name": name, "values": { k: t } }));
                            }
                        }
                    });
                    if ui.small_button("x").on_hover_text("Delete this rule").clicked() {
                        delete = Some(name.clone());
                    }
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("Violations");
                if let Some((_, _, n)) = self.pn.drc.as_ref().filter(|(of, ..)| *of == (bi, edits)) {
                    ui.weak(n.to_string());
                }
                if ui.button("Run DRC").clicked() {
                    run = true;
                }
                if ui.button("Open Rules Editor").on_hover_text("Design > Rules: every rule with all its settings").clicked() {
                    editor = true;
                }
            });
            match &self.pn.drc {
                None => {
                    ui.weak("Run DRC to list violations");
                }
                Some((of, ..)) if *of != (bi, edits) => {
                    ui.label("The board has changed since this check: run DRC again");
                }
                Some((_, v, _)) if v.is_empty() => {
                    ui.label("No violations");
                }
                Some((_, v, n)) => {
                    if v.len() < *n {
                        ui.label(format!("Stopped listing early: showing {} of {n} (Board Options sets the limit)", v.len()));
                    }
                    for f in v {
                        if ui.selectable_label(false, format!("[{}] {}", f.kind, f.message)).on_hover_text("Zoom to it").clicked() {
                            zoom = Some(GRect::new(f.at, f.at).inflate(1_000_000));
                        }
                    }
                }
            }
        });
        for p in sets {
            self.engine("rules.set", p);
        }
        if let Some(name) = delete {
            self.engine("rules.delete", json!({ "board": bi, "name": name }));
        }
        if run {
            self.pn_run_drc(bi);
        }
        if editor {
            self.open_rules_editor(bi);
        }
        if let Some(r) = zoom {
            self.pn_zoom_to(r);
        }
    }
}

/// A rule value that is a length with a unit ("10mil", "0.254mm"), in nm.
fn rule_length(v: &str) -> Option<Coord> {
    v.trim().ends_with(|c: char| c.is_ascii_alphabetic()).then(|| coppercraft_model::rules::parse_length(v.trim())).flatten()
}

/// The rule's own values (everything but the keys every rule has).
fn own_values(r: &pcb::Rule) -> impl Iterator<Item = (&str, &str)> {
    r.props().iter().filter(|(k, _)| !coppercraft_model::rules::rule::COMMON_KEYS.contains(&k.as_str())).map(|(k, v)| (k.as_str(), v.as_str()))
}

/// The colour and visibility of each layer as the board is drawn: the current layer as set;
/// in single layer mode the others hidden, in grey by brightness or all in one grey; else faded
/// while dimming is on. Overlays, mechanical layers and multi-layer pads keep their colour when
/// dimming, so outlines and labels stay readable.
pub(in crate::shell) fn layer_looks(layers: &[crate::shell::Layer], active: usize, s: &super::Show) -> Vec<view::LayerLook> {
    let active = layers.get(active).map(|l| l.id);
    layers
        .iter()
        .map(|l| {
            let current = Some(l.id) == active || l.id == pcb::Layer::MultiLayer;
            let faded = matches!(l.id, pcb::Layer::Copper(_) | pcb::Layer::TopSolder | pcb::Layer::BottomSolder | pcb::Layer::TopPaste | pcb::Layer::BottomPaste);
            let (color, shown) = match (s.single && !current, s.single_style) {
                (true, super::SingleStyle::Hide) => (l.color, false),
                (true, super::SingleStyle::GrayScale) => {
                    let [r, g, b, _] = l.color.to_array().map(f32::from);
                    (egui::Color32::from_gray(((0.3 * r + 0.59 * g + 0.11 * b) * 0.5) as u8), true)
                }
                (true, super::SingleStyle::Monochrome) => (egui::Color32::from_gray(0x48), true),
                _ if s.dim && !current && faded => (l.color.gamma_multiply(super::DIM), true),
                _ => (l.color, true),
            };
            view::LayerLook { layer: l.id, color, visible: l.visible && shown }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::shell::DocKind;
    use super::super::Show;
    use coppercraft_model::pcb::Layer::*;

    #[test]
    fn a_check_made_before_an_edit_or_in_another_project_is_not_shown_as_the_boards() {
        use crate::shell::Shell;
        use serde_json::json;
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        let show_board = |shell: &mut Shell| shell.active = shell.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("a board");
        // Everything the Rules And Violations panel writes.
        let text = |shell: &mut Shell| {
            let mut all = String::new();
            for _ in 0..3 {
                let screen_rect = Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 1600.0)));
                let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.pn_rules(ui));
                out.textures_delta.clear();
                all = out.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                    _ => None,
                }).collect::<Vec<_>>().join("\n");
            }
            all
        };
        const STALE: &str = "The board has changed since this check: run DRC again";
        show_board(&mut shell);
        shell.pn_run_drc(0);
        assert!(text(&mut shell).contains("No violations"));
        // Looking and selecting are not changes.
        shell.session.selection.clear();
        shell.dispatch("view.fit_document");
        assert!(text(&mut shell).contains("No violations"));
        for net in ["A", "B"] {
            assert!(shell.engine("pcb.place.pad", json!({"board": 0, "at": ["10mm", "10mm"], "net": net})).is_some(), "{:?}", shell.messages.last());
        }
        let after = text(&mut shell);
        assert!(!after.contains("No violations") && after.contains(STALE), "{after}");
        shell.pn_run_drc(0);
        let after = text(&mut shell);
        assert!(!after.contains(STALE) && !after.contains("No violations") && after.contains('['), "a short is found: {after}");
        shell.new_project();
        show_board(&mut shell);
        shell.pn_run_drc(0);
        assert!(text(&mut shell).contains("No violations"));
        shell.new_project();
        show_board(&mut shell);
        let after = text(&mut shell);
        assert!(!after.contains("No violations") && after.contains("Run DRC to list violations"), "{after}");
    }

    #[test]
    fn inactive_layers_dim_and_single_layer_mode_hides_them() {
        let layers = crate::shell::default_layers();
        let top = layers.iter().position(|l| l.id == Copper(0)).unwrap();
        let get = |looks: &[crate::view::LayerLook], id| looks.iter().find(|l| l.layer == id).map(|l| (l.color, l.visible)).unwrap();
        let colour = |id| layers.iter().find(|l| l.id == id).unwrap().color;
        let bottom = layers.iter().find(|l| matches!(l.id, Copper(n) if n > 0)).unwrap().id;
        let mut show = Show::default();
        let looks = super::layer_looks(&layers, top, &show);
        assert_eq!(get(&looks, Copper(0)), (colour(Copper(0)), true));
        assert_eq!(get(&looks, bottom), (colour(bottom).gamma_multiply(super::super::DIM), true));
        assert_eq!(get(&looks, TopOverlay), (colour(TopOverlay), true));
        show.dim = false;
        show.single = true;
        let looks = super::layer_looks(&layers, top, &show);
        assert_eq!(get(&looks, bottom), (colour(bottom), false));
        assert!(get(&looks, MultiLayer).1 && get(&looks, Copper(0)).1 && !get(&looks, TopOverlay).1);
        // Gray scale and monochrome keep the other layers, in grey.
        show.single_style = super::super::SingleStyle::GrayScale;
        let (c, on) = get(&super::layer_looks(&layers, top, &show), TopOverlay);
        assert!(on && c.r() == c.g() && c.g() == c.b() && c != colour(TopOverlay), "{c:?}");
        show.single_style = super::super::SingleStyle::Monochrome;
        let looks = super::layer_looks(&layers, top, &show);
        assert_eq!(get(&looks, bottom).0, get(&looks, TopOverlay).0);
        assert_eq!(get(&looks, Copper(0)), (colour(Copper(0)), true));
    }

    /// Object visibility hides a kind from the drawn board.
    #[test]
    fn object_visibility_filters_kinds() {
        use coppercraft_model::pcb;
        let mut s = super::super::State::default();
        let mut b = pcb::Board::default();
        let o = coppercraft_model::geom::Point { x: 0, y: 0 };
        b.items.push(pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind: pcb::Kind::Fill { layer: Copper(0), a: o, b: coppercraft_model::geom::Point { x: 1_000_000, y: 1_000_000 }, angle: 0.0 } }.into());
        assert_eq!(s.board_view(&b).items.len(), 1);
        s.show.kinds[crate::view::object_kind(&b.items[0].kind)] = false;
        assert_eq!(crate::view::OBJECT_KINDS[crate::view::object_kind(&b.items[0].kind)], "Fills");
        assert!(s.board_view(&b).items.is_empty());
    }

    /// Design > Layer Stack Manager opens a document tab tied to its board, and the stack is no longer a dockable panel.
    #[test]
    fn layer_stack_manager_is_a_document_tab_not_a_panel() {
        use crate::shell::Shell;
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Pcb).expect("the new project has a board");
        let before = s.docs.len();
        s.dispatch("pcb.layer_stack");
        assert_eq!(s.docs.len(), before + 1, "D,K opens a tab");
        assert!(s.st_is(s.active) && s.docs[s.active].name.starts_with("Layer Stack Manager"));
        s.dispatch("pcb.layer_stack");
        assert_eq!(s.docs.len(), before + 1, "a second D,K shows the same tab");
        let tab = s.active;
        s.dt_close_for_test(tab);
        assert_eq!(s.docs.len(), before, "closing the tab leaves the board");
        assert!(!s.open_panels.iter().any(|p| p.contains("layer_stack")), "no docked stack panel");
        assert!(!crate::shell::outline::Ui::load().panels.iter().any(|p| p.label == "Layer Stack Manager"));
    }
}
