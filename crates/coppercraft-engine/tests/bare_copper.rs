//! Copper left bare of solder mask takes its opening along (#938).

use coppercraft_engine::{Sel, Session};
use coppercraft_model::geom::{Point, Polygon, pt};
use coppercraft_model::outline::fill_ring;
use coppercraft_model::pcb::{Item, Kind, Layer, RegionKind};
use coppercraft_model::{Id, Origin};
use serde_json::{Value, json};

const REGION: u64 = 9_001;
const FILL: u64 = 9_002;

fn item(id: u64, origin: Option<(&str, u32)>, kind: Kind) -> Item {
    Item { id: Id(id), origin: origin.map(|(stream, index)| Origin { file: "B.PcbDoc".into(), stream: stream.into(), index }), net: None, kind }
}

fn area(layer: Layer, polygon: Polygon) -> Kind {
    Kind::Region { layer, polygon, kind: RegionKind::Copper }
}

/// An L with mask and paste over it on top, a turned fill with mask on the bottom, and an area
/// drawn on the mask by hand.
fn board(imported: bool) -> Session {
    let mut s = coppercraft_engine::session();
    s.run_script(&serde_json::from_str(include_str!("../../../examples/led-board/design.json")).unwrap()).unwrap();
    let from = |stream, n| imported.then_some((stream, n));
    let l = Polygon::new([(0, 0), (6, 0), (6, 2), (2, 2), (2, 5), (0, 5)].map(|(x, y)| pt(x * 1_000_000, y * 1_000_000)).to_vec());
    let (a, b) = (pt(20_000_000, 10_000_000), pt(24_000_000, 12_000_000));
    let last = Layer::Copper(s.project.boards[0].stack.copper_count().max(2) as u8 - 1);
    let grown = |p: &Polygon, by| coppercraft_pour::grown(p, by).remove(0);
    let turned = Polygon::new(fill_ring(a, b, 30.0));
    let new = [
        item(REGION, from("Regions6", 0), area(Layer::Copper(0), l.clone())),
        item(FILL, from("Fills6", 0), Kind::Fill { layer: last, a, b, angle: 30.0 }),
        item(9_003, from("ExtendedPrimitiveInformation", 0), area(Layer::TopSolder, grown(&l, 101_600))),
        item(9_004, from("ExtendedPrimitiveInformation", 1), area(Layer::TopPaste, grown(&l, -50_000))),
        item(9_005, from("ExtendedPrimitiveInformation", 2), area(Layer::BottomSolder, grown(&turned, 75_000))),
        item(9_006, None, area(Layer::TopSolder, Polygon::new([(-1, -1), (7, -1), (7, 6), (-1, 6)].map(|(x, y)| pt(x * 1_000_000, y * 1_000_000)).to_vec()))),
    ];
    s.project.boards[0].items.extend(new.into_iter().map(Into::into));
    s.project.next_id = s.project.next_id.max(10_000);
    s
}

fn kind(s: &Session, id: u64) -> Kind {
    s.project.boards[0].items.iter().find(|i| i.id == Id(id)).unwrap().kind.clone()
}

fn points(k: &Kind) -> Vec<Point> {
    let Kind::Region { polygon, .. } = k else { panic!("{k:?}") };
    polygon.outline.clone()
}

fn sel(ids: &[u64]) -> Value {
    json!(ids.iter().map(|&id| Sel::Board { board: 0, id }).collect::<Vec<_>>())
}

#[test]
fn openings_go_with_the_copper_when_it_moves_turns_or_flips_and_come_back() {
    let edits: [(&str, Value, fn(Point) -> Point); 4] = [
        ("edit.move", json!({"dx": "3mm", "dy": "1mm"}), |p| p + pt(3_000_000, 1_000_000)),
        ("pcb.drag", json!({"dx": "3mm", "dy": "1mm"}), |p| p + pt(3_000_000, 1_000_000)),
        ("edit.rotate", json!({"angle": 90, "about": [0, 0]}), |p| pt(-p.y, p.x)),
        ("edit.mirror", json!({"axis": "x", "about": [0, 0]}), |p| pt(-p.x, p.y)),
    ];
    for imported in [true, false] {
        for (cmd, args, to) in &edits {
            // With an opening picked too, it still moves once.
            for picked in [&[REGION, FILL][..], &[REGION, FILL, 9_003]] {
                let mut s = board(imported);
                let before = s.project.boards[0].clone();
                let mut args = args.clone();
                args["items"] = sel(picked);
                s.run(cmd, args).unwrap();
                for id in [REGION, 9_003, 9_004, 9_005] {
                    let was: Vec<_> = points(&before.items.iter().find(|i| i.id == Id(id)).unwrap().kind).into_iter().map(to).collect();
                    assert_eq!(points(&kind(&s, id)), was, "{cmd} {id}, imported {imported}");
                }
                assert_eq!(kind(&s, 9_006), before.items.iter().find(|i| i.id == Id(9_006)).unwrap().kind, "{cmd}: drawn by hand");
                s.undo().unwrap();
                assert_eq!(s.project.boards[0].items, before.items, "{cmd} undone");
            }
        }
    }
}

#[test]
fn a_copy_has_openings_of_its_own() {
    let mut s = board(true);
    let n = s.project.boards[0].items.len();
    let clip = s.run("edit.copy", json!({"items": sel(&[REGION])})).unwrap();
    let pasted = s.run("edit.paste", json!({"clipboard": clip["clipboard"], "at": ["30mm", "30mm"]})).unwrap();
    s.run("edit.duplicate", json!({"items": sel(&[FILL]), "offset": ["10mm", 0]})).unwrap();
    let on = |s: &Session, l: Layer| s.project.boards[0].items.iter().filter(|i| matches!(&i.kind, Kind::Region { layer, .. } if *layer == l)).count();
    assert_eq!((s.project.boards[0].items.len() - n, on(&s, Layer::TopSolder), on(&s, Layer::TopPaste), on(&s, Layer::BottomSolder)), (5, 3, 2, 2));

    // Moved on its own later, the copy takes them along and leaves the first ones.
    let ids: Vec<u64> = pasted["items"].as_array().unwrap().iter().map(|i| i["id"].as_u64().unwrap()).collect();
    let copper = *ids.iter().find(|&&i| matches!(kind(&s, i), Kind::Region { layer: Layer::Copper(0), .. })).unwrap();
    let before: Vec<_> = ids.iter().map(|&i| points(&kind(&s, i))).collect();
    let first = kind(&s, 9_003);
    s.run("edit.move", json!({"items": sel(&[copper]), "dx": "1mm", "dy": 0})).unwrap();
    for (id, was) in ids.iter().zip(before) {
        assert_eq!(points(&kind(&s, *id)), was.into_iter().map(|p| p + pt(1_000_000, 0)).collect::<Vec<_>>());
    }
    assert_eq!(kind(&s, 9_003), first);
}

/// Two pieces of copper of one shape: nothing says which of them an opening is for.
#[test]
fn an_opening_that_fits_two_pieces_of_copper_follows_neither() {
    let mut s = board(true);
    let mut twin = Item::clone(s.project.boards[0].items.iter().find(|i| i.id == Id(REGION)).unwrap());
    (twin.id, twin.origin.as_mut().unwrap().index) = (Id(9_007), 1);
    s.project.boards[0].items.push(twin.into());
    let was = [9_003, 9_004].map(|id| kind(&s, id));
    for picked in [&[REGION][..], &[9_007], &[REGION, 9_007]] {
        s.run("edit.move", json!({"items": sel(picked), "dx": "3mm", "dy": 0})).unwrap();
        assert_eq!([9_003, 9_004].map(|id| kind(&s, id)), was, "{picked:?}");
        s.undo().unwrap();
    }
}
