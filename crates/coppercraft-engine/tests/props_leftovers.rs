//! Properties rows set through `sch.set_property`: a part's Design Item ID, and a text frame's
//! Border Width and Clip To Area.

use coppercraft_engine::Session;
use coppercraft_model::sch;
use serde_json::json;

fn frame(s: &Session) -> sch::TextFrame {
    match &s.project.sheets[0].items[0].kind {
        sch::Kind::TextFrame(f) => f.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn text_frame_border_width_and_clip_to_area() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
    let r = s.run("sch.place.drawing_tools.text_frame", json!({"sheet": 0, "a": ["1000mil", "1000mil"], "b": ["1500mil", "1500mil"], "text": "a very long line that cannot fit in the frame", "border": true})).unwrap();
    let id = r["id"].clone();
    s.run("sch.set_property", json!({"sheet": 0, "id": id, "props": {"border_width": "Large", "clip": true, "word_wrap": false}})).unwrap();
    let f = frame(&s);
    assert_eq!(f.style.border_width, Some(sch::LineWidth::Large));
    let lines = coppercraft_gerber::ttf::frame_lines(&f, 12_700_000 - 2 * f.margin().0);
    assert_eq!(lines.len(), 1);
    assert!(!lines[0].is_empty() && lines[0].len() < f.text.len() && f.text.starts_with(&lines[0]), "clipped to {:?}", lines[0]);
    s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "clip", "value": false})).unwrap();
    let f = frame(&s);
    assert_eq!(coppercraft_gerber::ttf::frame_lines(&f, 100), vec![f.text.clone()], "without Clip To Area the line runs on");
    s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "border_width", "value": "Small"})).unwrap();
    assert_eq!(frame(&s).style.border_width, None, "the default is stored as nothing");
    let e = s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "border_width", "value": "Huge"})).unwrap_err().to_string();
    assert!(e.contains("Smallest, Small, Medium or Large"), "{e}");
}

#[test]
fn design_item_id_defaults_to_the_library_reference_and_can_be_set() {
    let mut s = coppercraft_engine::session();
    s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
    let part = s.run("sch.place.part", json!({"sheet": 0, "part": "RES-0603", "at": ["1000mil", "1000mil"]})).unwrap();
    let id = part["id"].clone();
    let get = |s: &Session| match &s.project.sheets[0].items[0].kind {
        sch::Kind::Component(c) => (c.design_item_id().to_string(), c.lib_ref.clone(), c.attrs.design_item_id.clone()),
        _ => unreachable!(),
    };
    let (shown, lib, stored) = get(&s);
    assert_eq!(shown, lib);
    assert!(stored.is_empty());
    s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "design_item_id", "value": "RES-0603-LIB7"})).unwrap();
    assert_eq!(get(&s), ("RES-0603-LIB7".to_string(), lib.clone(), "RES-0603-LIB7".to_string()), "the library reference stays");
    s.run("sch.set_property", json!({"sheet": 0, "id": id, "name": "design_item_id", "value": ""})).unwrap();
    assert_eq!(get(&s), (lib.clone(), lib, String::new()), "an empty value puts the library reference back");
}
