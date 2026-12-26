//! Opening a KiCad project. Each object keeps where it came from: its KiCad file and uuid, and a
//! number where one KiCad object is several of ours. What has no place here is named in a warning.

mod board;
mod dimension;
mod footprint;
mod graphic;
mod layers;
mod nets;
mod notes;
mod outline;
mod pad;
mod routing;
mod rules;
mod stack;
pub(crate) mod text;
mod unused;
mod zone;

use crate::sexpr::{Doc, Node};
use coppercraft_model::Project;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What an import made, and what to tell the user about it.
#[derive(Debug, Default)]
pub struct Imported {
    pub project: Project,
    /// What differs from the KiCad project.
    pub warnings: Vec<String>,
    /// Choices the import made that lose nothing.
    pub info: Vec<String>,
}

/// The board formats of KiCad 8, the oldest read, and KiCad 10, the newest known.
const OLDEST: i64 = 20_240_108;
const NEWEST: i64 = 20_260_206;

/// The board, project settings and rules files of the KiCad project that `path` names: its
/// `.kicad_pro`, its `.kicad_pcb` or its folder.
fn files(path: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let named = if path.is_dir() {
        let mut found: Vec<PathBuf> = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "kicad_pro")).collect();
        found.sort();
        match &found[..] {
            [one] => one.clone(),
            [] => return Err(format!("{} holds no .kicad_pro file; give the path of the KiCad project or board", path.display())),
            many => return Err(format!("{} holds {} KiCad projects; give the path of one of them, such as {}", path.display(), many.len(), many[0].display())),
        }
    } else {
        path.to_path_buf()
    };
    match named.extension().and_then(|e| e.to_str()) {
        Some("kicad_pro" | "kicad_pcb") => Ok((named.with_extension("kicad_pcb"), named.with_extension("kicad_pro"), named.with_extension("kicad_dru"))),
        Some("pro" | "brd") => Err(format!("{} is from KiCad 5 or older; open it in KiCad 10, save it, and import the .kicad_pro", named.display())),
        _ => Err(format!("{} is not a KiCad project; give a .kicad_pro or .kicad_pcb file", named.display())),
    }
}

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The file at `p`, or None when there is none.
fn read_if_there(p: &Path) -> Result<Option<String>, String> {
    if p.exists() { read(p).map(Some) } else { Ok(None) }
}

/// A board file's tree, refused when it is not one this can read.
fn board_tree(text: &str, file: &str, warnings: &mut Vec<String>, info: &mut Vec<String>) -> Result<Node, String> {
    let doc = Doc::parse(text).map_err(|e| format!("{file} is damaged: {e}; restore it from a backup, or open and save it in KiCad"))?;
    let root = doc.root();
    if root.head() != "kicad_pcb" {
        return Err(format!("{file} is not a KiCad board"));
    }
    let version = root.value("version").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    if version < OLDEST {
        return Err(format!("{file} was saved by KiCad 7 or older (format {version}); open it in KiCad 10, save it, and import it again"));
    }
    if version > NEWEST {
        warnings.push(format!("{file} was saved by a newer KiCad (format {version}) than this version knows ({NEWEST}): check the board against KiCad's own"));
    } else if version <= 20_241_229 {
        info.push(format!("{file} is in the format of KiCad {}", if version < 20_240_300 { 8 } else { 9 }));
    }
    Ok(root.to_node())
}

/// Open the KiCad project at `path` (a `.kicad_pro`, a `.kicad_pcb` or a folder with one project).
pub fn import_project(path: &Path) -> Result<Imported, String> {
    let (pcb, pro, dru) = files(path)?;
    let name = pcb.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = Imported { project: Project::new(&name), ..Default::default() };
    let settings = match read_if_there(&pro)? {
        Some(text) => serde_json::from_str(&text).map_err(|e| format!("{} is damaged: {e}; restore it from a backup, or open and save the project in KiCad", pro.display()))?,
        None => {
            out.warnings.push(format!("there is no {name}.kicad_pro beside the board, so its net classes and design rules are KiCad's defaults"));
            Value::Null
        }
    };
    if !pcb.exists() {
        return Err(format!("{} is not there, and only the board of a KiCad project is read so far", pcb.display()));
    }
    let file = pcb.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let root = board_tree(&read(&pcb)?, &file, &mut out.warnings, &mut out.info)?;
    let custom = read_if_there(&dru)?;
    let dir = std::path::absolute(&pcb).ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    board::import(&root, &board::Source { file: &file, name: &name, dir: &dir, settings: &settings, rules: custom.as_deref() }, &mut out)?;
    if pcb.with_extension("kicad_sch").exists() {
        out.warnings.push(format!("the schematic {name}.kicad_sch was not read: only the board of a KiCad project is so far"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
