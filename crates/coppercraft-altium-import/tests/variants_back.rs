//! Variants made or changed here reach the .PrjPcb (#621), and the lines of parts that did not
//! change stay as they were. Hand-made projects, and public ones when `COPPERCRAFT_CORPUS` names
//! their folder.

use coppercraft_altium_import::import;
use coppercraft_altium_import::writeback::{render, render_new};
use coppercraft_connect::variants::view;
use coppercraft_model::sch::{Component, Item, Kind, Sheet};
use coppercraft_model::{Id, Param, PartRef, Project, StoredVariant, Variant};
use std::path::{Path, PathBuf};

fn part(id: u64, designator: &str) -> Item {
    let c = Component { designator: designator.into(), part: 1, part_count: 1, placement: Default::default(), symbol: Default::default(), lib_ref: "Res".into(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None, attrs: Default::default() };
    Item { id: Id(id), origin: None, style: Default::default(), kind: Kind::Component(c) }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc-variants-{}-{name}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Write `files` to `dir` and give the project file.
fn save(files: Vec<(String, Vec<u8>)>, dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let prj = dir.join(&files[0].0);
    for (f, bytes) in files {
        let to = dir.join(f);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    prj
}

fn of(name: &str) -> PartRef {
    PartRef::Legacy(name.into())
}

fn set(d: &str, name: &str, value: &str) -> (PartRef, Param) {
    (of(d), Param { name: name.into(), value: value.into() })
}

/// A sheet with R1 to R4 and variants `Lite` and `Full`.
fn design() -> Project {
    let mut p = Project::new("P");
    p.sheets.push(Sheet { id: Id(1), name: "Top".into(), file: "Top.SchDoc".into(), items: (1..5).map(|k| part(10 + k, &format!("R{k}")).into()).collect(), ..Default::default() }.into());
    p.variants.push(StoredVariant { name: "Lite".into(), not_fitted: vec![of("R1"), of("R2")], overrides: vec![set("R3", "LibReference", "ResBig"), set("R3", "Value", "22k"), set("R4", "Value", "1k")], ..Default::default() });
    p.variants.push(StoredVariant { name: "Full".into(), ..Default::default() });
    coppercraft_connect::variants::load(&mut p);
    p
}

fn seen(p: &Project) -> Vec<Variant> {
    p.variants.iter().map(|v| Variant { active: false, ..view(p, Some(&v.name), None).unwrap() }).collect()
}

/// The lines of a project file by variant section.
fn lines(prj: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(prj).unwrap();
    let mut inside = false;
    text.lines().filter(|l| {
        if l.starts_with('[') {
            inside = l.starts_with("[ProjectVariant");
        }
        inside
    }).map(str::to_string).collect()
}

#[test]
fn variants_are_in_a_new_project() {
    let p = design();
    let (files, report) = render_new(&p).unwrap();
    assert!(report.warnings.len() == 1 && report.warnings[0].contains("R3 in Lite (ResBig)"), "{:?}", report.warnings);
    let prj = save(files, &folder("new"));
    assert_eq!(seen(&import(&prj).unwrap().project), seen(&p));
    let l = lines(&prj);
    assert!(l[1].starts_with("UniqueID=") && l[1].len() == 45, "{}", l[1]);
    assert!(l.contains(&"VariationCount=3".to_string()) && l.contains(&"ParamVariationCount=2".to_string()), "{l:#?}");
    let r1 = l.iter().find(|l| l.contains("Designator=R1|")).unwrap();
    assert!(r1.starts_with("Variation1=Designator=R1|UniqueId=\\") && r1.ends_with("|Kind=1|AlternatePart= "), "{r1}");
}

#[test]
fn only_the_lines_of_changed_parts_change() {
    let src = save(render_new(&design()).unwrap().0, &folder("in"));
    // Altium keeps more in a line than we read, and lines of parts that are fitted.
    let text = std::fs::read_to_string(&src).unwrap().replace("Kind=1|", "Kind=1|Extra=7|").replace("ParameterCount=0", "ParameterCount=0\r\nMore=1") + "\r\n[OutputGroup1]\r\nOutputVariantName1=Lite\r\n";
    std::fs::write(&src, &text).unwrap();
    let mut p = import(&src).unwrap().project;
    let (same, report) = render(&p, &src).unwrap();
    assert!(report.warnings.is_empty() && same[0].1 == text.as_bytes(), "{:?}", report.warnings);

    // R2 is fitted now, R4 has another value, R1 stays, and a variant is renamed.
    let was = lines(&src);
    let v = &mut p.variants[0];
    v.not_fitted.remove(1);
    v.overrides.iter_mut().find(|(r, _)| r.was() == "R4").unwrap().1.value = "2k".into();
    let to = save(render(&p, &src).unwrap().0, &folder("edit"));
    let (now, back) = (lines(&to), import(&to).unwrap().project);
    assert_eq!(seen(&back), seen(&p));
    let lost: Vec<&String> = was.iter().filter(|l| !now.contains(l)).collect();
    assert!(lost.iter().all(|l| ["VariationCount=3", "R2", "R3|", "VariantValue=1k"].iter().any(|k| l.contains(k))), "{lost:#?}\n{now:#?}");
    assert!(now.iter().any(|l| l.contains("Designator=R1|") && l.contains("Extra=7")));

    // Renamed: the outputs made of it follow, and nothing else changes.
    let mut p = import(&src).unwrap().project;
    p.variants[0].name = "Light".into();
    let out = render(&p, &src).unwrap().0;
    assert_eq!(String::from_utf8(out[0].1.clone()).unwrap(), text.replace("Description=Lite", "Description=Light").replace("Name1=Lite", "Name1=Light"));
    // Deleted and added.
    p.variants.remove(0);
    p.variants.push(StoredVariant { name: "Größe".into(), not_fitted: vec![of("R4")], ..Default::default() });
    coppercraft_connect::variants::load(&mut p);
    let to = save(render(&p, &src).unwrap().0, &folder("other"));
    let back = import(&to).unwrap().project;
    assert_eq!(seen(&back), seen(&p));
    assert_eq!(back.variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Full", "Größe"]);
}

#[test]
fn a_renamed_part_is_renamed_in_its_variants() {
    let src = save(render_new(&design()).unwrap().0, &folder("rename"));
    let mut p = import(&src).unwrap().project;
    for i in &mut p.sheets[0].items {
        let mut it = (**i).clone();
        if let Kind::Component(c) = &mut it.kind && let Some(n) = c.designator.strip_prefix('R') {
            c.designator = format!("R10{n}");
        }
        *i = it.into();
    }
    let to = save(render(&p, &src).unwrap().0, &folder("renamed"));
    let now = lines(&to);
    assert!(now.iter().any(|l| l.contains("Designator=R101|")) && now.contains(&"ParamDesignator1=R103".to_string()) && !now.iter().any(|l| l.contains("=R1|") || l.ends_with("=R3")), "{now:#?}");
    assert_eq!(seen(&import(&to).unwrap().project), seen(&p));
}

/// R3 and R4, which only a name ties to their parameters, swap names, and R1 is deleted.
#[test]
fn swapped_names_and_a_deleted_part_are_followed() {
    let src = save(render_new(&design()).unwrap().0, &folder("swap"));
    let mut p = import(&src).unwrap().project;
    p.sheets[0].items.retain(|i| !matches!(&i.kind, Kind::Component(c) if c.designator == "R1"));
    for i in &mut p.sheets[0].items {
        let mut it = (**i).clone();
        if let Kind::Component(c) = &mut it.kind {
            c.designator = match c.designator.as_str() { "R3" => "R4".into(), "R4" => "R3".into(), d => d.into() };
        }
        *i = it.into();
    }
    let to = save(render(&p, &src).unwrap().0, &folder("swapped"));
    let (now, back) = (lines(&to), import(&to).unwrap().project);
    assert!(!now.iter().any(|l| l.contains("=R1|")) && now.contains(&"VariationCount=2".to_string()), "{now:#?}");
    assert_eq!(seen(&back), seen(&p));
    let values = &seen(&back)[0].overrides;
    assert!(values.iter().any(|(d, q)| d == "R4" && q.value == "22k") && values.iter().any(|(d, q)| d == "R3" && q.value == "1k"), "{values:?}");
}

#[test]
fn what_a_line_cannot_hold_is_named() {
    let mut p = design();
    p.variants[0].overrides[1].1.value = "a|b".into();
    let (files, report) = render_new(&p).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("Value of R3 in variant Lite")), "{:?}", report.warnings);
    assert!(!String::from_utf8_lossy(&files[0].1).contains("a|b"));
}

/// Public projects: untouched they keep every byte, and one part more that is not fitted is one
/// line more in each variant. Only counts are printed.
#[test]
fn corpus_variants_take_an_edit() {
    for prj in coppercraft_altium::corpus_files(&["PrjPcb"]) {
        let mut p = import(&prj).unwrap().project;
        let bytes = std::fs::read(&prj).unwrap();
        assert!(render(&p, &prj).unwrap().0[0].1 == bytes, "an untouched project file changed");
        let off: Vec<String> = seen(&p).into_iter().flat_map(|v| v.not_fitted).collect();
        let Some(d) = p.sch_components().map(|(_, c)| c.designator.clone()).find(|d| d.starts_with('R') && !off.contains(d)) else { continue };
        let n = p.variants.len();
        for v in &mut p.variants {
            v.not_fitted.push(of(&d));
        }
        p.variants.push(StoredVariant { name: "One more".into(), not_fitted: vec![of(&d)], ..Default::default() });
        coppercraft_connect::variants::load(&mut p);
        let dir = folder("corpus");
        let to = save(render(&p, &prj).unwrap().0, &dir);
        let back = import(&to).unwrap().project;
        assert!(seen(&back) == seen(&p), "the variants read back differ");
        for b in 0..p.boards.len() {
            for v in &p.variants {
                let of = |p: &Project| view(p, Some(&v.name), Some(&p.boards[b])).map(|v| (v.not_fitted, v.overrides));
                assert!(of(&back) == of(&p), "a board's variant read back differs");
            }
        }
        let count = |b: &[u8]| String::from_utf8_lossy(b).lines().count();
        println!("{n} variants and a new one, {} lines before and {} after", count(&bytes), count(&std::fs::read(&to).unwrap()));
        _ = std::fs::remove_dir_all(&dir);
    }
}
