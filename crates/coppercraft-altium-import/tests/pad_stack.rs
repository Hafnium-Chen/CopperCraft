//! Pads with their own size on the inner copper layers (Altium's Top-Middle-Bottom stack).
//! Hand-made files only.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{PcbDoc, Primitive, PropRecord, build};
use coppercraft_model::Project;
use coppercraft_model::geom::pt;
use coppercraft_model::pcb::{Board, Kind, Pad, PadShape};

fn pads(b: &Board) -> Vec<Pad> {
    b.items.iter().filter_map(|i| if let Kind::Pad(p) = &i.kind { Some(p.clone()) } else { None }).collect()
}

fn edit(q: &mut Project, i: usize, change: impl Fn(&mut Pad)) {
    let mut it = (*q.boards[0].items[i]).clone();
    let Kind::Pad(p) = &mut it.kind else { panic!("not a pad") };
    change(p);
    q.boards[0].items[i] = it.into();
}

#[test]
fn a_pads_inner_size_is_read_from_its_stack_and_written_back() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-stack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "32"), ("LAYER32NEXT", "0")]));
    // Three round 80 mil pads whose middle size field says 60 mil: one simple (the field is
    // stale), one a top, middle, bottom stack, and one simple with the same size everywhere.
    for (k, (mid, mode)) in [(600_000, 0), (600_000, 1), (800_000, 0)].into_iter().enumerate() {
        let mut p = build::pad(&(k + 1).to_string());
        p.set_layer_id(74);
        p.set_x(1_000_000 * (k as i32 + 1));
        p.set_shapes(1, 1, 1);
        (p.set_top_size_x(800_000), p.set_mid_size_x(mid), p.set_bottom_size_x(800_000));
        (p.set_top_size_y(800_000), p.set_mid_size_y(mid), p.set_bottom_size_y(800_000));
        p.set_hole(300_000);
        p.set_plated(true);
        build::set_pad_mode(&mut p, mode);
        doc.pads_mut().push(p);
    }
    doc.to_compound().write(&src).unwrap();
    let original = std::fs::read(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let small = (PadShape::Round, pt(1_524_000, 1_524_000));
    assert_eq!(pads(&p.boards[0]).iter().map(|p| p.mid).collect::<Vec<_>>(), [None, Some(small), None]);

    let render = |q: &Project| coppercraft_altium_import::writeback::render(q, &src).unwrap().0.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1;
    assert!(render(&p) == original, "an untouched board changed");
    // A board read before inner sizes were (import revision 4) leaves the file's alone.
    let mut old = p.clone();
    old.boards[0].imported = 4;
    edit(&mut old, 1, |p| p.mid = None);
    assert!(render(&old) == original, "an older import flattened the file's stack");

    // A larger top leaves the inner size where it is; a new inner size makes a simple pad a stack.
    let mut q = p.clone();
    edit(&mut q, 1, |p| p.size = pt(2_540_000, 2_540_000));
    edit(&mut q, 2, |p| p.mid = Some((PadShape::Rect, pt(1_016_000, 1_270_000))));
    let out = dir.join("out.PcbDoc");
    std::fs::write(&out, render(&q)).unwrap();
    let now = PcbDoc::read(&out).unwrap();
    let of = |i: usize| (now.pads()[i].stack_mode(), now.pads()[i].top_size_x(), now.pads()[i].mid_size_x(), now.pads()[i].mid_size_y(), now.pads()[i].mid_shape());
    assert_eq!((of(1), of(2)), ((1, 1_000_000, 600_000, 600_000, 1), (1, 800_000, 400_000, 500_000, 2)));
    assert!(now.pads()[0] == doc.pads()[0], "an untouched pad record changed");
    let back = coppercraft_altium_import::import(&out).unwrap().project;
    assert_eq!(pads(&back.boards[0]), pads(&q.boards[0]));
    std::fs::remove_dir_all(&dir).ok();
}

/// On a bottom part the two sides are the other way up, which an older import already allowed for.
#[test]
fn a_bottom_parts_sizes_for_each_layer_survive_an_older_import() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-layers-bottom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let mut doc = full_stack(&[&|_| 600_000, &|k| 500_000 + k as i32]);
    doc.components_mut().push(PropRecord::from_pairs(&[("X", "100mil"), ("Y", "0mil"), ("LAYER", "BOTTOM"), ("ROTATION", "0"), ("PATTERN", "HDR")]));
    for p in doc.pads_mut() {
        p.set_component(Some(0));
        p.set_bottom_size_x(900_000);
        p.set_bottom_size_y(900_000);
    }
    doc.to_compound().write(&src).unwrap();
    let original = std::fs::read(&src).unwrap();
    let imported = coppercraft_altium_import::import(&src).unwrap();
    assert!(imported.warnings.iter().any(|w| w.contains("inner layers") && w.contains("U?0.2")), "{:?}", imported.warnings);
    let mut p = imported.project;
    let render = |q: &Project| coppercraft_altium_import::writeback::render(q, &src).unwrap().0.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1;
    assert!(render(&p) == original, "an untouched board changed");
    p.boards[0].imported = 5;
    let Kind::Pad(pad) = &mut p.boards[0].components[0].footprint.items[0].kind else { panic!("not a pad") };
    assert_eq!((pad.size.x, pad.mid, pad.bottom.map(|b| b.1.x)), (2_286_000, Some((PadShape::Round, pt(1_524_000, 1_524_000))), Some(2_032_000)));
    // The board's top stood in for the inner layers.
    pad.mid = pad.bottom;
    assert!(render(&p) == original, "an older import flattened the file's stack");

    let found = coppercraft_altium_import::library::harvest(&[src], &[]).unwrap();
    assert!(found.warnings.iter().any(|w| w.contains("HDR.2")), "{:?}", found.warnings);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn swapping_a_pads_sides_keeps_its_inner_copper() {
    let (a, b, c) = ((PadShape::Rect, pt(3, 3)), (PadShape::Round, pt(2, 2)), (PadShape::Round, pt(1, 1)));
    let pad = |bottom, mid| Pad { name: "1".into(), at: pt(0, 0), angle: 0.0, layer: coppercraft_model::pcb::Layer::MultiLayer, shape: a.0, size: a.1, bottom, mid, expansion: Default::default(), hole: None, net: None };
    // Each stack as (top, inner, bottom), before and after.
    for (bottom, mid, top_now, mid_now) in [(None, Some(c), a, Some(c)), (Some(b), None, b, Some(a)), (Some(b), Some(b), b, None), (Some(b), Some(c), b, Some(c))] {
        let mut p = pad(bottom, mid);
        p.swap_sides();
        assert_eq!(((p.shape, p.size), p.mid, p.bottom), (top_now, mid_now, bottom.map(|_| a)));
        p.swap_sides();
        assert_eq!((p.bottom, p.mid.unwrap_or(a)), (bottom, mid.unwrap_or(a)), "twice is no change");
    }
}

/// Round pads on a four layer board, each layer its own size: 80 mil on top and at the bottom, and
/// `inner(k)` (10 000ths of a mil) on inner layer `k`.
fn full_stack(inner: &[&dyn Fn(usize) -> i32]) -> PcbDoc {
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "2"), ("LAYER2NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]));
    for (n, size) in inner.iter().enumerate() {
        let mut p = build::pad(&(n + 1).to_string());
        p.set_layer_id(74);
        p.set_x(1_000_000 * (n as i32 + 1));
        p.set_shapes(1, 1, 1);
        // The middle size is Mid-Layer 1's, and entry `k` of the block is Mid-Layer `k + 2`'s.
        p.set_top_size_x(800_000);
        p.set_mid_size_x(size(0));
        p.set_bottom_size_x(800_000);
        p.set_top_size_y(800_000);
        p.set_mid_size_y(size(0));
        p.set_bottom_size_y(800_000);
        p.set_hole(300_000);
        p.set_plated(true);
        for k in 0..29 {
            p.patch_size_shape(4 * k, &size(k).to_le_bytes());
            p.patch_size_shape(116 + 4 * k, &size(k).to_le_bytes());
            p.patch_size_shape(232 + k, &[1]);
        }
        build::set_pad_mode(&mut p, 2);
        doc.pads_mut().push(p);
    }
    doc
}

#[test]
fn a_size_for_each_layer_is_read_where_the_inner_ones_agree_and_named_where_not() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-layers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let doc = full_stack(&[&|_| 600_000, &|k| if k == 0 { 500_000 } else { 600_000 }, &|_| 800_000]);
    doc.to_compound().write(&src).unwrap();
    let original = std::fs::read(&src).unwrap();
    let imported = coppercraft_altium_import::import(&src).unwrap();
    let p = imported.project;
    let round = |mm: i64| Some((PadShape::Round, pt(mm, mm)));
    assert_eq!(pads(&p.boards[0]).iter().map(|p| p.mid).collect::<Vec<_>>(), [round(1_524_000), None, None]);
    let named: Vec<&String> = imported.warnings.iter().filter(|w| w.contains("inner layers")).collect();
    assert!(named.len() == 1 && named[0].contains("free pad 2") && !named[0].contains("pad 1") && !named[0].contains("pad 3"), "{:?}", imported.warnings);

    let render = |q: &Project| coppercraft_altium_import::writeback::render(q, &src).unwrap();
    let file = |q: &Project| render(q).0.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1;
    let reread = |q: &Project| {
        let out = dir.join("out.PcbDoc");
        std::fs::write(&out, file(q)).unwrap();
        (PcbDoc::read(&out).unwrap(), coppercraft_altium_import::import(&out).unwrap().project)
    };
    let inner = |d: &PcbDoc, i: usize| (0..29).map(|k| d.pads()[i].size_and_shape().unwrap().size_x(k)).collect::<Vec<_>>();
    assert!(file(&p) == original, "an untouched board changed");

    // Read before these sizes were (import revision 5): the file's stay, whatever else is edited.
    let mut old = p.clone();
    old.boards[0].imported = 5;
    edit(&mut old, 0, |p| p.mid = None);
    assert!(file(&old) == original, "an older import flattened the file's stack");
    edit(&mut old, 0, |p| p.size = pt(2_540_000, 2_540_000));
    let (now, _) = reread(&old);
    assert_eq!((now.pads()[0].top_size_x(), inner(&now, 0)), (1_000_000, inner(&doc, 0)));

    // A new inner size goes to every inner layer; a new top leaves sizes that were not read alone.
    let mut q = p.clone();
    edit(&mut q, 0, |p| p.mid = Some((PadShape::Rect, pt(1_016_000, 1_270_000))));
    edit(&mut q, 1, |p| p.size = pt(2_540_000, 2_540_000));
    let (now, back) = reread(&q);
    assert_eq!(pads(&back.boards[0]), pads(&q.boards[0]));
    assert_eq!((now.pads()[1].top_size_x(), inner(&now, 1)), (1_000_000, inner(&doc, 1)));
    assert_eq!((now.pads()[0].mid_size_x(), now.pads()[0].mid_shape()), (400_000, 2), "Mid-Layer 1 too");

    // One size for inner layers that differ in the file is not written, and says so.
    let mut q = p.clone();
    edit(&mut q, 1, |p| p.mid = Some((PadShape::Round, pt(1_016_000, 1_016_000))));
    let (_, report) = render(&q);
    assert!(report.warnings.iter().any(|w| w.contains("pad 2") && w.contains("inner layers")), "{:?}", report.warnings);
    assert_eq!(inner(&reread(&q).0, 1), inner(&doc, 1));
    std::fs::remove_dir_all(&dir).ok();
}

/// A board with many such pads: a few names and a count, what it means, and what not to do.
#[test]
fn many_uneven_pads_are_counted_and_the_warning_says_not_to_make_fab_files() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-uneven-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let uneven = |k: usize| 500_000 + k as i32;
    let import = |n: usize| {
        full_stack(&vec![&uneven as &dyn Fn(usize) -> i32; n]).to_compound().write(&src).unwrap();
        let w = coppercraft_altium_import::import(&src).unwrap().warnings;
        w.into_iter().find(|w| w.contains("inner layers")).unwrap()
    };
    let (few, many) = (import(8), import(11));
    assert!(few.contains("8 pads") && few.contains("free pad 8.") && !few.contains("more"), "{few}");
    assert!(many.contains("11 pads") && many.contains("free pad 8 and 3 more.") && !many.contains("free pad 9"), "{many}");
    assert!(many.contains("inner copper") && many.contains("do not make fab files"), "{many}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Mid-Layer 1 is not among the block's 29: a pad that differs there alone is named too, where the
/// board has that layer.
#[test]
fn a_pad_that_differs_on_the_first_inner_layer_alone_is_named() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-first-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let said = |stack: [(&str, &str); 3]| {
        let mut d = full_stack(&[&|_| 600_000, &|_| 600_000]);
        d.pads_mut()[1].set_mid_size_x(800_000);
        d.pads_mut()[1].set_mid_size_y(800_000);
        *d.board_records_mut() = vec![PropRecord::from_pairs(&stack)];
        d.to_compound().write(&src).unwrap();
        coppercraft_altium_import::import(&src).unwrap().warnings.into_iter().filter(|w| w.contains("inner layers")).collect::<Vec<_>>()
    };
    let w = said([("LAYER1NEXT", "2"), ("LAYER2NEXT", "32"), ("LAYER32NEXT", "0")]);
    assert!(w.len() == 1 && w[0].contains("1 pad ") && w[0].contains("free pad 2") && w[0].contains("short to pours") && w[0].contains("do not make fab files from this board"), "{w:?}");
    assert_eq!(said([("LAYER1NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]), [""; 0]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Its inner sizes stay in the file when the pad is edited here, and a new inner size is refused, but
/// not on a board without that layer, where the odd size is not used.
#[test]
fn a_pad_that_differs_on_the_first_inner_layer_alone_keeps_its_inner_sizes() {
    let dir = std::env::temp_dir().join(format!("coppercraft-pad-first-back-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("Board.PcbDoc");
    let edited = |has_first: bool, change: &dyn Fn(&mut Pad)| {
        let mut d = full_stack(&[&|_| 800_000]);
        d.pads_mut()[0].set_mid_size_x(500_000);
        d.pads_mut()[0].set_mid_size_y(500_000);
        if !has_first {
            *d.board_records_mut() = vec![PropRecord::from_pairs(&[("LAYER1NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")])];
        }
        d.to_compound().write(&src).unwrap();
        let mut q = coppercraft_altium_import::import(&src).unwrap().project;
        edit(&mut q, 0, change);
        let (files, report) = coppercraft_altium_import::writeback::render(&q, &src).unwrap();
        let d = PcbDoc::from_bytes(&files.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1).unwrap();
        let (a, s) = (&d.pads()[0], d.pads()[0].size_and_shape().unwrap());
        ((a.top_size_x(), a.mid_size_x(), a.mid_size_y(), s.size_x(0), s.size_x(28)), report.warnings.iter().any(|w| w.contains("inner size of pad 1 was not written back")))
    };
    let top = |p: &mut Pad| p.size = pt(2_540_000, 2_540_000);
    let inner = |p: &mut Pad| p.mid = Some((PadShape::Round, pt(1_016_000, 1_016_000)));
    let got = [edited(true, &top), edited(true, &inner), edited(false, &inner)];
    assert_eq!(got, [((1_000_000, 500_000, 500_000, 800_000, 800_000), false), ((800_000, 500_000, 500_000, 800_000, 800_000), true), ((800_000, 400_000, 400_000, 400_000, 400_000), false)]);
    std::fs::remove_dir_all(&dir).ok();
}
