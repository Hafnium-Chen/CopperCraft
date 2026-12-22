//! Altium designs into the native model: a PrjPcb with its documents, or one SchDoc or PcbDoc.
//!
//! Every imported object carries an [`Origin`] (file, stream, record index) so a writer can tell
//! where it came from. The codecs in `coppercraft-altium` read the files; this crate only maps them.

use coppercraft_model::{Id, Origin, Project};
use std::path::{Path, PathBuf};

pub mod impedance;
pub mod library;
mod pcb;
pub mod writeback;
mod prj;
mod sch;

pub use pcb::board;
pub use sch::sheet;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {msg}")]
    Read { path: String, msg: String },
    #[error("{0} is not an Altium design (give a .PrjPcb, .SchDoc or .PcbDoc)")]
    NotAltium(String),
    #[error("{0} is not an Altium library or design (give a .SchLib, .PcbLib, .IntLib, .SchDoc, .PcbDoc or .PrjPcb)")]
    NotAltiumLibrary(String),
    #[error("{0} lists no schematic or board documents that could be found next to it")]
    Empty(String),
}

/// An imported project, and what could not be brought across.
#[derive(Debug, Clone, Default)]
pub struct Imported {
    pub project: Project,
    pub warnings: Vec<String>,
    /// Things worth knowing about the import that need no action.
    pub info: Vec<String>,
}

pub(crate) fn origin(file: &str, stream: &str, index: usize) -> Option<Origin> {
    Some(Origin { file: file.into(), stream: stream.into(), index: index as u32 })
}

pub(crate) fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Import a `.PrjPcb` (with every SchDoc and PcbDoc it lists) or a single `.SchDoc`/`.PcbDoc`.
pub fn import(path: &Path) -> Result<Imported, Error> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
    let mut out = Imported { project: Project::new(&stem), ..Imported::default() };
    let docs: Vec<PathBuf> = match ext(path).as_str() {
        "prjpcb" => {
            let text = std::fs::read(path).map_err(|e| Error::Read { path: path.display().to_string(), msg: e.to_string() })?;
            let prj = prj::Prj::parse(&String::from_utf8_lossy(&text));
            prj.apply(&mut out.project);
            let dir = path.parent().unwrap_or(Path::new("."));
            let mut docs = vec![];
            for d in prj.documents() {
                let p = dir.join(d.replace('\\', "/"));
                match ext(&p).as_str() {
                    "schdoc" | "pcbdoc" if p.is_file() => docs.push(p),
                    "schdoc" | "pcbdoc" => out.warnings.push(format!("{} is listed in the project but was not found", file_name(&p))),
                    _ => {}
                }
            }
            if docs.is_empty() {
                return Err(Error::Empty(file_name(path)));
            }
            docs
        }
        "schdoc" | "pcbdoc" => vec![path.to_path_buf()],
        _ => return Err(Error::NotAltium(file_name(path))),
    };
    for d in docs {
        let name = file_name(&d);
        let read_err = |e: coppercraft_altium::Error| Error::Read { path: name.clone(), msg: e.to_string() };
        if ext(&d) == "schdoc" {
            let doc = coppercraft_altium::sch::SchDoc::read(&d).map_err(read_err)?;
            let s = sheet(&mut out.project, &doc, &name, &mut out.warnings);
            out.project.sheets.push(s);
        } else {
            let doc = coppercraft_altium::pcb::PcbDoc::read(&d).map_err(read_err)?;
            let b = board(&mut out.project, &doc, &name, &mut out.warnings);
            match pcb::planes_filled(&b) {
                0 => {}
                n => out.info.push(format!("{name}: {n} internal plane{} filled from the plane rules (Altium stores no fill for planes)", if n == 1 { " was" } else { "s were" })),
            }
            out.project.boards.push(b);
        }
    }
    Ok(out)
}

/// A fresh id from the project.
pub(crate) fn id(p: &mut Project) -> Id {
    p.new_id()
}

/// The bundled font family nearest an Altium font name: monospaced names (Courier, Consolas,
/// anything "Mono" or "Code") are JetBrains Mono, Inter is Inter, and every other (Arial, Times
/// New Roman, Segoe UI, ...) is Liberation Sans, which has Arial's widths, so imported text keeps
/// the room it had in Altium.
pub(crate) fn family_of(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if ["mono", "courier", "consol", "code", "lucida console", "fixed"].iter().any(|k| n.contains(k)) {
        "JetBrains Mono"
    } else if n.starts_with("inter") {
        "Inter"
    } else {
        "Liberation Sans"
    }
}
