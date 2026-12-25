//! An Altium internal plane is a negative layer: what is drawn on it is a void (R131, R132).
//! Hand-made files only.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{Layer as AL, OutlineVertex, PcbDoc, Primitive, PropRecord, Record, build};
use coppercraft_altium_import::writeback::export;
use coppercraft_model::geom::{Point, Polygon, pt};
use coppercraft_model::pcb::{Item, Kind, Layer, RegionKind};
use std::path::{Path, PathBuf};

/// Altium units (0.1 mil) to nanometres.
fn nm(mil: i32) -> i64 {
    i64::from(mil) * 25_400
}

/// Top, Internal Plane 1 on GND, Bottom. On the plane: a fill and a copper region, each
/// reaching over a GND via and a VCC via, and `extra` to add to the file.
fn synthetic(name: &str, extra: impl FnOnce(&mut PcbDoc)) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("coppercraft-planes-{}", std::process::id())).join(name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let mut doc = PcbDoc::from_compound(Compound::default());
    let mut board: Vec<(String, String)> = [("LAYER1NEXT", "39"), ("LAYER39NEXT", "32"), ("LAYER32NEXT", "0"), ("PLANE1NETNAME", "GND")].map(|(k, v)| (k.into(), v.into())).to_vec();
    let corners = [(0, 0), (3000, 0), (3000, 3000), (0, 3000), (0, 0)];
    for (k, (x, y)) in corners.iter().enumerate() {
        board.extend([(format!("KIND{k}"), "0".into()), (format!("VX{k}"), format!("{x}mil")), (format!("VY{k}"), format!("{y}mil"))]);
    }
    let board: Vec<(&str, String)> = board.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    doc.board_records_mut().push(PropRecord::from_pairs(&board));
    doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "GND")]));
    doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "VCC")]));
    for y in [1000, 2000] {
        for (net, x) in [(0, 1000), (1, 1400)] {
            let mut v = build::via();
            v.set_x(x * 10_000);
            v.set_y(y * 10_000);
            v.set_diameter(500_000);
            v.set_hole(250_000);
            v.set_layers(1, 32);
            v.set_net(Some(net));
            doc.vias_mut().push(v);
        }
    }
    let mut f = build::fill();
    f.set_layer(AL::Plane(1));
    f.set_x1(9_000_000);
    f.set_y1(9_500_000);
    f.set_x2(15_000_000);
    f.set_y2(10_500_000);
    doc.fills_mut().push(f);
    let outline: Vec<OutlineVertex> = [(900, 1950), (1500, 1950), (1500, 2050), (900, 2050)].iter().map(|&(x, y)| OutlineVertex { x: x * 10_000, y: y * 10_000, arc: None }).collect();
    doc.regions_mut().push(build::region(39, &PropRecord::from_pairs(&[("V7_LAYER", "PLANE1")]), &outline, false));
    extra(&mut doc);
    let src = dir.join("in/Board.PcbDoc");
    doc.to_compound().write(&src).unwrap();
    (dir, src)
}

/// Whether the plane's Gerber has copper at `p`.
fn plane_copper(b: &coppercraft_model::pcb::Board, p: Point) -> bool {
    let files = coppercraft_gerber::render(b, &coppercraft_gerber::Options::default());
    let (name, text) = files.iter().find(|(n, _)| n.ends_with(".g1") || n.ends_with(".G1") || n.contains("In1") || n.ends_with(".gp1") || n.ends_with(".GP1")).unwrap_or_else(|| panic!("no inner layer in {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>()));
    coppercraft_gerber::read::read_text(name, text).dark_at(p)
}

fn cutouts(items: &[coppercraft_model::Shared<Item>]) -> usize {
    items.iter().filter(|i| matches!(i.kind, Kind::Region { layer: Layer::Plane(0), kind: RegionKind::Cutout, .. })).count()
}

fn records(path: &Path) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let d = PcbDoc::read(path).unwrap();
    (d.fills().iter().map(|f| f.raw().to_vec()).collect(), d.regions().iter().map(|r| r.raw().to_vec()).collect())
}

#[test]
fn a_fill_and_a_region_on_a_plane_are_voids_and_stay_as_they_were_in_altium() {
    let (dir, src) = synthetic("voids", |_| {});
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let b = &p.boards[0];
    assert!(!b.items.iter().any(|i| matches!(i.kind, Kind::Fill { .. } | Kind::Region { kind: RegionKind::Copper, .. })), "no copper on the plane");
    assert_eq!(cutouts(&b.items), 2);
    assert!(plane_copper(b, pt(nm(2500), nm(2500))), "the plane itself");
    // Between the two vias, which are on different nets.
    assert!(!plane_copper(b, pt(nm(1200), nm(1000))), "the fill would short GND to VCC");
    assert!(!plane_copper(b, pt(nm(1200), nm(2000))), "the region would short GND to VCC");

    let r = export(&p, &src, &dir.join("same")).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(records(&dir.join("same/Board.PcbDoc")) == records(&src));
}

#[test]
fn moving_or_deleting_a_void_from_a_fill_is_named_and_leaves_the_record() {
    let (dir, src) = synthetic("edited", |_| {});
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    for delete in [false, true] {
        let mut p = p.clone();
        edit_void(&mut p, "Fills6", delete, |polygon, _| polygon.outline.iter_mut().for_each(|q| q.x += nm(100)));
        let out = dir.join(delete.to_string());
        let r = export(&p, &src, &out).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("Fills6")), "delete={delete}: {:?}", r.warnings);
        assert!(records(&out.join("Board.PcbDoc")) == records(&src));
    }
}

/// Delete the void read from `stream`, or do `f` to it.
fn edit_void(p: &mut coppercraft_model::Project, stream: &str, delete: bool, f: impl Fn(&mut Polygon, &mut Layer)) {
    let items = &mut p.boards[0].items;
    let k = items.iter().position(|i| i.origin.as_ref().is_some_and(|o| o.stream == stream)).unwrap();
    if delete {
        items.remove(k);
    } else if let Kind::Region { polygon, layer, .. } = &mut items[k].kind {
        f(polygon, layer);
    }
}

#[test]
fn a_void_from_a_region_is_moved_deleted_and_put_on_a_copper_layer() {
    let (dir, src) = synthetic("region-void", |_| {});
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let written = |name: &str, delete: bool, f: &dyn Fn(&mut Polygon, &mut Layer)| {
        let mut p = p.clone();
        edit_void(&mut p, "Regions6", delete, f);
        let out = dir.join(name);
        let r = export(&p, &src, &out).unwrap();
        assert!(r.warnings.is_empty(), "{name}: {:?}", r.warnings);
        let to = out.join("Board.PcbDoc");
        assert!(records(&to).0 == records(&src).0, "the fill is left alone");
        (PcbDoc::read(&to).unwrap(), coppercraft_altium_import::import(&to).unwrap().project)
    };
    let (d, back) = written("moved", false, &|q, _| q.outline.iter_mut().for_each(|q| q.x += nm(1000)));
    assert_eq!((d.regions()[0].kind().unwrap_or(0), cutouts(&back.boards[0].items)), (0, 2));
    assert!(plane_copper(&back.boards[0], pt(nm(1200), nm(2000))) && !plane_copper(&back.boards[0], pt(nm(2200), nm(2000))));
    let (d, back) = written("deleted", true, &|_, _| {});
    assert_eq!((d.regions().len(), cutouts(&back.boards[0].items)), (0, 1));
    // On copper it still cuts, and is not copper itself.
    let (d, back) = written("copper", false, &|_, l| *l = Layer::Copper(0));
    assert_eq!((d.regions()[0].kind(), d.regions()[0].v7_layer()), (Some(1), Some(AL::Top)));
    assert!(back.boards[0].items.iter().any(|i| matches!(i.kind, Kind::Region { layer: Layer::Copper(0), kind: RegionKind::Cutout, .. })));
}

#[test]
fn text_on_a_plane_and_a_split_plane_are_warned_about() {
    let (_, src) = synthetic("warned", |doc| {
        let mut t = build::text("X", 0, None);
        t.set_layer(AL::Plane(1));
        doc.texts_mut().push(t);
        doc.polygons_mut().push(PropRecord::from_pairs(&[("LAYER", "PLANE1"), ("NET", "1"), ("KIND0", "0"), ("VX0", "0mil"), ("VY0", "0mil"), ("KIND1", "0"), ("VX1", "500mil"), ("VY1", "0mil"), ("KIND2", "0"), ("VX2", "500mil"), ("VY2", "500mil")]));
    });
    let w = coppercraft_altium_import::import(&src).unwrap().warnings;
    assert!(w.iter().any(|w| w.contains("1 text") && w.contains("negative") && w.contains("Gerber")), "{w:?}");
    assert!(w.iter().any(|w| w.contains("split") && w.contains("do not make fab files")), "{w:?}");
    let (_, plain) = synthetic("plain", |_| {});
    let w = coppercraft_altium_import::import(&plain).unwrap().warnings;
    assert!(!w.iter().any(|w| w.contains("split") || w.contains("negative")), "{w:?}");
}

/// A region on another net may be a piece of a split plane: a void all the same, and said so.
#[test]
fn a_region_on_another_net_is_warned_about_as_a_split_plane() {
    let (_, src) = synthetic("other-net", |doc| {
        for (net, y) in [(1, 2300), (0, 2600)] {
            let outline: Vec<OutlineVertex> = [(500, y), (900, y), (900, y + 100), (500, y + 100)].iter().map(|&(x, y)| OutlineVertex { x: x * 10_000, y: y * 10_000, arc: None }).collect();
            let mut r = build::region(39, &PropRecord::from_pairs(&[("V7_LAYER", "PLANE1")]), &outline, false);
            r.set_net(Some(net));
            doc.regions_mut().push(r);
        }
        // A third net's via under the VCC region: copper there would short the two.
        doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "SIG")]));
        let mut v = build::via();
        v.set_x(700 * 10_000);
        v.set_y(2350 * 10_000);
        v.set_diameter(500_000);
        v.set_hole(250_000);
        v.set_layers(1, 32);
        v.set_net(Some(2));
        doc.vias_mut().push(v);
    });
    let imp = coppercraft_altium_import::import(&src).unwrap();
    let w = &imp.warnings;
    assert!(w.iter().any(|w| w.contains("may be a split plane") && w.contains("Internal Plane 1") && w.contains("VCC") && w.contains("imported as void") && w.contains("unconnected") && w.contains("do not make fab files")), "{w:?}");
    let items = &imp.project.boards[0].items;
    // Both are voids like the others, so neither can short anything.
    assert_eq!(cutouts(items), 4);
    // Inside the region, clear of the via's own pad.
    assert!(!plane_copper(&imp.project.boards[0], pt(nm(580), nm(2350))), "the region would short SIG to VCC");
}

/// A plane made a signal layer cannot go over the original, where the layer is still a plane; made
/// a plane again it can, and the file is as it was.
#[test]
fn a_plane_made_a_signal_layer_is_refused_over_the_original() {
    use coppercraft_model::copper::set_plane;
    let (dir, src) = synthetic("made-signal", |_| {});
    let mut p = coppercraft_altium_import::import(&src).unwrap().project;
    set_plane(&mut p.boards[0], 1, false);
    let e = export(&p, &src, &dir.join("signal")).unwrap_err().to_string();
    assert!(e.contains("Internal Plane 1") && e.contains("Board.PcbDoc"), "{e}");
    assert!(!dir.join("signal/Board.PcbDoc").exists(), "nothing is written");
    set_plane(&mut p.boards[0], 1, true);
    export(&p, &src, &dir.join("plane")).unwrap();
    assert!(records(&dir.join("plane/Board.PcbDoc")) == records(&src));
}
