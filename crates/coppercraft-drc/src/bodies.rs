//! Altium's Component Clearance in 3D: component bodies must not touch each other (closer than
//! the rule's gap sideways and its vertical gap in height), and must not hang over the board
//! edge. The bodies come from the 3D view (coppercraft-3d), as convex outlines with their height ranges.

use super::fab::{at_edge, outline_ring};
use super::*;

/// One side of a component body: its outline seen from above and the heights it spans (nm, the
/// board's bottom face at 0). A through-hole part has one above the board and one for the leads
/// under it.
#[derive(Debug, Clone)]
pub struct BodyShape {
    /// Index into the board's components.
    pub component: usize,
    pub hull: Vec<Point>,
    pub z: (Coord, Coord),
}

/// Body against body and body against the board edge. Pairs and parts `found` already reports
/// (overlapping courtyards, parts off the board) are not reported again.
pub fn body_clearance(board: &Board, bodies: &[BodyShape], found: &[Violation]) -> Vec<Violation> {
    let mut rules = effective_rules(board);
    for r in rules.iter_mut().filter(|r| r.get("DRCCHECK") == Some("FALSE")) {
        r.set_enabled(false);
    }
    let mut of = rules.iter().filter(|r| r.kind() == RuleKind::ComponentClearance).peekable();
    let off = of.peek().is_some() && of.all(|r| !r.enabled());
    let mut out = vec![];
    let named = |v: &Violation, kind: Kind, d: &str| v.kind == kind && v.items.iter().any(|i| matches!(i, ItemRef::Part { designator, .. } if designator == d));
    let info = |c: &Component| Info { kind: ObjectKind::Component, net: None, classes: vec![], component: Some(c.designator.clone()), footprint: Some(c.footprint.name.clone()), layer: Some(if c.placement.mirror { "Bottom Layer" } else { "Top Layer" }.into()), polygon: None, name: None, hole: None };
    let geos: Vec<Geo> = bodies.iter().map(|b| Geo::polygon(vec![b.hull.clone()])).collect();
    // Only pairs whose boxes come within the widest gap of any rule can break one: sweep the
    // boxes left to right instead of trying every pair, then keep the pairs in their old order.
    let widest = rules.iter().filter(|r| r.kind() == RuleKind::ComponentClearance).filter_map(|r| r.length("GAP")).map(|l| l.0).max().unwrap_or(0).max(0);
    let mut by_x: Vec<usize> = (0..bodies.len()).collect();
    by_x.sort_by_key(|&i| geos[i].bbox.min.x);
    let mut pairs = vec![];
    for (k, &i) in by_x.iter().enumerate() {
        let reach = geos[i].bbox.inflate(widest);
        for &j in &by_x[k + 1..] {
            if geos[j].bbox.min.x > reach.max.x {
                break;
            }
            if reach.intersects(&geos[j].bbox) {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    let reported: HashSet<(&str, &str)> = found.iter().filter(|v| v.kind == Kind::ComponentClearance).flat_map(|v| {
        let names: Vec<&str> = v.items.iter().filter_map(|i| match i { ItemRef::Part { designator, .. } => Some(designator.as_str()), _ => None }).collect();
        names.iter().flat_map(|&a| names.iter().map(move |&b| (a, b))).collect::<Vec<_>>()
    }).collect();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for (i, j) in pairs {
        let (a, b) = (&bodies[i], &bodies[j]);
        {
            let (ca, cb) = (&board.components[a.component], &board.components[b.component]);
            if off || a.component == b.component || seen.contains(&(a.component, b.component)) {
                continue;
            }
            if reported.contains(&(ca.designator.as_str(), cb.designator.as_str())) {
                continue;
            }
            let (ia, ib) = (info(ca), info(cb));
            let rule = applicable(&rules, &RuleKind::ComponentClearance, &ia, Some(&ib));
            let gap = rule.and_then(|r| r.length("GAP")).map_or(0, |l| l.0);
            // No vertical gap means Altium's "Infinite": parts are never apart in height.
            let vgap = rule.and_then(|r| r.length("VERTICALGAP")).map_or(Coord::MAX, |l| l.0);
            // Apart in height (a part under another's overhang, or the other side of the board).
            let dz = (a.z.0 - b.z.1).max(b.z.0 - a.z.1);
            if dz as f64 + SLACK >= vgap as f64 && dz >= 0 {
                continue;
            }
            if !geos[i].bbox.inflate(gap).intersects(&geos[j].bbox) {
                continue;
            }
            let (d, at) = distance(&geos[i], &geos[j]);
            if d > TOUCH && d + SLACK >= gap as f64 {
                continue;
            }
            seen.insert((a.component, b.component));
            let what = if d <= TOUCH { "touch".to_string() } else { format!("are {:.3} mm apart", to_mm(d.round() as Coord)) };
            let name = rule.map_or_else(|| format!("ComponentClearance {}", mm_str(gap)), |r| label(r, &mm_str(gap)));
            let message = format!("{name}: the 3D bodies of {} and {} {what}: move one of them (pcb.component.place)", ca.designator, cb.designator);
            let items = vec![ItemRef::Part { designator: ca.designator.clone(), id: Id(0) }, ItemRef::Part { designator: cb.designator.clone(), id: Id(0) }];
            out.push(Violation { kind: Kind::ComponentClearance, message, at, items });
        }
    }
    let ring = outline_ring(board);
    if ring.len() >= 3 {
        let mut done: HashSet<usize> = HashSet::new();
        for b in bodies {
            let c = &board.components[b.component];
            if at_edge(c) || done.contains(&b.component) || found.iter().any(|v| named(v, Kind::ComponentOffBoard, &c.designator)) {
                continue;
            }
            let Some(at) = b.hull.iter().find(|p| !coppercraft_geom::ring_contains(&ring, **p)) else { continue };
            done.insert(b.component);
            let message = format!("the 3D body of {} overhangs the board edge: move it onto the board (pcb.component.place), or grow the outline", c.designator);
            out.push(Violation { kind: Kind::ComponentOffBoard, message, at: *at, items: vec![ItemRef::Part { designator: c.designator.clone(), id: Id(0) }] });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: Coord, y: Coord, s: Coord) -> Vec<Point> {
        vec![pt(x, y), pt(x + s, y), pt(x + s, y + s), pt(x, y + s)]
    }

    fn board(n: usize) -> Board {
        let mut b = Board::default();
        let o = square(0, 0, mm(50.0));
        b.outline = (0..4).map(|i| Edge::Line { a: o[i], b: o[(i + 1) % 4] }).collect();
        for i in 0..n {
            let footprint = Footprint { name: "X".into(), description: String::new(), items: vec![], bodies: vec![] };
            let placement = coppercraft_model::geom::BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror: false };
            b.components.push(Component { part: Default::default(), id: Id(0), origin: None, designator: format!("U{}", i + 1), placement, footprint, params: vec![], unique_id: String::new(), locked: false }.into());
        }
        b
    }

    #[test]
    fn overlapping_bodies_at_the_same_height_clash_but_not_when_one_stands_above_the_other() {
        let b = board(2);
        let low = BodyShape { component: 0, hull: square(mm(10.0), mm(10.0), mm(5.0)), z: (mm(1.6), mm(3.0)) };
        let beside = BodyShape { component: 1, hull: square(mm(12.0), mm(12.0), mm(5.0)), z: (mm(1.6), mm(2.0)) };
        let v = body_clearance(&b, &[low.clone(), beside.clone()], &[]);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::ComponentClearance]);
        assert!(v[0].message.contains("U1 and U2"), "{}", v[0].message);
        // With no rule the vertical clearance is infinite (Altium's default): a part higher up still clashes.
        let over = BodyShape { z: (mm(3.5), mm(5.0)), ..beside.clone() };
        assert_eq!(body_clearance(&b, &[low.clone(), over.clone()], &[]).len(), 1);
        // A rule with a vertical gap lets a part stand clear above the other.
        let mut with_gap = b.clone();
        let mut rule = Rule::new(RuleKind::ComponentClearance, "ComponentClearance", 1);
        rule.set("GAP", "10mil");
        rule.set("VERTICALGAP", "10mil");
        with_gap.rules.push(rule);
        assert!(body_clearance(&with_gap, &[low.clone(), over], &[]).is_empty());
        // Apart sideways.
        let far = BodyShape { hull: square(mm(30.0), mm(30.0), mm(5.0)), ..beside };
        assert!(body_clearance(&b, &[low, far], &[]).is_empty());
    }

    #[test]
    fn a_body_over_the_board_edge_is_reported_once() {
        let b = board(1);
        let hang = BodyShape { component: 0, hull: square(mm(48.0), mm(10.0), mm(5.0)), z: (mm(1.6), mm(3.0)) };
        let legs = BodyShape { z: (mm(-1.0), mm(0.0)), ..hang.clone() };
        let v = body_clearance(&b, &[hang, legs], &[]);
        assert_eq!(v.iter().map(|v| v.kind).collect::<Vec<_>>(), vec![Kind::ComponentOffBoard]);
        assert!(v[0].message.contains("U1"));
    }
}
