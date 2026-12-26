//! Altium keeps the first 50 points of a wire as `X1,Y1`... and the others as `EX51,EY51`...
//! after an `EXTRALOCATIONCOUNT`. Hand-made sheets only.

use coppercraft_altium::sch::{Record, RecordType, SchDoc};
use coppercraft_altium_import::writeback::{Report, export_new, render};
use coppercraft_altium_import::{import, sheet_read_otherwise};
use coppercraft_model::geom::{Placement, Point, pt};
use coppercraft_model::sch::{Component, Item, Kind, Pin, PinType, Sheet};
use coppercraft_model::{Id, Project};
use std::path::{Path, PathBuf};

const STEP: i64 = 2_540_000;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc-long-wires-{}-{name}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Stairs of `n` points, half a unit off Altium's grid so that they need their `_FRAC` parts.
fn stairs(n: usize, y: i64) -> Vec<Point> {
    (0..n as i64).map(|i| pt((10 + (i + 1) / 2) * STEP + STEP / 2, (y + i / 2) * STEP)).collect()
}

fn item(id: u64, kind: Kind) -> Item {
    Item { id: Id(id), origin: None, style: Default::default(), kind }
}

fn wire(id: u64, points: Vec<Point>, bus: bool) -> Item {
    item(id, if bus { Kind::Bus { points, style: Default::default() } } else { Kind::Wire { points, style: Default::default() } })
}

/// A part whose one pin ends at `at`.
fn part(id: u64, designator: &str, at: Point) -> Item {
    let pin = Pin { number: "1".into(), name: "1".into(), at: pt(0, 0), length: STEP, angle: 0.0, electrical: PinType::Passive, hidden: false, hide_name: false, hide_number: false, part: 1, number_size: 0, name_size: 0, hidden_net: None };
    let mut c = Component { designator: designator.into(), part: 1, part_count: 1, placement: Placement::default(), symbol: Default::default(), lib_ref: "TP".into(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
    c.placement.at = at - pin.hot();
    c.symbol.pins.push(pin);
    item(id, Kind::Component(c))
}

/// A new Altium project with a wire of `n` points from TP1 to TP2 and a bus of as many.
fn original(n: usize, dir: &Path) -> (Project, PathBuf) {
    let mut p = Project::new("P");
    let points = stairs(n, 10);
    let items = [part(2, "TP1", points[0]), part(3, "TP2", points[n - 1]), wire(4, points, false), wire(5, stairs(n, 100), true)];
    p.sheets.push(Sheet { id: Id(1), name: "Top".into(), file: "Top.SchDoc".into(), size: pt(400_000_000, 500_000_000), items: items.into_iter().map(Into::into).collect(), ..Default::default() }.into());
    export_new(&p, dir).unwrap();
    let src = dir.join("P.PrjPcb");
    (import(&src).unwrap().project, src)
}

/// The points of the wires, or of the buses.
fn points(p: &Project, bus: bool) -> Vec<Vec<Point>> {
    p.sheets[0].items.iter().filter_map(|i| match &i.kind {
        Kind::Wire { points, .. } if !bus => Some(points.clone()),
        Kind::Bus { points, .. } if bus => Some(points.clone()),
        _ => None,
    }).collect()
}

fn set_points(p: &mut Project, change: impl Fn(&mut Vec<Point>)) {
    for i in &mut p.sheets[0].items {
        if let Kind::Wire { points, .. } | Kind::Bus { points, .. } = &mut i.kind {
            change(points);
        }
    }
}

/// Every wire and bus in the file is in Altium's form, with its counts before its points.
fn in_altiums_form(doc: &SchDoc, counts: &[usize]) {
    let lines: Vec<&Record> = doc.objects().iter().filter(|r| matches!(r.kind(), Some(RecordType::Wire | RecordType::Bus))).collect();
    assert_eq!(lines.len(), counts.len());
    for (r, &n) in lines.into_iter().zip(counts) {
        let at = |key: &str| r.fields().iter().position(|(k, _)| k == key);
        assert_eq!((r.count("LOCATIONCOUNT"), r.count("EXTRALOCATIONCOUNT")), (n.min(50) as i64, n.saturating_sub(50) as i64));
        assert_eq!((r.vertices().len(), at("X51"), at("EX50"), at(&format!("EX{}", n + 1))), (n, None, None, None));
        assert_eq!(at("EXTRALOCATIONCOUNT").is_some(), n > 50);
        if n > 50 {
            assert!(at("Y50") < at("EXTRALOCATIONCOUNT") && at("EXTRALOCATIONCOUNT") < at("EX51") && at(&format!("EY{n}")).is_some());
        }
    }
}

/// Export over the original and read it back: the project, the sheet's file and the report.
fn back(p: &Project, src: &Path, out: &Path) -> (Project, SchDoc, Report) {
    let (files, report) = render(p, src).unwrap();
    std::fs::create_dir_all(out).unwrap();
    files.iter().for_each(|(name, bytes)| std::fs::write(out.join(name), bytes).unwrap());
    (import(&out.join("P.PrjPcb")).unwrap().project, SchDoc::read(&out.join("Top.SchDoc")).unwrap(), report)
}

fn unchanged(p: &Project, src: &Path) -> Report {
    let (files, report) = render(p, src).unwrap();
    let (_, bytes) = files.iter().find(|f| f.0.ends_with("Top.SchDoc")).unwrap();
    assert!(*bytes == std::fs::read(src.with_file_name("Top.SchDoc")).unwrap(), "the SchDoc changed");
    report
}

#[test]
fn a_wire_of_any_length_is_read_whole_and_joins_its_pins() {
    for n in [50, 51, 120] {
        let dir = folder(&format!("read-{n}"));
        let (p, src) = original(n, &dir);
        in_altiums_form(&SchDoc::read(&dir.join("Top.SchDoc")).unwrap(), &[n, n]);
        assert_eq!((points(&p, false), points(&p, true)), (vec![stairs(n, 10)], vec![stairs(n, 100)]));
        let nets = coppercraft_connect::netlist(&p).nets;
        assert!(nets.iter().any(|net| net.pins.len() == 2), "TP2 is on the last point of {n}");
        assert!(unchanged(&p, &src).warnings.is_empty());
        _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn an_edited_or_new_long_wire_is_written_whole() {
    let dir = folder("edit");
    for (from, to) in [(120, 120), (120, 60), (120, 50), (60, 120), (50, 51), (30, 120), (51, 2)] {
        let (mut p, src) = original(from, &dir.join(format!("{from}-{to}")));
        set_points(&mut p, |w| *w = stairs(to, w[0].y / STEP + 3));
        p.sheets[0].items.push(wire(90, stairs(70, 180), false).into());
        let (read, doc, report) = back(&p, &src, &dir.join(format!("out-{from}-{to}")));
        in_altiums_form(&doc, &[to, to, 70]);
        assert_eq!((points(&read, false), points(&read, true)), (points(&p, false), points(&p, true)), "{from} to {to}: {:?}", report.warnings);
    }
    _ = std::fs::remove_dir_all(&dir);
}

/// Before `LONG_REV` only the first 50 points were read. That is no edit, so the file keeps its wire.
#[test]
fn an_older_import_does_not_cut_the_wire_in_the_file() {
    let dir = folder("older");
    let (read, src) = original(120, &dir);
    let mut older = read.clone();
    older.sheets[0].imported = 4;
    set_points(&mut older, |w| w.truncate(50));
    let report = unchanged(&older, &src);
    assert!(report.warnings.iter().any(|w| w.contains("a wire of 120 points")), "{:?}", report.warnings);
    assert!(sheet_read_otherwise(4, &read).is_some_and(|w| w.contains("import it again")));

    set_points(&mut older, |w| w.iter_mut().for_each(|p| p.x += STEP));
    let report = unchanged(&older, &src);
    assert!(report.warnings.iter().any(|w| w.contains("changed here") && w.contains("import it again")), "{:?}", report.warnings);

    let (short, _) = original(50, &dir.join("short"));
    assert_eq!(sheet_read_otherwise(4, &short), None);
    _ = std::fs::remove_dir_all(&dir);
}

/// An older CopperCraft wrote `LOCATIONCOUNT=60` with `X51`. It is read, and written right once edited.
#[test]
fn a_long_wire_from_an_older_export_is_read_and_put_right() {
    let dir = folder("plain");
    let (whole, src) = original(60, &dir);
    let file = dir.join("Top.SchDoc");
    let mut doc = SchDoc::read(&file).unwrap();
    for r in doc.objects_mut().iter_mut().filter(|r| r.count("EXTRALOCATIONCOUNT") > 0) {
        let plain = r.fields().iter().filter(|(k, _)| k != "EXTRALOCATIONCOUNT").map(|(k, v)| match k.as_str() {
            "LOCATIONCOUNT" => (k.clone(), b"60".to_vec()),
            _ => (k.strip_prefix('E').filter(|k| k.starts_with(['X', 'Y'])).unwrap_or(k).to_string(), v.clone()),
        });
        *r = Record::new_text(plain.collect());
    }
    doc.write(&file).unwrap();
    let mut p = import(&src).unwrap().project;
    assert_eq!((points(&p, false), points(&p, true)), (points(&whole, false), points(&whole, true)));
    p.sheets[0].imported = 4;
    unchanged(&p, &src);
    set_points(&mut p, |w| w[55].x += STEP);
    let (read, doc, _) = back(&p, &src, &dir.join("out"));
    in_altiums_form(&doc, &[60, 60]);
    assert_eq!((points(&read, false), points(&read, true)), (points(&p, false), points(&p, true)));
    _ = std::fs::remove_dir_all(&dir);
}
