//! File > Fabrication Outputs and Assembly Outputs, one output at a time: NC drill, pick and
//! place, netlist and the test point report. Each runs the Output Job's own generator, so the
//! files match what `outjob.run` writes.

use super::design::project_dir;
use super::pdf::document_project;
use crate::{Command, Error, Result, Session, params};
use cf_model::pcb::{Kind, Layer};
use cf_model::Project;
use cf_outjob::{Container, OutJob, Output};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;
use std::path::PathBuf;

pub fn all() -> Vec<&'static Command> {
    vec![&EXPORT_NC_DRILL, &EXPORT_PICK_AND_PLACE, &EXPORT_NETLIST, &TEST_POINT_REPORT]
}

#[derive(Deserialize)]
struct A {
    #[serde(default)]
    board: usize,
    dir: Option<PathBuf>,
    units: Option<String>,
}

/// The folder outputs go to: `dir` (relative to the project's folder), else `Project Outputs`.
fn out_dir(s: &Session, dir: Option<PathBuf>) -> PathBuf {
    let base = s.path.as_deref().map(project_dir).unwrap_or_default();
    match dir {
        Some(d) if d.is_relative() => base.join(d),
        Some(d) => d,
        None => base.join("Project Outputs"),
    }
}

/// Run one output kind through the Output Job runner into `dir`, loose files, no zip.
fn one(project: &Project, board: usize, dir: PathBuf, name: &str, kind: cf_outjob::Kind) -> Result<Value> {
    let mut job = OutJob::new(&project.name);
    job.containers.push(Container { name: name.into(), folder: String::new(), zip: false, outputs: vec![Output::new(name, kind)], extra: Default::default() });
    let report = cf_outjob::run(&job, project, board, &dir, None).map_err(|e| Error::Refused(e.to_string()))?;
    let files: Vec<PathBuf> = report.outputs.iter().flat_map(|o| o.files.iter().map(|f| o.path.join(f))).collect();
    let warnings: Vec<&str> = report.warnings().collect();
    Ok(json!({"dir": dir, "files": files, "warnings": warnings}))
}

cmd!(EXPORT_NC_DRILL, "export.nc_drill", "NC Drill Files", "Write the NC drill files of board `board` (Excellon, plated and non-plated holes in separate files, slots as routed slots) into `dir`, relative to the project's folder; default `Project Outputs`. The same files the Output Job puts in the fabrication zip.", edits: false,
    example: json!({"board": 0, "dir": "Project Outputs"}),
    run: |s, v| {
        let a: A = params("export.nc_drill", v)?;
        let p = document_project(s);
        one(&p, a.board, out_dir(s, a.dir), "NC Drill", cf_outjob::Kind::NcDrill(Default::default()))
    });

cmd!(EXPORT_PICK_AND_PLACE, "export.pick_and_place", "Pick and Place Files", "Write the pick and place file of board `board` (CSV, one line per fitted part: designator, comment, layer, footprint, centre X and Y, rotation, description) for the assembler's machines into `dir`, relative to the project's folder; default `Project Outputs`. `units` is mm (default) or mil. Fab specific layouts (JLCPCB) come from Output Job templates.", edits: false,
    example: json!({"board": 0, "dir": "Project Outputs", "units": "mm"}),
    run: |s, v| {
        let a: A = params("export.pick_and_place", v)?;
        let mut set = cf_outjob::PnpSettings::default();
        set.units = match a.units.as_deref().map(str::to_ascii_lowercase).as_deref() {
            None | Some("mm") => cf_outjob::Units::Mm,
            Some("mil") | Some("mils") => cf_outjob::Units::Mil,
            Some(u) => return Err(Error::Refused(format!("units `{u}` is not mm or mil"))),
        };
        let p = document_project(s);
        one(&p, a.board, out_dir(s, a.dir), "Pick and Place", cf_outjob::Kind::PickAndPlace(set))
    });

cmd!(EXPORT_NETLIST, "export.netlist", "Netlist", "Write the schematic's netlist (each net's name, then its pins as R1-2) into `dir`, relative to the project's folder; default `Project Outputs`. Works with or without a board.", edits: false,
    example: json!({"dir": "Project Outputs"}),
    run: |s, v| {
        let a: A = params("export.netlist", v)?;
        let mut p = document_project(s);
        if p.sheets.is_empty() {
            return Err(Error::Refused("the project has no schematic sheets, so there is no netlist (draw the schematic first)".into()));
        }
        // The runner works per board; a schematic-only project gets an empty one.
        if p.boards.is_empty() {
            p.boards.push(Default::default());
        }
        one(&p, a.board.min(p.boards.len() - 1), out_dir(s, a.dir), "Netlist", cf_outjob::Kind::Netlist(Default::default()))
    });

/// A pad the fixture can probe: every pad of a test point part (designator TP1, TP2, ... or a
/// TestPoint footprint).
fn is_test_point(c: &cf_model::pcb::Component) -> bool {
    let d = c.designator.to_ascii_uppercase();
    (d.starts_with("TP") && d[2..].starts_with(|ch: char| ch.is_ascii_digit())) || c.footprint.name.to_ascii_lowercase().starts_with("testpoint")
}

cmd!(TEST_POINT_REPORT, "reports.test_point_report", "Test Point Report", "Write the test point report of board `board` for the bed-of-nails or flying probe tester: every pad of a test point part (designator TP1, TP2, ... or a TestPoint footprint) with its net, centre X and Y in mm, the side it is probed from (Top, Bottom or Both for through-hole), pad size and hole. Saved as `<project>-TestPoints.csv` in `dir` (relative to the project's folder; default `Project Outputs`). The result also lists the nets with two or more pads that have no test point.", edits: false,
    example: json!({"board": 0, "dir": "Project Outputs"}),
    run: |s, v| {
        let a: A = params("reports.test_point_report", v)?;
        let p = document_project(s);
        let flat = cf_model::panel::flatten_project(&p, a.board).map_err(Error::Refused)?;
        let b = flat.boards.get(a.board).ok_or_else(|| Error::Refused(format!("the project has no board {}", a.board)))?;
        let mm = |n: i64| n as f64 / 1e6;
        let top = Layer::Copper(0);
        let mut rows = vec![];
        let mut probed = std::collections::BTreeSet::new();
        let mut pads_on = std::collections::BTreeMap::<String, usize>::new();
        for c in &b.components {
            for it in &c.footprint.items {
                let Kind::Pad(pad) = &it.kind else { continue };
                let net = it.net.or(pad.net).and_then(|n| b.net_name(n)).unwrap_or("").to_string();
                if !net.is_empty() {
                    *pads_on.entry(net.clone()).or_default() += 1;
                }
                if !is_test_point(c) {
                    continue;
                }
                let at = c.placement.apply(pad.at);
                let side = match (pad.hole.is_some() || pad.layer == Layer::MultiLayer, (pad.layer == top) != c.bottom()) {
                    (true, _) => "Both",
                    (false, true) => "Top",
                    (false, false) => "Bottom",
                };
                let hole = pad.hole.as_ref().map_or(String::new(), |h| format!("{:.3}", mm(h.diameter)));
                if !net.is_empty() {
                    probed.insert(net.clone());
                }
                rows.push((net, c.designator.clone(), pad.name.clone(), mm(at.x), mm(at.y), side, format!("{:.3} x {:.3}", mm(pad.size.x), mm(pad.size.y)), hole));
            }
        }
        rows.sort_by(|x, y| (&x.0, &x.1, &x.2).cmp(&(&y.0, &y.1, &y.2)));
        let mut csv = String::from("Net,Designator,Pad,X (mm),Y (mm),Side,Pad Size (mm),Hole (mm)\n");
        for r in &rows {
            let _ = writeln!(csv, "{},{},{},{:.4},{:.4},{},{},{}", r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7);
        }
        let missing: Vec<&String> = pads_on.iter().filter(|(n, k)| **k >= 2 && !probed.contains(*n)).map(|(n, _)| n).collect();
        let dir = out_dir(s, a.dir);
        std::fs::create_dir_all(&dir).map_err(|e| Error::Refused(format!("could not make {}: {e}", dir.display())))?;
        let name: String = p.name.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
        let path = dir.join(format!("{name}-TestPoints.csv"));
        std::fs::write(&path, &csv).map_err(|e| Error::Refused(format!("could not write {}: {e}", path.display())))?;
        let mut warnings = vec![];
        if rows.is_empty() {
            warnings.push("the board has no test points (place TP parts, designators TP1, TP2, ...)".to_string());
        }
        Ok(json!({"path": path, "test_points": rows.len(), "nets_probed": probed.len(), "nets_without_test_point": missing, "warnings": warnings}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    /// Every Fabrication and Assembly Outputs command writes its file for the LED board.
    #[test]
    fn fab_and_assembly_outputs_of_the_led_board() {
        let dir = std::env::temp_dir().join(format!("cf-fabout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::default();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s.run("project.save", json!({"path": dir.join("led.ccprj")})).unwrap();
        let files = |r: &serde_json::Value| r["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let drill = files(&s.run("export.nc_drill", json!({})).unwrap());
        assert!(!drill.is_empty() && drill.iter().all(|f| f.ends_with(".drl") && f.contains("Project Outputs")), "{drill:?}");
        let pnp = files(&s.run("export.pick_and_place", json!({"dir": "asm"})).unwrap());
        assert_eq!(pnp.len(), 1, "{pnp:?}");
        let text = std::fs::read_to_string(&pnp[0]).unwrap();
        for c in &s.project.boards[0].components {
            assert!(text.contains(&c.designator), "{} missing from the pick and place", c.designator);
        }
        assert!(s.run("export.pick_and_place", json!({"units": "inch"})).unwrap_err().to_string().contains("not mm or mil"));
        let net = files(&s.run("export.netlist", json!({})).unwrap());
        assert!(std::fs::read_to_string(&net[0]).unwrap().contains("GND"));
        // No test points on the LED board: an empty report that says so and names the nets.
        let r = s.run("reports.test_point_report", json!({})).unwrap();
        assert_eq!(r["test_points"], 0);
        assert!(r["warnings"][0].as_str().unwrap().contains("no test points"));
        assert!(r["nets_without_test_point"].as_array().unwrap().iter().any(|n| n == "GND"), "{r}");
        assert!(s.run("export.nc_drill", json!({"board": 4})).unwrap_err().to_string().contains("no board 4"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A TP part's pad is reported with its net, position and side.
    #[test]
    fn a_test_point_part_is_reported() {
        let dir = std::env::temp_dir().join(format!("cf-tp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::default();
        s.run_script(&serde_json::from_str(include_str!("../../../../examples/led-board/design.json")).unwrap()).unwrap();
        s.run("project.save", json!({"path": dir.join("led.ccprj")})).unwrap();
        s.run("pcb.place.footprint", json!({"part": "TP-1.5", "designator": "TP1", "at": ["5mm", "5mm"]})).unwrap();
        let r = s.run("reports.test_point_report", json!({})).unwrap();
        assert_eq!(r["test_points"], 1, "{r}");
        let text = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
        assert!(text.lines().nth(1).unwrap().contains(",1,5.0000,5.0000,Top,"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
