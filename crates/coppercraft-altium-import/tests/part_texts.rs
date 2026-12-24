//! A board written without an Altium original has each 3D body and region once, and each part
//! under its own name and comment (#959). Hand-made boards only.

use coppercraft_altium::pcb::{PcbDoc, Primitive, PropRecord};
use coppercraft_altium_import::{import, writeback::render_new};
use coppercraft_model::geom::{BoardPlacement, Point, Polygon, pt};
use coppercraft_model::pcb::{Board, Body, Component, Footprint, Item, Kind, Layer, RegionKind, Text};
use coppercraft_model::{Id, Param, Project};

fn part(designator: &str, shown: bool) -> Component {
    let square = vec![pt(0, 0), pt(1_000_000, 0), pt(1_000_000, 1_000_000), pt(0, 1_000_000)];
    let mut c = Component {
        id: Id(if shown { 1 } else { 2 }),
        origin: None,
        designator: designator.into(),
        placement: BoardPlacement { at: Point::ZERO, rotation: 0.0, mirror: false },
        footprint: Footprint { name: "F".into(), ..Default::default() },
        params: vec![Param { name: "Comment".into(), value: format!("{designator} comment") }],
        unique_id: String::new(),
        locked: false,
        part: String::new(),
    };
    let mark = Kind::Region { layer: Layer::TopOverlay, polygon: Polygon { outline: square.clone(), holes: vec![] }, kind: RegionKind::Copper };
    c.footprint.items.push(Item { id: Id(100), origin: None, net: None, kind: mark });
    c.footprint.bodies.push(Body { height: 1_000_000, ..Body::for_model(square, None) });
    if shown {
        let text = Text { layer: Layer::TopOverlay, at: pt(0, 0), text: ".Designator".into(), height: 1_000_000, stroke: 150_000, angle: 0.0, mirror: false, font: Default::default() };
        c.footprint.items.push(Item { id: Id(101), origin: None, net: None, kind: Kind::Text(text) });
    }
    c
}

fn board() -> PcbDoc {
    let mut b = Board { name: "B".into(), file: "B.PcbDoc".into(), ..Default::default() };
    b.components.extend([part("R1", true).into(), part("MTG1", false).into()]);
    let mut p = Project::new("P");
    p.boards.push(b.into());
    let (files, _) = render_new(&p).unwrap();
    PcbDoc::from_bytes(&files.iter().find(|f| f.0 == "B.PcbDoc").unwrap().1).unwrap()
}

/// Altium pairs a record with its shape based twin when both have the same flag.
#[test]
fn bodies_and_regions_have_one_flag_in_both_streams() {
    let doc = board();
    let flags = |r: Vec<PropRecord>| r.iter().map(|p| p.get("ISSHAPEBASED").unwrap()).collect::<Vec<_>>();
    assert_eq!(flags(doc.bodies().iter().map(|b| b.props()).collect()), ["FALSE", "FALSE"]);
    assert_eq!(flags(doc.shape_bodies().iter().map(|b| b.props()).collect()), ["FALSE", "FALSE"]);
    assert_eq!(flags(doc.regions().iter().map(|r| r.props()).collect()), ["FALSE", "FALSE"]);
    assert_eq!(flags(doc.shape_regions().iter().map(|r| r.props()).collect()), ["FALSE", "FALSE"]);
}

#[test]
fn a_part_with_a_hidden_designator_keeps_its_name_and_comment() {
    let doc = board();
    // Bytes 40 and 41 mark a part's comment and designator.
    let texts = |k: u16| -> Vec<(u8, u8, String)> { doc.texts().iter().filter(|t| t.component() == Some(k)).map(|t| (t.prim().sub(0)[40], t.prim().sub(0)[41], doc.text_string(t))).collect() };
    assert_eq!(texts(0), [(0, 1, "R1".into()), (1, 0, "R1 comment".into())]);
    assert_eq!(texts(1), [(0, 1, "MTG1".into()), (1, 0, "MTG1 comment".into())]);
    let on = |key: &str| doc.components().iter().map(|c| c.get_bool(key)).collect::<Vec<_>>();
    assert_eq!((on("NAMEON"), on("COMMENTON")), (vec![Some(true), Some(false)], vec![Some(false); 2]));

    // Read again, what was hidden still is.
    let dir = std::env::temp_dir().join(format!("coppercraft-part-texts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    doc.write(&dir.join("B.PcbDoc")).unwrap();
    let back = import(&dir.join("B.PcbDoc")).unwrap().project;
    std::fs::remove_dir_all(&dir).ok();
    let parts = &back.boards[0].components;
    let shown = |k: usize| parts[k].footprint.items.iter().filter(|i| matches!(i.kind, Kind::Text(_))).count();
    assert_eq!((shown(0), shown(1)), (1, 0));
    assert!(parts.iter().all(|c| c.params.iter().any(|p| p.name == "Comment" && p.value == format!("{} comment", c.designator))));
}
