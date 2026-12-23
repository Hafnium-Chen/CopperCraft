//! Navigator, PCB, View Configuration and Layers, Layer Stack Manager, Net Classes, and PCB Rules
//! and Violations.

use super::{Found, PcbMode, heading, swatch};
use crate::shell::{DocKind, Shell};
use crate::view;
use coppercraft_engine::Sel;
use coppercraft_model::geom::{Coord, Point, Rect as GRect};
use coppercraft_model::{pcb, sch};
use egui::{RichText, Sense, Ui, vec2};
use serde_json::{Value, json};

/// A click handled after the panel releases its borrows.
type Act = Box<dyn FnOnce(&mut Shell)>;

/// A board net: its id, name, pad count and routed length (nm).
pub struct NetRow {
    pub id: pcb::NetId,
    pub name: String,
    pub nodes: usize,
    pub length: f64,
}

pub fn net_rows(b: &pcb::Board) -> Vec<NetRow> {
    let mut rows: Vec<NetRow> = b.nets.iter().enumerate().map(|(i, n)| NetRow { id: pcb::NetId(i as u32), name: n.name.clone(), nodes: 0, length: 0.0 }).collect();
    let pads = b.components.iter().flat_map(|c| c.footprint.items.iter()).chain(b.items.iter().map(|i| &**i));
    for i in pads {
        if let pcb::Kind::Pad(p) = &i.kind
            && let Some(n) = p.net.or(i.net)
            && let Some(r) = rows.get_mut(n.0 as usize)
        {
            r.nodes += 1;
        }
    }
    for i in &b.items {
        let Some(r) = i.net.and_then(|n| rows.get_mut(n.0 as usize)) else { continue };
        match &i.kind {
            pcb::Kind::Track { a, b, .. } => r.length += a.distance(*b),
            pcb::Kind::Arc { arc, .. } => r.length += arc.radius as f64 * arc.sweep.to_radians().abs(),
            _ => {}
        }
    }
    rows
}

/// The routing of a net and the components with a pad on it.
fn net_objects(b: &pcb::Board, board: usize, net: pcb::NetId) -> (Vec<Sel>, GRect) {
    let mut sel = vec![];
    let mut r: Option<GRect> = None;
    let mut add = |x: GRect| r = Some(r.map_or(x, |r| r.union(x)));
    for i in b.items.iter().filter(|i| i.net == Some(net)) {
        sel.push(Sel::Board { board, id: i.id.0 });
        if let Some(x) = view::board_item_box(b, i.id.0) {
            add(x);
        }
    }
    for c in &b.components {
        if c.footprint.items.iter().any(|i| matches!(&i.kind, pcb::Kind::Pad(p) if p.net.or(i.net) == Some(net))) {
            add(view::footprint_box(c));
        }
    }
    (sel, r.unwrap_or(GRect::new(Point::default(), Point::default())))
}

/// Net classes and their nets; clicking a net selects, zooms to and highlights its routing. With
/// `edit`, classes can be renamed and deleted and nets added and removed (as engine commands in
/// the list it fills).
fn class_list(ui: &mut Ui, b: &pcb::Board, bi: usize, lit: Option<(usize, pcb::NetId)>, act: &mut Option<(Vec<Sel>, GRect)>, hl: &mut Option<pcb::NetId>, mut edit: Option<(&mut std::collections::HashMap<String, String>, &mut Vec<(&'static str, Value)>)>) {
    let mut net = |ui: &mut Ui, name: &str| {
        let Some(id) = b.net(name) else {
            ui.weak(format!("{name} (not on the board)"));
            return false;
        };
        if ui.selectable_label(lit == Some((bi, id)), name).on_hover_text("Select, zoom to and highlight this net").clicked() {
            *act = Some(net_objects(b, bi, id));
            *hl = Some(id);
        }
        true
    };
    egui::CollapsingHeader::new(format!("All Nets ({})", b.nets.len())).show(ui, |ui| {
        for n in &b.nets {
            net(ui, &n.name);
        }
    });
    if b.classes.is_empty() {
        ui.weak(if edit.is_some() { "No net classes yet: name one above, then add its nets. Rules use them with InNetClass('Power')." } else { "No net classes on this board" });
    }
    for c in &b.classes {
        egui::CollapsingHeader::new(format!("{} ({})", c.name, c.nets.len())).id_salt(("class", &c.name)).default_open(true).show(ui, |ui| {
            if let Some((cells, ops)) = edit.as_mut() {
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
            }
            for n in &c.nets {
                ui.horizontal(|ui| {
                    net(ui, n);
                    if let Some((_, ops)) = edit.as_mut()
                        && ui.small_button("x").on_hover_text("Take this net out of the class").clicked()
                    {
                        ops.push(("pcb.class.set", json!({"board": bi, "name": c.name, "remove": [n]})));
                    }
                });
            }
        });
    }
}

impl Shell {
    pub(super) fn pn_navigator(&mut self, ui: &mut Ui) {
        if self.pn_board().is_none() && self.pn_sheet().is_some() {
            return self.pn_nav_sch(ui);
        }
        let mut act: Option<Act> = None;
        // Nets come from the connectivity of the whole design, compiled once per edit (not per frame).
        let sch_nets: Vec<(String, usize)> = if self.pn_sheet().is_none() { vec![] } else { self.sheet_netlist().nets.iter().map(|n| (n.name.clone(), n.pins.len())).collect() };
        egui::ScrollArea::vertical().show(ui, |ui| {
            heading(ui, "Documents", Some(self.docs.len()));
            for (i, d) in self.docs.iter().enumerate() {
                if ui.selectable_label(i == self.active, &d.name).clicked() {
                    act = Some(Box::new(move |s: &mut Shell| s.active = i));
                }
            }
            ui.separator();
            let p = &self.session.project;
            if let Some(bi) = self.pn_board()
                && let Some(b) = p.boards.get(bi)
            {
                egui::CollapsingHeader::new(format!("Components ({})", b.components.len())).default_open(true).show(ui, |ui| {
                    for c in &b.components {
                        let sel = self.session.selection.contains(&Sel::Board { board: bi, id: c.id.0 });
                        if ui.selectable_label(sel, format!("{}   {}", c.designator, c.footprint.name)).clicked() {
                            let (id, r) = (c.id.0, view::footprint_box(c));
                            act = Some(Box::new(move |s: &mut Shell| {
                                s.pn_select(vec![Sel::Board { board: bi, id }]);
                                s.pn_zoom_to(r);
                            }));
                        }
                    }
                });
                let nets = net_rows(b);
                egui::CollapsingHeader::new(format!("Nets ({})", nets.len())).default_open(true).show(ui, |ui| {
                    for n in nets {
                        if ui.selectable_label(false, format!("{}   {} nodes", n.name, n.nodes)).clicked() {
                            let (sel, r) = net_objects(b, bi, n.id);
                            act = Some(Box::new(move |s: &mut Shell| {
                                s.pn_select(sel);
                                if !r.is_empty() {
                                    s.pn_zoom_to(r);
                                }
                            }));
                        }
                    }
                });
            } else if let Some(si) = self.pn_sheet()
                && let Some(sheet) = p.sheets.get(si)
            {
                let parts: Vec<(&sch::Item, &sch::Component)> = sheet.items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some((&**i, c)) } else { None }).collect();
                egui::CollapsingHeader::new(format!("Components ({})", parts.len())).default_open(true).show(ui, |ui| {
                    for (i, c) in parts {
                        let value = coppercraft_model::param(&c.params, "Value").unwrap_or(&c.lib_ref);
                        let sel = self.session.selection.contains(&Sel::Sheet { sheet: si, id: i.id.0 });
                        if ui.selectable_label(sel, format!("{}   {}", c.designator, value)).clicked() {
                            let (id, r) = (i.id.0, view::sheet_item_box(i));
                            act = Some(Box::new(move |s: &mut Shell| {
                                s.pn_select(vec![Sel::Sheet { sheet: si, id }]);
                                s.pn_zoom_to(r);
                            }));
                        }
                    }
                });
                // A click on a net selects the labels and power ports that name it on this sheet.
                let nets = sch_nets;
                egui::CollapsingHeader::new(format!("Nets ({})", nets.len())).default_open(true).show(ui, |ui| {
                    for (name, pins) in nets {
                        if ui.selectable_label(false, format!("{name}   {pins} pins")).clicked() {
                            let hits: Vec<&sch::Item> = sheet.items.iter().filter(|i| matches!(&i.kind, sch::Kind::NetLabel(l) if l.text == name) || matches!(&i.kind, sch::Kind::PowerPort(pp) if pp.net == name)).map(|i| &**i).collect();
                            let sel: Vec<Sel> = hits.iter().map(|i| Sel::Sheet { sheet: si, id: i.id.0 }).collect();
                            let r = hits.iter().map(|i| view::sheet_item_box(i)).reduce(|a, b| a.union(b));
                            act = Some(Box::new(move |s: &mut Shell| {
                                s.pn_select(sel);
                                if let Some(r) = r {
                                    s.pn_zoom_to(r);
                                }
                            }));
                        }
                    }
                });
            }
        });
        if let Some(f) = act {
            f(self);
        }
    }

    pub(super) fn pn_pcb(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        ui.horizontal(|ui| {
            for (m, label) in [(PcbMode::Nets, "Nets"), (PcbMode::Components, "Components"), (PcbMode::NetClasses, "Net Classes")] {
                if ui.selectable_label(self.pn.pcb_mode == m, label).clicked() {
                    self.pn.pcb_mode = m;
                }
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.pn.filter).hint_text("Filter").desired_width(f32::INFINITY));
        ui.separator();
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let filter = self.pn.filter.to_lowercase();
        let hit = |s: &str| filter.is_empty() || s.to_lowercase().contains(&filter);
        let mut act: Option<(Vec<Sel>, GRect)> = None;
        let mut hl: Option<pcb::NetId> = None;
        egui::ScrollArea::vertical().show(ui, |ui| match self.pn.pcb_mode {
            PcbMode::Nets => {
                egui::Grid::new("pcb_nets").striped(true).num_columns(3).show(ui, |ui| {
                    ui.strong("Net");
                    ui.strong("Nodes");
                    ui.strong("Routed");
                    ui.end_row();
                    for n in net_rows(b).into_iter().filter(|n| hit(&n.name)) {
                        let lit = self.net_hl == Some((bi, n.id));
                        if ui.selectable_label(lit, &n.name).on_hover_text("Select, zoom to and highlight this net").clicked() {
                            act = Some(net_objects(b, bi, n.id));
                            hl = Some(n.id);
                        }
                        ui.label(n.nodes.to_string());
                        ui.label(self.pn_len(n.length as i64));
                        ui.end_row();
                    }
                });
            }
            PcbMode::Components => {
                egui::Grid::new("pcb_comps").striped(true).num_columns(3).show(ui, |ui| {
                    ui.strong("Designator");
                    ui.strong("Footprint");
                    ui.strong("Layer");
                    ui.end_row();
                    for c in b.components.iter().filter(|c| hit(&c.designator) || hit(&c.footprint.name)) {
                        let sel = self.session.selection.contains(&Sel::Board { board: bi, id: c.id.0 });
                        if ui.selectable_label(sel, &c.designator).clicked() {
                            act = Some((vec![Sel::Board { board: bi, id: c.id.0 }], view::footprint_box(c)));
                        }
                        ui.label(&c.footprint.name);
                        ui.label(if c.bottom() { "Bottom" } else { "Top" });
                        ui.end_row();
                    }
                });
            }
            PcbMode::NetClasses => class_list(ui, b, bi, self.net_hl, &mut act, &mut hl, None),
        });
        self.pn_go(bi, act, hl);
    }

    /// Select and zoom to what a panel row picked, and highlight its net.
    fn pn_go(&mut self, bi: usize, act: Option<(Vec<Sel>, GRect)>, hl: Option<pcb::NetId>) {
        if let Some(n) = hl {
            self.net_hl = Some((bi, n));
        }
        if let Some((sel, r)) = act {
            self.pn_select(sel);
            if !r.is_empty() {
                self.pn_zoom_to(r);
            }
        }
    }

    /// Design > Classes: the Object Class Explorer window, while it is open.
    pub(in crate::shell) fn class_window(&mut self, ctx: &egui::Context) {
        if !self.pn.classes_open {
            return;
        }
        let mut open = true;
        crate::shell::dialog::window(ctx, "Object Class Explorer", crate::shell::dialog::Size::Large).id(egui::Id::unique("class_window")).open(&mut open).fade_in(false).show(ctx, |ui| {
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
        });
        self.pn.classes_open = open;
    }

    /// The pairs of the Differential Pairs Editor, as the Object Class Explorer lists them.
    fn pair_classes(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        let Some(b) = self.session.project.boards.get(bi) else { return };
        heading(ui, "Differential Pair Classes", Some(b.pairs.len()));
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
        let (mut act, mut hl) = (None, None);
        let mut ops: Vec<(&'static str, Value)> = vec![];
        ui.horizontal(|ui| {
            heading(ui, "Net Classes", Some(b.classes.len()));
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.class_new).hint_text("New class name").desired_width(120.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Add Class").clicked() || enter) && !self.pn.class_new.trim().is_empty() {
                ops.push(("pcb.class.set", json!({"board": bi, "name": self.pn.class_new.trim()})));
                self.pn.class_new.clear();
            }
        });
        let hl_now = self.net_hl;
        let cells = &mut self.pn.cells;
        egui::ScrollArea::vertical().show(ui, |ui| class_list(ui, b, bi, hl_now, &mut act, &mut hl, Some((cells, &mut ops))));
        for (c, p) in ops {
            self.engine(c, p);
        }
        self.pn_go(bi, act, hl);
    }

    /// View Configuration as in Altium: a Layers & Colors tab (layer sets, layers by group with an
    /// eye and a colour each, system colours) and a View Options tab (single layer mode, object
    /// visibility and transparency, net names). The Layers panel is the first tab alone.
    pub(super) fn pn_view_config(&mut self, ui: &mut Ui, objects: bool) {
        if self.kind() != DocKind::Pcb {
            // The Layers panel (`objects` off) is a board thing; View Configuration also serves sheets.
            if objects {
                self.vc_sheet(ui);
            } else {
                ui.weak("Open a PCB document");
            }
            return;
        }
        if objects {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.pn.show.tab, 0, "Layers & Colors");
                ui.selectable_value(&mut self.pn.show.tab, 1, "View Options");
            });
            ui.separator();
        }
        let options = objects && self.pn.show.tab == 1;
        egui::ScrollArea::vertical().id_salt(("view_config", objects, options)).show(ui, |ui| if options { self.vc_options(ui) } else { self.vc_layers(ui) });
    }

    /// View Configuration on a schematic: show or hide what is on the sheet.
    fn vc_sheet(&mut self, ui: &mut Ui) {
        use crate::view::{SHOW_COMPILE_MASKS, SHOW_DIFF_PAIRS, SHOW_DIRECTIVES, SHOW_HIDDEN_FIELDS, SHOW_HIDDEN_PINS, SHOW_NET_COLORS, SHOW_NO_ERC, SHOW_PARAMETERS, SHOW_PIN_NAMES, SHOW_PIN_NUMBERS};
        use std::sync::atomic::Ordering::Relaxed;
        ui.strong("View Options");
        let mut grid = crate::shell::prefs::sheet_grid_visible();
        if ui.checkbox(&mut grid, "Visible Grid").changed()
            && let Err(e) = crate::shell::prefs::set_sheet_grid_visible(grid)
        {
            self.messages.push(e);
        }
        for (label, flag, tip) in [
            ("Pin Numbers", &SHOW_PIN_NUMBERS, "The number beside each pin"),
            ("Pin Names", &SHOW_PIN_NAMES, "The name inside the part body"),
            ("Hidden Pins", &SHOW_HIDDEN_PINS, "Pins a part normally does not draw, such as some power pins"),
            ("Parameters", &SHOW_PARAMETERS, "The parameters written beside parts and directives (designators and comments stay)"),
            ("Hidden Parameters", &SHOW_HIDDEN_FIELDS, "Every parameter of each part, under it"),
            ("No ERC Markers", &SHOW_NO_ERC, "The crosses that silence the electrical rules check"),
            ("Directives", &SHOW_DIRECTIVES, "Parameter sets, blankets and compile masks"),
            ("Compile Masks", &SHOW_COMPILE_MASKS, "The boxes that keep part of a sheet out of the netlist, with Directives on"),
            ("Differential Pairs", &SHOW_DIFF_PAIRS, "The marks that make two nets a differential pair, with Directives on"),
            ("Net Colors", &SHOW_NET_COLORS, "Colour each net's wires"),
        ] {
            let mut on = flag.load(Relaxed);
            if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                flag.store(on, Relaxed);
            }
        }
        ui.weak("This changes the screen only, not exports or checks.");
    }

    fn vc_layers(&mut self, ui: &mut Ui) {
        let used = self.board_cache.used_layers();
        let current = (0..LAYER_SETS.len()).find(|&i| self.layers.iter().all(|l| l.visible == in_set(i, l.id)));
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.label("Layer Sets");
            egui::ComboBox::from_id_salt("vc_layer_set").selected_text(current.map_or("Custom", |i| LAYER_SETS[i])).show_ui(ui, |ui| {
                for (i, name) in LAYER_SETS.iter().enumerate() {
                    if ui.selectable_label(current == Some(i), *name).clicked() {
                        pick = Some(i);
                    }
                }
            });
        });
        if let Some(i) = pick {
            self.layers.iter_mut().for_each(|l| l.visible = in_set(i, l.id));
        }
        ui.checkbox(&mut self.pn.show.used_only, "Used layers only").on_hover_text("List only the layers that have objects on them, and the current layer");
        let (used_only, active) = (self.pn.show.used_only, self.active_layer);
        let mut make_current = None;
        for (g, title) in LAYER_GROUPS.iter().enumerate() {
            let rows: Vec<usize> = (0..self.layers.len())
                .filter(|&i| layer_group(self.layers[i].id) == g && (!used_only || i == active || self.layers[i].id == pcb::Layer::MultiLayer || used.contains(&self.layers[i].id)))
                .collect();
            if rows.is_empty() {
                continue;
            }
            let all_on = rows.iter().all(|&i| self.layers[i].visible);
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(("vc_group", g)), true)
                .show_header(ui, |ui| {
                    if super::params::eye(ui, all_on, "Show or hide every layer in the group") {
                        rows.iter().for_each(|&i| self.layers[i].visible = !all_on);
                    }
                    ui.strong(*title);
                })
                .body(|ui| {
                    for &i in &rows {
                        let l = &mut self.layers[i];
                        ui.horizontal(|ui| {
                            if super::params::eye(ui, l.visible, "Show or hide the layer") {
                                l.visible = !l.visible;
                            }
                            egui::color_picker::color_edit_button_srgba(ui, &mut l.color, egui::color_picker::Alpha::Opaque);
                            let name = if i == active { RichText::new(l.name).strong() } else { RichText::new(l.name) };
                            if ui.add(egui::Label::new(name).sense(Sense::click())).on_hover_text("Make current").clicked() {
                                make_current = Some(i);
                            }
                        });
                    }
                });
        }
        if let Some(i) = make_current {
            self.active_layer = i;
        }
        crate::shell::soon::section(ui, "System Colors");
        for name in ["Connection Lines", "Selections", "Default Grid Color", "Board Line Color", "Board Area Color", "Workspace Color"] {
            crate::shell::soon::field_row(ui, name);
        }
    }

    fn vc_options(&mut self, ui: &mut Ui) {
        use std::sync::atomic::Ordering::Relaxed;
        let s = &mut self.pn.show;
        crate::shell::soon::section(ui, "General Settings");
        let modes = ["Off", "Hide Other Layers", "Gray Scale Other Layers", "Monochrome Other Layers"];
        let styles = [super::SingleStyle::Hide, super::SingleStyle::GrayScale, super::SingleStyle::Monochrome];
        let now = if s.single { 1 + styles.iter().position(|x| *x == s.single_style).unwrap_or(0) } else { 0 };
        ui.horizontal(|ui| {
            ui.label("Single Layer Mode");
            egui::ComboBox::from_id_salt("vc_single").selected_text(modes[now]).show_ui(ui, |ui| {
                for (i, name) in modes.iter().enumerate() {
                    if ui.selectable_label(now == i, *name).clicked() {
                        s.single = i > 0;
                        s.single_style = styles[i.max(1) - 1];
                    }
                }
            });
        })
        .response
        .on_hover_text("Shift+S turns it on and off");
        ui.checkbox(&mut s.dim, format!("Dim inactive layers ({:.0}%)", super::DIM * 100.0)).on_hover_text("Draw every other copper, mask and paste layer faintly so the current one stands out");
        crate::shell::soon::section(ui, "Object Visibility");
        // Eye, name, then the transparency slider over the rest of the panel's width.
        let row = |ui: &mut Ui, on: &mut bool, name: &str, slot: Option<usize>| {
            ui.horizontal(|ui| {
                if super::params::eye(ui, *on, "Show or hide them") {
                    *on = !*on;
                }
                let r = ui.label(name);
                ui.add_space((84.0 - r.rect.width()).max(4.0));
                if let Some(i) = slot {
                    ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(40.0);
                    let mut v = view::OPACITY[i].load(Relaxed);
                    if ui.add(egui::Slider::new(&mut v, 0..=100).suffix("%")).on_hover_text("Transparency: how strongly they are drawn").changed() {
                        view::OPACITY[i].store(v, Relaxed);
                    }
                }
            });
        };
        for (i, name) in view::OBJECT_KINDS.iter().enumerate() {
            row(ui, &mut s.kinds[i], name, Some(i));
        }
        row(ui, &mut s.rats, "Connection Lines", None);
        let mut bodies = view::SHOW_BODIES.load(Relaxed);
        row(ui, &mut bodies, "3D Bodies", None);
        view::SHOW_BODIES.store(bodies, Relaxed);
        for name in ["Rooms", "Coordinates", "Points"] {
            crate::shell::soon::field_row(ui, name);
        }
        crate::shell::soon::section(ui, "Additional Options");
        for (flag, label) in [(&view::SHOW_PAD_NETS, "Show Pad Nets"), (&view::SHOW_PAD_NUMBERS, "Show Pad Numbers"), (&view::SHOW_VIA_NETS, "Show Via Nets"), (&view::SHOW_TRACK_NETS, "Net Names on Tracks"), (&view::SHOW_SPECIAL, "Special Strings")] {
            let mut on = flag.load(Relaxed);
            if ui.checkbox(&mut on, label).changed() {
                flag.store(on, Relaxed);
            }
        }
        for name in ["Test Point Markers", "Status Info"] {
            crate::shell::soon::field_row(ui, name);
        }
    }


    /// The Layer Stack Manager: the copper count, finished thickness and copper weights for the
    /// whole board, and each layer's name, kind, material, thickness and Dk, all as commands.
    pub(in crate::shell) fn pn_stack(&mut self, ui: &mut Ui, bi: usize) {
        // Altium's two tabs: the stack itself, and impedance profiles solved from it.
        let tab = egui::Id::unique("layer_stack_tab");
        let mut impedance: bool = ui.data(|d| d.get_temp(tab)).unwrap_or(false);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut impedance, false, "Stackup");
            ui.selectable_value(&mut impedance, true, "Impedance");
        });
        ui.data_mut(|d| d.insert_temp(tab, impedance));
        ui.separator();
        if impedance {
            return self.pn_impedance(ui, bi);
        }
        let Some(b) = self.session.project.boards.get(bi) else { return };
        let mm = self.units_mm;
        // A bare number typed into a length cell is in the current units.
        let len = move |t: String| if t.trim().parse::<f64>().is_ok() { format!("{}{}", t.trim(), if mm { "mm" } else { "mil" }) } else { t };
        let oz = |t: Coord| format!("{}oz", ((t as f64 / 35_000.0) * 100.0).round() / 100.0);
        let stack = &b.stack.layers;
        let cu = b.stack.copper_count();
        let mut ops: Vec<(&'static str, Value)> = vec![];
        let cells = &mut self.pn.cells;
        ui.horizontal(|ui| {
            heading(ui, "Layer Stack", Some(stack.len()));
            ui.separator();
            ui.weak("Copper layers");
            for n in [2usize, 4, 6, 8] {
                if ui.selectable_label(cu == n, n.to_string()).on_hover_text(format!("Rebuild the stack with {n} copper layers, keeping the finished thickness")).clicked() && cu != n {
                    ops.push(("pcb.stackup", json!({"board": bi, "layers": n})));
                }
            }
            // A fab's published stackup, ply by ply (pcb.stackup.presets).
            ui.menu_button("Preset", |ui| {
                for (name, note) in coppercraft_engine::commands::stackup::presets() {
                    if ui.button(name).on_hover_text(note).clicked() {
                        ops.push(("pcb.stackup", json!({"board": bi, "preset": name})));
                        ui.close();
                    }
                }
            });
            ui.separator();
            ui.weak("Finished");
            if let Some(t) = super::cell(ui, cells, "stack:total".into(), &super::len_text(b.thickness(), mm), 70.0) {
                ops.push(("pcb.stackup", json!({"board": bi, "thickness": len(t)})));
            }
            ui.weak("Outer copper");
            let outer = stack.iter().find(|l| matches!(l.kind, pcb::StackKind::Signal | pcb::StackKind::Plane)).map_or(35_000, |l| l.thickness);
            if let Some(t) = super::cell(ui, cells, "stack:outer".into(), &oz(outer), 50.0) {
                ops.push(("pcb.stackup", json!({"board": bi, "copper": t})));
            }
            if cu > 2 {
                ui.weak("Inner");
                let inner = stack.iter().filter(|l| matches!(l.kind, pcb::StackKind::Signal | pcb::StackKind::Plane)).nth(1).map_or(35_000, |l| l.thickness);
                if let Some(t) = super::cell(ui, cells, "stack:inner".into(), &oz(inner), 50.0) {
                    ops.push(("pcb.stackup", json!({"board": bi, "inner_copper": t})));
                }
            }
        });
        if stack.is_empty() {
            ui.weak("This board has no stack yet: pick a copper layer count above");
        }
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("stack").striped(true).num_columns(6).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
                for h in ["#", "Name", "Type", "Material", "Thickness", "Dk"] {
                    ui.strong(h);
                }
                ui.end_row();
                for (i, l) in stack.iter().enumerate() {
                    let set = |k: &str, v: Value| ("pcb.stackup.layer", json!({"board": bi, "layer": i, k: v}));
                    let copper = matches!(l.kind, pcb::StackKind::Signal | pcb::StackKind::Plane);
                    ui.weak(i.to_string());
                    ui.horizontal(|ui| {
                        let color = l.layer.map(|x| view::layer_color(x, cu)).unwrap_or(egui::Color32::from_gray(0x70));
                        swatch(ui, color);
                        if let Some(t) = super::cell(ui, cells, format!("stack:{i}:name"), &l.name, 110.0) {
                            ops.push(set("name", t.into()));
                        }
                    });
                    if copper {
                        let mut plane = l.kind == pcb::StackKind::Plane;
                        egui::ComboBox::from_id_salt(("stack_kind", i)).selected_text(if plane { "Plane" } else { "Signal" }).width(70.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut plane, false, "Signal");
                            ui.selectable_value(&mut plane, true, "Plane");
                        });
                        if plane != (l.kind == pcb::StackKind::Plane) {
                            ops.push(set("kind", (if plane { "plane" } else { "signal" }).into()));
                        }
                    } else {
                        ui.label(match l.kind {
                            pcb::StackKind::Dielectric => "Dielectric",
                            pcb::StackKind::SolderMask => "Solder mask",
                            pcb::StackKind::Overlay => "Silkscreen",
                            pcb::StackKind::Paste => "Paste",
                            _ => "",
                        });
                    }
                    if let Some(t) = super::cell(ui, cells, format!("stack:{i}:mat"), &l.material, 100.0) {
                        ops.push(set("material", t.into()));
                    }
                    let shown = if copper { oz(l.thickness) } else { super::len_text(l.thickness, mm) };
                    if let Some(t) = super::cell(ui, cells, format!("stack:{i}:t"), &shown, 70.0) {
                        ops.push(set("thickness", (if copper && t.trim().parse::<f64>().is_ok() { format!("{}oz", t.trim()) } else { len(t) }).into()));
                    }
                    if l.kind == pcb::StackKind::Dielectric {
                        if let Some(t) = super::cell(ui, cells, format!("stack:{i}:dk"), &l.dielectric_constant.map(|d| format!("{d:.2}")).unwrap_or_default(), 44.0) {
                            match t.trim().parse::<f64>() {
                                Ok(d) => ops.push(set("dk", d.into())),
                                Err(_) => ops.push(set("dk", t.into())),
                            }
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        });
        for (c, p) in ops {
            self.engine(c, p);
        }
    }

    /// PCB Filter: select board objects with a rule query and zoom to them.
    pub(super) fn pn_filter(&mut self, ui: &mut Ui) {
        let Some(bi) = self.pn_board() else {
            ui.weak("Open a PCB document");
            return;
        };
        let examples = ["IsVia", "InNet('GND')", "InNetClass('Power')", "IsComponent and OnLayer('Bottom Layer')", "IsTrack and OnLayer('Top Layer')", "IsPolygon"];
        let act = super::query::query_box(ui, &mut self.pn.query, "Select objects with the query language design rules use for their scope.", "InNet('GND') and IsVia", &examples, |_| {}, |ui, q| {
            // A net from the picker joins the query as InNet('..'); Apply runs it.
            if let Some(n) = crate::shell::net_pick::button(ui, "pn_filter_net") {
                crate::shell::net_pick::add_in_net(q, &n);
            }
            false
        });
        let apply = std::mem::take(&mut self.pn.query_go) || act == super::query::Act::Apply;
        if act == super::query::Act::Clear {
            self.pn.query_out = None;
            self.pn_select(vec![]);
        }
        if apply {
            self.pn.query_out = Some(self.session.run("pcb.select.query", json!({"board": bi, "query": self.pn.query})).map_err(|e| e.to_string()));
            if let (Some(Ok(_)), Some(b)) = (&self.pn.query_out, self.session.project.boards.get(bi)) {
                let mut r: Option<GRect> = None;
                for s in &self.session.selection {
                    if let Sel::Board { id, .. } = s {
                        let x = view::board_item_box(b, *id).or_else(|| b.components.iter().find(|c| c.id.0 == *id).map(|c| view::footprint_box(c)));
                        if let Some(x) = x {
                            r = Some(r.map_or(x, |r| r.union(x)));
                        }
                    }
                }
                if let Some(r) = r {
                    self.pn_zoom_to(r);
                }
            }
        }
        super::query::query_result(ui, &self.pn.query_out, |ui, v| {
            let n = v["selected"].as_u64().unwrap_or(0);
            let pads: Vec<&str> = v["pads"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            ui.label(format!("{n} object{} selected", if n == 1 { "" } else { "s" }));
            if !pads.is_empty() {
                ui.label(format!("{} component pad{} match:", pads.len(), if pads.len() == 1 { "" } else { "s" }));
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for p in &pads {
                            ui.monospace(*p);
                        }
                    });
                });
            }
        });
    }

    pub(super) fn pn_run_drc(&mut self, board: usize) {
        let Some(v) = self.engine("pcb.drc", json!({"board": board})) else { return };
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
        self.drc = Some((board, super::super::checks::drc_markers(&v)));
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
            heading(ui, "Rules", Some(b.rules.len()));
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
            ui.separator();
            ui.horizontal(|ui| {
                heading(ui, "Violations", self.pn.drc.as_ref().filter(|(of, ..)| *of == (bi, edits)).map(|(_, _, n)| *n));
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

/// View Configuration's layer groups, in Altium's order.
const LAYER_GROUPS: [&str; 6] = ["Signal Layers", "Plane Layers", "Mechanical Layers", "Overlay Layers", "Mask and Paste Layers", "Other Layers"];

/// The slot of layer `l` in [`LAYER_GROUPS`].
fn layer_group(l: pcb::Layer) -> usize {
    use pcb::Layer::*;
    match l {
        Copper(_) => 0,
        Plane(_) => 1,
        Mechanical(_) => 2,
        TopOverlay | BottomOverlay => 3,
        TopPaste | BottomPaste | TopSolder | BottomSolder => 4,
        KeepOut | DrillGuide | DrillDrawing | MultiLayer => 5,
    }
}

/// Altium's built-in layer sets.
const LAYER_SETS: [&str; 5] = ["All Layers", "Signal Layers", "Plane Layers", "Non-Signal Layers", "Mechanical Layers"];

/// Whether layer set `set` (by [`LAYER_SETS`]) shows layer `l`. Copper sets keep the
/// multi-layer pads and vias.
fn in_set(set: usize, l: pcb::Layer) -> bool {
    use pcb::Layer::*;
    match set {
        0 => true,
        1 => matches!(l, Copper(_) | MultiLayer),
        2 => matches!(l, Plane(_) | MultiLayer),
        3 => !matches!(l, Copper(_) | Plane(_)),
        _ => matches!(l, Mechanical(_)),
    }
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
    use super::super::Show;
    use coppercraft_model::pcb::Layer::*;

    #[test]
    fn a_check_made_before_an_edit_or_in_another_project_is_not_shown_as_the_boards() {
        use crate::shell::{DocKind, Shell};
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

    /// Every layer sits in one of View Configuration's groups, and the layer sets pick the
    /// layers Altium's do.
    #[test]
    fn layers_group_and_sets_choose_like_altium() {
        use super::{LAYER_GROUPS, in_set, layer_group};
        let layers = crate::shell::default_layers();
        assert!(layers.iter().all(|l| layer_group(l.id) < LAYER_GROUPS.len()));
        assert_eq!(LAYER_GROUPS[layer_group(Copper(1))], "Signal Layers");
        assert_eq!(LAYER_GROUPS[layer_group(Plane(1))], "Plane Layers");
        assert_eq!(LAYER_GROUPS[layer_group(BottomOverlay)], "Overlay Layers");
        assert_eq!(LAYER_GROUPS[layer_group(TopSolder)], "Mask and Paste Layers");
        assert_eq!(LAYER_GROUPS[layer_group(KeepOut)], "Other Layers");
        assert!(layers.iter().all(|l| in_set(0, l.id)));
        assert!(in_set(1, Copper(0)) && in_set(1, MultiLayer) && !in_set(1, TopOverlay));
        assert!(in_set(3, TopOverlay) && !in_set(3, Copper(1)));
        assert!(in_set(4, Mechanical(1)) && !in_set(4, KeepOut));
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
        use crate::shell::{DocKind, Shell};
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
