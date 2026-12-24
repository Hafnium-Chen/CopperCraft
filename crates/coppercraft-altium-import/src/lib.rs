//! Altium designs into the native model: a PrjPcb with its documents, or one SchDoc or PcbDoc.
//!
//! Every imported object carries an [`Origin`] (file, stream, record index) so a writer can tell
//! where it came from. The codecs in `coppercraft-altium` read the files; this crate only maps them.

use coppercraft_model::pcb::Board;
use coppercraft_model::sch::{Kind, Sheet};
use coppercraft_model::{Id, Origin, Param, Project, Shared};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod erc_levels;
pub mod impedance;
mod keepout;
pub mod library;
mod part_type;
mod pcb;
mod pictures;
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
    #[error("sheet {0} was imported by an older CopperCraft, and writing it back would lose pictures and dates from the Altium file; import it again first (nothing was written)")]
    Reimport(String),
    #[error("board {0} was imported by an older CopperCraft, and writing it back could move bottom-side courtyards between Mechanical 15 and 16 in the Altium file; import it again first (nothing was written)")]
    ReimportBoard(String),
    #[error("board {0} was imported by an older CopperCraft, which read its slotted holes that run across their pads a quarter turn out, and writing it back would turn those pads in the Altium file; import it again first (nothing was written)")]
    ReimportSlots(String),
    #[error("board {0} was imported by an older CopperCraft, which read the blind and buried vias in its bottom-side parts from the wrong side, and writing it back would move them in the Altium file; import it again first (nothing was written)")]
    ReimportVias(String),
    #[error("board {0} was imported by an older CopperCraft, which did not read the Altium file's component classes, so writing back the component classes made here would delete the file's own; import it again first, or delete the ones made here (pcb.component_class.delete) to keep the file's as they are (nothing was written)")]
    ReimportClasses(String),
    #[error("board {board} has {now} copper layers and {file} has {was}: writing back keeps the original's copper layers, so copper would land on the wrong layers (nothing was written); set the board back to {was} copper layers (pcb.stackup), or to keep {now} write new Altium files instead: save the project (project.save), open it again (project.open) and run export.altium without `source`")]
    LayerCount { board: String, now: usize, file: String, was: usize },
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
    let mut unique_ids = std::collections::BTreeMap::new();
    let docs: Vec<PathBuf> = match ext(path).as_str() {
        "prjpcb" => {
            let text = std::fs::read(path).map_err(|e| Error::Read { path: path.display().to_string(), msg: e.to_string() })?;
            let prj = prj::Prj::parse(&String::from_utf8_lossy(&text));
            prj.apply(&mut out.project);
            unique_ids = prj.unique_ids();
            out.warnings.extend(prj.scope_warning(&out.project));
            out.warnings.extend(prj.alternate_warning(&out.project));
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
    // COPPERCRAFT_TIMING: how long reading and mapping each kind of document took, in total.
    let timing = std::env::var_os("COPPERCRAFT_TIMING").is_some_and(|v| !v.is_empty() && v != "0");
    let mut spent = [std::time::Duration::ZERO; 4];
    let mut special = vec![];
    for d in docs {
        let name = file_name(&d);
        let read_err = |e: coppercraft_altium::Error| Error::Read { path: name.clone(), msg: e.to_string() };
        let t = std::time::Instant::now();
        if ext(&d) == "schdoc" {
            let doc = coppercraft_altium::sch::SchDoc::read(&d).map_err(read_err)?;
            let m = std::time::Instant::now();
            spent[0] += m - t;
            let s = sheet(&mut out.project, &doc, &name, &mut out.warnings);
            special.extend(sch::special_types(&doc, &s));
            out.project.sheets.push(s.into());
            spent[1] += m.elapsed();
        } else {
            let doc = coppercraft_altium::pcb::PcbDoc::read(&d).map_err(read_err)?;
            let m = std::time::Instant::now();
            spent[2] += m - t;
            let b = board(&mut out.project, &doc, &name, &mut out.warnings);
            match pcb::planes_filled(&b) {
                0 => {}
                n => out.info.push(format!("{name}: {n} internal plane{} filled from the plane rules (Altium stores no fill for planes)", if n == 1 { " was" } else { "s were" })),
            }
            out.project.boards.push(b.into());
            spent[3] += m.elapsed();
        }
    }
    special.sort_by_cached_key(|d| coppercraft_model::designator_key(d));
    special.dedup();
    if !special.is_empty() {
        let more = if special.len() > 10 { format!(" and {} more", special.len() - 10) } else { String::new() };
        out.warnings.push(format!("{}{more}: Altium gives these parts a special type whose number CopperCraft does not know. They were imported as Standard, so they will be in the BOM; check them in Altium and set each one's Type in Properties", special[..special.len().min(10)].join(", ")));
    }
    let unsure: Vec<String> = out.project.boards.iter_mut().flat_map(|b| params_from_schematic(&out.project.sheets, b)).collect();
    // Each board part says which schematic part it is, as Update PCB would have it.
    let sheets = out.project.clone();
    let design = coppercraft_connect::channels::parts(&sheets);
    out.project.boards.iter_mut().for_each(|b| coppercraft_connect::channels::key_board(&design, b));
    let unmatched = coppercraft_connect::variants::resolve(&mut out.project, &unique_ids);
    out.warnings.extend(unmatched.into_iter().map(|(v, n)| format!("variant {v} names {n}, which is no part of the design: that entry is kept and applies to nothing")));
    if !unsure.is_empty() {
        let more = if unsure.len() > 10 { format!(" and {} more", unsure.len() - 10) } else { String::new() };
        out.warnings.push(format!("{}{more} could be more than one schematic part, so the parameters those parts do not agree on (in brackets) were not copied: give each schematic part its own designator and import again", unsure[..unsure.len().min(10)].join(", ")));
    }
    if timing {
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        eprintln!("COPPERCRAFT_TIMING: import SchDoc read {:.0} ms, map {:.0} ms; PcbDoc read {:.0} ms, map {:.0} ms", ms(spent[0]), ms(spent[1]), ms(spent[2]), ms(spent[3]));
    }
    Ok(out)
}

/// A PcbDoc holds only a part's comment and description: its other parameters are on the
/// schematic. Each board part gets those it lacks from its schematic part, as Update PCB would
/// give them: the one its unique id links to (every channel of a repeated sheet links to the same
/// one), else the one with its designator; the units of a multi-unit part count as one. Where
/// several schematic parts could be its own, it gets what they agree on, and is returned with the
/// names of the parameters they do not.
pub(crate) fn params_from_schematic(sheets: &[Shared<Sheet>], board: &mut Board) -> Vec<String> {
    let mut by_uid: HashMap<&str, Vec<_>> = HashMap::new();
    let mut by_designator: HashMap<&str, Vec<_>> = HashMap::new();
    for item in sheets.iter().flat_map(|s| &s.items) {
        if let Kind::Component(c) = &item.kind {
            if !c.unique_id.is_empty() {
                by_uid.entry(c.unique_id.as_str()).or_default().push(c);
            }
            by_designator.entry(c.designator.as_str()).or_default().push(c);
        }
    }
    let mut unsure = vec![];
    for c in &mut board.components {
        let linked = c.unique_id.rsplit('\\').next().and_then(|u| by_uid.get(u));
        let Some(mut found) = linked.or_else(|| by_designator.get(c.designator.as_str())).cloned() else { continue };
        if found.iter().any(|p| p.designator == c.designator) {
            found.retain(|p| p.designator == c.designator);
        }
        // The other units of a multi-unit part (U1B beside U1A) are the same part.
        for f in found.clone().into_iter().filter(|f| f.part_count > 1) {
            for u in by_designator.get(f.designator.as_str()).into_iter().flatten() {
                if u.lib_ref == f.lib_ref && u.part_count > 1 && !found.iter().any(|x| x.part == u.part) {
                    found.push(u);
                }
            }
        }
        let one_part = found.iter().enumerate().all(|(i, f)| f.part_count > 1 && f.designator == found[0].designator && f.lib_ref == found[0].lib_ref && !found[..i].iter().any(|x| x.part == f.part));
        let mut names: Vec<&str> = vec![];
        for p in found.iter().flat_map(|f| &f.params) {
            // Names starting `_` are the schematic's own (where its texts sit), not the part's.
            if !p.name.starts_with('_') && !names.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
                names.push(&p.name);
            }
        }
        // The board part has its schematic part's Type too, where the PcbDoc does not say it.
        let kind = found[0].attrs.kind;
        if kind != Default::default() && c.kind().is_none() && found.iter().all(|f| f.attrs.kind == kind) {
            c.params.push(Param { name: coppercraft_model::pcb::COMPONENT_KIND.into(), value: kind.label().into() });
        }
        let mut differ = vec![];
        for name in names {
            if coppercraft_model::param(&c.params, name).is_some() {
                continue;
            }
            let each: Vec<Option<&Param>> = found.iter().map(|f| f.params.iter().find(|p| p.name.eq_ignore_ascii_case(name))).collect();
            // Units of one part share what any of them says; different parts must all say it.
            let mut said = each.iter().flatten().filter(|p| !one_part || !p.value.is_empty());
            let first = said.next().or_else(|| each.iter().flatten().next());
            let Some(first) = first else { continue };
            let agree = said.all(|p| p.value == first.value) && (one_part || each.iter().all(|p| p.is_some_and(|p| p.value == first.value)));
            if agree {
                c.params.push((*first).clone());
            } else {
                differ.push(name);
            }
        }
        if !differ.is_empty() {
            unsure.push(format!("{} ({})", c.designator, differ.join(", ")));
        }
    }
    unsure
}

/// A fresh id from the project.
pub(crate) fn id(p: &mut Project) -> Id {
    p.new_id()
}

/// The bundled font family nearest an Altium font name: monospaced names (Courier, Consolas,
/// anything "Mono" or "Code") are JetBrains Mono, Inter is Inter, Arial and Times New Roman keep
/// their names (the renderer uses the system face when it has one, else Liberation Sans or
/// Serif with the same widths), and every other (Segoe UI, ...) is Liberation Sans, which has
/// Arial's widths, so imported text keeps the room it had in Altium.
pub(crate) fn family_of(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if ["mono", "courier", "consol", "code", "lucida console", "fixed"].iter().any(|k| n.contains(k)) {
        "JetBrains Mono"
    } else if n.trim() == "arial" {
        "Arial"
    } else if n.trim() == "times new roman" {
        "Times New Roman"
    } else if n.starts_with("inter") {
        "Inter"
    } else {
        "Liberation Sans"
    }
}

#[cfg(test)]
mod channel_params_tests {
    use super::*;
    use coppercraft_model::pcb::{Component as Placed, Footprint};
    use coppercraft_model::sch::{Component, Item};
    use coppercraft_model::param;

    fn sheet_part(designator: &str, unique_id: &str, mpn: &str) -> Item {
        let params = vec![Param { name: "MPN".into(), value: mpn.into() }, Param { name: "_Comment".into(), value: "x".into() }];
        let kind = Kind::Component(Component { designator: designator.into(), part: 1, part_count: 1, placement: Default::default(), symbol: Default::default(), lib_ref: "Res".into(), description: String::new(), params, footprints: vec![], unique_id: unique_id.into(), shown: None, attrs: Default::default() });
        Item { id: Id(0), origin: None, kind, style: Default::default() }
    }

    fn unit(designator: &str, part: u32, params: &[(&str, &str)]) -> Item {
        let mut i = sheet_part(designator, &format!("{designator}{part}"), "");
        let Kind::Component(c) = &mut i.kind else { unreachable!() };
        (c.part, c.part_count) = (part, 2);
        c.params = params.iter().map(|(n, v)| Param { name: (*n).into(), value: (*v).into() }).collect();
        i
    }

    fn board_part(designator: &str, unique_id: &str) -> Placed {
        Placed { part: Default::default(), id: Id(0), origin: None, designator: designator.into(), placement: Default::default(), footprint: Footprint { name: String::new(), description: String::new(), items: vec![], bodies: vec![] }, params: vec![], unique_id: unique_id.into(), locked: false }
    }

    #[test]
    fn parts_of_a_repeated_sheet_get_their_parameters_and_ambiguous_ones_are_named() {
        let sheet = Sheet { items: vec![sheet_part("R1", "AAAAAAAA", "one").into(), sheet_part("R7", "BBBBBBBB", "two").into(), sheet_part("R7", "CCCCCCCC", "three").into()], ..Default::default() };
        let mut board = Board::default();
        for (d, u) in [("R1_CH1", "\\SYMONE\\AAAAAAAA"), ("R1_CH2", "\\SYMTWO\\AAAAAAAA"), ("R7", "\\UNKNOWN"), ("R9", "")] {
            board.components.push(board_part(d, u).into());
        }
        let unsure = params_from_schematic(&[sheet.into()], &mut board);
        let mpn: Vec<_> = board.components.iter().map(|c| param(&c.params, "MPN")).collect();
        assert_eq!(mpn, [Some("one"), Some("one"), None, None]);
        assert!(board.components.iter().all(|c| param(&c.params, "_Comment").is_none()));
        assert_eq!(unsure, ["R7 (MPN)"]);
    }

    /// Each imported board part is keyed by its schematic part: by Altium's unique id when one
    /// part has it, else by designator, and not at all when neither says which.
    #[test]
    fn board_parts_are_keyed_by_unique_id_then_designator() {
        let mut items = [sheet_part("R1", "AAAAAAAA", ""), sheet_part("R7", "BBBBBBBB", "")];
        (items[0].id, items[1].id) = (Id(11), Id(12));
        let mut project = coppercraft_model::Project::new("P");
        project.sheets.push(Sheet { items: items.into_iter().map(Into::into).collect(), ..Default::default() }.into());
        let mut board = Board::default();
        for (d, u) in [("R9", "\\SYM\\AAAAAAAA"), ("R7", "\\UNKNOWN"), ("R8", "")] {
            board.components.push(board_part(d, u).into());
        }
        coppercraft_connect::channels::key_board(&coppercraft_connect::channels::parts(&project), &mut board);
        assert_eq!(board.components.iter().map(|c| c.part.as_str()).collect::<Vec<_>>(), ["11", "12", ""]);
    }

    #[test]
    fn units_of_one_part_share_their_parameters() {
        let items = [
            unit("U1", 1, &[("MPN", "q"), ("Tol", "")]),
            unit("U1", 2, &[("MPN", ""), ("Tol", "1%"), ("Extra", "e")]),
            unit("U2", 1, &[("MPN", "q"), ("Tol", "1%")]),
            unit("U2", 2, &[("MPN", "q"), ("Tol", "5%")]),
        ];
        let sheet = Sheet { items: items.into_iter().map(Into::into).collect(), ..Default::default() };
        let mut board = Board::default();
        board.components.push(board_part("U1", "").into());
        board.components.push(board_part("U2", "").into());
        let unsure = params_from_schematic(&[sheet.into()], &mut board);
        let got = |i: usize, n: &str| param(&board.components[i].params, n);
        assert_eq!([got(0, "MPN"), got(0, "Tol"), got(0, "Extra")], [Some("q"), Some("1%"), Some("e")]);
        assert_eq!([got(1, "MPN"), got(1, "Tol")], [Some("q"), None]);
        assert_eq!(unsure, ["U2 (Tol)"]);
    }
}
