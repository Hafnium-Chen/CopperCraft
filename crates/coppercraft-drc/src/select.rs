//! The PCB Filter: every board object a scope query (`InNet('GND') and IsVia`) matches, seen
//! exactly as the design rules see it.

use super::{Ctx, Info, ItemRef};
use coppercraft_model::pcb::Board;
use coppercraft_model::rules::{ObjectKind, Query};

/// Free items, component pads and primitives, and whole components (`IsComponent`) that `q`
/// matches, in board order.
pub fn query(board: &Board, q: &Query) -> Vec<ItemRef> {
    let cx = Ctx::flatten(board, &[]);
    let mut infos = cx.infos.iter();
    let mut out = vec![];
    for item in &board.items {
        if infos.next().is_some_and(|i| q.matches(i)) {
            out.push(ItemRef::Item(item.id));
        }
    }
    for c in &board.components {
        let me = Info {
            kind: ObjectKind::Component,
            net: None,
            classes: vec![],
            component: Some(c.designator.clone()),
            footprint: Some(c.footprint.name.clone()),
            layer: Some(if c.bottom() { "Bottom Layer" } else { "Top Layer" }.into()),
            polygon: None,
            name: Some(c.designator.clone()),
            hole: None,
        };
        if q.matches(&me) {
            out.push(ItemRef::Part { designator: c.designator.clone(), id: c.id });
        }
        for item in &c.footprint.items {
            if infos.next().is_some_and(|i| q.matches(i)) {
                out.push(match &item.kind {
                    coppercraft_model::pcb::Kind::Pad(p) => ItemRef::Pad { designator: c.designator.clone(), pad: p.name.clone() },
                    _ => ItemRef::Part { designator: c.designator.clone(), id: item.id },
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_geom::{mm, pt};
    use coppercraft_model::Id;
    use coppercraft_model::pcb::{Item, Kind, Layer, Net, NetId, Via};

    #[test]
    fn a_query_finds_the_vias_on_gnd() {
        let mut b = Board::default();
        b.nets = vec![Net { name: "GND".into() }, Net { name: "VCC".into() }];
        let via = |id: u64, net: u32| Item { id: Id(id), origin: None, net: Some(NetId(net)), kind: Kind::Via(Via { at: pt(0, 0), diameter: mm(0.6), hole: mm(0.3), from: Layer::Copper(0), to: Layer::Copper(1) }) };
        b.items = vec![via(1, 0), via(2, 1), Item { id: Id(3), origin: None, net: Some(NetId(0)), kind: Kind::Track { layer: Layer::Copper(0), a: pt(0, 0), b: pt(mm(1.0), 0), width: mm(0.25) } }].into_iter().map(Into::into).collect();
        let found = query(&b, &Query::parse("InNet('GND') and IsVia").unwrap());
        assert_eq!(found, vec![ItemRef::Item(Id(1))]);
        assert_eq!(query(&b, &Query::parse("InNet('GND')").unwrap()).len(), 2);
    }
}
