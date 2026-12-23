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
    // A template with border lines, and with no lone number in its title block.
    s.run("sch.sheet.set", json!({"sheet": 0, "template": "Standard"})).unwrap();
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
    s.run("sch.sheet.set", json!({"sheet": 0, "border_color": "#123456"})).unwrap();
    s.run("sch.sheet.set", json!({"sheet": 0, "border_color": null})).unwrap();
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

#[test]
fn net_connectivity_lists_pins_sheets_and_names() {
    let mut s = sheet();
    s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "designator": "R1", "at": ["2000mil", "2000mil"]})).unwrap();
    let pins = s.run("inspect.pins", json!({"designator": "R1"})).unwrap();
    let at = pins["pins"].as_array().unwrap().iter().find(|p| p["pin"] == "1" || p["number"] == "1").unwrap()["at"].clone();
    s.run("sch.place.net_label", json!({"sheet": 0, "at": [at["x"], at["y"]], "text": "SDA"})).unwrap();
    let r = s.run("reports.net_connectivity", json!({"net": "sda"})).unwrap();
    assert_eq!(r["count"], 1, "{r}");
    let n = &r["nets"][0];
    assert_eq!((n["pins"][0].clone(), n["sheets"][0].clone(), n["named_by"][0].clone()), (json!("R1.1"), json!("A"), json!("net label SDA")));
    let e = s.run("reports.net_connectivity", json!({"net": "CLK"})).unwrap_err().to_string();
    assert!(e.contains("no net CLK"), "{e}");
}

#[test]
fn component_management_and_the_footprint_report_say_where_parts_stand() {
    let mut s = sheet();
    for (d, x) in [("R1", "2000mil"), ("R2", "3000mil"), ("R3", "4000mil")] {
        s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "designator": d, "at": [x, "2000mil"]})).unwrap();
    }
    for item in &mut s.project.sheets[0].items {
        let sch::Kind::Component(c) = &mut item.kind else { continue };
        match c.designator.as_str() {
            "R2" => c.symbol.pins[0].name = "changed".into(),
            "R3" => { c.lib_ref = "GONE".into(); c.footprints.clear(); }
            _ => {}
        }
    }
    let r = s.run("sch.tools.component_management", json!({})).unwrap();
    assert_eq!((&r["current"], &r["out_of_date"], &r["not_in_library"]), (&json!(1), &json!(1), &json!(1)), "{r}");
    assert_eq!(r["rows"][0]["library"], "Built-in");
    let r = s.run("sch.tools.component_management", json!({"state": "out of date"})).unwrap();
    assert_eq!((&r["count"], &r["rows"][0]["designator"]), (&json!(1), &json!("R2")));
    let e = s.run("sch.tools.component_management", json!({"state": "old"})).unwrap_err().to_string();
    assert!(e.contains("out of date"), "{e}");
    let f = s.run("sch.tools.generate_footprint_report", json!({})).unwrap();
    assert_eq!((&f["count"], &f["footprints"][0]["designators"], &f["none"]), (&json!(1), &json!(["R1", "R2"]), &json!(["R3"])), "{f}");
    assert_eq!((&f["footprints"][0]["pads"], &f["footprints"][0]["in_library"]), (&json!(2), &json!(true)));
}

/// A saved project whose own library holds the part MINE, placed as R1.
fn with_library(name: &str) -> (Session, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("coppercraft-buttons-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = sheet();
    s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
    s.run("part.open", json!({"part": "RES-0603", "as": "MINE"})).unwrap();
    s.run("part.save", json!({"part": "MINE"})).unwrap();
    s.run("sch.place.part", json!({"sheet": 0, "part": "MINE", "at": ["2000mil", "2000mil"], "designator": "R1"})).unwrap();
    (s, dir)
}

fn in_file(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = coppercraft_parts::cclib::load(&dir.join("t.cclib")).unwrap().into_iter().map(|p| p.id).filter(|id| id != "RES-0603").collect();
    v.sort();
    v
}

#[test]
fn renaming_a_part_takes_its_file_its_tab_and_its_placed_components_along() {
    let (mut s, dir) = with_library("rename");
    s.run("part.set", json!({"part": "MINE", "description": "not saved yet"})).unwrap();
    let r = s.run("part.rename", json!({"part": "mine", "to": "OURS"})).unwrap();
    assert_eq!((&r["was"], &r["placed"]), (&json!("MINE"), &json!(["R1"])), "{r}");
    assert_eq!(in_file(&dir), ["OURS"]);
    assert!(s.library.get("MINE").is_none() && s.library.get("OURS").is_some());
    assert_eq!((s.editing[0].id.as_str(), s.editing[0].description.as_str()), ("OURS", "not saved yet"));
    assert_ne!(s.library.get("OURS").unwrap().description, "not saved yet");
    let rows = s.run("sch.tools.component_management", json!({})).unwrap();
    assert_eq!((&rows["rows"][0]["part"], &rows["rows"][0]["library"]), (&json!("OURS"), &json!("Project")), "{rows}");
    // Saving goes to the renamed part, and the project opens again with it.
    s.run("part.save", json!({"part": "OURS"})).unwrap();
    assert_eq!(in_file(&dir), ["OURS"]);
    s.run("project.save", json!({})).unwrap();
    let mut again = coppercraft_engine::session();
    again.run("project.open", json!({"path": dir.join("t.ccprj")})).unwrap();
    assert!(again.library.get("OURS").is_some() && again.uses_part("OURS"));
    for (part, to, says) in [("OURS", "RES-0603", "already exists"), ("RES-0603", "X", "built in"), ("OURS", "a/b", "slashes"), ("NOPE", "X", "library.search")] {
        let e = s.run("part.rename", json!({"part": part, "to": to})).unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_is_written_only_when_saved_and_a_used_part_is_not_removed() {
    let (mut s, dir) = with_library("copy");
    s.run("part.set", json!({"part": "MINE", "mpn": "ABC-1", "description": "edited"})).unwrap();
    let r = s.run("part.copy", json!({"part": "MINE"})).unwrap();
    assert_eq!(r["part"], "MINE_1", "{r}");
    assert!(r["note"].as_str().unwrap().contains("ABC-1"), "{r}");
    let copy = s.editing.iter().find(|p| p.id == "MINE_1").unwrap();
    assert!(copy.description == "edited" && copy.mpn.is_empty() && copy.verified.is_none());
    assert_eq!(in_file(&dir), ["MINE"]);
    s.run("part.save", json!({"part": "MINE_1"})).unwrap();
    assert_eq!(in_file(&dir), ["MINE", "MINE_1"]);

    let e = s.run("part.delete", json!({"part": "MINE"})).unwrap_err().to_string();
    assert!(e.contains("R1") && e.contains("sch.component.replace"), "{e}");
    assert_eq!(in_file(&dir), ["MINE", "MINE_1"]);
    s.run("part.delete", json!({"part": "MINE_1"})).unwrap();
    assert_eq!(in_file(&dir), ["MINE"]);
    assert!(s.library.get("MINE_1").is_none() && s.editing.iter().all(|p| p.id != "MINE_1"));
    // One that was never saved is only closed; a built-in one stays.
    s.run("part.new", json!({"id": "FRESH"})).unwrap();
    s.run("part.delete", json!({"part": "FRESH"})).unwrap();
    assert!(s.editing.iter().all(|p| p.id != "FRESH"));
    assert!(s.run("part.delete", json!({"part": "CAP-0603"})).unwrap_err().to_string().contains("built in"));
    let _ = std::fs::remove_dir_all(&dir);
}
