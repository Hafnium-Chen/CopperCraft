//! Files that are damaged, odd or not what they say, each made here.

use super::{Imported, import_project};
use coppercraft_model::pcb::{Kind, Layer};
use coppercraft_model::geom::pt;
use coppercraft_model::rules::RuleKind;
use std::path::PathBuf;

const LAYERS: &str = "(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (5 \"F.SilkS\" user) (7 \"B.SilkS\" user) (25 \"Edge.Cuts\" user))";
const OUTLINE: &str = "(gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"00000000-0000-4000-8000-00000000000e\"))";

fn board(version: u32, body: &str) -> String {
    format!("(kicad_pcb\n (version {version})\n (generator \"test\")\n (general (thickness 1.6))\n {LAYERS}\n {OUTLINE}\n {body}\n)\n")
}

fn dir() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("coppercraft-kicad-odd-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// What opening `files` gives, asked for by the first one's name.
fn open(files: &[(&str, &str)]) -> Result<Imported, String> {
    let d = dir();
    for (name, text) in files {
        std::fs::write(d.join(name), text).unwrap();
    }
    let r = import_project(&d.join(files[0].0));
    std::fs::remove_dir_all(&d).ok();
    r
}

fn one(body: &str) -> Imported {
    open(&[("b.kicad_pcb", &board(20_260_206, body))]).unwrap()
}

fn warned(r: &Imported, what: &str) -> bool {
    r.warnings.iter().any(|w| w.contains(what))
}

fn refused(files: &[(&str, &str)], what: &[&str]) {
    let e = open(files).unwrap_err();
    assert!(what.iter().all(|w| e.contains(w)), "{e}");
}

#[test]
fn versions_are_told_apart() {
    refused(&[("b.kicad_pcb", &board(20_221_018, ""))], &["b.kicad_pcb", "KiCad 7 or older", "open it in KiCad 10, save it"]);
    for (version, says) in [(20_240_108, "KiCad 8"), (20_241_229, "KiCad 9")] {
        let r = open(&[("b.kicad_pcb", &board(version, ""))]).unwrap();
        assert!(r.info.iter().any(|i| i.contains(says)), "{:?}", r.info);
    }
    assert!(warned(&open(&[("b.kicad_pcb", &board(20_991_231, ""))]).unwrap(), "newer KiCad"));
}

#[test]
fn a_file_cut_short_is_refused() {
    let whole = board(20_260_206, "(segment\n (start 1 1)\n (end 5 1)\n (width 0.2)\n (layer \"F.Cu\")\n (net \"A\")\n (uuid \"00000000-0000-4000-8000-000000000001\")\n)");
    let ends: Vec<usize> = whole.match_indices('\n').map(|(i, _)| i + 1).collect();
    // The last line end is the whole file.
    for end in &ends[..ends.len() - 1] {
        refused(&[("b.kicad_pcb", &whole[..*end])], &["b.kicad_pcb is damaged", "backup"]);
    }
    refused(&[("b.kicad_pcb", "")], &["damaged"]);
    refused(&[("b.kicad_pcb", "(footprint \"x\")")], &["is not a KiCad board"]);
    refused(&[("b.kicad_pcb", "(kicad_pcb (version 20260206))")], &["no copper layers"]);
    let good = board(20_260_206, "");
    refused(&[("b.kicad_pcb", &good), ("b.kicad_pro", "{\"board\": {")], &["b.kicad_pro is damaged"]);
    refused(&[("b.kicad_pcb", &good), ("b.kicad_dru", "(version 1)\n(rule \"a\" (constraint clearance (min 1mm))")], &["b.kicad_dru is damaged", "Custom Rules"]);
}

#[test]
fn what_is_not_a_project_is_refused_with_what_to_give() {
    refused(&[("old.pro", "")], &["KiCad 5 or older"]);
    refused(&[("a.txt", "")], &["give its .kicad_pro, .kicad_pcb or top .kicad_sch file"]);
    refused(&[("a.kicad_pro", "{}")], &["neither a board (a.kicad_pcb) nor a schematic (a.kicad_sch)", "put them back"]);
    let d = dir();
    assert!(import_project(&d).unwrap_err().contains("holds no .kicad_pro"));
    for n in ["a", "b"] {
        std::fs::write(d.join(n).with_extension("kicad_pro"), "{}").unwrap();
    }
    assert!(import_project(&d).unwrap_err().contains("holds 2 KiCad projects"));
    std::fs::remove_file(d.join("b.kicad_pro")).unwrap();
    std::fs::write(d.join("a.kicad_pcb"), board(20_260_206, "")).unwrap();
    assert_eq!(import_project(&d).unwrap().project.boards.len(), 1);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn objects_with_one_id_are_told_apart() {
    let track = |y: i32| format!("(segment (start 1 {y}) (end 5 {y}) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"00000000-0000-4000-8000-000000000001\"))");
    let r = one(&format!("{}{}", track(1), track(2)));
    assert!(warned(&r, "same KiCad id"), "{:?}", r.warnings);
    let mut of: Vec<_> = r.project.boards[0].items.iter().map(|i| i.origin.clone().unwrap()).collect();
    assert_eq!(of.len(), 2);
    assert!(of.iter().all(|o| o.file == "b.kicad_pcb"));
    of.dedup();
    assert_eq!(of.len(), 2, "two tracks have the same origin");
}

#[test]
fn arcs_that_are_nearly_lines_or_points_keep_their_ends() {
    let arc = |mid: &str, end: &str, n: u32| format!("(arc (start 5 5) (mid {mid}) (end {end}) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"00000000-0000-4000-8000-00000000000{n}\"))");
    let r = one(&[arc("7 5", "9 5", 1), arc("7 5.000001", "9 5", 2), arc("5 5", "5 5", 3), arc("5 5", "9 5", 4)].concat());
    let b = &r.project.boards[0];
    assert_eq!(b.items.len(), 4, "{:?}", r.warnings);
    for i in &b.items {
        let (a, z) = match &i.kind {
            Kind::Track { a, b, .. } => (*a, *b),
            Kind::Arc { arc, .. } => (arc.start_point(), arc.end_point()),
            _ => panic!("not a track"),
        };
        let near = |p: coppercraft_model::geom::Point, q: coppercraft_model::geom::Point| (p - q).length() < 1_000.0;
        let ends = [pt(5_000_000, -5_000_000), pt(9_000_000, -5_000_000)];
        assert!(ends.iter().any(|e| near(a, *e)) && ends.iter().any(|e| near(z, *e)), "{:?}", i.kind);
    }
}

#[test]
fn net_names_lose_their_escapes() {
    let r = one("(segment (start 1 1) (end 5 1) (width 0.2) (layer \"F.Cu\") (net \"/IO{slash}SDA\") (uuid \"00000000-0000-4000-8000-000000000001\"))");
    assert_eq!(r.project.boards[0].nets[0].name, "/IO/SDA");
}

#[test]
fn a_mask_kicad_would_thin_out_is_told_to_the_fab() {
    let r = one("(setup (pad_to_mask_clearance 0) (solder_mask_min_width 0.25))");
    let b = &r.project.boards[0];
    let rule = b.rules.iter().find(|r| r.kind() == RuleKind::MinimumSolderMaskSliver).unwrap();
    assert_eq!(rule.length("MINSOLDERMASKWIDTH").unwrap().0, 250_000);
    assert!(b.not_held.iter().any(|n| n.contains("narrower than 0.25 mm")), "{:?}", b.not_held);
}

#[test]
fn a_board_is_not_held_to_limits_kicad_does_not_set() {
    let pro = |hole: f64| format!("{{\"net_settings\": {{\"classes\": [{{\"name\": \"Default\", \"clearance\": 0.2}}]}}, \"board\": {{\"design_settings\": {{\"rules\": {{\"min_hole_clearance\": {hole}}}}}}}}}");
    let r = open(&[("b.kicad_pcb", &board(20_260_206, "")), ("b.kicad_pro", &pro(0.25))]).unwrap();
    let length = |kind: RuleKind, key: &str| r.project.boards[0].rules.iter().find(|r| r.kind() == kind).and_then(|r| r.length(key)).map(|l| l.0);
    assert_eq!((length(RuleKind::ComponentClearance, "GAP"), length(RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH")), (Some(0), Some(0)));
    assert!(warned(&r, "from copper to holes"));
    assert!(!warned(&open(&[("b.kicad_pcb", &board(20_260_206, "")), ("b.kicad_pro", &pro(0.2))]).unwrap(), "from copper to holes"));
}

#[test]
fn parts_keep_their_side_and_a_text_upside_down_is_told() {
    let part = "(footprint \"lib:X\" (layer \"B.Cu\") (uuid \"00000000-0000-4000-9000-000000000001\") (at 10 5 90) (property \"Reference\" \"R1\" (at 0 0 90) (layer \"B.SilkS\") (uuid \"00000000-0000-4000-9000-000000000002\") (effects (font (size 1 1)) (justify mirror))) (attr smd dnp) (pad \"1\" smd rect (at 2 0 90) (size 1 2) (layers \"B.Cu\" \"B.Mask\") (net \"A\") (uuid \"00000000-0000-4000-9000-000000000003\")))";
    let text = "(gr_text \"UP\" (at 5 5 180) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000009\") (effects (font (size 1 1) (thickness 0.15))))";
    let r = one(&format!("{part}{text}"));
    let b = &r.project.boards[0];
    let c = &b.components[0];
    assert!(c.placement.mirror && c.designator == "R1");
    let place = coppercraft_shapes::Place::of(c);
    let pad = c.footprint.items.iter().find_map(|i| if let Kind::Pad(p) = &i.kind { Some(p) } else { None }).unwrap();
    // Two along the part's X, turned a quarter: up the page.
    assert_eq!((place.p(pad.at), pad.layer), (pt(10_000_000, -3_000_000), Layer::Copper(0)));
    assert!(warned(&r, "upside down"), "{:?}", r.warnings);
    assert_eq!(r.project.variants.iter().map(|v| v.not_fitted.len()).sum::<usize>(), 1);
}
