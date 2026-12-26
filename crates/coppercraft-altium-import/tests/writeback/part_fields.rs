//! Part texts, heights, types and Design Item IDs, and what an older project keeps.

use super::*;

/// One part per `(side, rotation)`, each with a silkscreen text at record angle `angle` and a
/// hidden designator at record angle 20.
fn synthetic_part_texts(path: &Path, parts: &[(&str, f64)], angle: f64) {
    use coppercraft_altium::pcb::{Primitive, build};
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NAME", "Top Layer")]));
    for (c, (side, rotation)) in parts.iter().enumerate() {
        let y = (1000 * (c + 1)).to_string() + "mil";
        doc.components_mut().push(PropRecord::from_pairs(&[("X", "1000mil".into()), ("Y", y), ("ROTATION", rotation.to_string()), ("LAYER", side.to_string()), ("SOURCEDESIGNATOR", format!("R{c}")), ("NAMEON", "FALSE".into())]));
        let name = format!("R{c}");
        for (text, role, a) in [("AB", None, angle), (name.as_str(), Some(true), 20.0)] {
            let wide = doc.wide_strings().len() as u32;
            doc.wide_strings_mut().push(build::wide_string(wide, text));
            let mut t = build::text(text, wide, role);
            t.set_layer_id(if *side == "BOTTOM" { 34 } else { 33 });
            t.set_x(12_000_000);
            t.set_y(10_000_000 * (c as i32 + 1) + 500_000);
            t.set_height(600_000);
            t.set_stroke_width(60_000);
            t.set_rotation(a);
            t.set_mirrored(*side == "BOTTOM");
            t.set_component(Some(c as u16));
            doc.texts_mut().push(t);
        }
    }
    doc.to_compound().write(path).unwrap();
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    !(1e-6..=360.0 - 1e-6).contains(&d)
}

/// The board text of part `c` as the Gerber, app view and PDF place it.
fn placed(p: &coppercraft_model::Project, c: usize) -> coppercraft_model::pcb::Text {
    let part = &p.boards[0].components[c];
    let t = part.footprint.items.iter().find_map(|i| match &i.kind {
        Kind::Text(t) => Some(t),
        _ => None,
    });
    coppercraft_gerber::font::placed_text(t.expect("a text on the part"), &part.placement.xf())
}

/// Each part's text, imported from `doc`, plots at its record's angle, position and mirror.
fn assert_texts_match(p: &coppercraft_model::Project, doc: &PcbDoc, parts: usize) {
    for c in 0..parts {
        let (rec, t) = (&doc.texts()[2 * c], placed(p, c));
        assert!(same_angle(t.angle, rec.rotation()), "part {c}: plots at {} for a record at {}", t.angle, rec.rotation());
        assert!((t.at.x - i64::from(rec.x()) * 254 / 100).abs() <= 3 && (t.at.y - i64::from(rec.y()) * 254 / 100).abs() <= 3, "part {c}: position");
        assert_eq!(t.mirror, rec.mirrored(), "part {c}: mirror");
    }
}

#[test]
fn part_texts_plot_at_the_records_angle_on_both_sides() {
    let parts = [("BOTTOM", 45.0), ("BOTTOM", 90.0), ("TOP", 45.0), ("TOP", 90.0)];
    for (n, angle) in [0.0, 30.0].into_iter().enumerate() {
        let dir = scratch(&format!("part-texts-{n}"));
        let src = dir.join("in").join("Board.PcbDoc");
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        synthetic_part_texts(&src, &parts, angle);
        let mut imp = coppercraft_altium_import::import(&src).unwrap();
        assert_texts_match(&imp.project, &PcbDoc::read(&src).unwrap(), parts.len());

        let r = coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("same")).unwrap();
        assert!(r.changed.is_empty() && r.warnings.is_empty(), "{:?} {:?}", r.changed, r.warnings);
        assert!(std::fs::read(dir.join("same/Board.PcbDoc")).unwrap() == std::fs::read(&src).unwrap());

        // Turn the first and third parts, flip the second and fourth: both texts of each follow.
        for (c, part) in imp.project.boards[0].components.iter_mut().enumerate() {
            let part = &mut **part;
            if c % 2 == 0 {
                part.placement.rotation += 30.0;
            } else {
                part.placement.mirror = !part.placement.mirror;
            }
        }
        coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("edit")).unwrap();
        let doc = PcbDoc::read(&dir.join("edit/Board.PcbDoc")).unwrap();
        assert_texts_match(&imp.project, &doc, parts.len());
        let back = coppercraft_altium_import::import(&dir.join("edit/Board.PcbDoc")).unwrap();
        assert_texts_match(&back.project, &doc, parts.len());
        // The hidden designator has no twin in the design; it turns or flips with its part.
        let orig = PcbDoc::read(&src).unwrap();
        for (c, (side, rotation)) in parts.iter().enumerate() {
            let (was, now) = (orig.texts()[2 * c + 1].rotation(), doc.texts()[2 * c + 1].rotation());
            // Flipped: a part at r keeps a text at r - a (bottom) or a - r (top) in its own frame.
            let want = if c % 2 == 0 { was + 30.0 } else { 2.0 * rotation - was };
            assert!(same_angle(now, want), "{side} part {c}: hidden designator at {now}, not {want}");
        }
    }
}

/// Altium's part height is read, kept as it is written, and only a changed one goes back.
#[test]
fn a_part_height_is_read_and_a_changed_one_is_written_back() {
    use coppercraft_model::pcb::COMPONENT_HEIGHT;
    let dir = scratch("part-heights");
    let src = dir.join("in").join("Board.PcbDoc");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    synthetic_part_texts(&src, &[("TOP", 0.0), ("BOTTOM", 0.0), ("TOP", 0.0)], 0.0);
    let mut doc = PcbDoc::read(&src).unwrap();
    for (c, h) in [(0, "68.8976mil"), (1, "40mil")] {
        doc.components_mut()[c].set("HEIGHT", h);
    }
    doc.to_compound().write(&src).unwrap();
    let heights = |path: &Path| -> Vec<String> { coppercraft_altium_import::import(path).unwrap().project.boards[0].components.iter().map(|c| coppercraft_model::param(&c.params, COMPONENT_HEIGHT).unwrap().to_string()).collect() };
    assert_eq!(heights(&src), ["68.8976mil", "40mil", "0mil"], "no height is Altium's 0");

    let mut p = coppercraft_altium_import::import(&src).unwrap().project;
    let r = coppercraft_altium_import::writeback::export(&p, &src, &dir.join("same")).unwrap();
    assert!(r.changed.is_empty() && r.warnings.is_empty(), "{:?} {:?}", r.changed, r.warnings);
    // Imported before heights were read, from a design whose library has a `ComponentHeight` of its own.
    let mut old = p.clone();
    old.boards[0].components[1].params = vec![coppercraft_model::Param { name: "ComponentHeight".into(), value: "1.1mm".into() }];
    let r = coppercraft_altium_import::writeback::export(&old, &src, &dir.join("old")).unwrap();
    assert!(r.changed.is_empty(), "{:?}", r.changed);
    assert_eq!(heights(&dir.join("old/Board.PcbDoc")), ["68.8976mil", "40mil", "0mil"]);
    p.boards[0].components[1].params.iter_mut().find(|p| p.name == COMPONENT_HEIGHT).unwrap().value = "55mil".into();
    let r = coppercraft_altium_import::writeback::export(&p, &src, &dir.join("edit")).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(heights(&dir.join("edit/Board.PcbDoc")), ["68.8976mil", "55mil", "0mil"]);
    let doc = PcbDoc::read(&dir.join("edit/Board.PcbDoc")).unwrap();
    assert_eq!(doc.components()[2].get("HEIGHT"), None, "a part without one is left as it was");
}

/// Parts R1 to R`n` with `kind` in their component record, and an ordinary C1.
fn typed_parts(path: &Path, n: usize, kind: &str) {
    use coppercraft_altium::ole::Stream;
    use coppercraft_altium::sch::{Record as R, RecordStream};
    let rec = |s: String| R::from_payload(0, format!("{s}\0").into_bytes());
    let mut records = vec![rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|".into()), rec("|RECORD=31|FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial|".into())];
    let parts = (1..=n).map(|i| (format!("R{i}"), kind)).chain([("C1".into(), "|COMPONENTKIND=0")]);
    for (i, (d, kind)) in parts.enumerate() {
        let me = records.len() - 1; // OWNERINDEX counts objects after the header record
        records.push(rec(format!("|RECORD=1|LIBREFERENCE=X|PARTCOUNT=2|CURRENTPARTID=1|LOCATION.X={}|LOCATION.Y=100{kind}|", 100 * (i + 1))));
        records.push(rec(format!("|RECORD=34|OWNERINDEX={me}|LOCATION.X={}|LOCATION.Y=110|NAME=Designator|TEXT={d}|", 100 * (i + 1))));
    }
    let data = RecordStream { records, trailing: vec![] }.encode().unwrap();
    Compound { streams: vec![Stream { path: "/FileHeader".into(), data }], ..Compound::default() }.write(path).unwrap();
}

#[test]
fn part_types_are_read_and_written_and_an_unknown_one_is_named_and_kept() {
    use coppercraft_altium::sch::SchDoc;
    use coppercraft_model::sch::PartType;
    let path = scratch("types").join("Main.SchDoc");
    let special = |p: &Path| -> Vec<String> { coppercraft_altium_import::import(p).unwrap().warnings.into_iter().filter(|w| w.contains("special type")).collect() };
    let part = |p: &coppercraft_model::Project, d: &str| p.sheets[0].items.iter().find_map(|i| match &i.kind { coppercraft_model::sch::Kind::Component(c) if c.designator == d => Some(c.attrs.kind), _ => None }).unwrap();
    let set = |p: &mut coppercraft_model::Project, d: &str, kind| p.sheets[0].items.iter_mut().for_each(|i| if let coppercraft_model::sch::Kind::Component(c) = &mut i.kind && c.designator == d { c.attrs.kind = kind });
    for (kind, want) in [("|COMPONENTKIND=4", PartType::NetTie), ("|COMPONENTKIND=1", PartType::Mechanical), ("|COMPONENTKINDVERSION2=5", PartType::StandardNoBom)] {
        typed_parts(&path, 2, kind);
        assert!(special(&path).is_empty());
        let mut p = coppercraft_altium_import::import(&path).unwrap().project;
        assert_eq!((part(&p, "R1"), part(&p, "C1")), (want, PartType::Standard));
        // A Type changed here is in the written sheet, and only on that part.
        set(&mut p, "R1", PartType::NetTieInBom);
        let (files, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
        assert!(report.warnings.iter().all(|w| !w.contains("Type")), "{:?}", report.warnings);
        std::fs::write(&path, &files[0].1).unwrap();
        let back = coppercraft_altium_import::import(&path).unwrap().project;
        assert_eq!((part(&back, "R1"), part(&back, "R2"), part(&back, "C1")), (PartType::NetTieInBom, want, PartType::Standard));
        // Standard may only mean the sheet was imported before types were read: Altium's stays.
        set(&mut p, "R1", PartType::Standard);
        let (files, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
        assert!(report.warnings.iter().any(|w| w.contains("R1") && w.contains("Standard")), "{:?}", report.warnings);
        std::fs::write(&path, &files[0].1).unwrap();
        assert_eq!(part(&coppercraft_altium_import::import(&path).unwrap().project, "R1"), PartType::NetTieInBom);
    }
    typed_parts(&path, 12, "|COMPONENTKINDVERSION3=6");
    let w = special(&path);
    assert!(w.len() == 1 && w[0].contains("R10 and 2 more:") && !w[0].contains("R11") && !w[0].contains("C1") && w[0].contains("BOM"), "{w:?}");
    typed_parts(&path, 2, "");
    assert!(special(&path).is_empty());

    // Move R1 and write the sheet back: both parts still have the type Altium gave them.
    typed_parts(&path, 2, "|COMPONENTKINDVERSION2=5");
    let mut p = coppercraft_altium_import::import(&path).unwrap().project;
    let moved = p.sheets[0].items.iter_mut().find_map(|i| match &mut i.kind { coppercraft_model::sch::Kind::Component(c) if c.designator == "R1" => Some(c), _ => None }).unwrap();
    moved.placement.at = moved.placement.at + pt(2_540_000, 0);
    let (files, _) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
    let (before, after) = (SchDoc::read(&path).unwrap(), SchDoc::from_compound(Compound::from_bytes(&files[0].1).unwrap()).unwrap());
    let kinds = |d: &SchDoc| d.objects().iter().filter_map(|r| r.get_i64("COMPONENTKINDVERSION2")).collect::<Vec<_>>();
    assert_eq!((kinds(&before), kinds(&after)), (vec![5, 5], vec![5, 5]));
    let changed = before.objects().iter().zip(after.objects()).filter(|(a, b)| a != b).count();
    assert!(changed == 1 || changed == 2, "only R1's own records change: {changed}");
}

/// A project saved before the importer read compile masks and Connect To nets has neither. Writing
/// it back keeps Altium's, and still moves the part; a mask drawn or moved here is written.
#[test]
fn an_older_project_keeps_altiums_compile_mask_and_hidden_nets() {
    use coppercraft_altium::ole::Stream;
    use coppercraft_altium::sch::{Record as R, RecordStream, SchDoc};
    use coppercraft_model::sch::Kind;
    let path = scratch("masks").join("Main.SchDoc");
    let records = [
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|",
        "|RECORD=31|FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial|",
        "|RECORD=1|LIBREFERENCE=X|PARTCOUNT=2|CURRENTPARTID=1|LOCATION.X=500|LOCATION.Y=100|",
        "|RECORD=34|OWNERINDEX=1|NAME=Designator|TEXT=U1|",
        "|RECORD=2|OWNERINDEX=1|OWNERPARTID=1|LOCATION.X=500|LOCATION.Y=100|PINLENGTH=10|PINCONGLOMERATE=4|NAME=VDD|DESIGNATOR=1|",
        "|RECORD=41|OWNERINDEX=3|OWNERPARTID=-1|TEXT=+3V3|NAME=HiddenNetName|",
        "|RECORD=211|OWNERPARTID=-1|LOCATION.X=50|LOCATION.Y=50|CORNER.X=200|CORNER.Y=200|",
    ].map(|s| R::from_payload(0, format!("{s}\0").into_bytes())).to_vec();
    Compound { streams: vec![Stream { path: "/FileHeader".into(), data: RecordStream { records, trailing: vec![] }.encode().unwrap() }], ..Compound::default() }.write(&path).unwrap();
    let write = |p: &coppercraft_model::Project| {
        let (files, report) = coppercraft_altium_import::writeback::render(p, &path).unwrap();
        (files.first().map(|f| SchDoc::from_compound(Compound::from_bytes(&f.1).unwrap()).unwrap()), report.warnings)
    };
    let corners = |d: &SchDoc| d.objects().iter().filter(|r| r.get_i64("RECORD") == Some(211)).filter_map(|r| r.get_i64("CORNER.X")).collect::<Vec<_>>();

    let imported = coppercraft_altium_import::import(&path).unwrap().project;
    let mut old = imported.clone();
    old.sheets[0].items.retain(|i| !matches!(i.kind, Kind::CompileMask { .. }));
    for i in &mut old.sheets[0].items {
        if let Kind::Component(c) = &mut i.kind {
            assert_eq!(c.symbol.pins[0].hidden_net.take().as_deref(), Some("+3V3"));
            c.placement.at = c.placement.at + pt(2_540_000, 0);
        }
    }
    let (doc, warned) = write(&old);
    let doc = doc.unwrap();
    assert_eq!(corners(&doc), [200]);
    assert!(doc.objects().iter().any(|r| r.get_str("TEXT").as_deref() == Some("+3V3")));
    assert!(doc.objects().iter().any(|r| r.get_i64("RECORD") == Some(1) && r.get_i64("LOCATION.X") == Some(510)));
    assert!(warned.len() == 1 && warned[0].contains("compile masks that are not in this project"), "{warned:?}");

    let mut new = imported.clone();
    let mask = new.sheets[0].items.iter_mut().find(|i| matches!(i.kind, Kind::CompileMask { .. })).unwrap();
    mask.kind = Kind::CompileMask { a: pt(50 * 254_000, 50 * 254_000), b: pt(300 * 254_000, 200 * 254_000) };
    let mut drawn = (**mask).clone();
    (drawn.id, drawn.origin) = (coppercraft_model::Id(9_999), None);
    drawn.kind = Kind::CompileMask { a: pt(0, 0), b: pt(70 * 254_000, 70 * 254_000) };
    new.sheets[0].items.push(drawn.into());
    let (doc, warned) = write(&new);
    assert_eq!(corners(&doc.unwrap()), [300, 70], "{warned:?}");
}

#[test]
fn a_design_item_id_is_read_and_only_one_set_on_the_part_is_written_back() {
    use coppercraft_altium::sch::SchDoc;
    use coppercraft_model::sch::{Component, Kind};
    let path = scratch("design-item-id").join("Main.SchDoc");
    typed_parts(&path, 2, "|DESIGNITEMID=PN-100");
    let imported = coppercraft_altium_import::import(&path).unwrap().project;
    let part = |p: &mut coppercraft_model::Project, d: &str| -> Component { p.sheets[0].items.iter().find_map(|i| match &i.kind { Kind::Component(c) if c.designator == d => Some(c.clone()), _ => None }).unwrap() };
    let set = |p: &mut coppercraft_model::Project, d: &str, id: &str| p.sheets[0].items.iter_mut().for_each(|i| if let Kind::Component(c) = &mut i.kind && c.designator == d { c.attrs.design_item_id = id.into() });
    let mut p = imported.clone();
    assert_eq!((part(&mut p, "R1").design_item_id().to_string(), part(&mut p, "R1").lib_ref), ("PN-100".into(), "X".into()));
    assert!(part(&mut p, "C1").attrs.design_item_id.is_empty(), "a part without the key shows its library reference");
    let ids = |bytes: &[u8]| SchDoc::from_compound(Compound::from_bytes(bytes).unwrap()).unwrap().objects().iter().filter_map(|r| r.get_str("DESIGNITEMID")).collect::<Vec<_>>();
    assert_eq!(ids(&std::fs::read(&path).unwrap()), ["PN-100", "PN-100"]);
    let before = std::fs::read(&path).unwrap();

    // A sheet imported before the ID was read has none on its parts: Altium's own stay.
    set(&mut p, "R1", "");
    set(&mut p, "R2", "");
    let (files, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("not written back")), "{:?}", report.warnings);
    let records = |bytes: &[u8]| SchDoc::from_compound(Compound::from_bytes(bytes).unwrap()).unwrap().objects().to_vec();
    assert!(files.iter().all(|f| records(&f.1) == records(&before)), "no record changes");

    // One changed in CopperCraft is written, on that part only.
    let mut p = imported;
    set(&mut p, "R2", "PN-200");
    let (files, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("not written back")), "{:?}", report.warnings);
    assert_eq!(ids(&files[0].1), ["PN-100", "PN-200"]);
    let (was, now) = (SchDoc::read(&path).unwrap(), SchDoc::from_compound(Compound::from_bytes(&files[0].1).unwrap()).unwrap());
    assert_eq!(was.objects().iter().zip(now.objects()).filter(|(a, b)| a != b).count(), 1, "only R2's record changes");
}

/// A new part is written as a copy of one on the sheet that is like it, but with its own Design Item
/// ID and Type: with the other part's, the BOM bought the wrong thing.
#[test]
fn a_copied_part_is_written_with_its_own_design_item_id_and_type() {
    use coppercraft_altium::sch::SchDoc;
    use coppercraft_model::sch::{Component, Kind, PartType};
    let path = scratch("copied-part").join("Main.SchDoc");
    // The ID, library and Type fields the copy of `of` is written with once `edit` changed it.
    let copied = |of: &str, imported: Option<u32>, edit: &dyn Fn(&mut Component)| {
        let mut p = coppercraft_altium_import::import(&path).unwrap().project;
        let mut it = p.sheets[0].items.iter().find(|i| matches!(&i.kind, Kind::Component(c) if c.designator == of)).unwrap().clone();
        {
            let it = &mut *it;
            (it.id, it.origin) = (coppercraft_model::Id(9_999), None);
            let Kind::Component(c) = &mut it.kind else { unreachable!() };
            c.designator = "R9".into();
            c.placement.at = c.placement.at + pt(2_540_000, 5_080_000);
            edit(c);
        }
        p.sheets[0].items.push(it);
        p.sheets[0].imported = imported.unwrap_or(p.sheets[0].imported);
        let (files, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
        let doc = files.first().map(|f| SchDoc::from_compound(Compound::from_bytes(&f.1).unwrap()).unwrap()).unwrap();
        let parts: Vec<_> = doc.objects().iter().filter(|r| r.get_i64("RECORD") == Some(1)).map(|r| ["DESIGNITEMID", "SOURCELIBRARYNAME", "COMPONENTKIND", "COMPONENTKINDVERSION2"].map(|k| r.get_str(k).unwrap_or_default())).collect();
        (parts[3..].to_vec(), report.warnings.join("; "))
    };
    let own = |id: &str, lib: &str, kind: &str, later: &str| vec![[id, lib, kind, later].map(String::from)];

    typed_parts(&path, 2, "|DESIGNITEMID=PN-100|SOURCELIBRARYNAME=A|COMPONENTKIND=4");
    assert_eq!(copied("R1", None, &|_| ()), (own("PN-100", "A", "4", ""), String::new()), "unchanged");
    let changed = copied("R1", None, &|c| (c.attrs.design_item_id, c.attrs.kind) = ("PN-200".into(), PartType::StandardNoBom));
    assert_eq!(changed, (own("PN-200", "A", "", "5"), String::new()), "its own ID and Type");
    let plain = |c: &mut Component| c.attrs = Default::default();
    // Of the parts it is like, the one it was copied from: its library is not read.
    assert_eq!(copied("C1", None, &|_| ()), (own("", "", "0", ""), String::new()));
    assert_eq!(copied("R1", None, &plain).0, own("", "", "0", ""), "like C1");
    // A sheet imported before either was read: its parts have none, and the copy keeps Altium's.
    assert_eq!(copied("R1", Some(1), &plain).0, own("PN-100", "A", "4", ""), "older import");
    // What cannot be written is named.
    let (parts, warned) = copied("R1", None, &|c| c.attrs.locked = true);
    assert!(parts == own("PN-100", "A", "4", "") && warned.contains("R9") && warned.contains("its lock"), "{warned}");
    let (parts, warned) = copied("R1", None, &|c| c.attrs.kind = PartType::Jumper);
    assert!(parts.is_empty() && warned.contains("new part R9") && warned.contains("Jumper"), "{warned}");

    // With no part like it that has none set either, that is its library reference and Standard.
    let mut bytes = std::fs::read(&path).unwrap();
    let c1 = bytes.windows(14).rposition(|w| w == b"LIBREFERENCE=X").unwrap();
    bytes[c1 + 13] = b'Y';
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(copied("R1", None, &plain), (own("X", "A", "", ""), String::new()), "an empty ID");
}
