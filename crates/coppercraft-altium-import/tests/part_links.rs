//! A board part written with no Altium original still names its schematic part. Hand-made designs only.

use coppercraft_altium::pcb::PcbDoc;
use coppercraft_model::geom::{BoardPlacement, pt};
use coppercraft_model::pcb::{Board, Component as Placed, Footprint};
use coppercraft_model::sch::{Component, Item, Kind, Sheet, SheetSymbol};
use coppercraft_model::{Id, Project};
use std::collections::BTreeMap;

fn item(id: u64, kind: Kind) -> Item {
    Item { id: Id(id), origin: None, kind, style: Default::default() }
}

fn symbol(id: u64, name: &str, file: &str) -> Item {
    item(id, Kind::SheetSymbol(SheetSymbol { name: name.into(), file: file.into(), size: pt(25_400_000, 25_400_000), ..Default::default() }))
}

fn part(id: u64, designator: &str, lib_ref: &str, unique_id: &str, unit: (u32, u32)) -> Item {
    let c = Component { designator: designator.into(), part: unit.0, part_count: unit.1, placement: Default::default(), symbol: Default::default(), lib_ref: lib_ref.into(), description: String::new(), params: vec![], footprints: vec![], unique_id: unique_id.into(), shown: None, attrs: Default::default() };
    item(id, Kind::Component(c))
}

fn placed(id: u64, designator: &str, key: &str, unique_id: &str) -> Placed {
    Placed { part: key.into(), id: Id(id), origin: None, designator: designator.into(), placement: BoardPlacement { at: pt(0, 0), rotation: 0.0, mirror: false }, footprint: Footprint { name: "R0603".into(), ..Default::default() }, params: vec![], unique_id: unique_id.into(), locked: false }
}

fn sheet(file: &str, items: Vec<Item>) -> Sheet {
    Sheet { name: file.trim_end_matches(".SchDoc").into(), file: file.into(), size: pt(279_400_000, 215_900_000), items: items.into_iter().map(Into::into).collect(), ..Default::default() }
}

/// The design written as new files: the warnings, each board record's (designator, id path,
/// library reference), and the designs read back.
fn round(name: &str, p: &Project) -> (Vec<String>, Vec<(String, String, String)>, Project) {
    let dir = std::env::temp_dir().join(format!("coppercraft-links-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = coppercraft_altium_import::writeback::export_new(p, &dir).unwrap();
    let doc = PcbDoc::read(&dir.join("B.PcbDoc")).unwrap();
    let get = |c: &coppercraft_altium::pcb::PropRecord, k: &str| c.get(k).unwrap_or_default();
    let records = doc.components().iter().map(|c| (get(c, "SOURCEDESIGNATOR"), get(c, "SOURCEUNIQUEID"), get(c, "SOURCELIBREFERENCE"))).collect();
    let back = coppercraft_altium_import::import(&dir.join("P.PrjPcb")).unwrap().project;
    std::fs::remove_dir_all(&dir).unwrap();
    (report.warnings, records, back)
}

/// The designator and library reference each board part's key leads to after reading back.
fn paired(p: &Project) -> Vec<(String, Option<(String, String)>)> {
    let by_id: BTreeMap<String, (String, String)> = p.sheets.iter().flat_map(|s| &s.items).filter_map(|i| match &i.kind {
        Kind::Component(c) => Some((i.id.0.to_string(), (c.designator.clone(), c.lib_ref.clone()))),
        _ => None,
    }).collect();
    p.boards[0].components.iter().map(|c| (c.designator.clone(), c.part.rsplit('/').next().and_then(|k| by_id.get(k)).cloned())).collect()
}

fn unlinked(warnings: &[String]) -> Vec<&String> {
    warnings.iter().filter(|w| w.contains("schematic part")).collect()
}

/// Parts of an imported design: on the top sheet, on a sheet used twice (each use has its own
/// path), and a part whose units are on two symbols. Their ids are Altium paths already.
#[test]
fn every_part_names_its_schematic_part_by_its_path() {
    let mut p = Project::new("P");
    p.sheets.push(sheet("Top.SchDoc", vec![
        symbol(1, "LEFT", "Child.SchDoc"), symbol(2, "RIGHT", "Child.SchDoc"),
        part(3, "R1", "RES", "AAAAAAAA", (1, 1)), part(4, "U1", "OPAMP", "", (2, 2)), part(5, "U1", "OPAMP", "", (1, 2)),
    ]).into());
    p.sheets.push(sheet("Child.SchDoc", vec![part(6, "C1", "CAP", "CCCCCCCC", (1, 1))]).into());
    let mut b = Board { name: "B".into(), file: "B.PcbDoc".into(), ..Default::default() };
    for c in [placed(20, "R9", "3", "\\AAAAAAAA"), placed(21, "C1A", "1/6", "\\LLLLLLLL\\CCCCCCCC"), placed(22, "C1B", "2/6", "\\RRRRRRRR\\CCCCCCCC"), placed(23, "U1", "5", "")] {
        b.components.push(c.into());
    }
    p.boards.push(b.into());
    let (warnings, records, back) = round("paths", &p);
    assert!(unlinked(&warnings).is_empty(), "{warnings:?}");
    assert_eq!(records[0], ("R9".into(), "\\AAAAAAAA".into(), "RES".into()));
    let depth = |k: usize| records[k].1.matches('\\').count();
    assert_eq!((depth(1), depth(2), depth(3)), (2, 2, 1), "{records:?}");
    assert!(records[1].1.ends_with("\\CCCCCCCC") && records[2].1.ends_with("\\CCCCCCCC") && records[1].1 != records[2].1, "{records:?}");
    assert_eq!(records.iter().map(|r| r.2.as_str()).collect::<Vec<_>>(), ["RES", "CAP", "CAP", "OPAMP"]);
    let some = |d: &str, l: &str| Some((d.to_string(), l.to_string()));
    assert_eq!(paired(&back).into_iter().map(|p| p.1).collect::<Vec<_>>(), [some("R1", "RES"), some("C1", "CAP"), some("C1", "CAP"), some("U1", "OPAMP")]);
    // The two uses of the child sheet stay two parts.
    assert_ne!(back.boards[0].components[1].part, back.boards[0].components[2].part);
}

/// A project saved before board parts had keys: the Altium ids, then the designators, say which.
/// Two unnumbered parts are two parts.
#[test]
fn parts_without_a_key_are_found_by_id_then_designator() {
    let mut p = Project::new("P");
    p.sheets.push(sheet("Top.SchDoc", vec![part(3, "R1", "RES", "AAAAAAAA", (1, 1)), part(4, "C1", "CAP", "", (1, 1)), part(5, "R?", "RES", "", (1, 1)), part(6, "R?", "RES", "", (1, 1)), part(7, "R8", "RES", "BBBBBBBB", (1, 1))]).into());
    let mut b = Board { name: "B".into(), file: "B.PcbDoc".into(), ..Default::default() };
    // An alternate part that a variant fits keeps the variant's name on its path, as Altium has it.
    for c in [placed(20, "R7", "", "\\AAAAAAAA"), placed(21, "C1", "", ""), placed(22, "R7", "", "\\AAAAAAAA@Lite"), placed(23, "R1", "99", "\\BBBBBBBB")] {
        b.components.push(c.into());
    }
    p.boards.push(b.into());
    let (warnings, records, back) = round("keys", &p);
    assert!(unlinked(&warnings).is_empty(), "{warnings:?}");
    assert_eq!([&records[0].1, &records[2].1, &records[3].1], ["\\AAAAAAAA", "\\AAAAAAAA@Lite", "\\BBBBBBBB"]);
    let ids: Vec<&str> = back.sheets[0].items.iter().filter_map(|i| match &i.kind { Kind::Component(c) => Some(c.unique_id.as_str()), _ => None }).collect();
    assert_eq!(records[1].1, format!("\\{}", ids[1]));
    assert_ne!(ids[2], ids[3], "two parts share an id");
}

/// A part whose schematic part is gone keeps the id it had, and is named in a warning; one that
/// was only ever on the board is written without an id. Channels of a Repeat are warned about.
#[test]
fn parts_with_no_schematic_part_are_said() {
    let mut p = Project::new("P");
    p.sheets.push(sheet("Top.SchDoc", vec![symbol(1, "Repeat(CH,1,2)", "Child.SchDoc")]).into());
    p.sheets.push(sheet("Child.SchDoc", vec![part(6, "C1", "CAP", "CCCCCCCC", (1, 1))]).into());
    let mut b = Board { name: "B".into(), file: "B.PcbDoc".into(), ..Default::default() };
    for c in [placed(20, "R5", "", "\\GONEGONE"), placed(21, "M1", "", ""), placed(22, "C1.1", "1:1/6", "channel:1:1/6"), placed(23, "C1.2", "1:2/6", "channel:1:2/6")] {
        b.components.push(c.into());
    }
    p.boards.push(b.into());
    let (warnings, records, _) = round("gone", &p);
    let said = unlinked(&warnings);
    assert_eq!(said.len(), 2, "{warnings:?}");
    assert!(said[0].contains("R5") && !said[0].contains("M1") && !said[0].contains("C1"), "{said:?}");
    assert!(said[1].contains("C1.1") && said[1].contains("C1.2"), "{said:?}");
    assert_eq!((records[0].1.as_str(), records[1].1.as_str()), ("\\GONEGONE", ""));
    assert!(records[2].1.ends_with("\\CCCCCCCC") && records[2].1 == records[3].1, "{records:?}");
    assert_eq!((records[1].2.as_str(), records[2].2.as_str()), ("", "CAP"));
}

/// Every real project: each board part that has a schematic part leads to the same one after the
/// round trip. Only the links are written, so this is quick on the largest boards too.
#[test]
fn corpus_parts_keep_their_schematic_parts() {
    let (mut projects, mut parts) = (0, 0);
    for prj in coppercraft_altium::corpus_files(&["PrjPcb"]) {
        let Ok(imported) = coppercraft_altium_import::import(&prj) else { continue };
        let mut p = imported.project;
        p.name = "P".into();
        p.models.clear();
        p.images.clear();
        p.boards.truncate(1);
        let Some(b) = p.boards.first_mut() else { continue };
        b.name = "B".into();
        b.file = "B.PcbDoc".into();
        b.items.clear();
        b.shelved.clear();
        for c in &mut b.components {
            c.footprint.items.clear();
            c.footprint.bodies.clear();
        }
        for s in &mut p.sheets {
            s.items.retain(|i| matches!(i.kind, Kind::Component(_) | Kind::SheetSymbol(_)));
            for i in &mut s.items {
                if let Kind::Component(c) = &mut i.kind {
                    c.symbol = Default::default();
                    c.attrs = Default::default();
                }
            }
            s.frame.border_color = None;
        }
        let before = paired(&p);
        let (warnings, records, back) = round(&format!("corpus{projects}"), &p);
        let after = paired(&back);
        assert_eq!(before.len(), after.len(), "project {projects}: parts");
        // Alternates that a variant fits, and parts under a mask, have no key before or after.
        let lost = before.iter().zip(&after).filter(|(b, a)| b.1.is_some() && a.1 != b.1).count();
        let paths = |p: &Project| p.boards[0].components.iter().filter(|c| c.part.contains('/')).count();
        println!("project {projects}: {} parts, {} paired before, {} after, {lost} lost, {} by a path ({} before), {} with no id, {} warnings", before.len(), before.iter().filter(|b| b.1.is_some()).count(), after.iter().filter(|b| b.1.is_some()).count(), paths(&back), paths(&p), records.iter().filter(|r| r.1.is_empty()).count(), unlinked(&warnings).len());
        assert_eq!(lost, 0, "project {projects}: parts that lost or changed their schematic part");
        projects += 1;
        parts += before.len();
    }
    println!("{projects} projects, {parts} parts");
}
