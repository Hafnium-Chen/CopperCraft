//! The window shell, laid out the way Altium users expect: menus, document tabs, Projects on the
//! left, Properties on the right, Messages below, the Active Bar over the canvas and, in a PCB
//! document, the layer tabs along the bottom. Drawn with our own glyphs, not Altium's artwork.

mod dev;
mod icons;
mod keys;

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Schematic,
    Pcb,
}

pub struct Doc {
    pub name: String,
    pub kind: DocKind,
    /// Screen pixels per mil.
    zoom: f32,
    /// Fit the document to the canvas on the next frame.
    fit: bool,
    /// World point (mils) at the canvas centre.
    centre: Pos2,
}

impl Doc {
    fn new(name: &str, kind: DocKind) -> Self {
        Self { name: name.into(), kind, zoom: 0.12, fit: true, centre: pos2(5500.0, 4250.0) }
    }
}

pub struct Layer {
    pub name: &'static str,
    pub color: Color32,
}

/// The default PCB layer tab order and colours an Altium user reads at a glance.
fn default_layers() -> Vec<Layer> {
    let l = |name, hex: u32| Layer { name, color: Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8) };
    vec![
        l("Top Layer", 0xFF0000),
        l("Bottom Layer", 0x0000FF),
        l("Mechanical 1", 0xFF00FF),
        l("Top Overlay", 0xFFFF00),
        l("Bottom Overlay", 0x808000),
        l("Top Paste", 0x808080),
        l("Bottom Paste", 0x800000),
        l("Top Solder", 0x800080),
        l("Bottom Solder", 0xFF00FF),
        l("Drill Guide", 0x800000),
        l("Keep-Out Layer", 0xFF00FF),
        l("Drill Drawing", 0xFF002A),
        l("Multi-Layer", 0xC0C0C0),
    ]
}

/// A menu entry: a command, a separator or a submenu.
pub enum Entry {
    Item { label: &'static str, command: &'static str, keys: &'static str },
    Sep,
    Sub { label: &'static str, entries: Vec<Entry> },
}

fn item(label: &'static str, command: &'static str, keys: &'static str) -> Entry {
    Entry::Item { label, command, keys }
}

fn sub(label: &'static str, entries: Vec<Entry>) -> Entry {
    Entry::Sub { label, entries }
}

/// The menu bar for a document kind, in Altium's order and wording.
pub fn menus(kind: DocKind) -> Vec<(&'static str, Vec<Entry>)> {
    use Entry::Sep;
    let file = vec![
        sub("New", vec![item("Project...", "app.project.new", ""), item("Schematic", "app.new.schematic", ""), item("PCB", "app.new.pcb", "")]),
        item("Open...", "app.open", "Ctrl+O"),
        item("Open Project...", "app.project.open", ""),
        Sep,
        item("Save", "app.save", "Ctrl+S"),
        item("Save As...", "app.save_as", ""),
        item("Save All", "app.save_all", ""),
        Sep,
        sub("Import", vec![item("Altium Project...", "app.import.altium", "")]),
        sub("Export", vec![item("KiCad Project...", "app.export.kicad", ""), item("Altium Project...", "app.export.altium", "")]),
        Sep,
        item("Exit", "app.exit", "Alt+F4"),
    ];
    let edit = vec![
        item("Undo", "edit.undo", "Ctrl+Z"),
        item("Redo", "edit.redo", "Ctrl+Y"),
        Sep,
        item("Cut", "edit.cut", "Ctrl+X"),
        item("Copy", "edit.copy", "Ctrl+C"),
        item("Paste", "edit.paste", "Ctrl+V"),
        item("Delete", "edit.delete", "Delete"),
        Sep,
        sub("Select", vec![item("All", "edit.select.all", "Ctrl+A"), item("Inside Area", "edit.select.inside", ""), item("Touching Line", "edit.select.touching_line", "")]),
        item("Find Similar Objects", "edit.find_similar", "Shift+F"),
        item("Find Text...", "edit.find", "Ctrl+F"),
        Sep,
        sub("Move", vec![item("Drag", "edit.drag", ""), item("Move", "edit.move", ""), item("Rotate Selection", "edit.rotate", "Space")]),
        sub("Align", vec![item("Align Left", "edit.align.left", ""), item("Align Right", "edit.align.right", ""), item("Align Top", "edit.align.top", "")]),
    ];
    let view = vec![
        item("Fit Document", "view.fit_document", "V,D"),
        item("Fit All Objects", "view.zoom_fit", "V,F"),
        item("Zoom In", "view.zoom_in", "PgUp"),
        item("Zoom Out", "view.zoom_out", "PgDn"),
        Sep,
        sub("Panels", vec![item("Projects", "view.panel.projects", ""), item("Properties", "view.panel.properties", ""), item("Messages", "view.panel.messages", "")]),
        item("Toggle Units", "view.toggle_units", "Ctrl+Q"),
        sub("Grids", vec![item("Cycle Snap Grid", "view.grid_menu", "G")]),
    ];
    let project = vec![
        item("Validate PCB Project", "project.validate", ""),
        item("Add Existing to Project...", "project.add_existing", ""),
        item("Remove from Project...", "project.remove", ""),
        Sep,
        item("Project Options...", "project.options", ""),
    ];
    let tools_common = vec![item("Preferences...", "app.preferences", "")];
    let reports = vec![item("Bill of Materials", "reports.bom", ""), item("Netlist", "reports.netlist", "")];
    let window = vec![item("Tile", "window.tile", ""), item("Close All", "window.close_all", "")];
    let help = vec![item("Shortcut Keys", "help.shortcuts", ""), item("About...", "help.about", "")];

    match kind {
        DocKind::Schematic => {
            let place = vec![
                item("Part...", "sch.place.part", "P,P"),
                item("Wire", "sch.place.wire", "P,W"),
                item("Bus", "sch.place.bus", "P,B"),
                item("Net Label", "sch.place.net_label", "P,N"),
                item("Power Port", "sch.place.power_port", "P,O"),
                item("Manual Junction", "sch.place.manual_junction", "P,J"),
                item("Port", "sch.place.port", "P,R"),
                item("Sheet Symbol", "sch.place.sheet_symbol", "P,S"),
                Sep,
                item("Text String", "sch.place.text", "P,T"),
            ];
            let design = vec![item("Update PCB Document", "sch.design.update_pcb", "D,U"), item("Netlist For Project", "sch.netlist", "")];
            let mut tools = vec![
                sub("Annotation", vec![item("Annotate Schematics...", "sch.tools.annotate", "T,A,A"), item("Reset Schematic Designators", "sch.annotate.reset", "")]),
                item("Cross Probe", "sch.cross_probe", ""),
                Sep,
            ];
            tools.extend(tools_common);
            vec![("File", file), ("Edit", edit), ("View", view), ("Project", project), ("Place", place), ("Design", design), ("Tools", tools), ("Reports", reports), ("Window", window), ("Help", help)]
        }
        DocKind::Pcb => {
            let place = vec![
                item("Component...", "pcb.place.component", "P,C"),
                item("Track", "pcb.place.line", "P,L"),
                item("Via", "pcb.place.via", "P,V"),
                item("Pad", "pcb.place.pad", "P,P"),
                item("Polygon Pour...", "pcb.place.polygon_pour", "P,G"),
                item("String", "pcb.place.string", "P,S"),
                item("Arc (Center)", "pcb.place.arc", "P,A"),
                item("Fill", "pcb.place.fill", "P,F"),
                item("Dimension", "pcb.place.dimension", "P,D"),
            ];
            let design = vec![item("Import Changes From Schematic", "pcb.design.import_changes", "D,I"), item("Rules...", "pcb.rules", "D,R"), item("Layer Stack Manager...", "pcb.layer_stack", "D,K")];
            let mut tools = vec![
                item("Design Rule Check...", "pcb.drc.run", "T,D,R"),
                sub("Polygon Pours", vec![item("Repour All", "pcb.tools.repour_all", "T,G,A")]),
                item("Cross Probe", "pcb.cross_probe", ""),
                Sep,
            ];
            tools.extend(tools_common);
            let route = vec![item("Interactive Routing", "pcb.route.interactive", "P,T"), item("Un-Route", "pcb.unroute", "")];
            vec![("File", file), ("Edit", edit), ("View", view), ("Project", project), ("Place", place), ("Design", design), ("Tools", tools), ("Route", route), ("Reports", reports), ("Window", window), ("Help", help)]
        }
    }
}

/// One Active Bar tool: a command and our own glyph (text for now, painted icons later).
struct Tool {
    glyph: &'static str,
    tip: &'static str,
    command: &'static str,
}

fn active_bar(kind: DocKind) -> Vec<Vec<Tool>> {
    let t = |glyph, tip, command| Tool { glyph, tip, command };
    match kind {
        DocKind::Schematic => vec![
            vec![t("select", "Select", "edit.select.inside")],
            vec![t("move", "Move", "edit.move")],
            vec![t("align", "Align", "edit.align.left")],
            vec![t("wire", "Wire (P,W)", "sch.place.wire"), t("bus", "Bus (P,B)", "sch.place.bus")],
            vec![t("power", "Power Port (P,O)", "sch.place.power_port")],
            vec![t("part", "Part (P,P)", "sch.place.part")],
            vec![t("net", "Net Label (P,N)", "sch.place.net_label"), t("port", "Port (P,R)", "sch.place.port")],
            vec![t("text", "Text String (P,T)", "sch.place.text")],
        ],
        DocKind::Pcb => vec![
            vec![t("select", "Select", "edit.select.inside")],
            vec![t("move", "Move", "edit.move")],
            vec![t("align", "Align", "edit.align.left")],
            vec![t("component", "Component (P,C)", "pcb.place.component")],
            vec![t("route", "Interactive Routing (P,T)", "pcb.route.interactive")],
            vec![t("via", "Via (P,V)", "pcb.place.via"), t("pad", "Pad (P,P)", "pcb.place.pad")],
            vec![t("polygon", "Polygon Pour (P,G)", "pcb.place.polygon_pour"), t("fill", "Fill (P,F)", "pcb.place.fill")],
            vec![t("track", "Track (P,L)", "pcb.place.line"), t("string", "String (P,S)", "pcb.place.string")],
            vec![t("dimension", "Dimension (P,D)", "pcb.place.dimension")],
        ],
    }
}

pub struct Shell {
    docs: Vec<Doc>,
    active: usize,
    messages: Vec<String>,
    layers: Vec<Layer>,
    active_layer: usize,
    units_mm: bool,
    cursor_mils: Option<Pos2>,
    show_projects: bool,
    show_properties: bool,
    show_messages: bool,
    keys: keys::Keys,
    dev: dev::Dev,
}

impl Shell {
    pub fn new(ctx: &egui::Context) -> Self {
        ctx.set_visuals(egui::Visuals::dark());
        Self {
            docs: vec![Doc::new("Sheet1.SchDoc", DocKind::Schematic), Doc::new("PCB1.PcbDoc", DocKind::Pcb)],
            active: 0,
            messages: vec!["Copperforge started".into()],
            layers: default_layers(),
            active_layer: 0,
            units_mm: false,
            cursor_mils: None,
            show_projects: true,
            show_properties: true,
            show_messages: true,
            keys: keys::Keys::altium(),
            dev: dev::Dev::from_env(),
        }
    }

    fn kind(&self) -> DocKind {
        self.docs[self.active].kind
    }

    /// Every menu item, tool and shortcut ends here. Shell-level commands run now; the rest are
    /// logged until the engine (day 8) owns them.
    pub fn dispatch(&mut self, command: &str) {
        match command {
            "view.toggle_units" => self.units_mm = !self.units_mm,
            "view.panel.projects" => self.show_projects = !self.show_projects,
            "view.panel.properties" => self.show_properties = !self.show_properties,
            "view.panel.messages" => self.show_messages = !self.show_messages,
            "view.fit_document" | "view.zoom_fit" => self.docs[self.active].fit = true,
            "view.zoom_in" => self.docs[self.active].zoom *= 1.25,
            "view.zoom_out" => self.docs[self.active].zoom /= 1.25,
            "pcb.layer.next_signal" if self.kind() == DocKind::Pcb => self.active_layer = (self.active_layer + 1) % self.layers.len(),
            _ => {}
        }
        self.messages.push(format!("command: {command}"));
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let (keys, context) = (&self.keys, self.context());
        egui::MenuBar::new().ui(ui, |ui| {
            for (title, entries) in menus(self.kind()) {
                ui.menu_button(title, |ui| show_entries(ui, &entries, &mut chosen, &|c| keys.shortcut(c, context)));
            }
        });
        if let Some(c) = chosen {
            self.dispatch(c);
        }
    }

    fn doc_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (i, d) in self.docs.iter().enumerate() {
                icons::paint(ui.painter(), Rect::from_min_size(ui.cursor().min + vec2(0.0, 3.0), Vec2::splat(14.0)), if d.kind == DocKind::Schematic { "sheet" } else { "board" }, ui.visuals().text_color());
                ui.add_space(16.0);
                if ui.selectable_label(i == self.active, &d.name).clicked() {
                    self.active = i;
                }
            }
        });
    }

    fn projects(&mut self, ui: &mut egui::Ui) {
        ui.heading("Projects");
        ui.separator();
        egui::CollapsingHeader::new("Untitled.PrjPcb").default_open(true).show(ui, |ui| {
            egui::CollapsingHeader::new("Source Documents").default_open(true).show(ui, |ui| {
                for i in 0..self.docs.len() {
                    if ui.selectable_label(i == self.active, &self.docs[i].name).clicked() {
                        self.active = i;
                    }
                }
            });
            egui::CollapsingHeader::new("Libraries").show(ui, |ui| {
                ui.weak("Pinned part libraries (git)");
            });
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        ui.heading("Properties");
        ui.separator();
        let doc = &self.docs[self.active];
        ui.label(if doc.kind == DocKind::Schematic { "Document Options" } else { "Board" });
        egui::Grid::new("props").num_columns(2).show(ui, |ui| {
            ui.label("Units");
            ui.label(if self.units_mm { "mm" } else { "mils" });
            ui.end_row();
            ui.label("Snap Grid");
            ui.label(if doc.kind == DocKind::Schematic { "100mil" } else { "5mil" });
            ui.end_row();
            if doc.kind == DocKind::Pcb {
                ui.label("Current Layer");
                ui.label(self.layers[self.active_layer].name);
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.weak("Nothing selected");
    }

    fn messages_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Messages");
            if ui.small_button("Clear").clicked() {
                self.messages.clear();
            }
        });
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for m in &self.messages {
                ui.monospace(m);
            }
        });
    }

    fn layer_tabs(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| ui.horizontal(|ui| {
            for (i, l) in self.layers.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.fonts_mut(|f| f.layout_no_wrap(l.name.into(), FontId::proportional(12.0), Color32::WHITE).size().x) + 22.0, 20.0), Sense::click());
                let selected = i == self.active_layer;
                let fill = if selected { ui.visuals().widgets.active.bg_fill } else { ui.visuals().widgets.inactive.bg_fill };
                ui.painter().rect_filled(r, 2.0, fill);
                ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(5.0, 6.0), vec2(8.0, 8.0)), 1.0, l.color);
                ui.painter().text(r.min + vec2(17.0, 10.0), Align2::LEFT_CENTER, l.name, FontId::proportional(12.0), ui.visuals().text_color());
                if resp.clicked() {
                    self.active_layer = i;
                }
            }
        }));
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match self.cursor_mils {
                Some(p) if self.units_mm => ui.monospace(format!("X:{:.3}mm Y:{:.3}mm", p.x * 0.0254, p.y * 0.0254)),
                Some(p) => ui.monospace(format!("X:{:.0}mil Y:{:.0}mil", p.x, p.y)),
                None => ui.monospace("X:- Y:-"),
            };
            ui.separator();
            ui.monospace(if self.kind() == DocKind::Schematic { "Grid:100mil" } else { "Grid:5mil" });
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let kind = self.kind();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let doc = &mut self.docs[self.active];
        if doc.fit {
            let extent = if kind == DocKind::Schematic { vec2(11000.0, 8500.0) } else { vec2(11000.0, 8500.0) };
            doc.zoom = (rect.width() / extent.x).min(rect.height() / extent.y) * 0.94;
            doc.centre = pos2(extent.x / 2.0, extent.y / 2.0);
            doc.fit = false;
        }
        // Right-drag pans, the wheel zooms about the cursor (Altium's defaults).
        if resp.dragged_by(egui::PointerButton::Secondary) {
            doc.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / doc.zoom;
        }
        let to_screen = |doc: &Doc, w: Pos2| rect.center() + vec2(w.x - doc.centre.x, doc.centre.y - w.y) * doc.zoom;
        let to_world = |doc: &Doc, s: Pos2| doc.centre + vec2(s.x - rect.center().x, rect.center().y - s.y) / doc.zoom;
        if let Some(hover) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let before = to_world(doc, hover);
                doc.zoom = (doc.zoom * (1.0 + scroll * 0.002)).clamp(0.005, 50.0);
                let after = to_world(doc, hover);
                doc.centre += before - after;
            }
            self.cursor_mils = Some(to_world(doc, hover));
        } else {
            self.cursor_mils = None;
        }
        let p = ui.painter_at(rect);
        match kind {
            DocKind::Schematic => {
                p.rect_filled(rect, 0.0, Color32::from_gray(0xD8));
                // An A4-ish sheet (11000 x 8500 mil) with its border, like a new SchDoc.
                let sheet = Rect::from_two_pos(to_screen(doc, pos2(0.0, 0.0)), to_screen(doc, pos2(11000.0, 8500.0)));
                p.rect_filled(sheet, 0.0, Color32::from_rgb(0xFF, 0xFC, 0xF8));
                p.rect_stroke(sheet, 0.0, Stroke::new(1.0, Color32::from_rgb(0x80, 0x00, 0x00)), egui::StrokeKind::Inside);
                grid(&p, rect, doc, 100.0, Color32::from_gray(0xE4), &to_screen);
            }
            DocKind::Pcb => {
                p.rect_filled(rect, 0.0, Color32::BLACK);
                grid(&p, rect, doc, 100.0, Color32::from_gray(0x30), &to_screen);
                let board = Rect::from_two_pos(to_screen(doc, pos2(3000.0, 2000.0)), to_screen(doc, pos2(8000.0, 6500.0)));
                p.rect_stroke(board, 0.0, Stroke::new(1.5, Color32::from_rgb(0xFF, 0x00, 0xFF)), egui::StrokeKind::Middle);
            }
        }
        self.active_bar_overlay(ui, rect);
        self.chord_hint(ui.ctx(), rect.min + vec2(12.0, 44.0));
    }

    fn active_bar_overlay(&mut self, ui: &mut egui::Ui, canvas: Rect) {
        let mut chosen = None;
        egui::Area::new(egui::Id::unique("active_bar"))
            .fixed_pos(pos2(canvas.center().x - 150.0, canvas.top() + 6.0))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for group in active_bar(self.kind()) {
                            let first = &group[0];
                            let r = icons::button(ui, first.glyph, 26.0).on_hover_text(first.tip);
                            if r.clicked() {
                                chosen = Some(first.command);
                            }
                            // Right-click opens the group's other tools, as on the Active Bar.
                            if group.len() > 1 {
                                r.context_menu(|ui| {
                                    for t in &group {
                                        if ui.horizontal(|ui| { let r = icons::button(ui, t.glyph, 20.0); ui.label(t.tip); r }).inner.clicked() {
                                            chosen = Some(t.command);
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        }
                    });
                });
            });
        if let Some(c) = chosen {
            self.dispatch(c);
        }
    }
}

fn grid(p: &egui::Painter, rect: Rect, doc: &Doc, step: f32, color: Color32, to_screen: &dyn Fn(&Doc, Pos2) -> Pos2) {
    let px = step * doc.zoom;
    if px < 6.0 {
        return;
    }
    let tl = doc.centre + vec2(-rect.width() / 2.0, rect.height() / 2.0) / doc.zoom;
    let br = doc.centre + vec2(rect.width() / 2.0, -rect.height() / 2.0) / doc.zoom;
    let mut x = (tl.x / step).floor() * step;
    while x <= br.x {
        let s = to_screen(doc, pos2(x, 0.0));
        p.vline(s.x, rect.y_range(), Stroke::new(1.0, color));
        x += step;
    }
    let mut y = (br.y / step).floor() * step;
    while y <= tl.y {
        let s = to_screen(doc, pos2(0.0, y));
        p.hline(rect.x_range(), s.y, Stroke::new(1.0, color));
        y += step;
    }
}

/// `shortcut` gives the keymap's keys for a command; the menu's own text is the fallback.
fn show_entries(ui: &mut egui::Ui, entries: &[Entry], chosen: &mut Option<&'static str>, shortcut: &dyn Fn(&str) -> Option<String>) {
    for e in entries {
        match e {
            Entry::Item { label, command, keys } => {
                let keys = shortcut(command).unwrap_or_else(|| keys.to_string());
                let b = egui::Button::new(*label).shortcut_text(keys);
                if ui.add(b).clicked() {
                    *chosen = Some(command);
                    ui.close();
                }
            }
            Entry::Sep => {
                ui.separator();
            }
            Entry::Sub { label, entries } => {
                ui.menu_button(*label, |ui| show_entries(ui, entries, chosen, shortcut));
            }
        }
    }
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Ok(i) = std::env::var("COPPERFORGE_DOC").map(|d| d.parse::<usize>().unwrap_or(0)) {
            if self.dev.frame == 0 && i < self.docs.len() {
                self.active = i;
            }
        }
        self.dev_frame(&ctx);
        self.handle_keys(&ctx);
        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.show_projects {
            egui::Panel::left("projects").default_size(240.0).resizable(true).show(ui, |ui| self.projects(ui));
        }
        if self.show_properties {
            egui::Panel::right("properties").default_size(280.0).resizable(true).show(ui, |ui| self.properties(ui));
        }
        if self.show_messages {
            egui::Panel::bottom("messages").default_size(120.0).resizable(true).show(ui, |ui| self.messages_panel(ui));
        }
        egui::Panel::top("doc_tabs").show(ui, |ui| self.doc_tabs(ui));
        if self.kind() == DocKind::Pcb {
            egui::Panel::bottom("layer_tabs").show(ui, |ui| self.layer_tabs(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.canvas(ui));
    }
}
