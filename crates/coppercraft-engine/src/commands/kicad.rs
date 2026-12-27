//! Open a KiCad project, and export the whole project as a KiCad 10 project.

use crate::{Command, Error, params};
use super::contribute::clean::stock_model;
use serde::Deserialize;
use serde_json::json;
use std::path::{Component, Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&PROJECT_IMPORT_KICAD, &EXPORT_KICAD]
}

/// Where to read the 3D model that a board in `dir` names. One relative to the project that leads out
/// of its folder stays relative, which is not read.
fn model_file(dir: &Path, file: &str, env: &dyn Fn(&str) -> Option<PathBuf>) -> String {
    let own = file.strip_prefix("${KIPRJMOD}").map(|r| r.trim_start_matches(['/', '\\']));
    if own.is_none() && file.starts_with("${") {
        if let Some((name, rest)) = file.strip_prefix("${").and_then(|p| p.split_once('}')) {
            if name != "KIPRJMOD" && !stock_model(file) {
                if let Some(folder) = env(name).filter(|f| f.is_dir()) {
                    let rest = rest.trim_start_matches(['/', '\\']).replace('\\', "/");
                    let inside = Path::new(&rest).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
                    if inside {
                        return folder.join(rest).to_string_lossy().into_owned();
                    }
                }
            }
        }
        return file.into();
    }
    // A full path from Windows is not one on the other systems.
    if own.is_none() && (Path::new(file).is_absolute() || file.as_bytes().get(1) == Some(&b':')) {
        if Path::new(file).exists() {
            return file.into();
        }
        let name = file.rsplit(['/', '\\', ':']).next().unwrap_or_default();
        let mut found = std::iter::once(dir.to_path_buf())
            .chain(["3d", "3dmodels", "models", "packages3D", "libs"].map(|d| dir.join(d)))
            .map(|d| d.join(name))
            .filter(|p| p.is_file());
        return match (found.next(), found.next()) {
            (Some(p), None) => p.to_string_lossy().into_owned(),
            _ => file.into(),
        };
    }
    let rest = own.unwrap_or(file).replace('\\', "/");
    let inside = Path::new(&rest).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if inside { dir.join(rest).to_string_lossy().into_owned() } else { format!("./{rest}") }
}

cmd!(PROJECT_IMPORT_KICAD, "project.import_kicad", "Import KiCad Project", "Replace the open project with a KiCad 8, 9 or 10 project: give its .kicad_pro, .kicad_pcb, top .kicad_sch or its folder. The sheets come across with their hierarchy, repeated sheets (each use keeps its own designators), symbols and fields, labels, buses, drawings, pictures and variants, and the nets are those KiCad finds, with its names: the project is set to the KiCad net scope (sch.set_net_scope). From the board the layer stack, nets, net classes, design rules (from the .kicad_pro and .kicad_dru), footprints with their 3D models, tracks, arcs, vias, zones (kept as pours with their stored fill), drawings, text, dimensions and board outline come across; every object records the KiCad file and uuid it came from. The KiCad files are not changed. Save it with project.save; sch.design.make_schematic_library then puts its parts in the project's own library. Parts open in the editor are closed without saving; `parts_closed` lists them. `warnings` lists what differs from the KiCad project or was not imported: read it before ordering; `info` lists notes that need no action. An agent attached to the open window is refused while there is unsaved work, unless it adds `\"discard_unsaved\": true`.", edits: false, effect: Replaces,
    example: json!({"path": "/path/to/design.kicad_pro"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: std::path::PathBuf }
        let a: A = params("project.import_kicad", v)?;
        let mut imp = coppercraft_kicad::project::import_project(&a.path).map_err(Error::Refused)?;
        // KiCad's own models are found by their variable; the others go with the design. One that is
        // not there keeps its file name alone, as its folder tells of the computer it was on.
        let dir = std::mem::take(&mut imp.dir);
        fn name(file: &str) -> &str {
            file.rsplit(['/', '\\', ':']).next().unwrap_or_default()
        }
        let env = |var: &str| std::env::var_os(var).map(PathBuf::from);
        let missing = super::part_3d::embed_named(&mut imp.project, |file| (!stock_model(file)).then(|| model_file(&dir, file, &env)));
        for body in imp.project.boards.iter_mut().flat_map(|b| &mut b.components).flat_map(|c| &mut c.footprint.bodies) {
            if !stock_model(&body.file) {
                body.file = name(&body.file).to_string();
            }
        }
        if !missing.is_empty() {
            let mut names: Vec<&str> = missing.iter().map(|f| name(f)).collect();
            names.sort_unstable();
            names.dedup();
            let more = if names.len() > 5 { ", ..." } else { "" };
            imp.warnings.push(format!("{} 3D models could not be read as STEP files, so 3D shows those parts without them: {}{more}", missing.len(), names[..names.len().min(5)].join(", ")));
        }
        Ok(super::imported::show(s, imp.project, &imp.warnings, &imp.info))
    });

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

    #[test]
    fn a_kicad_project_opens_as_a_new_design_and_a_wrong_file_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("coppercraft-open-kicad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.step"), "ISO-10303-21;\nEND-ISO-10303-21;\n").unwrap();
        let model = |file: &str| format!("(model \"{file}\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))");
        let board = format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
              (footprint \"L:R\" (layer \"F.Cu\") (uuid \"a\") (at 10 10) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\") (uuid \"b\"))
                (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"VIN\") (uuid \"c\")) {} {} {})
              (segment (start 10 10) (end 12 10) (width 0.2) (layer \"F.Cu\") (net \"VIN\") (uuid \"d\"))
              (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"e\")))",
            model("${KIPRJMOD}/mine.step"), model("${KIPRJMOD}/gone.step"), model("${KICAD10_3DMODEL_DIR}/X.3dshapes/X.step")
        );
        std::fs::write(dir.join("Demo.kicad_pcb"), &board).unwrap();
        std::fs::write(dir.join("Demo.kicad_pro"), "{}").unwrap();
        let mut s = crate::session();
        let r = s.run("project.import_kicad", json!({"path": dir})).unwrap();
        assert_eq!((&r["name"], &r["boards"], &r["board_components"], &r["tracks"], &r["nets"]), (&json!("Demo"), &json!(1), &json!(1), &json!(1), &json!(1)), "{r}");
        assert!(s.dirty && s.path.is_none());
        let bodies = &s.project.boards[0].components[0].footprint.bodies;
        assert!(bodies[0].model.is_some() && bodies[0].file.is_empty() && s.project.models.len() == 1);
        assert!(bodies[1].model.is_none() && bodies[1].file == "gone.step" && bodies[2].file.starts_with("${KICAD10_3DMODEL_DIR}"));
        let said: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(|w| w.as_str()).filter(|w| w.contains("STEP")).collect();
        assert!(said.len() == 1 && said[0].starts_with("1 3D models") && said[0].contains("gone.step"), "{said:?}");
        assert_eq!(std::fs::read_to_string(dir.join("Demo.kicad_pcb")).unwrap(), board);

        let text = serde_json::to_string(&s.project).unwrap();
        assert!(!text.contains(dir.file_name().unwrap().to_str().unwrap()), "the design holds the folder it came from");
        s.run("project.save_as", json!({"path": dir.join("ours")})).unwrap();
        let mut again = crate::session();
        again.run("project.open", json!({"path": s.path})).unwrap();
        assert!(again.project.boards == s.project.boards, "a saved import opens as it was, with where each object came from");

        let before = s.project.clone();
        std::fs::write(dir.join("Demo.kicad_pcb"), &board[..board.len() / 2]).unwrap();
        for (file, says) in [("Demo.kicad_pro", "damaged"), ("none.kicad_pcb", "not there"), ("mine.step", ".kicad_pro")] {
            let e = s.run("project.import_kicad", json!({"path": dir.join(file)})).unwrap_err().to_string();
            assert!(e.contains(says), "{file}: {e}");
            assert!(s.project == before, "{file}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// A model that is read goes with the design; of one that is not, only the file name does.
    #[test]
    fn the_folders_of_3d_models_stay_out_of_the_design() {
        let top = std::env::temp_dir().join(format!("coppercraft-kicad-models-{}", std::process::id()));
        let dir = top.join("board");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in ["board/sub/a.step", "board/sub/b.step", "board/sub/c.step", "outside.step"] {
            std::fs::write(top.join(f), format!("ISO-10303-21;\n/* {f} */\nEND-ISO-10303-21;\n")).unwrap();
        }
        let whole = dir.join("sub/c.step").to_string_lossy().replace('\\', "/");
        let read = ["sub/a.step", "${KIPRJMOD}/sub/b.step", &whole];
        let not = [
            "/Users/ann/Private Client/m0.step", "C:\\Users\\ann\\Private Client\\m1.step", "\\\\server\\Private Client\\m2.step", "~/Private Client/m3.step",
            "${ANNS_MODELS}/Private Client/m4.step", "${KICAD10_3DMODEL_DIR}/../Private Client/m5.step", "${KIPRJMOD}/Private Client/m6.step", "Private Client/m7.step",
            "../outside.step", "${KIPRJMOD}/../outside.step", "sub/../../outside.step", "..\\outside.step",
        ];
        let models: String = read.iter().chain(&not).map(|f| format!("(model \"{}\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))", f.replace('\\', "\\\\"))).collect();
        std::fs::write(dir.join("Demo.kicad_pcb"), format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
              (footprint \"L:R\" (layer \"F.Cu\") (uuid \"a\") (at 10 10) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\") (uuid \"b\")) {models}))"
        )).unwrap();
        let mut s = crate::session();
        s.run("project.import_kicad", json!({"path": dir.join("Demo.kicad_pcb")})).unwrap();
        let bodies = &s.project.boards[0].components[0].footprint.bodies;
        assert!(bodies.len() == read.len() + not.len() && bodies[..read.len()].iter().all(|b| b.model.is_some() && b.file.is_empty()));
        let names: Vec<&str> = bodies[read.len()..].iter().map(|b| b.file.as_str()).collect();
        assert_eq!(names, ["m0.step", "m1.step", "m2.step", "m3.step", "m4.step", "m5.step", "m6.step", "m7.step", "outside.step", "outside.step", "outside.step", "outside.step"]);
        assert!(bodies[read.len()..].iter().all(|b| b.model.is_none()));
        s.run("project.save_as", json!({"path": top.join("ours")})).unwrap();
        let saved = s.path.clone().unwrap();
        let mut boards = 0;
        for f in std::fs::read_dir(saved.parent().unwrap()).unwrap().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "ccpcb")) {
            let text = std::fs::read_to_string(&f).unwrap();
            boards += 1;
            for no in ["Private Client", "ann", "server", "ANNS_MODELS", "KIPRJMOD", "..", "coppercraft-kicad-models"] {
                assert!(!text.contains(no), "{no} is in the saved board");
            }
        }
        assert_eq!(boards, 1);
        std::fs::remove_dir_all(top).ok();
    }

    /// A sheet with two resistors in a row, the second in another footprint.
    fn two_resistors() -> String {
        let pin = |n: u8, x: i32, turn: i32| format!("(pin passive line (at {x} 0 {turn}) (length 1.27) (name \"~\") (number \"{n}\"))");
        let part = |r: &str, x: f64, footprint: &str| format!("(symbol (lib_id \"L:R\") (at {x} 50.8 0) (unit 1) (in_bom yes) (on_board yes) (dnp no) (uuid \"s{r}\") (property \"Reference\" \"{r}\" (at 0 0 0)) (property \"Value\" \"1k\" (at 0 0 0)) (property \"Footprint\" \"L:{footprint}\" (at 0 0 0)) (instances (project \"Demo\" (path \"/top\" (reference \"{r}\") (unit 1)))))");
        let label = |x: f64, name: &str| format!("(global_label \"{name}\" (shape input) (at {x} 50.8 0) (uuid \"g{x}\"))");
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (uuid \"top\") (paper \"A4\")
              (lib_symbols (symbol \"L:R\" (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0)) (property \"Value\" \"R\" (at 0 0 0)) (symbol \"R_1_1\" {} {})))
              {} {} {} {} {} (sheet_instances (path \"/\" (page \"1\"))))",
            pin(1, 0, 0), pin(2, 10, 180), part("R1", 50.8, "R_0402"), part("R2", 60.8, "R_0603"), label(50.8, "VIN"), label(60.8, "MID"), label(70.8, "VIN")
        )
    }

    #[test]
    fn an_imported_board_already_matches_its_sheets() {
        let dir = std::env::temp_dir().join(format!("coppercraft-kicad-in-step-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let part = |r: &str, name: &str, x: i32, rest: &str| format!(
            "(footprint \"L:{name}\" (layer \"F.Cu\") (uuid \"f{r}{x}\") (at {x} 10) {rest} (property \"Reference\" \"{r}\" (at 0 0) (layer \"F.SilkS\") (uuid \"r{r}{x}\")) (property \"Value\" \"1k\" (at 0 0) (layer \"F.Fab\") (uuid \"v{r}{x}\"))"
        );
        let pad = |n: u8, x: f64, net: &str| format!("(pad \"{n}\" smd rect (at {x} 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{net}\") (uuid \"p{n}{x}{net}\"))");
        let board = format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
              {} {} {}) {} {} {}) {} {}) {} (attr board_only exclude_from_pos_files exclude_from_bom)))",
            part("R1", "R_0402", 5, "(path \"/sR1\")"), pad(1, -0.5, "VIN"), pad(2, 0.5, "MID"),
            part("R2", "R_0603", 10, "(path \"/sR2\")"), pad(1, -0.8, "MID"), pad(2, 0.8, "VIN"),
            part("H1", "Hole", 15, ""), pad(1, 0.0, "VIN"),
            part("REF**", "Logo", 18, "")
        );
        std::fs::write(dir.join("Demo.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("Demo.kicad_sch"), two_resistors()).unwrap();
        std::fs::write(dir.join("Demo.kicad_pro"), "{}").unwrap();
        let mut s = crate::session();
        let r = s.run("project.import_kicad", json!({"path": dir})).unwrap();
        assert_eq!((&r["sheets"], &r["board_components"]), (&json!(1), &json!(4)), "{r}");
        let up = s.run("pcb.update_from_schematic", json!({"preview": true})).unwrap();
        assert_eq!((&up["changes"], &up["no_footprint"], &up["warnings"]), (&json!([]), &json!([]), &json!([])), "{up}");
        let was = s.project.boards[0].clone();
        s.run("pcb.update_from_schematic", json!({})).unwrap();
        assert!(s.project.boards[0].components == was.components, "the hole and the logo stay, with their nets");

        // KiCad's global labels are repeated, and their shape is not a direction.
        let erc = s.run("sch.erc", json!({})).unwrap();
        let kinds: Vec<&str> = erc["violations"].as_array().unwrap().iter().filter_map(|v| v["kind"].as_str()).collect();
        assert!(!kinds.iter().any(|k| ["duplicate_ports", "similar_objects", "connection_problem"].contains(k)), "{kinds:?}");

        // One symbol in two footprints is two parts of the project's library.
        s.run("project.save_as", json!({"path": dir.join("ours")})).unwrap();
        s.run("sch.design.make_schematic_library", json!({})).unwrap();
        let mut own: Vec<&str> = s.library.parts.iter().filter(|p| s.project_parts.contains(&p.id)).map(|p| p.footprint.name.as_str()).collect();
        own.sort_unstable();
        assert_eq!(own, ["R_0402", "R_0603"]);
        s.run("project.save", json!({})).unwrap();
        let mut again = crate::session();
        again.run("project.open", json!({"path": s.path})).unwrap();
        assert!(again.project.boards == s.project.boards && again.project.sheets == s.project.sheets);
        std::fs::remove_dir_all(dir).ok();
    }

    fn model_tag(file: &str, extra: &str) -> String {
        format!("(model \"{file}\" {extra} (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))")
    }

    fn board_with_models(models: &[String]) -> String {
        let parts: String = models.iter().enumerate().map(|(i, m)| format!(
            "(footprint \"L:P{i}\" (layer \"F.Cu\") (uuid \"u{i}\") (at {} 10) (property \"Reference\" \"R{}\" (at 0 0) (layer \"F.SilkS\") (uuid \"v{i}\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"p{i}\")) {m})",
            10 * (i + 1), i + 1
        )).collect();
        format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {parts})")
    }

    #[test]
    fn model_file_expands_variables_and_finds_files_in_the_project() {
        let dir = std::env::temp_dir().join(format!("coppercraft-kicad-model-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(dir.join("3d")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        let env = |name: &str| (name == "MY_MODELS").then(|| elsewhere.clone());
        assert_eq!(std::path::PathBuf::from(super::model_file(&dir, "${MY_MODELS}/a.step", &env)), elsewhere.join("a.step"));
        assert_eq!(super::model_file(&dir, "${MY_MODELS}/../a.step", &env), "${MY_MODELS}/../a.step");
        assert_eq!(super::model_file(&dir, "${OTHER}/a.step", &env), "${OTHER}/a.step");
        assert_eq!(super::model_file(&dir, "${KICAD8_3DMODEL_DIR}/R.3dshapes/R.step", &env), "${KICAD8_3DMODEL_DIR}/R.3dshapes/R.step");
        let inside = dir.join("elsewhere/a.step").to_string_lossy().into_owned();
        std::fs::write(dir.join("elsewhere/a.step"), "x").unwrap();
        assert_eq!(super::model_file(&dir, &inside, &env), inside);
        std::fs::write(dir.join("file.step"), "x").unwrap();
        let not_folder = |name: &str| (name == "A_FILE").then(|| dir.join("file.step"));
        assert_eq!(super::model_file(&dir, "${A_FILE}/a.step", &not_folder), "${A_FILE}/a.step");
        std::fs::write(dir.join("3d/found.step"), "x").unwrap();
        let gone = dir.join("missing/found.step").to_string_lossy().into_owned();
        assert_eq!(std::path::PathBuf::from(super::model_file(&dir, &gone, &env)), dir.join("3d/found.step"));
        assert_eq!(std::path::PathBuf::from(super::model_file(&dir, "C:\\Users\\me\\found.step", &env)), dir.join("3d/found.step"));
        std::fs::write(dir.join("found.step"), "x").unwrap();
        assert_eq!(super::model_file(&dir, &gone, &env), gone);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn hidden_and_embedded_models_are_said_once_by_reason() {
        let dir = std::env::temp_dir().join(format!("coppercraft-kicad-hidden-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let board = board_with_models(&[
            model_tag("one.step", "(hide yes)"),
            model_tag("two.step", "(hide yes)"),
            model_tag("kicad-embed://in.step", ""),
        ]);
        std::fs::write(dir.join("Demo.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("Demo.kicad_pro"), "{}").unwrap();
        let mut s = crate::session();
        let r = s.run("project.import_kicad", json!({"path": dir})).unwrap();
        let said: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        let why: Vec<&str> = said.iter().copied().filter(|w| w.contains("3D models were left out")).collect();
        assert_eq!(why.len(), 2, "{why:?}");
        let hidden = why.iter().copied().find(|w| w.contains("hidden")).unwrap();
        assert!(hidden.contains("they are hidden in KiCad") && hidden.contains("one.step") && hidden.contains("two.step"), "{hidden}");
        let embedded = why.iter().copied().find(|w| w.contains("embedded")).unwrap();
        assert!(embedded.contains("they are embedded in the KiCad file") && embedded.contains("in.step"), "{embedded}");
        assert!(!said.iter().any(|w| w.contains("could not be read as STEP")), "{said:?}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn models_outside_the_folder_stay_out_and_absolute_ones_are_found() {
        let top = std::env::temp_dir().join(format!("coppercraft-kicad-model-search-{}", std::process::id()));
        let dir = top.join("board");
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::create_dir_all(dir.join("3d")).unwrap();
        let step = "ISO-10303-21;\nEND-ISO-10303-21;\n";
        for f in ["board/lib/inside.step", "board/3d/found.step", "outside.step"] {
            std::fs::write(top.join(f), step).unwrap();
        }
        let quoted = |p: &std::path::Path| p.to_string_lossy().replace('\\', "\\\\");
        let inside = quoted(&dir.join("lib/inside.step"));
        let gone = quoted(&top.join("nowhere/found.step"));
        let abs_outside = quoted(&top.join("nowhere/outside.step"));
        let board = board_with_models(&[
            model_tag(&inside, ""),
            model_tag(&gone, ""),
            model_tag("../outside.step", ""),
            model_tag(&abs_outside, ""),
            model_tag(&quoted(&top.join("nowhere/zeta.step")), ""),
            model_tag(&quoted(&top.join("nowhere/alpha.step")), ""),
        ]);
        std::fs::write(dir.join("Demo.kicad_pcb"), board).unwrap();
        std::fs::write(dir.join("Demo.kicad_pro"), "{}").unwrap();
        let mut s = crate::session();
        let r = s.run("project.import_kicad", json!({"path": dir})).unwrap();
        for r in ["R1", "R2"] {
            let b = s.project.boards[0].components.iter().find(|c| c.designator == r).unwrap().footprint.bodies.first().unwrap();
            assert!(b.model.is_some() && b.file.is_empty(), "{r}");
        }
        let b = s.project.boards[0].components.iter().find(|c| c.designator == "R3").unwrap().footprint.bodies.first().unwrap();
        assert!(b.model.is_none() && b.file == "outside.step");
        assert_eq!(s.project.models.len(), 2);
        let said: Vec<&str> = r["warnings"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        let missing: Vec<&str> = said.iter().copied().filter(|w| w.contains("could not be read as STEP")).collect();
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].starts_with("Demo.kicad_pcb: 4 3D models") && missing[0].ends_with(": alpha.step, outside.step, zeta.step"), "{}", missing[0]);
        std::fs::remove_dir_all(top).ok();
    }
}
