//! Editing one vertex of a wire, bus or signal harness, as dragging a selected wire's vertex grip
//! does in Altium.

use super::{P, sheet_mut};
use crate::{Command, Error, params};
use coppercraft_model::sch;
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&SCH_WIRE_VERTEX]
}

cmd!(SCH_WIRE_VERTEX, "sch.wire.vertex", "Edit Wire Vertex", "Edit one vertex of wire, bus or harness `id` on `sheet`: move vertex `index` (or the vertex nearest `at`) `to` a point or `by` an offset, `delete` it, or `split` segment `index` (from vertex `index` to the next) with a new vertex at `to`. With nothing to do it lists the vertices. Only that vertex moves: what it was on stays put.", edits: true,
    example: json!({"sheet": 0, "id": 7, "index": 1, "to": ["1500mil", "1200mil"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: usize, id: u64, index: Option<usize>, at: Option<P>, to: Option<P>, by: Option<P>, #[serde(default)] delete: bool, #[serde(default)] split: bool }
        let a: A = params("sch.wire.vertex", v)?;
        let sheet = a.sheet;
        let item = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id.0 == a.id).ok_or_else(|| Error::Refused(format!("no object #{} on sheet {sheet} (inspect the sheet for wire ids)", a.id)))?;
        let points = match &mut item.kind {
            sch::Kind::Wire { points } | sch::Kind::Bus { points } | sch::Kind::SignalHarness { points, .. } => points,
            _ => return Err(Error::Refused(format!("#{} is not a wire, bus or harness; move it with edit.move", a.id))),
        };
        let n = points.len();
        let list = |p: &[coppercraft_model::geom::Point]| json!({"id": a.id, "points": p.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()});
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
}
