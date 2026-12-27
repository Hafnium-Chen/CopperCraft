//! Plain net labels are written where KiCad can name a net by its sheet path, and every file that
//! writes a net name uses KiCad's name for it.

mod common;
use common::*;
use coppercraft_model::geom::{Placement, mm, pt};
use coppercraft_model::pcb::{self, Board, Footprint, Item, Kind as PcbKind, Layer, Net, NetClass, NetId, Pad, PadShape};
use coppercraft_model::sch::{Kind, Sheet};
use coppercraft_model::{Id, Project};
use std::path::Path;

fn sheet(id: u64, name: &str, label: &str) -> Sheet {
    let at = pt(mm(100.0), mm(100.0));
    let items = vec![
        item(1, Kind::Component(resistor("R1", "1k", at, "uid-R1"))),
        wire(2, pt(mm(105.08), mm(100.0)), pt(mm(120.0), mm(100.0))),
        label(3, pt(mm(120.0), mm(100.0)), label),
    ];
    Sheet { id: Id(id), name: name.into(), file: format!("{name}.SchDoc"), size: pt(mm(297.0), mm(210.0)), items: items.into_iter().map(Into::into).collect(), ..Default::default() }
}

fn board(nets: &[&str]) -> Board {
    let pads = nets.iter().enumerate().map(|(k, _)| Item {
        id: Id(10 + k as u64),
        origin: None,
        net: None,
        kind: PcbKind::Pad(Pad {
            name: "1".into(),
            at: pt(0, 0),
            angle: 0.0,
            layer: Layer::Copper(0),
            shape: PadShape::Round,
            size: pt(mm(1.0), mm(1.0)),
            bottom: None,
            mid: None,
            expansion: Default::default(),
            hole: None,
            net: Some(NetId(k as u32)),
        }),
    }).collect();
    let footprint = Footprint { name: "R_0805".into(), description: String::new(), items: pads, bodies: vec![] };
    let component = pcb::Component {
        id: Id(1),
        origin: None,
        designator: "R1".into(),
        placement: coppercraft_model::geom::BoardPlacement::from_xf(Placement { at: pt(0, 0), rotation: 0.0, mirror: false }),
        footprint,
        params: vec![],
        unique_id: "uid-R1".into(),
        locked: false,
        part: Default::default(),
    };
    Board {
        id: Id(50),
        name: "Main".into(),
        file: "Main.PcbDoc".into(),
        nets: nets.iter().map(|n| Net { name: (*n).into() }).collect(),
        components: vec![component.into()],
        ..Default::default()
    }
}

fn one_sheet(label: &str) -> Project {
    let mut p = Project::new("demo");
    p.sheets = vec![sheet(1, "A", label).into()];
    p.boards = vec![board(&[label]).into()];
    p
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn one_sheet_labels_are_plain_and_the_board_carries_the_sheet_path() {
    let p = one_sheet("SDA");
    let dir = temp_dir("plain-one");
    let files = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let sch = read(&dir, "demo.kicad_sch");
    let pcb = read(&dir, "demo.kicad_pcb");
    std::fs::remove_dir_all(&dir).ok();
    assert!(sch.contains("(label \"SDA\""), "{sch}");
    assert!(!sch.contains("(global_label \"SDA\""), "{sch}");
    assert_eq!(pcb.matches("(net 1 \"/SDA\")").count(), 2, "the net table and the pad: {pcb}");
    assert!(!files.warnings.iter().any(|w| w.contains("more than one net")), "{:?}", files.warnings);
}

#[test]
fn a_name_on_two_flat_sheets_keeps_a_global_label_on_each() {
    let mut p = Project::new("demo");
    p.sheets = vec![sheet(1, "A", "NET_A").into(), sheet(2, "B", "NET_A").into()];
    p.boards = vec![board(&["NET_A"]).into()];
    let dir = temp_dir("plain-flat");
    coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let a = read(&dir, "A.kicad_sch");
    let b = read(&dir, "B.kicad_sch");
    let pcb = read(&dir, "demo.kicad_pcb");
    std::fs::remove_dir_all(&dir).ok();
    for text in [&a, &b] {
        assert_eq!(text.matches("(global_label \"NET_A\"").count(), 1, "{text}");
    }
    assert!(pcb.contains("(net 1 \"NET_A\")"), "{pcb}");
}

#[test]
fn net_classes_patterns_and_rule_conditions_use_kicads_name() {
    let mut p = one_sheet("SDA");
    let b = &mut p.boards[0];
    b.classes = vec![NetClass { name: "Power".into(), nets: vec!["SDA".into()] }];
    let mut r = pcb::Rule::new(pcb::RuleKind::Clearance, "SDA gap", 1);
    r.set("SCOPE1EXPRESSION", "InNet('SDA')");
    r.set("SCOPE2EXPRESSION", "All");
    r.set("GAP", "0.3mm");
    b.rules.push(r);
    let dir = temp_dir("plain-classes");
    let files = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let pro: serde_json::Value = serde_json::from_str(&read(&dir, "demo.kicad_pro")).unwrap();
    let patterns = pro["net_settings"]["netclass_patterns"].as_array().unwrap();
    assert!(patterns.iter().any(|q| q["pattern"] == "/SDA"), "{patterns:?}");
    let dru = read(&dir, "demo.kicad_dru");
    std::fs::remove_dir_all(&dir).ok();
    assert!(dru.contains("A.NetName == '/SDA'"), "{dru}");
    assert!(files.rules.is_some());
}

#[test]
fn a_slash_inside_a_name_is_escaped_but_the_path_slash_is_not() {
    let mut p = one_sheet("A/B");
    p.boards[0].classes = vec![NetClass { name: "Busy".into(), nets: vec!["A/B".into()] }];
    let mut r = pcb::Rule::new(pcb::RuleKind::Clearance, "Busy gap", 1);
    r.set("SCOPE1EXPRESSION", "InNet('A/B')");
    r.set("SCOPE2EXPRESSION", "All");
    r.set("GAP", "0.3mm");
    p.boards[0].rules.push(r);
    let dir = temp_dir("plain-slash");
    let files = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let sch = read(&dir, "demo.kicad_sch");
    let pcb = read(&dir, "demo.kicad_pcb");
    let pro: serde_json::Value = serde_json::from_str(&read(&dir, "demo.kicad_pro")).unwrap();
    let dru = read(&dir, "demo.kicad_dru");
    let root = coppercraft_kicad::sexpr::parse(&pcb).unwrap();
    let back = coppercraft_kicad::import::own_net_name(&root, "/A{slash}B");
    let other = coppercraft_kicad::import::own_net_name(&coppercraft_kicad::sexpr::parse("(kicad_pcb (generator \"other\"))").unwrap(), "/A{slash}B");
    std::fs::remove_dir_all(&dir).ok();
    assert!(sch.contains("(label \"A{slash}B\""), "{sch}");
    assert!(pcb.contains("(net 1 \"/A{slash}B\")"), "{pcb}");
    assert!(pro["net_settings"]["netclass_patterns"].as_array().unwrap().iter().any(|q| q["pattern"] == "/A{slash}B"));
    assert!(dru.contains("A.NetName == '/A{slash}B'"), "{dru}");
    assert_eq!(back, "A/B");
    assert_eq!(other, "/A{slash}B");
    assert_eq!(files.boards.len(), 1);
}

#[test]
fn a_board_alone_keeps_our_names() {
    let mut p = Project::new("demo");
    p.boards = vec![board(&["A/B"]).into()];
    assert!(coppercraft_kicad::kicad_net_names(&p).is_empty());
    let dir = temp_dir("plain-board");
    coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let pcb = read(&dir, "demo.kicad_pcb");
    std::fs::remove_dir_all(&dir).ok();
    assert!(pcb.contains("(net 1 \"A/B\")"), "{pcb}");
}

#[test]
fn the_round_trip_gives_our_names_back() {
    let p = one_sheet("SDA");
    let dir = temp_dir("plain-round");
    let files = coppercraft_kicad::write_project(&p, &dir, "demo").unwrap();
    let board = coppercraft_kicad::sexpr::parse(&read(&dir, "demo.kicad_pcb")).unwrap();
    let back = coppercraft_kicad::import::own_net_name(&board, "/SDA");
    let names = coppercraft_kicad::kicad_net_names(&p);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(names.get("SDA").map(String::as_str), Some("/SDA"));
    assert_eq!(back, "SDA");
    assert_eq!(files.boards.len(), 1);
}
