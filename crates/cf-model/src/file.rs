//! `.cfproj`: a ZIP container (SolidCraft's format crate) holding `document.json`, the project in
//! JSON tagged `"format": "cfprojN"`, and one blob per 3D model. Older formats upgrade on open
//! through the format family's steps; a file from a newer build says so instead of misreading.

use crate::Project;
use serde_json::Value;
use solidcraft_format::container::{Limits, Reader, Writer};
use solidcraft_format::{Family, FormatError, Formats};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Format(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<FormatError> for Error {
    fn from(e: FormatError) -> Error {
        Error::Format(e.to_string())
    }
}

pub const FAMILY: Family<'static, Error> = Family {
    app: "Coppercraft",
    noun: "project",
    prefix: "cfproj",
    legacy_prefix: None,
    untagged: None,
    aliases: &[],
    formats: Formats { hand: &[], folded: &[], pending: &[] },
};

/// Generous limits: a project with every model of a dense board stays far below them.
fn limits() -> Limits {
    Limits {
        max_entries: 100_000,
        max_expanded: || 4 << 30,
        part_limit: |_| 1 << 30,
        level: |_, _| 6,
        check_size: |_| Ok(()),
        cancelled: None,
    }
}

pub fn to_bytes(project: &Project) -> Result<Vec<u8>, Error> {
    let mut w = Writer::new(limits());
    let mut doc = serde_json::to_value(project)?;
    let blobs: Vec<Value> = project.models.iter().map(|m| w.blob(&m.step, "step", true)).collect::<Result<_, _>>()?;
    let obj = doc.as_object_mut().expect("a project serialises to an object");
    obj.insert("model_blobs".into(), Value::Array(blobs));
    let mut tagged = serde_json::Map::new();
    tagged.insert("format".into(), Value::String(FAMILY.format_string(FAMILY.current())));
    tagged.extend(std::mem::take(obj));
    w.part("document.json", &serde_json::to_vec_pretty(&Value::Object(tagged))?, true)?;
    Ok(w.finish()?)
}

pub fn from_bytes(bytes: &[u8]) -> Result<Project, Error> {
    let mut r = Reader::new(std::io::Cursor::new(bytes), limits())?;
    let raw = r.document(256 << 20)?;
    let mut doc: Value = serde_json::from_slice(&raw)?;
    let (version, applied) = FAMILY.take_version(&mut doc)?;
    if let Some(newer) = FAMILY.newer(version, applied.as_deref()) {
        return Err(Error::Format(format!("this project was saved by a newer Coppercraft (format {}, this build reads up to {})", newer.format, newer.reads_up_to)));
    }
    FAMILY.upgrade(&mut doc, version, applied.as_deref())?;
    let blobs = doc.as_object_mut().and_then(|o| o.remove("model_blobs")).unwrap_or(Value::Array(vec![]));
    let mut project: Project = serde_json::from_value(doc)?;
    let blobs = blobs.as_array().cloned().unwrap_or_default();
    for (m, b) in project.models.iter_mut().zip(blobs) {
        m.step = r.blob(&serde_json::json!({ "step": b }), "step", "step")?.to_vec();
    }
    Ok(project)
}

pub fn save(project: &Project, path: &std::path::Path) -> Result<(), Error> {
    std::fs::write(path, to_bytes(project)?)?;
    Ok(())
}

pub fn open(path: &std::path::Path) -> Result<Project, Error> {
    from_bytes(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Model, Param, pcb, sch};
    use cf_geom::{Placement, mil, pt};

    fn sample() -> Project {
        let mut p = Project::new("Demo");
        let id = p.new_id();
        p.params.push(Param { name: "Revision".into(), value: "A".into() });
        p.sheets.push(sch::Sheet {
            id,
            name: "Power".into(),
            file: "Power.SchDoc".into(),
            size: pt(mil(11000.0), mil(8500.0)),
            items: vec![sch::Item { id: Id(9), origin: None, kind: sch::Kind::Wire { points: vec![pt(0, 0), pt(mil(100.0), 0)] } }],
            params: vec![],
        });
        let bid = p.new_id();
        p.boards.push(pcb::Board {
            id: bid,
            name: "Main".into(),
            nets: vec![pcb::Net { name: "GND".into() }],
            items: vec![pcb::Item {
                id: Id(10),
                origin: Some(crate::Origin { file: "a.PcbDoc".into(), stream: "Tracks6/Data".into(), index: 3 }),
                net: Some(pcb::NetId(0)),
                kind: pcb::Kind::Track { layer: pcb::Layer::Copper(0), a: pt(0, 0), b: pt(mil(50.0), 0), width: mil(10.0) },
            }],
            components: vec![pcb::Component {
                id: Id(11),
                origin: None,
                designator: "R1".into(),
                placement: Placement { at: pt(1, 2), rotation: 90.0, mirror: true },
                footprint: pcb::Footprint::default(),
                params: vec![],
                unique_id: "ABCD".into(),
                locked: false,
            }],
            ..Default::default()
        });
        p.models.push(Model { id: Id(12), name: "R0603.step".into(), step: b"ISO-10303-21; fake".to_vec() });
        p
    }
    use crate::Id;

    #[test]
    fn round_trips() {
        let p = sample();
        let bytes = to_bytes(&p).unwrap();
        assert!(solidcraft_format::container::is_container(&bytes));
        assert_eq!(from_bytes(&bytes).unwrap(), p);
    }

    #[test]
    fn newer_files_are_refused_plainly() {
        let mut w = Writer::new(limits());
        w.part("document.json", br#"{"format":"cfproj99","name":"x"}"#, true).unwrap();
        let err = from_bytes(&w.finish().unwrap()).unwrap_err().to_string();
        assert!(err.contains("newer"), "{err}");
    }
}
