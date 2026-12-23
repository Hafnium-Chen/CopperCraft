//! What a directive (Parameter Set) belongs to when its tip is not exactly on a line: Altium's
//! sheets hold tips a few mil off the blanket they set, and tips a rounding error off their wire.

use super::{entry_point, on, port_ends};
use coppercraft_model::geom::{Point, distance_to_segment};
use coppercraft_model::sch::{Blanket, Kind, Sheet};

/// How far off a blanket's outline a directive still sets the blanket (10 mil). LimeSDR-USB 1v4 has
/// directives up to 7.7 mil off that Altium applied to its board, and none from there to 15 mil.
const BLANKET_REACH: f64 = 254_000.0;
/// How far off a wire a directive still sets its net (0.01 mil, the rounding of Altium's
/// coordinates). In the same design 33 nm off counts and 2.9 mil off does not.
const WIRE_REACH: f64 = 254.0;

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

/// Join each directive in `tips` (its node and tip) that touches nothing to the nearest wire within
/// rounding of it.
pub(super) fn join_near_wires(tips: &[(usize, Point)], points: &[(usize, Point)], segs: &[(usize, Point, Point)], mut join: impl FnMut(usize, usize)) {
    let tip = |n: usize| tips.iter().any(|t| t.0 == n);
    for &(n, at) in tips {
        if points.iter().any(|&(m, p)| p == at && !tip(m)) || segs.iter().any(|&(_, a, b)| on(at, a, b)) {
            continue;
        }
        let near = segs.iter().map(|&(m, a, b)| (distance_to_segment(at, a, b), m)).filter(|s| s.0 <= WIRE_REACH);
        if let Some((_, m)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) {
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
    fn a_directive_a_rounding_error_off_a_wire_is_on_its_net() {
        let on = |dy: i64| {
            let mut s = sheet(vec![wire(0)]);
            let label = coppercraft_model::sch::Label { at: pt(-300 * MIL, 0), text: "RF".into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() };
            let set = ParameterSet { at: pt(-200 * MIL, dy), angle: 0.0, name: String::new(), params: vec![Param { name: "ClassName".into(), value: "RF".into() }], hidden: vec![] };
            // A resistor pin at the wire's end, so the net has a pin.
            let part = coppercraft_parts::Library::default().get("RES-0603").unwrap().clone();
            let mut c = Component { designator: "R1".into(), part: 1, part_count: 1, placement: Default::default(), symbol: part.symbol, lib_ref: part.id, description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
            c.placement.at = pt(-4 * MIL, 0) - c.symbol.pins[0].hot();
            for (id, kind) in [(7, Kind::Component(c)), (8, Kind::NetLabel(label)), (9, Kind::ParameterSet(set))] {
                s.items.push(Item { id: Id(id), origin: None, style: Default::default(), kind }.into());
            }
            let mut p = Project::new("t");
            p.sheets.push(s.into());
            crate::netlist(&p).directives.get(&(0, Id(9))).cloned()
        };
        assert_eq!(on(0).as_deref(), Some("RF"));
        assert_eq!(on(33).as_deref(), Some("RF"));
        assert_eq!(on(29 * MIL / 10), None, "Altium leaves one 2.9 mil off");
    }
}
