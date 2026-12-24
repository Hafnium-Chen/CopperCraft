//! A board outline or cutout edited here is so in the Altium file it came from (#688). Hand-made
//! boards, and public ones when `COPPERCRAFT_CORPUS` names their folder.

use coppercraft_altium::pcb::{OutlineArc, OutlineVertex, PcbDoc, PropRecord, Record, Region, build, nm_to_units};
use coppercraft_altium_import::import;
use coppercraft_altium_import::writeback::{Report, export_new, render};
use coppercraft_model::geom::{Arc, Point, pt};
use coppercraft_model::pcb::{Board, Edge, Item, Kind, Layer};
use coppercraft_model::{Id, Project};
use std::path::{Path, PathBuf};

const MM: i64 = 1_000_000;

fn ring(pts: &[(i64, i64)]) -> Vec<Edge> {
    let p = |k: usize| pt(pts[k % pts.len()].0 * MM, pts[k % pts.len()].1 * MM);
    (0..pts.len()).map(|k| Edge::Line { a: p(k), b: p(k + 1) }).collect()
}

/// A 50 by 30 mm outline whose right side is an arc.
fn outline() -> Vec<Edge> {
    let mut e = ring(&[(0, 0), (50, 0), (50, 30), (0, 30)]);
    e[1] = Edge::Arc { arc: Arc { centre: pt(50 * MM, 15 * MM), radius: 15 * MM, start: -90.0, sweep: 180.0 } };
    e
}

fn vertices(e: &[Edge]) -> Vec<OutlineVertex> {
    let u = |p: Point| (nm_to_units(p.x), nm_to_units(p.y));
    e.iter()
        .map(|e| match e {
            Edge::Line { a, .. } => OutlineVertex { x: u(*a).0, y: u(*a).1, arc: None },
            Edge::Arc { arc } => {
                let ((x, y), (cx, cy)) = (u(arc.start_point()), u(arc.centre));
                OutlineVertex { x, y, arc: Some(OutlineArc { cx, cy, radius: nm_to_units(arc.radius), start_angle: 270.0, end_angle: 90.0 }) }
            }
        })
        .collect()
}

/// A board with an outline, `stacks` layer stack regions, two cutouts and a track, as read from
/// the Altium file at the path.
fn board(name: &str, stacks: usize) -> (Project, PathBuf) {
    let dir = std::env::temp_dir().join(format!("cc-outline-back-{}-{name}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    let mut b = Board { name: "B".into(), file: "B.PcbDoc".into(), outline: outline(), ..Default::default() };
    b.cutouts = vec![ring(&[(5, 5), (10, 5), (10, 10), (5, 10)]), ring(&[(20, 5), (25, 5), (20, 10)])];
    b.items.push(Item { id: Id(9000), origin: None, net: None, kind: Kind::Track { layer: Layer::Copper(0), a: pt(0, 0), b: pt(5 * MM, 0), width: 200_000 } }.into());
    let mut p = Project::new("P");
    p.boards.push(b.into());
    export_new(&p, &dir).unwrap();
    let src = dir.join("B.PcbDoc");
    let mut d = PcbDoc::read(&src).unwrap();
    for _ in 0..stacks {
        let props = PropRecord::from_pairs(&[("LAYER", "KEEPOUT"), ("ISBOARDCUTOUT", "TRUE"), ("LAYERSTACKID", "{1}")]);
        d.board_regions_mut().push(build::region(56, &props, &vertices(&outline()), false));
    }
    d.to_compound().write(&src).unwrap();
    (import(&src).unwrap().project, src)
}

fn written(p: &Project, src: &Path) -> (PcbDoc, Report) {
    let (files, r) = render(p, src).unwrap();
    let name = &p.boards[0].file;
    (PcbDoc::from_bytes(&files.iter().find(|f| f.0.rsplit('/').next() == Some(name.as_str())).unwrap().1).unwrap(), r)
}

fn back(d: &PcbDoc, src: &Path) -> Project {
    let to = std::env::temp_dir().join(format!("cc-outline-back-{}-{}", std::process::id(), src.parent().unwrap().file_name().unwrap().to_string_lossy()));
    std::fs::create_dir_all(&to).unwrap();
    let to = to.join("Back.PcbDoc");
    d.to_compound().write(&to).unwrap();
    import(&to).unwrap().project
}

/// Whether two chains are the same to within Altium's rounding. A line shorter than
/// 10 nm is no edge: moved, it can be nothing in Altium's units.
fn close(a: &[Edge], b: &[Edge]) -> bool {
    let near = |a: Point, b: Point| a.distance(b) < 200.0;
    let real = |e: &&Edge| !matches!(e, Edge::Line { a, b } if a.distance(*b) < 10.0);
    let (a, b): (Vec<&Edge>, Vec<&Edge>) = (a.iter().filter(real).collect(), b.iter().filter(real).collect());
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| match (a, b) {
            (Edge::Line { a, b }, Edge::Line { a: c, b: d }) => near(*a, *c) && near(*b, *d),
            (Edge::Arc { arc: a }, Edge::Arc { arc: b }) => near(a.centre, b.centre) && near(a.start_point(), b.start_point()) && near(a.end_point(), b.end_point()) && (a.sweep - b.sweep).abs() < 0.01,
            _ => false,
        })
}

fn shift(edges: &mut [Edge], by: Point) {
    let to = |p: &mut Point| *p = pt(p.x + by.x, p.y + by.y);
    for e in edges {
        match e {
            Edge::Line { a, b } => {
                to(a);
                to(b);
            }
            Edge::Arc { arc } => to(&mut arc.centre),
        }
    }
}

/// Every record of the file but the Board6 outline, the layer stack region and board cutouts.
fn rest(d: &PcbDoc) -> Vec<Vec<u8>> {
    let hole = |r: &&Region| r.props().get_bool("ISBOARDCUTOUT") != Some(true) && r.kind() != Some(5);
    let mut out: Vec<Vec<u8>> = vec![];
    macro_rules! raw {
        ($($of:ident),*) => { $(out.extend(d.$of().iter().map(|r| r.raw().to_vec()));)* };
    }
    raw!(tracks, arcs, vias, pads, fills, texts, bodies, shape_bodies, components, nets, classes, polygons, rules);
    out.extend(d.regions().iter().chain(d.shape_regions()).filter(hole).map(|r| r.raw().to_vec()));
    let vertex = |k: &str| ["VX", "VY", "KIND", "CX", "CY", "SA", "EA", "R"].iter().any(|p| k.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())));
    out.extend(d.board().unwrap().pairs().into_iter().filter(|(k, _)| !vertex(k)).map(|(k, v)| format!("{k}={v}").into_bytes()));
    out
}

/// The outline of the layer stack region goes round the same area as the board's.
fn stack_follows(d: &PcbDoc, b: &Board) {
    let area = |v: &[(f64, f64)]| (0..v.len()).map(|k| { let (p, q) = (v[k], v[(k + 1) % v.len()]); (p.0 - v[0].0) * (q.1 - v[0].1) - (q.0 - v[0].0) * (p.1 - v[0].1) }).sum::<f64>().abs() / 2.0;
    let mut pts = vec![];
    for e in &b.outline {
        match e {
            Edge::Line { a, .. } => pts.push(*a),
            Edge::Arc { arc } => pts.extend(arc.flatten(1000)),
        }
    }
    let want = area(&pts.iter().map(|p| (p.x as f64 / 2.54, p.y as f64 / 2.54)).collect::<Vec<_>>());
    let got = area(&d.board_regions()[0].outline(false).iter().map(|v| (v.x, v.y)).collect::<Vec<_>>());
    assert!((got / want - 1.0).abs() < 0.01, "the layer stack region has {got}, the outline {want}");
}

#[test]
fn a_changed_outline_is_written() {
    let (mut p, src) = board("shape", 1);
    let was = PcbDoc::read(&src).unwrap();
    // The left side gets a step: two more corners.
    let mut o = p.boards[0].outline.clone();
    let k = o.len() - 1;
    o.truncate(k);
    let Edge::Line { b: from, .. } = o[k - 1] else { panic!() };
    o.extend([Edge::Line { a: from, b: pt(0, 20 * MM) }, Edge::Line { a: pt(0, 20 * MM), b: pt(-4 * MM, 20 * MM) }, Edge::Line { a: pt(-4 * MM, 20 * MM), b: pt(0, 0) }]);
    p.boards[0].outline = o;
    let (now, r) = written(&p, &src);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!((r.changed.get("Board6"), r.changed.get("BoardRegions")), (Some(&1), Some(&1)));
    assert!(close(&back(&now, &src).boards[0].outline, &p.boards[0].outline));
    assert!(rest(&was) == rest(&now));
    stack_follows(&now, &p.boards[0]);
    assert_eq!(now.board_regions()[0].props().raw(), was.board_regions()[0].props().raw());
    // Fewer corners leave no old ones behind.
    p.boards[0].outline = ring(&[(0, 0), (40, 0), (0, 30)]);
    let (now, r) = written(&p, &src);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(close(&back(&now, &src).boards[0].outline, &p.boards[0].outline));
    assert!(rest(&was) == rest(&now));
}

#[test]
fn an_untouched_board_stays_byte_for_byte() {
    let (p, src) = board("same", 1);
    let (now, r) = written(&p, &src);
    assert!(r.warnings.is_empty() && r.changed.is_empty(), "{:?} {:?}", r.warnings, r.changed);
    assert!(now.to_compound().streams.iter().zip(&PcbDoc::read(&src).unwrap().to_compound().streams).all(|(a, b)| a.data == b.data));
}

#[test]
fn an_outline_that_cannot_be_written_is_a_warning() {
    for (name, stacks, edges, why) in [("two", 2, ring(&[(0, 0), (40, 0), (0, 30)]), "more than one layer stack region"), ("open", 1, ring(&[(0, 0), (40, 0), (0, 30)])[..2].to_vec(), "not closed"), ("none", 1, vec![], "no outline")] {
        let (mut p, src) = board(name, stacks);
        let was = PcbDoc::read(&src).unwrap();
        p.boards[0].outline = edges;
        let (now, r) = written(&p, &src);
        assert!(r.warnings.len() == 1 && r.warnings[0].contains(why), "{:?}", r.warnings);
        assert_eq!(now.board().unwrap().raw(), was.board().unwrap().raw());
    }
}

#[test]
fn split_lines_are_named_in_a_warning() {
    let (mut p, src) = board("split", 1);
    let line = coppercraft_model::pcb::SplitLine { id: Id(7000), a: pt(25 * MM, 0), b: pt(25 * MM, 30 * MM) };
    p.boards[0].options.get_or_insert_default().splits.push(line);
    let new = coppercraft_altium_import::writeback::render_new(&p).unwrap().1;
    for r in [written(&p, &src).1, new] {
        assert!(r.warnings.iter().filter(|w| w.contains("1 split line(s)")).count() == 1, "{:?}", r.warnings);
    }
}

#[test]
fn cutouts_are_moved_reshaped_added_and_deleted() {
    let (p, src) = board("cutouts", 0);
    let was = PcbDoc::read(&src).unwrap();
    let new = ring(&[(30, 5), (35, 5), (35, 15)]);
    type Edit = fn(&mut Vec<Vec<Edge>>, Vec<Edge>);
    let edits: [(&str, Edit); 4] = [
        ("moved", |c, _| shift(&mut c[0], pt(2 * MM, MM))),
        ("reshaped", |c, _| c[1] = ring(&[(20, 5), (28, 5), (28, 8), (20, 12)])),
        ("added", |c, new| c.push(new)),
        ("deleted", |c, _| _ = c.remove(0)),
    ];
    for (name, edit) in edits {
        let mut p = p.clone();
        edit(&mut p.boards[0].cutouts, new.clone());
        let (now, r) = written(&p, &src);
        assert!(r.warnings.is_empty(), "{name}: {:?}", r.warnings);
        let got = back(&now, &src).boards[0].cutouts.clone();
        assert!(got.len() == p.boards[0].cutouts.len() && got.iter().zip(&p.boards[0].cutouts).all(|(a, b)| close(a, b)), "{name}");
        // The same in the other place Altium has them.
        assert_eq!(now.regions().len(), now.shape_regions().len(), "{name}");
        assert!(now.regions().iter().zip(now.shape_regions()).all(|(a, b)| a.outline(false).iter().zip(b.outline(true)).all(|(a, b)| (a.x - b.x).abs() < 2.0 && (a.y - b.y).abs() < 2.0)), "{name}");
        assert!(now.board_regions().is_empty() && !now.streams.contains_key("BoardRegions"));
        assert!(rest(&was) == rest(&now), "{name}");
    }
}

/// On real boards: the outline and every cutout moved, then a corner cut off, with every other
/// record as it was. Only counts are printed.
#[test]
fn corpus_outlines_come_back() {
    for file in coppercraft_altium::corpus_files(&["PcbDoc"]) {
        let was = PcbDoc::read(&file).unwrap();
        let p = import(&file).unwrap().project;
        let b = &p.boards[0];
        if b.outline.is_empty() || was.board_regions().len() > 1 {
            println!("an outline that is not written, {} regions", was.board_regions().len());
            continue;
        }
        let mut moved = p.clone();
        shift(&mut moved.boards[0].outline, pt(3 * MM, -2 * MM));
        moved.boards[0].cutouts.iter_mut().for_each(|c| shift(c, pt(3 * MM, -2 * MM)));
        let mut cut = p.clone();
        let o = &mut cut.boards[0].outline;
        let long = |e: &Edge| matches!(e, Edge::Line { a, b } if a.distance(*b) > 3e6);
        let k = (0..o.len()).find(|&k| long(&o[k])).unwrap();
        let Edge::Line { a, b: end } = o[k] else { unreachable!() };
        let mid = pt((a.x + end.x) / 2 + MM / 5, (a.y + end.y) / 2 + MM / 5);
        o.splice(k..=k, [Edge::Line { a, b: mid }, Edge::Line { a: mid, b: end }]);
        for (name, p) in [("moved", moved), ("cut", cut)] {
            let (now, r) = written(&p, &file);
            let got = back(&now, &file);
            let (got, want) = (&got.boards[0], &p.boards[0]);
            assert!(close(&got.outline, &want.outline), "{name}: the outline is another one");
            assert!(got.cutouts.len() == want.cutouts.len() && got.cutouts.iter().zip(&want.cutouts).all(|(a, b)| close(a, b)), "{name}: a cutout is another one");
            assert!(rest(&was) == rest(&now), "{name}: a record of something else changed");
            if !now.board_regions().is_empty() {
                stack_follows(&now, want);
            }
            let same = was.board_outline().iter().filter(|v| now.board_outline().contains(v)).count();
            println!("{name}: {} vertices of {} kept, {} edges, {} cutouts, {} warnings", same, was.board_outline().len(), want.outline.len(), want.cutouts.len(), r.warnings.len());
        }
    }
}
