//! Editing an Output Job file: turn its outputs on or off, as the Enabled checkbox in Altium's
//! OutJob editor. The .ccoutjob is a project file, not part of the design, so this is not undoable.

use super::design::project_dir;
use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::json;

pub fn all() -> Vec<&'static Command> {
    vec![&OUTJOB_ENABLE]
}

cmd!(OUTJOB_ENABLE, "outjob.enable", "Enable Output", "Turn one output of an Output Job file on or off: a disabled output is skipped by outjob.run. `job` is the .ccoutjob (relative to the project folder), `output` is \"Container/Output\" or an output name that only one container has.", edits: false,
    example: json!({"job": "JLCPCB.ccoutjob", "output": "Assembly/Assembly Drawing", "enabled": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { job: std::path::PathBuf, output: String, enabled: bool }
        let a: A = params("outjob.enable", v)?;
        let path = match s.path.as_deref() { Some(p) if a.job.is_relative() => project_dir(p).join(&a.job), _ => a.job.clone() };
        let text = std::fs::read_to_string(&path).map_err(|e| Error::Refused(format!("could not read {}: {e} (add one with project.add_template)", path.display())))?;
        let mut job = cf_outjob::OutJob::parse(&text).map_err(|e| Error::Refused(format!("{}: {e}", path.display())))?;
        let want = a.output.trim();
        let (c_want, o_want) = want.split_once('/').map_or((None, want), |(c, o)| (Some(c.trim()), o.trim()));
        let found: Vec<(usize, usize)> = job.containers.iter().enumerate().flat_map(|(ci, c)| c.outputs.iter().enumerate().map(move |(oi, o)| (ci, oi, c, o)))
            .filter(|(_, _, c, o)| o.name.eq_ignore_ascii_case(o_want) && c_want.is_none_or(|w| c.name.eq_ignore_ascii_case(w)))
            .map(|(ci, oi, _, _)| (ci, oi)).collect();
        let names = || job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| format!("{}/{}", c.name, o.name))).collect::<Vec<_>>().join(", ");
        let (ci, oi) = match found[..] {
            [one] => one,
            [] => return Err(Error::Refused(format!("{} has no output {want}: use one of {}", path.display(), names()))),
            _ => return Err(Error::Refused(format!("more than one container has {want}: name it as Container/Output, one of {}", names()))),
        };
        job.containers[ci].outputs[oi].enabled = a.enabled;
        std::fs::write(&path, job.to_text()).map_err(|e| Error::Refused(format!("could not write {}: {e}", path.display())))?;
        let c = &job.containers[ci];
        Ok(json!({"job": path, "output": format!("{}/{}", c.name, c.outputs[oi].name), "enabled": a.enabled}))
    });

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::json;

    #[test]
    fn an_output_is_turned_off_in_the_file_and_a_wrong_name_lists_the_outputs() {
        let dir = std::env::temp_dir().join(format!("cf-outjob-enable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "b"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        s.run("project.add_template", json!({"kind": "outjob", "name": "JLCPCB"})).unwrap();
        let job = cf_outjob::OutJob::parse(&std::fs::read_to_string(dir.join("JLCPCB.ccoutjob")).unwrap()).unwrap();
        let (c, o) = (&job.containers[0].name, &job.containers[0].outputs[0].name);
        let r = s.run("outjob.enable", json!({"job": "JLCPCB.ccoutjob", "output": format!("{c}/{o}"), "enabled": false})).unwrap();
        assert_eq!(r["enabled"], false);
        let after = cf_outjob::OutJob::parse(&std::fs::read_to_string(dir.join("JLCPCB.ccoutjob")).unwrap()).unwrap();
        assert!(!after.containers[0].outputs[0].enabled);
        assert_eq!(after.containers[0].outputs[1..], job.containers[0].outputs[1..]);
        let err = s.run("outjob.enable", json!({"job": "JLCPCB.ccoutjob", "output": "Nope", "enabled": true})).unwrap_err().to_string();
        assert!(err.contains("no output Nope") && err.contains(&format!("{c}/{o}")), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
