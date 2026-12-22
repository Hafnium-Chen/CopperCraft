//! Which nets a new via would join: the copper it lands on, on any layer (a through via reaches
//! them all). pcb.place.via refuses when that is more than one net, and the app asks.

use coppercraft_model::geom::{Coord, Point, Polygon, distance_to_segment};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb;

/// The nets of the copper a through via of `diameter` at `at` touches, in board net order:
/// tracks, arcs, vias, pads (free or on a part) and fills it overlaps, and pours and regions
/// whose copper it lands in.
pub fn touching_nets(b: &pcb::Board, at: Point, diameter: Coord) -> Vec<pcb::NetId> {
    let r = diameter as f64 / 2.0;
    let last = b.stack.copper_count().max(2) as u8 - 1;
    let free = b.items.iter().map(|i| (i.kind.clone(), i.net));
    let parts = b.components.iter().flat_map(|c| {
        let pl = c.placement.xf();
        c.footprint.items.iter().map(move |i| (super::convert::placed(&i.kind, &pl, last, &c.designator), i.net))
    });
    let mut nets: Vec<pcb::NetId> = free.chain(parts).filter_map(|(k, net)| {
        let hit = match &k {
            pcb::Kind::Track { layer, a, b, width } => layer.is_copper() && distance_to_segment(at, *a, *b) < r + *width as f64 / 2.0,
            pcb::Kind::Arc { layer, arc, width } => layer.is_copper() && arc.flatten(25_400).windows(2).any(|w| distance_to_segment(at, w[0], w[1]) < r + *width as f64 / 2.0),
            pcb::Kind::Via(v) => at.distance(v.at) < r + v.diameter as f64 / 2.0,
            pcb::Kind::Pad(p) => {
                // Into the pad's own frame, where it is an upright box grown by the via's radius.
                let (d, a) = (at - p.at, -p.angle.to_radians());
                let (x, y) = (d.x as f64 * a.cos() - d.y as f64 * a.sin(), d.x as f64 * a.sin() + d.y as f64 * a.cos());
                return (x.abs() < p.size.x as f64 / 2.0 + r && y.abs() < p.size.y as f64 / 2.0 + r).then_some(p.net.or(net)).flatten();
            }
            pcb::Kind::Fill { layer, a, b, angle } => {
                let fill = Polygon::new(fill_ring(*a, *b, *angle));
                let o = &fill.outline;
                layer.is_copper() && (fill.contains(at) || (0..o.len()).any(|i| distance_to_segment(at, o[i], o[(i + 1) % o.len()]) < r))
            }
            pcb::Kind::Region { layer, polygon, .. } => layer.is_copper() && polygon.contains(at),
            pcb::Kind::Pour(p) => return p.fill.iter().any(|f| f.contains(at)).then_some(p.net).flatten(),
            _ => false,
        };
        if hit { net } else { None }
    }).collect();
    nets.sort();
    nets.dedup();
    nets
}

/// "VIN and GND", "VIN, GND and +3V3".
pub(crate) fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::geom::{mm, pt};
    use serde_json::json;

    fn two_nets() -> Session {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, 0], ["10mm", 0]], "width": "0.25mm", "net": "VIN"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [[0, "0.4mm"], ["10mm", "0.4mm"]], "width": "0.25mm", "net": "GND"})).unwrap();
        s
    }

    #[test]
    fn a_via_on_two_nets_refuses_until_given_one() {
        let mut s = two_nets();
        let via = |net: Option<&str>| {
            let mut p = json!({"board": 0, "at": ["5mm", "0.2mm"], "diameter": "0.6mm", "hole": "0.3mm"});
            if let Some(n) = net {
                p["net"] = json!(n);
            }
            p
        };
        let e = s.run("pcb.place.via", via(None)).unwrap_err().to_string();
        assert!(e.contains("the via at (5.00mm, 0.20mm) touches VIN and GND") && e.contains("pass \"net\""), "{e}");
        assert!(s.project.boards[0].items.iter().all(|i| !matches!(i.kind, coppercraft_model::pcb::Kind::Via(_))));
        assert_eq!(s.run("pcb.place.via", via(Some("GND"))).unwrap()["net"], "GND");
        assert_eq!(s.run("pcb.place.via", via(Some(""))).unwrap()["net"], serde_json::Value::Null);
        // One net under it: taken without asking.
        let one = s.run("pcb.place.via", json!({"board": 0, "at": ["8mm", "-0.3mm"], "diameter": "0.6mm", "hole": "0.3mm"})).unwrap();
        assert_eq!(one["net"], "VIN");
    }

    #[test]
    fn a_via_joins_a_turned_fill_where_its_outline_is() {
        use coppercraft_model::pcb;
        let mut s = two_nets();
        s.run("pcb.place.fill", json!({"board": 0, "a": ["3mm", "2.9mm"], "b": ["7mm", "3.1mm"], "net": "VIN"})).unwrap();
        for i in s.project.boards[0].items.iter_mut() {
            if let pcb::Kind::Fill { angle, .. } = &mut i.kind {
                *angle = 45.0;
            }
        }
        let b = &s.project.boards[0];
        let vin = b.nets.iter().position(|n| n.name == "VIN").map(|i| pcb::NetId(i as u32)).unwrap();
        let at = |x: f64, y: f64| super::touching_nets(b, pt(mm(x), mm(y)), mm(0.6));
        assert_eq!(at(6.4, 4.4), [vin], "on the turned end");
        assert_eq!(at(6.7, 4.4), [vin], "the via's edge reaches it");
        assert!(at(6.9, 3.0).is_empty(), "where the fill lay before it turned");
    }
}
