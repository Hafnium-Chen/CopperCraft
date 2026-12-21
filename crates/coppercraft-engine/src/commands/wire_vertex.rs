//! Editing one vertex of a wire, bus or signal harness, as dragging a selected wire's vertex grip
//! does in Altium.

use super::{P, sheet_mut};
use crate::{Command, Error, params};
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_WIRE_VERTEX]
}

cmd!(SCH_WIRE_VERTEX, "sch.wire.vertex", "Edit Wire Vertex", "Edit one vertex of wire, bus or harness `id` on `sheet`: move vertex `index` (or the vertex nearest `at`) `to` a point or `by` an offset, `delete` it, `split` segment `index` (from vertex `index` to the next) with a new vertex at `to`, or with `segment` move segment `index` (or the one nearest `at`) `by` an offset, square to it when it is level or upright, its neighbours stretching to follow and a new corner keeping an end that moves off where it was. With nothing to do it lists the vertices. What the wire was on stays put.", edits: true,
    example: json!({"sheet": 0, "id": 7, "index": 1, "to": ["1500mil", "1200mil"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: usize, id: u64, index: Option<usize>, at: Option<P>, to: Option<P>, by: Option<P>, #[serde(default)] delete: bool, #[serde(default)] split: bool, #[serde(default)] segment: bool }
        let a: A = params("sch.wire.vertex", v)?;
        let sheet = a.sheet;
        let item = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id.0 == a.id).ok_or_else(|| Error::Refused(format!("no object #{} on sheet {sheet} (inspect the sheet for wire ids)", a.id)))?;
        let points = match &mut item.kind {
            sch::Kind::Wire { points } | sch::Kind::Bus { points } | sch::Kind::SignalHarness { points, .. } => points,
            _ => return Err(Error::Refused(format!("#{} is not a wire, bus or harness; move it with edit.move", a.id))),
        };
        let n = points.len();
        let list = |p: &[Point]| json!({"id": a.id, "points": p.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()});
        if a.segment {
            let by = a.by.ok_or_else(|| Error::Refused("say how far the segment goes: `by` an offset".into()))?.pt();
            let segs = n.saturating_sub(1);
            let i = match (a.index, a.at) {
                (Some(i), _) if i < segs => i,
                (Some(i), _) => return Err(Error::Refused(format!("#{} has segments 0 to {}, not {i}", a.id, segs.saturating_sub(1)))),
                (None, Some(p)) => {
                    let p = p.pt();
                    (0..segs).min_by(|&x, &y| coppercraft_model::geom::distance_to_segment(p, points[x], points[x + 1]).total_cmp(&coppercraft_model::geom::distance_to_segment(p, points[y], points[y + 1]))).unwrap_or(0)
                }
                (None, None) => return Err(Error::Refused("say which segment: `index` (from vertex index to the next) or `at` a point on it".into())),
            };
            move_segment(points, i, by);
            points.dedup();
            return Ok(list(points));
        }
        let i = match (a.index, a.at) {
            (Some(i), _) if i < n => i,
            (Some(i), _) => return Err(Error::Refused(format!("#{} has vertices 0 to {}, not {i}", a.id, n.saturating_sub(1)))),
            (None, Some(p)) => {
                let p = p.pt();
                (0..n).min_by(|&x, &y| points[x].distance(p).total_cmp(&points[y].distance(p))).unwrap_or(0)
            }
            (None, None) => return Ok(list(points)),
        };
        if a.delete {
            if n <= 2 {
                return Err(Error::Refused(format!("#{} has only two vertices; delete the whole wire instead", a.id)));
            }
            points.remove(i);
        } else if a.split {
            let to = a.to.ok_or_else(|| Error::Refused("split needs `to`: where the new vertex goes".into()))?.pt();
            if i + 1 >= n {
                return Err(Error::Refused(format!("#{} has segments 0 to {}, not {i}", a.id, n - 2)));
            }
            points.insert(i + 1, to);
        } else {
            let to = match (a.to, a.by) {
                (Some(t), _) => t.pt(),
                (None, Some(b)) => points[i] + b.pt(),
                (None, None) => return Err(Error::Refused("say where the vertex goes: `to` a point or `by` an offset (or `delete`, `split`)".into())),
            };
            points[i] = to;
        }
        // Drop a vertex that now sits on its neighbour, so no zero-length segment is left.
        points.dedup();
        if points.len() < 2 {
            return Err(Error::Refused(format!("that would leave #{} with no length; delete it instead", a.id)));
        }
        Ok(list(points))
    });

/// Move segment `i` of `points` by `by`: square to it when it is level or upright, an open end
/// getting a new corner so it stays where it was (on a pin or another wire).
fn move_segment(points: &mut Vec<Point>, mut i: usize, by: Point) {
    let (a, b) = (points[i], points[i + 1]);
    let by = if a.y == b.y { pt(0, by.y) } else if a.x == b.x { pt(by.x, 0) } else { by };
    if by == pt(0, 0) {
        return;
    }
    if i + 2 == points.len() {
        points.push(b);
    }
    if i == 0 {
        points.insert(0, a);
        i = 1;
    }
    points[i] = points[i] + by;
    points[i + 1] = points[i + 1] + by;
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use coppercraft_model::geom::{mil, pt};
    use serde_json::json;

    #[test]
    fn a_wire_vertex_moves_splits_and_goes_without_moving_the_rest() {
        let mut s = Session::new(coppercraft_model::Project::default());
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        let id = s.run("sch.place.wire", json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["2000mil", "1000mil"]]})).unwrap()["id"].as_u64().unwrap();
        let pts = |s: &Session| s.project.sheets[0].items.iter().find_map(|i| match &i.kind { coppercraft_model::sch::Kind::Wire { points } if i.id.0 == id => Some(points.clone()), _ => None }).unwrap();
        s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "at": ["1990mil", "1010mil"], "by": ["0mil", "500mil"]})).unwrap();
        assert_eq!(pts(&s), vec![pt(mil(1000.0), mil(1000.0)), pt(mil(2000.0), mil(1500.0))]);
        s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "index": 0, "split": true, "to": ["2000mil", "1000mil"]})).unwrap();
        assert_eq!(pts(&s).len(), 3);
        s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "index": 1, "delete": true})).unwrap();
        assert_eq!(pts(&s), vec![pt(mil(1000.0), mil(1000.0)), pt(mil(2000.0), mil(1500.0))]);
        let e = s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "index": 0, "delete": true})).unwrap_err().to_string();
        assert!(e.contains("only two vertices"), "{e}");
        let e = s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "index": 0, "to": ["2000mil", "1500mil"]})).unwrap_err().to_string();
        assert!(e.contains("no length"), "{e}");
        assert_eq!(pts(&s).len(), 2, "a refused edit changes nothing");
    }

    #[test]
    fn a_wire_segment_moves_square_to_itself_and_its_ends_stay_put() {
        let mut s = Session::new(coppercraft_model::Project::default());
        s.run("sch.sheet.add", json!({"name": "Main"})).unwrap();
        let m = |x: f64, y: f64| pt(mil(x), mil(y));
        let id = s.run("sch.place.wire", json!({"sheet": 0, "points": [["0mil", "0mil"], ["1000mil", "0mil"], ["1000mil", "1000mil"], ["2000mil", "1000mil"]]})).unwrap()["id"].as_u64().unwrap();
        let pts = |s: &Session| s.project.sheets[0].items.iter().find_map(|i| match &i.kind { coppercraft_model::sch::Kind::Wire { points } if i.id.0 == id => Some(points.clone()), _ => None }).unwrap();
        // The middle (upright) segment goes sideways only; its neighbours stretch.
        s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "segment": true, "at": ["1010mil", "500mil"], "by": ["300mil", "200mil"]})).unwrap();
        assert_eq!(pts(&s), vec![m(0.0, 0.0), m(1300.0, 0.0), m(1300.0, 1000.0), m(2000.0, 1000.0)]);
        // The first (level) segment goes up; a new corner keeps the start on its pin.
        s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "segment": true, "index": 0, "by": ["50mil", "-200mil"]})).unwrap();
        assert_eq!(pts(&s), vec![m(0.0, 0.0), m(0.0, -200.0), m(1300.0, -200.0), m(1300.0, 1000.0), m(2000.0, 1000.0)]);
        let e = s.run("sch.wire.vertex", json!({"sheet": 0, "id": id, "segment": true, "index": 9, "by": ["0mil", "100mil"]})).unwrap_err().to_string();
        assert!(e.contains("segments 0 to 3"), "{e}");
    }
}
