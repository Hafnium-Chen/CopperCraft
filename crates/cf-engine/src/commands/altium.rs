//! Import an Altium project or document into a new native project.

use crate::{Command, Error, params};
use cf_model::{pcb::Kind, sch};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_IMPORT_ALTIUM]
}

cmd!(PROJECT_IMPORT_ALTIUM, "project.import_altium", "Import Altium Project", "Replace the open project with an Altium design: a .PrjPcb (all its schematics and boards, parameters and variants) or a single .SchDoc or .PcbDoc. Components, footprints, pads, copper, polygons (kept as pours with their stored fill), text, nets, classes and rules come across; every object records the Altium file, stream and record it came from. Save it with project.save. `warnings` lists anything that was not imported.", edits: false,
    example: json!({"path": "/path/to/design.PrjPcb"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: std::path::PathBuf }
        let a: A = params("project.import_altium", v)?;
        let imp = cf_altium_import::import(&a.path).map_err(|e| Error::Refused(e.to_string()))?;
        let p = &imp.project;
        let count = |f: fn(&Kind) -> bool| p.boards.iter().map(|b| b.items.iter().filter(|i| f(&i.kind)).count()).sum::<usize>();
        let out = json!({
            "name": p.name,
            "sheets": p.sheets.len(),
            "boards": p.boards.len(),
            "sheet_components": p.sheets.iter().map(|sh| sh.items.iter().filter(|i| matches!(i.kind, sch::Kind::Component(_))).count()).sum::<usize>(),
            "board_components": p.boards.iter().map(|b| b.components.len()).sum::<usize>(),
            "tracks": count(|k| matches!(k, Kind::Track { .. })),
            "vias": count(|k| matches!(k, Kind::Via(_))),
            "pours": count(|k| matches!(k, Kind::Pour(_))),
            "nets": p.boards.iter().map(|b| b.nets.len()).sum::<usize>(),
            "warnings": imp.warnings,
        });
        s.replace(imp.project, None);
        s.dirty = true;
        Ok(out)
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn a_missing_file_is_refused_with_the_path() {
        let mut s = Session::default();
        let e = s.run("project.import_altium", json!({"path": "/nonexistent/x.PrjPcb"})).unwrap_err().to_string();
        assert!(e.contains("x.PrjPcb"), "{e}");
    }

    #[test]
    fn imports_the_corpus_when_present() {
        let Ok(dir) = std::env::var("COPPERCRAFT_CORPUS") else { return };
        let Some(prj) = std::fs::read_dir(dir).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("prjpcb"))) else { return };
        let mut s = Session::default();
        let r = s.run("project.import_altium", json!({"path": prj})).unwrap();
        assert!(r["boards"].as_u64().unwrap() >= 1);
        s.run("pcb.drc", json!({})).unwrap();
    }
}
