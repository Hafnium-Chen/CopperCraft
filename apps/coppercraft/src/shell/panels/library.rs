//! Placing a library part: its symbol and footprint previews, and the designator, value and unit it
//! goes down with. The list it is chosen from is in [`super::components`].

use super::super::{Shell, tools::Tool};
use crate::view;
use coppercraft_model::geom::{Placement, Point, Rect as GRect};
use coppercraft_model::{pcb, sch};
use egui::{Color32, Sense, Ui};

/// The payload of a part dragged out of the Components panel.
#[derive(Clone)]
pub(in crate::shell) struct PartDrag(pub String);

/// The value a part is placed with when none is typed: its Value parameter (10k, 100n...).
pub(super) fn default_value(part: &coppercraft_parts::Part) -> String {
    coppercraft_model::param(&part.params, "Value").unwrap_or_default().to_string()
}

/// Resistors, capacitors, inductors and ferrites: parts whose value is chosen when placing.
pub(super) fn passive(prefix: &str) -> bool {
    coppercraft_parts::kind_of_prefix(prefix).passive
}

pub(super) fn symbol_extent(s: &sch::Symbol) -> GRect {
    let mut r = GRect::new(Point::default(), Point::default());
    for pin in s.pins.iter().filter(|p| !p.hidden && p.part <= 1) {
        r.add(pin.at);
        r.add(pin.hot());
    }
    for sh in &s.shapes {
        match sh {
            sch::Shape::Rect { a, b, .. } | sch::Shape::Line { a, b, .. } | sch::Shape::RoundRect { a, b, .. } => r = r.union(GRect::new(*a, *b)),
            sch::Shape::Polyline { points, .. } | sch::Shape::Polygon { points, .. } | sch::Shape::Bezier { points, .. } => r = r.union(points.iter().copied().collect()),
            sch::Shape::Arc { arc, .. } => r = r.union(arc.bbox()),
            sch::Shape::Ellipse { centre, radius, .. } => r = r.union(GRect::new(*centre - *radius, *centre + *radius)),
            // The preview leaves the designator and value texts out.
            sch::Shape::Text(_) => {}
        }
    }
    r.inflate(1_270_000)
}

pub(super) fn footprint_extent(f: &pcb::Footprint) -> GRect {
    let mut r = GRect::new(Point::default(), Point::default());
    for i in &f.items {
        match &i.kind {
            pcb::Kind::Pad(p) => r = r.union(GRect::new(p.at, p.at).inflate(p.size.x.max(p.size.y) / 2)),
            pcb::Kind::Track { a, b, .. } => {
                r.add(*a);
                r.add(*b);
            }
            pcb::Kind::Arc { arc, .. } => r = r.union(arc.bbox()),
            pcb::Kind::Fill { a, b, angle, .. } => r = r.union(coppercraft_model::outline::fill_ring(*a, *b, *angle).into_iter().collect()),
            pcb::Kind::Region { polygon, .. } => r = r.union(polygon.outline.iter().copied().collect()),
            _ => {}
        }
    }
    r.inflate(500_000)
}

/// A symbol on paper, filling `size`.
pub(in crate::shell) fn symbol_preview(ui: &mut Ui, symbol: &sch::Symbol, size: egui::Vec2) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_rgb(0xff, 0xfc, 0xf0));
    view::symbol_ghost(&p, &fit(rect, symbol_extent(symbol)), symbol, &Placement::default(), false);
    r
}

/// A footprint drawn to fit a box of `size`, on the board colour, as the Components panel and
/// the Footprint Manager show one.
pub(in crate::shell) fn footprint_preview(ui: &mut Ui, fp: &pcb::Footprint, size: egui::Vec2) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, view::palette().picture_ground(Color32::from_rgb(0x10, 0x14, 0x1c)));
    view::footprint_ghost(&p, &fit(rect, footprint_extent(fp)), fp, &Placement::default(), "");
    r
}

/// A view transform that fits `ext` (nm) into `rect`.
pub(super) fn fit(rect: egui::Rect, ext: GRect) -> view::Xf {
    let mil = |c: i64| c as f32 / view::NM_PER_MIL;
    let (w, h) = (mil(ext.width()).max(1.0), mil(ext.height()).max(1.0));
    let c = ext.centre();
    view::Xf { screen: rect.center(), centre: egui::pos2(mil(c.x), mil(c.y)), zoom: (rect.width() / w).min(rect.height() / h) * 0.9 }
}

impl Shell {
    /// Start placing `id`. The part is in hand, so Properties comes forward with its placement
    /// fields. Tab gives the Properties editor the keyboard while placement is paused.
    pub(in crate::shell) fn pn_place(&mut self, id: String) {
        self.pn.lib_pick = Some(id.clone());
        self.pick_part(id);
        self.pn_place_sync();
        if matches!(self.tool, Tool::PlacePart { .. }) {
            self.show_panel("view.panel.properties");
        }
    }

    /// Reset the value to the part's default when the part being placed changes. True for a passive.
    fn pn_place_sync(&mut self) -> bool {
        let Tool::PlacePart { part, .. } = &self.tool else { return false };
        let Some(lib) = self.session.library.get(part) else { return false };
        if self.pn.place_value.0 != lib.id {
            self.pn.place_value = (lib.id.clone(), default_value(lib));
            self.pn.place_des.clear();
        }
        passive(&lib.prefix)
    }

    /// The part being placed on a sheet as it will land, for the ghost under the cursor: the
    /// designator and value typed while placing (Tab), or `R?` and the library's value.
    pub(in crate::shell) fn pn_place_ghost(&self, part: &coppercraft_parts::Part, placement: Placement) -> Option<sch::Component> {
        let typed = self.pn.place_value.0 == part.id;
        let designator = self.preview_designator(part);
        let unit = coppercraft_engine::commands::next_unit(&self.session.project, part, &designator).ok()?;
        let value = Some(self.pn.place_value.1.trim()).filter(|v| typed && !v.is_empty()).map(str::to_string);
        let params = coppercraft_engine::commands::schematic_part_params(part, value, vec![], None, None);
        Some(sch::Component { designator, part: unit, part_count: part.unit_count(), placement, symbol: part.unit(unit), lib_ref: part.id.clone(), description: part.description.clone(), params, footprints: Some(part.footprint.name.clone()).filter(|f| !f.is_empty()).into_iter().collect(), unique_id: String::new(), shown: None, attrs: Default::default() })
    }

    fn preview_designator(&self, part: &coppercraft_parts::Part) -> String {
        let typed = self.pn.place_des.trim();
        if self.pn.place_value.0 == part.id && !typed.is_empty() {
            typed.to_string()
        } else {
            format!("{}?", part.prefix)
        }
    }

    /// The value the part being placed on a sheet gets (None keeps the library's).
    pub(in crate::shell) fn pn_place_value(&mut self) -> Option<String> {
        self.pn_place_sync();
        let v = self.pn.place_value.1.trim();
        (!v.is_empty()).then(|| v.to_string())
    }

    /// The designator the next part is placed with, if one was typed (Tab while placing).
    pub(in crate::shell) fn pn_place_designator(&mut self) -> Option<String> {
        self.pn_place_sync();
        let d = self.pn.place_des.trim();
        (!d.is_empty()).then(|| d.to_string())
    }

    /// A part went down with the typed designator: the next one counts up from it (R10, R11).
    /// A multi-unit part keeps it until every unit is down (U1A, U1B, then U2).
    pub(in crate::shell) fn pn_placed(&mut self) {
        let des = self.pn.place_des.trim().to_string();
        if let Tool::PlacePart { part, .. } = &self.tool
            && let Some(lib) = self.session.library.get(part)
            && lib.unit_count() > 1
            && !des.is_empty()
            && coppercraft_engine::commands::next_unit(&self.session.project, lib, &des).is_ok()
        {
            return;
        }
        self.pn.place_des = next_designator(&self.pn.place_des, crate::shell::prefs::auto_increment().0);
    }

    /// The unit of `part` the next click puts down (1 for an ordinary part), as sch.place.part picks it.
    pub(in crate::shell) fn pn_place_unit(&self, part: &str) -> u32 {
        let Some(lib) = self.session.library.get(part).filter(|l| l.unit_count() > 1) else { return 1 };
        let des = self.preview_designator(lib);
        coppercraft_engine::commands::next_unit(&self.session.project, lib, &des).unwrap_or(1)
    }

    /// Edit > Part Actions > Next Part / Previous Part changes the selected multi-unit component.
    pub(in crate::shell) fn part_action(&mut self, command: &str) -> bool {
        let which = match command {
            "edit.part_actions.next_part" => "next",
            "edit.part_actions.previous_part" => "previous",
            _ => return false,
        };
        let Some(si) = self.sheet_index() else { return false };
        let ids: Vec<u64> = self.session.selection.iter().filter_map(|s| match *s {
            coppercraft_engine::Sel::Sheet { sheet, id } if sheet == si => Some(id),
            _ => None,
        }).filter(|id| self.session.project.sheets[si].items.iter().any(|it| it.id.0 == *id && matches!(&it.kind, sch::Kind::Component(c) if c.part_count > 1))).collect();
        let [id] = ids.as_slice() else {
            self.messages.push("Part Actions: select one multi-unit component on this sheet (such as U1A of a dual op-amp)".into());
            return true;
        };
        self.engine("sch.part.switch", serde_json::json!({"sheet": si, "id": id, "unit": which}));
        true
    }

    /// Properties while placing a part on a sheet: the part, its designator, value and rotation.
    pub(in crate::shell) fn pn_place_props(&mut self, ui: &mut Ui) -> bool {
        if self.sheet_index().is_none() {
            return false;
        }
        let Tool::PlacePart { part, rotation } = &self.tool else { return false };
        let (part, rotation) = (part.clone(), *rotation);
        let is_passive = self.pn_place_sync();
        let prefix = self.session.library.get(&part).map(|p| format!("{}?", p.prefix)).unwrap_or_default();
        // Tab gives the paused placement's designator the keyboard.
        let focus = std::mem::take(&mut self.opts.focus);
        ui.strong("Place Part");
        let units = self.session.library.get(&part).map(|l| l.unit_count()).unwrap_or(1);
        let unit = self.pn_place_unit(&part);
        egui::Grid::new("place_props").num_columns(2).show(ui, |ui| {
            ui.label("Part");
            ui.label(&part);
            ui.end_row();
            if units > 1 {
                ui.label("Unit");
                ui.label(format!("{} of {units} (each click places the next)", (b'A' + (unit.clamp(1, 26) - 1) as u8) as char));
                ui.end_row();
            }
            ui.label("Designator");
            let r = ui.add(egui::TextEdit::singleline(&mut self.pn.place_des).desired_width(120.0).hint_text(prefix));
            if focus && self.opts.paused {
                r.request_focus();
            }
            ui.end_row();
            ui.label("Value");
            ui.add(egui::TextEdit::singleline(&mut self.pn.place_value.1).desired_width(120.0).hint_text(if is_passive { "10k, 100n, 4.7u" } else { "" }));
            ui.end_row();
            ui.label("Rotation");
            ui.label(format!("{rotation:.0} (Space)"));
            ui.end_row();
            let (mx, my) = self.opts.mirror;
            ui.label("Mirror");
            ui.label(match (mx, my) { (false, false) => "None (X, Y)".to_string(), (true, false) => "X (X, Y)".into(), (false, true) => "Y (X, Y)".into(), _ => "X and Y (X, Y)".into() });
            ui.end_row();
        });
        ui.weak("Click the sheet to place. Press Tab to edit placement properties.");
        true
    }
}

/// The designator after `d`, `step` further on (Preferences, Auto-Increment, Primary): R10 to R11.
/// One with no number stays as it is.
fn next_designator(d: &str, step: i64) -> String {
    if d.ends_with(|c: char| c.is_ascii_digit()) { crate::shell::sch_tools::next_name_by(d, step) } else { d.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passives_default_to_their_library_value_and_previews_have_size() {
        let lib = coppercraft_parts::Library::default();
        let r = lib.get("RES-0603").unwrap();
        assert_eq!(default_value(r), "10k");
        assert!(passive(&r.prefix));
        assert!(symbol_extent(&r.symbol).width() > 0 && footprint_extent(&r.footprint).width() > 1_000_000);
    }

    #[test]
    fn a_preview_fits_round_and_curved_shapes_not_only_boxes() {
        use coppercraft_model::geom::{Arc, pt};
        let has = |shape: sch::Shape, x: i64| {
            let e = symbol_extent(&sch::Symbol { shapes: vec![shape], ..Default::default() });
            assert!(e.max.x >= x, "{} does not reach {x}", e.max.x);
        };
        const X: i64 = 9_000_000;
        has(sch::Shape::Ellipse { centre: pt(0, 0), radius: pt(X, X), width: 0, filled: false }, X);
        has(sch::Shape::Arc { arc: Arc::from_angles(pt(0, 0), X, 0.0, 360.0), width: 0 }, X);
        has(sch::Shape::Polygon { points: vec![pt(0, 0), pt(X, 0), pt(0, X)], width: 0, filled: true }, X);
        let region = pcb::Kind::Arc { layer: pcb::Layer::TopOverlay, arc: Arc::from_angles(pt(0, 0), X, 0.0, 360.0), width: 0 };
        let f = pcb::Footprint { items: vec![pcb::Item { id: coppercraft_model::Id(1), origin: None, net: None, kind: region }], ..Default::default() };
        assert!(footprint_extent(&f).max.x >= X);
    }

    #[test]
    fn space_rotates_a_passive_started_from_the_components_panel() {
        let ctx = egui::Context::default();
        let mut shell = Shell::new(&ctx, None);
        shell.active = shell.docs.iter().position(|doc| doc.kind == crate::shell::DocKind::Schematic).unwrap();
        shell.set_keymap(crate::shell::presets::builtin(crate::shell::presets::Preset::Altium));
        shell.pn_place("RES-0603".into());
        ctx.run_ui(Default::default(), |ui| { shell.pn_place_props(ui); }).drop_without_applying_deltas();

        let event = egui::Event::Key { key: egui::Key::Space, physical_key: Some(egui::Key::Space),
            pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        ctx.run_ui(egui::RawInput { events: vec![event], ..Default::default() }, |ui| {
            shell.handle_keys(ui.ctx());
        }).drop_without_applying_deltas();
        assert!(matches!(shell.tool, Tool::PlacePart { rotation, .. } if rotation == 90.0));
        shell.tool_click(coppercraft_model::geom::pt(50_800_000, 50_800_000), crate::shell::tools::Click::Left, 100_000);
        let placed = shell.session.project.sch_components().last().unwrap().1;
        assert_eq!(placed.placement.rotation, 90.0);
    }

    #[test]
    fn a_dual_op_amp_places_its_units_under_one_designator_then_counts_up() {
        use crate::shell::tools::Click;
        use coppercraft_model::geom::pt;
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).expect("the new project has a sheet");
        let si = s.sheet_index().unwrap();
        s.pn_place("OPAMP-DUAL-SOIC8".into());
        s.pn.place_des = "U1".into();
        assert_eq!(s.pn_place_unit("OPAMP-DUAL-SOIC8"), 1);
        let g = 2_540_000;
        for (i, want) in [(0, "U1A"), (1, "U1B"), (2, "U2A")] {
            s.tool_click(pt((10 + 20 * i) * g, 10 * g), Click::Left, 100_000);
            let last = s.session.project.sheets[si].items.iter().rev().find_map(|it| match &it.kind { sch::Kind::Component(c) => Some(sch::part_designator(c)), _ => None }).unwrap();
            assert_eq!(last, want);
        }
        assert_eq!(s.pn.place_des, "U2", "U2 has a unit left");
        assert_eq!(s.pn_place_unit("OPAMP-DUAL-SOIC8"), 2, "the ghost shows unit B next");
        // Part Actions on the selection: U1A shows unit B and U1B takes A.
        let u1a = s.session.project.sheets[si].items.iter().find(|it| matches!(&it.kind, sch::Kind::Component(c) if sch::part_designator(c) == "U1A")).unwrap().id.0;
        s.tool = Tool::Select;
        s.session.selection = vec![coppercraft_engine::Sel::Sheet { sheet: si, id: u1a }];
        assert!(s.part_action("edit.part_actions.next_part"));
        let now = s.session.project.sheets[si].items.iter().find(|it| it.id.0 == u1a).and_then(|it| match &it.kind { sch::Kind::Component(c) => Some(sch::part_designator(c)), _ => None }).unwrap();
        assert_eq!(now, "U1B");
    }

    #[test]
    fn tab_pauses_placing_and_the_typed_designator_counts_up() {
        let ctx = egui::Context::default();
        let mut s = Shell::new(&ctx, None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).expect("the new project has a sheet");
        let props = |s: &mut Shell, events: Vec<egui::Event>| {
            ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                s.pn_place_props(ui);
            })
            .textures_delta
            .clear();
        };
        // Tab with no tool does nothing.
        s.key_command("edit.properties");
        assert!(!s.opts.paused);
        s.pick_part("RES-0603".into());
        // The part under the cursor shows the designator and value it will land with.
        let ghost = |s: &Shell| {
            let c = s.pn_place_ghost(s.session.library.get("RES-0603").unwrap(), Default::default()).unwrap();
            let (d, v) = sch::component_labels(&c);
            (d.text, v.map(|v| v.text).unwrap_or_default())
        };
        assert_eq!(ghost(&s), ("R?".to_string(), "10k".to_string()));
        s.key_command("edit.properties");
        assert!(s.opts.paused, "Tab pauses the placing tool");
        props(&mut s, vec![]);
        props(&mut s, vec![egui::Event::Text("R10".into())]);
        assert_eq!(s.pn.place_des, "R10", "the designator field has the keyboard");
        let mm = |m: i64| coppercraft_model::geom::pt(m * 1_000_000, 50_000_000);
        let tol = 250_000;
        // A click while paused places nothing; after carrying on R10 and R11 go down.
        s.tool_click(mm(20), crate::shell::tools::Click::Left, tol);
        assert!(s.opts.paused);
        s.resume_tool();
        let des = |s: &Shell| s.session.project.sheets[0].items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.designator.clone()) } else { None }).collect::<Vec<_>>();
        let before = des(&s).len();
        s.tool_click(mm(20), crate::shell::tools::Click::Left, tol);
        s.tool_click(mm(40), crate::shell::tools::Click::Left, tol);
        let d = des(&s);
        assert_eq!(d.len(), before + 2);
        assert!(d.contains(&"R10".to_string()) && d.contains(&"R11".to_string()), "{d:?}");
        assert_eq!(ghost(&s).0, "R12", "the next one is shown before it goes down");
        assert_eq!(next_designator("C9", 1), "C10");
        assert_eq!(next_designator("C9", 10), "C19", "the Primary increment");
        assert_eq!(next_designator("C9", -2), "C7");
        assert_eq!((next_designator("R?", 1), next_designator("", 1)), ("R?".into(), String::new()));
    }

    #[test]
    fn second_unit_preview_matches_placed_unit_and_library_comment() {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == crate::shell::DocKind::Schematic).unwrap();
        let mut part = s.session.library.get("OPAMP-DUAL-SOIC8").unwrap().clone();
        part.id = "PREVIEW-DUAL".into();
        part.params.retain(|p| !p.name.eq_ignore_ascii_case("Comment"));
        part.params.push(coppercraft_model::Param { name: "Comment".into(), value: "=RefNote".into() });
        part.params.push(coppercraft_model::Param { name: "RefNote".into(), value: "Low noise input".into() });
        s.session.library.add([part.clone()]);
        s.pn_place(part.id.clone());
        s.pn.place_des = "U1".into();
        let mm = |m: i64| coppercraft_model::geom::pt(m * 1_000_000, 50_000_000);
        s.tool_click(mm(30), crate::shell::tools::Click::Left, 250_000);
        let ghost = s.pn_place_ghost(&part, Placement { at: mm(50), ..Default::default() }).unwrap();
        assert_eq!(ghost.part, 2);
        assert_eq!(coppercraft_model::params::comment(&ghost).as_deref(), Some("Low noise input"));
        assert_eq!(s.pn_place_unit(&part.id), 2);
        s.pn.place_value.0 = "RES-0603".into();
        assert_eq!(s.pn_place_unit(&part.id), 1, "dragging a different part must ignore the old designator");
        s.pn.place_value.0 = part.id.clone();
        s.tool_click(mm(50), crate::shell::tools::Click::Left, 250_000);
        let placed = s.session.project.sch_components().last().unwrap().1;
        assert_eq!((placed.part, &placed.symbol), (ghost.part, &ghost.symbol));
        assert_eq!(coppercraft_model::params::comment(placed), coppercraft_model::params::comment(&ghost));

        let sheet = s.sheet_index().unwrap();
        s.session.selection = s.session.project.sheets[sheet].items.iter().filter_map(|item| {
            matches!(&item.kind, sch::Kind::Component(_)).then_some(coppercraft_engine::Sel::Sheet { sheet, id: item.id.0 })
        }).collect();
        assert_eq!(s.session.selection.len(), 2);
        let edits = s.session.edits;
        assert!(s.part_action("edit.part_actions.next_part"));
        assert_eq!(s.session.edits, edits, "a two-unit selection must not swap twice");
    }
}
