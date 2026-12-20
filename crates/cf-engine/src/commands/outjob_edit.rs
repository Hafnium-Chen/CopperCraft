//! Editing an Output Job file: turn its outputs on or off, as the Enabled checkbox in Altium's
//! OutJob editor, and change an output's settings, as its Configure dialog. The .ccoutjob is a project file, not part of the design, so this is not undoable.

use super::design::project_dir;
use crate::{Command, Error, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn all() -> Vec<&'static Command> {
    vec![&OUTJOB_ENABLE, &OUTJOB_CONFIGURE]
}

/// Read the job at `job` (relative to the project folder) and find `output` in it: "Container/Output"
/// or a name only one container has. Returns the file, the job and the output's place.
fn open(s: &crate::Session, job: &Path, output: &str) -> Result<(PathBuf, cf_outjob::OutJob, usize, usize), Error> {
    let path = match s.path.as_deref() { Some(p) if job.is_relative() => project_dir(p).join(job), _ => job.to_path_buf() };
    let text = std::fs::read_to_string(&path).map_err(|e| Error::Refused(format!("could not read {}: {e} (add one with project.add_template)", path.display())))?;
    let job = cf_outjob::OutJob::parse(&text).map_err(|e| Error::Refused(format!("{}: {e}", path.display())))?;
    let want = output.trim();
    let (c_want, o_want) = want.split_once('/').map_or((None, want), |(c, o)| (Some(c.trim()), o.trim()));
    let found: Vec<(usize, usize)> = job.containers.iter().enumerate().flat_map(|(ci, c)| c.outputs.iter().enumerate().map(move |(oi, o)| (ci, oi, c, o)))
        .filter(|(_, _, c, o)| o.name.eq_ignore_ascii_case(o_want) && c_want.is_none_or(|w| c.name.eq_ignore_ascii_case(w)))
        .map(|(ci, oi, _, _)| (ci, oi)).collect();
    let names = || job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| format!("{}/{}", c.name, o.name))).collect::<Vec<_>>().join(", ");
    match found[..] {
        [(ci, oi)] => Ok((path, job, ci, oi)),
        [] => Err(Error::Refused(format!("{} has no output {want}: use one of {}", path.display(), names()))),
        _ => Err(Error::Refused(format!("more than one container has {want}: name it as Container/Output, one of {}", names()))),
    }
}

fn write(path: &Path, job: &cf_outjob::OutJob) -> Result<(), Error> {
    std::fs::write(path, job.to_text()).map_err(|e| Error::Refused(format!("could not write {}: {e}", path.display())))
}

cmd!(OUTJOB_ENABLE, "outjob.enable", "Enable Output", "Turn one output of an Output Job file on or off: a disabled output is skipped by outjob.run. `job` is the .ccoutjob (relative to the project folder), `output` is \"Container/Output\" or an output name that only one container has.", edits: false,
    example: json!({"job": "JLCPCB.ccoutjob", "output": "Assembly/Assembly Drawing", "enabled": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { job: PathBuf, output: String, enabled: bool }
        let a: A = params("outjob.enable", v)?;
        let (path, mut job, ci, oi) = open(s, &a.job, &a.output)?;
        job.containers[ci].outputs[oi].enabled = a.enabled;
        write(&path, &job)?;
        let c = &job.containers[ci];
        Ok(json!({"job": path, "output": format!("{}/{}", c.name, c.outputs[oi].name), "enabled": a.enabled}))
    });

cmd!(OUTJOB_CONFIGURE, "outjob.configure", "Configure Output", "Change an output's settings in an Output Job file, as its Configure dialog in Altium's OutJob editor: Gerber layers and expansions, BOM columns and grouping, pick and place units and columns, file names. `settings` holds only the values to change; the rest stay. `job` is the .ccoutjob (relative to the project folder), `output` is \"Container/Output\" or an output name only one container has. A wrong setting name is refused with the names that output has.", edits: false,
    example: json!({"job": "JLCPCB.ccoutjob", "output": "Assembly/Pick and Place", "settings": {"units": "mil"}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { job: PathBuf, output: String, settings: serde_json::Map<String, Value> }
        let a: A = params("outjob.configure", v)?;
        let (path, mut job, ci, oi) = open(s, &a.job, &a.output)?;
        let o = &mut job.containers[ci].outputs[oi];
        let mut whole = serde_json::to_value(&o.kind).map_err(|e| Error::Refused(e.to_string()))?;
        let Some(now) = whole.get_mut("settings").and_then(Value::as_object_mut) else {
            return Err(Error::Refused(format!("{} has no settings to change: it always writes the whole design", o.name)));
        };
        let known: Vec<String> = now.keys().cloned().collect();
        for (k, val) in &a.settings {
            now.insert(k.clone(), val.clone());
        }
        let kind: cf_outjob::Kind = serde_json::from_value(whole).map_err(|e| Error::Refused(format!("{}: {e} (the settings are {})", o.name, known.join(", "))))?;
        // Settings are read with defaults, so a misspelt name would be dropped without a word: a
        // name must come back out, unless it was set to the empty value a file leaves out.
        let back = serde_json::to_value(&kind).map_err(|e| Error::Refused(e.to_string()))?;
        let empty = |x: &Value| x.is_null() || *x == json!([]) || *x == json!(false);
        if let Some(k) = a.settings.iter().find(|(k, x)| back["settings"].get(k.as_str()).is_none() && !empty(x)).map(|(k, _)| k) {
            return Err(Error::Refused(format!("{} has no setting {k}: use one of {}", o.name, known.join(", "))));
        }
        o.kind = kind;
        let name = format!("{}/{}", job.containers[ci].name, job.containers[ci].outputs[oi].name);
        write(&path, &job)?;
        Ok(json!({"job": path, "output": name, "settings": back["settings"]}))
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

    #[test]
    fn a_setting_changes_in_the_file_and_a_wrong_name_lists_the_settings() {
        let dir = std::env::temp_dir().join(format!("cf-outjob-configure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "b"})).unwrap();
        s.run("project.save", json!({"path": dir.join("t.ccprj")})).unwrap();
        s.run("project.add_template", json!({"kind": "outjob", "name": "JLCPCB"})).unwrap();
        let pnp = |dir: &std::path::Path| {
            let job = cf_outjob::OutJob::parse(&std::fs::read_to_string(dir.join("JLCPCB.ccoutjob")).unwrap()).unwrap();
            job.containers.iter().flat_map(|c| c.outputs.iter().map(move |o| (format!("{}/{}", c.name, o.name), o.kind.clone()))).find(|(_, k)| matches!(k, cf_outjob::Kind::PickAndPlace(_))).unwrap()
        };
        let (name, _) = pnp(&dir);
        let r = s.run("outjob.configure", json!({"job": "JLCPCB.ccoutjob", "output": name, "settings": {"units": "mil"}})).unwrap();
        assert_eq!(r["settings"]["units"], "mil");
        let cf_outjob::Kind::PickAndPlace(p) = pnp(&dir).1 else { unreachable!() };
        assert_eq!(p.units, cf_outjob::Units::Mil);
        let err = s.run("outjob.configure", json!({"job": "JLCPCB.ccoutjob", "output": name, "settings": {"unitz": "mm"}})).unwrap_err().to_string();
        assert!(err.contains("no setting unitz") && err.contains("units"), "{err}");
        let err = s.run("outjob.configure", json!({"job": "JLCPCB.ccoutjob", "output": name, "settings": {"units": "inch"}})).unwrap_err().to_string();
        assert!(err.contains("units"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
