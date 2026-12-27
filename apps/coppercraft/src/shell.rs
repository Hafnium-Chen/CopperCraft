//! The window shell, laid out the way Altium users expect: menus, document tabs, Projects on the
//! left, Properties on the right, Messages below, the Active Bar over the canvas and, in a PCB
//! document, the layer tabs along the bottom. Drawn with our own glyphs, not Altium's artwork.

mod accel;
mod agents;
mod altium_watch;
mod annotation;
mod project_options;
mod sheet_marks;
mod component_links;
mod component_mgmt;
mod bom_doc;
mod bom_export;
mod bom_table;
#[cfg(test)]
mod bom_tests;
mod stack_doc;
mod back_annotate;
mod board_open;
mod clean_check;
mod board_panel;
mod project_open;
mod param_manager;
mod autopanel;
mod dev;
mod doc_tabs;
mod doc_windows;
mod docking;
mod icons;
mod kit_text;
mod key_toast;
mod leaving;
mod lining;
mod poly_grips;
mod keys;
mod msgs;
mod msgs_panel;
mod native_menu;
mod outline;
mod panels;
mod part_wizard;
mod recovery;
mod compare;
mod export_anyway;
mod file_menu;
mod control;
mod guide;
mod storage;
mod jump;
mod sch_extra;
mod fp_manager;
mod update_symbols;
mod reports;
mod measure_snap;
mod rules_editor;
mod replace_part;
mod sch_menu;
mod sch_tools;
mod schlib_tools;
mod sch_snap;
mod wire_grips;
mod sheet_frame;
mod sheet_panel;
mod prop_rows;
mod props;
mod soon;
#[cfg(test)]
mod dead_buttons;
#[cfg(test)]
mod release_view;
pub(crate) mod dialog;
mod popout;
mod net_pick;
mod panel_fields;
mod panel_parts;
mod panel_rows;
mod part_rows;
mod pause;
mod plane_note;
mod boardtools;
mod pair_tools;
mod tiles;
mod layer_tabs;
mod flat;
mod pointer;
mod tune_tool;
mod checks;
mod smart_pdf;
mod page_setup;
mod eco;
mod stackup_pick;
mod engine_run;
mod findbox;
mod focus;
mod font_pick;
mod footprint_tools;
mod areas;
mod board_edit;
mod board_props;
mod part_item;
mod boxsel;
mod pickable;
mod sch_filter;
mod sel_filter;
mod boardpaste;
mod stitching;
mod dimtool;
mod trackedit;
mod pad_array;
mod selmore;
mod aligndlg;
mod netdlg;
mod fp_choose;
mod contribute;
mod need_footprint;
mod via_pick;
mod size_pick;
mod pour_mgr;
mod stale_pours;
mod blocked_pours;
mod pair_offer;
mod pick_list;
mod panelize;
mod outputs;
mod cover;
mod cross;
mod live_route;
mod help;
mod home;
mod jobs;
mod release_notes;
mod whats_new;
mod set_up;
mod new_project;
pub(crate) mod prefs;
mod presets;
mod tools;
mod turn;
mod two_points;
mod summary;
mod outjob_doc;
mod drc_doc;
mod gerber_doc;
mod libdoc;
mod viewcmds;
mod variant_marks;
mod variant_mgmt;
mod view3d;
mod planning;
mod updates;

use crate::view;
use coppercraft_engine::Session;
use coppercraft_model::pcb;
use egui::{Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocKind {
    Schematic,
    Pcb,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The whole sheet or board.
    Document,
    /// Everything placed, as Altium's Fit All Objects.
    Objects,
    /// The board shape (the whole board when it has none), as Altium's Fit Board.
    Board,
    /// This part of it, with some of what is round it.
    Area(coppercraft_model::geom::Rect),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum DocKey {
    Design(DocKind, u64),
    Part(DocKind, String),
    Erc,
    Drc(coppercraft_model::Id),
    Gerber(std::path::PathBuf),
    Stack(u64),
    Bom,
    OutputJob(std::path::PathBuf),
}

pub struct Doc {
    key: DocKey,
    pub name: String,
    pub kind: DocKind,
    /// The sheet or board index in the project.
    pub index: usize,
    /// Screen pixels per mil.
    zoom: f32,
    /// Fit the document to the canvas on the next frame.
    fit: Option<Fit>,
    /// World point (mils) at the canvas centre.
    centre: Pos2,
    /// The canvas it was last drawn in, and the part of that no panel covers.
    drawn: Option<(Rect, Rect)>,
}

impl Doc {
    fn new(key: DocKey, name: String, kind: DocKind, index: usize) -> Self {
        let fit = if kind == DocKind::Pcb { Fit::Board } else { Fit::Objects };
        Self { key, name, kind, index, zoom: 0.12, fit: Some(fit), centre: pos2(5500.0, 4250.0), drawn: None }
    }

    /// Centre on `r` with some of what is round it.
    fn look_at(&mut self, r: coppercraft_model::geom::Rect) {
        let mil = |v: i64| v as f32 / view::NM_PER_MIL;
        let centre = r.centre();
        self.centre = pos2(mil(centre.x), mil(centre.y));
        self.zoom = (500.0 / mil(r.width().max(r.height())).max(100.0)).clamp(0.005, 50.0);
        self.fit = None;
    }

    fn xf(&self, canvas: Rect) -> view::Xf {
        view::Xf { screen: canvas.center(), centre: self.centre, zoom: self.zoom }
    }

    fn to_screen(&self, canvas: Rect, w: Pos2) -> Pos2 {
        canvas.center() + vec2(w.x - self.centre.x, self.centre.y - w.y) * self.zoom
    }

    fn to_world(&self, canvas: Rect, s: Pos2) -> Pos2 {
        self.centre + vec2(s.x - canvas.center().x, canvas.center().y - s.y) / self.zoom
    }

    /// Right-drag pans, the wheel zooms about the cursor (Altium's defaults).
    fn navigate(&mut self, resp: &egui::Response, wheel: bool) {
        if resp.dragged_by(egui::PointerButton::Secondary) {
            self.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / self.zoom;
        }
        let scroll = if wheel { resp.ctx.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        if scroll != 0.0 && let Some(hover) = resp.hover_pos() {
            let before = self.to_world(resp.rect, hover);
            self.zoom = (self.zoom * (1.0 + scroll * 0.002)).clamp(0.005, 50.0);
            let after = self.to_world(resp.rect, hover);
            self.centre += before - after;
        }
    }
}

pub struct Layer {
    pub name: &'static str,
    pub id: pcb::Layer,
    pub color: Color32,
    pub visible: bool,
}

/// The default PCB layer tab order and colours an Altium user reads at a glance.
fn default_layers() -> Vec<Layer> {
    use pcb::Layer as L;
    let l = |name, id| Layer { name, id, color: view::layer_color(id, 2), visible: true };
    vec![
        l("Top Layer", L::Copper(0)),
        l("Bottom Layer", L::Copper(1)),
        l("Mechanical 1", L::Mechanical(1)),
        l("Top Overlay", L::TopOverlay),
        l("Bottom Overlay", L::BottomOverlay),
        l("Top Paste", L::TopPaste),
        l("Bottom Paste", L::BottomPaste),
        l("Top Solder", L::TopSolder),
        l("Bottom Solder", L::BottomSolder),
        l("Drill Guide", L::DrillGuide),
        l("Keep-Out Layer", L::KeepOut),
        l("Drill Drawing", L::DrillDrawing),
        l("Multi-Layer", L::MultiLayer),
    ]
}

/// Make the layer tabs `tabs`, keeping each layer's visibility and the current layer when it
/// is still there. Names are interned: a session sees a few dozen at most.
fn sync_layers(layers: &mut Vec<Layer>, active: &mut usize, tabs: Vec<(pcb::Layer, String)>, copper: usize) {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let mut intern = |s: String| match names.iter().find(|n| **n == s) {
        Some(n) => *n,
        None => {
            let n: &'static str = Box::leak(s.into_boxed_str());
            names.push(n);
            n
        }
    };
    let current = layers.get(*active).map(|l| l.id);
    let new: Vec<Layer> = tabs
        .into_iter()
        .map(|(id, name)| Layer { name: intern(name), id, color: view::layer_color(id, copper), visible: layers.iter().find(|l| l.id == id).is_none_or(|l| l.visible) })
        .collect();
    if new.iter().map(|l| (l.id, l.name, l.color)).ne(layers.iter().map(|l| (l.id, l.name, l.color))) {
        *active = new.iter().position(|l| Some(l.id) == current).unwrap_or(0);
        *layers = new;
    }
}

/// Show each layer but those in `hidden`: how a board's layers are when it is opened.
fn hide_layers(layers: &mut [Layer], hidden: &[pcb::Layer]) {
    layers.iter_mut().for_each(|l| l.visible = !hidden.contains(&l.id));
}

/// The board whose layers the canvas shows, and the hidden layers of the other boards looked at.
#[derive(Default)]
struct LayerViews {
    board: Option<u64>,
    hidden: std::collections::HashMap<u64, Vec<pcb::Layer>>,
}

impl LayerViews {
    /// Turn `layers` (already `board`'s) to the board on the canvas: as it was left, or as it opens.
    fn open(&mut self, layers: &mut [Layer], left: Vec<pcb::Layer>, board: &pcb::Board) {
        if self.board == Some(board.id.0) {
            return;
        }
        if let Some(old) = self.board.replace(board.id.0) {
            self.hidden.insert(old, left);
        }
        let own = || board.options.as_ref().map(|o| o.hidden_layers.clone()).unwrap_or_default();
        hide_layers(layers, &self.hidden.remove(&board.id.0).unwrap_or_else(own));
    }
}

pub struct Shell {
    session: Session,
    docs: Vec<Doc>,
    closed_part_tabs: Vec<(String, DocKind)>,
    document_changes: coppercraft_engine::DocumentChanges,
    document_change_revision: Option<(u64, u64)>,
    active: usize,
    messages: msgs::Msgs,
    msg_view: msgs::View,
    msg_lists: msgs_panel::Lists,
    /// The status bar's line about the last import or export, empty when there is nothing to say.
    notice: String,
    log_view: msgs::LogView,
    /// What the panels that come forward by themselves saw last frame (shell/autopanel.rs).
    auto: autopanel::Auto,
    layers: Vec<Layer>,
    active_layer: usize,
    units_mm: bool,
    cursor_mils: Option<Pos2>,
    keys: keys::Keys,
    native: native_menu::Native,
    dev: dev::Dev,
    ui: outline::Ui,
    /// The panels on screen, which the Panels list ticks.
    open_panels: Vec<String>,
    dock_tab: [Option<String>; 3],
    /// The dockable panel layout (shell/docking.rs), and layout changes waiting for the next frame.
    docking: Option<Box<docking::Docking>>,
    dock_requests: Vec<docking::Request>,
    tool: tools::Tool,
    opts: tools::Opts,
    /// Where a select-tool drag began (nm).
    drag: Option<coppercraft_model::geom::Point>,
    /// The drag's snapped offset and the project as it would be after it, for the live view.
    drag_view: Option<(coppercraft_model::geom::Point, coppercraft_model::Project)>,
    /// The active board, ready to draw; rebuilt when the design or the view filters change.
    board_cache: view::BoardCache,
    /// Panels with their copies stamped in, for 2D, the tiles and 3D.
    flats: flat::Flats,
    board_pick_cache: std::cell::RefCell<view::BoardPickCache>,
    sheet_cache: view::SheetCache,
    tiles: tiles::Tiles,
    windows: doc_windows::Windows,
    /// The last board the ratsnest was worked out for, and its connections.
    rats: board_open::Rats,
    stale_pours: stale_pours::StalePours,
    blocked: blocked_pours::BlockedPours,
    plane_note: Option<plane_note::PlaneNote>,
    board_open: board_open::BoardOpen,
    layer_views: LayerViews,
    /// Violation markers from the last Design Rule Check, by board.
    drc: Option<(usize, Vec<checks::DrcMarker>)>,
    check_reports: Vec<drc_doc::Report>,
    /// The popup of a check that found nothing.
    clean: Option<clean_check::Clean>,
    /// Messages that point at a place: (message index, board, location).
    /// State of the panels in shell/panels.rs.
    pn: panels::State,
    bom: bom_doc::State,
    /// Schematic placing tools beyond the basic ones (ports, sheet symbols, buses, text).
    st: sch_tools::State,
    ssnap: sch_snap::State,
    lining: lining::State,
    poly: poly_grips::State,
    /// The press of a two-point tool's drag (shell/two_points.rs).
    two: two_points::State,
    /// The net highlighted with Ctrl+click: (board, net), until Esc or a click on nothing.
    net_hl: Option<(usize, pcb::NetId)>,
    /// The net of the copper under the cursor ("No Net" for copper on none).
    hover_net: Option<String>,
    /// Design > Rules, the PCB Rules and Constraints Editor.
    rules_ed: rules_editor::RulesEditor,
    /// Design > Make Part.
    wiz: part_wizard::Wizard,
    eco: eco::Eco,
    stackup_pick: stackup_pick::Picker,
    /// Edit > Find Text and Replace Text.
    findbox: findbox::FindBox,
    /// Cross-probing between the schematic and the board (shell/cross.rs).
    cross: cross::Cross,
    /// What the selected blanket covers (shell/cover.rs).
    cover: cover::Cover,
    /// What the electrical check finds, marked on the sheet as you edit (shell/sheet_marks.rs).
    sheet_marks: sheet_marks::State,
    /// Project > Project Options while it is open (shell/project_options.rs).
    project_options: Option<project_options::Draft>,
    /// Area tool settings and the Polygon Pour Manager (shell/areas.rs).
    areas: areas::Areas,
    /// Paste Special and Paste Array on boards (shell/boardpaste.rs).
    bpaste: boardpaste::BoardPaste,
    page: page_setup::PageSetup,
    /// Teardrops and via stitching dialogs (shell/stitching.rs).
    stitch: stitching::Stitching,
    pad_array: pad_array::PadArray,
    /// Linear Dimension settings (shell/dimtool.rs).
    dimtool: dimtool::DimTool,
    /// Align... and Position Component Text dialogs (shell/aligndlg.rs).
    align: aligndlg::AlignDlg,
    /// Place > Embedded Board Array/Panelize (shell/panelize.rs).
    panel_dlg: panelize::PanelDlg,
    /// The interactive route in progress.
    live: Option<live_route::Live>,
    /// Autosave, crash recovery and the unsaved-changes prompt (shell/recovery.rs).
    rec: recovery::State,
    /// Compare mode: the design against a saved revision.
    cmp: compare::State,
    /// Storage Manager: the project's history and its windows (shell/storage).
    store: storage::State,
    altium: altium_watch::State,
    /// Open, Save As, Recent Projects, Close and the Undo History window (shell/file_menu.rs).
    fm: file_menu::State,
    /// The Home page tab (shell/home.rs) and File > New > Project (shell/new_project.rs).
    home: home::State,
    /// The one task the window waits for, and its progress popup.
    jobs: jobs::Jobs,
    /// An export that was stopped, while the window that asks about it is open.
    stopped: Option<export_anyway::Stopped>,
    updates: updates::Updates,
    whats_new: whats_new::State,
    set_up: set_up::State,
    np: new_project::Dialog,
    /// Schematic annotation preview.
    annotation: Option<annotation::Annotation>,
    back_annotate: Option<back_annotate::BackAnnotate>,
    param_manager: Option<param_manager::ParamManager>,
    /// Tools > Preferences (shell/prefs.rs).
    prefs_ui: prefs::Dialog,
    /// Board editing tools and dialogs (shell/board_edit.rs).
    be: board_edit::State,
    /// The Reports menu dialogs, Project > Variants and Measure Distance (shell/reports.rs).
    rep: reports::State,
    /// Project > Variants.
    variants: variant_mgmt::State,
    /// The Agents panel (shell/agents.rs).
    agents: agents::State,
}

impl Shell {
    pub fn new(ctx: &egui::Context, open: Option<std::path::PathBuf>) -> Self {
        solidcraft_theme::set_dark(prefs::get().dark);
        prefs::apply_theme(ctx);
        icons::install();
        kit_text::install();
        let mut ui = outline::Ui::load();
        let mut keys = keys::Keys::new(presets::load(prefs::get().keymap));
        keys::bind_menus(&mut ui, &mut keys);
        let mut shell = Self {
            session: { let mut s = coppercraft_engine::session(); s.refill_pours = false; s.device_sheet_folders = prefs::device_sheet_folders(); s.altium_originals = originals(); s },
            docs: vec![],
            closed_part_tabs: vec![],
            document_changes: Default::default(),
            document_change_revision: None,
            active: 0,
            messages: { let mut m = msgs::Msgs::default(); m.push("CopperCraft started".into()); m },
            msg_view: Default::default(),
            msg_lists: Default::default(),
            notice: String::new(),
            log_view: Default::default(),
            auto: Default::default(),
            layers: default_layers(),
            active_layer: 0,
            units_mm: prefs::get().units_mm,
            cursor_mils: None,
            keys,
            native: Default::default(),
            dev: dev::Dev::from_env(),
            ui,
            open_panels: ["projects", "navigator", "properties", "components", "messages"].iter().map(|p| format!("view.panel.{p}")).collect(),
            dock_tab: [None, None, None],
            docking: None,
            dock_requests: vec![],
            tool: tools::Tool::Select,
            opts: tools::Opts::default(),
            drag: None,
            drag_view: None,
            board_cache: view::BoardCache::default(),
            flats: Default::default(),
            board_pick_cache: Default::default(),
            sheet_cache: view::SheetCache::default(),
            tiles: tiles::Tiles::default(),
            windows: Default::default(),
            rats: None,
            stale_pours: Default::default(),
            blocked: Default::default(),
            plane_note: None,
            board_open: Default::default(),
            layer_views: Default::default(),
            drc: None,
            check_reports: vec![],
            clean: None,
            pn: Default::default(),
            bom: Default::default(),
            st: Default::default(),
            ssnap: Default::default(),
            lining: Default::default(),
            poly: Default::default(),
            two: Default::default(),
            net_hl: None,
            hover_net: None,
            rules_ed: Default::default(),
            wiz: Default::default(),
            eco: Default::default(),
            stackup_pick: Default::default(),
            findbox: Default::default(),
            cross: Default::default(),
            cover: Default::default(),
            sheet_marks: Default::default(),
            project_options: None,
            areas: Default::default(),
            bpaste: Default::default(),
            page: page_setup::PageSetup::remembered(),
            stitch: Default::default(),
            pad_array: Default::default(),
            dimtool: Default::default(),
            align: Default::default(),
            panel_dlg: Default::default(),
            live: None,
            rec: Default::default(),
            cmp: Default::default(),
            store: Default::default(),
            altium: Default::default(),
            fm: Default::default(),
            home: home::State::new(home::at_start(open.is_some())),
            jobs: jobs::Jobs::new(ctx),
            stopped: None,
            updates: Default::default(),
            whats_new: Default::default(),
            set_up: Default::default(),
            np: Default::default(),
            annotation: None,
            back_annotate: None,
            param_manager: None,
            prefs_ui: Default::default(),
            be: Default::default(),
            rep: Default::default(),
            variants: Default::default(),
            agents: Default::default(),
        };
        match open {
            Some(path) => shell.open(&path),
            None => shell.new_project(),
        }
        shell.dev_wizard();
        shell
    }

    /// A new project with one empty sheet and board, as Altium's File > New > Project gives.
    fn new_project(&mut self) {
        let mut s = coppercraft_engine::session();
        let steps = json!([
            {"command": "project.new", "params": {"name": "Untitled"}},
            {"command": "sch.sheet.add", "params": prefs::new_sheet("Sheet1")},
            {"command": "pcb.board.add", "params": {"name": "PCB1"}},
        ]);
        s.run_script(&steps).expect("new project");
        s.reset_history();
        s.dirty = false;
        self.replace_project_session(s);
        self.rebuild_docs();
    }

    /// No project: only the Home page, until one is opened or made. A sheet or board added now starts one.
    fn no_project(&mut self) {
        let mut s = coppercraft_engine::session();
        s.project.name = "Untitled".into();
        self.replace_project_session(s);
        self.rebuild_docs();
    }

    /// Nothing is open: no file, no sheet, no board, and no part in the editor.
    fn nothing_open(&self) -> bool {
        let (s, p) = (&self.session, &self.session.project);
        s.path.is_none() && !s.dirty && p.sheets.is_empty() && p.boards.is_empty() && s.editing.is_empty()
    }

    fn sheet_cache_key(
        edits: u64, index: usize, sheet: &coppercraft_model::sch::Sheet,
        preview: Option<(coppercraft_model::geom::Point, bool)>,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (edits, index, sheet.id.0, sheet.items.len(), preview).hash(&mut hasher);
        hasher.finish()
    }

    fn replace_project_session(&mut self, mut session: Session) {
        session.track_document_saves();
        // The project on screen is left: what is autosaved of it is no longer open in a window.
        coppercraft_engine::autosave::let_go(&self.session);
        self.session = session;
        self.v3_reset();
        self.windows = Default::default();
        self.param_manager = None;
        // Its OK would write the old project's rules into this one.
        self.rules_ed = Default::default();
        // The last project's import and export notice (its Messages rows go with the clear below).
        self.notice.clear();
        // Compare and its chooser are about the old project's documents.
        (self.cmp, self.store) = Default::default();
        self.variants = Default::default();
        self.docs.clear();
        self.closed_part_tabs.clear();
        self.cancel_pending_tab_close();
        self.document_change_revision = None;
        self.annotation = None;
        // A preview of the old project's sheet symbols means nothing in the new one.
        self.st.sheet_sync = None;
        self.pn.fpm = None;
        self.pn.forget_tree();
        self.bom = Default::default();
        self.session.refill_pours = false;
        self.session.device_sheet_folders = prefs::device_sheet_folders();
        self.session.altium_originals = originals();
        self.session.find_originals();
        self.reset_project_references();
    }

    fn reset_project_references(&mut self) {
        self.replace_forget();
        self.sheet_cache = Default::default();
        self.board_cache = Default::default();
        self.layer_views = Default::default();
        self.tiles.forget();
        self.board_pick_cache = Default::default();
        (self.cross.netlist, self.cross.drawn) = (None, None);
        // These are kept by edit count, which another project may have too.
        self.forget_variant_rows();
        self.pn.forget();
        self.bom.forget();
        self.align.pours.forget();
        self.page.forget();
        outjob_doc::forget();
        self.st.hierarchy_parents.clear();
        self.st.menu = None;
        self.st.selected_entry = None;
        self.pn.pe.sel.clear();
        self.messages.clear(msgs::Dest::Messages);
        self.msg_view.sel = None;
        self.check_reports.clear();
        self.drc = None;
    }

    fn refresh_project_references(&mut self, previous_generation: u64, previous_replacement: u64) {
        if self.session.project_replacement() != previous_replacement {
            self.v3_reset();
            self.param_manager = None;
            self.rules_ed = Default::default();
            // Compare and its chooser are about the old project's documents.
            (self.cmp, self.store) = Default::default();
            self.variants = Default::default();
            self.pn.forget_tree();
            self.bom = Default::default();
            self.docs.clear();
            self.closed_part_tabs.clear();
            self.cancel_pending_tab_close();
            // Another revision of the open project keeps its tabs; another project starts with one.
            if self.session.path.is_none() || self.session.path != self.pn.path {
                self.pn_show_first();
            }
        }
        if self.session.project_generation() != previous_generation {
            self.reset_project_references();
        }
    }

    /// Open a .ccprj (or a lone .ccsch or .ccpcb), or run a .json command script into a new project.
    fn open(&mut self, path: &std::path::Path) {
        if gerber_doc::is_fab(path) {
            return self.gv_open(path.to_path_buf());
        }
        if path.extension().is_some_and(|e| e == coppercraft_parts::cclib::EXT) {
            // A library is added to the project, so the Projects panel lists all its parts, and the
            // first one opens in the part editor.
            let parts = match coppercraft_parts::cclib::load(path) {
                Ok(p) if !p.is_empty() => p,
                Ok(_) => return self.messages.push(format!("{} holds no parts", path.display())),
                Err(e) => return self.messages.push(format!("cannot open {}: {e}", path.display())),
            };
            if self.docs.is_empty() {
                self.new_project();
            }
            // Refused (and said in Messages) when it is already listed or is the project's own.
            let listed = self.session.run("library.add", json!({"path": path})).is_ok();
            self.show_panel("view.panel.projects");
            if parts.len() > 1 {
                self.messages.push(format!("{} holds {} parts, listed under Component Libraries in Projects{}; opened {}", path.display(), parts.len(), if listed { " (library added to the project)" } else { "" }, parts[0].id));
            }
            return self.pe_open(json!({"path": path, "part": parts[0].id}));
        }
        let read = project_open::read(path);
        self.project_read(path, read);
    }

    /// One document tab per sheet and per board.
    fn rebuild_docs(&mut self) {
        let mut docs: Vec<Doc> = self.pn_open_docs().into_iter().filter_map(|(name, kind, i)| {
            let key = self.doc_key(kind, i)?;
            Some(Doc::new(key, name, kind, i))
        }).collect();
        let previous = |doc: &Doc| self.docs.iter().position(|old| old.key == doc.key);
        docs.sort_by_key(|doc| previous(doc).unwrap_or(usize::MAX));
        let mut active = None;
        for (i, doc) in docs.iter_mut().enumerate() {
            if let Some(old_index) = previous(doc) {
                let old = &self.docs[old_index];
                (doc.zoom, doc.centre, doc.fit, doc.drawn) = (old.zoom, old.centre, old.fit, old.drawn);
                if old_index == self.active {
                    active = Some(i);
                }
            }
        }
        self.docs = docs;
        self.pn.path.clone_from(&self.session.path);
        self.active = active.unwrap_or_else(|| self.after_close(self.active.min(self.docs.len().saturating_sub(1))));
    }

    fn kind(&self) -> DocKind {
        self.docs.get(self.active).map(|d| d.kind).unwrap_or(DocKind::Schematic)
    }

    /// Every menu item, tool and shortcut ends here. Shell-level commands run now; the rest are
    /// logged until the engine (day 8) owns them.
    pub fn dispatch(&mut self, command: &str) {
        // The project on screen is about to be replaced: a menu or shortcut must not change it.
        if self.job_running() && command != "app.exit" {
            return;
        }
        self.opts.pick_list = None;
        self.messages.source = self.label_of(command).unwrap_or_else(|| keys::humanize(command));
        self.messages.doc = self.docs.get(self.active).map(|d| d.name.clone()).unwrap_or_default();
        // Esc while a Net box's eyedropper waits stops the picker and nothing else.
        if command == "app.cancel" && net_pick::active() {
            return net_pick::cancel();
        }
        // Esc with the button down on a shape drops the shape and keeps the tool.
        if command == "app.cancel" && self.two_drop() {
            return;
        }
        // Altium's Explorer: the project's folder is in the Projects panel.
        if command == "view.panel.explorer" {
            self.pn.tree.show_files();
            return self.show_panel("view.panel.projects");
        }
        if command.starts_with("view.panel.") {
            // Where Soon is shown, a panel that is not built opens and says what it will be for.
            if soon::shown() || soon::is_built_in(command, self.context()) {
                self.dock_toggle(command);
            }
            return;
        }
        if command == "view.workspace_panels.reset_panel_layout" {
            return self.dock_reset();
        }
        if self.pe_command(command) || self.dt_command(command) || self.file_command(command) {
            return;
        }
        if self.plan_refuses(command) {
            self.plan_guard();
            self.messages.push(format!("{}: not available in Board Planning Mode (press 2 for 2D layout)", self.messages.source));
            return;
        }
        if self.turn_held(command) || self.hold_key(command) || self.snap_command(command) || self.tool_key(command) || self.board_clip_command(command) || self.clip_command(command) {
            return;
        }
        if self.jump_command(command) || self.reports_command(command) || self.sch_tool_command(command) || self.fpm_command(command) || self.usym_command(command) || self.sx_command(command) || self.component_command(command) || self.schlib_command(command) || self.help_command(command) || self.tiles_command(command) || self.pn_command(command) {
            return;
        }
        if self.plan_command(command) || self.tool_command(command) || self.view_cmd(command) || self.v3_command(command) {
            return;
        }
        let board = self.docs.get(self.active).filter(|d| d.kind == DocKind::Pcb).map(|d| d.index).unwrap_or(0);
        match command {
            // An Output Job tab undoes its own file's changes, not the design's.
            "edit.undo" | "edit.redo" if self.oj_is(self.active) => return self.oj_undo(command == "edit.redo"),
            "edit.undo" | "edit.redo" => {
                self.engine(command, json!({}));
                return;
            }
            "sch.tools.annotate" => return self.show_annotation(annotation::Scope::Unnumbered),
            "sch.tools.annotation.force_annotate_all_schematics" => return self.show_annotation(annotation::Scope::All),
            "sch.tools.annotation.back_annotate_schematics" => return self.show_back_annotate(false),
            "sch.tools.annotation.import_component_designators" => return self.show_back_annotate(true),
            "sch.tools.annotate_schematic_quietly" => {
                self.engine_start("sch.tools.annotate", json!({}));
                return;
            }
            "sch.design.update_pcb" | "pcb.design.import_changes" => return self.update_pcb(),
            "pcb.design.update_schematics_in_project" => return self.open_eco_back(board),
            "project.show_differences" => return self.compare_choose(),
            "project.component_links" => {
                self.pn.links_board = Some(board);
                return;
            }
            "project.output_jobs" => return self.show_output_jobs(),
            "app.new.project" => return self.np_show(),
            "app.new.schematic" => return self.add_document(DocKind::Schematic),
            "app.new.pcb" => return self.add_document(DocKind::Pcb),
            "app.home" => return self.home_show(),
            "help.release_notes" => return self.whats_new_show(false),
            "help.set_up" => return self.set_up_show(),
            "app.preferences" => return self.prefs_show(),
            "sch.tools.schematic_preferences" => return self.prefs_show_page("schematic"),
            "help.about" => return crate::splash::request_about(),
            "help.shortcut_keys" | "help.keyboard_shortcuts" => return self.prefs_show_page("keys"),
            "help.check_for_updates" => return self.check_for_updates(),
            "app.open" | "app.open_project" => {
                if let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("CopperCraft project", &["ccprj", "ccsch", "ccpcb"]).add_filter("CopperCraft library", &["cclib"]).add_filter("Command script", &["json"]).pick_file() {
                    self.open_reporting(&path);
                }
                return;
            }
            "app.save" | "app.save_project" | "app.save_all" | "app.save_as" | "app.save_project_as" => {
                self.save_design(command.ends_with("_as"), |_, _| {});
                return;
            }
            "pcb.drc.run" if self.kind() == DocKind::Pcb => return self.run_drc(board),
            "reports.design_rule_check" if self.kind() == DocKind::Pcb => return self.run_drc_report(board),
            "sch.tools.erc" | "project.compile_pcb_project" => return self.run_erc(),
            "design.check" => return self.run_check(board),
            "design.make_part" => return self.open_part_wizard(),
            "app.new.output_job_file" | "project.add_new_to_project.output_job_file" => return self.new_outjob(),
            "pcb.rules" if self.kind() == DocKind::Pcb => return self.open_rules_editor(board),
            "pcb.layer_stack" if self.kind() == DocKind::Pcb => {
                self.st_open(board);
                return;
            }
            "pcb.design.classes" if self.kind() == DocKind::Pcb => {
                self.pn.classes_open = true;
                return;
            }
            "template.outjob.custom" => return self.oj_ask_name(),
            // File > New > Output Job from Template, Design > Import Rules from Template.
            c if c.starts_with("template.") => {
                if let Some((kind, name)) = c["template.".len()..].split_once('.')
                    && let Some(v) = self.engine("project.add_template", json!({"kind": kind, "name": name, "board": board}))
                    && kind == "outjob"
                {
                    self.opened_template(&v);
                }
                return;
            }
            "app.fabrication_outputs.gerber_files" | "app.fabrication_outputs.gerber_x2_files" => return self.fab_outputs(board),
            "app.fabrication_outputs.gerber_setup" => return self.output_setup("gerber"),
            "app.fabrication_outputs.nc_drill_setup" => return self.output_setup("nc_drill"),
            "app.smart_pdf" => return self.smart_pdf(board),
            "app.export.gerber_files" | "pcb.fabrication.gerber_files" => {
                if let Some(dir) = crate::shell::dialog::FileDialog::new().set_title("Folder for Gerber and drill files").pick_folder() {
                    self.engine_start("export.gerbers", json!({"board": board, "dir": dir}));
                }
                return;
            }
            "app.export.altium" => {
                // Only a design that came from Altium is written over its originals; one made
                // here is written from scratch.
                let mut source = self.session.project.altium.as_ref().filter(|l| l.there()).map(|l| l.path.clone());
                if source.is_none() && self.session.came_from_altium() {
                    source = crate::shell::dialog::FileDialog::new().set_title("The Altium project this design was imported from").add_filter("Altium design", &["PrjPcb", "PcbDoc", "SchDoc"]).pick_file();
                    if source.is_none() {
                        self.messages.push("Nothing was exported: this design came from Altium, so export needs its original project".into());
                        return;
                    }
                }
                if let Some(dir) = crate::shell::dialog::FileDialog::new().set_title("Folder for the Altium files (not the originals' folder)").pick_folder() {
                    let mut params = json!({"dir": dir});
                    if let Some(source) = source {
                        params["source"] = json!(source);
                    }
                    self.engine_start("export.altium", params);
                }
                return;
            }
            _ => {}
        }
        if !soon::is_built_in(command, self.context()) {
            if soon::shown() {
                let label = self.label_of(command).unwrap_or_else(|| keys::humanize(command));
                self.messages.push(format!("{label} is coming soon"));
            }
            return;
        }
        match command {
            "view.toggle_units" => self.units_mm = !self.units_mm,
            // A project can have no document open (a new project with no sheet or board yet).
            "view.fit_document" | "view.zoom_fit" | "view.fit_board" | "view.zoom_in" | "view.zoom_out" if self.docs.is_empty() => self.messages.push("No document is open; open one from the Projects panel".into()),
            "view.fit_document" => self.docs[self.active].fit = Some(Fit::Document),
            "view.zoom_fit" => self.docs[self.active].fit = Some(Fit::Objects),
            "view.fit_board" => self.docs[self.active].fit = Some(if self.kind() == DocKind::Pcb { Fit::Board } else { Fit::Document }),
            "view.zoom_in" => self.docs[self.active].zoom *= 1.25,
            "view.zoom_out" => self.docs[self.active].zoom /= 1.25,
            "pcb.layer.next_signal" if self.kind() == DocKind::Pcb => self.active_layer = (self.active_layer + 1) % self.layers.len(),
            "window.next_document" if !self.docs.is_empty() => self.active = (self.active + 1) % self.docs.len(),
            "window.previous_document" if !self.docs.is_empty() => self.active = (self.active + self.docs.len() - 1) % self.docs.len(),
            // Cmd+Q, File > Exit and the Dock's Quit close the window as its red button does.
            "app.exit" => self.guard(recovery::After::Window),
            // Shift+C, Clear Filter: lift the SCH Filter or Find Similar mask, the net highlight and the selection.
            "edit.clear_filter" => {
                self.pn.unmask();
                self.set_net_hl(None);
                let _ = self.session.run("edit.select", serde_json::json!({"items": []}));
            }
            // Outside a tool, Properties shows the selection's properties.
            "edit.properties" | "sch.tools.properties" => self.show_panel("view.panel.properties"),
            // Outside routing, the corner mode is set for the next track.
            "edit.cycle_corner_mode" if self.kind() == DocKind::Pcb => {
                self.opts.corner = (self.opts.corner + 1) % boardtools::CORNERS.len() as u8;
                self.messages.push(format!("Corner mode for the next track: {}", boardtools::CORNERS[self.opts.corner as usize]));
            }
            "pcb.layer.flip" if self.kind() == DocKind::Pcb => self.messages.push("Select parts and press L to move them to the other side, or press L while placing a part".into()),
            // A built command that reaches here has no handler: a dead button (see dead_buttons.rs).
            _ => self.messages.push(format!("command: {command}")),
        }
    }

    fn label_of(&self, command: &str) -> Option<String> {
        fn find(nodes: &[outline::Node], c: &str) -> Option<String> {
            nodes.iter().find_map(|n| if n.command.as_deref() == Some(c) { Some(n.label.trim_end_matches("...").to_string()) } else { find(&n.children, c) })
        }
        self.ui.all().find_map(|n| find(std::slice::from_ref(n), command))
    }

    fn menus(&self) -> &[outline::Node] {
        self.menus_of(self.menu_set())
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let (keys, context, open) = (&self.keys, self.menu_set().context(), &self.open_panels[..]);
        egui::MenuBar::new().ui(ui, |ui| {
            for menu in self.menus() {
                let title = accel::job(&menu.label, menu.accel, egui::FontId::proportional(solidcraft_theme::Tokens::get().font_label), Color32::PLACEHOLDER);
                ui.menu_button(title, |ui| show_entries(ui, &menu.children, &mut chosen, keys, context, open));
            }
        });
        // Dev: COPPERCRAFT_MENU=Place (or a submenu, "View/Panels") pins that menu open for screenshots.
        let pinned = std::env::var("COPPERCRAFT_MENU").ok().and_then(|path| {
            let (top, rest) = path.split_once('/').map_or((path.as_str(), None), |(top, sub)| (top, Some(sub)));
            let top = self.menus().iter().find(|n| n.label == top)?;
            rest.map_or(Some(top), |sub| top.children.iter().find(|n| n.label == sub))
        });
        if let Some(menu) = pinned {
            egui::Area::new(egui::Id::unique("dev_menu")).fixed_pos(pos2(160.0, 26.0)).fade_in(false).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| show_entries(ui, &menu.children, &mut chosen, keys, context, open));
            });
        }
        if let Some(c) = chosen {
            self.dispatch(&c);
        }
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        // Board Planning Mode shows its regions, not the copper options.
        if self.plan_props(ui) {
            return;
        }
        if self.pe_props(ui) {
            return;
        }
        // Before the board's options: the BOM tab counts as a board with nothing selected.
        if self.bom_is(self.active) {
            self.bom_props(ui);
            return;
        }
        if self.bp_active() {
            self.bp_props(ui);
            return;
        }
        if self.oj_is(self.active) {
            self.oj_props(ui);
            return;
        }
        if self.opts.paused {
            ui.colored_label(ui.visuals().warn_fg_color, "Paused: Enter, Esc or the button on the drawing carries on");
        } else {
            // The fields below keep their ids without the line, so one being edited still sees its
            // edit end, and keeps it, when a key carries on.
            ui.skip_ahead_auto_ids(1);
        }
        let Some(doc) = self.docs.get(self.active) else {
            ui.weak("No document is open. Open a sheet or board from the Projects panel.");
            return;
        };
        // The sheet's options only with no tool in hand: they would push the tool's fields out of sight.
        if self.sheet_idle() {
            self.sheet_panel(ui);
            return;
        }
        let schematic = doc.kind == DocKind::Schematic;
        // Change stays in hand while what it picked is edited.
        let changing = self.st.tool.is_some() && self.change_picked();
        if self.tool == tools::Tool::Select && (self.st.tool.is_none() || changing) {
            if changing {
                self.sch_tool_props(ui);
            }
            if !self.selection_props(ui) && schematic {
                self.sheet_panel(ui);
            }
            return;
        }
        ui.label(if schematic { "Document Options" } else { "Board" });
        egui::Grid::new("props").num_columns(2).show(ui, |ui| {
            ui.label("Units");
            ui.label(if self.units_mm { "mm" } else { "mils" });
            ui.end_row();
            ui.label("Snap Grid");
            ui.label(prefs::grid_label(if doc.kind == DocKind::Schematic { prefs::sheet_grid() } else { prefs::board_grid() }));
            ui.end_row();
            if doc.kind == DocKind::Schematic {
                ui.label("Visible Grid");
                let mut on = prefs::sheet_grid_visible();
                if ui.checkbox(&mut on, "").changed() {
                    let _ = prefs::set_sheet_grid_visible(on);
                }
                ui.end_row();
            }
            if doc.kind == DocKind::Pcb {
                ui.label("Current Layer");
                ui.label(self.layers[self.active_layer].name);
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        if !self.sch_tool_props(ui) && !self.pn_place_props(ui) {
            self.tool_properties(ui);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        self.drop_old_layer_notice();
        ui.horizontal(|ui| {
            let o = self.be_origin();
            match self.cursor_mils.map(|p| p - egui::vec2(o.x as f32, o.y as f32) / view::NM_PER_MIL) {
                Some(p) if self.units_mm => ui.monospace(format!("X:{:.3}mm Y:{:.3}mm", p.x * 0.0254, p.y * 0.0254)),
                Some(p) => ui.monospace(format!("X:{:.0}mil Y:{:.0}mil", p.x, p.y)),
                None => ui.monospace("X:- Y:-"),
            };
            ui.separator();
            ui.monospace(format!("Grid:{}", prefs::grid_label(if self.kind() == DocKind::Schematic { prefs::sheet_grid() } else { prefs::board_grid() })));
            ui.separator();
            ui.monospace(self.mode_name().or_else(|| self.sch_tool_name()).unwrap_or(self.tool.name()));
            if let Some(mode) = self.route_mode_name() {
                ui.separator();
                ui.monospace(format!("Mode: {mode} (Shift+R)"));
                ui.separator();
                ui.monospace(format!("Corner: {} (Shift+Space, Space)", self.route_posture()));
            }
            if self.kind() == DocKind::Pcb
                && !self.dr_is(self.active)
                && !self.st_is(self.active)
                && !self.bom_is(self.active)
            {
                if let Some((_, rats, _)) = &self.rats {
                    ui.separator();
                    ui.monospace(format!("Unrouted: {}", rats.len()));
                }
                self.stale_pours_label(ui);
                if self.pn.show.single {
                    ui.separator();
                    ui.monospace(format!("{} (Shift+S)", panels::SINGLE_MODES[self.pn.show.single_mode()]));
                }
            }
            if self.kind() == DocKind::Pcb
                && let Some(net) = &self.hover_net
            {
                ui.separator();
                ui.monospace(if net == "No Net" { net.clone() } else { format!("Net: {net}") });
            }
            self.dr_badges(ui);
            if !self.notice.is_empty() {
                ui.separator();
                ui.monospace(&self.notice);
            }
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui, over_panel: bool) {
        self.fp_banner(ui);
        let whole = ui.available_rect_before_wrap();
        if self.pe_canvas(ui, over_panel) {
            self.pause_overlay(ui, whole);
            return pointer::refuse_part(ui.ctx(), ui.clip_rect(), over_panel);
        }
        if self.dr_canvas(ui) || self.st_canvas(ui) || self.bom_canvas(ui) || self.gv_canvas(ui, over_panel) || self.oj_canvas(ui) || self.v3_canvas(ui, over_panel) {
            // Nothing here shows a pause, so none is left on.
            self.opts.resume();
            return pointer::refuse_part(ui.ctx(), ui.clip_rect(), over_panel);
        }
        let kind = self.kind();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        focus::take_keyboard(&resp);
        // Net colours need the netlist (kept until the next edit). The boxes on unconnected net labels
        // take the one that comes with the marks, so an edit does not wait for it.
        let net_colours = view::net_colours();
        if net_colours && self.drag_view.is_none() && self.docs.get(self.active).is_some_and(|d| d.kind == DocKind::Schematic) {
            self.sheet_netlist();
        }
        let cover = self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic).map(|d| d.index).and_then(|si| self.covered(si));
        let nav_lit = self.docs.get(self.active).filter(|d| d.kind == DocKind::Schematic).map(|d| self.nav_lit(d.index)).unwrap_or_default();
        self.ready_variant();
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let project = self.drag_view.as_ref().map_or(&self.session.project, |v| &v.1);
        // The first frame has no panel layout yet: fit on the next one, clear of the panels.
        let free = docking::uncovered().map(|f| f.intersect(rect));
        if free.is_none() && doc.fit.is_some() {
            ui.ctx().request_repaint();
        }
        if let (Some(how), Some(free)) = (doc.fit, free) {
            tiles::fit(doc, project, rect, free, how);
        }
        doc.drawn = Some((rect, free.unwrap_or(rect)));
        // Ctrl+Shift+wheel while routing changes layer (and drops a via) instead of zooming.
        let layer_wheel = !over_panel && !self.opts.paused && resp.hovered() && matches!(self.tool, tools::Tool::Route { .. })
            && ui.input(|i| i.modifiers.shift && (i.modifiers.ctrl || i.modifiers.command) && i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })));
        doc.navigate(&resp, !over_panel && !layer_wheel);
        self.cursor_mils = resp.hover_pos().map(|hover| doc.to_world(rect, hover));
        let p = ui.painter_at(rect);
        let xf = doc.xf(rect);
        match kind {
            DocKind::Schematic => {
                sheet_ground(&p, rect, doc, project);
                if let Some(sheet) = project.sheets.get(doc.index) {
                    let preview = self.drag_view.as_ref().map(|(delta, _)| (*delta, self.opts.preview_plain));
                    let key = Self::sheet_cache_key(self.session.edits, doc.index, sheet, preview);
                    let committed = self.cross.netlist.as_ref()
                        .filter(|_| net_colours && self.drag_view.is_none()).map(|(_, nets)| nets);
                    self.sheet_cache.update(key, project, doc.index, committed, self.rep.marks.built());
                    view::load_pictures(p.ctx(), &project.images);
                    view::sheet_cached(&p, &xf, &self.sheet_cache, sheet);
                    sch_snap::draw_guides(&p, &xf, rect, sheet);
                    if let Some((ids, veil)) = self.pn.sch_masked(doc.index) {
                        view::sheet_mask(&p, &xf, &self.sheet_cache, sheet, ids, veil);
                    }
                    cover::dim(&p, &xf, &self.sheet_cache, sheet, cover.as_deref());
                    view::sheet_glow(&p, &xf, &self.sheet_cache, sheet, &nav_lit, Color32::from_rgba_unmultiplied(0xFF, 0x9A, 0x00, 110), 3.0);
                }
            }
            DocKind::Pcb => {
                board_ground(&p, rect, doc);
                if let Some(board) = project.boards.get(doc.index).filter(|_| planning::is_on(doc.index)) {
                    planning::draw(&p, &xf, doc.index, board);
                } else if let Some(flat::Flat { board, refused }) = self.flats.get(project, doc.index) {
                    // A panel shows every copy of its Embedded Board Arrays, drawn from the child board.
                    let board = &*board;
                    let shown = self.pn.board_view(board);
                    let key = board_key(self.flats.mark(self.session.edits), doc.index, board, self.drag_view.as_ref().map(|v| v.0), &self.pn.show);
                    let ready = self.board_open.ready(&mut self.board_cache, self.pn.show.rats.then_some(&mut self.rats), ui.ctx(), key, board, &shown);
                    if ready.is_none() {
                        return board_open::notice(ui, rect, &board.name);
                    }
                    if ready == Some(true) {
                        let left = self.layers.iter().filter(|l| !l.visible).map(|l| l.id).collect();
                        sync_layers(&mut self.layers, &mut self.active_layer, view::board_layers(board, &self.board_cache.used_layers()), board.stack.copper_count());
                        self.layer_views.open(&mut self.layers, left, board);
                    }
                    let looks = panels::layer_looks(&self.layers, self.active_layer, &self.pn.show);
                    // A net under the pointer while one is being picked only dims the others, so they can still be found.
                    let lit = match net_pick::hover_net(doc.index, board) {
                        Some(net) => Some(net).into(),
                        None => self.pn.lit(doc.index, self.net_hl.filter(|h| h.0 == doc.index).map(|h| h.1)),
                    };
                    view::board_cached(&p, &xf, &mut self.board_cache, &shown, &looks, self.layers[self.active_layer].id, lit);
                    let held = self.drag_view.as_ref().and_then(|v| v.1.boards.get(doc.index)).map(|b| &**b);
                    if let Some(real) = self.session.project.boards.get(doc.index) {
                        blocked_pours::draw(&p, &xf, &self.blocked.during(real, held, p.ctx()), &self.layers);
                    }
                    if self.pn.show.rats {
                        viewcmds::draw_rats(&p, &xf, board, checks::rats(&mut self.rats, board, self.drag_view.as_ref().and(self.session.project.boards.get(doc.index)).map(|b| &**b)));
                    }
                    if let Some((_, marks)) = self.drc.as_ref().filter(|d| d.0 == doc.index) {
                        let mark_hover = (!over_panel && self.tool == tools::Tool::Select).then(|| resp.hover_pos()).flatten();
                        checks::draw_marks(&p, &xf, doc.index, marks, mark_hover);
                    }
                    if let Some(e) = refused {
                        flat::draw_refusal(&p, rect, &e);
                    }
                }
            }
        }
        if kind == DocKind::Schematic {
            let si = self.docs.get(self.active).map_or(0, |d| d.index);
            view::port_xrefs(&p, &xf, &self.session.project, si);
            self.cross_draw_sheet(&p, &xf, si);
            let pointer = self.dev.cursor.map(|q| xf.p(q)).or_else(|| resp.hover_pos()).filter(|_| !over_panel && self.tool == tools::Tool::Select && !self.opts.paused);
            self.sheet_marks_draw(&p, &xf, si, Some(pointer));
        }
        if let Some(d) = self.docs.get(self.active) {
            self.variant_marks(&p, &xf, kind, d.index);
        }
        self.compare_draw(&p, xf);
        if layer_wheel {
            self.tool_key("pcb.layer.next_signal");
        }
        if !self.net_pick_frame(&resp, &p, xf) && !self.view_frame(&resp, &p, xf) && !self.measure_frame(&resp, &p, xf) && !self.sch_tool_frame(&resp, &p, xf) {
            self.tool_frame(&resp, &p, xf);
        }
        if !self.opts.paused {
            self.canvas_pointer(&resp, over_panel, &xf);
        }
        self.pause_overlay(ui, rect);
        self.active_bar_overlay(ui, rect);
        self.plane_note_overlay(ui.ctx(), rect);
        self.chord_hint(ui.ctx(), rect.min + vec2(12.0, 44.0));
        self.key_toast(ui.ctx(), rect);
    }

    fn active_bar_overlay(&mut self, ui: &mut egui::Ui, canvas: Rect) {
        let mut chosen: Option<String> = None;
        let (name, bar) = if self.kind() == DocKind::Schematic {
            ("schematic", &self.ui.sch_bar)
        } else if self.plan_on() {
            ("planning", &self.ui.plan_bar)
        } else {
            ("pcb", &self.ui.pcb_bar)
        };
        let (keys, context) = (&self.keys, self.context());
        // Over the part of the document no panel covers, on more rows when that is narrow.
        let free = docking::bar_area(canvas);
        let (rows, width) = bar_rows(bar, free.width() - 10.0);
        egui::Area::new(egui::Id::unique(("active_bar", name)))
            .fixed_pos(pos2(free.center().x - width / 2.0, free.top() + 6.0))
            .constrain(false)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let bar_id = ui.scope_id();
                    for row in rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            for group in row {
                                let tools: Vec<&outline::Node> = if group.children.is_empty() { vec![group] } else { group.children.iter().filter(|n| !n.separator).collect() };
                                let Some(first) = tools.first() else { continue };
                                let saved_id = bar_id.with(("primary_tool", &group.label));
                                let saved = ui.data(|data| data.get_temp::<String>(saved_id));
                                let primary = tools.iter().find(|tool| saved.is_some() && tool.command == saved).unwrap_or(first);
                                let cmd = primary.command.clone().unwrap_or_default();
                                let built = soon::is_built_in(&cmd, context);
                                let r = icons::button(ui, primary.attr("icon").unwrap_or("box"), 26.0);
                                if !built {
                                    // A dot marks a group whose tool is not built yet.
                                    ui.painter().circle_filled(r.rect.right_top() + vec2(-4.0, 4.0), 2.5, solidcraft_theme::Tokens::get().accent);
                                }
                                let tip = format!("{}{}", primary.label, if built { "" } else { " (Soon)" });
                                let r = r.on_hover_text(tip);
                                if tools.len() < 2 {
                                    if r.clicked() {
                                        chosen = Some(cmd);
                                    }
                                    continue;
                                }
                                let (held, just_held) = active_bar_hold(ui, &r);
                                if r.clicked() && !held {
                                    chosen = Some(cmd);
                                }
                                let arrow = icons::chevron_button(ui).on_hover_text(format!("{} tools", group.label));
                                let open = if r.secondary_clicked() || just_held {
                                    Some(egui::SetOpenCommand::Bool(true))
                                } else if arrow.clicked() {
                                    Some(egui::SetOpenCommand::Toggle)
                                } else {
                                    None
                                };
                                let close = if held { egui::PopupCloseBehavior::IgnoreClicks } else { egui::PopupCloseBehavior::CloseOnClickOutside };
                                egui::Popup::menu(&arrow).open_memory(open).close_behavior(close).show(|ui| {
                                    soon_heading(ui, &group.label);
                                    for t in &tools {
                                        let c = t.command.as_deref().unwrap_or_default();
                                        let ready = soon::is_built_in(c, context);
                                        if soon::menu_row(ui, 240.0, t.attr("icon"), &t.label, None, keys.shortcut(c, context).as_deref(), ready).clicked() {
                                            if ready {
                                                ui.data_mut(|data| data.insert_temp(saved_id, c.to_string()));
                                            }
                                            chosen = Some(c.to_string());
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        });
                    }
                });
            });
        if let Some(c) = chosen {
            self.dispatch(&c);
        }
    }
}

/// The Active Bar's groups in rows no wider than `room`, and how wide the bar then is. A tool
/// takes 29 with its gap; the arrow of a group with more tools takes 15.
fn bar_rows(bar: &[outline::Node], room: f32) -> (Vec<Vec<&outline::Node>>, f32) {
    const EDGES: f32 = 5.0;
    let (mut rows, mut width, mut widest) = (vec![Vec::new()], EDGES, 0.0f32);
    for group in bar.iter().filter(|n| !n.separator) {
        let w = if group.children.iter().filter(|n| !n.separator).count() < 2 { 29.0 } else { 44.0 };
        if width + w > room && width > EDGES {
            rows.push(Vec::new());
            width = EDGES;
        }
        width += w;
        widest = widest.max(width);
        rows.last_mut().unwrap().push(group);
    }
    (rows, widest)
}

/// Open the group once after a hold. The subsequent release belongs to the popup,
/// so it must not dispatch the primary tool or dismiss the menu.
fn active_bar_hold(ui: &egui::Ui, response: &egui::Response) -> (bool, bool) {
    const HOLD_SECONDS: f64 = 0.6;
    let id = response.id.with("tool_hold");
    let prior = ui.data(|data| data.get_temp::<(f64, bool)>(id));
    let (down, now) = ui.input(|input| {
        // Egui can stop tracking a potential click after its timeout while the
        // button is still held. Once acquired, track the physical button state.
        let owned = prior.is_some() || response.is_pointer_button_down_on();
        (owned && input.pointer.primary_down(), input.time)
    });
    if !down {
        ui.data_mut(|data| data.remove::<(f64, bool)>(id));
        return (prior.is_some_and(|(_, held)| held), false);
    }
    let (start, held) = prior.unwrap_or((now, false));
    let left = start + HOLD_SECONDS - now;
    let just_held = !held && left <= 0.0;
    if !held && !just_held {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    ui.data_mut(|data| data.insert_temp(id, (start, held || just_held)));
    (held || just_held, just_held)
}

#[cfg(test)]
mod active_bar_tests {
    use super::*;

    #[test]
    fn a_delayed_repaint_still_opens_the_held_dropdown() {
        let ctx = egui::Context::default();
        let frame = |time, events| {
            let mut result = (false, false);
            let mut centre = Pos2::ZERO;
            ctx.run_ui(egui::RawInput { time: Some(time), events, ..Default::default() }, |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                centre = rect.center();
                let (held, opened) = active_bar_hold(ui, &response);
                result = (result.0 || held, result.1 || opened);
            }).drop_without_applying_deltas();
            (centre, result)
        };
        let (at, _) = frame(0.0, vec![]);
        let button = |pressed| egui::Event::PointerButton {
            pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(frame(0.1, vec![egui::Event::PointerMoved(at), button(true)]).1, (false, false));
        assert_eq!(frame(1.2, vec![]).1, (true, true));
        assert_eq!(frame(1.3, vec![button(false)]).1, (true, false));
        assert_eq!(frame(1.4, vec![]).1, (false, false));
    }
}

/// What a board's drawing was made from: anything that changes when the drawing does.
fn board_key(edits: u64, index: usize, board: &pcb::Board, drag: Option<coppercraft_model::geom::Point>, show: &panels::Show) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (edits, index, board.id.0, board.items.len(), board.components.len()).hash(&mut h);
    (drag.map(|d| (d.x, d.y)), show.kinds, view::SHOW_SPECIAL.load(std::sync::atomic::Ordering::Relaxed)).hash(&mut h);
    h.finish()
}

/// Under a sheet's drawing: the paper, the grid, then the border and title block from the sheet's
/// template, as the PDF draws them.
fn sheet_ground(p: &egui::Painter, rect: Rect, doc: &Doc, project: &coppercraft_model::Project) {
    p.rect_filled(rect, 0.0, Color32::from_gray(0xD8));
    let sheet = project.sheets.get(doc.index);
    let size = sheet.map(|s| s.size).unwrap_or_default();
    let paper = Rect::from_two_pos(doc.to_screen(rect, pos2(0.0, 0.0)), doc.to_screen(rect, pos2(size.x as f32 / view::NM_PER_MIL, size.y as f32 / view::NM_PER_MIL)));
    p.rect_filled(paper, 0.0, view::rgb(sheet.map_or(coppercraft_model::frame::PAPER, |s| coppercraft_model::frame::paper_color(s))));
    if prefs::sheet_grid_visible() {
        grid(p, rect, doc, prefs::sheet_grid() as f32 / view::NM_PER_MIL, Color32::from_gray(0xE4));
    }
    sheet_frame::paint(p, &doc.xf(rect), project, doc.index);
}

/// Under a board's drawing: black, with the Grid Manager's fine and coarse lines (board_props).
fn board_ground(p: &egui::Painter, rect: Rect, doc: &Doc) {
    p.rect_filled(rect, 0.0, Color32::from_gray(0x1C));
    let (fine, coarse) = board_props::visible();
    for (step, grey) in [(fine, 0x26), (coarse, 0x32)] {
        if let Some(step) = step {
            grid(p, rect, doc, step, Color32::from_gray(grey));
        }
    }
}

fn grid(p: &egui::Painter, rect: Rect, doc: &Doc, step: f32, color: Color32) {
    let px = step * doc.zoom;
    if px < 6.0 {
        return;
    }
    let tl = doc.centre + vec2(-rect.width() / 2.0, rect.height() / 2.0) / doc.zoom;
    let br = doc.centre + vec2(rect.width() / 2.0, -rect.height() / 2.0) / doc.zoom;
    let mut x = (tl.x / step).floor() * step;
    while x <= br.x {
        let s = doc.to_screen(rect, pos2(x, 0.0));
        p.vline(s.x, rect.y_range(), Stroke::new(1.0, color));
        x += step;
    }
    let mut y = (br.y / step).floor() * step;
    while y <= tl.y {
        let s = doc.to_screen(rect, pos2(0.0, y));
        p.hline(rect.x_range(), s.y, Stroke::new(1.0, color));
        y += step;
    }
}

fn soon_heading(ui: &mut egui::Ui, label: &str) {
    ui.label(egui::RichText::new(label).small().color(solidcraft_theme::Tokens::get().form_dim));
}

/// The rows of a menu, for the editor `context` stands for. The panels in `open` have a tick.
fn show_entries(ui: &mut egui::Ui, entries: &[outline::Node], chosen: &mut Option<String>, keys: &keys::Keys, context: coppercraft_keymap::Context, open: &[String]) {
    // Submenu rows are flat like item rows, with their label where item labels start.
    let w = &mut ui.style_mut().visuals.widgets.inactive;
    (w.weak_bg_fill, w.bg_stroke) = (egui::Color32::TRANSPARENT, egui::Stroke::NONE);
    ui.spacing_mut().item_spacing.y = 0.0;
    let shortcut = |c: &str, path: Option<&str>| keys.column(c, context, path);
    let built = |c: &str| soon::works(c, context);
    let width = entries
        .iter()
        .map(|e| match &e.command {
            Some(c) => soon::row_width(ui, &e.label, shortcut(c, e.attr("path")).as_deref(), built(c)),
            None => soon::row_width(ui, &e.label, None, true) + 16.0,
        })
        .fold(200.0, f32::max);
    for e in entries {
        if e.separator {
            ui.separator();
        } else if !e.children.is_empty() {
            ui.scope(|ui| {
                ui.spacing_mut().button_padding = vec2(26.0, 3.0);
                ui.set_min_width(width);
                let label = accel::job(&e.label, e.accel, egui::FontId::proportional(solidcraft_theme::Tokens::get().font_label), Color32::PLACEHOLDER);
                let r = ui.menu_button(label, |ui| show_entries(ui, &e.children, chosen, keys, context, open)).response;
                let (c, x) = (r.rect.center().y, r.rect.left() + width - 14.0);
                let ink = solidcraft_theme::Tokens::get().form_dim;
                ui.painter().line(vec![pos2(x - 3.0, c - 4.0), pos2(x + 1.0, c), pos2(x - 3.0, c + 4.0)], Stroke::new(1.2, ink));
            });
        } else if let Some(c) = &e.command {
            let row = soon::menu_row(ui, width, e.attr("icon"), &e.label, e.accel, shortcut(c, e.attr("path")).as_deref(), built(c));
            if open.contains(c) {
                let m = pos2(row.rect.left() + 14.0, row.rect.center().y);
                ui.painter().line(vec![m + vec2(-5.0, 0.0), m + vec2(-1.5, 3.5), m + vec2(5.0, -4.0)], Stroke::new(1.8, solidcraft_theme::Tokens::get().accent));
            }
            if row.clicked() {
                *chosen = Some(c.clone());
                ui.close();
            }
        }
    }
}

impl eframe::App for Shell {
    /// An automated run leaves nothing behind for the next one.
    fn persist_egui_memory(&self) -> bool {
        !crate::splash::headless()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        native_menu::note_cmd_w(&raw.events);
        self.dock_raw_input(raw);
        self.dev_raw_input(raw);
        self.dock_intercept(raw);
        self.pcb_tab_events(ctx, &mut raw.events);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.v3_frame(frame);
        let ctx = ui.ctx().clone();
        if let Ok(i) = std::env::var("COPPERCRAFT_DOC").map(|d| d.parse::<usize>().unwrap_or(0)) {
            if self.dev.frame == 0 && i < self.docs.len() {
                self.active = i;
            }
        }
        // Messages pushed outside a command belong to the active document.
        self.messages.source.clear();
        self.messages.doc = self.docs.get(self.active).map(|d| d.name.clone()).unwrap_or_default();
        self.cmd_w_guard(&ctx);
        self.dev_frame(&ctx);
        self.control_frame(&ctx);
        self.agents_frame(&ctx);
        self.cross_frame();
        self.cross_follow(&ctx);
        self.auto_panels();
        self.jobs_frame(&ctx);
        self.windows_frame(&ctx);
        self.updates_frame(&ctx);
        self.whats_new_window(&ctx);
        self.set_up_window(&ctx);
        self.clean_keys(&ctx);
        if !self.home.active && self.annotation.is_none() && !self.job_running() {
            self.handle_keys(&ctx);
        }
        self.sync_recent_menus();
        if !self.native_menu_frame(&ctx) {
            egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        }
        if viewcmds::status_shown() {
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        }
        self.new_project_dialog(&ctx);
        self.prefs_dialog(&ctx);
        self.annotation_dialog(&ctx);
        self.back_annotate_dialog(&ctx);
        self.param_manager_dialog(&ctx);
        let mut work = ui.available_rect_before_wrap();
        if self.home_page(ui) {
            self.windows_show(&ctx);
            self.update_card(&ctx, work);
            self.finish_key_save(&ctx);
            return;
        }
        // The document tabs and layer tabs stay above and below the canvas; the panels float
        // over the canvas between them.
        self.doc_tab_strip(ui);
        let none = self.pn_none_open();
        if let Some(i) = self.main_doc().filter(|&i| !none && self.docs[i].kind == DocKind::Pcb && !self.dr_is(i) && !self.st_is(i) && !self.bom_is(i)) {
            self.layer_strip(ui, i);
        }
        self.docks(ui, |this, ui, documents, over_panel| {
            work = documents;
            ui.scope_builder(egui::UiBuilder::new().max_rect(documents), |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    if none {
                        return this.dt_empty(ui);
                    }
                    let t = std::time::Instant::now();
                    this.documents(ui, over_panel);
                    if this.dev.frame > 5 && !this.v3_benchmark_waiting()
                        && let Some(f) = this.dev.fps.as_mut()
                    {
                        f.canvas.push(t.elapsed().as_secs_f32() * 1000.0);
                    }
                });
            });
        });
        self.rules_editor(&ctx);
        self.sheet_sync_window(&ctx);
        self.pn_similar_window(&ctx);
        self.part_wizard(&ctx);
        self.eco_window(&ctx);
        self.stackup_window(&ctx);
        self.pour_manager(&ctx);
        self.oj_config_window(&ctx);
        self.oj_name_window(&ctx);
        self.component_links(&ctx);
        self.component_table(&ctx);
        self.schlib_prompt(&ctx);
        self.fp_prompt(&ctx);
        self.close_documents_window(&ctx);
        self.pick_place_window(&ctx);
        self.bom_export_window(&ctx);
        self.export_anyway_window(&ctx);
        self.class_window(&ctx);
        self.libs_window(&ctx);
        self.compare_chooser(&ctx);
        self.store_windows(&ctx);
        self.bpaste_window(&ctx);
        self.page_setup_window(&ctx);
        self.stitch_window(&ctx);
        self.pad_array_window(&ctx);
        self.align_window(&ctx);
        self.panelize_window(&ctx);
        self.find_window(&ctx);
        self.file_menu_ui(&ctx);
        self.recovery(&ctx);
        self.edit_windows(&ctx);
        self.reports_windows(&ctx);
        self.jump_window(&ctx);
        self.sx_windows(&ctx);
        self.replace_window(&ctx);
        self.fpm_window(&ctx);
        self.view_windows(&ctx);
        self.altium_window(&ctx);
        self.project_options_window(&ctx);
        self.sheet_marks_poll();
        self.windows_show(&ctx);
        self.update_card(&ctx, docking::bar_area(work));
        self.clean_popup(&ctx, work);
        self.finish_key_save(&ctx);
    }
}

/// Where the copies of imported Altium files go. Tests give their own place.
fn originals() -> Option<std::path::PathBuf> {
    (!cfg!(test)).then(coppercraft_engine::altium_originals)
}

/// Whether a start with no file shows only Home. Scripted runs get an empty project to draw in,
/// unless they ask for Home.
pub(crate) fn starts_at_home() -> bool {
    home::at_start(false) && (!recovery::automated() || std::env::var_os("COPPERCRAFT_HOME").is_some())
}

/// The line under the name on the Home page.
pub(crate) fn home_version_line() -> String {
    format!("Schematic capture and PCB design  ·  Version {}", crate::version_label())
}

/// One line for Messages from a command's JSON result.
fn short(v: &serde_json::Value) -> String {
    summary::line(v)
}

#[cfg(test)]
mod sheet_cache_tests {
    use super::*;

    #[test]
    fn net_colours_use_the_replacement_project_with_equal_edit_counts() {
        fn project(name: &str) -> (Session, coppercraft_model::Id) {
            let mut session = coppercraft_engine::session();
            session.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
            session.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["200mil", 0], "designator": "R1"})).unwrap();
            let wire = session.run("sch.place.wire", json!({"sheet": 0, "points": [[0, 0], ["1000mil", 0]]})).unwrap();
            session.run("sch.place.net_label", json!({"sheet": 0, "at": [0, 0], "text": name})).unwrap();
            (session, coppercraft_model::Id(wire["id"].as_u64().unwrap()))
        }

        let (first, first_wire) = project("FIRST");
        let (second, second_wire) = project("SECOND");
        assert_eq!(first.edits, second.edits);
        assert_eq!(first_wire, second_wire);
        let mut shell = Shell::new(&egui::Context::default(), None);
        for (session, wire, name) in [(first, first_wire, "FIRST"), (second, second_wire, "SECOND")] {
            shell.replace_project_session(session);
            assert_eq!(shell.sheet_netlist().items.get(&(0, wire)).map(String::as_str), Some(name));
        }
    }

    #[test]
    fn an_unedited_project_does_not_show_the_last_ones_rows() {
        let project = |des: &str, net: &str| {
            let mut s = coppercraft_engine::session();
            s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
            s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [0, 0], "designator": des})).unwrap();
            s.run("pcb.board.add", json!({"name": "B"})).unwrap();
            s.run("pcb.pour.add", json!({"board": 0, "net": net, "layer": "top", "points": [[0, 0], ["5mm", 0], ["5mm", "5mm"]], "settings": {"remove_islands": false}})).unwrap();
            s.project
        };
        let (a, b) = (project("R1", "NETA"), project("C7", "NETB"));
        let mut shell = Shell::new(&egui::Context::default(), None);
        let check = |shell: &mut Shell, des: &str, net: &str, not: &str| {
            let (rows, nav) = (shell.variant_rows().to_string(), format!("{:?}", shell.pn_nav(0).unwrap()));
            assert!(rows.contains(des) && !rows.contains(not), "Variant Management: {rows}");
            assert!(nav.contains(des) && !nav.contains(not), "Navigator: {nav}");
            assert_eq!(shell.pour_rows(0)[0].net.as_deref(), Some(net));
        };
        // Another project opened: a new session, whose edit count starts at 0 again.
        for (p, des, net, not) in [(&a, "R1", "NETA", "C7"), (&b, "C7", "NETB", "R1")] {
            shell.replace_project_session(coppercraft_engine::session_with(p.clone()));
            assert_eq!(shell.session.edits, 0);
            check(&mut shell, des, net, not);
            shell.show_param_manager();
            // OK in a Rules window left open would write the old project's rules into the new one.
            assert!(!shell.rules_ed.open);
            shell.open_rules_editor(0);
        }
        // The same session with another project in it, as restoring a revision does.
        let (generation, replacement) = (shell.session.project_generation(), shell.session.project_replacement());
        shell.session.replace(a, None);
        shell.refresh_project_references(generation, replacement);
        assert_eq!(shell.session.edits, 0);
        check(&mut shell, "R1", "NETA", "C7");
        // Values typed for the old project's parts are not kept for the new one's.
        assert!(shell.param_manager.is_none());
        assert!(!shell.rules_ed.open);
    }

    #[test]
    fn same_sheet_cache_key_rebuilds_after_session_replacement() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        let project = coppercraft_model::Project {
            sheets: vec![coppercraft_model::sch::Sheet::default().into()],
            ..Default::default()
        };
        assert!(shell.sheet_cache.update(42, &project, 0, None, None));
        assert!(!shell.sheet_cache.update(42, &project, 0, None, None));
        shell.replace_project_session(coppercraft_engine::session());
        assert!(shell.sheet_cache.update(42, &project, 0, None, None));
    }

    /// A board opens without the layers it hides, and comes back as it was left (#849).
    #[test]
    fn each_board_opens_with_its_own_layers() {
        let board = |id: u64, hidden: &[pcb::Layer]| pcb::Board { id: coppercraft_model::Id(id), options: Some(pcb::BoardOptions { hidden_layers: hidden.to_vec(), ..Default::default() }), ..Default::default() };
        let (a, b) = (board(1, &[pcb::Layer::TopPaste]), board(2, &[]));
        let mut layers = default_layers();
        let mut views = LayerViews::default();
        let hidden = |layers: &[Layer]| -> Vec<pcb::Layer> { layers.iter().filter(|l| !l.visible).map(|l| l.id).collect() };
        views.open(&mut layers, vec![], &a);
        assert_eq!(hidden(&layers), [pcb::Layer::TopPaste]);
        // Shown again by hand: an edit to the board leaves it so.
        hide_layers(&mut layers, &[pcb::Layer::KeepOut]);
        let left = hidden(&layers);
        views.open(&mut layers, left.clone(), &a);
        assert_eq!(hidden(&layers), left);
        views.open(&mut layers, left.clone(), &b);
        assert_eq!(hidden(&layers), []);
        views.open(&mut layers, vec![], &a);
        assert_eq!(hidden(&layers), left);
    }
}
