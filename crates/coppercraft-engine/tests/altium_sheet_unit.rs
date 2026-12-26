//! The unit of a sheet goes through import and export: Altium connects a wire that ends a few
//! nanometres from its pin on a sheet in mm, and leaves it open on one in its default unit.

use coppercraft_altium::sch::{RecordType, SchDoc};
use coppercraft_model::Project;
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch::{Item, Kind, Sheet};
use serde_json::json;
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc-sheet-unit-{}-{name}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Sheets with one wire each, by name, unit and where the wire ends.
fn project(sheets: &[(&str, Option<u8>, Point)]) -> Project {
    let mut p = Project { name: "Units".into(), ..Default::default() };
    for &(name, display_unit, end) in sheets {
        let (id, wire) = (p.new_id(), p.new_id());
        let wire = Item { id: wire, origin: None, style: Default::default(), kind: Kind::Wire { points: vec![pt(0, end.y), end], style: Default::default() } };
        p.sheets.push(Sheet { id, name: name.into(), file: format!("{name}.SchDoc"), size: pt(279_400_000, 215_900_000), items: vec![wire.into()], display_unit, ..Default::default() }.into());
    }
    p
}

/// Exports as new files by the command, and gives the project file.
fn export(p: Project, dir: &Path) -> PathBuf {
    let mut s = coppercraft_engine::session();
    s.project = p;
    s.run("export.altium", json!({"dir": dir, "new_files": true})).unwrap();
    std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|x| x == "PrjPcb")).unwrap()
}

/// The unit in the record of a written sheet.
fn unit(dir: &Path, name: &str) -> Option<i64> {
    let d = SchDoc::read(&dir.join(format!("{name}.SchDoc"))).unwrap();
    d.objects().iter().find(|r| r.kind() == Some(RecordType::Sheet)).unwrap().get_i64("DISPLAY_UNIT")
}

const MIL: i64 = 25_400;

#[test]
fn a_sheet_keeps_the_unit_of_its_original() {
    let (first, again) = (folder("first"), folder("again"));
    // Units that the places alone would not give.
    let original = export(project(&[("Metric", Some(1), pt(1000 * MIL, 500 * MIL)), ("Inch", Some(0), pt(1_234_567, 7_000_000)), ("Default", Some(4), pt(1_234_567, 7_000_000))]), &first);
    let mut s = coppercraft_engine::session();
    s.run("project.import_altium", json!({"path": original})).unwrap();
    export(s.project.clone(), &again);
    for dir in [&first, &again] {
        assert_eq!(["Metric", "Inch", "Default"].map(|n| unit(dir, n)), [Some(1), Some(0), Some(4)]);
        _ = std::fs::remove_dir_all(dir);
    }
}

/// A sheet made here, or imported before the unit was kept.
#[test]
fn a_sheet_with_no_unit_gets_the_one_its_wires_need() {
    let dir = folder("none");
    export(project(&[("Metric", None, pt(3_000_000, 7_000_000)), ("Mils", None, pt(1000 * MIL, 505 * MIL))]), &dir);
    assert_eq!(["Metric", "Mils"].map(|n| unit(&dir, n)), [Some(1), Some(4)]);
    _ = std::fs::remove_dir_all(&dir);
}
