//! Floating panels, SolidCraft style: every panel is a rounded card over the canvas, which fills
//! the whole window behind them. Drag a panel by its title or tab to snap it to the left, right or
//! bottom edge, into another panel's tabs, or leave it anywhere as a free card; drop targets light
//! up while dragging, the splitters resize, and a card collapses to its header. SolidCraft's panel runtime (`solidcraft-panel-layout` for the
//! layout as data, `solidcraft_ui_kit::panel_runtime` for the egui host and its gestures) does the
//! placing; this file registers the panels of ui/panels.txt with it, draws each panel's body, and
//! keeps the layout in layout.json beside prefs.json in the app data folder (never in the
//! project). Automated runs start from the default layout and never write the file.
//!
//! Dev click `dock:<panel>:<left|right|bottom|float|panel>` drags `<panel>` (its id without
//! `view.panel.`) by its header with the real pointer to that dock edge, the middle of the
//! canvas, or into another panel's tabs (`<other>`), or splits another panel's column above or below
//! it (`<other>.above`, `<other>.below`); `hold:` in place of `dock:` stops before the release to
//! show the drop target.

use super::panel_rows::{NOTE, TEXT};
use super::{DocKind, Shell, recovery};
use solidcraft_panel_layout::*;
use solidcraft_theme::{Tokens, scoped_panel_tokens};
use solidcraft_ui_kit::panel_runtime::*;
use std::collections::VecDeque;

const WORKSPACE: &str = "coppercraft.main";
/// The panels open in the default layout: (panel, section it opens in). Projects at the top left;
/// Components and Properties tabbed on the right with Messages below them.
const DEFAULT_OPEN: [(&str, &str); 4] = [("projects", "left"), ("components", "right"), ("properties", "right"), ("messages", "right.below")];

/// A change to the layout asked for by a menu command or a dev hook, applied at the end of the frame.
pub(super) enum Request {
    Toggle(String),
    Show(String),
    Reset,
    /// The tool that showed a panel ended: bring back the tab it covered.
    Restore,
    /// Drag a panel with the pointer to a target (`dock:` / `hold:`), releasing unless `hold`.
    Drag { panel: String, target: String, hold: bool },
}

/// The current editor, which panels read for their availability ("sch" or "pcb").
struct Models(&'static str);
impl PanelModels for Models {
    fn read(&self, _owner: &ContentOwner, key: &str) -> PanelResult<serde_json::Value> {
        Ok(if key == "editor" { self.0.into() } else { serde_json::Value::Null })
    }
}

struct NoCommands;
impl ContentCommandSink for NoCommands {
    fn execute(&mut self, _owner: &ContentOwner, _command: &str, _input: serde_json::Value) -> PanelResult<serde_json::Value> {
        Ok(serde_json::Value::Null)
    }
}

struct NoLocal;
impl PanelLocalServices for NoLocal {
    fn request(&mut self, scope: &LocalScope, request: LocalRequest) -> PanelResult<()> {
        scope.validate()?;
        request.validate()
    }
    fn release(&mut self, _scope: &LocalScope, _instance: &InstanceId) {}
}

/// One panel's controller: its title and the editors it belongs to. The body is drawn by [`Bodies`].
struct Panel {
    title: String,
    editors: Option<Vec<String>>,
}
impl PanelController for Panel {
    fn availability(&self, owner: &ContentOwner, models: &dyn PanelModels) -> Availability {
        let editor = models.read(owner, "editor").ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        match &self.editors {
            Some(e) if !e.contains(&editor) => Availability::Unavailable { reason: "not in this editor".into() },
            _ => Availability::Available,
        }
    }
    fn update(&mut self, _owner: &ContentOwner, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        Ok(())
    }
    fn presentation(&self) -> PanelPresentation {
        PanelPresentation { title: self.title.clone(), icon: "list".into(), status: None, attention: false, actions: vec![], menu_heading: None }
    }
    fn prepare_lifecycle(&self, _event: &LifecycleEvent) -> PanelResult<()> {
        Ok(())
    }
    fn lifecycle(&mut self, _event: &LifecycleEvent) {}
    fn render(&mut self, _slot: ContentSlot, _ui: &mut egui::Ui, _context: &PanelContext, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        Ok(())
    }
    fn action(&mut self, _owner: &ContentOwner, _action: &ControlId, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        Ok(())
    }
}

/// Draws the panel bodies with the shell borrowed for this frame, in the theme's own sizes and not
/// the ones [`header_tokens`] gives the headers around them.
struct Bodies<'a>(&'a mut Shell, Tokens);
impl FramePanelContent for Bodies<'_> {
    fn render(&mut self, slot: ContentSlot, ui: &mut egui::Ui, context: &PanelContext, _content: &mut dyn PanelController, _services: &mut ContentServices<'_>) -> PanelResult<()> {
        if matches!(slot, ContentSlot::Body | ContentSlot::Inline) {
            let _sizes = scoped_panel_tokens(Tokens { font_label: TEXT, font_small: NOTE, ..self.1 });
            // What does not ask for a size gets the panels' own, and so do the rows of Properties.
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(TEXT));
            // Its message box stays at the bottom; it scrolls the conversation itself.
            if context.instance.0 == "view.panel.agents" {
                self.0.agents_panel(ui);
                return Ok(());
            }
            // Its header and its Variants, libraries and output rows stay put around the scrolled list.
            if context.instance.0 == "view.panel.projects" {
                self.0.pn_projects(ui);
                return Ok(());
            }
            egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 4, top: 4, bottom: 4 }).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt(("panel", &context.instance.0)).auto_shrink([false, false]).show(ui, |ui| self.0.panel_content(ui, &context.instance.0));
            });
        }
        Ok(())
    }
}

/// A scripted pointer gesture for the dev hook: events to feed one frame at a time.
#[derive(Default)]
struct Script {
    events: VecDeque<Vec<egui::Event>>,
}

/// The tokens of the panels' headers: a panel alone has its title at the size of a tab's and as far
/// from the card's edge. The kit puts them at `space_12 + space_10 + space_8` and at
/// `space_10 + 2 * space_8 + space_2 / 2`.
fn header_tokens(t: Tokens) -> Tokens {
    Tokens { font_heading: t.font_button, space_12: t.space_8 + t.space_2 / 2.0, ..t }
}

/// The icon buttons on a panel's card header.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Header {
    Menu,
    Close,
}

const HEADER_BUTTON: f32 = 20.0;

pub(super) struct Docking {
    runtime: PanelRuntime,
    host: WorkspacePanelHost,
    native: InAppNativeAdapter,
    store: DirectLayoutStore,
    registry: PanelRegistry,
    /// panels.txt, kept to rebuild the runtime when Allow Dock changes a panel's zones.
    nodes: Vec<super::outline::Node>,
    /// Write layout.json when the layout changes (not in automated runs).
    save: bool,
    saved_revision: u64,
    script: Script,
    wheel_started_on_panel: bool,
    trackpad_gesture: bool,
    /// The theme the host last styled its cards for: it keeps the palette it captured.
    dark: bool,
    /// A panel a tool brought to the front of its tabs, and the tab it covered: that tab comes
    /// back when the tool ends (placing from Components shows Properties, then Components again).
    /// A panel shown without a tool stays.
    restore: Option<(InstanceId, InstanceId)>,
    away: Away,
    /// Whether Messages was in the bottom dock last frame: Log joins it when it arrives there.
    messages_low: Option<bool>,
    /// The Altium-style right-click menu on a panel's title bar or tab: where it was opened and for which panel.
    menu: Option<(egui::Pos2, InstanceId)>,
    menu_id: egui::Id,
    /// The icon button held down on a panel's card header, and one clicked and not yet carried out.
    held: Option<(InstanceId, Header)>,
    clicked: Option<(InstanceId, Header, egui::Rect)>,
    /// Allow Dock per panel: (horizontally, vertically). Missing means both.
    allow: std::collections::HashMap<String, (bool, bool)>,
    /// A floating panel's origin and size before Maximize.
    unmaximized: std::collections::HashMap<String, (Point, Size)>,
}

/// The id of a panel in panels.txt's command column, as the layout knows it.
fn instance(command: &str) -> Option<InstanceId> {
    InstanceId::new(command).ok()
}

fn file() -> Option<std::path::PathBuf> {
    eframe::storage_dir("Coppercraft").map(|d| d.join("layout.json"))
}

fn zone_of(dock: Option<&str>) -> Zone {
    match dock {
        Some("left") => Zone::Left,
        Some("bottom") => Zone::Bottom,
        _ => Zone::Right,
    }
}

/// Whether a panel of panels.txt works in `editor` ("sch" or "pcb").
pub(super) fn panel_works_in(panel: &super::outline::Node, editor: &str) -> bool {
    panel.attr("editors").is_none_or(|e| e.split(',').any(|x| x == editor))
}

/// The registry of every panel in panels.txt.
pub(super) fn registry(panels: &[super::outline::Node]) -> PanelRegistry {
    registry_allowing(panels, &Default::default())
}

/// The zones a panel may be docked in: floating always, the bottom edge when it may dock
/// horizontally, the left and right edges when it may dock vertically.
fn allowed_zones((horizontal, vertical): (bool, bool)) -> std::collections::BTreeSet<Zone> {
    let mut zones: std::collections::BTreeSet<Zone> = [Zone::Floating].into_iter().collect();
    if horizontal {
        zones.insert(Zone::Bottom);
    }
    if vertical {
        zones.insert(Zone::Left);
        zones.insert(Zone::Right);
    }
    zones
}

/// The registry with each panel's Allow Dock choice applied: the host offers drop targets only in
/// the zones a spec allows, so a barred side shows none while that panel is dragged.
fn registry_allowing(panels: &[super::outline::Node], allow: &std::collections::HashMap<String, (bool, bool)>) -> PanelRegistry {
    let mut registry = PanelRegistry::default();
    for p in panels {
        let Some(kind) = p.command.as_deref().and_then(|c| PanelKind::new(c).ok()) else { continue };
        let allowed_zones = allowed_zones(allow.get(&kind.0).copied().unwrap_or((true, true)));
        let default_zone = Some(zone_of(p.attr("dock"))).filter(|z| allowed_zones.contains(z)).unwrap_or(Zone::Floating);
        let spec = PanelSpec {
            title_key: format!("{}.title", kind.0),
            icon: "list".into(),
            allowed_zones,
            default_zone,
            min_size: Size { width: 180.0, height: 120.0 },
            default_size: Size { width: SIDE, height: 260.0 },
            // No limit on height: a docked panel fills its column however tall the window is.
            max_size: Size { width: 1600.0, height: MAX_LOGICAL },
            edge_rule: EdgeRule::None,
            surface: PanelSurface::Translucent,
            features: PanelFeatures { closable: true, collapsible: true, popout: false, tabbable: true, multi_instance: false, ..PanelFeatures::default() },
            // Docked panels fill their column top to bottom, as Altium's do; panels stacked in a
            // column share its height.
            side_height_policy: SideHeightPolicy::Fill,
            fixed_bottom_height: None,
            bottom_always_open: false,
            header_actions: vec![],
            text_heavy: false,
            kind,
        };
        let _ = registry.register(spec);
    }
    registry
}

/// A runtime over `layout` with a controller registered for every panel in panels.txt.
fn build_runtime(panels: &[super::outline::Node], registry: &PanelRegistry, layout: Layout) -> PanelResult<PanelRuntime> {
    let service = LayoutService::new(registry.clone(), layout, HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 })?;
    let environment = RuntimeEnvironment {
        workspace: WorkspaceId::new(WORKSPACE)?,
        document: Some(DocumentId::new("coppercraft.project")?),
        window: HostId::new("coppercraft.window")?,
        viewport: ViewportId::new("coppercraft.viewport")?,
        direction: Direction::Ltr,
        motion: Motion::Reduced,
    };
    let mut runtime = PanelRuntime::new(service, environment)?;
    for p in panels {
        let Some(kind) = p.command.as_deref().and_then(|c| PanelKind::new(c).ok()) else { continue };
        let title = p.label.clone();
        let editors: Option<Vec<String>> = p.attr("editors").map(|e| e.split(',').map(str::to_string).collect());
        runtime.register(
            kind,
            ControllerBinding { ownership: Ownership::Workspace, create: Box::new(move |_, _| Ok(Box::new(Panel { title: title.clone(), editors: editors.clone() }))) },
        )?;
    }
    Ok(runtime)
}

fn section(name: &str) -> SectionId {
    SectionId::new(format!("dock.{name}")).expect("section id")
}

/// How wide a side dock is until the user drags it, and what it was before 0.2.
const SIDE: f32 = 320.0;
const OLD_SIDE: f32 = 280.0;
/// The record of [`SIDE`] in a layout.json: one without it holds the old default.
const SIDE_KEY: &str = "side_dock";

/// Give the side docks still at the old default width the new one. Widths the user set stay.
fn widen(layout: &mut Layout) {
    let new = |w: &mut f32| if *w == OLD_SIDE { *w = SIDE };
    layout.columns.iter_mut().for_each(|c| new(&mut c.width));
    let side = |zone| matches!(zone, Zone::Left | Zone::Right);
    layout.sections.iter_mut().filter(|s| side(s.location.zone())).for_each(|s| new(&mut s.size.width));
    // What a closed panel opens at again.
    for m in layout.instances.iter_mut().map(|i| &mut i.memory).filter(|m| side(m.location.zone())) {
        new(&mut m.size.width);
        m.column_width.iter_mut().for_each(new);
    }
}

/// Where a panel opens for the first time: as a tab of the first section in its default dock,
/// else a new section there.
fn first_destination(layout: &Layout, registry: &PanelRegistry, kind: &PanelKind) -> Destination {
    let zone = registry.get(kind).map(|s| s.default_zone).unwrap_or(Zone::Right);
    if let Some(s) = layout.sections.iter().find(|s| s.location == SectionLocation::Dock { zone }) {
        return Destination::JoinTab { section: s.id.clone(), index: s.tabs.len() };
    }
    // Named after the panel: an emptied dock's section id stays reserved by placement memory.
    let id = section(&format!("{}.{}", zone_name(zone), kind.0.trim_start_matches("view.panel.")));
    Destination::NewSection { section: id, index: 0, location: SectionLocation::Dock { zone }, size: Size { width: SIDE, height: 260.0 } }
}

fn zone_name(zone: Zone) -> &'static str {
    match zone {
        Zone::Left => "left",
        Zone::Bottom => "bottom",
        Zone::Floating => "float",
        _ => "right",
    }
}

/// The default layout: Projects on the left, Components and Properties tabbed on the right,
/// Messages below them.
pub(super) fn default_layout(registry: &PanelRegistry) -> PanelResult<Layout> {
    let mut service = LayoutService::new(registry.clone(), Layout::empty(WorkspaceId::new(WORKSPACE)?), HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 })?;
    let mut mutations = vec![];
    let mut made: Vec<&str> = vec![];
    for (panel, sec) in DEFAULT_OPEN {
        let id = format!("view.panel.{panel}");
        let Ok(kind) = PanelKind::new(id.clone()) else { continue };
        if registry.get(&kind).is_err() {
            continue;
        }
        let destination = if made.contains(&sec) {
            Destination::JoinTab { section: section(sec), index: usize::MAX }
        } else if let Some(above) = sec.strip_suffix(".below") {
            made.push(sec);
            Destination::Relative { section: section(above), placement: RelativePlacement::Below, new_section: section(sec), new_column: None, size: Size { width: SIDE, height: 220.0 } }
        } else {
            made.push(sec);
            let zone = match sec {
                "left" => Zone::Left,
                "bottom" => Zone::Bottom,
                _ => Zone::Right,
            };
            let size = if zone == Zone::Bottom { Size { width: 600.0, height: 200.0 } } else { Size { width: SIDE, height: 400.0 } };
            Destination::NewSection { section: section(sec), index: 0, location: SectionLocation::Dock { zone }, size }
        };
        mutations.push(Mutation::Open { kind, instance: InstanceId::new(id)?, destination: Some(destination) });
    }
    mutations.push(Mutation::Activate { instance: InstanceId::new("view.panel.projects")? });
    mutations.push(Mutation::Activate { instance: InstanceId::new("view.panel.properties")? });
    // JoinTab with usize::MAX appends: resolve it to the section's tab count.
    for m in mutations {
        let m = match m {
            Mutation::Open { kind, instance, destination: Some(Destination::JoinTab { section, index: usize::MAX }) } => {
                let tabs = service.layout().section(&section).map(|s| s.tabs.len()).unwrap_or(0);
                Mutation::Open { kind, instance, destination: Some(Destination::JoinTab { section, index: tabs }) }
            }
            m => m,
        };
        service.dispatch(LayoutAction::Apply { expected_revision: None, mutations: vec![m] })?;
    }
    Ok(service.inspect().layout)
}

/// Panels of the other editor that were open there, and whether each was at the front of its tabs:
/// closed while this editor is in front, they open again with theirs.
type Away = std::collections::BTreeMap<InstanceId, bool>;
/// The key of an [`Away`] panel's record in layout.json.
const AWAY: &str = "opens_with_its_editor";

/// The layout as layout.json holds it.
fn save_bytes(layout: &Layout, away: &Away, registry: &PanelRegistry) -> PanelResult<Vec<u8>> {
    let mut envelope = LayoutEnvelope::new(layout.clone());
    envelope.retained_data = away.iter().map(|(id, front)| (id.clone(), serde_json::json!({ AWAY: front }))).collect();
    envelope.retained_data.insert(InstanceId::new(SIDE_KEY)?, serde_json::json!(SIDE));
    encode(&envelope, registry)
}

/// A saved layout, or the default one if `bytes` is missing or unreadable.
fn load_bytes(bytes: Option<&[u8]>, registry: &PanelRegistry) -> PanelResult<(Layout, Away)> {
    let fallback = default_layout(registry)?;
    let Some(bytes) = bytes else { return Ok((fallback, Away::new())) };
    let mut envelope = decode(bytes, registry, &fallback)?.envelope;
    if envelope.retained_data.keys().all(|k| k.0 != SIDE_KEY) {
        widen(&mut envelope.layout);
    }
    let away = envelope.retained_data.into_iter().filter_map(|(id, v)| Some((id, v.get(AWAY)?.as_bool()?))).collect();
    Ok((envelope.layout, away))
}

impl Docking {
    pub(super) fn new(panels: &[super::outline::Node]) -> PanelResult<Self> {
        let registry = registry(panels);
        let automated = cfg!(test) || recovery::automated() || std::env::vars_os().any(|(k, _)| { let k = k.to_string_lossy(); k.starts_with("COPPERCRAFT_") && k != "COPPERCRAFT_TIMING" });
        let saved = if automated { None } else { file().and_then(|f| std::fs::read(f).ok()) };
        let (layout, away) = load_bytes(saved.as_deref(), &registry).or_else(|_| load_bytes(None, &registry))?;
        let runtime = build_runtime(panels, &registry, layout)?;
        // As SolidCraft's own panels: cards that let the canvas show through their edges.
        // The tab row is the only header and there is no footer: without these zeros the host keeps
        // an empty band above and below every panel's body.
        let mut options = HostOptions { content_header_height: 0.0, ..Default::default() };
        options.metrics.footer_height = 0.0;
        options.geometry.default_opaque = false;
        // Tabs keep their whole title: a tab narrower than its title would be cut to "Mess…", so
        // the tabs that do not fit go into the strip's overflow menu instead (the host's limit).
        options.metrics.tab_min_width = 256.0;
        let mut host = WorkspacePanelHost::new(options)?;
        host.set_float_on_empty_drop(true);
        let saved_revision = runtime.layout().inspect().revision;
        Ok(Self { runtime, host, native: InAppNativeAdapter, store: DirectLayoutStore, registry, nodes: panels.to_vec(), save: !automated, saved_revision, script: Script::default(), wheel_started_on_panel: false, trackpad_gesture: false, dark: solidcraft_theme::is_dark(), restore: None, away, messages_low: None, menu: None, menu_id: egui::Id::unique("panel-menu"), held: None, clicked: None, allow: Default::default(), unmaximized: Default::default() })
    }

    fn apply(&mut self, models: &Models, mutations: Vec<Mutation>) -> PanelResult<LayoutReply> {
        let (mut commands, mut local) = (NoCommands, NoLocal);
        let mut services = ContentServices { models, commands: &mut commands, local: &mut local };
        let reply = self.runtime.dispatch(LayoutAction::Apply { expected_revision: None, mutations }, &mut self.native, &mut services);
        self.host.invalidate_geometry();
        reply
    }

    /// Open panels by id, in no particular order.
    pub(super) fn open(&self) -> Vec<String> {
        let layout = self.runtime.layout().layout();
        layout.instances.iter().filter(|i| i.requested_open).map(|i| i.id.0.clone()).collect()
    }

    /// The panels on screen: in front, or a tab that shows. A tab that does not fit is only in its
    /// group's overflow menu, so it is not one of them.
    fn on_screen(&self) -> Vec<String> {
        let Some(frame) = self.host.frame() else { return self.open() };
        let mut ids: Vec<String> = frame.layout.sections.iter().flat_map(|s| s.tabs.iter().map(|t| &t.instance).chain([&s.instance])).map(|i| i.0.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Whether `panel` works on the document in front (the `editors` of panels.txt).
    fn works_in(&self, models: &Models, panel: &str) -> bool {
        self.nodes.iter().find(|n| n.command.as_deref() == Some(panel)).is_none_or(|n| panel_works_in(n, models.0))
    }

    /// Close the open panels that do not work on the document in front, and open again those that
    /// were closed so and do.
    fn follow_editor(&mut self, models: &Models) -> Result<(), String> {
        let leave: Vec<InstanceId> = self.open().iter().filter(|p| !self.works_in(models, p)).filter_map(|p| instance(p)).collect();
        // All the fronts first: closing one brings the next tab forward.
        let leave: Vec<(InstanceId, bool)> = leave.into_iter().map(|id| (id.clone(), self.front_of(&id).as_ref() == Some(&id))).collect();
        for (id, front) in leave {
            self.apply(models, vec![Mutation::Close { instance: id.clone() }]).map_err(|e| e.to_string())?;
            self.away.insert(id, front);
        }
        let back: Vec<InstanceId> = self.away.keys().filter(|id| self.works_in(models, &id.0)).cloned().collect();
        for id in back {
            let front = self.away.remove(&id).unwrap_or(true);
            let fronts: Vec<InstanceId> = self.fronts_of_all();
            self.open_panel(models, &id.0)?;
            if !front {
                let covered = self.runtime.layout().layout().containing(&id).ok().and_then(|s| fronts.iter().find(|f| s.tabs.contains(f)).cloned());
                if let Some(instance) = covered {
                    self.apply(models, vec![Mutation::Activate { instance }]).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }

    /// The panel at the front of every group.
    pub(super) fn fronts_of_all(&self) -> Vec<InstanceId> {
        self.runtime.layout().layout().sections.iter().filter_map(|s| self.front_of(s.tabs.first()?)).collect()
    }

    /// The panel at the front of the tabs that hold `panel`.
    fn front_of(&self, panel: &InstanceId) -> Option<InstanceId> {
        let service = self.runtime.layout();
        let s = service.layout().sections.iter().find(|s| s.tabs.contains(panel))?;
        let availability: AvailabilityMap = s.tabs.iter().map(|i| (i.clone(), service.availability(i))).collect();
        presented_tab(s, &availability).cloned()
    }

    /// The panel at the front of the first section of each dock (left, right, bottom).
    fn fronts(&self) -> [Option<String>; 3] {
        let service = self.runtime.layout();
        let front = |zone| {
            service.layout().sections.iter().filter(|s| s.location == SectionLocation::Dock { zone }).find_map(|s| {
                let availability: AvailabilityMap = s.tabs.iter().map(|i| (i.clone(), service.availability(i))).collect();
                presented_tab(s, &availability).map(|i| i.0.clone())
            })
        };
        [front(Zone::Left), front(Zone::Right), front(Zone::Bottom)]
    }

    fn handle(&mut self, models: &Models, request: Request) -> Result<(), String> {
        let err = |e: PanelError| e.to_string();
        match request {
            Request::Toggle(panel) | Request::Show(panel) if !self.works_in(models, &panel) => {
                let name = self.nodes.iter().find(|n| n.command.as_deref() == Some(panel.as_str())).map_or(panel.as_str(), |n| n.label.as_str());
                let other = if models.0 == "sch" { "board" } else { "schematic sheet" };
                self.away.insert(instance(&panel).ok_or("bad panel id")?, true);
                self.saved_revision = u64::MAX;
                return Err(format!("{name} works on a {other}: it opens when one is in front"));
            }
            Request::Reset => {
                self.away.clear();
                let layout = default_layout(&self.registry).map_err(err)?;
                let (mut commands, mut local) = (NoCommands, NoLocal);
                let mut services = ContentServices { models, commands: &mut commands, local: &mut local };
                self.runtime.dispatch(LayoutAction::Replace { expected_revision: None, layout }, &mut self.native, &mut services).map_err(err)?;
                self.host.invalidate_context();
            }
            Request::Toggle(panel) => {
                let id = instance(&panel).ok_or("bad panel id")?;
                // A panel behind another tab looks closed, so choosing it brings it forward.
                if !self.runtime.layout().layout().instance(&id).is_ok_and(|i| i.requested_open) {
                    self.open_panel(models, &panel)?;
                } else if self.front_of(&id).is_some_and(|f| f != id) {
                    self.apply(models, vec![Mutation::Activate { instance: id }]).map_err(err)?;
                } else {
                    self.apply(models, vec![Mutation::Close { instance: id }]).map_err(err)?;
                }
            }
            Request::Show(panel) => {
                let id = instance(&panel).ok_or("bad panel id")?;
                if !self.runtime.layout().layout().instance(&id).is_ok_and(|i| i.requested_open) {
                    self.open_panel(models, &panel)?;
                } else {
                    if let Some(covered) = self.front_of(&id).filter(|f| *f != id) {
                        self.restore = Some((id.clone(), covered));
                    }
                    self.apply(models, vec![Mutation::Activate { instance: id }]).map_err(err)?;
                }
            }
            Request::Restore => {
                if let Some((shown, covered)) = self.restore.take() {
                    // Only while the panel the tool showed is still in front: not after a tab click.
                    if self.front_of(&shown).as_ref() == Some(&shown) && self.front_of(&covered).is_some() {
                        self.apply(models, vec![Mutation::Activate { instance: covered }]).map_err(err)?;
                    }
                }
            }
            Request::Drag { panel, target, hold } => self.script_drag(&panel, &target, hold)?
        }
        Ok(())
    }

    fn open_panel(&mut self, models: &Models, panel: &str) -> Result<(), String> {
        let err = |e: PanelError| e.to_string();
        let id = instance(panel).ok_or("bad panel id")?;
        let kind = PanelKind::new(panel).map_err(err)?;
        let layout = self.runtime.layout().layout();
        // A panel closed before goes back where it was; a new one to its default dock.
        let destination = if layout.instance(&id).is_ok() { None } else { Some(first_destination(layout, &self.registry, &kind)) };
        self.apply(models, vec![Mutation::Open { kind, instance: id.clone(), destination }]).map_err(err)?;
        self.apply(models, vec![Mutation::Activate { instance: id }]).map_err(err)?;
        Ok(())
    }

    /// Messages has just been docked at the bottom: open Log as its second tab, unless it is open.
    fn pair_log(&mut self, models: &Models) -> PanelResult<()> {
        let [messages, log] = ["view.panel.messages", "view.panel.log"].map(|p| instance(p).expect("a panel id"));
        let layout = self.runtime.layout().layout();
        let open = |id: &InstanceId| layout.instance(id).is_ok_and(|i| i.requested_open);
        let low = layout.containing(&messages).ok().filter(|s| open(&messages) && s.location == SectionLocation::Dock { zone: Zone::Bottom }).map(|s| (s.id.clone(), s.tabs.len()));
        let was = self.messages_low.replace(low.is_some());
        let (Some((section, index)), Some(false)) = (low, was) else { return Ok(()) };
        if open(&log) {
            return Ok(());
        }
        let join = Destination::JoinTab { section, index };
        let step = if layout.instance(&log).is_ok() { Mutation::Move { instance: log.clone(), destination: join } } else { Mutation::Open { kind: PanelKind::new("view.panel.log")?, instance: log.clone(), destination: Some(join) } };
        self.apply(models, vec![step])?;
        if !self.runtime.layout().layout().instance(&log).is_ok_and(|i| i.requested_open) {
            self.apply(models, vec![Mutation::Open { kind: PanelKind::new("view.panel.log")?, instance: log, destination: None }])?;
        }
        self.apply(models, vec![Mutation::Activate { instance: messages }]).map(|_| ())
    }

    /// Queue the pointer events that drag `panel` by its header to `target`.
    fn script_drag(&mut self, panel: &str, target: &str, hold: bool) -> Result<(), String> {
        let frame = self.host.frame().ok_or("panels not drawn yet")?;
        let id = instance(&format!("view.panel.{panel}")).ok_or("bad panel id")?;
        let centre = |t: &HostPointerTarget| frame.controls.iter().find(|c| c.target == HostControlTarget::Pointer(t.clone())).map(|c| egui_rect(c.bounds).center());
        let start = centre(&HostPointerTarget::Tab { instance: id.clone() }).or_else(|| centre(&HostPointerTarget::Header { instance: id.clone() })).ok_or(format!("{panel} has no header on screen"))?;
        let cap = egui_rect(frame.layout.capacity);
        let end = match target {
            "left" => egui::pos2(cap.left() + 6.0, cap.center().y),
            "right" => egui::pos2(cap.right() - 6.0, cap.center().y),
            "bottom" => egui::pos2(cap.center().x, cap.bottom() - 6.0),
            "float" => frame.layout.viewport.map(|v| egui_rect(v).center()).unwrap_or(cap.center()),
            // `<panel>` joins its tabs; `<panel>.above` / `.below` splits its column at that edge.
            other => {
                let (name, edge) = other.split_once('.').unwrap_or((other, ""));
                let other = instance(&format!("view.panel.{name}")).ok_or("bad target")?;
                let s = frame.layout.sections.iter().find(|s| s.instance == other || s.tabs.iter().any(|t| t.instance == other)).ok_or(format!("{target} is not on screen"))?;
                let outer = egui_rect(s.outer);
                match edge {
                    // The middle of each split band (the top 56 points, the bottom third), clear
                    // of the window-edge targets a point at the very edge would hit.
                    "above" => egui::pos2(outer.center().x, outer.top() + 56.0_f32.min(outer.height() * 0.25) / 2.0),
                    "below" => egui::pos2(outer.center().x, outer.bottom() - outer.height() / 6.0),
                    _ => egui_rect(s.tab_strip.unwrap_or(s.header)).center(),
                }
            }
        };
        use egui::{Event, Modifiers, PointerButton};
        let q = &mut self.script.events;
        q.push_back(vec![Event::PointerMoved(start)]);
        q.push_back(vec![Event::PointerButton { pos: start, pressed: true, button: PointerButton::Primary, modifiers: Modifiers::NONE }]);
        for i in 1..=12 {
            q.push_back(vec![Event::PointerMoved(start + (end - start) * (i as f32 / 12.0))]);
        }
        q.push_back(vec![]);
        q.push_back(vec![]);
        if !hold {
            q.push_back(vec![Event::PointerButton { pos: end, pressed: false, button: PointerButton::Primary, modifiers: Modifiers::NONE }]);
            q.push_back(vec![]);
            q.push_back(vec![]);
        }
        Ok(())
    }

    /// Feed the next scripted pointer events into this frame's input.
    pub(super) fn raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(events) = self.script.events.pop_front() {
            raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::PointerGone));
            raw.events.extend(events);
            // A headless shot window never has focus, and the host ignores input without it.
            raw.focused = true;
        }
    }

    /// A right-click on a panel's title bar or on one of its tabs is ours: take it out of the input
    /// (the host would open its own menu) and remember where and on which panel.
    pub(super) fn intercept_menu(&mut self, raw: &mut egui::RawInput) {
        let Some(frame) = self.host.frame() else { return };
        let hit = |p: egui::Pos2| {
            frame.layout.sections.iter().filter(|s| !s.peek).find(|s| egui_rect(s.header).contains(p)).map(|s| {
                s.tabs.iter().find(|t| egui_rect(t.bounds).contains(p)).map_or_else(|| s.instance.clone(), |t| t.instance.clone())
            })
        };
        // The host draws the panel headers and gives us no ui for them, so we cannot use
        // `ui.interact` on a header button here; its press and release are tracked on the raw
        // pointer events instead. (A header hook in the ui-kit would replace this.)
        let buttons = self.header_button_rects();
        let over = |p: egui::Pos2| buttons.iter().find(|(_, _, r)| r.contains(p)).map(|(i, k, r)| (i.clone(), *k, *r));
        let (mut held, mut clicked) = (self.held.clone(), None);
        let mut opened = None;
        raw.events.retain(|e| match e {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } => match over(*pos) {
                Some((i, k, _)) if *pressed => {
                    held = Some((i, k));
                    false
                }
                Some((i, k, r)) if held.as_ref() == Some(&(i.clone(), k)) => {
                    held = None;
                    clicked = Some((i, k, r));
                    false
                }
                _ => {
                    if !*pressed {
                        held = None;
                    }
                    true
                }
            },
            _ => true,
        });
        self.held = held;
        if clicked.is_some() {
            self.clicked = clicked;
        }
        raw.events.retain(|e| match e {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, .. } => match hit(*pos) {
                Some(i) => {
                    if *pressed {
                        opened = Some((*pos, i));
                    }
                    false
                }
                None => true,
            },
            _ => true,
        });
        if opened.is_some() {
            self.menu = opened;
        }
    }

    /// Where the card header buttons are: right-aligned on each presented section's header.
    fn header_button_rects(&self) -> Vec<(InstanceId, Header, egui::Rect)> {
        let Some(frame) = self.host.frame() else { return vec![] };
        let mut out = vec![];
        for s in frame.layout.sections.iter().filter(|s| !s.peek) {
            let h = egui_rect(s.header);
            if h.width() < 160.0 {
                continue;
            }
            let size = egui::vec2(HEADER_BUTTON, HEADER_BUTTON);
            let close = egui::Rect::from_center_size(egui::pos2(h.right() - 4.0 - HEADER_BUTTON / 2.0, h.center().y), size);
            out.push((s.instance.clone(), Header::Close, close));
            out.push((s.instance.clone(), Header::Menu, close.translate(egui::vec2(-HEADER_BUTTON - 2.0, 0.0))));
        }
        out
    }

    /// Paints the header buttons and carries out a click on one: the menu button opens the panel menu below it, the close button closes the panel.
    fn header_buttons(&mut self, ctx: &egui::Context, models: &Models) -> Option<String> {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, self.menu_id.with("header")));
        let hover = ctx.pointer_hover_pos();
        let ink = ctx.global_style().visuals.text_color();
        for (_, kind, r) in self.header_button_rects() {
            if hover.is_some_and(|p| r.contains(p)) {
                painter.rect_filled(r, 4.0, ink.gamma_multiply(0.18));
            }
            let name = if kind == Header::Menu { "panel-menu" } else { "panel-close" };
            super::icons::paint(&painter, r.shrink(3.0), name, ink.gamma_multiply(0.8));
        }
        let (panel, kind, rect) = self.clicked.take()?;
        match kind {
            Header::Menu => {
                self.menu = Some((rect.left_bottom(), panel));
                None
            }
            Header::Close => self.apply(models, vec![Mutation::Close { instance: panel }]).err().map(|e| format!("panels: {e}")),
        }
    }

    pub(super) fn scripted(&self) -> bool {
        !self.script.events.is_empty()
    }

    /// A side column always reaches the bottom of its dock. Heights the user set (a dragged splitter
    /// or card edge, maybe in a smaller window) can add up to less than that, so the largest open
    /// card of such a column gives up its set height and takes the rest. True if the layout changed.
    fn fill_side_columns(&mut self, models: &Models) -> PanelResult<bool> {
        let Some(frame) = self.host.frame().filter(|_| !self.host.interaction().is_captured()) else { return Ok(false) };
        let (layout, shown) = (self.runtime.layout().layout(), &frame.layout);
        let gap = shown.metrics.gap;
        let bottom = shown.sections.iter().filter(|s| s.zone == Zone::Bottom).map(|s| s.outer.size.height + gap).fold(0.0, f32::max);
        let room = shown.capacity.size.height - bottom;
        let mut resets = vec![];
        for column in &layout.columns {
            let cards: Vec<_> = layout.sections.iter().filter(|s| s.column.as_ref() == Some(&column.id)).filter_map(|s| Some((s, shown.sections.iter().find(|h| h.section == s.id && !h.peek)?))).collect();
            let used: f32 = cards.iter().map(|(_, h)| h.outer.size.height + gap).sum::<f32>() - gap;
            if used < room - 1.0 {
                let largest = cards.iter().map(|(s, _)| s).filter(|s| !s.collapsed && s.preferred_extent.is_some()).max_by(|a, b| a.weight.total_cmp(&b.weight));
                resets.extend(largest.map(|s| Mutation::ResetSideHeight { section: s.id.clone() }));
            }
        }
        let changed = !resets.is_empty();
        if changed {
            self.apply(models, resets)?;
        }
        Ok(changed)
    }

    fn save_if_changed(&mut self) {
        let state = self.runtime.layout().inspect();
        if !self.save || state.revision == self.saved_revision || self.host.interaction().is_captured() {
            return;
        }
        self.saved_revision = state.revision;
        if let (Some(f), Ok(bytes)) = (file(), save_bytes(&state.layout, &self.away, &self.registry)) {
            let _ = std::fs::create_dir_all(f.parent().unwrap_or(std::path::Path::new("."))).and_then(|_| std::fs::write(&f, bytes));
        }
    }
}

impl Shell {
    /// View > Panels: turn a panel on or off.
    pub(super) fn dock_toggle(&mut self, panel: &str) {
        self.dock_requests.push(Request::Toggle(panel.to_string()));
    }

    /// Open a panel if it is closed and bring it to the front of its tabs.
    pub(super) fn dock_show(&mut self, panel: &str) {
        self.dock_requests.push(Request::Show(panel.to_string()));
    }

    pub(super) fn dock_reset(&mut self) {
        self.dock_requests.push(Request::Reset);
    }

    /// The dev click `dock:<panel>:<target>` or `hold:<panel>:<target>`.
    pub(super) fn dock_dev(&mut self, click: &str) -> bool {
        let (hold, rest) = match click.split_once(':') {
            Some(("dock", r)) => (false, r),
            Some(("hold", r)) if !r.contains('>') => (true, r),
            _ => return false,
        };
        let Some((panel, target)) = rest.split_once(':') else { return false };
        self.dock_requests.push(Request::Drag { panel: panel.trim().to_string(), target: target.trim().to_string(), hold });
        true
    }

    /// Scripted pointer events for a dev drag.
    pub(super) fn dock_raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(d) = self.docking.as_mut() {
            d.raw_input(raw);
        }
    }

    /// After the dev clicks are in the input: take right-clicks on panel title bars and tabs.
    pub(super) fn dock_intercept(&mut self, raw: &mut egui::RawInput) {
        if let Some(d) = self.docking.as_mut() {
            d.intercept_menu(raw);
        }
    }

    /// The body of one panel.
    pub(super) fn panel_content(&mut self, ui: &mut egui::Ui, id: &str) {
        match id {
            "view.panel.properties" => self.properties(ui),
            "view.panel.messages" => self.messages_panel(ui),
            "view.panel.agents" => self.agents_panel(ui),
            "view.panel.log" => self.log_panel(ui),
            "view.panel.components" => self.pn_components(ui),
            "view.panel.manufacturer_part_search" => self.pn_supplier(ui),
            other => {
                let label = self.ui.panels.iter().find(|p| p.command.as_deref() == Some(other)).map(|p| p.label.clone()).unwrap_or_default();
                self.panel_body(ui, other, &label);
            }
        }
        self.soon_fields(ui, id);
    }

    /// Draw the documents over the whole window (`documents`), then the panel cards over them.
    /// [`uncovered`] then gives the part of the documents no panel covers.
    pub(super) fn docks(&mut self, ui: &mut egui::Ui, documents: impl FnOnce(&mut Shell, &mut egui::Ui, egui::Rect, bool)) {
        let capacity = ui.available_rect_before_wrap();
        let mut d = match self.docking.take() {
            Some(d) => d,
            None => match Docking::new(&self.ui.panels) {
                Ok(d) => {
                    // The bold and medium families the panel tabs and titles are set in.
                    solidcraft_ui_kit::type_face::install_weight_families(ui.ctx());
                    Box::new(d)
                }
                Err(e) => {
                    self.messages.push(format!("panels: {e}"));
                    FREE.set(Some(capacity));
                    return documents(self, ui, capacity, false);
                }
            },
        };
        let models = Models(if self.kind() == DocKind::Schematic { "sch" } else { "pcb" });
        // A live theme switch: restyle the cards and tabs in the new palette.
        if d.dark != solidcraft_theme::is_dark() {
            d.dark = solidcraft_theme::is_dark();
            d.host.invalidate_context();
        }
        let idle = self.tool == super::tools::Tool::Select;
        if idle && d.restore.is_some() {
            self.dock_requests.push(Request::Restore);
        }
        for r in std::mem::take(&mut self.dock_requests) {
            if let Err(e) = d.handle(&models, r) {
                self.messages.push(format!("panels: {e}"));
            }
        }
        if let Err(e) = d.follow_editor(&models) {
            self.messages.push(format!("panels: {e}"));
        }
        if let Err(e) = d.pair_log(&models) {
            self.messages.push(format!("panels: {e}"));
        }
        if idle {
            // Shown by a selection, say: the next tool to end did not cover anything here.
            d.restore = None;
        }
        // Size the bottom dock to the panel that came to its front (BOM lines, messages).
        self.dock_tab = d.fronts();
        if let Some(h) = self.pn_bottom_size() {
            let front = self.dock_tab[2].clone().and_then(|p| instance(&p));
            if let Some(s) = front.and_then(|i| d.runtime.layout().layout().containing(&i).ok().map(|s| s.id.clone())) {
                let _ = d.apply(&models, vec![Mutation::SetBottomHeight { section: s, height: h }]);
            }
        }
        let (mut commands, mut local) = (NoCommands, NoLocal);
        let viewport = capacity;
        let mut documents = Some(documents);
        // SolidCraft draws panel tabs in its application bar's colours, which are light on dark
        // in both themes; on light cards give them the cards' own ink.
        let mut body = Tokens::get();
        if !solidcraft_theme::is_dark() {
            (body.app_bar_text, body.app_bar_tab_active, body.app_bar_hover) = (body.text, body.accent_soft, body.hover);
        }
        let _headers = scoped_panel_tokens(header_tokens(body));
        let result = (|| -> PanelResult<()> {
            let mut services = ContentServices { models: &models, commands: &mut commands, local: &mut local };
            let _ = d.runtime.update(&mut services);
            d.host.note_egui_context(ui.ctx(), true);
            // Cards keep a gap from the window edges and each other, as SolidCraft's do.
            let gap = solidcraft_ui_kit::Container::new(ui.ctx(), solidcraft_ui_kit::Surface::Panel).gap();
            let room = capacity.shrink(gap.min(capacity.width().min(capacity.height()) / 4.0));
            // Lay out again, from new measurements, if a side column had to be made to fill its height.
            for pass in 0..2 {
                d.host.capture_metrics(&d.runtime, &models)?;
                d.host.capture_reservations(&d.runtime, &d.store)?;
                d.host.set_gap(gap)?;
                d.host.set_wide_grab(true);
                d.host.prepare_in_domain(&d.runtime, logical_rect(capacity), logical_rect(room), &[])?;
                if pass > 0 || !d.fill_side_columns(&models)? {
                    break;
                }
            }
            // Until the open panels have been laid out there is nothing to fit around yet.
            let laid_out = d.host.frame().filter(|f| !f.layout.sections.is_empty() || d.open().is_empty());
            FREE.set(laid_out.map(|f| free_area(capacity, f.layout.sections.iter().map(|s| egui_rect(s.outer)))));
            if let Some(f) = documents.take() {
                // Panel content receives the wheel input after the documents have been drawn.
                let (pointer, new_scroll) = ui.input(|i| {
                    use egui::{MouseWheelSource::{Trackpad, Unknown, Wheel}, TouchPhase::{Cancel, End, Move, Start}};
                    let mut starts = false;
                    for event in &i.events {
                        let egui::Event::MouseWheel { phase, source, .. } = *event else { continue };
                        match (source, phase) {
                            (Trackpad, Start) => { d.trackpad_gesture = true; starts = true; }
                            (Trackpad, End | Cancel) => d.trackpad_gesture = false,
                            (Wheel | Unknown, Start | Move) => { d.trackpad_gesture = false; starts = true; }
                            // Some precise scroll devices report moves without a gesture start.
                            (Trackpad, Move) if !d.trackpad_gesture => starts = true,
                            _ => {}
                        }
                    }
                    (i.pointer.hover_pos(), starts)
                });
                let over_panel = pointer.is_some_and(|p| {
                    laid_out.is_some_and(|frame| frame.layout.sections.iter().any(|s| egui_rect(s.outer).contains(p)))
                });
                if new_scroll {
                    d.wheel_started_on_panel = over_panel;
                }
                // egui can keep delivering smooth wheel delta after the pointer leaves a panel.
                let _own = scoped_panel_tokens(body);
                f(self, ui, viewport, over_panel || d.wheel_started_on_panel);
            }
            let Docking { runtime, host, native, store, .. } = &mut *d;
            let mut content = Bodies(self, body);
            host.show_deferred_with_content(ui, runtime, native, &mut services, &mut content)?;
            host.finish(ui, runtime, native, &mut services, store)
        })();
        if let Some(f) = documents.take() {
            f(self, ui, viewport, false);
        }
        if let Err(e) = result {
            log_once(&mut self.messages, format!("panels: {e}"));
        }
        if let Some(e) = d.header_buttons(ui.ctx(), &models) {
            log_once(&mut self.messages, e);
        }
        let titles: Vec<(String, String)> = self.ui.panels.iter().filter_map(|p| Some((p.command.clone()?, p.label.clone()))).collect();
        if let Some(e) = d.show_menu(ui.ctx(), &models, &|i: &InstanceId| titles.iter().find(|(c, _)| *c == i.0).map_or_else(|| i.0.clone(), |t| t.1.clone())) {
            log_once(&mut self.messages, e);
        }
        self.dev.held = d.scripted();
        if d.scripted() {
            ui.ctx().request_repaint();
            // Hold a screenshot run's count until the scripted drag is done.
            self.dev.frame = self.dev.frame.min(8);
        }
        let shown = d.on_screen();
        if shown != self.open_panels {
            self.open_panels = shown;
            self.invalidate_native_menu();
        }
        let was = std::mem::replace(&mut self.dock_tab, d.fronts());
        // Only a click on its tab brings Components forward while drawing: that opens it to search.
        let search = Some("view.panel.components");
        if ui.input(|i| i.pointer.any_click()) && self.dock_tab.iter().zip(&was).any(|(now, was)| now.as_deref() == search && now != was) {
            self.opts.search_focus = true;
        }
        d.save_if_changed();
        self.docking = Some(d);
    }
}

#[cfg(test)]
impl Shell {
    pub(super) fn panel_state(&self) -> (serde_json::Value, Vec<String>, Vec<String>) {
        let d = self.docking.as_ref().unwrap();
        (serde_json::to_value(d.runtime.layout().layout()).unwrap(), d.fronts_of_all().into_iter().map(|i| i.0).collect(), self.open_panels.clone())
    }
}
#[cfg(test)]
impl Docking {
    pub(super) fn float_for_test(&mut self, panel: &str) {
        let id = instance(panel).unwrap();
        let m = self.float_move(&id, egui::pos2(600.0, 200.0));
        self.apply(&Models("pcb"), vec![m]).unwrap();
    }
}

/// What a row of the panel menu asks for.
enum Pick {
    Allow(bool, bool),
    Float,
    Group(SectionId),
    Maximize,
    Restore,
    Close,
}

fn is_dock_zone(zone: Zone, horizontal: bool) -> bool {
    if horizontal { zone == Zone::Bottom } else { matches!(zone, Zone::Left | Zone::Right) }
}

impl Docking {
    /// Where a panel goes when docked to `zone`: a tab of the section already there, else a section of its own.
    fn dock_destination(&self, zone: Zone, panel: &InstanceId) -> Destination {
        let layout = self.runtime.layout().layout();
        match layout.sections.iter().find(|s| s.location == SectionLocation::Dock { zone } && !s.tabs.contains(panel)) {
            Some(s) => Destination::JoinTab { section: s.id.clone(), index: s.tabs.len() },
            None => Destination::NewSection { section: section(&format!("{}.{}", zone_name(zone), panel.0.trim_start_matches("view.panel."))), index: 0, location: SectionLocation::Dock { zone }, size: Size { width: SIDE, height: 260.0 } },
        }
    }

    /// Draw the panel menu if one is open, and apply what was picked. `title` names a panel for Group With.
    fn show_menu(&mut self, ctx: &egui::Context, models: &Models, title: &dyn Fn(&InstanceId) -> String) -> Option<String> {
        let (at, panel) = self.menu.clone()?;
        let Ok(section_now) = self.runtime.layout().layout().containing(&panel).cloned() else {
            self.menu = None;
            return None;
        };
        let (h, v) = self.allow.get(&panel.0).copied().unwrap_or((true, true));
        let floating = section_now.location.zone() == Zone::Floating;
        let others: Vec<(SectionId, String)> = self.runtime.layout().layout().sections.iter().filter(|s| s.id != section_now.id).map(|s| (s.id.clone(), title(&s.active))).collect();
        let maximized = self.unmaximized.contains_key(&panel.0);
        let mut pick = None;
        let area = egui::Area::new(self.menu_id).order(egui::Order::Foreground).fixed_pos(egui::pos2(at.x.min(ctx.content_rect().right() - 200.0), at.y.min(ctx.content_rect().bottom() - 160.0))).show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(170.0);
                ui.menu_button("Allow Dock", |ui| {
                    let (mut nh, mut nv) = (h, v);
                    ui.checkbox(&mut nh, "Horizontally").on_hover_text("May dock to the bottom edge");
                    ui.checkbox(&mut nv, "Vertically").on_hover_text("May dock to the left and right edges");
                    if (nh, nv) != (h, v) {
                        pick = Some(Pick::Allow(nh, nv));
                        ui.close();
                    }
                });
                ui.add_enabled_ui(!others.is_empty(), |ui| {
                    ui.menu_button("Group With", |ui| {
                        for (id, name) in &others {
                            if ui.button(name).clicked() {
                                pick = Some(Pick::Group(id.clone()));
                                ui.close();
                            }
                        }
                    });
                });
                if !floating && ui.button("Float").clicked() {
                    pick = Some(Pick::Float);
                }
                if floating && ui.button(if maximized { "Restore" } else { "Maximize" }).clicked() {
                    pick = Some(if maximized { Pick::Restore } else { Pick::Maximize });
                }
                ui.separator();
                if ui.button("Close").clicked() {
                    pick = Some(Pick::Close);
                }
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || pick.is_some() {
            self.menu = None;
        }
        let pick = pick?;
        if let Pick::Allow(nh, nv) = pick {
            return self.set_allow(models, &panel, at, nh, nv).err().map(|e| format!("panels: {e}"));
        }
        let mutations = match pick {
            Pick::Allow(..) => vec![],
            Pick::Float => vec![self.float_move(&panel, at)],
            Pick::Group(id) => {
                let index = self.runtime.layout().layout().sections.iter().find(|s| s.id == id).map_or(0, |s| s.tabs.len());
                vec![Mutation::Move { instance: panel.clone(), destination: Destination::JoinTab { section: id, index } }]
            }
            Pick::Maximize => {
                let cap = self.host.frame().map(|f| egui_rect(f.layout.capacity));
                match (cap, &section_now.location) {
                    (Some(cap), SectionLocation::Floating { origin }) => {
                        self.unmaximized.insert(panel.0.clone(), (*origin, section_now.size));
                        vec![Mutation::SetFloatingRect { section: section_now.id.clone(), origin: Point { x: cap.min.x + 8.0, y: cap.min.y + 8.0 }, size: Size { width: cap.width() - 16.0, height: cap.height() - 16.0 } }]
                    }
                    _ => vec![],
                }
            }
            Pick::Restore => match self.unmaximized.remove(&panel.0) {
                Some((origin, size)) => vec![Mutation::SetFloatingRect { section: section_now.id.clone(), origin, size }],
                None => vec![],
            },
            Pick::Close => vec![Mutation::Close { instance: panel.clone() }],
        };
        if mutations.is_empty() {
            return None;
        }
        self.apply(models, mutations).err().map(|e| format!("panels: {e}"))
    }

    /// Allow Dock for `panel`: a panel in a dock it is no longer allowed in moves to one it is
    /// (else floats), then the registry is rebuilt so the host offers no drop target on a barred
    /// side while it is dragged.
    pub(super) fn set_allow(&mut self, models: &Models, panel: &InstanceId, at: egui::Pos2, nh: bool, nv: bool) -> PanelResult<()> {
        let zone = self.runtime.layout().layout().containing(panel)?.location.zone();
        let barred = (!nh && is_dock_zone(zone, true)) || (!nv && is_dock_zone(zone, false));
        if barred {
            let mutation = if nv {
                Mutation::Move { instance: panel.clone(), destination: self.dock_destination(Zone::Right, panel) }
            } else if nh {
                Mutation::Move { instance: panel.clone(), destination: self.dock_destination(Zone::Bottom, panel) }
            } else {
                self.float_move(panel, at)
            };
            self.apply(models, vec![mutation])?;
        }
        let before = self.allow.insert(panel.0.clone(), (nh, nv));
        let registry = registry_allowing(&self.nodes, &self.allow);
        let layout = self.runtime.layout().layout().clone();
        match build_runtime(&self.nodes, &registry, layout) {
            Ok(runtime) => {
                self.saved_revision = u64::MAX;
                self.runtime = runtime;
                self.registry = registry;
                self.host.invalidate_geometry();
                Ok(())
            }
            Err(e) => {
                match before {
                    Some(b) => self.allow.insert(panel.0.clone(), b),
                    None => self.allow.remove(&panel.0),
                };
                Err(e)
            }
        }
    }

    fn float_move(&self, panel: &InstanceId, at: egui::Pos2) -> Mutation {
        let id = section(&format!("float.{}", panel.0.trim_start_matches("view.panel.")));
        Mutation::Move { instance: panel.clone(), destination: Destination::NewSection { section: id, index: 0, location: SectionLocation::Floating { origin: Point { x: at.x, y: at.y } }, size: Size { width: SIDE, height: 360.0 } } }
    }
}

fn log_once(messages: &mut super::msgs::Msgs, m: String) {
    if messages.last() != Some(&m) {
        messages.push(m);
    }
}

thread_local!(static FREE: std::cell::Cell<Option<egui::Rect>> = const { std::cell::Cell::new(None) });

/// The part of the document area that no docked or floating panel covers, as laid out this
/// frame (None before the panels are first laid out). Fit to document uses it, so a fitted
/// sheet is never under a panel.
pub(super) fn uncovered() -> Option<egui::Rect> {
    FREE.get()
}

/// Where a bar floating over `canvas` goes: the part of it no panel covers, or all of it when
/// the panels leave next to nothing.
pub(super) fn bar_area(canvas: egui::Rect) -> egui::Rect {
    uncovered().map(|f| f.intersect(canvas)).filter(|f| f.width() > 60.0 && f.height() > 60.0).unwrap_or(canvas)
}

/// Say that `area` is all free, for a window with no panels; returns what was free before.
pub(super) fn set_uncovered(area: Option<egui::Rect>) -> Option<egui::Rect> {
    FREE.replace(area)
}

/// The biggest rectangle of `area` that none of `panels` is in.
fn free_area(area: egui::Rect, panels: impl Iterator<Item = egui::Rect>) -> egui::Rect {
    let mut panels: Vec<egui::Rect> = panels.map(|p| p.intersect(area)).filter(|p| p.is_positive()).collect();
    panels.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let edges = |side: fn(&egui::Rect) -> f32, end: f32| panels.iter().map(side).chain([end]).collect::<Vec<_>>();
    let (lefts, rights) = (edges(egui::Rect::right, area.left()), edges(egui::Rect::left, area.right()));
    let mut best = egui::Rect::NOTHING;
    for (&left, &right) in lefts.iter().flat_map(|l| rights.iter().map(move |r| (l, r))).filter(|(l, r)| l < r) {
        // Down this strip, the gap above each panel in it and the one under the last.
        let mut top = area.top();
        let within = panels.iter().filter(|p| p.left() < right && p.right() > left).map(|p| (p.top(), p.bottom()));
        for (above, below) in within.chain([(area.bottom(), area.bottom())]) {
            let gap = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, above));
            if gap.is_positive() && (!best.is_positive() || gap.area() > best.area()) {
                best = gap;
            }
            top = top.max(below);
        }
    }
    if best.is_positive() { best } else { area }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_free_area_avoids_side_and_bottom_panels() {
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        let area = r(0.0, 0.0, 1000.0, 800.0);
        // Projects on the left, Properties floating on the right, Messages along the bottom.
        let free = super::free_area(area, [r(10.0, 10.0, 200.0, 600.0), r(800.0, 40.0, 990.0, 500.0), r(10.0, 650.0, 990.0, 790.0)].into_iter());
        assert_eq!(free, r(200.0, 0.0, 800.0, 650.0));
        assert_eq!(super::free_area(area, std::iter::empty()), area);
        // A list along the bottom of a small window leaves the side panels short.
        let area = r(0.0, 0.0, 1100.0, 590.0);
        let panels = [r(7.0, 7.0, 327.0, 317.0), r(773.0, 7.0, 1093.0, 160.0), r(773.0, 167.0, 1093.0, 317.0), r(7.0, 324.0, 1093.0, 583.0)];
        assert_eq!(super::free_area(area, panels.into_iter()), r(327.0, 0.0, 773.0, 324.0));
    }

    use super::*;

    #[test]
    fn wheel_over_a_dock_panel_does_not_zoom_the_document() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let draw = |shell: &mut Shell, events| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
            let mut over_panel = false;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
                shell.docks(ui, |shell, ui, _, blocked| {
                    over_panel = blocked;
                    shell.canvas(ui, blocked);
                });
            });
            out.textures_delta.clear();
            over_panel
        };
        shell.dock_show("view.panel.projects");
        draw(&mut shell, vec![]);
        let frame = shell.docking.as_ref().unwrap().host.frame().unwrap();
        let projects = InstanceId::new("view.panel.projects").unwrap();
        let panel = egui_rect(frame.layout.sections.iter().find(|s| s.instance == projects).unwrap().outer).center();
        let canvas = uncovered().unwrap().center();
        let zoom = shell.docs[shell.active].zoom;
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 100.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(draw(&mut shell, vec![egui::Event::PointerMoved(panel), wheel.clone()]));
        assert_eq!(shell.docs[shell.active].zoom, zoom);
        assert!(draw(&mut shell, vec![egui::Event::PointerMoved(canvas)]));
        assert_eq!(shell.docs[shell.active].zoom, zoom);
        let precise = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 5.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(!draw(&mut shell, vec![egui::Event::PointerMoved(canvas), precise]));
        assert_ne!(shell.docs[shell.active].zoom, zoom);
    }

    #[test]
    fn panels_follow_the_document_and_ticks_are_what_is_on_screen() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        let doc = |shell: &Shell, kind| shell.docs.iter().position(|d| d.kind == kind).unwrap();
        let (sheet, board) = (doc(&shell, DocKind::Schematic), doc(&shell, DocKind::Pcb));
        let see = |shell: &mut Shell, at: usize| {
            shell.active = at;
            let mut drawn = vec![];
            for _ in 0..3 {
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0)));
                let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |_, _, _, _| {}));
                out.textures_delta.clear();
                drawn = out.shapes;
            }
            // The titles really painted on tabs and headers.
            let text: Vec<String> = super::super::popout::fake::text(&drawn).into_iter().map(|t| t.0).collect();
            for p in &shell.ui.panels {
                let id = p.command.clone().unwrap();
                let ticked = shell.open_panels.contains(&id);
                assert!(!ticked || text.contains(&p.label), "{} has a tick and is not on screen: {text:?}", p.label);
                assert!(!ticked || panel_works_in(p, if at == board { "pcb" } else { "sch" }), "{} in the wrong editor", p.label);
            }
            shell.open_panels.clone()
        };
        let has = |shown: &[String], p: &str| shown.iter().any(|s| s == &format!("view.panel.{p}"));
        see(&mut shell, sheet);
        for p in ["manufacturer_part_search", "view_configuration", "agents", "sch_list", "sch_filter"] {
            shell.dock_show(&format!("view.panel.{p}"));
            see(&mut shell, sheet);
        }
        let on_sheet = see(&mut shell, sheet);
        assert!(has(&on_sheet, "sch_filter") && has(&on_sheet, "sch_list") && has(&on_sheet, "agents"));
        shell.dock_show("view.panel.pcb");
        assert_eq!(see(&mut shell, sheet), on_sheet, "a board panel waits for a board");
        let on_board = see(&mut shell, board);
        assert!(!has(&on_board, "sch_filter") && !has(&on_board, "sch_list") && has(&on_board, "pcb"));
        assert!(has(&on_board, "agents") && has(&on_board, "projects"));
        for _ in 0..2 {
            assert_eq!(see(&mut shell, sheet), on_sheet, "back with the sheet");
            assert_eq!(see(&mut shell, board), on_board, "and with the board");
        }
        // Agents behind more tabs than fit has no tick; choosing it brings it to the front.
        shell.dock_show("view.panel.properties");
        see(&mut shell, board);
        shell.dock_toggle("view.panel.agents");
        assert!(has(&see(&mut shell, board), "agents"));
        // A panel the user closes on the board stays closed on the sheet.
        shell.dock_toggle("view.panel.agents");
        assert!(!has(&see(&mut shell, board), "agents") && !has(&see(&mut shell, sheet), "agents"));
    }

    /// Draws `shell` and gives each text painted: what it says, where, and its sizes.
    fn texts(ctx: &egui::Context, shell: &mut Shell) -> Vec<(String, egui::Rect, Vec<f32>)> {
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect, Vec<f32>)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()), t.galley.job.sections.iter().map(|s| s.format.font_id.size).collect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for _ in 0..3 {
            out.clear();
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1400.0)));
            let mut drawn = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |_, _, _, _| {}));
            drawn.textures_delta.clear();
            drawn.shapes.iter().for_each(|s| collect(&s.shape, &mut out));
        }
        out
    }

    #[test]
    fn every_side_panel_has_the_same_two_text_sizes() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        let (mut wrong, mut seen) = (vec![], 0);
        for kind in [DocKind::Schematic, DocKind::Pcb] {
            shell.active = shell.docs.iter().position(|d| d.kind == kind).unwrap();
            let editor = if kind == DocKind::Pcb { "pcb" } else { "sch" };
            let panels: Vec<String> = shell.ui.panels.iter().filter(|p| panel_works_in(p, editor)).filter_map(|p| p.command.clone()).collect();
            for panel in panels {
                shell.dock_show(&panel);
                let drawn = texts(&ctx, &mut shell);
                let frame = shell.docking.as_ref().unwrap().host.frame().unwrap();
                let Some(body) = frame.layout.sections.iter().find(|s| s.instance.0 == panel).and_then(|s| s.body) else { continue };
                seen += 1;
                for (text, _, sizes) in drawn.iter().filter(|t| egui_rect(body).contains(t.1.center())) {
                    // 20 is the name at the top of Properties; "Soon" and the agent's state are badges.
                    if !sizes.iter().all(|s| [TEXT, NOTE, 20.0].contains(s)) && !["Soon", "Not set up"].contains(&text.as_str()) {
                        wrong.push(format!("{panel} on {editor}: {text:?} at {sizes:?}"));
                    }
                }
            }
        }
        assert!(seen > 20, "{seen} panels drawn");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_panel_alone_has_its_title_where_a_tab_has_it() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        let drawn = texts(&ctx, &mut shell);
        let frame = shell.docking.as_ref().unwrap().host.frame().unwrap();
        // How far the first title is from the left of its card, and its size.
        let title = |panel: &str| {
            let s = frame.layout.sections.iter().find(|s| s.instance.0 == format!("view.panel.{panel}") || s.tabs.iter().any(|t| t.instance.0 == format!("view.panel.{panel}"))).unwrap();
            let header = egui_rect(s.header);
            let first = drawn.iter().filter(|t| header.contains(t.1.center())).min_by(|a, b| a.1.left().total_cmp(&b.1.left())).unwrap();
            (s.tabs.len(), (first.1.left() - header.left()).round(), first.2.clone())
        };
        let (alone, tabbed) = (title("messages"), title("components"));
        assert!(alone.0 < 2 && tabbed.0 == 2);
        assert_eq!((alone.1, alone.2), (tabbed.1, tabbed.2));
    }

    #[test]
    fn right_click_on_a_panel_header_opens_our_menu_not_the_hosts() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == DocKind::Schematic).unwrap();
        shell.dock_show("view.panel.projects");
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
        ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |shell, ui, _, blocked| shell.canvas(ui, blocked))).textures_delta.clear();
        let docking = shell.docking.as_mut().unwrap();
        let frame = docking.host.frame().unwrap();
        let projects = InstanceId::new("view.panel.projects").unwrap();
        let header = egui_rect(frame.layout.sections.iter().find(|s| s.instance == projects).unwrap().header).center();
        let click = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        let mut raw = egui::RawInput { events: vec![click(header, true), click(header, false)], ..Default::default() };
        docking.intercept_menu(&mut raw);
        assert!(raw.events.is_empty(), "the host must never see a right-click on a panel header");
        assert_eq!(docking.menu.as_ref().map(|m| m.1.clone()), Some(projects));
        // A right-click on the canvas is left alone.
        let canvas = uncovered().unwrap().center();
        let mut raw = egui::RawInput { events: vec![click(canvas, true)], ..Default::default() };
        docking.menu = None;
        docking.intercept_menu(&mut raw);
        assert_eq!(raw.events.len(), 1);
        assert!(docking.menu.is_none());
    }

    #[test]
    fn allow_dock_removes_the_drop_targets_of_a_barred_side() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
        ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |shell, ui, _, blocked| shell.canvas(ui, blocked))).textures_delta.clear();
        let docking = shell.docking.as_mut().unwrap();
        let models = Models("sch");
        let projects = InstanceId::new("view.panel.projects").unwrap();
        let zones = |d: &Docking| d.runtime.layout().registry().get(&PanelKind::new("view.panel.projects").unwrap()).unwrap().allowed_zones.clone();
        let at = egui::pos2(100.0, 100.0);
        assert!(zones(docking).contains(&Zone::Bottom));
        // Projects is docked on the left: barring the bottom edge keeps it there and offers no bottom target.
        docking.set_allow(&models, &projects, at, false, true).unwrap();
        let z = zones(docking);
        assert!(!z.contains(&Zone::Bottom) && z.contains(&Zone::Left) && z.contains(&Zone::Right) && z.contains(&Zone::Floating));
        assert_eq!(docking.runtime.layout().layout().containing(&projects).unwrap().location.zone(), Zone::Left);
        // Barring the left and right edges as well sends it to float, and only floating is left.
        docking.set_allow(&models, &projects, at, false, false).unwrap();
        assert_eq!(zones(docking), [Zone::Floating].into_iter().collect());
        assert_eq!(docking.runtime.layout().layout().containing(&projects).unwrap().location.zone(), Zone::Floating);
        // Other panels are unaffected.
        let props = PanelKind::new("view.panel.properties").unwrap();
        assert!(docking.runtime.layout().registry().get(&props).unwrap().allowed_zones.contains(&Zone::Right));
        // Allowing again restores the sides.
        docking.set_allow(&models, &projects, at, true, true).unwrap();
        assert!(zones(docking).contains(&Zone::Left));
    }

    fn panels() -> Vec<super::super::outline::Node> {
        super::super::outline::Ui::load().panels
    }

    #[test]
    fn default_layout_puts_projects_left_and_the_rest_right() {
        let registry = registry(&panels());
        let layout = default_layout(&registry).unwrap();
        let sec = |p: &str| layout.containing(&InstanceId::new(format!("view.panel.{p}")).unwrap()).unwrap().clone();
        assert_eq!(sec("projects").location, SectionLocation::Dock { zone: Zone::Left });
        assert_eq!(sec("properties").location, SectionLocation::Dock { zone: Zone::Right });
        assert_eq!(sec("components").location, SectionLocation::Dock { zone: Zone::Right });
        assert_eq!(sec("messages").location, SectionLocation::Dock { zone: Zone::Right });
        // Components and Properties share one tab group; Messages is its own card below them.
        assert_eq!(sec("components").id, sec("properties").id);
        assert_ne!(sec("messages").id, sec("properties").id);
        assert_eq!(layout.sections.len(), 3);
        let open: Vec<_> = layout.instances.iter().filter(|i| i.requested_open).collect();
        assert_eq!(open.len(), 4);
        // Every panel in panels.txt is registered.
        assert_eq!(registry.specs().count(), panels().iter().filter(|p| p.command.is_some()).count());
    }

    #[test]
    fn layout_round_trips_through_layout_json() {
        let registry = registry(&panels());
        let mut service = LayoutService::new(registry.clone(), default_layout(&registry).unwrap(), HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 }).unwrap();
        // Move Properties to a floating card and open Snippets on the left.
        let props = InstanceId::new("view.panel.properties").unwrap();
        service
            .dispatch(LayoutAction::Apply {
                expected_revision: None,
                mutations: vec![
                    Mutation::Move {
                        instance: props.clone(),
                        destination: Destination::NewSection { section: section("float"), index: 0, location: SectionLocation::Floating { origin: Point { x: 300.0, y: 200.0 } }, size: Size { width: 300.0, height: 320.0 } },
                    },
                    Mutation::Open {
                        kind: PanelKind::new("view.panel.snippets").unwrap(),
                        instance: InstanceId::new("view.panel.snippets").unwrap(),
                        destination: Some(Destination::JoinTab { section: section("left"), index: 1 }),
                    },
                    Mutation::Close { instance: InstanceId::new("view.panel.messages").unwrap() },
                ],
            })
            .unwrap();
        let layout = service.inspect().layout;
        let away = Away::from([(InstanceId::new("view.panel.sch_filter").unwrap(), true)]);
        let bytes = save_bytes(&layout, &away, &registry).unwrap();
        let (back, away_back) = load_bytes(Some(&bytes), &registry).unwrap();
        assert_eq!(away_back, away);
        assert_eq!(back, layout);
        assert_eq!(back.containing(&props).unwrap().location.zone(), Zone::Floating);
        assert!(!back.instance(&InstanceId::new("view.panel.messages").unwrap()).unwrap().requested_open);
        // Unreadable bytes give the default layout.
        assert_eq!(load_bytes(Some(b"not json"), &registry).unwrap().0, default_layout(&registry).unwrap());
    }

    /// Explorer became a part of Projects: a layout that has it keeps its other panels.
    #[test]
    fn a_saved_layout_with_a_panel_that_is_gone_keeps_the_rest() {
        let mut was = panels();
        let mut explorer = was.iter().find(|p| p.command.as_deref() == Some("view.panel.navigator")).unwrap().clone();
        explorer.command = Some("view.panel.explorer".into());
        was.push(explorer);
        let old = registry(&was);
        let mut service = LayoutService::new(old.clone(), default_layout(&old).unwrap(), HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 }).unwrap();
        let (kind, id) = (PanelKind::new("view.panel.explorer").unwrap(), InstanceId::new("view.panel.explorer").unwrap());
        let mutations = vec![
            Mutation::Open { kind, instance: id.clone(), destination: Some(Destination::JoinTab { section: section("left"), index: 0 }) },
            Mutation::Close { instance: InstanceId::new("view.panel.messages").unwrap() },
        ];
        service.dispatch(LayoutAction::Apply { expected_revision: None, mutations }).unwrap();
        let bytes = save_bytes(&service.inspect().layout, &Away::new(), &old).unwrap();
        let back = load_bytes(Some(&bytes), &registry(&panels())).unwrap().0;
        assert!(back.instance(&id).map_or(true, |i| !i.requested_open));
        assert!(!back.instance(&InstanceId::new("view.panel.messages").unwrap()).unwrap().requested_open, "the layout is not put back to the default one");
        assert!(back.instance(&InstanceId::new("view.panel.projects").unwrap()).unwrap().requested_open);
    }

    /// A layout a beta saved with a panel that is not built opens in a release without it.
    #[test]
    fn a_layout_with_an_unbuilt_panel_opens_in_a_release() {
        let all = registry(&panels());
        let mut service = LayoutService::new(all.clone(), default_layout(&all).unwrap(), HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 }).unwrap();
        let (kind, id) = (PanelKind::new("view.panel.snippets").unwrap(), InstanceId::new("view.panel.snippets").unwrap());
        let mutations = vec![
            Mutation::Open { kind, instance: id, destination: Some(Destination::JoinTab { section: section("left"), index: 0 }) },
            Mutation::Close { instance: InstanceId::new("view.panel.messages").unwrap() },
        ];
        service.dispatch(LayoutAction::Apply { expected_revision: None, mutations }).unwrap();
        let bytes = save_bytes(&service.inspect().layout, &Away::new(), &all).unwrap();
        let _view = super::super::soon::release_view::set();
        let shell = Shell::new(&egui::Context::default(), None);
        let back = load_bytes(Some(&bytes), &registry(&shell.ui.panels)).unwrap().0;
        let open = |id: &str| back.instance(&InstanceId::new(id).unwrap()).is_ok_and(|i| i.requested_open);
        assert!(!open("view.panel.snippets") && !open("view.panel.messages") && open("view.panel.projects"));
    }

    #[test]
    fn side_docks_are_320_wide_unless_the_user_set_a_width() {
        let registry = registry(&panels());
        let layout = default_layout(&registry).unwrap();
        assert!(layout.columns.len() == 2 && layout.columns.iter().all(|c| c.width == 320.0), "{:?}", layout.columns);
        // A layout.json from before 0.2: the left dock as it came, the right one dragged to 410.
        let mut old = layout;
        old.columns[0].width = 280.0;
        old.columns[1].width = 410.0;
        let encode_old = |l: &Layout| encode(&LayoutEnvelope::new(l.clone()), &registry).unwrap();
        let widths = |bytes: &[u8]| load_bytes(Some(bytes), &registry).unwrap().0.columns.iter().map(|c| c.width).collect::<Vec<_>>();
        assert_eq!(widths(&encode_old(&old)), [320.0, 410.0]);
        // 280 chosen in this version is the user's own.
        assert_eq!(widths(&save_bytes(&old, &Away::new(), &registry).unwrap()), [280.0, 410.0]);
    }

    /// Every card on screen, and where the Active Bar is, in a window `size` big.
    fn cards_and_bar(kind: DocKind, size: egui::Vec2, list: bool) -> (Vec<egui::Rect>, egui::Rect) {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|d| d.kind == kind).unwrap();
        if list {
            shell.dock_show(if kind == DocKind::Pcb { "view.panel.pcb_list" } else { "view.panel.sch_list" });
        }
        for _ in 0..4 {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
            ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |shell, ui, _, blocked| shell.canvas(ui, blocked))).textures_delta.clear();
        }
        let frame = shell.docking.as_ref().unwrap().host.frame().unwrap();
        let name = if kind == DocKind::Pcb { "pcb" } else { "schematic" };
        (frame.layout.sections.iter().map(|s| egui_rect(s.outer)).collect(), ctx.memory(|m| m.area_rect(egui::Id::unique(("active_bar", name)))).unwrap())
    }

    #[test]
    fn the_active_bar_never_covers_a_panel() {
        for kind in [DocKind::Schematic, DocKind::Pcb] {
            for width in [900.0, 1000.0, 1100.0, 1300.0, 1600.0] {
                for list in [false, true] {
                    let (cards, bar) = cards_and_bar(kind, egui::vec2(width, 700.0), list);
                    assert_eq!(cards.len(), 3 + usize::from(list));
                    assert!(cards.iter().all(|c| !c.intersects(bar)), "{width}, list {list}: {bar:?} is over one of {cards:?}");
                }
            }
            // With room for it, one row.
            assert!(cards_and_bar(kind, egui::vec2(1600.0, 750.0), false).1.height() < 40.0);
        }
    }

    #[test]
    fn unbuilt_items_are_folded_under_coming_soon() {
        for id in ["navigator", "components", "pcb", "pcb_filter"] {
            let ctx = egui::Context::default();
            let mut shell = Shell::new(&ctx, None);
            shell.active = shell.docs.iter().position(|d| d.kind == DocKind::Pcb).unwrap();
            let mut see = |events: Vec<egui::Event>| {
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 2400.0)));
                let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| {
                    ui.set_max_height(1000.0);
                    shell.panel_content(ui, &format!("view.panel.{id}"));
                });
                out.textures_delta.clear();
                super::super::popout::fake::text(&out.shapes)
            };
            see(vec![]);
            let shut = see(vec![]);
            let kind = super::super::panel_fields::kind(&format!("panel.{id}")).unwrap();
            let unbuilt: Vec<&str> = kind.sections.iter().flat_map(|s| &s.1).filter(|f| !f.1).map(|f| f.0.as_str()).collect();
            let soon = shut.iter().find(|t| t.0 == "Coming soon").unwrap_or_else(|| panic!("{id}: {shut:?}")).clone();
            assert!(shut.iter().any(|t| t.0 == unbuilt.len().to_string()), "{id} counts them");
            assert!(shut.iter().all(|t| t.0 != "Soon"), "{id} keeps them folded");
            let at = soon.1.center();
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            see(vec![egui::Event::PointerMoved(at)]);
            see(vec![press(true)]);
            see(vec![press(false)]);
            let open: Vec<String> = see(vec![]).into_iter().map(|t| t.0).collect();
            for name in unbuilt {
                assert!(open.iter().any(|t| t == name), "{id}: {name} is not under Coming soon in {open:?}");
            }
        }
    }

    #[test]
    fn a_new_panel_opens_where_its_dock_was_emptied() {
        let registry = registry(&panels());
        let mut service = LayoutService::new(registry.clone(), default_layout(&registry).unwrap(), HostCapabilities { native_windows: false, persistence: true, max_native_hosts: 0 }).unwrap();
        let apply = |service: &mut LayoutService, m: Mutation| service.dispatch(LayoutAction::Apply { expected_revision: None, mutations: vec![m] });
        apply(&mut service, Mutation::Close { instance: InstanceId::new("view.panel.messages").unwrap() }).unwrap();
        let kind = PanelKind::new("view.panel.sch_list").unwrap();
        let dest = first_destination(&service.inspect().layout, &registry, &kind);
        apply(&mut service, Mutation::Open { kind, instance: InstanceId::new("view.panel.sch_list").unwrap(), destination: Some(dest) }).unwrap();
        let layout = service.inspect().layout;
        let list = InstanceId::new("view.panel.sch_list").unwrap();
        assert!(layout.instance(&list).unwrap().requested_open);
        assert_eq!(layout.containing(&list).unwrap().location.zone(), Zone::Bottom);
    }

    /// Draw a frame `height` points tall. Gives the gap left under each side column, and the height
    /// of the card in `section_name`.
    fn gaps_and_height(shell: &mut Shell, ctx: &egui::Context, height: f32, section_name: &str) -> (Vec<f32>, f32) {
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, height)));
        ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |shell, ui, _, blocked| shell.canvas(ui, blocked))).textures_delta.clear();
        let layout = &shell.docking.as_ref().unwrap().host.frame().unwrap().layout;
        let floor = |zone| layout.sections.iter().filter(|s| s.zone == zone).map(|s| egui_rect(s.outer).bottom()).fold(0.0, f32::max);
        let gaps = [Zone::Left, Zone::Right].map(|z| egui_rect(layout.capacity).bottom() - floor(z)).to_vec();
        (gaps, layout.sections.iter().find(|s| s.section == section(section_name)).unwrap().outer.size.height)
    }

    fn filled(gaps: &[f32]) -> bool {
        gaps.iter().all(|g| g.abs() < 1.0)
    }

    #[test]
    fn log_becomes_the_second_tab_when_messages_is_docked_at_the_bottom() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        gaps_and_height(&mut shell, &ctx, 800.0, "right");
        let [messages, log] = ["view.panel.messages", "view.panel.log"].map(|p| InstanceId::new(p).unwrap());
        let open = |s: &Shell| s.docking.as_ref().unwrap().runtime.layout().layout().instance(&log).is_ok_and(|i| i.requested_open);
        assert!(!open(&shell));
        let low = Mutation::Move { instance: messages.clone(), destination: Destination::NewSection { section: section("low"), index: 0, location: SectionLocation::Dock { zone: Zone::Bottom }, size: Size { width: 900.0, height: 200.0 } } };
        shell.docking.as_mut().unwrap().apply(&Models("sch"), vec![low]).unwrap();
        gaps_and_height(&mut shell, &ctx, 800.0, "right");
        let layout = shell.docking.as_ref().unwrap().runtime.layout().layout().clone();
        let tabs = layout.containing(&messages).unwrap();
        assert!(open(&shell) && tabs.tabs.iter().eq([&messages, &log]) && tabs.active == messages, "{tabs:?}");
        // Closed again, it stays closed.
        shell.docking.as_mut().unwrap().apply(&Models("sch"), vec![Mutation::Close { instance: log.clone() }]).unwrap();
        gaps_and_height(&mut shell, &ctx, 800.0, "right");
        assert!(!open(&shell));
    }

    #[test]
    fn side_columns_fill_a_tall_window() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        // Messages moved up into the tabs above it leaves one card in each side column.
        gaps_and_height(&mut shell, &ctx, 800.0, "right");
        let join = Mutation::Move { instance: InstanceId::new("view.panel.messages").unwrap(), destination: Destination::JoinTab { section: section("right"), index: 0 } };
        shell.docking.as_mut().unwrap().apply(&Models("sch"), vec![join]).unwrap();
        for height in [500.0, 800.0, 1500.0, 2400.0] {
            let (gaps, _) = gaps_and_height(&mut shell, &ctx, height, "right");
            assert!(filled(&gaps), "window {height}: gaps {gaps:?}");
        }
    }

    #[test]
    fn a_saved_short_height_does_not_leave_a_side_column_short() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        gaps_and_height(&mut shell, &ctx, 800.0, "right");
        let nodes = panels();
        let registry = registry(&nodes);
        // As layout.json keeps heights the user dragged: every side card has one.
        let mut saved = default_layout(&registry).unwrap();
        for s in &mut saved.sections {
            (s.preferred_extent, s.extent_priority) = (Some(if s.id == section("right.below") { 300.0 } else { 350.0 }), 1);
        }
        let (layout, _) = load_bytes(Some(&save_bytes(&saved, &Away::new(), &registry).unwrap()), &registry).unwrap();
        assert!(layout.sections.iter().all(|s| s.preferred_extent.is_some()));
        let d = shell.docking.as_mut().unwrap();
        d.runtime = build_runtime(&nodes, &registry, layout).unwrap();
        d.host.invalidate_context();
        // One card takes the spare height; the other keeps the height it was given.
        let (gaps, above) = gaps_and_height(&mut shell, &ctx, 1000.0, "right");
        assert!(filled(&gaps) && (above - 350.0).abs() < 1.0, "gaps {gaps:?}, above {above}");
        // A collapsed card keeps to its header and the open one takes the rest.
        let collapse = Mutation::Collapse { section: section("right.below"), collapsed: true };
        shell.docking.as_mut().unwrap().apply(&Models("sch"), vec![collapse]).unwrap();
        let (gaps, below) = gaps_and_height(&mut shell, &ctx, 1000.0, "right.below");
        assert!(filled(&gaps) && below < 60.0, "gaps {gaps:?}, below {below}");
    }

    /// The host's own header and footer bands stay off: with them Sheet Properties starts with a
    /// blank band, and the last row of a text's Properties (Autoposition) is cut off.
    #[test]
    fn a_docked_panels_body_starts_under_its_tabs() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|d| d.kind == DocKind::Schematic).unwrap();
        let mut drawn = vec![];
        for _ in 0..3 {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0)));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| shell.docks(ui, |_, _, _, _| {}));
            out.textures_delta.clear();
            drawn = out.shapes;
        }
        let words = super::super::popout::fake::text(&drawn);
        let first = words.iter().find(|w| w.0 == "Nothing selected").expect("Sheet Properties is on screen").1;
        let frame = shell.docking.as_ref().unwrap().host.frame().unwrap();
        let card = frame.layout.sections.iter().find(|s| egui_rect(s.outer).contains(first.center())).unwrap();
        let gap = first.top() - egui_rect(card.header).bottom();
        // The sheet's name stands above this line, with 16 points over it.
        assert!((20.0..50.0).contains(&gap), "gap {gap}");
    }
}
