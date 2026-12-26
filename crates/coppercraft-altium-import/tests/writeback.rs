//! Altium write-back: import, edit, export, re-read. A synthetic PcbDoc covers it everywhere; the
//! local corpus (skipped when absent) proves it on a real board. Prints counts and pass/fail
//! only, never names or contents.

use coppercraft_altium::ole::Compound;
use coppercraft_altium::pcb::{PcbDoc, PropRecord, Record, Track};
use coppercraft_model::geom::pt;
use coppercraft_model::pcb::{Item, Kind};
use std::path::{Path, PathBuf};

/// 0.254 mm: exactly 100000 Altium units (10 mil).
const DX: i64 = 254_000;
const DU: i32 = 100_000;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("coppercraft-writeback-{}", std::process::id())).join(name);
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn track(net: u16, x1: i32, y1: i32) -> Track {
    let mut d = vec![1u8, 0x0C, 0x00];
    d.extend_from_slice(&net.to_le_bytes());
    d.extend_from_slice(&[0xFF; 8]);
    for v in [x1, y1, x1 + 500_000, y1, 100_000] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.extend_from_slice(&[0; 12]);
    let mut r = vec![4u8];
    r.extend_from_slice(&(d.len() as u32).to_le_bytes());
    r.extend(d);
    Track::from_raw(r)
}

/// A small PcbDoc: two nets and three tracks.
fn synthetic(path: &Path) {
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NAME", "Top Layer")]));
    doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "GND")]));
    doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "VCC")]));
    for (i, n) in [0u16, 1, 0xFFFF].into_iter().enumerate() {
        doc.tracks_mut().push(track(n, 1_000_000 * i as i32, 2_000_000));
    }
    // Unique ids of the three tracks, referred to by index.
    let mut c = doc.to_compound();
    let ids: Vec<u8> = (0..3).flat_map(|i| PropRecord::from_pairs(&[("PRIMITIVEINDEX", i.to_string()), ("PRIMITIVEOBJECTID", "Track".into()), ("UNIQUEID", format!("ID{i}"))]).raw().to_vec()).collect();
    c.storages.push("/UniqueIDPrimitiveInformation".into());
    c.streams.push(coppercraft_altium::ole::Stream { path: "/UniqueIDPrimitiveInformation/Header".into(), data: 3u32.to_le_bytes().to_vec() });
    c.streams.push(coppercraft_altium::ole::Stream { path: "/UniqueIDPrimitiveInformation/Data".into(), data: ids });
    c.write(path).unwrap();
}

/// (`PRIMITIVEOBJECTID`, `PRIMITIVEINDEX`, `UNIQUEID`) of every per-primitive information record.
fn infos(doc: &PcbDoc) -> Vec<(String, i64, String)> {
    let mut out = vec![];
    for name in coppercraft_altium_import::writeback::INDEXED {
        if let Some(coppercraft_altium::pcb::Data::Props(r)) = doc.streams.get(name) {
            out.extend(r.items.iter().map(|p| (p.get("PRIMITIVEOBJECTID").unwrap_or_default(), p.get_i64("PRIMITIVEINDEX").unwrap_or(-1), p.get("UNIQUEID").unwrap_or_default())));
        }
    }
    out
}

/// The file `name` of the project, in whatever folder below it.
fn original(prj: &Path, name: &str) -> PathBuf {
    let mut dirs = vec![prj.parent().unwrap().to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if e.is_dir() {
                dirs.push(e);
            } else if e.file_name().is_some_and(|f| f == name) {
                return e;
            }
        }
    }
    panic!("the project has no such file")
}

fn free_track(items: &mut [coppercraft_model::Shared<Item>]) -> (&mut Item, u32) {
    let it = &mut **items.iter_mut().find(|i| matches!(i.kind, Kind::Track { .. }) && i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6")).expect("a free track");
    let k = it.origin.as_ref().unwrap().index;
    (it, k)
}

fn shift(it: &mut Item) {
    if let Kind::Track { a, b, .. } = &mut it.kind {
        *a = *a + pt(DX, 0);
        *b = *b + pt(DX, -DX);
    }
}

/// Bytes that differ between two equally long files (None if the lengths differ).
fn byte_diff(a: &[u8], b: &[u8]) -> Option<usize> {
    (a.len() == b.len()).then(|| a.iter().zip(b).filter(|(x, y)| x != y).count())
}

/// Checks that `edited` differs from `orig` only in track `k`, moved by (DU, 0)-(DU, -DU).
fn only_track_moved(orig: &[u8], edited: &[u8], k: usize) {
    let (a, b) = (PcbDoc::from_bytes(orig).unwrap(), PcbDoc::from_bytes(edited).unwrap());
    assert_eq!(a.compound.streams.len(), b.compound.streams.len());
    for (x, y) in a.compound.streams.iter().zip(&b.compound.streams) {
        assert_eq!(x.path, y.path);
        if x.path != "/Tracks6/Data" {
            assert!(x.data == y.data, "a stream other than Tracks6 changed");
        }
    }
    assert_eq!(a.tracks().len(), b.tracks().len());
    let differ: Vec<usize> = (0..a.tracks().len()).filter(|&i| a.tracks()[i] != b.tracks()[i]).collect();
    assert_eq!(differ, vec![k], "exactly the edited track record differs");
    let (t, u) = (&a.tracks()[k], &b.tracks()[k]);
    assert_eq!((u.x1(), u.y1(), u.x2(), u.y2()), (t.x1() + DU, t.y1(), t.x2() + DU, t.y2() - DU));
    assert_eq!(u.width(), t.width());
    // x1, x2 and y2 changed: at most 12 bytes of the file, nothing else.
    let n = byte_diff(orig, edited).expect("same file length");
    assert!(n > 0 && n <= 12, "{n} bytes differ");
}

#[test]
fn a_board_from_an_older_import_is_refused_and_nothing_written() {
    let dir = scratch("old-board");
    let (source, out) = (dir.join("Main.PcbDoc"), dir.join("out"));
    synthetic(&source);
    let mut p = coppercraft_altium_import::import(&source).unwrap().project;
    assert!(coppercraft_altium_import::writeback::render(&p, &source).is_ok());
    // Saved and opened again it is still current.
    coppercraft_model::file::save(&p, &dir.join("Main.ccprj")).unwrap();
    let saved = coppercraft_model::file::open(&dir.join("Main.ccprj")).unwrap();
    coppercraft_altium_import::writeback::render(&saved, &source).unwrap();
    p.boards[0].imported = 0;
    let err = coppercraft_altium_import::writeback::export(&p, &source, &out).unwrap_err().to_string();
    assert!(err.contains("Mechanical 15 and 16") && err.contains("import it again first"), "{err}");
    assert!(!out.exists(), "nothing was written");
}

/// Write-back keeps the original's layer stack, so with another copper layer count the copper
/// would land on the wrong Altium layer: refused, and writing new files instead works (R123).
#[test]
fn a_changed_copper_layer_count_is_refused_over_the_original() {
    use coppercraft_model::pcb::{Layer, StackKind};
    for (was, now) in [(4usize, 2usize), (2, 4)] {
        let dir = scratch(&format!("layers-{was}-{now}"));
        let src = dir.join("Board.PcbDoc");
        synthetic(&src);
        let mut doc = PcbDoc::read(&src).unwrap();
        let chain: &[(u8, u8)] = if was == 2 { &[(1, 32), (32, 0)] } else { &[(1, 2), (2, 3), (3, 32), (32, 0)] };
        let kv: Vec<(String, String)> = chain.iter().map(|&(id, next)| (format!("LAYER{id}NEXT"), next.to_string())).collect();
        let kv: Vec<(&str, String)> = kv.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        doc.board_records_mut()[0] = PropRecord::from_pairs(&kv);
        doc.to_compound().write(&src).unwrap();
        let mut p = coppercraft_altium_import::import(&src).unwrap().project;
        assert_eq!(p.boards[0].stack.copper_count(), was);
        // Unchanged, it still writes back byte for byte.
        coppercraft_altium_import::writeback::export(&p, &src, &dir.join("same")).unwrap();
        assert!(std::fs::read(dir.join("same/Board.PcbDoc")).unwrap() == std::fs::read(&src).unwrap());

        // The stack as pcb.stackup leaves it, with a track on the new bottom layer.
        let b = &mut p.boards[0];
        let cu = |i: usize| b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal)).nth(i).unwrap().clone();
        let (top, bottom) = (cu(0), cu(was - 1));
        let mut layers = vec![top.clone()];
        layers.extend((1..now - 1).map(|i| coppercraft_model::pcb::StackLayer { layer: Some(Layer::Copper(i as u8)), name: format!("Mid-Layer {i}"), ..top.clone() }));
        layers.push(coppercraft_model::pcb::StackLayer { layer: Some(Layer::Copper(now as u8 - 1)), ..bottom });
        b.stack.layers = layers;
        let t = Item { id: coppercraft_model::Id(9_999_999), origin: None, net: None, kind: Kind::Track { layer: Layer::Copper(now as u8 - 1), a: pt(0, 0), b: pt(DX, DX), width: DX } };
        b.items.push(t.into());
        let out = dir.join("changed");
        let e = coppercraft_altium_import::writeback::export(&p, &src, &out).expect_err("refused").to_string();
        assert!(e.contains(&format!("board Board has {now} copper layers")) && e.contains(&format!("has {was}")) && e.contains("export.altium with \"new_files\": true"), "{e}");
        assert!(!out.exists(), "nothing was written");

        // The way out the message gives.
        coppercraft_altium_import::writeback::export_new(&p, &dir.join("new")).unwrap();
        let pcb = std::fs::read_dir(dir.join("new")).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|x| x == "PcbDoc")).unwrap();
        let back = coppercraft_altium_import::import(&pcb).unwrap().project;
        assert_eq!(back.boards[0].stack.copper_count(), now);
        let bottom = Layer::Copper(now as u8 - 1);
        assert!(back.boards[0].items.iter().any(|i| matches!(i.kind, Kind::Track { layer, .. } if layer == bottom)), "bottom copper stays on the bottom");
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn synthetic_track_move_round_trips() {
    let dir = scratch("synthetic");
    let src = dir.join("in").join("Board.PcbDoc");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    synthetic(&src);
    let orig = std::fs::read(&src).unwrap();

    let mut imp = coppercraft_altium_import::import(&src).unwrap();
    // no edit: byte-identical
    let r = coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("same")).unwrap();
    assert_eq!(r.files, vec!["Board.PcbDoc"]);
    assert!(r.changed.is_empty() && r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(std::fs::read(dir.join("same/Board.PcbDoc")).unwrap() == orig);

    // move one track
    let (it, k) = free_track(&mut imp.project.boards[0].items);
    shift(it);
    let r = coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("edit")).unwrap();
    assert_eq!(r.changed.get("Tracks6"), Some(&1));
    only_track_moved(&orig, &std::fs::read(dir.join("edit/Board.PcbDoc")).unwrap(), k as usize);

    // net change and a new track
    let b = &mut imp.project.boards[0];
    let t = b.items.iter_mut().find(|i| i.origin.as_ref().is_some_and(|o| o.index == 1)).unwrap();
    t.net = Some(coppercraft_model::pcb::NetId(0));
    let new = Item { id: coppercraft_model::Id(9_999_999), origin: None, net: Some(coppercraft_model::pcb::NetId(1)), kind: Kind::Track { layer: coppercraft_model::pcb::Layer::Copper(0), a: pt(0, 0), b: pt(DX, DX), width: DX } };
    b.items.push(new.into());
    let r = coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("add")).unwrap();
    assert_eq!(r.added.get("Tracks6"), Some(&1), "{:?}", r.warnings);
    let back = PcbDoc::read(&dir.join("add/Board.PcbDoc")).unwrap();
    assert_eq!(back.tracks().len(), 4);
    assert_eq!(back.compound.stream("/Tracks6/Header"), Some(&4u32.to_le_bytes()[..]));
    use coppercraft_altium::pcb::Primitive;
    assert_eq!(back.tracks()[1].net(), Some(0));
    let n = &back.tracks()[3];
    assert_eq!((n.x1(), n.y1(), n.x2(), n.y2(), n.width(), n.net(), n.component()), (0, 0, DU, DU, DU, Some(1), None));
    let ids = infos(&back);
    assert_eq!((ids.len(), ids[3].1), (4, 3), "the new track got a unique id entry");
    assert!(ids[..3].iter().all(|(_, _, u)| *u != ids[3].2));

    // delete the first track: the others close up and their unique ids follow
    let b = &mut imp.project.boards[0];
    b.items.retain(|i| !i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6" && o.index == 0));
    let r = coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("del")).unwrap();
    assert_eq!(r.deleted.get("Tracks6"), Some(&1), "{:?}", r.warnings);
    let back = PcbDoc::read(&dir.join("del/Board.PcbDoc")).unwrap();
    let before = PcbDoc::from_bytes(&orig).unwrap();
    assert_eq!(back.tracks().len(), 3);
    assert_eq!(back.compound.stream("/Tracks6/Header"), Some(&3u32.to_le_bytes()[..]));
    assert_eq!(back.tracks()[1].raw(), before.tracks()[2].raw(), "the third track closed up unchanged");
    let got = infos(&back);
    assert_eq!(got[..2], [("Track".to_string(), 0, "ID1".to_string()), ("Track".to_string(), 1, "ID2".to_string())]);
    // the new track (now record 2) has a fresh unique id of its own
    assert_eq!((got.len(), got[2].0.as_str(), got[2].1), (3, "Track", 2));
    assert!(got[2].2.len() == 8 && got[2].2.bytes().all(|c| c.is_ascii_uppercase()));
    assert_eq!(back.compound.stream("/UniqueIDPrimitiveInformation/Header"), Some(&3u32.to_le_bytes()[..]));

    // writing over the originals is refused
    assert!(coppercraft_altium_import::writeback::export(&imp.project, &src, &dir.join("in")).is_err());
    std::fs::remove_dir_all(dir).ok();
}

/// The ultimate test: import the local project, move one track, export, and the board differs
/// from the original in that track's record alone. With no edit every file is byte-identical.
/// Runs in memory so no copy of the local files is written anywhere.
#[test]
fn corpus_track_move_round_trips() {
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let src_dir = prj.parent().unwrap().to_path_buf();
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();

    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert!(r.changed.is_empty() && r.added.is_empty(), "nothing edited, nothing changed");
    assert!(files.iter().any(|(f, _)| f.to_ascii_lowercase().ends_with(".pcbdoc")));
    for (f, bytes) in &files {
        assert!(std::fs::read(src_dir.join(f)).unwrap() == *bytes, "an unedited file changed");
    }
    println!("unedited export: {} files byte-identical", files.len());

    let bi = imp.project.boards.iter().position(|b| b.items.iter().any(|i| matches!(i.kind, Kind::Track { .. }) && i.origin.is_some())).expect("a board with free tracks");
    let file = imp.project.boards[bi].file.clone();
    let (it, k) = free_track(&mut imp.project.boards[bi].items);
    shift(it);
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert_eq!(r.changed.get("Tracks6"), Some(&1));
    assert_eq!(r.changed.len(), 1);
    // A pour the track borders is named for repouring.
    assert!(r.added.is_empty() && r.warnings.iter().all(|w| w.contains("no longer suits")), "{} warnings", r.warnings.len());
    let mut edited = 0;
    for (f, bytes) in &files {
        let orig = std::fs::read(src_dir.join(f)).unwrap();
        if f.rsplit('/').next() == Some(file.as_str()) {
            only_track_moved(&orig, bytes, k as usize);
            edited += 1;
        } else {
            assert!(orig == *bytes, "a file that was not edited changed");
        }
    }
    assert_eq!(edited, 1);
    println!("edited export: 1 Tracks6 record changed, {} other files byte-identical", files.len() - 1);
}

/// The same on every board: each PcbDoc of the project in turn, and each corpus PcbDoc opened on
/// its own, moves one track and differs from the original in that record alone; every other
/// stream and file is byte-identical.
#[test]
fn corpus_track_move_on_every_board() {
    let sources: Vec<PathBuf> = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().take(1).chain(coppercraft_altium::corpus_files(&["PcbDoc"])).collect();
    let mut boards = 0;
    for src in &sources {
        let src_dir = src.parent().unwrap();
        let imp = coppercraft_altium_import::import(src).unwrap();
        for bi in 0..imp.project.boards.len() {
            if !imp.project.boards[bi].items.iter().any(|i| matches!(i.kind, Kind::Track { .. }) && i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6")) {
                continue;
            }
            let mut p = imp.project.clone();
            let file = p.boards[bi].file.clone();
            let (it, k) = free_track(&mut p.boards[bi].items);
            shift(it);
            let (files, r) = coppercraft_altium_import::writeback::render(&p, src).unwrap();
            assert_eq!((r.changed.get("Tracks6"), r.changed.len()), (Some(&1), 1), "board {bi}: only Tracks6 changed");
            assert!(r.added.is_empty() && r.deleted.is_empty() && r.warnings.iter().all(|w| w.contains("no longer suits")), "board {bi}: {} warnings", r.warnings.len());
            let mut edited = 0;
            for (f, bytes) in &files {
                let orig = std::fs::read(src_dir.join(f)).unwrap();
                if f.rsplit('/').next() == Some(file.as_str()) {
                    only_track_moved(&orig, bytes, k as usize);
                    edited += 1;
                } else {
                    assert!(orig == *bytes, "board {bi}: a file that was not edited changed");
                }
            }
            assert_eq!(edited, 1);
            boards += 1;
        }
    }
    println!("track moved on {boards} boards from {} sources: one record changed each, all else byte-identical", sources.len());
}

/// Owner and raw bytes of every primitive record in the streams a component move touches.
fn owned(doc: &PcbDoc) -> Vec<(&'static str, Vec<(Option<u16>, Vec<u8>)>)> {
    use coppercraft_altium::pcb::Primitive;
    fn rows<P: Primitive + Record>(v: &[P]) -> Vec<(Option<u16>, Vec<u8>)> {
        v.iter().map(|p| (p.component(), p.raw().to_vec())).collect()
    }
    vec![
        ("Tracks6", rows(doc.tracks())),
        ("Arcs6", rows(doc.arcs())),
        ("Vias6", rows(doc.vias())),
        ("Pads6", rows(doc.pads())),
        ("Fills6", rows(doc.fills())),
        ("Texts6", rows(doc.texts())),
        ("Regions6", rows(doc.regions())),
        ("ShapeBasedRegions6", rows(doc.shape_regions())),
        ("ComponentBodies6", rows(doc.bodies())),
        ("ShapeBasedComponentBodies6", rows(doc.shape_bodies())),
    ]
}

/// A real board with a net deleted, one renamed and the rest in another order: every track, arc,
/// via, pad and fill record of the written file is on the net it should be, by name. In memory.
#[test]
fn corpus_net_edits_round_trip() {
    use coppercraft_altium::pcb::Primitive;
    use coppercraft_model::pcb::NetId;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut p = coppercraft_altium_import::import(&prj).unwrap().project;
    let Some(bi) = p.boards.iter().position(|b| b.nets.len() > 2) else { return };
    let b = &mut p.boards[bi];
    let file = b.file.clone();
    let was: Vec<String> = b.nets.iter().map(|n| n.name.clone()).collect();
    // Net 0 goes, net 1 gets a new name, the order is reversed.
    let n = was.len() as u32;
    let to = |k: NetId| (k.0 > 0).then(|| NetId(n - 1 - k.0));
    b.nets.remove(0);
    b.nets[0].name = "CC_RENAMED".into();
    b.nets.reverse();
    let renet = |i: &mut Item| {
        i.net = i.net.and_then(to);
        if let Kind::Pad(pad) = &mut i.kind {
            pad.net = pad.net.and_then(to);
        }
    };
    b.items.iter_mut().for_each(|i| renet(i));
    for c in &mut b.components {
        c.footprint.items.iter_mut().for_each(&renet);
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&p, &prj).unwrap();
    let bytes = &files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).expect("the board").1;
    let now = PcbDoc::from_bytes(bytes).unwrap();
    let src = std::fs::read(prj.parent().unwrap().join(&files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().0)).unwrap();
    let orig = PcbDoc::from_bytes(&src).unwrap();
    let names = |d: &PcbDoc| d.nets().iter().map(|n| n.get("NAME").unwrap_or_default()).collect::<Vec<_>>();
    let (a, z) = (names(&orig), names(&now));
    assert!(z.len() == a.len() - 1, "one net fewer");
    let want = |k: Option<u16>| match k.map(usize::from) {
        None | Some(0) => None,
        Some(1) => Some("CC_RENAMED".to_string()),
        Some(k) => a.get(k).cloned(),
    };
    let got = |k: Option<u16>| k.and_then(|k| z.get(usize::from(k)).cloned());
    let mut checked = 0;
    macro_rules! same {
        ($($f:ident)*) => {$(
            assert!(orig.$f().len() == now.$f().len(), "record count");
            for (x, y) in orig.$f().iter().zip(now.$f()) {
                assert!(want(x.net()) == got(y.net()), "a record is on the wrong net");
                checked += 1;
            }
        )*};
    }
    same!(tracks arcs vias pads fills texts regions shape_regions);
    println!("net edits: {} nets, {checked} records on the right net, {} warnings", z.len(), r.warnings.len());
}

/// Move one component of the local board by 10 mil: its Components6 record and every record
/// it owns (pads, regions, 3D bodies, hidden designator and comment texts) follow, nothing else
/// changes, and re-importing the result gives the moved component with the same footprint.
#[test]
fn corpus_component_move_round_trips() {
    use coppercraft_altium::pcb::Primitive;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let bi = imp.project.boards.iter().position(|b| b.components.iter().any(|c| c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_))))).expect("a board with components");
    let file = imp.project.boards[bi].file.clone();
    let src = original(&prj, &file);
    let orig = PcbDoc::read(&src).unwrap();
    // The component with pads that owns the most records the model has no twin for.
    let b = &mut imp.project.boards[bi];
    let extra = |c: u16| orig.regions().iter().filter(|r| r.component() == Some(c)).count() + orig.bodies().iter().filter(|r| r.component() == Some(c)).count() + orig.texts().iter().filter(|r| r.component() == Some(c)).count();
    let ci = (0..b.components.len()).filter(|&c| b.components[c].footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_)))).max_by_key(|&c| extra(c as u16)).unwrap();
    b.components[ci].placement.at = b.components[ci].placement.at + pt(DX, -DX);
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    // Moving parts moves copper under and around the pours, so they are named for repouring.
    assert!(r.warnings.iter().all(|w| w.contains("no longer suits")), "{} warnings", r.warnings.len());
    assert_eq!(r.changed.get("Components6"), Some(&1));
    assert!(r.changed.get("Pads6").copied().unwrap_or(0) >= 1);
    let bytes = &files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1;
    let doc = PcbDoc::from_bytes(bytes).unwrap();

    let bodies = orig.bodies().iter().chain(orig.shape_bodies()).filter(|b| b.component() == Some(ci as u16)).count();
    assert!(bodies > 0, "the moved component has 3D bodies to carry");
    // Raw records: the component's own changed (texts, regions and bodies by exactly 10 mil),
    // every other record is byte for byte the same.
    let mine = Some(ci as u16);
    let mut moved = 0;
    for ((s, a), (_, b)) in owned(&orig).into_iter().zip(owned(&doc)) {
        assert_eq!(a.len(), b.len(), "{s} record count");
        for ((oa, ra), (_, rb)) in a.iter().zip(&b) {
            if *oa != mine {
                assert!(ra == rb, "a {s} record of another component or the board changed");
            } else if ra != rb {
                moved += 1;
            }
        }
    }
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    for (t, u) in orig.texts().iter().zip(doc.texts()).filter(|(t, _)| t.component() == mine) {
        assert!((u.x() - t.x() - DU).abs() <= 1 && (u.y() - t.y() + DU).abs() <= 1, "a text did not follow");
    }
    let du = f64::from(DU);
    for (x, y) in orig.regions().iter().zip(doc.regions()).filter(|(t, _)| t.component() == mine) {
        assert!(x.outline(false).iter().zip(y.outline(false)).all(|(p, q)| near(q.x - p.x, du) && near(q.y - p.y, -du)), "a region did not follow");
    }
    for (shape, (xs, ys)) in [(false, (orig.bodies(), doc.bodies())), (true, (orig.shape_bodies(), doc.shape_bodies()))] {
        for (x, y) in xs.iter().zip(ys).filter(|(t, _)| t.component() == mine) {
            assert!(x.outline(shape).iter().zip(y.outline(shape)).all(|(p, q)| near(q.x - p.x, du) && near(q.y - p.y, -du)), "a 3D body did not follow");
            let at = |b: &coppercraft_altium::pcb::Body, k: &str| b.props().get(k).and_then(|v| coppercraft_altium::pcb::units::parse_length(&v));
            if let (Some(a), Some(b)) = (at(x, "MODEL.2D.X"), at(y, "MODEL.2D.X")) {
                assert_eq!(b - a, DU, "a 3D model did not follow");
            }
            assert_eq!(x.model_id(), y.model_id());
        }
    }

    // Re-import: the moved component, same footprint, nobody else moved.
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &doc, &file, &mut vec![]);
    let (want, got) = (&imp.project.boards[bi].components[ci], &back.components[ci]);
    assert_eq!(want.placement, got.placement, "the component moved");
    let close = |a: coppercraft_model::geom::Point, b: coppercraft_model::geom::Point| (a.x - b.x).abs() <= 3 && (a.y - b.y).abs() <= 3;
    let mut checked = 0;
    for (x, y) in want.footprint.items.iter().zip(&got.footprint.items) {
        assert_eq!(x.origin, y.origin);
        let same = match (&x.kind, &y.kind) {
            (Kind::Pad(a), Kind::Pad(b)) => close(a.at, b.at) && (a.angle - b.angle).abs() < 1e-6,
            (Kind::Track { a, b, width, layer }, Kind::Track { a: a2, b: b2, width: w2, layer: l2 }) => close(*a, *a2) && close(*b, *b2) && width == w2 && layer == l2,
            (Kind::Text(a), Kind::Text(b)) => close(a.at, b.at),
            (Kind::Fill { a, b, .. }, Kind::Fill { a: a2, b: b2, .. }) => close(*a, *a2) && close(*b, *b2),
            (Kind::Arc { arc, .. }, Kind::Arc { arc: a2, .. }) => close(arc.centre, a2.centre),
            (Kind::Region { polygon: p, .. }, Kind::Region { polygon: q, .. }) => p.outline.iter().zip(&q.outline).all(|(a, b)| close(*a, *b)),
            _ => true,
        };
        assert!(same, "a footprint primitive did not follow the component");
        checked += 1;
    }
    assert_eq!(want.footprint.bodies.len(), got.footprint.bodies.len());
    for (x, y) in want.footprint.bodies.iter().zip(&got.footprint.bodies) {
        assert!(x.outline.iter().zip(&y.outline).all(|(a, b)| close(*a, *b)), "a body outline moved in the footprint");
        if let (Some(a), Some(b)) = (x.placement, y.placement) {
            assert!(close(a.offset, b.offset) && (a.angle - b.angle).abs() < 1e-6, "a 3D model moved in the footprint");
        }
        checked += 1;
    }
    let others = back.components.iter().zip(&imp.project.boards[bi].components).filter(|(a, b)| a.placement != b.placement).count();
    assert_eq!(others, 0);
    println!("component move: {moved} owned records changed, {checked} footprint objects followed, {} records reported", r.changed.values().sum::<usize>());
}

/// Flip a top-side component to the bottom, as Altium's L key does (same rotation, mirrored): only
/// its own records change, its layers swap sides, and the board reads back with the footprint
/// unchanged in its own frame.
#[test]
fn corpus_component_flip_round_trips() {
    use coppercraft_altium::pcb::Primitive;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let has_pads = |c: &coppercraft_model::pcb::Component| !c.placement.mirror && c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_)));
    let bi = imp.project.boards.iter().position(|b| b.components.iter().any(|c| has_pads(c))).expect("a board with a top-side component");
    let file = imp.project.boards[bi].file.clone();
    let orig = PcbDoc::read(&original(&prj, &file)).unwrap();
    let b = &mut imp.project.boards[bi];
    let extra = |c: u16| orig.regions().iter().filter(|r| r.component() == Some(c)).count() + orig.bodies().iter().chain(orig.shape_bodies()).filter(|r| r.component() == Some(c)).count() + orig.texts().iter().filter(|r| r.component() == Some(c)).count();
    let ci = (0..b.components.len()).filter(|&c| has_pads(&b.components[c])).max_by_key(|&c| extra(c as u16)).unwrap();
    b.components[ci].placement.mirror = true;
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    // Copper under the part changed, so the pours there are named for repouring; the same below.
    assert!(r.warnings.iter().all(|w| w.contains("no longer suits")), "{} warnings", r.warnings.len());
    assert_eq!(r.changed.get("Components6"), Some(&1));
    let bytes = &files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1;
    let doc = PcbDoc::from_bytes(bytes).unwrap();
    assert!(doc.components()[ci].get("LAYER").is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM")), "the component is on the bottom");
    let mine = Some(ci as u16);
    let mut flipped = 0;
    for ((s, a), (_, b)) in owned(&orig).into_iter().zip(owned(&doc)) {
        assert_eq!(a.len(), b.len(), "{s} record count");
        for ((oa, ra), (_, rb)) in a.iter().zip(&b) {
            if *oa != mine {
                assert!(ra == rb, "a {s} record of another component or the board changed");
            } else if ra != rb {
                flipped += 1;
            }
        }
    }
    use coppercraft_altium::pcb::Layer as AL;
    let top = |l: AL| match l {
        AL::Top | AL::TopOverlay | AL::TopPaste | AL::TopSolder => Some(true),
        AL::Bottom | AL::BottomOverlay | AL::BottomPaste | AL::BottomSolder => Some(false),
        _ => None,
    };
    let sides = |d: &PcbDoc| -> Vec<Option<bool>> {
        let pads = d.pads().iter().filter(|p| p.component() == mine).map(|p| top(p.layer()));
        let texts = d.texts().iter().filter(|t| t.component() == mine).map(|t| top(t.layer()));
        pads.chain(texts).chain(d.tracks().iter().filter(|t| t.component() == mine).map(|t| top(t.layer()))).collect()
    };
    // A part can draw on both sides, so each object is looked at by itself.
    let (was, now) = (sides(&orig), sides(&doc));
    assert!(was.contains(&Some(true)), "the part has something on a top layer");
    assert!(was.len() == now.len() && was.iter().zip(&now).all(|(a, b)| a.map(|t| !t) == *b), "every object of the flipped part is on the other side");
    // Re-import: the same placement, and the footprint unchanged in its own frame.
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &doc, &file, &mut vec![]);
    let (want, got) = (&imp.project.boards[bi].components[ci], &back.components[ci]);
    assert_eq!(want.placement, got.placement, "the component flipped");
    let close = |a: coppercraft_model::geom::Point, b: coppercraft_model::geom::Point| (a.x - b.x).abs() <= 3 && (a.y - b.y).abs() <= 3;
    let turn = |a: f64, b: f64| ((a - b).rem_euclid(360.0) + 1e-6) % 360.0 < 2e-6;
    let mut checked = 0;
    for (x, y) in want.footprint.items.iter().zip(&got.footprint.items) {
        assert_eq!(x.origin, y.origin);
        let same = match (&x.kind, &y.kind) {
            (Kind::Pad(a), Kind::Pad(b)) => close(a.at, b.at) && turn(a.angle, b.angle) && a.layer == b.layer && a.size == b.size && a.shape == b.shape,
            (Kind::Track { a, b, width, layer }, Kind::Track { a: a2, b: b2, width: w2, layer: l2 }) => close(*a, *a2) && close(*b, *b2) && width == w2 && layer == l2,
            (Kind::Text(a), Kind::Text(b)) => close(a.at, b.at) && turn(a.angle, b.angle) && a.mirror == b.mirror && a.layer == b.layer,
            (Kind::Fill { a, b, layer, .. }, Kind::Fill { a: a2, b: b2, layer: l2, .. }) => close(*a, *a2) && close(*b, *b2) && layer == l2,
            (Kind::Arc { arc, layer, .. }, Kind::Arc { arc: a2, layer: l2, .. }) => {
                let span = |a: &coppercraft_model::geom::Arc| if a.sweep < 0.0 { (a.start + a.sweep, -a.sweep) } else { (a.start, a.sweep) };
                let ((s1, w1), (s2, w2)) = (span(arc), span(a2));
                close(arc.centre, a2.centre) && arc.radius == a2.radius && layer == l2 && (w1 - w2).abs() < 1e-6 && (w1 >= 360.0 || turn(s1, s2))
            }
            (Kind::Region { polygon: p, layer, .. }, Kind::Region { polygon: q, layer: l2, .. }) => layer == l2 && p.outline.iter().zip(&q.outline).all(|(a, b)| close(*a, *b)),
            _ => true,
        };
        assert!(same, "a footprint primitive changed in its own frame");
        checked += 1;
    }
    assert_eq!(want.footprint.bodies.len(), got.footprint.bodies.len());
    for (x, y) in want.footprint.bodies.iter().zip(&got.footprint.bodies) {
        assert!(x.layer == y.layer && x.outline.iter().zip(&y.outline).all(|(a, b)| close(*a, *b)), "a body changed in the footprint");
        checked += 1;
    }
    let others = back.components.iter().zip(&imp.project.boards[bi].components).filter(|(a, b)| a.placement != b.placement).count();
    assert_eq!(others, 0);
    println!("component flip: {flipped} owned records changed, {checked} footprint objects checked, {} records reported", r.changed.values().sum::<usize>());
}

/// Delete a free track and one pad of a component from the local board: both records go, the
/// records after them close up unchanged, Headers follow, and the per-primitive information
/// streams drop the deleted ones and renumber the rest. Nothing else changes.
#[test]
fn corpus_delete_round_trips() {
    use coppercraft_altium::pcb::Primitive;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let bi = imp.project.boards.iter().position(|b| b.components.iter().any(|c| c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_))))).expect("a board with components");
    let file = imp.project.boards[bi].file.clone();
    let orig_bytes = std::fs::read(original(&prj, &file)).unwrap();
    let orig = PcbDoc::from_bytes(&orig_bytes).unwrap();
    let streams = |s: &str| match s {
        "Track" => orig.tracks().len(),
        "Arc" => orig.arcs().len(),
        "Via" => orig.vias().len(),
        "Pad" => orig.pads().len(),
        "Fill" => orig.fills().len(),
        "Text" => orig.texts().len(),
        "Region" => orig.regions().len(),
        "ComponentBody" => orig.bodies().len(),
        _ => usize::MAX,
    };
    // The information streams refer to primitives by their index in the stream.
    let info = infos(&orig);
    assert!(info.iter().all(|(o, k, _)| *k >= 0 && (*k as usize) < streams(o)), "an information record points past its stream");

    let b = &mut imp.project.boards[bi];
    let (_, t) = free_track(&mut b.items);
    b.items.retain(|i| !i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6" && o.index == t));
    let c = b.components.iter_mut().find(|c| c.footprint.items.iter().filter(|i| matches!(i.kind, Kind::Pad(_))).count() > 1).expect("a component with two pads");
    let pi = c.footprint.items.iter().position(|i| matches!(i.kind, Kind::Pad(_))).unwrap();
    let p = c.footprint.items.remove(pi).origin.unwrap().index;
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert!(r.warnings.iter().all(|w| w.contains("no longer suits")) && r.changed.is_empty() && r.added.is_empty(), "{} warnings", r.warnings.len());
    assert_eq!((r.deleted.get("Tracks6"), r.deleted.get("Pads6")), (Some(&1), Some(&1)));
    let doc = PcbDoc::from_bytes(&files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1).unwrap();

    let less = |v: Vec<Vec<u8>>, k: u32| v.into_iter().enumerate().filter(|(i, _)| *i != k as usize).map(|(_, r)| r).collect::<Vec<_>>();
    let raws = |v: &[coppercraft_altium::pcb::Track]| v.iter().map(|r| r.raw().to_vec()).collect::<Vec<_>>();
    assert!(raws(doc.tracks()) == less(raws(orig.tracks()), t), "the tracks other than the deleted one are unchanged");
    let praws = |v: &[coppercraft_altium::pcb::Pad]| v.iter().map(|r| r.raw().to_vec()).collect::<Vec<_>>();
    assert!(praws(doc.pads()) == less(praws(orig.pads()), p), "the pads other than the deleted one are unchanged");
    assert!(doc.pads().iter().all(|x| x.component().is_none_or(|c| (c as usize) < doc.components().len())));
    let want: Vec<(String, i64, String)> = info
        .iter()
        .filter(|(o, k, _)| !((o == "Track" && *k == i64::from(t)) || (o == "Pad" && *k == i64::from(p))))
        .map(|(o, k, u)| {
            let gone = if o == "Track" { i64::from(t) } else if o == "Pad" { i64::from(p) } else { i64::MAX };
            (o.clone(), if *k > gone { k - 1 } else { *k }, u.clone())
        })
        .collect();
    assert!(infos(&doc) == want, "information records follow the deletion");
    for s in &doc.compound.streams {
        let n = s.path.trim_start_matches('/').split('/').next().unwrap_or("");
        // Those with numbers in them are checked in tests/references.rs.
        if !["Tracks6", "Pads6", "Dimensions6"].contains(&n) && !n.contains("Viol") && !coppercraft_altium_import::writeback::INDEXED.contains(&n) {
            assert!(orig.compound.stream(&s.path) == Some(&s.data[..]), "a stream that should not change did");
        }
    }
    assert_eq!(doc.compound.stream("/Tracks6/Header"), Some(&((orig.tracks().len() - 1) as u32).to_le_bytes()[..]));
    println!("delete: 1 track, 1 pad, {} information records before, {} after", info.len(), want.len());
}

/// A new track on the local board is appended free (no component, no polygon) and, when the
/// file keeps unique ids for tracks, gets one that no other object has.
#[test]
fn corpus_new_track_gets_a_unique_id() {
    use coppercraft_altium::pcb::Primitive;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let bi = imp.project.boards.iter().position(|b| b.items.iter().any(|i| matches!(i.kind, Kind::Track { .. }) && i.origin.is_some())).expect("a board with tracks");
    let file = imp.project.boards[bi].file.clone();
    let orig = PcbDoc::read(&original(&prj, &file)).unwrap();
    let layer = imp.project.boards[bi].items.iter().find_map(|i| match i.kind {
        Kind::Track { layer, .. } if i.origin.is_some() => Some(layer),
        _ => None,
    });
    let new = Item { id: coppercraft_model::Id(u64::MAX / 2), origin: None, net: None, kind: Kind::Track { layer: layer.unwrap(), a: pt(0, 0), b: pt(DX, DX), width: DX } };
    imp.project.boards[bi].items.push(new.into());
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert_eq!(r.added.get("Tracks6"), Some(&1), "{} warnings", r.warnings.len());
    let doc = PcbDoc::from_bytes(&files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1).unwrap();
    let n = orig.tracks().len();
    assert_eq!(doc.tracks().len(), n + 1);
    let t = &doc.tracks()[n];
    assert_eq!((t.x1(), t.y1(), t.x2(), t.y2(), t.width(), t.net(), t.component(), t.polygon()), (0, 0, DU, DU, DU, None, None, None));
    let (before, mut after) = (infos(&orig), infos(&doc));
    // The entry copies one for another track when there is one, else it is made from scratch.
    let had = before.iter().any(|(o, _, _)| o == "Track");
    assert_eq!(after.len(), before.len() + 1);
    let at = after.iter().position(|(o, k, _)| (o.as_str(), *k) == ("Track", n as i64)).expect("an entry for the new track");
    let (_, _, u) = after.remove(at);
    assert!(after == before, "the other entries are as they were");
    assert!(u.len() == 8 && before.iter().all(|(_, _, v)| *v != u), "the unique id is new");
    println!("new track: unique id entry added (template: {had})");
}

/// Edit one pad of a component (size, shape, net, name) and one free text (height, stroke): only
/// those two records change, and re-importing gives back exactly the edited pad and text.
#[test]
fn corpus_pad_and_text_edits_round_trip() {
    use coppercraft_model::pcb::PadShape;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let bi = imp.project.boards.iter().position(|b| b.components.iter().any(|c| c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_))))).expect("a board with components");
    let file = imp.project.boards[bi].file.clone();
    let orig = PcbDoc::read(&original(&prj, &file)).unwrap();
    let b = &mut imp.project.boards[bi];
    let nets = b.nets.len() as u32;
    let (ci, k) = b
        .components
        .iter()
        .enumerate()
        .find_map(|(ci, c)| c.footprint.items.iter().position(|i| matches!(&i.kind, Kind::Pad(p) if p.bottom.is_none() && matches!(p.shape, PadShape::Round | PadShape::Rect) && p.hole.as_ref().is_none_or(|h| h.slot.is_none()))).map(|k| (ci, k)))
        .expect("a plain round or rectangular pad");
    let item = &mut b.components[ci].footprint.items[k];
    let pi = item.origin.as_ref().unwrap().index as usize;
    let net = coppercraft_model::pcb::NetId(item.net.map_or(0, |n| (n.0 + 1) % nets));
    item.net = Some(net);
    let Kind::Pad(p) = &mut item.kind else { unreachable!() };
    p.net = Some(net);
    p.size = p.size + pt(DX, DX);
    p.shape = if p.shape == PadShape::Round { PadShape::Rect } else { PadShape::Round };
    p.name = format!("{}X", p.name);
    let want_pad = p.clone();
    let ti = b.items.iter().position(|i| matches!(i.kind, Kind::Text(_)) && i.origin.as_ref().is_some_and(|o| o.stream == "Texts6"));
    let mut want_text = None;
    if let Some(ti) = ti
        && let idx = b.items[ti].origin.as_ref().unwrap().index as usize
        && let Kind::Text(t) = &mut b.items[ti].kind
    {
        t.height += DX;
        t.stroke += DX / 10;
        t.font = coppercraft_model::pcb::TextFont::TrueType { family: "JetBrains Mono".into(), bold: true, italic: false };
        want_text = Some((idx, t.clone()));
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert!(r.warnings.iter().all(|w| w.contains("no longer suits")), "{} warnings", r.warnings.len());
    assert_eq!(r.changed.get("Pads6"), Some(&1));
    assert_eq!(r.changed.get("Texts6").copied(), want_text.as_ref().map(|_| 1));
    let doc = PcbDoc::from_bytes(&files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1).unwrap();
    for ((s, a), (_, b)) in owned(&orig).into_iter().zip(owned(&doc)) {
        let differ: Vec<usize> = (0..a.len()).filter(|&i| a[i].1 != b[i].1).collect();
        let want = match s {
            "Pads6" => vec![pi],
            "Texts6" => want_text.iter().map(|(i, _)| *i).collect(),
            _ => vec![],
        };
        assert_eq!(differ, want, "{s}: only the edited records change");
    }
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &doc, &file, &mut vec![]);
    let Kind::Pad(got) = &back.components[ci].footprint.items[k].kind else { panic!("the pad is still a pad") };
    let close = |a: coppercraft_model::geom::Point, b: coppercraft_model::geom::Point| (a.x - b.x).abs() <= 3 && (a.y - b.y).abs() <= 3;
    assert!(close(got.size, want_pad.size) && got.shape == want_pad.shape && got.net == want_pad.net && got.name == want_pad.name, "the pad came back as edited");
    if let Some((i, t)) = want_text {
        let got = back.items.iter().find_map(|it| match &it.kind {
            Kind::Text(x) if it.origin.as_ref().is_some_and(|o| o.stream == "Texts6" && o.index as usize == i) => Some(x.clone()),
            _ => None,
        });
        let got = got.expect("the text is still there");
        assert!((got.height - t.height).abs() <= 3 && (got.stroke - t.stroke).abs() <= 3, "the text came back as edited");
        assert_eq!(got.font, t.font, "the text's font came back as edited");
    }
    println!("pad and text edits: {} records changed", r.changed.values().sum::<usize>());
}

/// Rename and lock one component and change the string of one free text: Components6 gets the
/// new SOURCEDESIGNATOR and LOCKED, the component's designator texts (narrow and wide strings)
/// follow, the free text changes, and nothing else does.
#[test]
fn corpus_designator_rename_and_text_string_round_trip() {
    use coppercraft_altium::pcb::Primitive;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let bi = imp.project.boards.iter().position(|b| b.components.iter().any(|c| c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_))))).expect("a board with components");
    let file = imp.project.boards[bi].file.clone();
    let orig = PcbDoc::read(&original(&prj, &file)).unwrap();
    let b = &mut imp.project.boards[bi];
    let is_des = |t: &coppercraft_altium::pcb::Text| t.prim().sub(0).get(41) == Some(&1);
    // The component with the most designator texts that hold its designator.
    let des_texts = |c: usize, d: &str| (0..orig.texts().len()).filter(|&t| orig.texts()[t].component() == Some(c as u16) && is_des(&orig.texts()[t]) && orig.text_string(&orig.texts()[t]) == d).collect::<Vec<_>>();
    let ci = (0..b.components.len()).filter(|&c| b.components[c].origin.as_ref().is_some_and(|o| o.index as usize == c)).max_by_key(|&c| des_texts(c, &b.components[c].designator).len()).unwrap();
    let old = b.components[ci].designator.clone();
    let want_texts = des_texts(ci, &old);
    let new = format!("{old}WB");
    let c = &mut *b.components[ci];
    for i in &mut c.footprint.items {
        if let Kind::Text(t) = &mut i.kind
            && t.text == c.designator
        {
            t.text = new.clone();
        }
    }
    c.designator = new.clone();
    c.locked = !c.locked;
    let locked = c.locked;
    // A free text (no component, not a designator or comment).
    let free = b.items.iter().position(|i| matches!(i.kind, Kind::Text(_)) && i.origin.as_ref().is_some_and(|o| o.stream == "Texts6" && orig.texts()[o.index as usize].component().is_none()));
    let mut want_free = None;
    if let Some(fi) = free
        && let idx = b.items[fi].origin.as_ref().unwrap().index as usize
        && let Kind::Text(t) = &mut b.items[fi].kind
    {
        t.text = format!("{} WB", t.text);
        want_free = Some((idx, t.text.clone()));
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    // Name the kind of each warning only: their text carries designators.
    let kinds: Vec<&str> = r.warnings.iter().map(|w| ["parameters of", "new footprint name", "designator text", "comment text", "not written back yet", "deleted"].into_iter().find(|k| w.contains(k)).unwrap_or("other")).collect();
    assert!(r.warnings.is_empty(), "warnings: {kinds:?}");
    assert_eq!(r.changed.get("Components6"), Some(&1));
    assert_eq!(r.changed.get("Texts6").copied().unwrap_or(0), want_texts.len() + usize::from(want_free.is_some()));
    let doc = PcbDoc::from_bytes(&files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1).unwrap();
    assert_eq!(doc.designator(ci).as_deref(), Some(new.as_str()), "SOURCEDESIGNATOR is the new name");
    let differ: Vec<usize> = (0..orig.components().len()).filter(|&i| orig.components()[i] != doc.components()[i]).collect();
    assert_eq!(differ, vec![ci], "only the renamed Components6 record changes");
    for ((s, a), (_, bb)) in owned(&orig).into_iter().zip(owned(&doc)) {
        let differ: Vec<usize> = (0..a.len()).filter(|&i| a[i].1 != bb[i].1).collect();
        let mut want = if s == "Texts6" { want_texts.clone() } else { vec![] };
        if s == "Texts6" {
            want.extend(want_free.iter().map(|(i, _)| *i));
            want.sort_unstable();
        }
        assert_eq!(differ, want, "{s}: only the renamed texts change");
    }
    for &t in &want_texts {
        assert_eq!(doc.text_string(&doc.texts()[t]), new, "a designator text shows the new name");
        assert_eq!(doc.texts()[t].text(), new, "the narrow copy follows");
    }
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &doc, &file, &mut vec![]);
    assert_eq!(back.components[ci].designator, new);
    assert_eq!(back.components[ci].locked, locked);
    if let Some((i, want)) = &want_free {
        assert_eq!(&doc.text_string(&doc.texts()[*i]), want, "the free text has its new string");
    }
    println!("designator rename: {} designator texts, free text {}", want_texts.len(), want_free.is_some());
}

/// Through-hole pads with a different top and bottom: Altium stores the stacks by board side,
/// the model by footprint side, so on a bottom part they swap on import, an untouched board comes
/// back byte for byte, and flipping a part swaps Altium's stacks while the footprint stays put.
#[test]
fn corpus_through_hole_stacks_follow_the_side() {
    use coppercraft_altium::pcb::{Layer as AL, Pad, Primitive};
    use coppercraft_model::pcb::PadShape;
    // Shape bytes as Altium stores them.
    const ROUND: u8 = 1;
    const RECT: u8 = 2;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let imp = coppercraft_altium_import::import(&prj).unwrap();
    let Some(b) = imp.project.boards.iter().find(|b| b.components.iter().any(|c| c.footprint.items.iter().any(|i| matches!(i.kind, Kind::Pad(_))))) else { return };
    let file = b.file.clone();
    let bytes = std::fs::read(original(&prj, &file)).unwrap();
    let mut doc = PcbDoc::from_bytes(&bytes).unwrap();
    let on_bottom = |doc: &PcbDoc, c: u16| doc.components()[c as usize].get("LAYER").is_some_and(|l| l.eq_ignore_ascii_case("BOTTOM"));
    let plain = |p: &Pad| p.layer() == AL::MultiLayer && p.hole() > 0 && p.component().is_some() && p.prim().sub(5).get(532) != Some(&9);
    let picks: Vec<(usize, bool)> = [true, false].into_iter().filter_map(|bottom| (0..doc.pads().len()).find(|&i| plain(&doc.pads()[i]) && on_bottom(&doc, doc.pads()[i].component().unwrap()) == bottom).map(|i| (i, bottom))).collect();
    if picks.is_empty() {
        println!("through-hole stacks: no part with a through-hole pad on this board, skipped");
        return;
    }
    // A rectangular top and a larger round bottom, as Altium stores them (board sides).
    let mut small = vec![];
    for &(i, _) in &picks {
        let p = &mut doc.pads_mut()[i];
        let (x, y) = (p.top_size_x(), p.top_size_y());
        p.set_shapes(RECT, RECT, ROUND);
        p.set_bottom_size_x(x + DU);
        p.set_bottom_size_y(y + DU);
        small.push(x);
    }
    let patched = coppercraft_altium::patch::pcb_doc(&doc, &bytes).unwrap();
    let path = scratch("stacks").join(&file);
    std::fs::write(&path, &patched).unwrap();

    let mut imp = coppercraft_altium_import::import(&path).unwrap();
    let model = |b: &coppercraft_model::pcb::Board, i: usize| {
        b.components.iter().enumerate().find_map(|(ci, c)| {
            c.footprint.items.iter().find_map(|it| match &it.kind {
                Kind::Pad(p) if it.origin.as_ref().is_some_and(|o| o.stream == "Pads6" && o.index as usize == i) => Some((ci, p.clone())),
                _ => None,
            })
        })
    };
    let mut before = vec![];
    for &(i, bottom) in &picks {
        let (ci, p) = model(&imp.project.boards[0], i).expect("the pad is on its part");
        let (top, under) = ((p.shape, p.size), p.bottom.expect("the stacks differ"));
        // The footprint's top is the board's top on a top part and the board's bottom on a bottom part.
        let (rect, round) = if bottom { (under, top) } else { (top, under) };
        assert!(rect.0 == PadShape::Rect && round.0 == PadShape::Round && round.1.x > rect.1.x, "bottom part {bottom}: the stacks land on the right footprint sides");
        before.push((ci, p));
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &path).unwrap();
    assert!(r.warnings.is_empty() && r.changed.is_empty(), "{} warnings, {} streams changed", r.warnings.len(), r.changed.len());
    assert!(files[0].1 == patched, "an untouched board comes back byte for byte");

    for (ci, _) in &before {
        let pl = &mut imp.project.boards[0].components[*ci].placement;
        pl.mirror = !pl.mirror;
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &path).unwrap();
    // Moving parts moves copper under and around the pours, so they are named for repouring.
    assert!(r.warnings.iter().all(|w| w.contains("no longer suits")), "{} warnings", r.warnings.len());
    let out = PcbDoc::from_bytes(&files[0].1).unwrap();
    for (k, &(i, _)) in picks.iter().enumerate() {
        let p = &out.pads()[i];
        assert_eq!((p.top_shape(), p.bottom_shape()), (ROUND, RECT), "the flipped pad's stacks swap board sides");
        assert_eq!((p.top_size_x(), p.bottom_size_x()), (small[k] + DU, small[k]));
    }
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &out, &file, &mut vec![]);
    for (k, &(i, _)) in picks.iter().enumerate() {
        let (_, p) = model(&back, i).unwrap();
        let w = &before[k].1;
        assert!(p.shape == w.shape && p.bottom.map(|b| b.0) == w.bottom.map(|b| b.0) && (p.size.x - w.size.x).abs() <= 3, "the footprint's own stacks are unchanged by the flip");
    }
    println!("through-hole stacks: {} pads (bottom part {}, top part {})", picks.len(), picks.iter().any(|p| p.1), picks.iter().any(|p| !p.1));
}

/// Pours on the local board: one vertex moved and the net changed, then a whole pour moved
/// (one with arc edges when the board has one). The Polygons6 record is rewritten, the fill
/// regions keep their shape (taking the new net, or moving with the pour), the report asks for a
/// repour in Altium, and re-importing gives the edited pour.
#[test]
fn corpus_pour_edits_round_trip() {
    use coppercraft_altium::pcb::Primitive;
    use coppercraft_model::pcb::{NetId, Pour};
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let src = coppercraft_altium_import::import(&prj).unwrap();
    let pours = |b: &coppercraft_model::pcb::Board| -> Vec<(usize, u32)> {
        b.items.iter().enumerate().filter_map(|(k, it)| match (&it.kind, &it.origin) {
            (Kind::Pour(p), Some(o)) if o.stream == "Polygons6" && !p.fill.is_empty() => Some((k, o.index)),
            _ => None,
        }).collect()
    };
    let Some(bi) = src.project.boards.iter().position(|b| !pours(b).is_empty()) else { return };
    let file = src.project.boards[bi].file.clone();
    let bytes = std::fs::read(original(&prj, &file)).unwrap();
    let doc = PcbDoc::from_bytes(&bytes).unwrap();
    let arcs = |pi: u32| doc.polygons()[pi as usize].pairs().iter().any(|(k, v)| k.starts_with("KIND") && v.trim() == "1");
    let fills = |d: &PcbDoc, pi: u32| d.regions().iter().chain(d.shape_regions()).filter(|r| r.polygon() == Some(pi as u16)).map(|r| r.net()).collect::<Vec<_>>();
    let pour = |b: &coppercraft_model::pcb::Board, pi: u32| -> (Pour, Option<NetId>) {
        b.items.iter().find_map(|it| match &it.kind {
            Kind::Pour(p) if it.origin.as_ref().is_some_and(|o| o.stream == "Polygons6" && o.index == pi) => Some((p.clone(), it.net)),
            _ => None,
        }).expect("the pour is still there")
    };
    let list = pours(&src.project.boards[bi]);

    // One vertex moved 10 mil up and right, and a new net, on a pour without arcs.
    if let Some(&(k, pi)) = list.iter().find(|&&(_, pi)| !arcs(pi)) {
        let mut imp = src.clone();
        let it = &mut imp.project.boards[bi].items[k];
        let n = doc.nets().len() as u32;
        let to = NetId(it.net.map_or(0, |NetId(v)| (v + 1) % n));
        it.net = Some(to);
        let Kind::Pour(p) = &mut it.kind else { unreachable!() };
        p.net = Some(to);
        p.outline[1].x += DX;
        p.outline[1].y += DX;
        let want = p.clone();
        let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
        let regions = fills(&doc, pi).len();
        assert_eq!(r.changed.get("Polygons6"), Some(&1));
        assert_eq!(r.changed.values().sum::<usize>(), 1 + regions, "only the pour and its fill regions change");
        assert!(r.warnings.len() <= 2 && !r.warnings.is_empty() && r.warnings.iter().all(|w| w.contains("repour")), "{} warnings", r.warnings.len());
        let (_, out) = files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap();
        let out = PcbDoc::from_bytes(out).unwrap();
        for (j, rec) in out.polygons().iter().enumerate() {
            assert!(j == pi as usize || rec.raw() == doc.polygons()[j].raw(), "other pours are untouched");
        }
        assert!(fills(&out, pi).iter().all(|&v| v == Some(to.0 as u16)) && fills(&out, pi).len() == regions, "the fill keeps its regions and takes the new net");
        let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &out, &file, &mut vec![]);
        let (got, net) = pour(&back, pi);
        assert_eq!(net, Some(to));
        assert!(got.outline == want.outline, "the moved vertex comes back");
        assert_eq!(got.fill.len(), want.fill.len());
        println!("pour vertex and net: 1 Polygons6 record, {regions} fill regions renetted");
    }

    // A whole pour moved 10 mil right and 10 mil down, arcs and all.
    let &(k, pi) = list.iter().find(|&&(_, pi)| arcs(pi)).unwrap_or(&list[0]);
    let mut imp = src.clone();
    let Kind::Pour(p) = &mut imp.project.boards[bi].items[k].kind else { unreachable!() };
    let was = p.clone();
    p.outline.iter_mut().for_each(|q| *q = pt(q.x + DX, q.y - DX));
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert_eq!(r.changed.get("Polygons6"), Some(&1));
    assert!(r.warnings.len() <= 2 && !r.warnings.is_empty() && r.warnings.iter().all(|w| w.contains("repour")), "{} warnings", r.warnings.len());
    let (_, out) = files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap();
    let out = PcbDoc::from_bytes(out).unwrap();
    let back = coppercraft_altium_import::board(&mut coppercraft_model::Project::new("back"), &out, &file, &mut vec![]);
    let (got, _) = pour(&back, pi);
    let near = |a: &coppercraft_model::geom::Point, b: &coppercraft_model::geom::Point| (a.x - b.x - DX).abs() <= 3 && (a.y - b.y + DX).abs() <= 3;
    assert!(got.outline.len() == was.outline.len() && got.outline.iter().zip(&was.outline).all(|(a, b)| near(a, b)), "the outline moved whole");
    assert!(got.fill.len() == was.fill.len() && got.fill.iter().zip(&was.fill).all(|(a, b)| a.outline.len() == b.outline.len() && a.outline.iter().zip(&b.outline).all(|(a, b)| near(a, b))), "the fill moved with it");
    println!("pour move: arcs {}, {} fill regions moved", arcs(pi), got.fill.len());
}

#[test]
fn corpus_sheet_edits_round_trip() {
    use coppercraft_altium::sch::SchDoc;
    use coppercraft_model::sch::Kind as S;
    let Some(prj) = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let src_dir = prj.parent().unwrap().to_path_buf();
    let mut imp = coppercraft_altium_import::import(&prj).unwrap();
    let read = |bytes: &[u8]| SchDoc::from_compound(Compound::from_bytes(bytes).unwrap()).unwrap();
    // Sheets may sit in folders below the project: find each original by its file name.
    let (plain, _) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    let rel = |name: &str| plain.iter().map(|(f, _)| f.clone()).find(|f| f.rsplit('/').next() == Some(name)).unwrap();
    // A sheet with a part whose records are all text, a wire and a net label.
    let mut pick = None;
    for (si, sh) in imp.project.sheets.iter().enumerate() {
        let orig = read(&std::fs::read(src_dir.join(rel(&sh.file))).unwrap());
        let objs = orig.objects();
        let owned = |i: usize| {
            let mut out = vec![i];
            let mut k = 0;
            while k < out.len() {
                let o = out[k];
                out.extend(objs.iter().enumerate().filter(|(_, r)| r.owner_index() == Some(o)).map(|(j, _)| j));
                k += 1;
            }
            out
        };
        let find = |f: &dyn Fn(&S) -> bool| sh.items.iter().position(|it| it.origin.as_ref().is_some_and(|o| o.stream == "FileHeader") && f(&it.kind));
        let comp = sh.items.iter().position(|it| {
            matches!(it.kind, S::Component(_)) && it.origin.as_ref().is_some_and(|o| owned(o.index as usize).iter().all(|&k| objs[k].is_text()))
        });
        if let (Some(c), Some(w), Some(l)) = (comp, find(&|k: &S| matches!(k, S::Wire { .. })), find(&|k: &S| matches!(k, S::NetLabel(_)))) {
            let idx = |i: usize| sh.items[i].origin.as_ref().unwrap().index as usize;
            let mut expect = owned(idx(c));
            expect.extend([idx(w), idx(l)]);
            pick = Some((si, c, w, l, expect));
            break;
        }
    }
    let Some((si, c, w, l, expect)) = pick else { panic!("no sheet with a part, a wire and a net label") };
    let d = pt(2_540_000, -2_540_000);
    let sh = &mut imp.project.sheets[si];
    let file = sh.file.clone();
    if let S::Component(p) = &mut sh.items[c].kind {
        p.placement.at = p.placement.at + d;
        p.designator.push('X');
    }
    if let S::Wire { points, .. } = &mut sh.items[w].kind {
        points.iter_mut().for_each(|q| *q = *q + d);
    }
    if let S::NetLabel(n) = &mut sh.items[l].kind {
        n.at = n.at + d;
        n.text.push('X');
        n.angle = (n.angle + 90.0).rem_euclid(360.0);
    }
    let (files, r) = coppercraft_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert!(r.warnings.is_empty(), "{} warnings", r.warnings.len());
    let out = &files.iter().find(|(f, _)| f.rsplit('/').next() == Some(file.as_str())).unwrap().1;
    let (orig, back) = (read(&std::fs::read(src_dir.join(rel(&file))).unwrap()), read(out));
    assert_eq!(orig.objects().len(), back.objects().len());
    let differ: Vec<usize> = (0..orig.objects().len()).filter(|&i| orig.objects()[i] != back.objects()[i]).collect();
    assert!(differ.iter().all(|i| expect.contains(i)), "only the edited records change");
    for i in [c, w, l] {
        assert!(differ.contains(&(imp.project.sheets[si].items[i].origin.as_ref().unwrap().index as usize)));
    }
    assert_eq!(r.changed.get("FileHeader"), Some(&differ.len()));
    assert!(orig.header.records[0] == back.header.records[0]);
    // Read back, the sheet is the edited one.
    let mut scratch = coppercraft_model::Project::new(&imp.project.name);
    scratch.params.clone_from(&imp.project.params);
    let again = coppercraft_altium_import::sheet(&mut scratch, &back, &file, &mut vec![]);
    let edited = &imp.project.sheets[si];
    assert_eq!(again.items.len(), edited.items.len());
    for (a, b) in again.items.iter().zip(&edited.items) {
        assert!(a.origin == b.origin && a.kind == b.kind, "re-imported sheet matches the edit");
    }
    for (f, bytes) in &files {
        if f.rsplit('/').next() != Some(file.as_str()) {
            assert!(std::fs::read(src_dir.join(f)).unwrap() == *bytes, "a file that was not edited changed");
        }
    }
    println!("sheet edit: {} FileHeader records changed ({} owned by the part), re-import matches", differ.len(), expect.len() - 2);
}

mod sheets {
    //! SchDoc write-back on the corpus: parts turned and mirrored, objects added and deleted,
    //! sheet symbols edited. Each checks only the edited records change and the file reads back
    //! as the edited sheet.
    use coppercraft_altium::ole::Compound;
    use coppercraft_altium::sch::{Record, RecordType as T, SchDoc};
    use coppercraft_altium_import::writeback::{Report, render};
    use coppercraft_model::geom::pt;
    use coppercraft_model::sch::{Kind as S, Shape, Sheet};
    use std::path::PathBuf;

    pub(super) fn read(bytes: &[u8]) -> SchDoc {
        SchDoc::from_compound(Compound::from_bytes(bytes).unwrap()).unwrap()
    }

    pub(super) struct Corpus {
        pub prj: PathBuf,
        pub imp: coppercraft_altium_import::Imported,
        /// Each sheet's path relative to the project folder.
        pub rel: Vec<String>,
    }

    pub(super) fn corpus() -> Option<Corpus> {
        let prj = coppercraft_altium::corpus_files(&["PrjPcb"]).into_iter().next()?;
        let imp = coppercraft_altium_import::import(&prj).unwrap();
        let (files, _) = render(&imp.project, &prj).unwrap();
        let rel = imp.project.sheets.iter().map(|s| files.iter().map(|(f, _)| f.clone()).find(|f| f.rsplit('/').next() == Some(s.file.as_str())).unwrap()).collect();
        Some(Corpus { prj, imp, rel })
    }

    impl Corpus {
        pub fn original(&self, si: usize) -> SchDoc {
            read(&std::fs::read(self.prj.parent().unwrap().join(&self.rel[si])).unwrap())
        }
        /// Export; every file but sheet `si` must come back byte for byte.
        pub fn export(&self, si: usize) -> (Report, SchDoc) {
            let (files, r) = render(&self.imp.project, &self.prj).unwrap();
            assert!(r.warnings.is_empty(), "{} warnings", r.warnings.len());
            let mut out = None;
            for (f, bytes) in files {
                if f == self.rel[si] {
                    out = Some(read(&bytes));
                } else {
                    assert!(std::fs::read(self.prj.parent().unwrap().join(&f)).unwrap() == bytes, "a file that was not edited changed");
                }
            }
            (r, out.unwrap())
        }
        pub fn reimport(&self, doc: &SchDoc, si: usize) -> Sheet {
            let mut scratch = coppercraft_model::Project::new(&self.imp.project.name);
            scratch.params.clone_from(&self.imp.project.params);
            coppercraft_altium_import::sheet(&mut scratch, doc, &self.imp.project.sheets[si].file, &mut vec![])
        }
    }

    /// Record `i` and every record it owns.
    pub(super) fn owned(objs: &[Record], i: usize) -> Vec<usize> {
        let mut out = vec![i];
        let mut k = 0;
        while k < out.len() {
            let o = out[k];
            out.extend(objs.iter().enumerate().filter(|(_, r)| r.owner_index() == Some(o)).map(|(j, _)| j));
            k += 1;
        }
        out
    }

    fn round(a: f64) -> f64 {
        (a.rem_euclid(360.0) * 1e6).round() / 1e6 % 360.0
    }

    /// An item as compared after a round trip: arcs run counter-clockwise, new parts' unique ids
    /// are their own.
    fn canon(k: &S) -> S {
        let mut k = k.clone();
        if let S::Component(c) = &mut k {
            c.unique_id.clear();
            for s in &mut c.symbol.shapes {
                if let Shape::Arc { arc, .. } = s {
                    if arc.sweep < 0.0 {
                        (arc.start, arc.sweep) = (arc.start + arc.sweep, -arc.sweep);
                    }
                    arc.start = round(arc.start);
                    arc.sweep = (arc.sweep * 1e6).round() / 1e6;
                }
            }
        }
        k
    }

    /// Whether two items are the same after a round trip: everything alike, and positions on the
    /// same step of an Altium file (2.54 nm, which no whole number of nanometres can hold).
    fn same(a: &S, b: &S) -> bool {
        let (a, b) = (format!("{:#?}", canon(a)), format!("{:#?}", canon(b)));
        let step = |l: &str| l.trim().strip_prefix("x: ").or(l.trim().strip_prefix("y: ")).and_then(|v| v.trim_end_matches(',').parse().ok()).map(coppercraft_altium::pcb::nm_to_units);
        a.lines().count() == b.lines().count() && a.lines().zip(b.lines()).all(|(a, b)| a == b || step(a).is_some_and(|s| Some(s) == step(b)))
    }

    fn origin(sh: &Sheet, i: usize) -> usize {
        sh.items[i].origin.as_ref().unwrap().index as usize
    }

    /// The first part on any sheet whose records are all text and none of them a `not`.
    /// The sheet is one that `fits`.
    fn plain_part(c: &Corpus, fits: impl Fn(&Sheet) -> bool, not: &[T]) -> Option<(usize, usize, Vec<usize>)> {
        for (si, sh) in c.imp.project.sheets.iter().enumerate().filter(|(_, sh)| fits(sh)) {
            let doc = c.original(si);
            let objs = doc.objects();
            for (i, it) in sh.items.iter().enumerate() {
                if let (S::Component(_), Some(o)) = (&it.kind, &it.origin)
                    && o.stream == "FileHeader"
                {
                    let tree = owned(objs, o.index as usize);
                    if tree.iter().all(|&k| objs[k].is_text() && objs[k].kind().is_none_or(|t| !not.contains(&t))) && tree.iter().any(|&k| objs[k].kind() == Some(T::Pin)) {
                        return Some((si, i, tree));
                    }
                }
            }
        }
        None
    }

    #[test]
    fn corpus_part_turned_and_mirrored_round_trips() {
        for mirror in [false, true] {
            let Some(mut c) = corpus() else { return };
            // A frame's text is read as hanging from the top of its box as it stands on the sheet, so
            // after a turn it hangs from another side of the same box.
            let (si, i, tree) = plain_part(&c, |_| true, &[T::EllipticalArc, T::TextFrame, T::Note]).expect("a part with text records");
            if let S::Component(p) = &mut c.imp.project.sheets[si].items[i].kind {
                p.placement.rotation = (p.placement.rotation + 90.0).rem_euclid(360.0);
                p.placement.mirror ^= mirror;
                p.placement.at = p.placement.at + pt(2_540_000, 0);
            }
            let (r, back) = c.export(si);
            let orig = c.original(si);
            assert_eq!(orig.objects().len(), back.objects().len());
            let differ: Vec<usize> = (0..orig.objects().len()).filter(|&k| orig.objects()[k] != back.objects()[k]).collect();
            assert!(differ.iter().all(|k| tree.contains(k)), "only the part's records change");
            assert!(differ.contains(&origin(&c.imp.project.sheets[si], i)));
            assert_eq!(r.changed.get("FileHeader"), Some(&differ.len()));
            let again = c.reimport(&back, si);
            let edited = &c.imp.project.sheets[si];
            assert_eq!(again.items.len(), edited.items.len());
            for (a, b) in again.items.iter().zip(&edited.items) {
                assert!(a.origin == b.origin && same(&a.kind, &b.kind), "re-imported sheet matches the edit (mirror {mirror})");
            }
            println!("part turned{}: {} of {} part records changed, re-import matches", if mirror { " and mirrored" } else { "" }, differ.len(), tree.len());
        }
    }

    #[test]
    fn corpus_objects_added_and_deleted_round_trip() {
        let Some(mut c) = corpus() else { return };
        let has = |sh: &Sheet, n: usize, f: fn(&S) -> bool| sh.items.iter().filter(|it| it.origin.is_some() && f(&it.kind)).count() >= n;
        let Some((si, part, tree)) = plain_part(&c, |sh| has(sh, 1, |k| matches!(k, S::NetLabel(_))) && has(sh, 2, |k| matches!(k, S::Wire { .. })), &[T::EllipticalArc]) else {
            println!("sheet add/delete: no sheet with a plain part, a net label and two wires, skipped");
            return;
        };
        let sh = &c.imp.project.sheets[si];
        let find = |f: &dyn Fn(&S) -> bool, skip: Option<usize>| sh.items.iter().enumerate().position(|(k, it)| Some(k) != skip && it.origin.is_some() && f(&it.kind));
        let label = find(&|k: &S| matches!(k, S::NetLabel(_)), None).expect("a net label");
        let wire = find(&|k: &S| matches!(k, S::Wire { .. }), None).expect("a wire");
        let gone_wire = find(&|k: &S| matches!(k, S::Wire { .. }), Some(wire)).expect("two wires");
        let gone_part = find(&|k: &S| matches!(k, S::Component(_)), Some(part));
        let orig = c.original(si);
        let mut del = owned(orig.objects(), origin(sh, gone_wire));
        if let Some(g) = gone_part {
            del.extend(owned(orig.objects(), origin(sh, g)));
        }
        del.sort_unstable();
        assert!(del.iter().all(|k| !tree.contains(k)));
        // Copies of a part, a wire and a net label, moved clear and renamed.
        let d = pt(2_540_000 * 4, 2_540_000 * 2);
        let mut new = vec![];
        for (k, i) in [part, wire, label].into_iter().enumerate() {
            let mut it = sh.items[i].clone();
            it.origin = None;
            match &mut it.kind {
                S::Component(p) => {
                    p.placement.at = p.placement.at + d;
                    p.designator.push_str("NEW");
                    // As Paste does: a copy is a part of its own.
                    p.unique_id.clear();
                }
                S::Wire { points, .. } => points.iter_mut().for_each(|q| *q = *q + d),
                S::NetLabel(l) => {
                    l.at = l.at + d;
                    l.text = format!("NEWNET{k}");
                }
                _ => unreachable!(),
            }
            new.push(it);
        }
        let sh = &mut c.imp.project.sheets[si];
        let mut drop: Vec<usize> = vec![gone_wire];
        drop.extend(gone_part);
        drop.sort_unstable();
        for &k in drop.iter().rev() {
            sh.items.remove(k);
        }
        sh.items.extend(new);
        let (r, back) = c.export(si);
        assert_eq!(r.deleted.get("FileHeader"), Some(&del.len()));
        assert_eq!(r.added.get("FileHeader"), Some(&(tree.len() + 2)));
        assert_eq!(back.objects().len(), orig.objects().len() - del.len() + tree.len() + 2);
        if let Some(w) = back.header.records[0].get_i64("WEIGHT") {
            assert_eq!(w as usize, back.objects().len(), "the header counts the objects");
        }
        // Kept records are the originals apart from their renumbered owner.
        let kept: Vec<usize> = (0..orig.objects().len()).filter(|k| !del.contains(k)).collect();
        let renumber = |o: usize| o - del.iter().filter(|&&g| g < o).count();
        let mut moved_owner = 0;
        for (n, &k) in kept.iter().enumerate() {
            let (a, b) = (&orig.objects()[k], &back.objects()[n]);
            assert_eq!(a.owner_index().map(renumber), b.owner_index());
            if a != b {
                let mut a = a.clone();
                a.set("OWNERINDEX", b.owner_index().unwrap().to_string());
                assert!(a == *b, "a kept record changed beyond its owner index");
                moved_owner += 1;
            }
        }
        assert_eq!(r.changed.get("FileHeader").copied().unwrap_or(0), moved_owner);
        // New records have unique ids of their own.
        // Some originals repeat an id themselves.
        let repeats = |d: &SchDoc, among: &dyn Fn(usize) -> bool| {
            let ids: Vec<String> = d.objects().iter().enumerate().filter(|(k, _)| among(*k)).filter_map(|(_, r)| r.get_str("UNIQUEID")).collect();
            ids.len() - ids.iter().collect::<std::collections::BTreeSet<_>>().len()
        };
        assert_eq!(repeats(&back, &|_| true), repeats(&orig, &|k| !del.contains(&k)), "new unique ids are unique");
        // Read back, the sheet holds what the edited one does.
        let again = c.reimport(&back, si);
        let edited = &c.imp.project.sheets[si];
        assert_eq!(again.items.len(), edited.items.len());
        let mut left: Vec<&S> = again.items.iter().map(|i| &i.kind).collect();
        for it in &edited.items {
            let at = left.iter().position(|x| std::mem::discriminant(*x) == std::mem::discriminant(&it.kind) && same(x, &it.kind)).expect("every edited object reads back");
            left.swap_remove(at);
        }
        println!("sheet add/delete: {} records added, {} deleted, {} owner indices renumbered, re-import matches", tree.len() + 2, del.len(), moved_owner);
    }

    #[test]
    fn corpus_sheet_symbol_edits_round_trip() {
        let Some(mut c) = corpus() else { return };
        let Some((si, i)) = c.imp.project.sheets.iter().enumerate().find_map(|(si, sh)| {
            sh.items.iter().position(|it| it.origin.is_some() && matches!(&it.kind, S::SheetSymbol(s) if !s.entries.is_empty())).map(|i| (si, i))
        }) else {
            println!("sheet symbol edit: no sheet symbol with entries in the corpus, skipped");
            return;
        };
        let tree = owned(c.original(si).objects(), origin(&c.imp.project.sheets[si], i));
        if let S::SheetSymbol(s) = &mut c.imp.project.sheets[si].items[i].kind {
            s.at = s.at + pt(2_540_000, -2_540_000);
            s.size = s.size + pt(2_540_000, 0);
            s.name.push('X');
            s.entries[0].offset += 1_270_000;
            s.entries[0].name.push('X');
        }
        let (r, back) = c.export(si);
        let orig = c.original(si);
        let differ: Vec<usize> = (0..orig.objects().len()).filter(|&k| orig.objects()[k] != back.objects()[k]).collect();
        assert!(differ.iter().all(|k| tree.contains(k)), "only the symbol's records change");
        assert_eq!(r.changed.get("FileHeader"), Some(&differ.len()));
        let again = c.reimport(&back, si);
        for (a, b) in again.items.iter().zip(&c.imp.project.sheets[si].items) {
            assert!(a.kind == b.kind, "re-imported sheet matches the edit");
        }
        println!("sheet symbol edit: {} of {} records changed, re-import matches", differ.len(), tree.len());
    }
}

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

/// An internal plane's position in the stack has no Altium signal layer, and the plane itself is
/// negative: new copper on either was written to an unused Mid-Layer, or would cut the plane.
#[test]
fn copper_on_an_internal_plane_is_not_written() {
    use coppercraft_altium::pcb::Primitive;
    use coppercraft_model::pcb::{Layer, Pour, Via};
    let dir = scratch("plane");
    let src = dir.join("Board.PcbDoc");
    synthetic(&src);
    // Top, Internal Plane 1, Internal Plane 2, Bottom.
    let mut doc = PcbDoc::read(&src).unwrap();
    doc.board_records_mut()[0] = PropRecord::from_pairs(&[("LAYER1NEXT", "39"), ("LAYER39NEXT", "40"), ("LAYER40NEXT", "32"), ("LAYER32NEXT", "0")]);
    doc.to_compound().write(&src).unwrap();
    let orig = PcbDoc::read(&src).unwrap();
    let mut p = coppercraft_altium_import::import(&src).unwrap().project;
    coppercraft_altium_import::writeback::export(&p, &src, &dir.join("same")).unwrap();
    assert!(std::fs::read(dir.join("same/Board.PcbDoc")).unwrap() == std::fs::read(&src).unwrap());

    let b = &mut p.boards[0];
    // Two of the file's tracks moved: to a plane's position, and onto a plane itself.
    for (index, to) in [(0, Layer::Copper(1)), (1, Layer::Plane(0))] {
        let it = b.items.iter_mut().find(|i| i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6" && o.index == index)).unwrap();
        let Kind::Track { layer, .. } = &mut it.kind else { panic!("not a track") };
        *layer = to;
    }
    let track = |layer| Kind::Track { layer, a: pt(0, 0), b: pt(DX, DX), width: DX };
    let outline = vec![pt(0, 0), pt(DX * 10, 0), pt(DX * 10, DX * 10)];
    let pour = Pour { name: "Fill".into(), layer: Layer::Copper(2), outline, net: None, order: 0, remove_islands: false, settings: Default::default(), fill: Default::default(), poured: 0 };
    let via = Via { at: pt(0, 0), diameter: DX * 2, hole: DX, from: Layer::Copper(0), to: Layer::Copper(2), mask: Default::default() };
    for (k, kind) in [track(Layer::Copper(3)), track(Layer::Copper(2)), track(Layer::Plane(1)), Kind::Via(via), Kind::Pour(pour)].into_iter().enumerate() {
        b.items.push(Item { id: coppercraft_model::Id(9_999_000 + k as u64), origin: None, net: None, kind }.into());
    }
    let r = coppercraft_altium_import::writeback::export(&p, &src, &dir.join("add")).unwrap();
    let back = PcbDoc::read(&dir.join("add/Board.PcbDoc")).unwrap();
    // Only the bottom track is new, and the moved ones are as the file had them.
    assert_eq!((back.tracks().len(), back.vias().len(), back.polygons().len()), (4, 0, 0), "{:?}", r.warnings);
    assert_eq!(back.tracks()[3].layer().id(), Some(32));
    for i in 0..3 {
        assert_eq!(back.tracks()[i].raw(), orig.tracks()[i].raw(), "track {i}");
    }
    for (what, layer) in [("Tracks6 record 0", "Copper(1)"), ("Tracks6 record 1", "Plane(0)"), ("new track", "Copper(2)"), ("new track", "Plane(1)"), ("new via", "Copper(2)"), ("new polygon Fill", "Copper(2)")] {
        assert!(r.warnings.iter().any(|w| w.contains(what) && w.contains(layer)), "{what} {layer}: {:?}", r.warnings);
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn exports_that_would_damage_files_are_refused() {
    use coppercraft_altium_import::writeback::{export, export_new};
    let dir = scratch("refusals");
    let src = dir.join("in").join("Board.PcbDoc");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    synthetic(&src);
    let orig = std::fs::read(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let out = dir.join("out");

    // From scratch never writes over a file that is there.
    let e = export_new(&p, src.parent().unwrap()).expect_err("refused").to_string();
    assert!(e.contains("Board.PcbDoc") && e.contains("already exists"), "{e}");
    assert!(std::fs::read(&src).unwrap() == orig);
    assert_eq!(std::fs::read_dir(src.parent().unwrap()).unwrap().count(), 1, "nothing was written");

    // A document outside the project's folder.
    let prj = src.parent().unwrap().join("P.PrjPcb");
    std::fs::write(&prj, "[Document1]\r\nDocumentPath=..\\in\\Board.PcbDoc\r\n").unwrap();
    let e = export(&p, &prj, &out).expect_err("refused").to_string();
    assert!(e.contains("..\\in\\Board.PcbDoc"), "{e}");
    assert!(!out.exists() && std::fs::read(&src).unwrap() == orig);

    // A library outside the folder is left where it is, and said so.
    let lib = dir.join("Libs").join("x.PcbLib");
    std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
    std::fs::write(&lib, b"library").unwrap();
    std::fs::write(&prj, "[Document1]\r\nDocumentPath=Board.PcbDoc\r\n[Document2]\r\nDocumentPath=..\\Libs\\x.PcbLib\r\n[Document3]\r\nDocumentPath=..\\gone.OutJob\r\n").unwrap();
    let r = export(&p, &prj, &dir.join("lib-out")).unwrap();
    let warned: Vec<_> = r.warnings.iter().filter(|w| w.contains("outside the project's folder")).collect();
    assert!(warned.len() == 1 && warned[0].starts_with("..\\Libs\\x.PcbLib"), "{warned:?}");
    assert_eq!(std::fs::read(&lib).unwrap(), b"library");

    // A bare file name is in the current folder.
    let cwd = std::env::current_dir().unwrap();
    let e = export(&p, Path::new("Cargo.toml.PcbDoc"), Path::new(".")).expect_err("refused").to_string();
    assert!(e.contains("originals are in"), "{e}");
    assert_eq!(std::env::current_dir().unwrap(), cwd);
    std::fs::remove_dir_all(dir).ok();
}

/// Each via's removed inner pads, as model layers, in board order.
fn removed(b: &coppercraft_model::pcb::Board) -> Vec<Vec<coppercraft_model::pcb::Layer>> {
    b.items.iter().filter(|i| matches!(i.kind, Kind::Via(_))).map(|i| b.stripped_layers(i.id, None).to_vec()).collect()
}

#[test]
fn removed_via_pads_are_written_into_the_via_records() {
    use coppercraft_altium::pcb::{Primitive, build};
    use coppercraft_model::pcb::{Component, Layer, Pad, Stripped};
    let dir = scratch("pad-flags");
    let src = dir.join("Board.PcbDoc");
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "2"), ("LAYER2NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]));
    // The first via came with its layer 2 pad removed, the others with all pads and no flag
    // header. The fourth holds something else where the flags go. The last is a short record.
    for k in 0..5 {
        let mut v = build::via();
        v.set_x(10_000_000 * (k + 1));
        v.set_diameter(500_000);
        v.set_hole(250_000);
        v.set_layers(1, 1);
        if k == 0 {
            v.patch(203, &[0x0f, 0, 3, 1]);
            v.patch(210, &[1]);
        }
        if k == 3 {
            v.patch(203, &[9]);
        }
        if k < 4 {
            // The long form: the builder's record with nine more bytes.
            let mut m = v.main().to_vec();
            m.resize(308, 0);
            v.prim_mut().replace_sub(0, &m);
        }
        doc.vias_mut().push(v);
    }
    doc.to_compound().write(&src).unwrap();
    let original = std::fs::read(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    let (l1, l2) = (Layer::Copper(1), Layer::Copper(2));
    assert_eq!(removed(&p.boards[0]), [vec![l1], vec![], vec![], vec![], vec![]]);
    let render = |q: &coppercraft_model::Project| {
        let (files, report) = coppercraft_altium_import::writeback::render(q, &src).unwrap();
        (files.into_iter().find(|f| f.0.ends_with(".PcbDoc")).unwrap().1, report)
    };
    let pads = |w: &[String]| w.iter().filter(|w| w.contains("inner pads")).cloned().collect::<Vec<_>>();
    let (bytes, report) = render(&p);
    assert!(bytes == original && pads(&report.warnings).is_empty(), "{report:?}");

    // Restore the first via's pad, remove two from the second, leave the third alone, and add one.
    let ids: Vec<_> = p.boards[0].items.iter().map(|i| i.id).collect();
    let mut q = p.clone();
    q.boards[0].stripped.clear();
    q.boards[0].stripped.push(Stripped { id: ids[1], pad: None, layers: vec![l1, l2] });
    let mut new = (*q.boards[0].items[0]).clone();
    new.id = q.new_id();
    new.origin = None;
    q.boards[0].stripped.push(Stripped { id: new.id, pad: None, layers: vec![l2] });
    q.boards[0].items.push(new.into());
    let (bytes, report) = render(&q);
    let w = pads(&report.warnings);
    assert!(w.len() == 1 && w[0].contains("inner pads of 1 via may come back in Altium"), "{w:?}");
    assert_eq!((report.changed.get("Vias6"), report.added.get("Vias6")), (Some(&2), Some(&1)), "{report:?}");
    let out = dir.join("out.PcbDoc");
    std::fs::write(&out, &bytes).unwrap();
    let (was, now) = (PcbDoc::read(&src).unwrap(), PcbDoc::read(&out).unwrap());
    let flags: Vec<Vec<u8>> = now.vias().iter().map(|v| v.unused_layer_ids()).collect();
    assert_eq!(flags, [vec![], vec![2, 3], vec![], vec![], vec![], vec![3]]);
    assert!(was.vias()[2..] == now.vias()[2..5], "untouched via records changed");
    let back = coppercraft_altium_import::import(&out).unwrap().project;
    assert_eq!(removed(&back.boards[0]), removed(&q.boards[0]));

    // A record that cannot hold flags (something else there, or the short form) keeps its bytes
    // and is named; a new part's through-hole pad gets its flags.
    let mut q = p.clone();
    q.boards[0].stripped.push(Stripped { id: ids[4], pad: None, layers: vec![l1] });
    let (bytes, report) = render(&q);
    assert!(bytes == original && pads(&report.warnings).len() == 1, "{report:?}");
    let mut q = p.clone();
    q.boards[0].stripped.push(Stripped { id: ids[3], pad: None, layers: vec![l1] });
    let (bytes, report) = render(&q);
    assert!(bytes == original, "{report:?}");
    let w = pads(&report.warnings);
    assert!(w.len() == 1 && w[0].contains("1 vias or through-hole pads"), "{w:?}");
    let (cid, iid) = (q.new_id(), q.new_id());
    let pad: Pad = serde_json::from_value(serde_json::json!({"name": "1", "at": {"x": 0, "y": 0}, "angle": 0.0, "layer": "multi_layer", "shape": "round", "size": {"x": 1000000, "y": 1000000}, "hole": {"diameter": 500000, "plated": true}})).unwrap();
    let mut c: Component = serde_json::from_value(serde_json::json!({"id": cid.0, "designator": "J1", "placement": {"at": {"x": 0, "y": 0}, "rotation": 0.0, "mirror": false}, "footprint": {"name": "J", "description": "", "items": []}, "params": [], "unique_id": "J1", "locked": false})).unwrap();
    c.footprint.items.push(Item { id: iid, origin: None, net: None, kind: Kind::Pad(pad) });
    q.boards[0].components.push(c.into());
    q.boards[0].stripped.push(Stripped { id: cid, pad: Some("1".into()), layers: vec![l1] });
    let w = pads(&render(&q).1.warnings);
    assert!(w.len() == 1 && w[0].contains("1 vias or through-hole pads"), "{w:?}");

    // A new file has no place for them in a via that does not go from top to bottom (no Altium file
    // seen has one): both vias are named, none flagged.
    let mut q = p.clone();
    q.boards[0].stripped.push(Stripped { id: ids[1], pad: None, layers: vec![l2] });
    let fresh = dir.join("new");
    let report = coppercraft_altium_import::writeback::export_new(&q, &fresh).unwrap();
    let w = pads(&report.warnings);
    assert!(w.len() == 1 && w[0].contains("2 vias or through-hole pads"), "{w:?}");
    let pcb = report.files.iter().map(PathBuf::from).find(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("PcbDoc"))).unwrap();
    let pcb = if pcb.is_absolute() { pcb } else { fresh.join(pcb) };
    let back = coppercraft_altium_import::import(&pcb).unwrap().project;
    assert_eq!(removed(&back.boards[0]), vec![Vec::<Layer>::new(); 5]);
}

/// Deleted, renamed and reordered nets are written back by name: every reference follows.
#[test]
fn edited_nets_round_trip_by_name() {
    use coppercraft_altium::pcb::{Primitive, build};
    use coppercraft_model::pcb::{Net, NetId};
    let dir = scratch("nets");
    let src = dir.join("in").join("Board.PcbDoc");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    synthetic(&src);
    let mut doc = PcbDoc::read(&src).unwrap();
    doc.nets_mut().push(PropRecord::from_pairs(&[("NAME", "SIG")]));
    doc.tracks_mut().push(track(2, 3_000_000, 2_000_000));
    doc.classes_mut().push(PropRecord::from_pairs(&[("NAME", "Power"), ("KIND", "0"), ("M0", "GND"), ("M1", "VCC")]));
    doc.diff_pairs_mut().push(PropRecord::from_pairs(&[("NAME", "D"), ("POSITIVENETNAME", "VCC"), ("NEGATIVENETNAME", "SIG")]));
    for net in 0..3u16 {
        let mut v = build::via();
        v.set_net(Some(net));
        v.set_layers(1, 1);
        v.set_x(1_000_000 * i32::from(net));
        doc.vias_mut().push(v);
    }
    let mut odd = build::fill();
    odd.set_net(Some(1));
    odd.set_layer_id(1);
    doc.fills_mut().push(odd);
    doc.polygons_mut().push(PropRecord::from_pairs(&[("NET", "1"), ("LAYER", "TOP"), ("NAME", "P1")]));
    doc.write(&src).unwrap();
    let p = coppercraft_altium_import::import(&src).unwrap().project;
    // Each track's net by name, in file order.
    let by_name = |p: &coppercraft_model::Project| {
        let b = &p.boards[0];
        b.items.iter().filter(|i| matches!(i.kind, Kind::Track { .. } | Kind::Via(_) | Kind::Fill { .. } | Kind::Pour(_))).map(|i| i.net.map(|n| b.nets[n.0 as usize].name.clone())).collect::<Vec<_>>()
    };
    // The new table, as (old net, name): delete, rename, reorder, swap two names.
    let cases: [&[(u32, &str)]; 4] = [&[(1, "VCC"), (2, "SIG")], &[(0, "AGND"), (1, "VCC"), (2, "SIG")], &[(2, "SIG"), (0, "GND"), (1, "VCC")], &[(0, "VCC"), (1, "GND"), (2, "SIG")]];
    for (n, table) in cases.into_iter().enumerate() {
        let mut q = p.clone();
        let b = &mut q.boards[0];
        for item in &mut b.items {
            item.net = item.net.and_then(|o| table.iter().position(|t| t.0 == o.0)).map(|k| NetId(k as u32));
        }
        let renamed: Vec<(String, Option<String>)> = b.nets.iter().enumerate().map(|(o, net)| (net.name.clone(), table.iter().find(|t| t.0 as usize == o).map(|t| t.1.to_string()))).collect();
        b.nets = table.iter().map(|t| Net { name: t.1.into() }).collect();
        let now = |m: &str| renamed.iter().find(|r| r.0 == m).and_then(|r| r.1.clone());
        for d in &mut b.pairs {
            (d.positive, d.negative) = (now(&d.positive).unwrap_or_default(), now(&d.negative).unwrap_or_default());
        }
        for c in &mut b.classes {
            c.nets = c.nets.iter().filter_map(|m| renamed.iter().find(|r| &r.0 == m).and_then(|r| r.1.clone())).collect();
        }
        let out = dir.join(format!("out{n}"));
        coppercraft_altium_import::writeback::export(&q, &src, &out).unwrap();
        let back = coppercraft_altium_import::import(&out.join("Board.PcbDoc")).unwrap().project;
        let (w, g) = (&q.boards[0], &back.boards[0]);
        assert_eq!(g.nets.iter().map(|n| &n.name).collect::<Vec<_>>(), w.nets.iter().map(|n| &n.name).collect::<Vec<_>>(), "case {n}");
        assert_eq!(by_name(&back), by_name(&q), "case {n}");
        assert_eq!(g.classes, w.classes, "case {n}");
        assert_eq!(g.pairs, w.pairs, "case {n}");
    }
    // Data that may hold net numbers and cannot be rewritten refuses, but only for such an edit.
    let mut c = PcbDoc::read(&src).unwrap().to_compound();
    c.storages.push("/Connections6".into());
    c.streams.push(coppercraft_altium::ole::Stream { path: "/Connections6/Data".into(), data: vec![1, 2, 3] });
    c.write(&src).unwrap();
    let mut q = coppercraft_altium_import::import(&src).unwrap().project;
    coppercraft_altium_import::writeback::export(&q, &src, &dir.join("untouched")).unwrap();
    assert!(std::fs::read(dir.join("untouched/Board.PcbDoc")).unwrap() == std::fs::read(&src).unwrap());
    q.boards[0].nets.remove(0);
    for item in &mut q.boards[0].items {
        item.net = item.net.and_then(|n| n.0.checked_sub(1)).map(NetId);
    }
    let e = coppercraft_altium_import::writeback::export(&q, &src, &dir.join("refused")).unwrap_err().to_string();
    assert!(e.contains("Connections6") && !dir.join("refused").exists(), "{e}");
    std::fs::remove_dir_all(dir).ok();
} 
/// A new via's record is copied from one already there, which must not bring its removed pads.
#[test]
fn a_new_via_does_not_take_another_vias_removed_pads() {
    use coppercraft_altium::pcb::{Primitive, build};
    let dir = scratch("new-via-flags");
    let src = dir.join("Board.PcbDoc");
    let mut doc = PcbDoc::from_compound(Compound::default());
    doc.board_records_mut().push(PropRecord::from_pairs(&[("LAYER1NEXT", "2"), ("LAYER2NEXT", "3"), ("LAYER3NEXT", "32"), ("LAYER32NEXT", "0")]));
    let mut v = build::via();
    v.set_x(10_000_000);
    v.set_diameter(500_000);
    v.set_hole(250_000);
    v.set_layers(1, 32);
    v.patch(203, &[0x0f, 0, 3, 1]);
    v.patch(210, &[1]);
    doc.vias_mut().push(v);
    doc.to_compound().write(&src).unwrap();
    let mut p = coppercraft_altium_import::import(&src).unwrap().project;
    assert_eq!(p.boards[0].stripped.len(), 1);
    let mut new = (*p.boards[0].items[0]).clone();
    new.id = p.new_id();
    new.origin = None;
    let Kind::Via(via) = &mut new.kind else { panic!() };
    via.at = via.at + pt(2_540_000, 0);
    p.boards[0].items.push(new.into());
    coppercraft_altium_import::writeback::export(&p, &src, &dir.join("out")).unwrap();
    let back = coppercraft_altium_import::import(&dir.join("out/Board.PcbDoc")).unwrap().project;
    let b = &back.boards[0];
    assert_eq!((b.items.iter().filter(|i| matches!(i.kind, Kind::Via(_))).count(), b.stripped.len()), (2, 1));
}

/// A net class changed here is named for what it is when it is not written.
#[test]
fn a_changed_net_class_is_reported_as_one() {
    use coppercraft_altium::ole::Stream;
    use coppercraft_altium::sch::{Record as R, RecordStream};
    use coppercraft_model::sch::Kind;
    let path = scratch("net-class").join("Main.SchDoc");
    let records = [
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|",
        "|RECORD=31|FONTIDCOUNT=1|SIZE1=10|FONTNAME1=Arial|",
        "|RECORD=43|OWNERPARTID=-1|LOCATION.X=50|LOCATION.Y=50|NAME=Net Class|",
        "|RECORD=41|OWNERINDEX=1|OWNERPARTID=-1|TEXT=Fast|NAME=ClassName|",
    ].map(|s| R::from_payload(0, format!("{s}\0").into_bytes())).to_vec();
    Compound { streams: vec![Stream { path: "/FileHeader".into(), data: RecordStream { records, trailing: vec![] }.encode().unwrap() }], ..Compound::default() }.write(&path).unwrap();
    let mut p = coppercraft_altium_import::import(&path).unwrap().project;
    let set = p.sheets[0].items.iter_mut().find_map(|i| match &mut i.kind { Kind::ParameterSet(s) => Some(s), _ => None }).unwrap();
    set.params[0].value = "Faster".into();
    let (_, report) = coppercraft_altium_import::writeback::render(&p, &path).unwrap();
    let said = report.warnings.join("; ");
    assert!(said.contains("net class") && !said.contains("changed kind"), "{said}");
}
