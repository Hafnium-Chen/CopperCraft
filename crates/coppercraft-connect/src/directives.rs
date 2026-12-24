//! What a directive (Parameter Set) belongs to when its tip is not exactly on a line: Altium's
//! sheets hold tips a few mil off the blanket they set, and tips and net labels a rounding error
//! off their wire.

use super::{Segs, entry_point, on, port_ends};
use coppercraft_model::geom::{Point, distance_to_segment};
use coppercraft_model::sch::{Blanket, Kind, Sheet};

/// How far off a blanket's outline a directive still sets the blanket (10 mil). LimeSDR-USB 1v4 has
/// directives up to 7.7 mil off that Altium applied to its board, and none from there to 15 mil.
const BLANKET_REACH: f64 = 254_000.0;
/// How far off a wire a directive, a net label or another wire's end is still on it (0.02 mil, the
/// rounding of Altium's coordinates). In the same design Altium joins labels 33 nm off and wire
/// ends 275 nm off, and leaves a directive 2.9 mil off.
pub const WIRE_REACH: f64 = 508.0;

fn off_line(points: &[Point], at: Point) -> f64 {
    points.windows(2).map(|w| distance_to_segment(at, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

fn off_edge(blanket: &Blanket, at: Point) -> f64 {
    let ends = [blanket.points.last(), blanket.points.first()].map(|p| p.copied().unwrap_or_default());
    if blanket.points.is_empty() { f64::INFINITY } else { off_line(&blanket.points, at).min(off_line(&ends, at)) }
}

/// Whether `at` is a point of a net or bus, so a directive there is the net's.
fn on_net(sheet: &Sheet, at: Point) -> bool {
    sheet.items.iter().any(|i| match &i.kind {
        Kind::Wire { points, .. } => off_line(points, at) <= WIRE_REACH,
        Kind::Bus { points, .. } => off_line(points, at) < 1.0,
        Kind::NetLabel(l) => l.at == at,
        Kind::PowerPort(p) => p.at == at,
        Kind::Port(p) => port_ends(p).contains(&at),
        Kind::SheetSymbol(s) => s.entries.iter().any(|e| entry_point(s, e) == at),
        Kind::Component(c) => c.symbol.pins.iter().any(|p| (p.part == 0 || p.part == c.part) && c.placement.apply(p.hot()) == at),
        _ => false,
    })
}

/// Whether a directive with its tip `at` sets `blanket`: on its outline, or a little off it when
/// no net is there and no other blanket is nearer.
pub fn sets_blanket(sheet: &Sheet, blanket: &Blanket, at: Point) -> bool {
    let d = off_edge(blanket, at);
    d < 1.0 || d <= BLANKET_REACH && !on_net(sheet, at) && !sheet.items.iter().any(|i| matches!(&i.kind, Kind::Blanket(b) if off_edge(b, at) < d))
}

/// Whether a directive with its tip `at` sets any blanket of `sheet`.
pub fn sets_a_blanket(sheet: &Sheet, at: Point) -> bool {
    sheet.items.iter().any(|i| matches!(&i.kind, Kind::Blanket(b) if sets_blanket(sheet, b, at)))
}

/// The nearest wire within rounding of `at`.
pub(super) fn near_wire(wires: &Segs, at: Point) -> Option<usize> {
    let near = wires.near(at).into_iter().map(|(n, a, b)| (distance_to_segment(at, a, b), n)).filter(|s| s.0 <= WIRE_REACH);
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1)
}

/// Join each net label and directive in `tips` (its node and point) that touches nothing to the
/// nearest wire within rounding of it.
pub(super) fn join_near_wires(tips: &[(usize, Point)], points: &[(usize, Point)], wires: &Segs, mut join: impl FnMut(usize, usize)) {
    for &(n, at) in tips {
        let Some(m) = near_wire(wires, at) else { continue };
        let touches = wires.near(at).iter().any(|&(_, a, b)| on(at, a, b)) || points.iter().any(|&(k, p)| p == at && !tips.iter().any(|t| t.0 == k));
        if !touches {
            join(n, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use coppercraft_model::geom::pt;
    use coppercraft_model::sch::{Blanket, Component, Item, Kind, ParameterSet, Sheet};
    use coppercraft_model::{Id, Param, Project};

    const MIL: i64 = 25_400;

    fn sheet(kinds: Vec<Kind>) -> Sheet {
        let items = kinds.into_iter().enumerate().map(|(i, kind)| Item { id: Id(i as u64 + 1), origin: None, style: Default::default(), kind }.into()).collect();
        Sheet { name: "Main".into(), items, ..Default::default() }
    }
    fn blanket(x: i64) -> Kind {
        Kind::Blanket(Blanket { points: vec![pt(x, 0), pt(x + 1000 * MIL, 0), pt(x + 1000 * MIL, 1000 * MIL), pt(x, 1000 * MIL)], ..Default::default() })
    }
    fn wire(y: i64) -> Kind {
        Kind::Wire { points: vec![pt(-500 * MIL, y), pt(-4 * MIL, y)], style: Default::default() }
    }
    fn sets(s: &Sheet, x: i64, y: i64) -> Vec<u64> {
        s.items.iter().filter(|i| matches!(&i.kind, Kind::Blanket(b) if super::sets_blanket(s, b, pt(x, y)))).map(|i| i.id.0).collect()
    }

    #[test]
    fn a_directive_a_few_mil_off_a_blanket_sets_the_nearest_one_unless_it_is_on_a_net() {
        let s = sheet(vec![blanket(0), blanket(1012 * MIL), wire(500 * MIL)]);
        assert_eq!(sets(&s, 0, 300 * MIL), [1], "on the edge");
        assert_eq!(sets(&s, -77 * MIL / 10, 300 * MIL), [1], "LimeSDR-USB has one 7.7 mil off");
        assert_eq!(sets(&s, -15 * MIL, 300 * MIL), [0; 0], "too far");
        assert_eq!(sets(&s, 1004 * MIL, 300 * MIL), [1]);
        assert_eq!(sets(&s, 1008 * MIL, 300 * MIL), [2]);
        assert_eq!(sets(&s, -4 * MIL, 500 * MIL), [0; 0], "on a wire's end");
    }

    #[test]
    fn a_directive_or_net_label_a_rounding_error_off_a_wire_is_on_its_net() {
        let on = |label_dy: i64, dy: i64| {
            let mut s = sheet(vec![wire(0)]);
            let label = coppercraft_model::sch::Label { at: pt(-300 * MIL, label_dy), text: "RF".into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() };
            let set = ParameterSet { at: pt(-200 * MIL, dy), angle: 0.0, name: String::new(), params: vec![Param { name: "ClassName".into(), value: "RF".into() }], ..Default::default() };
            // A resistor pin at the wire's end, so the net has a pin.
            let part = coppercraft_parts::Library::default().get("RES-0603").unwrap().clone();
            let mut c = Component { designator: "R1".into(), part: 1, part_count: 1, placement: Default::default(), symbol: part.symbol, lib_ref: part.id, description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
            c.placement.at = pt(-4 * MIL, 0) - c.symbol.pins[0].hot();
            for (id, kind) in [(7, Kind::Component(c)), (8, Kind::NetLabel(label)), (9, Kind::ParameterSet(set))] {
                s.items.push(Item { id: Id(id), origin: None, style: Default::default(), kind }.into());
            }
            let mut p = Project::new("t");
            p.sheets.push(s.into());
            let n = crate::netlist(&p);
            (n.directives.get(&(0, Id(9))).cloned(), n.net_of("R1", "1").is_some_and(|n| n == "RF"), n.loose_labels.is_empty())
        };
        let rf = || Some("RF".to_string());
        assert_eq!(on(0, 0), (rf(), true, true));
        assert_eq!(on(0, 33), (rf(), true, true));
        assert_eq!(on(33, 0), (rf(), true, true), "LimeSDR-USB's TXRF1_2BB_P label");
        assert_eq!(on(33, 33), (rf(), true, true));
        assert_eq!(on(0, 29 * MIL / 10), (None, true, true), "Altium leaves one 2.9 mil off");
        assert_eq!(on(29 * MIL / 10, 0), (None, false, false), "a label that far off names nothing");
    }

    /// LimeSDR-USB 1v4 puts its DDR2 data and address nets in classes with a directive on each bus.
    #[test]
    fn a_directive_on_a_bus_gives_its_parameters_to_every_net_in_the_bus() {
        let build = |bus: &str, tip_y: i64| {
            let mut s = sheet(vec![Kind::Bus { points: vec![pt(0, 0), pt(0, 3000 * MIL), pt(1000 * MIL, 3000 * MIL)], style: Default::default() }]);
            let mut push = |kind| s.items.push(Item { id: Id(s.items.len() as u64 + 1), origin: None, style: Default::default(), kind }.into());
            let label = |x, y, text: &str| Kind::NetLabel(coppercraft_model::sch::Label { at: pt(x, y), text: text.into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() });
            // Three resistors on nets D0, D1 and D9; only the first two are in the bus.
            for (i, net) in ["D0", "D1", "D9"].into_iter().enumerate() {
                let y = 500 * MIL * (i as i64 + 1);
                let part = coppercraft_parts::Library::default().get("RES-0603").unwrap().clone();
                let hot = part.symbol.pins[0].hot();
                push(Kind::Component(Component { designator: format!("R{}", i + 1), part: 1, part_count: 1, placement: coppercraft_model::geom::Placement { at: pt(600 * MIL - hot.x, y - hot.y), rotation: 0.0, mirror: false }, symbol: part.symbol, lib_ref: part.id, description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() }));
                push(Kind::Wire { points: vec![pt(100 * MIL, y), pt(600 * MIL, y)], style: Default::default() });
                push(Kind::BusEntry { a: pt(100 * MIL, y), b: pt(0, y - 100 * MIL) });
                push(label(200 * MIL, y, net));
            }
            // The name is on the far leg of the bus.
            push(label(500 * MIL, 3000 * MIL, bus));
            push(Kind::ParameterSet(ParameterSet { at: pt(0, tip_y), angle: 0.0, name: String::new(), params: vec![Param { name: "ClassName".into(), value: "DQ".into() }], ..Default::default() }));
            let mut p = Project::new("T");
            p.sheets.push(s.into());
            crate::netlist(&p)
        };
        let in_class = |n: &crate::Netlist| n.params.iter().filter(|(_, p)| coppercraft_model::param(p, "ClassName") == Some("DQ")).map(|(n, _)| n.clone()).collect::<Vec<_>>();
        let n = build("D[0..2]", 2500 * MIL);
        assert_eq!((in_class(&n), n.warnings.len()), (vec!["D0".to_string(), "D1".into()], 0), "{:?}", n.warnings);
        assert_eq!(in_class(&build("D[2..0]", 2500 * MIL)).len(), 2, "written high to low");
        // A bus with no range names no nets, and a tip off the bus is on nothing.
        for n in [build("DATA", 2500 * MIL), build("D[0..2]", 3500 * MIL)] {
            assert_eq!((in_class(&n).len(), n.warnings.len()), (0, 1), "{:?}", n.warnings);
        }
    }
}
