//! Import an Altium project or document into a new native project, and write it back.

use crate::{Command, Error, params};
use cf_model::{pcb::Kind, sch};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_IMPORT_ALTIUM, &EXPORT_ALTIUM]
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
        s.altium_source = Some(a.path);
        s.dirty = true;
        Ok(out)
    });

cmd!(EXPORT_ALTIUM, "export.altium", "Altium Project", "Write the design back as Altium files into the folder `dir`, starting from the Altium originals it was imported from (`source`, default the file given to project.import_altium). Only what was edited changes: an untouched board comes back byte for byte, a moved track changes only that track's record. Written back on boards: tracks, arcs, vias and fills (position, size, layer, net), pads (position, size, shape, net, name, mask and paste expansion), texts (position, height, stroke, layer, net), component moves and rotations with everything they own, deleted primitives, and new free tracks, arcs and vias. On sheets: parts moved, rotated or mirrored with their designators and parameter values, wires, buses, junctions, net labels, power ports, ports, texts and sheet symbols with their entries, deleted objects (with what they own), and new wires, labels, ports, power ports, texts and copies of parts already on the sheet. The project file is copied unchanged. `warnings` lists edits that could not be written back. A relative `dir` is taken from the project's folder (or the working folder when unsaved).", edits: false,
    example: json!({"dir": "altium-out"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { dir: std::path::PathBuf, #[serde(default)] source: Option<std::path::PathBuf> }
        let a: A = params("export.altium", v)?;
        let Some(source) = a.source.or_else(|| s.altium_source.clone()) else {
            return Err(Error::Refused("this project was not imported from Altium in this session; give `source`, the original .PrjPcb or .PcbDoc, so only your edits are written into it".into()));
        };
        let dir = match (&s.path, a.dir.is_relative()) {
            (Some(p), true) => (if p.is_dir() { p.clone() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() }).join(&a.dir),
            _ => a.dir.clone(),
        };
        let r = cf_altium_import::writeback::export(&s.project, &source, &dir).map_err(|e| Error::Refused(format!("could not write the Altium files: {e}")))?;
        Ok(json!({ "dir": dir, "files": r.files, "changed": r.changed, "added": r.added, "deleted": r.deleted, "warnings": r.warnings }))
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
    fn export_without_an_altium_source_says_how_to_fix_it() {
        let mut s = Session::default();
        let e = s.run("export.altium", json!({"dir": std::env::temp_dir()})).unwrap_err().to_string();
        assert!(e.contains("source"), "{e}");
        let e = s.run("export.altium", json!({"dir": std::env::temp_dir(), "source": "/nonexistent/x.PcbDoc"})).unwrap_err().to_string();
        assert!(e.contains("x.PcbDoc"), "{e}");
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
