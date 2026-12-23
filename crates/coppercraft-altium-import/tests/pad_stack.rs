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
