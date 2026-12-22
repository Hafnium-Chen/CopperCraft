//! Altium's "remove unused pad shapes" on vias. Hand-made files only.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{PcbDoc, Primitive, PropRecord, build};
use coppercraft_model::geom::pt;
use coppercraft_model::pcb::{Kind, Layer};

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
