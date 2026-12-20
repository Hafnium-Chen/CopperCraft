//! Altium write-back: import, edit, export, re-read. A synthetic PcbDoc covers it everywhere; the
//! local corpus (skipped when absent) proves it on a real board. Prints counts and pass/fail
//! only, never names or contents.

use cf_altium::ole::Compound;
use cf_altium::pcb::{PcbDoc, PropRecord, Record, Track};
use cf_model::geom::pt;
use cf_model::pcb::{Item, Kind};
use std::path::{Path, PathBuf};

/// 0.254 mm: exactly 100000 Altium units (10 mil).
const DX: i64 = 254_000;
const DU: i32 = 100_000;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cf-writeback-{}", std::process::id())).join(name);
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
    doc.write(path).unwrap();
}

fn free_track(items: &mut [Item]) -> (&mut Item, u32) {
    let it = items.iter_mut().find(|i| matches!(i.kind, Kind::Track { .. }) && i.origin.as_ref().is_some_and(|o| o.stream == "Tracks6")).expect("a free track");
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
fn synthetic_track_move_round_trips() {
    let dir = scratch("synthetic");
    let src = dir.join("in").join("Board.PcbDoc");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    synthetic(&src);
    let orig = std::fs::read(&src).unwrap();

    let mut imp = cf_altium_import::import(&src).unwrap();
    // no edit: byte-identical
    let r = cf_altium_import::writeback::export(&imp.project, &src, &dir.join("same")).unwrap();
    assert_eq!(r.files, vec!["Board.PcbDoc"]);
    assert!(r.changed.is_empty() && r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(std::fs::read(dir.join("same/Board.PcbDoc")).unwrap() == orig);

    // move one track
    let (it, k) = free_track(&mut imp.project.boards[0].items);
    shift(it);
    let r = cf_altium_import::writeback::export(&imp.project, &src, &dir.join("edit")).unwrap();
    assert_eq!(r.changed.get("Tracks6"), Some(&1));
    only_track_moved(&orig, &std::fs::read(dir.join("edit/Board.PcbDoc")).unwrap(), k as usize);

    // net change and a new track
    let b = &mut imp.project.boards[0];
    let t = b.items.iter_mut().find(|i| i.origin.as_ref().is_some_and(|o| o.index == 1)).unwrap();
    t.net = Some(cf_model::pcb::NetId(0));
    let new = Item { id: cf_model::Id(9_999_999), origin: None, net: Some(cf_model::pcb::NetId(1)), kind: Kind::Track { layer: cf_model::pcb::Layer::Copper(0), a: pt(0, 0), b: pt(DX, DX), width: DX } };
    b.items.push(new);
    let r = cf_altium_import::writeback::export(&imp.project, &src, &dir.join("add")).unwrap();
    assert_eq!(r.added.get("Tracks6"), Some(&1), "{:?}", r.warnings);
    let back = PcbDoc::read(&dir.join("add/Board.PcbDoc")).unwrap();
    assert_eq!(back.tracks().len(), 4);
    assert_eq!(back.compound.stream("/Tracks6/Header"), Some(&4u32.to_le_bytes()[..]));
    use cf_altium::pcb::Primitive;
    assert_eq!(back.tracks()[1].net(), Some(0));
    let n = &back.tracks()[3];
    assert_eq!((n.x1(), n.y1(), n.x2(), n.y2(), n.width(), n.net(), n.component()), (0, 0, DU, DU, DU, Some(1), None));

    // writing over the originals is refused
    assert!(cf_altium_import::writeback::export(&imp.project, &src, &dir.join("in")).is_err());
    std::fs::remove_dir_all(dir).ok();
}

/// The ultimate test: import the local project, move one track, export, and the board differs
/// from the original in that track's record alone. With no edit every file is byte-identical.
/// Runs in memory so no copy of the local files is written anywhere.
#[test]
fn corpus_track_move_round_trips() {
    let Some(prj) = cf_altium::corpus_files(&["PrjPcb"]).into_iter().next() else { return };
    let src_dir = prj.parent().unwrap().to_path_buf();
    let mut imp = cf_altium_import::import(&prj).unwrap();

    let (files, r) = cf_altium_import::writeback::render(&imp.project, &prj).unwrap();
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
    let (files, r) = cf_altium_import::writeback::render(&imp.project, &prj).unwrap();
    assert_eq!(r.changed.get("Tracks6"), Some(&1));
    assert_eq!(r.changed.len(), 1);
    assert!(r.added.is_empty() && r.warnings.is_empty(), "{} warnings", r.warnings.len());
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
