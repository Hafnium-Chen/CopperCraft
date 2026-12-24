//! A sheet's own settings (parameters, paper, border, title block, zones, colour) reach the
//! SchDoc they were imported from (#621). Hand-made sheets, and public ones when
//! `COPPERCRAFT_CORPUS` names their folder.

use coppercraft_altium::sch::{Record, RecordType, SchDoc};
use coppercraft_altium_import::import;
use coppercraft_altium_import::writeback::{Report, export_new, render};
use coppercraft_model::geom::{Point, pt};
use coppercraft_model::sch::{Font, Item, Kind, Sheet};
use coppercraft_model::{Id, Param, Project};
use std::path::{Path, PathBuf};

const A4: Point = Point { x: 292_100_000, y: 193_040_000 };

fn param(name: &str, value: &str) -> Param {
    Param { name: name.into(), value: value.into() }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc-sheet-settings-{}-{name}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A sheet with a wire and three parameters, as read from a new Altium file.
fn original(dir: &Path) -> (Project, PathBuf) {
    let mut p = Project::new("P");
    let wire = Item { id: Id(2), origin: None, style: Default::default(), kind: Kind::Wire { points: vec![pt(25_400_000, 25_400_000), pt(50_800_000, 25_400_000)], style: Default::default() } };
    let params = vec![param("Title", "Power"), param("Revision", "A"), param("Drawn", "me")];
    p.sheets.push(Sheet { id: Id(1), name: "Top".into(), file: "Top.SchDoc".into(), size: A4, items: vec![wire.into()], params, ..Default::default() }.into());
    export_new(&p, dir).unwrap();
    let src = dir.join("P.PrjPcb");
    (import(&src).unwrap().project, src)
}

/// Export into a new folder and read it back: the project, the first sheet's file and the report.
fn back(p: &Project, src: &Path, out: &Path) -> (Project, SchDoc, Report) {
    let (files, report) = render(p, src).unwrap();
    for (name, bytes) in &files {
        let to = out.join(name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    let read = import(&out.join(src.file_name().unwrap())).unwrap().project;
    (read, SchDoc::read(&out.join("Top.SchDoc")).unwrap(), report)
}

/// The same paper to the smallest step of Altium's units, 2.54 nm.
fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 3 && (a.y - b.y).abs() < 3
}

/// Whether the record is the sheet's own or a parameter of it.
fn setting(r: &Record) -> bool {
    r.kind() == Some(RecordType::Sheet) || (r.kind() == Some(RecordType::Parameter) && r.owner_index().is_none_or(|o| o == 0))
}

fn head(d: &SchDoc) -> &Record {
    d.objects().iter().find(|r| r.kind() == Some(RecordType::Sheet)).unwrap()
}

#[test]
fn sheet_parameters_are_changed_renamed_added_and_deleted() {
    let dir = folder("params");
    let (mut p, src) = original(&dir.join("in"));
    let before = SchDoc::read(&dir.join("in/Top.SchDoc")).unwrap();
    // Title changes, Revision gets another name, Drawn goes and two come.
    p.sheets[0].params = vec![param("Title", "Größe"), param("Rev", "A"), param("Checked", "you"), param("Bad", "a|b")];
    let (read, doc, report) = back(&p, &src, &dir.join("out"));
    assert_eq!(read.sheets[0].params, [param("Title", "Größe"), param("Rev", "A"), param("Checked", "you")]);
    assert!(report.warnings.len() == 1 && report.warnings[0].contains("sheet parameters Bad were not"), "{:?}", report.warnings);
    let others = |d: &SchDoc| d.objects().iter().filter(|r| !setting(r)).cloned().collect::<Vec<_>>();
    assert!(others(&doc) == others(&before) && head(&doc) == head(&before));
    assert_eq!(doc.header.records[0].get_i64("WEIGHT"), Some(doc.objects().len() as i64));

    // Fewer than before: the record goes, and the count with it.
    p.sheets[0].params = vec![param("Drawn", "me")];
    let (read, doc, report) = back(&p, &src, &dir.join("fewer"));
    assert_eq!((read.sheets[0].params.clone(), report.warnings), (vec![param("Drawn", "me")], vec![]));
    assert_eq!(doc.objects().len(), before.objects().len() - 2);
    _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paper_border_and_zones_are_written() {
    let dir = folder("paper");
    let (mut p, src) = original(&dir.join("in"));
    let sheet = &mut p.sheets[0];
    (sheet.size, sheet.template) = (pt(420_000_000, 297_000_000), "Edge Border".into());
    (sheet.frame.x_zones, sheet.frame.y_zones, sheet.frame.margin, sheet.frame.sheet_color) = (8, 5, 7_620_000, Some(0x0010_2030));
    let (read, doc, report) = back(&p, &src, &dir.join("custom"));
    let (now, want) = (&read.sheets[0], &p.sheets[0]);
    assert!(close(now.size, want.size) && now.template == want.template, "{:?} {}", now.size, now.template);
    assert_eq!((now.frame.x_zones, now.frame.y_zones, now.frame.margin), (8, 5, 7_620_000));
    assert_eq!(head(&doc).get_i64("AREACOLOR"), Some(0x0030_2010));
    assert_eq!(report.warnings, Vec::<String>::new());

    // A paper that Altium has, with nothing of its own about the frame, is that paper there.
    let sheet = &mut p.sheets[0];
    (sheet.size, sheet.frame, sheet.template) = (pt(A4.y, A4.x), Default::default(), "None".into());
    let (read, doc, _) = back(&p, &src, &dir.join("standard"));
    let h = head(&doc);
    assert_eq!((h.get("USECUSTOMSHEET"), h.get("SHEETSTYLE"), h.get_i64("WORKSPACEORIENTATION")), (None, None, Some(1)));
    assert_eq!((read.sheets[0].size, &*read.sheets[0].template, h.get("BORDERON")), (pt(A4.y, A4.x), "None", None));
    _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_altium_has_no_place_for_is_named() {
    let dir = folder("named");
    let (mut p, src) = original(&dir.join("in"));
    let sheet = &mut p.sheets[0];
    sheet.template = "Compact".into();
    (sheet.frame.border_color, sheet.frame.hide_zones) = (Some(0x00ff_0000), true);
    sheet.system_font = Font { size: 5_080_000, ..sheet.system_font.clone() };
    let (_, _, report) = back(&p, &src, &dir.join("out"));
    let all = report.warnings.join("\n");
    for what in ["no sheet template Compact", "its own standard title block", "border colour, hidden reference zones, system font"] {
        assert!(all.contains(what), "{what}: {all}");
    }
    _ = std::fs::remove_dir_all(&dir);
}

/// On every public sheet: a parameter changed, one added and the paper made larger. All of it is
/// read back, and no record but the sheet's own and its parameters changes.
#[test]
fn corpus_sheet_settings_reach_the_file() {
    let Ok(root) = std::env::var("COPPERCRAFT_CORPUS") else { return };
    let Some(src) = find(Path::new(&root), "prjpcb").into_iter().next() else { return };
    let mut p = import(&src).unwrap().project;
    let grown = |s: Point| s + pt(25_400_000, 12_700_000);
    for s in &mut p.sheets {
        s.size = grown(s.size);
        if let Some(x) = s.params.first_mut() {
            x.value = "Changed".into();
        }
        s.params.push(param("Added Here", "7"));
    }
    let (files, _) = render(&p, &src).unwrap();
    let (mut sheets, mut wrong) = (0, 0);
    for s in &p.sheets {
        let (_, bytes) = files.iter().find(|(n, _)| n.replace('\\', "/") == s.file.replace('\\', "/")).unwrap();
        let dir = folder("corpus");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("One.SchDoc");
        std::fs::write(&file, bytes).unwrap();
        let read = import(&file).unwrap().project;
        let now = SchDoc::read(&file).unwrap();
        let was = SchDoc::read(&src.parent().unwrap().join(&s.file)).ok();
        let kept = |d: &SchDoc| d.objects().iter().filter(|r| !setting(r)).cloned().collect::<Vec<_>>();
        let same = was.is_none_or(|w| kept(&w) == kept(&now));
        sheets += 1;
        let found = [same, read.sheets[0].params == s.params, close(read.sheets[0].size, s.size)];
        if found != [true; 3] {
            println!("{}: other records, parameters, paper as wanted: {found:?}", s.file);
            wrong += 1;
        }
        _ = std::fs::remove_dir_all(&dir);
    }
    println!("{sheets} sheets, {wrong} wrong");
    assert_eq!(wrong, 0);
}

/// Every file of a public design that nobody edited comes back byte for byte.
#[test]
fn corpus_without_edits_is_unchanged() {
    let Ok(root) = std::env::var("COPPERCRAFT_CORPUS") else { return };
    let root = Path::new(&root);
    let src = find(root, "prjpcb").into_iter().chain(find(root, "pcbdoc")).next().unwrap();
    let (files, report) = render(&import(&src).unwrap().project, &src).unwrap();
    let differ = files.iter().filter(|(n, bytes)| std::fs::read(src.parent().unwrap().join(n)).unwrap() != *bytes).count();
    println!("{} files without edits, {differ} differ, {} warnings", files.len(), report.warnings.len());
    assert!(!files.is_empty() && differ == 0);
}

fn find(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
        if e.is_dir() {
            found.extend(find(&e, ext));
        } else if e.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
            found.push(e);
        }
    }
    found.sort();
    found
}
