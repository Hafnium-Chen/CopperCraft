//! What each tool holds to and lines up with, on boards and on sheets.

use super::super::DocKind;
use super::super::areas::Area;
use super::super::tools::Click;
use super::*;
use coppercraft_model::geom::pt;
use serde_json::json;

const MM: Coord = 1_000_000;
/// Off every grid.
const OFF: Coord = 12_345;

/// A window on its first board or sheet, zoomed so that guides pull from `reach`.
fn shell(kind: DocKind, reach: Coord) -> Shell {
    let mut s = Shell::new(&egui::Context::default(), None);
    s.active = s.docs.iter().position(|d| d.kind == kind).unwrap();
    (s.lining.reach, s.lining.span) = (reach, 40 * reach);
    s
}

fn board() -> Shell {
    shell(DocKind::Pcb, 200_000)
}

fn via(s: &mut Shell, at: Point) -> u64 {
    s.session.run("pcb.place.via", json!({"board": 0, "at": [at.x, at.y], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap()["id"].as_u64().unwrap()
}

fn part(s: &mut Shell, name: &str, at: Point) -> u64 {
    s.session.run("pcb.place.footprint", json!({"board": 0, "part": "RES-0603", "at": [at.x, at.y], "designator": name})).unwrap()["id"].as_u64().unwrap()
}

fn on_grid(p: Point) -> bool {
    sch_snap::snap(p, super::super::board_props::step()) == p
}

/// The tools that draw a straight-edged shape with these corners already down.
fn drawing(points: Vec<Point>) -> Vec<Tool> {
    vec![
        Tool::Shape { points: points.clone(), rect: false },
        Tool::Pour { points: points.clone() },
        Tool::Area { kind: Area::Region, points: points.clone() },
        Tool::Edit(Edit::Draw { kind: Draw::Slot, pts: points }),
    ]
}

#[test]
fn a_drawn_edge_holds_the_angle_and_shift_space_changes_it() {
    let mut s = board();
    let from = pt(10 * MM, 10 * MM);
    for tool in drawing(vec![from]) {
        s.tool = tool;
        s.lining.hold = Hold::Eighths;
        let at = |s: &Shell, x, y| s.tool_line(pt(x, y), 1_000).0 - from;
        let flat = at(&s, 15 * MM + OFF, 10 * MM + 900_000);
        assert!(flat.y == 0 && flat.x > 4 * MM, "{flat:?}");
        let slope = at(&s, 15 * MM + OFF, 14 * MM + 600_000);
        assert!(slope.x == slope.y && slope.x > 4 * MM, "{slope:?}");
        assert!(s.hold_key("edit.cycle_corner_mode"));
        assert_eq!(s.lining.hold, Hold::Quarters);
        let square = at(&s, 15 * MM + OFF, 14 * MM + 600_000);
        assert_eq!(square.y, 0);
        s.hold_key("edit.cycle_corner_mode");
        let any = at(&s, 15 * MM + OFF, 13 * MM + OFF);
        assert!(any.x != any.y && any.y != 0 && on_grid(from + any), "{any:?}");
        assert!(!s.hold_key("edit.undo"), "only its own key");
    }
    s.tool = Tool::Via;
    assert!(!s.hold_key("edit.cycle_corner_mode"), "a via has no edge to hold");
}

#[test]
fn a_corner_meets_the_first_one_square_and_closes_on_it() {
    let mut s = board();
    let first = pt(10 * MM + OFF, 10 * MM + OFF);
    let last = pt(20 * MM, 18 * MM);
    s.tool = Tool::Pour { points: vec![first, pt(20 * MM, 10 * MM + OFF), last] };
    let (at, guides) = s.tool_line(pt(first.x + 90_000, last.y + 50_000), 1_000);
    assert_eq!(at, pt(first.x, last.y));
    assert!(!guides.is_empty(), "with the line that shows it");
    assert_eq!(s.tool_line(first + pt(80_000, -70_000), 1_000).0, first);
    // An open line has nothing to close.
    s.tool = Tool::Edit(Edit::Draw { kind: Draw::Slot, pts: vec![first, last] });
    assert_ne!(s.tool_line(pt(first.x + 90_000, last.y + 7 * MM), 1_000).0.x, first.x);
}

#[test]
fn drawing_and_vias_line_up_with_what_is_near_and_ctrl_is_free() {
    let mut s = board();
    let other = pt(12 * MM + OFF, 12 * MM + OFF);
    via(&mut s, other);
    let raw = pt(15 * MM, other.y + 60_000);
    s.tool = Tool::Via;
    let (at, guides) = s.tool_line(raw, 1_000);
    assert_eq!(at.y, other.y);
    assert_eq!(guides.len(), 1);
    // The object under the pointer comes before a guide.
    assert_eq!(s.tool_line(other + pt(90_000, 50_000), 1_000), (other, vec![]));
    s.tool = Tool::Shape { points: vec![], rect: true };
    assert_eq!(s.tool_line(raw, 1_000).0.y, other.y);
    // The click puts it where the picture shows it.
    s.tool = Tool::Via;
    s.tool_click(raw, Click::Left, 1_000);
    assert!(s.session.project.boards[0].items.iter().any(|i| matches!(&i.kind, pcb::Kind::Via(v) if v.at == at)));
    s.opts.ctrl = true;
    assert_eq!(s.tool_line(raw, 1_000), (raw, vec![]));
    s.opts.ctrl = false;
    s.lining.reach = 0;
    let (at, guides) = s.tool_line(pt(16 * MM + OFF, other.y + 60_000), 1_000);
    assert!(on_grid(at) && guides.is_empty(), "nothing to line up with, then the grid");
}

#[test]
fn a_track_lines_up_only_with_its_own_net() {
    let mut s = board();
    let at = |net: u32, y: Coord| pcb::Item { id: Id(9_000 + net as u64), origin: None, net: Some(pcb::NetId(net)), kind: pcb::Kind::Via(pcb::Via { at: pt(12 * MM + OFF, y), diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() }) };
    let b = &mut *s.session.project.boards[0];
    b.nets = ["A", "B"].map(|n| pcb::Net { name: n.into() }).to_vec();
    b.items.extend([at(0, 12 * MM + OFF).into(), at(1, 16 * MM + OFF).into()]);
    s.tool = Tool::Route { points: vec![pt(5 * MM, 5 * MM)], net: Some("A".into()), layer: 0 };
    assert_eq!(s.tool_line(pt(15 * MM, 12 * MM + 60_000), 1_000).0.y, 12 * MM + OFF);
    let (other, guides) = s.tool_line(pt(15 * MM, 16 * MM + 60_000), 1_000);
    assert!(on_grid(other) && guides.is_empty(), "{other:?}");
}

/// A route on net A with its own copper about: a long pad turned 30 degrees, a track, and a via of
/// net B close beside the pad (#698).
#[test]
fn a_track_being_routed_lands_on_its_own_net_first() {
    let mut s = board();
    let item = |id: u64, net: u32, kind: pcb::Kind| pcb::Item { id: Id(id), origin: None, net: Some(pcb::NetId(net)), kind }.into();
    let via = |at: Point| pcb::Kind::Via(pcb::Via { at, diameter: 600_000, hole: 300_000, from: pcb::Layer::Copper(0), to: pcb::Layer::Copper(1), mask: Default::default() });
    let track = |layer: u8, y: Coord| pcb::Kind::Track { layer: pcb::Layer::Copper(layer), a: pt(30 * MM + OFF, y), b: pt(40 * MM + OFF, y), width: 250_000 };
    let middle = pt(20 * MM + OFF, 10 * MM + OFF);
    let corner = middle + pt(1_900_000, 400_000).rotated(30.0);
    let pad = pcb::Pad { name: "1".into(), at: middle, angle: 30.0, layer: pcb::Layer::Copper(0), shape: pcb::PadShape::Rect, size: pt(4 * MM, MM), bottom: None, mid: None, expansion: Default::default(), hole: None, net: Some(pcb::NetId(0)) };
    let b = &mut *s.session.project.boards[0];
    b.nets = ["A", "B"].map(|n| pcb::Net { name: n.into() }).to_vec();
    // The start is a via of A; B's via is nearer to the pad's corner than the pad's middle is.
    b.items.extend([item(9_001, 0, via(pt(5 * MM, 5 * MM))), item(9_002, 0, pcb::Kind::Pad(pad)), item(9_003, 1, via(corner + pt(250_000, 0))), item(9_004, 0, track(0, 10 * MM + OFF)), item(9_005, 0, track(1, 20 * MM + OFF))]);
    s.session.edits += 1;
    s.tool = Tool::Route { points: vec![], net: None, layer: 0 };
    s.tool_click(pt(5 * MM, 5 * MM), Click::Left, 1_000);
    assert!(s.live.is_some(), "a route on A");
    let a = Some(Some("A".to_string()));
    let on_track = pt(34 * MM + 7_000, 10 * MM + OFF);
    for (raw, want, why) in [
        (corner, middle, "over the pad's corner, with B's via nearer"),
        (pt(30 * MM + OFF - 80_000, 10 * MM + OFF + 60_000), pt(30 * MM + OFF, 10 * MM + OFF), "near a track's end, off the grid"),
        (on_track + pt(0, 90_000), on_track, "along a track"),
    ] {
        assert_eq!((s.board_snap(raw, 1_000), s.route_target(raw, 1_000)), ((want, a.clone()), Some(want)), "{why}");
    }
    // The track on the other layer is not under this one, and nothing else is near.
    let other = pt(34 * MM + 7_000, 20 * MM + OFF + 90_000);
    assert_eq!(s.route_target(other, 1_000), None);
    // Ctrl leaves the grid, and still lands on copper.
    assert!(s.board_snap(other, 1_000).0 != other);
    s.opts.ctrl = true;
    assert_eq!(s.board_snap(other, 1_000), (other, None));
    assert_eq!(s.board_snap(corner, 1_000), (middle, a));
    s.opts.ctrl = false;
    // The click on the pad's corner ends the route in the pad's middle.
    s.tool_click(corner, Click::Left, 1_000);
    assert!(s.live.is_none(), "the route ended");
    assert!(s.session.project.boards[0].items.iter().any(|i| matches!(&i.kind, pcb::Kind::Track { a, b, .. } if *a == middle || *b == middle)), "a track ends there");
}

#[test]
fn a_part_lines_up_by_its_box_and_at_equal_gaps() {
    let mut s = board();
    let (a, b) = (pt(10 * MM, 10 * MM + OFF), pt(14 * MM, 10 * MM + OFF));
    let (_, id) = (part(&mut s, "R1", a), part(&mut s, "R2", b));
    let third = part(&mut s, "R3", pt(30 * MM, 30 * MM));
    let home = pt(30 * MM, 30 * MM);
    let to = pt(18 * MM + 40_000, 10 * MM + 90_000);
    let (by, guides) = s.board_drag_line(&[Id(third)], home, to, sch_snap::snap(to - home, super::super::board_props::step()));
    assert_eq!(home + by, pt(18 * MM, 10 * MM + OFF));
    assert!(guides.iter().any(|g| g.gap.is_some()) && guides.iter().any(|g| g.gap.is_none()), "{guides:?}");
    // It never lines up with itself.
    let nudge = pt(150_000, 7 * MM);
    let alone = s.board_drag_line(&[Id(id), Id(third)], home, home + nudge, Point::ZERO).1;
    assert!(alone.iter().all(|g| g.a.y != home.y), "{alone:?}");
    // Placing one works the same.
    s.pick_part("RES-0603".into());
    s.lining.reach = 200_000;
    let (at, guides) = s.tool_line(to, 1_000);
    assert!(!guides.is_empty());
    assert_eq!(s.board_part_origin("RES-0603", 0.0, at).y, a.y);
}

#[test]
fn a_dragged_track_does_not_jump_to_the_edge_of_a_pour() {
    let mut s = board();
    let (y, edge) = (30 * MM, 33 * MM + OFF);
    let id = 9_000;
    let kind = pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(30 * MM, y), b: pt(36 * MM, y), width: 200_000 };
    s.session.project.boards[0].items.push(pcb::Item { id: Id(id), origin: None, net: None, kind }.into());
    s.session.project.boards[0].nets = vec![pcb::Net { name: "GND".into() }];
    s.session.run("pcb.pour.add", json!({"board": 0, "net": "GND", "layer": "top", "points": [[28 * MM, 25 * MM], [40 * MM, 25 * MM], [40 * MM, edge], [28 * MM, edge]]})).unwrap();
    let from = pt(33 * MM, y);
    let sweep = |s: &Shell| (1..80).map(|k| {
        let by = pt(0, k * 50_000);
        s.board_drag_line(&[Id(id)], from, from + by, sch_snap::snap(by, super::super::board_props::step())).0
    }).collect::<Vec<_>>();
    let poured = sweep(&s);
    let b = &mut *s.session.project.boards[0];
    b.items.retain(|i| !matches!(i.kind, pcb::Kind::Pour(_)));
    assert_eq!(poured, sweep(&s));
}

#[test]
fn a_dragged_part_is_shown_and_dropped_on_the_guide() {
    let mut s = board();
    let (fixed, home) = (pt(10 * MM, 10 * MM + OFF), pt(30 * MM, 30 * MM));
    part(&mut s, "R1", fixed);
    let id = part(&mut s, "R2", home);
    s.session.run("edit.select", json!({"items": [Sel::Board { board: 0, id }]})).unwrap();
    let end = pt(20 * MM + 40_000, 10 * MM + 90_000);
    let place = |b: &pcb::Board| b.components.iter().find(|c| c.id.0 == id).unwrap().placement.at;
    s.drag_begin(home, 1_000);
    s.drag_preview(end);
    let shown = place(&s.drag_view.as_ref().unwrap().1.boards[0]);
    s.drag_end(end);
    assert_eq!((shown, shown.y), (place(&s.session.project.boards[0]), fixed.y));
}

const MIL: Coord = 25_400;
const G: Coord = 100 * MIL;

fn sheet_with(items: &[(&str, serde_json::Value)]) -> Shell {
    let mut s = shell(DocKind::Schematic, 30 * MIL);
    for (cmd, v) in items {
        s.session.run(cmd, v.clone()).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    }
    s
}

#[test]
fn sheet_drawings_hold_angles_and_leave_the_grid_for_a_guide() {
    let mut s = sheet_with(&[("sch.place.text", json!({"sheet": 0, "at": [20 * G, 20 * G + 13 * MIL], "text": "Note"}))]);
    let sheet = s.session.project.sheets[0].clone();
    let mark = view::sheet_item_box(sheet.items.last().unwrap());
    s.dispatch("sch.place.drawing_tools.polygon");
    let raw = pt(mark.max.x + 5 * G, mark.min.y + 6 * MIL);
    let (at, guides) = s.sch_line(raw);
    assert_eq!(at.y, mark.min.y);
    assert!(!guides.is_empty());
    let Some(SchTool::Draw { points, .. }) = &mut s.st.tool else { panic!("the polygon tool") };
    points.push(pt(60 * G, 60 * G));
    let d = s.sch_line(pt(70 * G + 7 * MIL, 68 * G)).0 - pt(60 * G, 60 * G);
    assert!(d.x == d.y && d.x > 0, "{d:?}");
    assert!(s.hold_name().is_some());
    s.ssnap.axes = false;
    let Some(SchTool::Draw { points, .. }) = &mut s.st.tool else { panic!() };
    points.clear();
    assert_eq!(s.sch_line(raw), (sch_snap::snap(raw, viewcmds::sheet_step()), vec![]));
}

#[test]
fn sheet_parts_line_up_but_stay_on_the_grid_and_wires_do_not() {
    let r = |d: &str, x: Coord, y: Coord| ("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": [x * G, y * G], "designator": d}));
    let mut s = sheet_with(&[r("R1", 20, 20), r("R2", 28, 35)]);
    let sheet = s.session.project.sheets[0].clone();
    let id = sheet.items.iter().find(|i| matches!(&i.kind, sch::Kind::Component(c) if c.designator == "R2")).unwrap().id;
    let by = pt(3 * MIL, -15 * G + 20 * MIL);
    let (d, guides) = s.sheet_drag_line(&sheet, &[id], by, sch_snap::snap(by, G));
    assert_eq!(d, pt(0, -15 * G));
    assert!(!guides.is_empty());
    let step = viewcmds::sheet_step();
    for x in 0..8 {
        let by = pt(-(4 * G) + x * 17 * MIL, -15 * G + x * 13 * MIL);
        let d = s.sheet_drag_line(&sheet, &[id], by, sch_snap::snap(by, step)).0;
        assert_eq!(sch_snap::snap(d, step), d, "a part stays on the grid");
    }
    s.tool = Tool::Wire { points: vec![] };
    s.st.tool = None;
    let raw = pt(28 * G + 5 * MIL, 20 * G + 20 * MIL);
    assert_eq!(s.sheet_line(&sheet, raw, sch_snap::snap(raw, step)), (sch_snap::snap(raw, step), vec![]));
}
