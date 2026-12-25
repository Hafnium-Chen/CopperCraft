//! A turned fill is drawn where the Gerber plots it.

use coppercraft_gerber::{Options, Prim, collect};
use coppercraft_model::geom::{BoardPlacement, Point, mm, pt};
use coppercraft_model::{Id, pcb};
use coppercraft_render::{pad_outline, placed};

/// Both ways round have the same corners, to the few nanometres their rounding differs by.
fn same(a: &[Point], b: &[Point]) -> bool {
    a.len() == b.len() && a.iter().all(|p| b.iter().any(|q| (p.x - q.x).abs() <= 3 && (p.y - q.y).abs() <= 3))
}

#[test]
fn a_turned_parts_fills_match_the_gerber_regions() {
    let fill = |a: Point, b: Point, angle: f64| pcb::Item {
        id: Id(0),
        origin: None,
        net: None,
        kind: pcb::Kind::Fill { layer: pcb::Layer::Copper(0), a, b, angle },
    };
    for (rotation, mirror) in [(45.0, false), (30.0, false), (30.0, true)] {
        let items = vec![
            fill(pt(mm(1.0), mm(1.0)), pt(mm(2.0), mm(2.0)), 0.0),
            fill(pt(mm(-3.0), mm(0.0)), pt(mm(-1.0), mm(0.5)), 0.0),
            fill(pt(mm(0.0), mm(-2.0)), pt(mm(2.0), mm(-1.5)), 20.0),
        ];
        let part = pcb::Component { part: Default::default(),
            id: Id(1),
            origin: None,
            designator: "U1".into(),
            placement: BoardPlacement { at: pt(mm(10.0), mm(10.0)), rotation, mirror },
            footprint: pcb::Footprint { name: "F".into(), items, ..Default::default() },
            params: vec![],
            unique_id: String::new(),
            locked: false,
        };
        let drawn: Vec<_> = placed(&part, 2usize)
            .into_iter()
            .map(|k| {
                let pcb::Kind::Fill { a, b, angle, .. } = k else { panic!("not a fill") };
                let size = pt((b.x - a.x).abs(), (b.y - a.y).abs());
                pad_outline(pt((a.x + b.x) / 2, (a.y + b.y) / 2), angle, pcb::PadShape::Rect, size)
            })
            .collect();
        let board = pcb::Board { components: vec![part.into()], ..Default::default() };
        let out = collect(&board, &Options::default());
        let layer = usize::from(mirror);
        let plotted: Vec<_> = out.copper[layer].iter().filter_map(|(p, _)| if let Prim::Region(g) = p { Some(g.outline.clone()) } else { None }).collect();
        assert_eq!(drawn.len(), plotted.len());
        for (d, g) in drawn.iter().zip(&plotted) {
            assert!(same(d, g), "rotation {rotation}, mirror {mirror}: drawn {d:?}, plotted {g:?}");
        }
    }
}
