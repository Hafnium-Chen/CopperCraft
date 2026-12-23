//! The window shell, laid out the way Altium users expect: menus, document tabs, Projects on the
//! left, Properties on the right, Messages below, the Active Bar over the canvas and, in a PCB
//! document, the layer tabs along the bottom. Drawn with our own glyphs, not Altium's artwork.

mod accel;
mod agents;
mod annotation;
mod erc_tabs;
mod component_links;
mod stack_doc;
mod back_annotate;
mod param_manager;
mod autopanel;
mod dev;
mod doc_tabs;
mod docking;
mod icons;
mod key_toast;
mod keys;
mod msgs;
mod native_menu;
mod outline;
mod panels;
mod part_wizard;
mod recovery;
mod compare;
mod file_menu;
mod control;
mod guide;
mod release;
mod remote;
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
mod sch_snap;
mod wire_grips;
mod sheet_frame;
mod soon;
#[cfg(test)]
mod dead_buttons;
pub(crate) mod dialog;
mod net_pick;
mod panel_fields;
mod boardtools;
mod pair_tools;
mod tune_tool;
mod checks;
mod smart_pdf;
mod page_setup;
mod eco;
mod findbox;
mod font_pick;
mod areas;
mod board_edit;
mod board_props;
mod boxsel;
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
mod via_pick;
mod pour_mgr;
mod pair_offer;
mod panelize;
mod outputs;
mod cross;
mod live_route;
mod home;
mod release_notes;
mod new_project;
pub(crate) mod prefs;
mod presets;
mod tools;
mod summary;
mod outjob_doc;
mod drc_doc;
mod gerber_doc;
mod libdoc;
mod viewcmds;
mod view3d;
mod planning;

use crate::view;
use coppercraft_engine::Session;
use coppercraft_model::pcb;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DocKey {
    Design(DocKind, u64),
    Part(DocKind, String),
    Erc,
    Drc(coppercraft_model::Id),
    Gerber(std::path::PathBuf),
    Stack(u64),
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
}

impl Doc {
    fn new(key: DocKey, name: String, kind: DocKind, index: usize) -> Self {
        let fit = if kind == DocKind::Pcb { Fit::Board } else { Fit::Objects };
        Self { key, name, kind, index, zoom: 0.12, fit: Some(fit), centre: pos2(5500.0, 4250.0) }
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

pub struct Shell {
    session: Session,
    docs: Vec<Doc>,
    closed_part_tabs: Vec<(String, DocKind)>,
    document_changes: coppercraft_engine::DocumentChanges,
    document_change_revision: Option<(u64, u64)>,
    active: usize,
    messages: msgs::Msgs,
    msg_view: msgs::View,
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
    /// Open panels by command id, and the shown tab of each dock.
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
    board_pick_cache: std::cell::RefCell<view::BoardPickCache>,
    sheet_cache: view::SheetCache,
    /// The last board the ratsnest was worked out for, and its connections.
    rats: Option<(pcb::Board, Vec<coppercraft_drc::Rat>)>,
    /// Violation markers from the last Design Rule Check, by board.
    drc: Option<(usize, Vec<checks::DrcMarker>)>,
    check_reports: Vec<drc_doc::Report>,
    /// Messages that point at a place: (message index, board, location).
    /// State of the panels in shell/panels.rs.
    pn: panels::State,
    /// Schematic placing tools beyond the basic ones (ports, sheet symbols, buses, text).
    st: sch_tools::State,
    ssnap: sch_snap::State,
    /// The net highlighted with Ctrl+click: (board, net), until Esc or a click on nothing.
    net_hl: Option<(usize, pcb::NetId)>,
    /// The net of the copper under the cursor ("No Net" for copper on none).
    hover_net: Option<String>,
    /// Design > Rules, the PCB Rules and Constraints Editor.
    rules_ed: rules_editor::RulesEditor,
    /// Design > Make Part.
    wiz: part_wizard::Wizard,
    eco: eco::Eco,
    /// Edit > Find Text and Replace Text.
    findbox: findbox::FindBox,
    /// Cross-probing between the schematic and the board (shell/cross.rs).
    cross: cross::Cross,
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
    /// Open, Save As, Recent Projects, Close and the Undo History window (shell/file_menu.rs).
    fm: file_menu::State,
    /// The Home page tab (shell/home.rs) and File > New > Project (shell/new_project.rs).
    home: home::State,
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
    /// The Agents panel (shell/agents.rs).
    agents: agents::State,
}

impl Shell {
    pub fn new(ctx: &egui::Context, open: Option<std::path::PathBuf>) -> Self {
        solidcraft_theme::set_dark(prefs::get().dark);
        solidcraft_theme::apply(ctx);
        let mut ui = outline::Ui::load();
        let mut keys = keys::Keys::new(presets::load(prefs::get().keymap));
        keys::bind_menus(&mut ui, &mut keys);
        let mut shell = Self {
            session: { let mut s = coppercraft_engine::session(); s.follow_pours = true; s.device_sheet_folders = prefs::device_sheet_folders(); s },
            docs: vec![],
            closed_part_tabs: vec![],
            document_changes: Default::default(),
            document_change_revision: None,
            active: 0,
            messages: { let mut m = msgs::Msgs::default(); m.push("CopperCraft started".into()); m },
            msg_view: Default::default(),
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
            board_pick_cache: Default::default(),
            sheet_cache: view::SheetCache::default(),
            rats: None,
            drc: None,
            check_reports: vec![],
            pn: Default::default(),
            st: Default::default(),
            ssnap: Default::default(),
            net_hl: None,
            hover_net: None,
            rules_ed: Default::default(),
            wiz: Default::default(),
            eco: Default::default(),
            findbox: Default::default(),
            cross: Default::default(),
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
            fm: Default::default(),
            home: home::State::new(home::at_start(open.is_some())),
            np: Default::default(),
            annotation: None,
            back_annotate: None,
            param_manager: None,
            prefs_ui: Default::default(),
            be: Default::default(),
            rep: Default::default(),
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
        self.session = session;
        self.v3_reset();
        self.param_manager = None;
        // The last project's import and export notice (its Messages rows go with the clear below).
        self.notice.clear();
        // Compare and its chooser are about the old project's documents.
        self.cmp = Default::default();
        self.forget_variant_part();
        self.docs.clear();
        self.closed_part_tabs.clear();
        self.cancel_pending_tab_close();
        self.document_change_revision = None;
        self.annotation = None;
        // A preview of the old project's sheet symbols means nothing in the new one.
        self.st.sheet_sync = None;
        self.pn.fpm = None;
        self.session.follow_pours = true;
        self.session.device_sheet_folders = prefs::device_sheet_folders();
        self.reset_project_references();
    }

    fn reset_project_references(&mut self) {
        self.replace_forget();
        self.sheet_cache = Default::default();
        self.board_cache = Default::default();
        self.board_pick_cache = Default::default();
        self.cross.netlist = None;
        // These are kept by edit count, which another project may have too.
        self.forget_variant_rows();
        self.pn.forget();
        self.align.pours.forget();
        self.page.forget();
        outjob_doc::forget();
        self.st.hierarchy_parents.clear();
        self.st.menu = None;
        self.st.selected_entry = None;
        self.pn.pe.sel = None;
        self.messages.clear(msgs::Dest::Messages);
        self.msg_view.sel = None;
        self.check_reports.clear();
        self.drc = None;
    }

    fn refresh_project_references(&mut self, previous_generation: u64, previous_replacement: u64) {
        if self.session.project_replacement() != previous_replacement {
            self.v3_reset();
            self.param_manager = None;
            // Compare and its chooser are about the old project's documents.
            self.cmp = Default::default();
            self.forget_variant_part();
            self.docs.clear();
            self.closed_part_tabs.clear();
            self.cancel_pending_tab_close();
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
                self.messages.push(format!("{} holds {} parts, listed under Libraries in Projects{}; opened {}", path.display(), parts.len(), if listed { " (library added to the project)" } else { "" }, parts[0].id));
            }
            return self.pe_open(json!({"path": path, "part": parts[0].id}));
        }
        let result = if path.extension().is_some_and(|e| e == "json") {
            std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string())).and_then(|script| {
                let mut s = coppercraft_engine::session();
                s.run_script(&script).map_err(|e| e.to_string())?;
                s.reset_history();
                Ok((s, serde_json::Value::Null))
            })
        } else {
            // An Altium project or document is imported; File > Save Project As keeps it.
            let altium = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["prjpcb", "schdoc", "pcbdoc"].contains(&e.to_ascii_lowercase().as_str()));
            let mut s = coppercraft_engine::session();
            s.run(if altium { "project.import_altium" } else { "project.open" }, json!({"path": path})).map(|v| (s, v)).map_err(|e| e.to_string())
        };
        match result {
            Ok((s, opened)) => {
                self.replace_project_session(s);
                // The document name, as the tab shows it: the .ccprj file, or the project a script builds.
                let name = self.session.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.session.project.name.clone());
                // A script that leaves parts open in the part editor names them too.
                let parts: Vec<&str> = self.session.editing.iter().map(|p| p.id.as_str()).collect();
                self.messages.push(if parts.is_empty() { format!("opened {name}") } else { format!("opened {name} with {} in the part editor", parts.join(", ")) });
                self.pn_opened();
                self.offer_recovery(Some(path));
                // A folder opens its .ccprj; Recent lists the file.
                self.home_opened(&coppercraft_model::file::locate(path).unwrap_or_else(|_| path.to_path_buf()));
                // project.open answers with `recovery`; an import does not.
                let (done, source) = if opened.get("recovery").is_some() { ("Opened", "Open Project") } else { ("Imported", "Import Altium Project") };
                self.transfer_warnings(done, source, &opened);
            }
            Err(e) => {
                self.messages.push(format!("could not open {}: {e}", path.display()));
                if self.docs.is_empty() {
                    self.new_project();
                }
                // Opening an Altium design is an import.
                if path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["prjpcb", "schdoc", "pcbdoc"].contains(&e.to_ascii_lowercase().as_str())) {
                    self.transfer_failed("Import Altium Project", &e);
                }
            }
        }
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
                (doc.zoom, doc.centre, doc.fit) = (old.zoom, old.centre, old.fit);
                if old_index == self.active {
                    active = Some(i);
                }
            }
        }
        self.docs = docs;
        self.active = active.unwrap_or(self.active.min(self.docs.len().saturating_sub(1)));
    }

    /// Run an engine command and report the outcome in Messages.
    fn engine(&mut self, id: &str, params: serde_json::Value) -> Option<serde_json::Value> {
        let previous_generation = self.session.project_generation();
        let previous_replacement = self.session.project_replacement();
        let result = self.session.run(id, params);
        self.refresh_project_references(previous_generation, previous_replacement);
        // These have no dialog or tab of their own that says why they were refused.
        let transfer = id.starts_with("export.") || id.starts_with("library.import.") || ["rules.import", "rules.export", "reports.export_csv", "reports.export_xlsx", "reports.test_point_report"].contains(&id);
        let save = ["project.save", "project.save_as", "project.save_copy"].contains(&id);
        match result {
            Ok(v) => {
                if save {
                    self.save_succeeded();
                }
                if transfer || id == "outjob.run" {
                    self.transfer_succeeded();
                }
                let title = self.session.command(id).map(|c| c.title).unwrap_or(id);
                let m = self.messages.note(msgs::Sev::Info, msgs::Kind::General, "", short(&v));
                m.source = title.to_string();
                self.rebuild_docs();
                match id {
                    "export.altium" | "export.kicad" | "export.gerbers" => self.transfer_warnings("Exported", title, &v),
                    "library.import.kicad" | "library.import.altium" => self.transfer_warnings("Imported", title, &v),
                    "project.save_as" | "project.save_copy" => {
                        if let Some(w) = file_menu::left_behind_note(&v) {
                            self.messages.note(msgs::Sev::Warning, msgs::Kind::General, "", w).source = title.to_string();
                        }
                    }
                    "pcb.tools.update_from_pcb_libraries" | "pcb.tools.update_footprint_from_library" => {
                        for w in v["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()) {
                            self.messages.note(msgs::Sev::Warning, msgs::Kind::General, "", w.to_string()).source = title.to_string();
                        }
                    }
                    _ => {}
                }
                Some(v)
            }
            Err(e) => {
                let title = self.session.command(id).map(|c| c.title).unwrap_or(id);
                let m = self.messages.note(msgs::Sev::Error, msgs::Kind::General, "", e.to_string());
                m.source = title.to_string();
                if save {
                    self.transfer_failed(msgs::SAVE, &e.to_string());
                } else if transfer {
                    // Named as the menu item that was picked; a panel's button has only the command.
                    let menu = !self.messages.source.is_empty() && !id.starts_with("reports.export");
                    let name = if menu { self.messages.source.clone() } else { title.to_string() };
                    self.transfer_failed(&name, &e.to_string());
                }
                None
            }
        }
    }

    fn kind(&self) -> DocKind {
        self.docs.get(self.active).map(|d| d.kind).unwrap_or(DocKind::Schematic)
    }

    /// Help > Check for Updates: Sparkle's window in the installed macOS app; it does nothing in a
    /// development build, so say where updates come from.
    fn check_for_updates(&mut self) {
        #[cfg(target_os = "macos")]
        {
            coppercraft_macos_update::check();
            self.messages.push("checking for updates (the installed app shows the result)".into());
        }
        #[cfg(not(target_os = "macos"))]
        self.messages.push("updates are checked from the macOS app only: download the latest release".into());
    }

    /// Every menu item, tool and shortcut ends here. Shell-level commands run now; the rest are
    /// logged until the engine (day 8) owns them.
    pub fn dispatch(&mut self, command: &str) {
        self.messages.source = self.label_of(command).unwrap_or_else(|| keys::humanize(command));
        self.messages.doc = self.docs.get(self.active).map(|d| d.name.clone()).unwrap_or_default();
        // Esc while a Net box's eyedropper waits stops the picker and nothing else.
        if command == "app.cancel" && net_pick::active() {
            return net_pick::cancel();
        }
        if command.starts_with("view.panel.") {
            return self.dock_toggle(command);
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
        if self.snap_command(command) || self.tool_key(command) || self.board_clip_command(command) || self.clip_command(command) {
            return;
        }
        if self.jump_command(command) || self.reports_command(command) || self.sch_tool_command(command) || self.fpm_command(command) || self.usym_command(command) || self.sx_command(command) || self.pn_command(command) {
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
                self.engine("sch.tools.annotate", json!({}));
                return;
            }
            "sch.design.update_pcb" | "pcb.design.import_changes" => {
                let board = self.board_index().or_else(|| self.docs.iter().find(|d| d.kind == DocKind::Pcb).map(|d| d.index)).unwrap_or(0);
                return self.open_eco(board);
            }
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
            "help.release_notes" => return self.home_notes(),
            "app.preferences" => return self.prefs_show(),
            "sch.tools.schematic_preferences" => return self.prefs_show_page("schematic"),
            "sch.tools.cross_select_mode" | "pcb.tools.cross_select_mode" => return self.prefs_toggle_cross_select(),
            "help.about" => return crate::splash::request_about(),
            "help.shortcut_keys" | "help.keyboard_shortcuts" => return self.prefs_show_page("keys"),
            "help.check_for_updates" => return self.check_for_updates(),
            "app.open" | "app.open_project" => {
                if let Some(path) = crate::shell::dialog::FileDialog::new().add_filter("CopperCraft project", &["ccprj", "ccsch", "ccpcb"]).add_filter("CopperCraft library", &["cclib"]).add_filter("Command script", &["json"]).pick_file() {
                    self.open(&path);
                }
                return;
            }
            "app.save" | "app.save_project" | "app.save_all" | "app.save_as" | "app.save_project_as" => {
                self.save_design(command.ends_with("_as"));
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
                    self.engine("export.gerbers", json!({"board": board, "dir": dir}));
                }
                return;
            }
            "app.export.altium" => {
                // Only a design that came from Altium is written over its originals; one made
                // here is written from scratch.
                let mut source = self.session.altium_source.clone();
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
                    self.engine("export.altium", params);
                }
                return;
            }
            _ => {}
        }
        if !soon::is_built(command) {
            let label = self.label_of(command).unwrap_or_else(|| keys::humanize(command));
            self.messages.push(format!("{label} is coming soon"));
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
                self.pn.sch_mask = None;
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

    /// 0 left, 1 right, 2 bottom.
    fn panel_dock(&self, command: &str) -> usize {
        match self.ui.panels.iter().find(|p| p.command.as_deref() == Some(command)).and_then(|p| p.attr("dock")) {
            Some("left") => 0,
            Some("bottom") => 2,
            _ => 1,
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let (keys, context) = (&self.keys, self.menu_set().context());
        egui::MenuBar::new().ui(ui, |ui| {
            for menu in self.menus() {
                let title = accel::job(&menu.label, menu.accel, egui::FontId::proportional(solidcraft_theme::Tokens::get().font_label), Color32::PLACEHOLDER);
                ui.menu_button(title, |ui| show_entries(ui, &menu.children, &mut chosen, &|c, p| keys.column(c, context, p)));
            }
        });
        // Dev: COPPERCRAFT_MENU=Place pins that menu open for screenshots.
        if let Some(menu) = std::env::var("COPPERCRAFT_MENU").ok().and_then(|m| self.menus().iter().find(|n| n.label == m)) {
            egui::Area::new(egui::Id::unique("dev_menu")).fixed_pos(pos2(160.0, 26.0)).fade_in(false).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| show_entries(ui, &menu.children, &mut chosen, &|c, p| keys.column(c, context, p)));
            });
        }
        if let Some(c) = chosen {
            self.dispatch(&c);
        }
    }

    fn projects(&mut self, ui: &mut egui::Ui) {
        self.pn_projects(ui);
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        // Board Planning Mode shows its regions, not the copper options.
        if self.plan_props(ui) {
            return;
        }
        if self.pe_props(ui) {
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
            ui.colored_label(ui.visuals().warn_fg_color, "Paused: Enter or a click on the canvas carries on");
        }
        let Some(doc) = self.docs.get(self.active) else {
            ui.weak("No document is open. Open a sheet or board from the Projects panel.");
            return;
        };
        ui.label(if doc.kind == DocKind::Schematic { "Document Options" } else { "Board" });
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
        if !self.tool_active() && self.st.tool.is_none() && (self.pn_sheet_entry_props(ui) || self.pn_part_text_props(ui)) {
            return;
        }
        // The sheet's options only with no tool in hand: they would push the tool's fields out of sight.
        if self.docs[self.active].kind == DocKind::Schematic && self.session.selection.is_empty() && !self.tool_active() && self.st.tool.is_none() {
            self.sch_doc_props(ui);
            ui.add_space(8.0);
            self.sheet_props(ui);
            ui.add_space(8.0);
        }
        if !self.sch_tool_props(ui) && !self.pn_object_props(ui) {
            self.pn_component_props(ui);
            self.tool_properties(ui);
        }
    }

    fn layer_tabs(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| ui.horizontal(|ui| {
            for (i, l) in self.layers.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.fonts_mut(|f| f.layout_no_wrap(l.name.into(), FontId::proportional(12.0), Color32::WHITE).size().x) + 22.0, 20.0), Sense::click());
                let selected = i == self.active_layer;
                // The current layer's tab is lit and underlined in the layer's colour, as in Altium.
                let fill = if selected { ui.visuals().selection.bg_fill } else if resp.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().widgets.inactive.bg_fill };
                ui.painter().rect_filled(r, 2.0, fill);
                if selected {
                    ui.painter().rect_filled(Rect::from_min_max(pos2(r.min.x, r.max.y - 3.0), r.max), 0.0, l.color);
                }
                ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(5.0, 6.0), vec2(8.0, 8.0)), 1.0, l.color);
                let text = if selected { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
                ui.painter().text(r.min + vec2(17.0, 10.0), Align2::LEFT_CENTER, l.name, FontId::proportional(12.0), text);
                if resp.clicked() {
                    self.active_layer = i;
                }
            }
        }));
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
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
                && let Some((_, rats)) = &self.rats
            {
                ui.separator();
                ui.monospace(format!("Unrouted: {}", rats.len()));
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
            self.panels_button(ui);
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui, over_panel: bool) {
        if self.dr_canvas(ui) || self.st_canvas(ui) || self.gv_canvas(ui, over_panel) || self.pe_canvas(ui, over_panel) || self.oj_canvas(ui) || self.v3_canvas(ui, over_panel) {
            return;
        }
        let kind = self.kind();
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        // Net colours and the boxes on unconnected net labels need the netlist (kept until the next edit).
        let net_colours = [&view::SHOW_NET_COLORS, &view::NET_OVERRIDE].iter().any(|f| f.load(std::sync::atomic::Ordering::Relaxed));
        let labels = |d: &Doc| self.session.project.sheets.get(d.index).is_some_and(|s| s.items.iter().any(|i| matches!(i.kind, coppercraft_model::sch::Kind::NetLabel(_))));
        if self.drag_view.is_none() && self.docs.get(self.active).is_some_and(|d| d.kind == DocKind::Schematic && (net_colours || labels(d))) {
            self.sheet_netlist();
        }
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let project = self.drag_view.as_ref().map_or(&self.session.project, |v| &v.1);
        // The first frame has no panel layout yet: fit on the next one, clear of the panels.
        let free = docking::uncovered().map(|f| f.intersect(rect));
        if free.is_none() && doc.fit.is_some() {
            ui.ctx().request_repaint();
        }
        if let (Some(how), Some(free)) = (doc.fit, free) {
            let mil = |c: i64| c as f32 / view::NM_PER_MIL;
            let (min, max) = match kind {
                DocKind::Schematic => {
                    let size = project.sheets.get(doc.index).map(|s| s.size).unwrap_or(coppercraft_model::geom::pt(279_400_000, 215_900_000));
                    let objects = project.sheets.get(doc.index).map(|s| view::sheet_extent(s)).filter(|r| !r.is_empty() && how == Fit::Objects);
                    match objects {
                        Some(r) => {
                            let r = r.inflate(12_700_000);
                            (pos2(mil(r.min.x), mil(r.min.y)), pos2(mil(r.max.x), mil(r.max.y)))
                        }
                        None => (pos2(0.0, 0.0), pos2(mil(size.x), mil(size.y))),
                    }
                }
                DocKind::Pcb => {
                    let outline = |b: &pcb::Board| -> coppercraft_model::geom::Rect { view::outline_points(b).into_iter().collect() };
                    let board = project.boards.get(doc.index).map(|b| &**b);
                    let shape = board.map(outline).filter(|r| how == Fit::Board && !r.is_empty());
                    let r = shape.or_else(|| board.map(view::board_extent)).filter(|r| !r.is_empty()).map(|r| r.inflate(2_540_000));
                    match r {
                        Some(r) => (pos2(mil(r.min.x), mil(r.min.y)), pos2(mil(r.max.x), mil(r.max.y))),
                        None => (pos2(0.0, 0.0), pos2(4000.0, 3000.0)),
                    }
                }
            };
            // Fit into the part of the canvas no panel covers, and centre it there.
            let free = Some(free).filter(|f| f.width() > 100.0 && f.height() > 100.0).unwrap_or(rect);
            let extent = max - min;
            doc.zoom = (free.width() / extent.x).min(free.height() / extent.y) * 0.94;
            let off = (free.center() - rect.center()) / doc.zoom;
            doc.centre = min + extent / 2.0 + vec2(-off.x, off.y);
            doc.fit = None;
        }
        // Right-drag pans, the wheel zooms about the cursor (Altium's defaults).
        if resp.dragged_by(egui::PointerButton::Secondary) {
            doc.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / doc.zoom;
        }
        let to_screen = |doc: &Doc, w: Pos2| rect.center() + vec2(w.x - doc.centre.x, doc.centre.y - w.y) * doc.zoom;
        let to_world = |doc: &Doc, s: Pos2| doc.centre + vec2(s.x - rect.center().x, rect.center().y - s.y) / doc.zoom;
        // Ctrl+Shift+wheel while routing changes layer (and drops a via) instead of zooming.
        let layer_wheel = !over_panel && resp.hovered() && matches!(self.tool, tools::Tool::Route { .. })
            && ui.input(|i| i.modifiers.shift && (i.modifiers.ctrl || i.modifiers.command) && i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })));
        if let Some(hover) = resp.hover_pos() {
            let scroll = if over_panel || layer_wheel { 0.0 } else { ui.input(|i| i.smooth_scroll_delta.y) };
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
        let xf = view::Xf { screen: rect.center(), centre: doc.centre, zoom: doc.zoom };
        match kind {
            DocKind::Schematic => {
                p.rect_filled(rect, 0.0, Color32::from_gray(0xD8));
                // The paper, then the grid, the frame and the drawing.
                let size = project.sheets.get(doc.index).map(|s| s.size).unwrap_or_default();
                let sheet = Rect::from_two_pos(to_screen(doc, pos2(0.0, 0.0)), to_screen(doc, pos2(size.x as f32 / view::NM_PER_MIL, size.y as f32 / view::NM_PER_MIL)));
                p.rect_filled(sheet, 0.0, view::rgb(project.sheets.get(doc.index).map_or(coppercraft_model::frame::PAPER, coppercraft_model::frame::paper_color)));
                if prefs::sheet_grid_visible() {
                    let step = prefs::sheet_grid() as f32 / view::NM_PER_MIL;
                    grid(&p, rect, doc, step, Color32::from_gray(0xE4), &to_screen);
                }
                // The border and title block from the sheet's template, as the PDF draws them.
                sheet_frame::paint(&p, &xf, project, doc.index);
                if let Some(sheet) = project.sheets.get(doc.index) {
                    let preview = self.drag_view.as_ref().map(|(delta, _)| (*delta, self.opts.preview_plain));
                    let key = Self::sheet_cache_key(self.session.edits, doc.index, sheet, preview);
                    let committed = self.cross.netlist.as_ref()
                        .filter(|_| net_colours && self.drag_view.is_none()).map(|(_, nets)| nets);
                    self.sheet_cache.update(key, project, doc.index, committed);
                    view::load_pictures(p.ctx(), &project.images);
                    view::sheet_cached(&p, &xf, &self.sheet_cache, sheet);
                    sch_snap::draw_guides(&p, &xf, rect, sheet);
                    if let Some((_, ids)) = self.pn.sch_mask.as_ref().filter(|(s, _)| *s == doc.index) {
                        view::sheet_mask(&p, &xf, &self.sheet_cache, sheet, ids);
                    }
                }
            }
            DocKind::Pcb => {
                p.rect_filled(rect, 0.0, Color32::from_gray(0x1C));
                // The Grid Manager's fine and coarse lines (board_props).
                let (fine, coarse) = board_props::visible();
                for (step, grey) in [(fine, 0x26), (coarse, 0x32)] {
                    if let Some(step) = step {
                        grid(&p, rect, doc, step, Color32::from_gray(grey), &to_screen);
                    }
                }
                if let Some(board) = project.boards.get(doc.index).filter(|_| planning::is_on(doc.index)) {
                    planning::draw(&p, &xf, doc.index, board);
                } else if let Some(board) = project.boards.get(doc.index) {
                    // A panel shows every copy of its Embedded Board Arrays, drawn from the child board.
                    let flat = (!board.arrays.is_empty()).then(|| coppercraft_model::panel::flatten(project, doc.index));
                    let refused = flat.as_ref().and_then(|f| f.as_ref().err());
                    let board = flat.as_ref().and_then(|f| f.as_ref().ok()).unwrap_or(board);
                    let shown = self.pn.board_view(board);
                    let key = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        let s = &self.pn.show;
                        (self.session.edits, doc.index, board.id.0, board.items.len(), board.components.len()).hash(&mut h);
                        (self.drag_view.as_ref().map(|v| (v.0.x, v.0.y)), s.kinds, view::SHOW_SPECIAL.load(std::sync::atomic::Ordering::Relaxed)).hash(&mut h);
                        h.finish()
                    };
                    if self.board_cache.update(key, &shown) {
                        sync_layers(&mut self.layers, &mut self.active_layer, view::board_layers(board, &self.board_cache.used_layers()), board.stack.copper_count());
                    }
                    let looks = panels::layer_looks(&self.layers, self.active_layer, &self.pn.show);
                    view::board_cached(&p, &xf, &mut self.board_cache, &shown, &looks, self.layers[self.active_layer].id, net_pick::hover_net(doc.index, board).or(self.net_hl.filter(|h| h.0 == doc.index).map(|h| h.1)));
                    if self.pn.show.rats {
                        viewcmds::draw_rats(&p, &xf, board, checks::rats(&mut self.rats, board));
                    }
                    if let Some((_, marks)) = self.drc.as_ref().filter(|d| d.0 == doc.index) {
                        let mark_hover = (!over_panel && self.tool == tools::Tool::Select).then(|| resp.hover_pos()).flatten();
                        checks::draw_marks(&p, &xf, doc.index, marks, mark_hover);
                    }
                    // The copies cannot be drawn: say why over the bare panel.
                    if let Some(e) = refused {
                        let text = p.layout(format!("The boards on this panel are not shown: {e}"), egui::FontId::proportional(14.0), Color32::WHITE, (rect.width() - 80.0).clamp(120.0, 640.0));
                        let at = pos2(rect.center().x - text.size().x / 2.0, rect.top() + 64.0);
                        p.rect_filled(Rect::from_min_size(at, text.size()).expand(10.0), 4.0, Color32::from_rgb(0x8A, 0x24, 0x1C));
                        p.galley(at, text, Color32::WHITE);
                    }
                }
            }
        }
        if kind == DocKind::Schematic {
            let si = self.docs.get(self.active).map_or(0, |d| d.index);
            view::port_xrefs(&p, &xf, &self.session.project, si);
            self.cross_draw_sheet(&p, &xf, si);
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
        self.active_bar_overlay(ui, rect);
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
        let groups = bar.iter().filter(|group| group.children.len() > 1).count();
        let width = bar.len() as f32 * 29.0 + groups as f32 * 15.0 + 3.0;
        egui::Area::new(egui::Id::unique(("active_bar", name)))
            .fixed_pos(pos2(canvas.center().x - width / 2.0, canvas.top() + 6.0))
            .fade_in(false)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for group in bar {
                            let tools: Vec<&outline::Node> = if group.children.is_empty() { vec![group] } else { group.children.iter().filter(|n| !n.separator).collect() };
                            let Some(first) = tools.first() else { continue };
                            let saved_id = ui.id().with(("primary_tool", &group.label));
                            let saved = ui.data(|data| data.get_temp::<String>(saved_id));
                            let primary = tools.iter().find(|tool| saved.is_some() && tool.command == saved).unwrap_or(first);
                            let cmd = primary.command.clone().unwrap_or_default();
                            let built = soon::is_built(&cmd);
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
                                    let ready = soon::is_built(c);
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
                });
            });
        if let Some(c) = chosen {
            self.dispatch(&c);
        }
    }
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

fn soon_heading(ui: &mut egui::Ui, label: &str) {
    ui.label(egui::RichText::new(label).small().color(solidcraft_theme::Tokens::get().form_dim));
}

/// `shortcut` gives the keymap's keys for a command.
fn show_entries(ui: &mut egui::Ui, entries: &[outline::Node], chosen: &mut Option<String>, shortcut: &dyn Fn(&str, Option<&str>) -> Option<String>) {
    // Submenu rows are flat like item rows, with their label where item labels start.
    let w = &mut ui.style_mut().visuals.widgets.inactive;
    (w.weak_bg_fill, w.bg_stroke) = (egui::Color32::TRANSPARENT, egui::Stroke::NONE);
    ui.spacing_mut().item_spacing.y = 0.0;
    let built = |c: &str| soon::is_built(c) || c.starts_with("view.panel.") || file_menu::is_recent_entry(c);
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
                let r = ui.menu_button(label, |ui| show_entries(ui, &e.children, chosen, shortcut)).response;
                let (c, x) = (r.rect.center().y, r.rect.left() + width - 14.0);
                let ink = solidcraft_theme::Tokens::get().form_dim;
                ui.painter().line(vec![pos2(x - 3.0, c - 4.0), pos2(x + 1.0, c), pos2(x - 3.0, c + 4.0)], Stroke::new(1.2, ink));
            });
        } else if let Some(c) = &e.command {
            if soon::menu_row(ui, width, e.attr("icon"), &e.label, e.accel, shortcut(c, e.attr("path")).as_deref(), built(c)).clicked() {
                *chosen = Some(c.clone());
                ui.close();
            }
        }
    }
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        native_menu::note_cmd_w(&raw.events);
        self.dock_raw_input(raw);
        self.dev_raw_input(raw);
        self.dock_intercept(raw);
        self.pcb_tab_raw_input(ctx, raw);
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
        self.auto_panels();
        if !self.home.active && self.annotation.is_none() {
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
        if self.home_page(ui) {
            self.finish_key_save(&ctx);
            return;
        }
        // The document tabs and layer tabs stay above and below the canvas; the panels float
        // over the canvas between them.
        self.doc_tab_strip(ui);
        let none = self.pn_none_open();
        if self.kind() == DocKind::Pcb && !none && !self.dr_is(self.active) && !self.st_is(self.active) {
            egui::Panel::bottom("layer_tabs").show(ui, |ui| self.layer_tabs(ui));
        }
        self.docks(ui, |this, ui, documents, over_panel| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(documents), |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    if none {
                        return this.dt_empty(ui);
                    }
                    let t = std::time::Instant::now();
                    this.canvas(ui, over_panel);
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
        self.pour_manager(&ctx);
        self.oj_config_window(&ctx);
        self.oj_name_window(&ctx);
        self.component_links(&ctx);
        self.bom_window(&ctx);
        self.class_window(&ctx);
        self.libs_window(&ctx);
        self.compare_chooser(&ctx);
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
        self.usym_window(&ctx);
        self.view_windows(&ctx);
        self.finish_key_save(&ctx);
    }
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
        let mut check = |shell: &mut Shell, des: &str, net: &str, not: &str| {
            let (rows, nav) = (shell.variant_rows().to_string(), shell.pn_nav(0).unwrap().to_string());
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
        }
        // The same session with another project in it, as restoring a revision does.
        let (generation, replacement) = (shell.session.project_generation(), shell.session.project_replacement());
        shell.session.replace(a, None);
        shell.refresh_project_references(generation, replacement);
        assert_eq!(shell.session.edits, 0);
        check(&mut shell, "R1", "NETA", "C7");
        // Values typed for the old project's parts are not kept for the new one's.
        assert!(shell.param_manager.is_none());
    }

    #[test]
    fn same_sheet_cache_key_rebuilds_after_session_replacement() {
        let mut shell = Shell::new(&egui::Context::default(), None);
        let project = coppercraft_model::Project {
            sheets: vec![coppercraft_model::sch::Sheet::default().into()],
            ..Default::default()
        };
        assert!(shell.sheet_cache.update(42, &project, 0, None));
        assert!(!shell.sheet_cache.update(42, &project, 0, None));
        shell.replace_project_session(coppercraft_engine::session());
        assert!(shell.sheet_cache.update(42, &project, 0, None));
    }
}
