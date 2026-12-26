//! KiCad schematics read by us, with the nets KiCad itself finds in the same files.

mod common;

use common::*;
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

/// What is not the same in the nets of KiCad and ours.
fn apart(kicad: &BTreeMap<String, Pins>, ours: &BTreeMap<String, Pins>) -> (Vec<String>, Vec<String>) {
    let groups = |n: &BTreeMap<String, Pins>| n.iter().map(|(name, p)| (p.clone(), name.clone())).collect::<BTreeMap<_, _>>();
    let (k, o) = (groups(kicad), groups(ours));
    let mut pins: Vec<String> = k.iter().filter(|(p, _)| !o.contains_key(*p)).map(|(p, n)| format!("only KiCad: {n} {p:?}")).collect();
    pins.extend(o.iter().filter(|(p, _)| !k.contains_key(*p)).map(|(p, n)| format!("only ours: {n} {p:?}")));
    let names = k.iter().filter_map(|(p, n)| o.get(p).filter(|m| *m != n).map(|m| format!("{n} is {m} here"))).collect();
    (pins, names)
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
        let kicad = by_name(netlist(&cli, &here.with_extension("kicad_sch"), &dir.join("k.net")).into_iter().map(|(n, p)| (plain(&n), p.into_iter().collect())));
        let list = coppercraft_connect::netlist(&got.project);
        let ours = by_name(list.nets.iter().map(|n| (n.name.clone(), n.pins.iter().filter(|p| !p.designator.starts_with('#')).map(|p| (p.designator.clone(), p.pin.clone())).collect())));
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
