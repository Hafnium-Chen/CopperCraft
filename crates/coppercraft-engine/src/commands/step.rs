//! STEP export of the assembled board: the laminate with its holes and every fitted part's body
//! as solid B-reps, for a mechanical CAD tool to check fit in an enclosure.

use super::design::project_dir;
use super::objects::variant_or_active;
use super::pdf::document_project;
use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&EXPORT_STEP]
}

#[derive(Deserialize)]
struct A {
    #[serde(default)]
    board: usize,
    path: Option<PathBuf>,
    variant: Option<String>,
}

cmd!(EXPORT_STEP, "export.step", "STEP 3D Model", "Write the assembled board `board` as one STEP file (AP214, millimetres, Z up with the board's bottom face at z = 0): the laminate with its holes and slots, and a coloured solid for every fitted component's body (`variant` decides which parts are fitted: default the active variant, \"\" for the base design), named by designator. Bodies match the 3D view: they are built from each footprint's body outline, courtyard or pads, and a part's own 3D model is not exported yet (the warnings count them). Mechanical CAD tools read it to check fit in an enclosure. `path` is a .step or .stp file or a folder, relative to the project's folder; default `Project Outputs/<project>-3D.step`.", edits: false,
    example: json!({"board": 0, "path": "Project Outputs"}),
    run: |s, v| {
        let a: A = params("export.step", v)?;
        let p = coppercraft_model::panel::flatten_project(&document_project(s), a.board).map_err(Error::Refused)?;
        let variant = variant_or_active(&p, a.variant);
        let mut warnings = vec![];
        let step = coppercraft_outjob::step::write(&p, a.board, variant.as_deref(), &coppercraft_outjob::ipc2581::now(), &mut warnings).map_err(Error::Refused)?;
        let base = s.path.as_deref().map(project_dir).unwrap_or_default();
        let path = match a.path {
            Some(p) if p.is_relative() => base.join(p),
            Some(p) => p,
            None => base.join("Project Outputs"),
        };
        let is_file = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"));
        let path = if is_file { path } else { path.join(format!("{}-3D.step", p.name)) };
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| Error::Refused(format!("could not make {}: {e}", d.display())))?;
        }
        std::fs::write(&path, &step).map_err(|e| Error::Refused(format!("could not write {}: {e}", path.display())))?;
        Ok(json!({"path": path, "bytes": step.len(), "solids": step.matches("MANIFOLD_SOLID_BREP(").count(), "variant": variant, "warnings": warnings}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn step_of_the_led_board() {
        let dir = std::env::temp_dir().join(format!("coppercraft-step-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::default();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s.run("project.save", json!({"path": dir.join("led.ccprj")})).unwrap();
        let r = s.run("export.step", json!({})).unwrap();
        let path = std::path::PathBuf::from(r["path"].as_str().unwrap());
        assert!(path.ends_with(format!("Project Outputs/{}-3D.step", s.project.name)), "{path:?}");
        let x = std::fs::read_to_string(&path).unwrap();
        assert!(x.starts_with("ISO-10303-21;") && x.contains("MANIFOLD_SOLID_BREP('Board'"));
        for c in &s.project.boards[0].components {
            assert!(x.contains(&format!("MANIFOLD_SOLID_BREP('{}'", c.designator)) || x.contains(&format!("MAPPED_ITEM('{}'", c.designator)), "{}", c.designator);
        }
        assert!(r["solids"].as_u64().unwrap() > 1);
        assert!(s.run("export.step", json!({"board": 3})).unwrap_err().to_string().contains("no board 3"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
