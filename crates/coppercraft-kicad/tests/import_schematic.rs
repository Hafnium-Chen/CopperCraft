//! KiCad schematics read by us, with the nets KiCad itself finds in the same files.

mod common;
#[path = "common/page.rs"]
mod page;

use common::*;
use coppercraft_kicad::project::Imported;
use coppercraft_model::sch::{Component, Kind, PartType};
use coppercraft_model::variant::PartRef;
use page::{Page, pin, power, symbol};
use coppercraft_kicad::project::import_project;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Pins = BTreeSet<(String, String)>;

/// The projects of the corpus that have a schematic.
fn corpus() -> Vec<PathBuf> {
    let Some(root) = std::env::var_os("COPPERCRAFT_KICAD_CORPUS") else { return vec![] };
    let only = std::env::var("COPPERCRAFT_KICAD_BOARD").unwrap_or_default();
    let mut out = files_below(Path::new(&root), "kicad_pro");
    out.retain(|p| p.with_extension("kicad_sch").is_file() && p.to_string_lossy().contains(&only));
    out
}

fn files_below(root: &Path, ending: &str) -> Vec<PathBuf> {
    let (mut open, mut out) = (vec![root.to_path_buf()], vec![]);
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                open.push(p);
            } else if p.extension().is_some_and(|x| x == ending) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            copy(&p, &to.join(e.file_name()));
        } else if p.extension().is_some_and(|x| ["kicad_sch", "kicad_pcb", "kicad_pro", "kicad_dru"].iter().any(|k| x == *k)) {
            std::fs::write(to.join(e.file_name()), std::fs::read(&p).unwrap()).unwrap();
        }
    }
}

/// The nets by name. Pins without a part, as of power symbols, are left out by KiCad and here.
fn by_name(nets: impl IntoIterator<Item = (String, Pins)>) -> BTreeMap<String, Pins> {
    nets.into_iter().filter(|(_, p)| !p.is_empty()).collect()
}

/// A name without the words KiCad's files have for some signs.
fn plain(name: &str) -> String {
    [("slash", "/"), ("backslash", "\\"), ("space", " "), ("lt", "<"), ("gt", ">"), ("colon", ":"), ("dblquote", "\"")].iter().fold(name.to_string(), |n, (word, sign)| n.replace(&format!("{{{word}}}"), sign))
}

/// The nets of ours that have parts on them.
fn our_nets(got: &Imported) -> BTreeMap<String, Pins> {
    let list = coppercraft_connect::netlist(&got.project);
    by_name(list.nets.iter().map(|n| (n.name.clone(), n.pins.iter().filter(|p| !p.designator.starts_with('#')).map(|p| (p.designator.clone(), p.pin.clone())).collect())))
}

fn kicad_nets(cli: &Path, sch: &Path, out: &Path) -> BTreeMap<String, Pins> {
    by_name(netlist(cli, sch, out).into_iter().map(|(n, p)| (plain(&n), p.into_iter().collect())))
}

/// What is not the same in the nets of KiCad and ours.
fn apart(kicad: &BTreeMap<String, Pins>, ours: &BTreeMap<String, Pins>) -> (Vec<String>, Vec<String>) {
    let groups = |n: &BTreeMap<String, Pins>| n.iter().map(|(name, p)| (p.clone(), name.clone())).collect::<BTreeMap<_, _>>();
    let (k, o) = (groups(kicad), groups(ours));
    let mut pins: Vec<String> = k.iter().filter(|(p, _)| !o.contains_key(*p)).map(|(p, n)| format!("only KiCad: {n} {p:?}")).collect();
    pins.extend(o.iter().filter(|(p, _)| !k.contains_key(*p)).map(|(p, n)| format!("only ours: {n} {p:?}")));
    let names = k.iter().filter_map(|(p, n)| o.get(p).filter(|m| *m != n).map(|m| format!("{n} is {m} here"))).collect();
    (pins, names)
}

/// KiCad 10 keeps bus aliases in the project file, and `kicad-cli sch upgrade` takes them out of the
/// sheets without putting them there (its window does), so do that first.
fn keep_aliases(dir: &Path, pro: &Path) {
    let mut settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pro).unwrap()).unwrap();
    for sch in files_below(dir, "kicad_sch") {
        let root = coppercraft_kicad::sexpr::parse(&std::fs::read_to_string(sch).unwrap()).unwrap();
        for a in root.find_all("bus_alias") {
            let Some(coppercraft_kicad::sexpr::Node::List(members)) = a.find("members") else { continue };
            settings["schematic"]["bus_aliases"][a.arg(0).unwrap()] = members.iter().skip(1).filter_map(|m| m.text()).collect();
        }
    }
    std::fs::write(pro, settings.to_string()).unwrap();
}

#[test]
fn the_corpus_has_the_nets_kicad_finds() {
    let all = corpus();
    let Some(cli) = kicad_cli().filter(|_| !all.is_empty()) else {
        return eprintln!("SKIPPED: needs kicad-cli and COPPERCRAFT_KICAD_CORPUS");
    };
    let (mut nets, mut failed) = (0, vec![]);
    for pro in &all {
        let dir = temp_dir("nets");
        copy(pro.parent().unwrap(), &dir);
        keep_aliases(&dir, &dir.join(pro.file_name().unwrap()));
        for sch in files_below(&dir, "kicad_sch") {
            run(&cli, &["sch", "upgrade", sch.to_str().unwrap()]);
        }
        for pcb in files_below(&dir, "kicad_pcb") {
            run(&cli, &["pcb", "upgrade", pcb.to_str().unwrap()]);
        }
        let what = pro.display().to_string();
        let here = dir.join(pro.file_name().unwrap());
        let start = std::time::Instant::now();
        let got = match import_project(&here) {
            Ok(got) => got,
            Err(e) => {
                failed.push(format!("{what}: {e}"));
                continue;
            }
        };
        let took = start.elapsed();
        let (kicad, ours) = (kicad_nets(&cli, &here.with_extension("kicad_sch"), &dir.join("k.net")), our_nets(&got));
        let (pins, names) = apart(&kicad, &ours);
        nets += kicad.len();
        println!("{what}: {} nets, {} sheets, {took:?}, {} groups differ, {} names differ", kicad.len(), got.project.sheets.len(), pins.len(), names.len());
        got.warnings.iter().filter(|w| !w.contains(".kicad_pcb") && !w.starts_with("3D model")).for_each(|w| println!("    warning: {w}"));
        pins.iter().chain(&names).take(12).for_each(|s| println!("    {s}"));
        if !pins.is_empty() || !names.is_empty() {
            failed.push(format!("{what}: {} groups, {} names", pins.len(), names.len()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    println!("projects compared {}, nets {nets}", all.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

fn library() -> Vec<String> {
    vec![
        symbol("R", "", &[(0, pin("passive", 0.0, "~", "1", "") + &pin("passive", 4.0, "~", "2", ""))]),
        symbol("TWO", "", &[
            (1, pin("input", 0.0, "IN", "1", "") + &pin("output", 4.0, "OUT", "2", "(alternate \"TX\" bidirectional line)")),
            (2, pin("input", 0.0, "IN", "3", "") + &pin("no_connect", 4.0, "NC", "4", "")),
            (0, pin("power_in", 6.0, "VDD", "[5-6,EP]", "") + &pin("power_in", 8.0, "HID", "8", "(hide yes)")),
        ]),
        power("VCC", ""),
        power("LOC", " local"),
    ]
}

/// A project with one of most things: two uses of a sheet, one inside another, buses, two-unit
/// parts, power symbols, parts that are not fitted and a variant.
fn everything(dir: &Path) -> PathBuf {
    let (mut top, mut ch, mut deep) = (Page::new(), Page::new(), Page::new());
    let a = top.sheet("One", "sub/ch.kicad_sch", (30.0, 10.0), "", &["IN", "D[0..1]", "USB{DP DM}"]);
    let b = top.sheet("Two", "sub/ch.kicad_sch", (30.0, 20.0), "(dnp yes)", &["IN", "D[0..1]", "USB{DP DM}"]);
    let c = ch.sheet("Deep", "deep.kicad_sch", (30.0, 10.0), "", &["X"]);
    let root = format!("/{}", top.id);
    let (one, two) = (format!("{root}/{a}"), format!("{root}/{b}"));
    let (one_deep, two_deep) = (format!("{one}/{c}"), format!("{two}/{c}"));
    let r = |p: &mut Page, at, more: &str, uses: &[(&str, &str, &str)]| {
        p.part("R", at, 1, more, uses);
    };

    // A value of a part and its variant; a part that is never fitted; one that is not in the BOM.
    let value = "(property \"Value\" \"10k\" (at 0 0 0) (effects (font (size 1.27 1.27)))) (property \"MPN\" \"RC-${VALUE}\" (at 0 0 0) (hide yes) (effects (font (size 1.27 1.27))))";
    r(&mut top, (10.0, 5.0), value, &[(&root, "R1", "(variant (name \"Lite\") (field (name \"Value\") (value \"47k\")))")]);
    r(&mut top, (14.0, 5.0), "(dnp yes)", &[(&root, "R2", "(variant (name \"Lite\") (dnp no))")]);
    r(&mut top, (18.0, 5.0), "(in_bom no)", &[(&root, "R3", "(variant (name \"Lite\") (dnp yes))")]);
    // The buses of the two uses, joined place by place under other names.
    top.wire((26.0, 11.0), (30.0, 11.0)).label("label", "GO/1", (26.0, 11.0), 0);
    top.wire((26.0, 21.0), (30.0, 21.0)).label("global_label", "Go/1", (26.0, 21.0), 180);
    top.line("bus", (26.0, 12.0), (30.0, 12.0)).label("label", "E[4..5]", (26.0, 12.0), 0);
    top.line("bus", (26.0, 23.0), (30.0, 23.0)).label("label", "V{PAIR}", (26.0, 23.0), 0);
    top.line("bus", (26.0, 13.0), (30.0, 13.0));
    r(&mut top, (6.0, 12.0), "", &[(&root, "R4", "")]);
    top.label("label", "E5", (6.0, 12.0), 0);
    r(&mut top, (6.0, 14.0), "", &[(&root, "R5", "")]);
    top.label("label", "V.DM", (6.0, 14.0), 0);
    // A part of two units and its shared supply pins; VCC is on every sheet and LOC on this one.
    top.part("TWO", (6.0, 30.0), 1, &format!("(pin \"2\" (uuid \"{}\") (alternate \"TX\"))", page::uuid()), &[(&root, "U1", "")]);
    top.part("TWO", (20.0, 30.0), 2, "", &[(&root, "U1", "")]);
    top.part("VCC", (12.0, 30.0), 1, "", &[(&root, "#PWR01", "")]).part("VCC", (26.0, 30.0), 1, "", &[(&root, "#PWR02", "")]);
    top.wire((24.0, 30.0), (24.0, 33.0));
    top.part("LOC", (6.0, 30.0), 1, "", &[(&root, "#PWR03", "")]).part("LOC", (20.0, 30.0), 1, "", &[(&root, "#PWR04", "")]);
    top.add(&format!("(no_connect (at 25.4 76.2) (uuid \"{}\"))", page::uuid()));
    // Only drawn.
    top.add(&format!("(text \"several\\nlines\" (exclude_from_sim no) (at 20 100 0) (effects (font (size 2.54 2.54)) (justify left bottom)) (uuid \"{}\"))", page::uuid()));
    top.add(&format!("(text \"Up ${{SHEETNAME}}\" (exclude_from_sim no) (at 20 120 90) {} (uuid \"{}\"))", page::FONT, page::uuid()));
    top.add(&format!("(text_box \"boxed\" (exclude_from_sim no) (at 40 100 0) (size 20 10) (margins 1 1 1 1) (stroke (width 0) (type solid)) (fill (type none)) {} (uuid \"{}\"))", page::FONT, page::uuid()));
    top.add(&format!("(rule_area (polyline (pts (xy 40 120) (xy 60 120) (xy 60 130) (xy 40 120)) (stroke (width 0) (type dash)) (fill (type none)) (uuid \"{}\")))", page::uuid()));
    top.add(&format!("(arc (start 80 100) (mid 85 95) (end 90 100) (stroke (width 0.5) (type dot)) (fill (type none)) (uuid \"{}\"))", page::uuid()));
    top.add(&format!("(global_label \"FAST\" (shape output) (at 5.08 40.64 0) {} (uuid \"{}\") (property \"Netclass\" \"Quick\" (at 0 0 0) {}))", page::FONT, page::uuid(), page::FONT));
    r(&mut top, (2.0, 16.0), "", &[(&root, "R6", "")]);

    r(&mut ch, (10.0, 10.0), "", &[(&one, "R10", ""), (&two, "R20", "")]);
    r(&mut ch, (10.0, 12.0), "", &[(&one, "R11", ""), (&two, "R21", "")]);
    r(&mut ch, (10.0, 14.0), "", &[(&one, "R12", ""), (&two, "R22", "")]);
    ch.label("hierarchical_label", "IN", (10.0, 10.0), 180).label("label", "D1", (10.0, 12.0), 0).label("label", "USB.DM", (10.0, 14.0), 0);
    ch.line("bus", (4.0, 20.0), (8.0, 20.0)).label("hierarchical_label", "D[0..1]", (4.0, 20.0), 180);
    ch.line("bus", (4.0, 22.0), (8.0, 22.0)).label("hierarchical_label", "USB{DP DM}", (4.0, 22.0), 180);
    ch.wire((26.0, 11.0), (30.0, 11.0));
    r(&mut ch, (22.0, 11.0), "", &[(&one, "R13", ""), (&two, "R23", "")]);
    r(&mut deep, (10.0, 10.0), "", &[(&one_deep, "R14", ""), (&two_deep, "R24", "")]);
    deep.label("hierarchical_label", "X", (10.0, 10.0), 180).part("VCC", (14.0, 10.0), 1, "", &[(&one_deep, "#PWR05", ""), (&two_deep, "#PWR06", "")]);

    std::fs::create_dir_all(dir.join("sub")).unwrap();
    top.save(&dir.join("p.kicad_sch"), &library());
    ch.save(&dir.join("sub/ch.kicad_sch"), &library());
    deep.save(&dir.join("sub/deep.kicad_sch"), &library());
    let pro = dir.join("p.kicad_pro");
    std::fs::write(&pro, "{\"schematic\": {\"bus_aliases\": {\"PAIR\": [\"DP\", \"DM\"]}, \"variants\": [{\"name\": \"Lite\"}]}}").unwrap();
    pro
}

fn part<'a>(got: &'a Imported, name: &str) -> &'a Component {
    got.project.sheets.iter().flat_map(|s| s.items.iter()).find_map(|i| if let Kind::Component(c) = &i.kind { Some(c).filter(|c| c.designator == name) } else { None }).unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn a_schematic_of_everything_is_read() {
    let dir = temp_dir("everything");
    let got = import_project(&everything(&dir)).unwrap();
    let p = &got.project;
    assert_eq!(p.sheets.iter().map(|s| s.file.as_str()).collect::<Vec<_>>(), ["p.kicad_sch", "ch.kicad_sch", "deep.kicad_sch"]);

    let r1 = part(&got, "R1");
    let param = |c: &Component, n: &str| coppercraft_model::param(&c.params, n).unwrap_or("").to_string();
    assert_eq!((param(r1, "Value"), param(r1, "MPN")), ("10k".into(), "RC-10k".into()));
    let shown: Vec<&str> = r1.shown.iter().flatten().map(|s| s.name.as_str()).collect();
    assert_eq!(shown, ["Designator", "Value"]);
    assert_eq!(part(&got, "R3").attrs.kind, PartType::StandardNoBom);
    let u1 = part(&got, "U1");
    assert_eq!((u1.part, u1.part_count), (1, 2));
    assert_eq!(u1.symbol.pins.iter().map(|p| p.number.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5", "6", "EP", "8"]);
    assert_eq!(u1.symbol.pins[1].name, "TX");

    let names = |v: &str| {
        let v = p.variants.iter().find(|x| x.name == v).unwrap();
        let mut out: Vec<String> = v.not_fitted.iter().map(|r| if let PartRef::Legacy(d) = r { d.clone() } else { panic!("{r:?}") }).collect();
        out.sort();
        out.join(" ")
    };
    assert_eq!(names("KiCad"), "R2 R20 R21 R22 R23 R24");
    assert_eq!(names("Lite"), "R20 R21 R22 R23 R24 R3");
    assert_eq!(p.variants.iter().find(|v| v.name == "Lite").unwrap().overrides.iter().map(|o| o.1.value.as_str()).collect::<Vec<_>>(), ["47k"]);

    let kinds = |k: fn(&Kind) -> bool| p.sheets[0].items.iter().filter(|i| k(&i.kind)).count();
    assert_eq!(kinds(|k| matches!(k, Kind::TextFrame(_))), 2);
    assert_eq!(kinds(|k| matches!(k, Kind::Text(t) if t.text == "Up Root" && t.angle == 90.0)), 1);
    assert_eq!(kinds(|k| matches!(k, Kind::Blanket(_))), 1);
    assert_eq!(kinds(|k| matches!(k, Kind::ParameterSet(s) if s.params[0].value == "Quick")), 1);
    assert_eq!(kinds(|k| matches!(k, Kind::Shape(_))), 1);

    let ours = our_nets(&got);
    let on = |d: &str, pin: &str| ours.iter().find(|n| n.1.contains(&(d.into(), pin.into()))).unwrap_or_else(|| panic!("no {d}.{pin}")).0.as_str();
    assert_eq!([on("R10", "1"), on("R20", "1"), on("R11", "1"), on("R4", "1"), on("R22", "1"), on("R5", "1")], ["/GO/1", "Go/1", "/E5", "/E5", "/V.DM", "/V.DM"]);
    assert_eq!([on("U1", "EP"), on("U1", "8"), on("R24", "2"), on("U1", "1"), on("U1", "4")], ["VCC", "HID", "VCC", "/LOC", "unconnected-(U1B-NC-Pad4)"]);

    let told = |what: &str| got.warnings.iter().any(|w| w.contains(what));
    assert!(told("there is no board p.kicad_pcb"), "{:?}", got.warnings);
    assert!(told("a power symbol that names a net on its own sheet only is a net label here (LOC and 1 more)"), "{:?}", got.warnings);
    assert_eq!(got.warnings.len(), 2, "{:?}", got.warnings);

    let Some(cli) = kicad_cli() else { return eprintln!("SKIPPED the comparison with KiCad: needs kicad-cli") };
    let (pins, names) = apart(&kicad_nets(&cli, &dir.join("p.kicad_sch"), &dir.join("k.net")), &ours);
    assert!(pins.is_empty() && names.is_empty(), "{pins:#?} {names:#?}");
}

#[test]
fn a_joint_only_we_make_is_told() {
    let dir = temp_dir("joint");
    let mut top = Page::new();
    let root = format!("/{}", top.id);
    top.part("R", (10.0, 10.0), 1, "", &[(&root, "R1", "")]).part("R", (10.0, 20.0), 1, "", &[(&root, "R2", "")]);
    top.wire((14.0, 10.0), (20.0, 10.0)).wire((14.0, 20.0), (17.0, 20.0)).wire((17.0, 20.0), (17.0, 10.0));
    top.save(&dir.join("p.kicad_sch"), &library());
    let got = import_project(&dir.join("p.kicad_sch")).unwrap();
    assert!(got.warnings.iter().any(|w| w.contains("without a junction") && w.contains("43.18 mm, 25.4 mm")), "{:?}", got.warnings);
}

#[test]
fn a_sheet_outside_the_project_keeps_only_its_name() {
    let dir = temp_dir("outside");
    let home = dir.join("design");
    for d in [&home, &dir.join("shared")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (mut top, mut sub) = (Page::new(), Page::new());
    top.sheet("Sub", "../shared/sub.kicad_sch", (10.0, 10.0), "", &[]);
    top.sheet("Own", "sub.kicad_sch", (20.0, 10.0), "", &[]);
    top.save(&home.join("p.kicad_sch"), &[]);
    sub.wire((10.0, 10.0), (20.0, 10.0)).save(&dir.join("shared/sub.kicad_sch"), &[]);
    sub.save(&home.join("sub.kicad_sch"), &[]);
    let got = import_project(&home.join("p.kicad_sch")).unwrap();
    let from: std::collections::BTreeSet<&str> = got.project.sheets.iter().flat_map(|s| &s.items).filter_map(|i| i.origin.as_ref()).map(|o| o.file.as_str()).collect();
    assert_eq!(from.into_iter().collect::<Vec<_>>(), ["p.kicad_sch", "sub 2.kicad_sch", "sub.kicad_sch"]);
}

#[test]
fn sheets_that_cannot_be_opened_are_refused_or_told() {
    let dir = temp_dir("sheets");
    let (mut top, mut sub) = (Page::new(), Page::new());
    top.sheet("Sub", "sub.kicad_sch", (10.0, 10.0), "", &[]);
    top.sheet("Gone", "gone.kicad_sch", (20.0, 10.0), "", &[]);
    top.save(&dir.join("p.kicad_sch"), &[]);
    sub.save(&dir.join("sub.kicad_sch"), &[]);
    let got = import_project(&dir.join("p.kicad_sch")).unwrap();
    assert!(got.warnings.iter().any(|w| w.contains("the sheet Gone opens gone.kicad_sch, which is not there")), "{:?}", got.warnings);
    sub.sheet("Top", "p.kicad_sch", (10.0, 10.0), "", &[]);
    sub.save(&dir.join("sub.kicad_sch"), &[]);
    let e = import_project(&dir.join("p.kicad_sch")).err().unwrap();
    assert!(e.contains("p.kicad_sch opens itself"), "{e}");
    let old = std::fs::read_to_string(dir.join("p.kicad_sch")).unwrap().replace("20260306", "20230121");
    std::fs::write(dir.join("p.kicad_sch"), old).unwrap();
    let e = import_project(&dir.join("p.kicad_sch")).err().unwrap();
    assert!(e.contains("KiCad 7 or older") && e.contains("open it in KiCad 10, save it"), "{e}");
}
