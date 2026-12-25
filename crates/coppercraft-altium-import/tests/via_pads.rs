//! Altium's "remove unused pad shapes" on vias and through-hole pads. Hand-made files only.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{PcbDoc, Primitive, PropRecord, build};
use coppercraft_model::geom::pt;
use coppercraft_model::pcb::{Item, Kind, Layer, Net, NetId, Stripped};

#[test]
fn flagged_mid_layers_have_no_via_pad_and_no_copper_in_the_gerber() {
    let dir = std::env::temp_dir().join(format!("coppercraft-via-pads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "2"), ("LAYER2NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]));
    // One via with layer 2 flagged, one with the flag bytes but no header, one plain.
    for (k, header) in [Some([0x0f, 0, 3, 1]), Some([0; 4]), None].into_iter().enumerate() {
        let mut v = build::via();
        v.set_x(1000 * 10_000 * (k as i32 + 1));
        v.set_diameter(500_000);
        v.set_hole(250_000);
        v.set_layers(1, 32);
        if let Some(h) = header {
            v.patch(203, &h);
            v.patch(210, &[1]);
        }
        doc.vias_mut().push(v);
    }
    let src = dir.join("Board.PcbDoc");
    doc.to_compound().write(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    std::fs::remove_dir_all(&dir).ok();
    let b = &p.boards[0];
    let vias: Vec<_> = b.items.iter().filter(|i| matches!(i.kind, Kind::Via(_))).collect();
    assert_eq!((vias.len(), b.stripped.len()), (3, 1));
    assert_eq!(b.stripped_layers(vias[0].id, None), [Layer::Copper(1)]);

    let files = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default());
    // Whether each via has copper 0.2 mm from its centre: inside the pad, outside the hole.
    let dark = |ext: &str| {
        let (name, text) = files.iter().find(|(n, _)| n.to_lowercase().ends_with(ext)).unwrap_or_else(|| panic!("no {ext} in {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>()));
        let g = coppercraft_gerber::read::read_text(name, text);
        [1, 2, 3].map(|k| g.dark_at(pt(k * 25_400_000 + 200_000, 0)))
    };
    assert_eq!(dark("in1_cu.gbr"), [false, true, true]);
    assert_eq!(dark("in2_cu.gbr"), [true, true, true]);
}

/// A 5V pin whose inner pads were removed, in copper that keeps clear of its hole only: drawn full
/// there, the pad shorted the pin to the copper around it.
#[test]
fn flagged_mid_layers_have_no_through_hole_pad_and_go_back_into_the_file() {
    let dir = std::env::temp_dir().join(format!("coppercraft-removed-pads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "2"), ("LAYER2NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]));
    doc.components_mut().push(PropRecord::from_pairs(&[("X", "0mil"), ("Y", "0mil"), ("LAYER", "TOP"), ("ROTATION", "0"), ("PATTERN", "J")]));
    // Two pins of a part, a free pad, and two pads of one name of which one is removed: the model
    // has one entry for both, so they stay. The last is a surface pad, which Altium flags too.
    for (k, (name, part, flags)) in [("1", true, vec![2u8]), ("2", true, vec![]), ("3", false, vec![2, 3]), ("4", true, vec![3]), ("4", true, vec![]), ("5", true, vec![2])].into_iter().enumerate() {
        let mut p = build::pad(name);
        p.set_layer_id(if name == "5" { 1 } else { 74 });
        p.set_x(1_000 * 10_000 * (k as i32 + 1));
        p.set_shapes(1, 1, 1);
        (p.set_top_size_x(500_000), p.set_mid_size_x(500_000), p.set_bottom_size_x(500_000));
        (p.set_top_size_y(500_000), p.set_mid_size_y(500_000), p.set_bottom_size_y(500_000));
        p.set_hole(if name == "5" { 0 } else { 250_000 });
        p.set_plated(true);
        for id in flags {
            // As in a public Altium board: 32 flags at 596, one a layer from the top.
            assert!(p.patch_size_shape(596 + usize::from(id) - 1, &[1]));
        }
        p.set_component(part.then_some(0));
        doc.pads_mut().push(p);
    }
    let src = dir.join("Board.PcbDoc");
    doc.to_compound().write(&src).unwrap();
    let original = std::fs::read(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let b = &p.boards[0];
    let part = b.components[0].id;
    let free = b.items.iter().find(|i| matches!(i.kind, Kind::Pad(_))).unwrap().id;
    assert_eq!(b.stripped.len(), 2, "{:?}", b.stripped);
    assert_eq!(b.stripped_layers(part, Some("1")), [Layer::Copper(1)]);
    assert_eq!(b.stripped_layers(free, None), [Layer::Copper(1), Layer::Copper(2)]);

    let files = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default());
    let dark = |ext: &str| {
        let (name, text) = files.iter().find(|(n, _)| n.to_lowercase().ends_with(ext)).unwrap();
        let g = coppercraft_gerber::read::read_text(name, text);
        [1, 2, 3, 4, 5].map(|k| g.dark_at(pt(k * 25_400_000 + 500_000, 0)))
    };
    assert_eq!(dark("in1_cu.gbr"), [false, true, false, true, true]);
    assert_eq!(dark("in2_cu.gbr"), [true, true, false, true, true]);

    // DRC: another net's track inside a full pad is a short. With the pad removed it may run there,
    // but not closer to the hole than the clearance.
    let near = |pin: i64, x: i64| {
        let mut b = b.clone();
        // The import turns off the rules the file lacks; without any, DRC has its own.
        b.rules.clear();
        b.nets = ["A", "B"].map(|n| Net { name: n.into() }).into();
        for i in b.components[0].footprint.items.iter_mut() {
            i.net = Some(NetId(0));
            if let Kind::Pad(p) = &mut i.kind {
                p.net = Some(NetId(0));
            }
        }
        let x = pin * 25_400_000 + x;
        let kind = Kind::Track { layer: Layer::Copper(1), a: pt(x, 0), b: pt(x, 10_000), width: 100_000 };
        b.items = vec![Item { id: coppercraft_model::Id(900_000), origin: None, net: Some(NetId(1)), kind }.into()];
        coppercraft_drc::check(&b).into_iter().map(|v| v.kind).filter(|k| matches!(k, coppercraft_drc::Kind::Short | coppercraft_drc::Kind::Clearance)).collect::<Vec<_>>()
    };
    use coppercraft_drc::Kind::{Clearance, Short};
    assert_eq!((near(1, 600_000), near(2, 600_000)), (vec![], vec![Short]));
    assert_eq!(near(1, 400_000), [Clearance]);

    // Written back: the same bytes when nothing changed, else the flags of the pads that changed.
    let render = |q: &coppercraft_model::Project| {
        let (files, report) = coppercraft_altium_import::writeback::render(q, &src).unwrap();
        assert!(!report.warnings.iter().any(|w| w.contains("inner pads")), "{report:?}");
        files.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1
    };
    assert!(render(&p) == original, "an untouched board changed");
    let mut q = p.clone();
    q.boards[0].stripped.retain(|s| s.id != free);
    q.boards[0].stripped.push(Stripped { id: part, pad: Some("2".into()), layers: vec![Layer::Copper(2)] });
    let out = dir.join("out.PcbDoc");
    std::fs::write(&out, render(&q)).unwrap();
    let flags: Vec<_> = PcbDoc::read(&out).unwrap().pads().iter().map(|p| p.unused_layer_ids()).collect();
    assert_eq!(flags, [vec![2], vec![3], vec![], vec![3], vec![], vec![2]]);

    // A board an older version read has the pads full: it is told to import again, and an export
    // leaves the file's flags alone.
    for rev in [11, 12] {
        let mut old = p.clone();
        old.boards[0].imported = rev;
        old.boards[0].stripped.clear();
        assert!(render(&old) == original, "an import of revision {rev} put the removed pads back");
        assert!(coppercraft_altium_import::board_read_otherwise(rev, &p).is_some_and(|w| w.contains("import it again")));
    }
    assert_eq!(coppercraft_altium_import::board_read_otherwise(b.imported, &p), None);
    std::fs::remove_dir_all(&dir).ok();
}
