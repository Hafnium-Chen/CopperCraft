//! The schematic editor controls that used to show a Soon badge (issue 392): each one runs as a
//! command, and refuses with the fix.

use coppercraft_engine::Session;
use coppercraft_model::frame::{self, Prim};
use coppercraft_model::sch;
use serde_json::json;

fn sheet() -> Session {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "A", "size": "A4"})).unwrap();
    s
}

#[test]
fn sheet_colour_border_and_zones_are_document_options() {
    let mut s = sheet();
    let prims = |s: &Session| frame::draw(&s.project, 0);
    let numbers = |p: &[Prim]| p.iter().filter(|p| matches!(p, Prim::Text { text, .. } if text.len() < 3 && text.parse::<u32>().is_ok())).count();
    let rects = |p: &[Prim]| p.iter().filter(|p| matches!(p, Prim::Rect { .. })).count();
    let (zones, boxes) = (numbers(&prims(&s)), rects(&prims(&s)));
    assert!(zones > 0 && boxes > 0);
    let r = s.run("sch.sheet.set", json!({"sheet": 0, "sheet_color": "#E8F4FF", "show_zones": false})).unwrap();
    assert_eq!(r["sheet_color"], "#E8F4FF", "{r}");
    assert_eq!((r["show_zones"].clone(), r["show_border"].clone()), (json!(false), json!(true)));
    assert_eq!(frame::paper_color(&s.project.sheets[0]), 0xE8F4FF);
    assert_eq!(numbers(&prims(&s)), 0);
    s.run("sch.sheet.set", json!({"sheet": 0, "show_border": false, "show_zones": true})).unwrap();
    assert!(rects(&prims(&s)) < boxes && numbers(&prims(&s)) == zones);
    // The usual paper again, and both written only when they differ from it.
    s.run("sch.sheet.set", json!({"sheet": 0, "sheet_color": null, "show_border": true})).unwrap();
    assert_eq!(s.project.sheets[0].frame, sch::SheetFrame::default());
    assert_eq!(frame::paper_color(&s.project.sheets[0]), frame::PAPER);
    // A colour that is not one changes nothing.
    let e = s.run("sch.sheet.set", json!({"sheet": 0, "show_border": false, "sheet_color": "cream"})).unwrap_err().to_string();
    assert!(e.contains("cream") && e.contains("FFCC00"), "{e}");
    assert!(!s.project.sheets[0].frame.hide_border);
}

#[test]
fn sheet_parameters_are_added_changed_and_removed() {
    let mut s = sheet();
    s.run("sch.sheet.set", json!({"sheet": 0, "params": [{"name": "Project Manager", "value": "Sam"}]})).unwrap();
    s.run("sch.sheet.set", json!({"sheet": 0, "params": [{"name": "project manager", "value": "Alex"}]})).unwrap();
    let have = |s: &Session| s.project.sheets[0].params.iter().map(|p| (p.name.clone(), p.value.clone())).collect::<Vec<_>>();
    assert_eq!(have(&s), [("Project Manager".to_string(), "Alex".to_string())]);
    let e = s.run("sch.sheet.set", json!({"sheet": 0, "title": "X", "remove_params": ["Budget"]})).unwrap_err().to_string();
    assert!(e.contains("no parameter `Budget`") && e.contains("Project Manager"), "{e}");
    assert_eq!(have(&s).len(), 1, "a refused change leaves the title alone too");
    s.run("sch.sheet.set", json!({"sheet": 0, "remove_params": ["PROJECT MANAGER"]})).unwrap();
    assert!(have(&s).is_empty());
}

#[test]
fn labels_and_ports_take_colours_and_fonts() {
    let mut s = sheet();
    let label = s.run("sch.place.net_label", json!({"sheet": 0, "at": ["1000mil", "1000mil"], "text": "SDA"})).unwrap()["id"].clone();
    let power = s.run("sch.place.power_port", json!({"sheet": 0, "at": ["1300mil", "2000mil"], "net": "VCC"})).unwrap()["id"].clone();
    let port = s.run("sch.place.port", json!({"sheet": 0, "at": ["2000mil", "1000mil"], "name": "TX"})).unwrap()["id"].clone();
    let item = |s: &Session, id: &serde_json::Value| s.project.sheets[0].items.iter().find(|i| json!(i.id.0) == *id).unwrap().clone();
    s.run("sch.set_property", json!({"sheet": 0, "id": label, "name": "colour", "value": "#0055AA"})).unwrap();
    assert_eq!(item(&s, &label).style.color, Some(0x0055AA));
    s.run("sch.set_property", json!({"sheet": 0, "id": power, "props": {"color": "#AA0000", "font_size": "100mil", "font": "Inter", "bold": true}})).unwrap();
    let p = item(&s, &power);
    let sch::Kind::PowerPort(pp) = &p.kind else { panic!() };
    assert_eq!((p.style.color, pp.font.size), (Some(0xAA0000), 2_540_000));
    assert!(!pp.font.face.is_stroke(), "bold needs a real typeface: {:?}", pp.font.face);
    s.run("sch.set_property", json!({"sheet": 0, "id": port, "props": {"border_colour": "#112233", "fill_colour": "#FFEEDD", "text_colour": "#445566", "font_size": "80mil"}})).unwrap();
    let p = item(&s, &port);
    let sch::Kind::Port(q) = &p.kind else { panic!() };
    assert_eq!((p.style.color, p.style.fill, q.text_color, q.font.size), (Some(0x112233), Some(0xFFEEDD), Some(0x445566), 2_032_000));
    // Null is the usual colour again, and the file line loses the key.
    s.run("sch.set_property", json!({"sheet": 0, "id": port, "props": {"border_colour": null, "fill_colour": null, "text_colour": null, "font_size": 0}})).unwrap();
    let p = item(&s, &port);
    assert!(p.style == sch::Style::default() && !serde_json::to_string(&p).unwrap().contains("text_color"));
    let e = s.run("sch.set_property", json!({"sheet": 0, "id": label, "name": "colour", "value": "blue"})).unwrap_err().to_string();
    assert!(e.contains("blue"), "{e}");
    assert_eq!(item(&s, &label).style.color, Some(0x0055AA));
}
