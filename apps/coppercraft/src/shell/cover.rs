//! What the selected blanket covers: its nets lit on the sheet with the rest dimmed, a flash on a
//! double-click, and the list in Properties. A directive on the edge of a blanket shows the same.
//! The nets come from the engine, as for `sch.blanket.nets` and Update PCB.

use super::{Shell, prop_rows as rows, view};
use coppercraft_engine::Sel;
use coppercraft_engine::commands::{BlanketPlan as Plan, blanket_at};
use coppercraft_model::geom::distance_to_segment;
use coppercraft_model::{Id, sch};
use egui::Ui;
use std::rc::Rc;
use std::time::{Duration, Instant};

const FLASH: Duration = Duration::from_millis(900);

/// The blanket a selected object stands for.
pub struct Covered {
    pub plan: Plan,
    /// What stays bright on the sheet: the blanket, its directives and everything drawn on its nets.
    pub ids: Vec<u64>,
}

/// The last answer, for the edit count, sheet and object it was worked out for.
#[derive(Default)]
pub struct Cover {
    key: Option<(u64, usize, u64)>,
    found: Option<Rc<Covered>>,
    flash: Option<Instant>,
}

impl Shell {
    /// What the only selected object covers, when it is a blanket or a directive on the edge of one.
    pub(super) fn covered(&mut self, sheet: usize) -> Option<Rc<Covered>> {
        let &[Sel::Sheet { sheet: at, id }] = self.session.selection.as_slice() else { return None };
        let project = self.session.project.clone();
        let kind = &project.sheets.get(sheet).filter(|_| at == sheet)?.items.iter().find(|i| i.id.0 == id)?.kind;
        if !matches!(kind, sch::Kind::Blanket(_) | sch::Kind::ParameterSet(_)) {
            return None;
        }
        let key = Some((self.session.edits, sheet, id));
        if self.cover.key != key {
            let netlist = self.sheet_netlist();
            self.cover.found = blanket_at(&project, netlist, sheet, Id(id)).map(|(blanket, plan)| {
                Rc::new(Covered { ids: drawn_on(&project.sheets[sheet], netlist, sheet, blanket, &plan), plan })
            });
            self.cover.key = key;
        }
        self.cover.found.clone()
    }

    /// Light the covered nets up brightly for a moment.
    pub(super) fn cover_flash(&mut self) {
        self.cover.flash = Some(Instant::now());
    }

    /// Whether the flash is at a bright point now; asks for the next frame while it lasts.
    pub(super) fn cover_flashing(&mut self, ctx: &egui::Context) -> bool {
        let Some(gone) = self.cover.flash.map(|f| f.elapsed()) else { return false };
        if gone >= FLASH {
            self.cover.flash = None;
            return false;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        (gone.as_millis() / 150).is_multiple_of(2)
    }

    /// The Covers section of Properties.
    pub(super) fn cover_props(&mut self, ui: &mut Ui, sheet: usize) {
        let Some(cover) = self.covered(sheet) else { return };
        let plan = &cover.plan;
        let mut picked = None;
        rows::section(ui, |ui| {
            rows::heading(ui, "Covers");
            if plan.nets.is_empty() {
                rows::note(ui, "Covers no nets");
                return;
            }
            rows::row(ui, "Net Class", "", |ui| ui.label(plan.class.as_deref().unwrap_or("None")));
            for pair in plan.pairs() {
                rows::row(ui, "Differential Pair", &format!("{} and {}", pair.positive, pair.negative), |ui| ui.label(&pair.name));
            }
            rows::note(ui, &format!("{} net{}", plan.nets.len(), if plan.nets.len() == 1 { "" } else { "s" }));
            picked = plan.nets.iter().filter(|net| ui.selectable_label(false, net.as_str()).on_hover_text("Zoom to this net").clicked()).last();
        });
        if let Some(net) = picked {
            self.cover_zoom(sheet, net);
        }
    }

    /// Zoom to `net` on `sheet`, leaving the blanket selected.
    pub(super) fn cover_zoom(&mut self, sheet: usize, net: &str) {
        let project = self.session.project.clone();
        let netlist = self.sheet_netlist();
        let pins = netlist.get(net).map(|n| n.pins.as_slice()).unwrap_or_default();
        let on = |c: &sch::Component| pins.iter().any(|p| netlist.drawn_names.get(&p.designator).unwrap_or(&p.designator) == &c.designator);
        let items = &project.sheets[sheet].items;
        let mut ids: Vec<u64> = items.iter().filter(|i| netlist.nets_at(sheet, i.id).any(|n| n == net)).map(|i| i.id.0).collect();
        if ids.is_empty() {
            // Pins that touch with no wire: the parts they are on.
            ids = items.iter().filter(|i| matches!(&i.kind, sch::Kind::Component(c) if on(c))).map(|i| i.id.0).collect();
        }
        self.nav_go(sheet, ids, false, true);
    }
}

/// The objects of `sheet` that belong with a blanket: itself, its directives, and the wires, labels
/// and ports of its nets with the junctions and bus entries on those wires.
fn drawn_on(sheet: &sch::Sheet, netlist: &coppercraft_connect::Netlist, si: usize, blanket: Id, plan: &Plan) -> Vec<u64> {
    if plan.nets.is_empty() {
        return vec![];
    }
    let bl = sheet.items.iter().find_map(|i| match &i.kind {
        sch::Kind::Blanket(b) if i.id == blanket => Some(b),
        _ => None,
    });
    let on: Vec<_> = sheet.items.iter().filter(|i| netlist.nets_at(si, i.id).any(|n| plan.nets.contains(n))).collect();
    let on_wire = |p| on.iter().any(|i| matches!(&i.kind, sch::Kind::Wire { points, .. } if points.windows(2).any(|w| distance_to_segment(p, w[0], w[1]) < 1.0)));
    let more = sheet.items.iter().filter(|i| match &i.kind {
        sch::Kind::Junction { at } => on_wire(*at),
        sch::Kind::BusEntry { a, b } => on_wire(*a) || on_wire(*b),
        sch::Kind::ParameterSet(p) => bl.is_some_and(|b| coppercraft_connect::directives::sets_blanket(sheet, b, p.at)),
        _ => i.id == blanket,
    });
    on.iter().copied().chain(more).map(|i| i.id.0).collect()
}

/// Fade everything on the sheet but what the blanket covers.
pub fn dim(p: &egui::Painter, xf: &view::Xf, cache: &view::SheetCache, sheet: &sch::Sheet, cover: Option<&Covered>) {
    if let Some(c) = cover.filter(|c| !c.ids.is_empty()) {
        view::sheet_mask(p, xf, cache, sheet, &c.ids, 0xC8);
    }
}

#[cfg(test)]
mod tests {
    use super::super::DocKind;
    use super::super::tools::Click;
    use super::*;
    use coppercraft_model::geom::{Point, pt};
    use serde_json::json;

    const MIL: i64 = 25_400;

    /// Nets A and B inside a blanket, EDGE with its wire along the top edge and FAR outside.
    /// Returns the ids of the blanket, a class directive on its edge, and the four wires.
    fn board() -> (Shell, u64, u64, Vec<u64>) {
        let mut s = Shell::new(&egui::Context::default(), None);
        s.active = s.docs.iter().position(|d| d.kind == DocKind::Schematic).unwrap();
        let mut run = |id: &str, v| s.session.run(id, v).unwrap()["id"].as_u64();
        let mut wires = vec![];
        for (i, net) in ["A", "B", "EDGE", "FAR"].iter().enumerate() {
            let y = format!("{}mil", 1000 + 500 * i);
            for (x, r) in [("1300mil", 2 * i + 1), ("2000mil", 2 * i + 2)] {
                run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x, y], "designator": format!("R{r}")}));
            }
            wires.extend(run("sch.place.wire", json!({"sheet": 0, "points": [["1500mil", y], ["1800mil", y]]})));
            run("sch.place.net_label", json!({"sheet": 0, "at": ["1500mil", y], "text": net}));
        }
        let bl = run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["1000mil", "800mil"], "b": ["3000mil", "2000mil"]})).unwrap();
        let set = run("sch.place.directives.parameter_set", json!({"sheet": 0, "at": ["1000mil", "1200mil"], "params": {"ClassName": "Fast"}})).unwrap();
        s.session.selection.clear();
        (s, bl, set, wires)
    }

    fn frame(s: &mut Shell, ui: impl FnMut(&mut Shell, &mut Ui)) -> String {
        let (ctx, mut ui) = (egui::Context::default(), ui);
        let mut out = ctx.run_ui(egui::RawInput::default(), |u| ui(s, u));
        out.textures_delta.clear();
        fn texts(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => *out += &format!("{}\n", t.galley.text()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let mut said = String::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut said));
        said
    }

    const EDGE_AT: Point = pt(1000 * MIL, 1700 * MIL);

    #[test]
    fn a_selected_blanket_lights_the_members_of_its_class_and_escape_clears_it() {
        let (mut s, bl, set, wires) = board();
        let (edits, project) = (s.session.edits, s.session.project.clone());
        let undo = s.session.can_undo().map(str::to_string);
        s.tool_click(EDGE_AT, Click::Left, 5 * MIL);
        assert_eq!(s.session.selection, [Sel::Sheet { sheet: 0, id: bl }]);
        let c = s.covered(0).expect("a cover");
        assert!(wires[..2].iter().all(|w| c.ids.contains(w)) && c.ids.contains(&bl) && c.ids.contains(&set));
        assert!(!c.ids.contains(&wires[2]) && !c.ids.contains(&wires[3]), "a wire along the edge is not covered");
        // The directive on the edge shows the same.
        s.session.run("edit.select", json!({"items": [Sel::Sheet { sheet: 0, id: set }]})).unwrap();
        let by_directive = s.covered(0).expect("a cover");
        assert_eq!((&by_directive.plan.nets, &by_directive.ids), (&c.plan.nets, &c.ids));
        // Neither a selected wire nor nothing covers anything.
        s.session.run("edit.select", json!({"items": [Sel::Sheet { sheet: 0, id: wires[0] }]})).unwrap();
        assert!(s.covered(0).is_none());
        s.tool_click(EDGE_AT, Click::Left, 5 * MIL);
        assert!(s.covered(0).is_some());
        s.cancel();
        assert!(s.covered(0).is_none(), "Escape clears it");
        assert_eq!((s.session.edits, s.session.can_undo().map(str::to_string), &s.session.project), (edits, undo, &project), "only a view");

        s.session.run("pcb.update_from_schematic", json!({})).unwrap();
        let class = s.session.project.boards[0].classes.iter().find(|x| x.name == "Fast").unwrap();
        assert_eq!(c.plan.nets.iter().collect::<Vec<_>>(), class.nets.iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_double_click_flashes_the_cover_and_still_opens_properties() {
        let (mut s, bl, ..) = board();
        s.dock_requests.clear();
        s.tool_click(EDGE_AT, Click::Double, 5 * MIL);
        assert_eq!(s.session.selection, [Sel::Sheet { sheet: 0, id: bl }]);
        assert_eq!(s.dock_requests.len(), 1, "Properties opens");
        let ctx = egui::Context::default();
        assert!(s.cover_flashing(&ctx));
        s.cover.flash = Instant::now().checked_sub(FLASH);
        assert!(!s.cover_flashing(&ctx) && s.cover.flash.is_none(), "the flash ends");
    }

    #[test]
    fn properties_lists_the_covered_nets_and_a_net_zooms() {
        let (mut s, bl, ..) = board();
        s.tool_click(EDGE_AT, Click::Left, 5 * MIL);
        let said = frame(&mut s, |s, ui| s.cover_props(ui, 0));
        assert!(said.contains("Net Class\n") && said.contains("\nFast\n") && said.contains("2 nets") && said.contains("\nA\n") && !said.contains("EDGE"), "{said}");
        let edits = s.session.edits;
        s.cover_zoom(0, "B");
        let centre = s.docs[s.active].centre;
        assert!((centre.y - 1500.0).abs() < 100.0, "{centre:?}");
        assert_eq!((s.session.selection.as_slice(), s.session.edits), ([Sel::Sheet { sheet: 0, id: bl }].as_slice(), edits), "the blanket stays selected");
        let bare = s.session.run("sch.place.directives.blanket", json!({"sheet": 0, "a": ["7000mil", "800mil"], "b": ["8000mil", "2000mil"]})).unwrap();
        s.session.run("edit.select", json!({"items": [{"in": "sheet", "sheet": 0, "id": bare["id"]}]})).unwrap();
        assert!(frame(&mut s, |s, ui| s.cover_props(ui, 0)).contains("Covers no nets"));
        assert!(s.covered(0).unwrap().ids.is_empty(), "an empty blanket dims nothing");
    }
}
