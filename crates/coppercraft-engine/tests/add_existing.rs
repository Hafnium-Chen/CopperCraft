//! Add Existing to Project when both projects use the same ids, as any two projects do: what the
//! added documents say about each other by id must go on meaning the added objects.

use coppercraft_engine::Session;
use coppercraft_model::{pcb, sch};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.run(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("coppercraft-engine-add-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    /// Save `s` here as a project of its own.
    fn save(&self, s: &mut Session) -> PathBuf {
        let to = self.0.join("other/Other.ccprj");
        run(s, "project.save", json!({"path": to}));
        to
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Place a resistor with a net label on each pin: `<net>0` and `<net>1`.
fn resistor(s: &mut Session, sheet: usize, name: &str, net: &str) -> u64 {
    let id = run(s, "sch.place.part", json!({"sheet": sheet, "part": "RES-0603", "at": ["1000mil", "2000mil"], "designator": name}))["id"].as_u64().unwrap();
    let pins: Vec<_> = s.project.sheets[sheet].items.iter().filter_map(|i| if let sch::Kind::Component(c) = &i.kind { Some(c.symbol.pins.iter().map(|p| c.placement.apply(p.hot())).collect::<Vec<_>>()) } else { None }).flatten().collect();
    for (k, p) in pins.iter().enumerate() {
        run(s, "sch.place.net_label", json!({"sheet": sheet, "at": [p.x, p.y], "text": format!("{net}{k}")}));
    }
    id
}

/// One sheet with one resistor, and its board.
fn design(name: &str, resistor_name: &str, net: &str) -> Session {
    let mut s = coppercraft_engine::session();
    run(&mut s, "project.new", json!({"name": name}));
    run(&mut s, "sch.sheet.add", json!({"name": name}));
    let id = resistor(&mut s, 0, resistor_name, net);
    assert_eq!(id, 2, "both projects use the same id");
    run(&mut s, "pcb.board.add", json!({"name": name}));
    run(&mut s, "pcb.update_from_schematic", json!({"board": 0}));
    s
}

/// The host: R1 on HERE0 and HERE1, which the variant Lite leaves off.
fn host() -> Session {
    let mut s = design("Here", "R1", "HERE");
    run(&mut s, "project.variant.add", json!({"name": "Lite"}));
    run(&mut s, "project.variant.fit", json!({"variant": "Lite", "designators": ["R1"], "fitted": false}));
    s
}

fn part<'a>(s: &'a Session, board: usize, name: &str) -> &'a pcb::Component {
    s.project.boards[board].components.iter().find(|c| c.designator == name).unwrap_or_else(|| panic!("no {name}"))
}

/// The nets of a part's pads.
fn nets(s: &Session, board: usize, name: &str) -> Vec<String> {
    part(s, board, name).footprint.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Pad(_))).map(|i| i.net.and_then(|n| s.project.boards[board].net_name(n)).unwrap_or("").to_string()).collect()
}

/// The designators pick and place and the BOM list for board 1 of `Lite`, and that nothing is left off.
fn lite(s: &mut Session) -> Vec<String> {
    let names = |rows: &Value| -> Vec<String> { rows.as_array().unwrap().iter().map(|r| r[0].as_str().unwrap().to_string()).collect() };
    let pnp = run(s, "reports.pick_place", json!({"board": 1, "variant": "Lite"}));
    let bom = run(s, "reports.bill_of_materials", json!({"board": 1, "variant": "Lite"}));
    assert_eq!(bom["not_fitted"], json!([]), "{bom}");
    assert_eq!(names(&bom["rows"]).join(", ").split(", ").collect::<Vec<_>>(), names(&pnp["rows"]), "{bom} {pnp}");
    names(&pnp["rows"])
}

/// Board 1 updates without taking any of its parts for the host's.
fn update_keeps(s: &mut Session, names: &[&str]) {
    let before: BTreeMap<&str, _> = names.iter().map(|n| (*n, (part(s, 1, n).id, part(s, 1, n).placement, nets(s, 1, n)))).collect();
    let r = run(s, "pcb.update_from_schematic", json!({"board": 1}));
    // `renamed` is only there when something was.
    assert_eq!((&r["renamed"], &r["removed"]), (&Value::Null, &json!([])), "{r}");
    for (n, was) in before {
        assert_eq!((part(s, 1, n).id, part(s, 1, n).placement, nets(s, 1, n)), was, "{n}");
    }
}

#[test]
fn added_board_parts_stay_with_their_own_schematic_parts() {
    let t = Temp::new("parts");
    let path = t.save(&mut design("Other", "R10", "OTHER"));
    let mut s = host();
    run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    let drawn = s.project.sheets[1].items.iter().find(|i| matches!(i.kind, sch::Kind::Component(_))).unwrap().id.0;
    assert_ne!(drawn, 2);
    assert_eq!(part(&s, 1, "R10").part, drawn.to_string());
    assert_eq!(lite(&mut s), ["R10"]);
    assert_eq!(nets(&s, 1, "R10"), ["OTHER0", "OTHER1"]);
    update_keeps(&mut s, &["R10"]);
}

/// A variant still names a deleted part by its id: an added part must not take that id.
#[test]
fn an_added_part_does_not_take_a_deleted_parts_id() {
    let t = Temp::new("deleted");
    let path = t.save(&mut design("Other", "R10", "OTHER"));
    let mut s = host();
    run(&mut s, "edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": 2}]}));
    run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    assert_eq!(lite(&mut s), ["R10"]);
}

/// A board part whose schematic part was deleted before the add names no part of the host.
#[test]
fn a_key_to_a_part_that_is_gone_stays_a_key_to_nothing() {
    let t = Temp::new("gone");
    let mut o = design("Other", "R10", "OTHER");
    run(&mut o, "edit.delete", json!({"items": [{"in": "sheet", "sheet": 0, "id": 2}]}));
    let path = t.save(&mut o);
    let mut s = host();
    run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    let key: u64 = part(&s, 1, "R10").part.parse().unwrap();
    assert!(!s.project.sheets.iter().flat_map(|d| d.items.iter()).any(|i| i.id.0 == key), "{key}");
    assert_eq!(lite(&mut s), ["R10"]);
}

/// A sheet used twice: the board parts name the sheet symbol of their channel as well.
#[test]
fn a_repeated_sheet_keeps_its_channels() {
    repeated_sheet_keeps_its_channels(0);
}

/// Only the first symbol's id is one the host has given out: both change, so the channels keep
/// their order and their names.
#[test]
fn a_repeated_sheet_keeps_the_order_of_its_channels() {
    repeated_sheet_keeps_its_channels(40);
}

/// `between` other objects lie between the ids of the two sheet symbols.
fn repeated_sheet_keeps_its_channels(between: u64) {
    let t = Temp::new(&format!("channels{between}"));
    let mut o = coppercraft_engine::session();
    run(&mut o, "project.new", json!({"name": "Other"}));
    run(&mut o, "sch.sheet.add", json!({"name": "Channel"}));
    resistor(&mut o, 0, "R10", "OTHER");
    run(&mut o, "sch.sheet.add", json!({"name": "Top"}));
    for y in ["4000mil", "2000mil"] {
        run(&mut o, "sch.place.sheet_symbol", json!({"sheet": 1, "at": ["2000mil", y], "child_sheet": "Channel"}));
        for k in 0..between {
            run(&mut o, "sch.place.wire", json!({"sheet": 1, "points": [[0, k * 1_000_000], ["100mil", k * 1_000_000]]}));
        }
    }
    run(&mut o, "pcb.board.add", json!({"name": "Other"}));
    run(&mut o, "pcb.update_from_schematic", json!({"board": 0}));
    let path = t.save(&mut o);
    let mut s = host();
    run(&mut s, "project.add_existing_to_project", json!({"path": path}));

    let ids = |want: fn(&sch::Kind) -> bool| -> Vec<u64> { s.project.sheets[1..].iter().flat_map(|d| d.items.iter()).filter(|i| want(&i.kind)).map(|i| i.id.0).collect() };
    let drawn = ids(|k| matches!(k, sch::Kind::Component(_)))[0];
    let mut expect: Vec<String> = ids(|k| matches!(k, sch::Kind::SheetSymbol(_))).iter().map(|sym| format!("{sym}/{drawn}")).collect();
    expect.sort();
    let mut keys: Vec<String> = s.project.boards[1].components.iter().map(|c| c.part.clone()).collect();
    keys.sort();
    assert_eq!(keys, expect);
    for c in &s.project.boards[1].components {
        assert_eq!(c.unique_id, format!("channel:{}", c.part));
    }
    assert_eq!(lite(&mut s), ["R10.1", "R10.2"]);
    update_keeps(&mut s, &["R10.1", "R10.2"]);
}

/// However a panel or sheet symbol spells its board or sheet, it goes on meaning the added one.
#[test]
fn a_panel_and_a_sheet_symbol_keep_their_own_child() {
    for child in ["Main", "main", "MAIN.pcbdoc"] {
        let t = Temp::new(&format!("child{}", child.len() + usize::from(child == "main") * 100));
        let mut o = coppercraft_engine::session();
        run(&mut o, "project.new", json!({"name": "Other"}));
        for name in ["Main", "Top"] {
            run(&mut o, "sch.sheet.add", json!({"name": name}));
            run(&mut o, "pcb.board.add", json!({"name": name}));
        }
        run(&mut o, "sch.place.sheet_symbol", json!({"sheet": 1, "at": ["2000mil", "2000mil"], "child_sheet": "Main"}));
        run(&mut o, "pcb.place.embedded_board", json!({"board": 1, "child": child, "spacing": ["50mm", "50mm"]}));
        let path = t.save(&mut o);
        let mut s = coppercraft_engine::session();
        run(&mut s, "project.new", json!({"name": "Here"}));
        run(&mut s, "sch.sheet.add", json!({"name": "main"}));
        run(&mut s, "pcb.board.add", json!({"name": "main"}));
        run(&mut s, "project.add_existing_to_project", json!({"path": path}));
        let p = &s.project;
        assert_eq!(coppercraft_model::panel::child(p, &p.boards[2].arrays[0]).unwrap().0, 1, "{child}");
        let symbol = p.sheets[2].items.iter().find_map(|i| if let sch::Kind::SheetSymbol(x) = &i.kind { Some(x) } else { None }).unwrap();
        assert_eq!(coppercraft_connect::child_sheet(p, symbol), Some(1), "{child}");
    }
}

/// A board on its own brings no sheets, so its keys would name the host's parts by chance.
#[test]
fn a_lone_board_goes_by_designator() {
    let t = Temp::new("lone");
    let mut o = design("Other", "R10", "OTHER");
    let path = t.save(&mut o);
    let lone = path.with_file_name(&o.project.boards[0].file).with_extension("ccpcb");
    let mut s = host();
    let r = run(&mut s, "project.add_existing_to_project", json!({"path": lone}));
    assert_eq!((&r["sheets"], &r["boards"]), (&json!([]), &json!([1])));
    assert_eq!(part(&s, 1, "R10").part, "");
    assert_eq!(lite(&mut s), ["R10"]);
    let was = (part(&s, 1, "R10").id, part(&s, 1, "R10").placement);
    let r = run(&mut s, "pcb.update_from_schematic", json!({"board": 1}));
    // R10 is not in this schematic: Update PCB takes it off, it never turns it into R1.
    assert_eq!((&r["renamed"], &r["removed"]), (&Value::Null, &json!(["R10"])), "{r}");
    assert_ne!((part(&s, 1, "R1").id, part(&s, 1, "R1").placement), was);
    assert_eq!(nets(&s, 1, "R1"), ["HERE0", "HERE1"]);
}

#[test]
fn stripped_pads_unions_and_pictures_come_along() {
    let t = Temp::new("references");
    let make = |name: &str, r: &str| {
        let mut s = design(name, r, name);
        run(&mut s, "pcb.stackup", json!({"board": 0, "layers": 4}));
        let ids: Vec<Value> = ["20mm", "25mm"].iter().map(|x| run(&mut s, "pcb.place.via", json!({"board": 0, "at": [x, "20mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": format!("{name}0")}))["id"].clone()).collect();
        (s, ids)
    };
    let (mut o, vias) = make("Other", "R10");
    run(&mut o, "pcb.tools.remove_unused_pad_shapes", json!({"all": true}));
    run(&mut o, "pcb.tools.convert.create_union_from_selected_objects", json!({"board": 0, "items": vias}));
    assert_eq!(o.project.boards[0].stripped_count(), 2);
    let png = t.0.join("dot.png");
    std::fs::write(&png, [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 0, 1, 0, 0, 0, 1]].concat()).unwrap();
    run(&mut o, "sch.place.drawing_tools.graphic", json!({"sheet": 0, "path": png, "a": [0, 0]}));
    let picture = o.project.images.keys().next().unwrap().clone();
    let path = t.save(&mut o);
    let (mut s, _) = make("Here", "R1");
    run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    let b = &s.project.boards[1];
    let vias: Vec<_> = b.items.iter().filter(|i| matches!(i.kind, pcb::Kind::Via(_))).map(|i| i.id).collect();
    assert_eq!(b.stripped_count(), 2);
    assert_eq!(b.stripped.iter().map(|x| x.id).collect::<Vec<_>>(), vias);
    assert_eq!(b.unions.len(), 1);
    assert_eq!(b.unions[0].members, vias);
    assert!(vias.iter().all(|v| *v != b.unions[0].id));
    assert!(s.project.images.contains_key(&picture));
}

#[test]
fn what_an_added_project_leaves_behind_is_named() {
    let t = Temp::new("left-out");
    let mut o = design("Other", "R10", "OTHER");
    let png = t.0.join("dot.png");
    std::fs::write(&png, [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 0, 1, 0, 0, 0, 1]].concat()).unwrap();
    run(&mut o, "project.logo", json!({"path": png}));
    run(&mut o, "project.variant.add", json!({"name": "No LED"}));
    run(&mut o, "sch.sheet.template.apply", json!({"company": "Acme", "rev": "A"}));
    let path = t.save(&mut o);
    let mut s = host();
    // The same value here is nothing lost.
    run(&mut s, "sch.sheet.template.apply", json!({"rev": "A"}));
    let r = run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    let said: Vec<&str> = r["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
    assert_eq!(said.len(), 3, "{said:?}");
    for (line, names) in said.iter().zip([["variants", "No LED", "project.variant.add"], ["parameters", "Company", "sch.sheet.template.apply"], ["logo", "logo.png", "project.logo"]]) {
        assert!(names.iter().all(|n| line.contains(n)), "{line}");
    }
    assert!(!said[1].contains("Revision"), "{}", said[1]);
    assert_eq!(s.project.variants.len(), 1);
    let r = run(&mut s, "sch.place.add_sheet_from_file", json!({"sheet": 0, "at": ["3000mil", "3000mil"], "path": path}));
    assert_eq!(r["warnings"].as_array().unwrap().len(), 3);
    // A project with nothing more than its documents leaves nothing out.
    let plain = Temp::new("left-out-none");
    let path = plain.save(&mut design("Plain", "R20", "PLAIN"));
    let r = run(&mut s, "project.add_existing_to_project", json!({"path": path}));
    assert_eq!(r["warnings"], json!([]));
}
