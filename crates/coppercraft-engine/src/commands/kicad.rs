//! Export the whole project as a KiCad 10 project.

use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&EXPORT_KICAD]
}

cmd!(EXPORT_KICAD, "export.kicad", "KiCad Project", "Write the project into `dir` as a KiCad 10 project: .kicad_pro, schematics (a repeated sheet is one file with references for each channel; parts not fitted in the active variant are marked Do Not Populate), boards (with pours, nets, and every 3D model at its own offset, rotation and scale: the STEP files go in `<name>.3dshapes`, and standard chip footprints with none use KiCad's own), a footprint and symbol library, and a .kicad_dru for design rules. Each board after the first gets a .kicad_pro of its own for its net classes and rules, and libraries listed by a KiCad project already in `dir` stay listed. `unmapped_rules` lists design rules KiCad cannot express and `warnings` lists panels, which are written without the boards on them, and what it could not write (copper, mask, sheet pictures, a part not fitted in only some channels of a repeated sheet) and the nets KiCad will join or leave apart (signal harnesses, names used by more than one net, hidden pins), naming the parts and nets (nothing is dropped silently). Refused while a polygon pour is out of date (repour first). Refused when the Altium import could not hold a pad, via or hole of a board (pcb.drc lists them as import_loss), as the copper or holes would be wrong: start from the original Altium project, or give `export_anyway: true` to write them as they are, with those in `warnings`. A relative `dir` is taken from the project's folder (or the working folder when unsaved). `list` gives each file written with its size and whether it replaces one in `dir`, and with `preview: true` nothing is written and `dir` is not made.", edits: false, effect: Files,
    example: json!({"dir": "kicad", "name": "MyBoard"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { dir: std::path::PathBuf, #[serde(default)] name: String, #[serde(default)] export_anyway: bool, #[serde(default)] preview: bool }
        let a: A = params("export.kicad", v)?;
        let dir = match (&s.path, a.dir.is_relative()) {
            (Some(p), true) => (if p.is_dir() { p.clone() } else { p.parent().map(|d| d.to_path_buf()).unwrap_or_default() }).join(&a.dir),
            _ => a.dir.clone(),
        };
        let name = if a.name.is_empty() { s.project.name.clone() } else { a.name };
        // Every board is checked before the first file is written.
        for (i, b) in s.project.boards.iter().enumerate() {
            // KiCad plots the stored fill, so an old one would be copper on the fab files.
            if let Some(why) = coppercraft_pour::out_of_date(&s.project, i) {
                return Err(Error::Refused(why));
            }
            // KiCad would draw a via on a layer the stack lacks as going right through.
            coppercraft_gerber::check_vias(b).map_err(Error::Refused)?;
        }
        let not_held: Vec<String> = s.project.boards.iter().flat_map(|b| b.not_held.iter().cloned()).collect();
        super::bom_checks::stop_copper(&not_held, a.export_anyway)?;
        let project = coppercraft_model::panel::with_text(&s.project, true);
        let (mut f, list) = super::staged::export(&dir, &["sym-lib-table", "fp-lib-table"], a.preview, |out| {
            coppercraft_kicad::write_project(&project, out, &name).map_err(|e| format!("could not write the KiCad project to {}: {e}", dir.display()))
        })?;
        // KiCad has no embedded boards: a panel is written with its outline and rails alone.
        for b in s.project.boards.iter().filter(|b| !b.arrays.is_empty()) {
            let mut boards: Vec<String> = b.arrays.iter().map(|a| format!("`{}`", a.child)).collect();
            boards.sort();
            boards.dedup();
            f.warnings.push(format!("panel `{}` is written without the boards on it ({}): order the panel from export.gerbers or outjob.run instead", b.name, boards.join(", ")));
        }
        f.warnings.extend(super::padvia::kicad_pads_warning(&s.project));
        let base = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut out = json!({
            "dir": dir,
            "project": base(&f.project),
            "boards": f.boards.iter().map(|p| base(p)).collect::<Vec<_>>(),
            "schematics": f.schematics.iter().map(|p| base(p)).collect::<Vec<_>>(),
            "rules": f.rules.as_deref().map(base),
            "unmapped_rules": f.unmapped_rules,
            "warnings": f.warnings,
            "list": list,
        });
        if a.preview {
            out["preview"] = json!(true);
        }
        Ok(out)
    });

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn exports_a_board_and_reports_the_files() {
        let mut s = crate::session();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let dir = std::env::temp_dir().join(format!("coppercraft-export-kicad-{}", std::process::id()));
        let r = s.run("export.kicad", json!({"dir": dir, "name": "Demo"})).unwrap();
        assert_eq!(r["project"], "Demo.kicad_pro");
        assert_eq!(r["boards"][0], "Demo.kicad_pcb");
        assert!(dir.join("Demo.kicad_pcb").exists());
        std::fs::remove_dir_all(dir).ok();
    }
}
