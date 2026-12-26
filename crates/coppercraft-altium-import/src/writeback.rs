//! Write an imported project back over the Altium files it came from.
//!
//! Nothing is regenerated: each PcbDoc is read again, the original file is imported a second
//! time as a reference, and every native object is compared with its reference twin (matched by
//! its [`Origin`]). Only fields that differ are written into the original record, so an untouched
//! file comes back byte for byte and a moved track changes only that track's bytes.
//!
//! Written back: tracks, arcs, vias, pads, fills and texts (position, size, layer, net, text
//! string), component designators, comments, descriptions and locks, component moves, rotations
//! and flips (Components6 plus every record the component owns, 3D bodies and regions included),
//! pours (net, name, order, island removal, a moved or reshaped outline; the fill stays as Altium
//! poured it, so the report asks for a repour), deleted primitives, deleted components with all they
//! own and components with another footprint (see `parts`), and new objects with fresh unique ids:
//! tracks, arcs, vias, pads, fills, texts, pours, nets, and components with their footprint
//! primitives, design rules and the values of the layer stack (see `setup`), the board outline and cutouts (see `outline`).
//! Nets are matched by name: deleted, renamed and reordered ones renumber or rename every
//! reference in the file (see `nets`).
//! In a SchDoc: moved components with everything they own, designators and parameter values,
//! wires, buses, junctions, net labels, power ports, ports and free texts (see `sch`).
//! Sheets and boards that the project did not have become new files, listed in the .PrjPcb (see
//! `new::added`).
//! In the .PrjPcb: the net identifier scope, the levels of the electrical checks and the connection
//! matrix (see `erc_levels`), and the variants (see `variants`).
//! Everything else that was edited is listed in [`Report::warnings`], never dropped silently.
//!
//! A project that did not come from Altium is written from scratch by [`export_new`].

use crate::pcb::Ctx;
use crate::{Error, erc_levels, file_name, keepout};
use coppercraft_altium::pcb::{self as ap, Layer as AL, PcbDoc, Primitive, PropRec, PropRecord};
use coppercraft_connect::erc_options::{LEVEL_PREFIX, is_option};
use coppercraft_model::flip::Flip;
use coppercraft_model::geom::{Arc, BoardPlacement, Placement, Point, Polygon, pt};
use coppercraft_model::pcb::{Board, COMPONENT_HEIGHT, COMPONENT_KIND, Item, Kind, Layer, NetId, Pad, PadShape, Pour, RegionKind, StackKind, VIA_REV};
use coppercraft_model::sch::Sheet;
use coppercraft_model::{Origin, Project, Shared};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod classes;
mod connect;
mod copper;
mod ends;
mod fonts;
mod nets;
mod new;
mod older;
mod outline;
mod part_texts;
mod parts;
mod planes;
mod pours;
mod sch;
mod settings;
mod setup;
mod shapes;
mod stack_v8;

pub use planes::NewPlanes;
pub use new::{Models, export_library, export_new, export_new_with, render_library, render_new, render_new_with, there_and_back};

/// What [`export`] wrote.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Files written, relative to the output folder.
    pub files: Vec<String>,
    /// Altium records changed or added, per stream (`Tracks6` -> 1).
    pub changed: BTreeMap<String, usize>,
    pub added: BTreeMap<String, usize>,
    pub deleted: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
    /// Edits the files do not hold, one by one, for a caller that must not lose any. Each is in
    /// `warnings` too. Design rules and the layer stack only so far: the other edits are in `warnings` alone.
    pub unwritten: Vec<Unwritten>,
    /// The boards written new with internal planes, whose copper Altium makes by rules of its own.
    pub planes: Vec<NewPlanes>,
}

/// An edit that was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwritten {
    pub file: String,
    /// What was edited, by name.
    pub object: String,
    pub what: String,
}

impl Report {
    /// Record edits to `part` of `file` that were not written, as (object, what), with one warning.
    fn lost(&mut self, file: &str, part: &str, edits: Vec<(String, String)>) {
        if edits.is_empty() {
            return;
        }
        let list: Vec<String> = edits.iter().map(|(object, what)| format!("{object}: {what}")).collect();
        self.warnings.push(format!("{file}: not written back in {part}: {}", list.join("; ")));
        self.unwritten.extend(edits.into_iter().map(|(object, what)| Unwritten { file: file.into(), object, what }));
    }
}

/// The file with the symbols of the alternate parts that the project file `prj`, `text`, fits.
pub(crate) fn alternates_beside(prj: &Path, text: &[u8]) -> Option<PathBuf> {
    new::alternates::beside(prj).filter(|_| new::alternates::any(text))
}

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| Error::Read { path: path.display().to_string(), msg: e.to_string() }
}

/// Write `project` back as Altium files into `dir`, starting from the originals at `source` (a
/// `.PrjPcb` with its documents, or one `.PcbDoc`/`.SchDoc`). Files whose design was not edited
/// are copied unchanged byte for byte. Refuses to write over `source`.
pub fn export(project: &Project, source: &Path, dir: &Path) -> Result<Report, Error> {
    export_with(project, &[], source, dir)
}

/// [`export`] with the library's `parts`, for the symbols of the alternates that variants fit.
pub fn export_with(project: &Project, parts: &[coppercraft_parts::Part], source: &Path, dir: &Path) -> Result<Report, Error> {
    let src_dir = folder_of(source);
    if std::fs::canonicalize(dir).ok().is_some_and(|d| std::fs::canonicalize(src_dir).ok() == Some(d)) {
        return Err(Error::Read { path: dir.display().to_string(), msg: "is the folder the Altium originals are in; choose another folder so the originals are kept".into() });
    }
    let (files, report) = render_with(project, parts, source)?;
    put_files(&files, dir)?;
    Ok(report)
}

/// Write `files` below `dir`: each beside its place first, and once all are written each is renamed
/// into it. So an export that is refused, or fails while it writes, leaves what was there as it
/// was. Only when a rename fails are the files renamed before it already the new ones. A file that
/// already holds the same bytes is not touched.
fn put_files(files: &[(String, Vec<u8>)], dir: &Path) -> Result<(), Error> {
    let mut staged: Vec<(PathBuf, PathBuf)> = vec![];
    let run = |staged: &mut Vec<(PathBuf, PathBuf)>| {
        let refused = |to: &Path, msg: &str| Err(Error::Read { path: to.display().to_string(), msg: msg.into() });
        for (rel, _) in files {
            let to = dir.join(rel);
            match std::fs::symlink_metadata(&to) {
                Ok(m) if m.is_dir() => return refused(&to, "a folder is in the way; move it or pick another `dir` or `name`"),
                Ok(m) if m.file_type().is_symlink() => return refused(&to, "it is a symbolic link; delete the link or pick another `dir` or `name`"),
                _ => {}
            }
        }
        std::fs::create_dir_all(dir).map_err(io(dir))?;
        for (rel, bytes) in files {
            let to = dir.join(rel);
            if std::fs::read(&to).is_ok_and(|b| b == *bytes) {
                continue;
            }
            let parent = to.parent().unwrap_or(dir);
            std::fs::create_dir_all(parent).map_err(io(parent))?;
            let tmp = parent.join(format!(".{}.tmp", file_name(&to)));
            staged.push((tmp.clone(), to));
            std::fs::write(&tmp, bytes).map_err(io(&tmp))?;
        }
        staged.iter().try_for_each(|(tmp, to)| std::fs::rename(tmp, to).map_err(io(to)))
    };
    let done = run(&mut staged);
    if done.is_err() {
        staged.iter().for_each(|(tmp, _)| drop(std::fs::remove_file(tmp)));
    }
    done
}

/// The folder `source` is in: "." for a bare file name, whose `parent` is empty.
fn folder_of(source: &Path) -> &Path {
    source.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// The files an export writes, each with its name, and what it reports.
pub type Rendered = (Vec<(String, Vec<u8>)>, Report);

/// [`export`] in memory: each file's path relative to the output folder and its bytes.
pub fn render(project: &Project, source: &Path) -> Result<Rendered, Error> {
    render_with(project, &[], source)
}

/// [`render`] with the library's `parts`.
pub fn render_with(project: &Project, parts: &[coppercraft_parts::Part], source: &Path) -> Result<Rendered, Error> {
    let src_dir = folder_of(source).to_path_buf();
    let mut rel: Vec<PathBuf> = vec![];
    let mut changed_params = vec![];
    // The variants as the .PrjPcb has them.
    let mut file_variants = None;
    // The .PrjPcb with the net options and the check levels written into it.
    let mut project_file = None;
    let mut outside = Vec::new();
    match ext(source).as_str() {
        "prjpcb" => {
            let text = std::fs::read(source).map_err(io(source))?;
            rel.push(PathBuf::from(file_name(source)));
            let prj = crate::prj::Prj::parse(&String::from_utf8_lossy(&text));
            // Only the net options and the check levels are written into the project file, so say when its parameters no longer match.
            let mut was = Project::new("");
            let scope = crate::prj::scope_for(&text, project);
            let scoped = crate::prj::with_naming(&crate::prj::with_scope(&text, scope), project);
            crate::prj::Prj::parse(&String::from_utf8_lossy(&scoped)).apply(&mut was);
            let plain = |p: &Project| p.params.iter().filter(|x| !is_option(&x.name) && !coppercraft_connect::is_net_option(&x.name) && !x.name.eq_ignore_ascii_case(coppercraft_connect::top::TOP_PARAM)).cloned().collect::<Vec<_>>();
            if plain(&was) != plain(project) || coppercraft_connect::net_scope(&was) != scope {
                changed_params.push(format!("{}: changed project parameters are not written back to the .PrjPcb yet: change them in Altium under Project Options", file_name(source)));
            }
            let ours = |p: &Project| p.params.iter().filter(|x| is_option(&x.name) && !erc_levels::fits(x)).cloned().collect::<Vec<_>>();
            if ours(&was) != ours(project) {
                changed_params.push(format!("{}: levels of checks that only CopperCraft has ({}) are not written to the .PrjPcb, which has no place for them: they stay in the .ccprj", file_name(source), ours(project).iter().map(|x| x.name.trim_start_matches(LEVEL_PREFIX)).collect::<Vec<_>>().join(", ")));
            }
            let (patched, left) = erc_levels::patch(&scoped, &project.params);
            if !left.is_empty() {
                changed_params.push(format!("{}: the .PrjPcb has its own setting for {}, and this project uses the default, so the file keeps what it had: to change it there, set the level you want with sch.erc.set_level or sch.erc.set_matrix and export again", file_name(source), left.join(", ")));
            }
            project_file = Some(patched);
            // The file names parts; the project says which they are now.
            file_variants = Some((std::mem::take(&mut was.variants), prj.unique_ids()));
            for d in prj.documents() {
                let slashed = d.replace('\\', "/");
                if slashed.starts_with('/') || slashed.as_bytes().get(1) == Some(&b':') || slashed.split('/').any(|c| c == "..") {
                    if src_dir.join(&slashed).is_file() {
                        let lower = slashed.to_ascii_lowercase();
                        if lower.ends_with(".schdoc") || lower.ends_with(".pcbdoc") {
                            return Err(Error::Read { path: file_name(source), msg: format!("document {d} is outside the project's folder (an absolute path, a drive letter or `..`), so writing it back could overwrite the original (nothing was written); move it into the project's folder in Altium and import the project again") });
                        }
                        outside.push(format!("{d} is outside the project's folder, so it was not copied; the original is untouched"));
                    }
                    continue;
                }
                let from = crate::document(&src_dir, &slashed);
                if from.is_file() {
                    rel.push(from.strip_prefix(&src_dir).map_or_else(|_| PathBuf::from(slashed), Path::to_path_buf));
                }
            }
        }
        "pcbdoc" | "schdoc" => rel.push(PathBuf::from(file_name(source))),
        _ => return Err(Error::NotAltium(file_name(source))),
    }
    // The project as the import made it, to read each sheet again with: its special strings
    // (=ProjectName, =Title) then show what they showed at import, however the project has been
    // renamed or edited since, and an untouched one is not mistaken for an edit.
    let mut imported = Project::new(&source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    if ext(source) == "prjpcb" {
        let text = std::fs::read(source).map_err(io(source))?;
        crate::prj::Prj::parse(&String::from_utf8_lossy(&text)).apply(&mut imported);
    }
    let names = crate::document_names(Path::new(""), &rel);
    let twice = |file: &str| rel.iter().filter(|r| file_name(r).eq_ignore_ascii_case(file)).count() > 1;
    let mixed = project.sheets.iter().filter(|s| s.imported < crate::sch::NAMES_REV).map(|s| (&s.name, &s.file)).chain(project.boards.iter().filter(|b| b.imported < crate::pcb::NAMES_REV).map(|b| (&b.name, &b.file)));
    if let Some((name, file)) = mixed.into_iter().find(|(_, file)| twice(file)) {
        return Err(Error::ReimportNames(name.clone(), file.clone()));
    }
    for (r, name) in rel.iter().zip(&names) {
        let name = name.clone();
        if ext(r) == "schdoc"
            && let Some(s) = sheet_of(project, &name).map(|k| &project.sheets[k])
            && s.imported < 1
        {
            return Err(Error::Reimport(s.name.clone()));
        }
        if ext(r) == "pcbdoc"
            && let Some(b) = board_of(project, &name).map(|k| &project.boards[k])
            && b.imported < 1
        {
            return Err(Error::ReimportBoard(b.name.clone()));
        }
        // Copper layers are not added to or taken out of the file, so copper is only placed right
        // when the count matches. (With the same count each copper item keeps its position, and `Conv::layer` refuses a
        // position where the file has no signal layer.)
        if ext(r) == "pcbdoc"
            && let Some(b) = board_of(project, &name).map(|k| &project.boards[k])
        {
            let from = src_dir.join(r);
            let doc = PcbDoc::from_bytes(&std::fs::read(&from).map_err(io(&from))?).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?;
            if b.imported < crate::pcb::SLOT_REV && doc.pads().iter().any(|p| p.slot_along_y()) {
                return Err(Error::ReimportSlots(b.name.clone()));
            }
            if !b.component_classes.is_empty() && classes::unread(b, &doc) {
                return Err(Error::ReimportClasses(b.name.clone()));
            }
            let reference = crate::pcb::unpoured(&mut Project::new("reference"), &doc, &b.file, &mut vec![], crate::pcb::BOARD_REV, crate::pcb::layer_pairs(&doc)).0;
            if b.imported < VIA_REV && blind_in_bottom_part(&reference) {
                return Err(Error::ReimportVias(b.name.clone()));
            }
            nets::check(&nets::plan(b, &reference, &b.file), &doc, &name)?;
            let (now, was) = (b.stack.copper_count(), doc.copper_layers().len());
            if now != was {
                return Err(Error::LayerCount { board: b.name.clone(), now, file: name, was });
            }
            let cu = |b: &Board| b.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).map(|l| (l.name.clone(), l.kind)).collect::<Vec<_>>();
            if let Some(((layer, _), _)) = cu(b).into_iter().zip(cu(&reference)).find(|(now, was)| now.1 == StackKind::Signal && was.1 == StackKind::Plane) {
                return Err(Error::PlaneMadeSignal { board: b.name.clone(), layer, file: name });
            }
        }
    }
    let mut report = Report::default();
    report.warnings.extend(changed_params);
    report.warnings.append(&mut outside);
    documents_left_out(project, source, &names, &mut report);
    let mut files = vec![];
    let whole = ext(source) == "prjpcb";
    let has: Vec<String> = if whole { names.clone() } else { project.sheets.iter().map(|s| s.file.clone()).chain(project.boards.iter().map(|b| b.file.clone())).collect() };
    let mut added = new::added::Added::new(project, &has);
    if whole {
        report.warnings.extend(added.other_names());
    } else {
        added.none();
    }
    // The sheets as the import read them, for the part parameters it gave each board.
    let mut sheets: Vec<coppercraft_model::Shared<coppercraft_model::sch::Sheet>> = vec![];
    if !project.variants.is_empty() || rel.iter().any(|r| ext(r) == "pcbdoc") {
        let mut scratch = imported.clone();
        for (r, name) in rel.iter().zip(&names).filter(|(r, _)| ext(r) == "schdoc") {
            let doc = coppercraft_altium::sch::SchDoc::read(&src_dir.join(r)).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?;
            sheets.push(crate::sheet(&mut scratch, &doc, name, &mut vec![]).into());
        }
    }
    // A board part has the parameters of the sheets under the top alone, as at import.
    let mut compiled = Project { sheets: sheets.clone(), ..imported.clone() };
    compiled.params.extend(project.params.iter().filter(|p| p.name.eq_ignore_ascii_case(coppercraft_connect::top::TOP_PARAM) && coppercraft_model::param(&imported.params, &p.name).is_none()).cloned());
    let compiled = coppercraft_connect::top::only(std::borrow::Cow::Owned(compiled));
    if whole && !sheets.is_empty() {
        let original = Project { sheets: sheets.clone(), ..imported.clone() };
        report.warnings.extend(added.since(&original, &file_name(source)));
    }
    // Boards after the sheets, whose parts theirs link to.
    let (boards, others): (Vec<_>, Vec<_>) = rel.iter().cloned().zip(names).partition(|(r, _)| ext(r) == "pcbdoc");
    let first_board = others.len();
    let mut new = vec![];
    for (k, (r, name)) in others.into_iter().chain(boards).enumerate() {
        if k == first_board {
            new = added.sheets(&mut report)?;
        }
        let from = src_dir.join(&r);
        let bytes = std::fs::read(&from).map_err(io(&from))?;
        let out = match (ext(&from).as_str(), board_of(project, &name).map(|k| &project.boards[k])) {
            ("pcbdoc", Some(board)) => {
                let mut doc = PcbDoc::from_bytes(&bytes).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?;
                let linked = added.linked(board);
                let board = linked.as_ref().unwrap_or(board);
                write_board(board, &copper::Known::of(board), &compiled.sheets, Some(&project.models), &mut doc, &name, &mut report);
                coppercraft_altium::patch::pcb_doc(&doc, &bytes).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?
            }
            ("schdoc", _) => match sheet_of(project, &name).map(|k| &project.sheets[k]) {
                Some(sheet) => {
                    let err = |e: coppercraft_altium::Error| Error::Read { path: name.clone(), msg: e.to_string() };
                    let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).map_err(err)?).map_err(err)?;
                    let storage = sch::write_sheet(project, &imported, sheet, &mut doc, &mut added, &mut report);
                    let patched = coppercraft_altium::patch::sch_doc(&doc, &bytes).map_err(err)?;
                    match storage {
                        Some(s) => coppercraft_altium::patch::patch_streams(&patched, &[("/Storage", &s)]).map_err(err)?,
                        None => patched,
                    }
                }
                None => bytes,
            },
            ("prjpcb", _) => project_file.take().unwrap_or(bytes),
            _ => bytes,
        };
        files.push((r.to_string_lossy().replace('\\', "/"), out));
    }
    if files.len() == first_board {
        new = added.sheets(&mut report)?;
    }
    new.extend(added.boards(&mut report)?);
    if let Some((_, prj)) = files.first_mut().filter(|_| whole) {
        if let Some((variants, ids)) = file_variants {
            let mut read = crate::variants::original(project, &sheets);
            read.variants = variants;
            coppercraft_connect::variants::resolve(&mut read, &ids);
            let was = crate::variants::build(&read, &read.variants, added.paths(true));
            let now = crate::variants::build(project, &project.variants, added.paths(false));
            let (with, left) = crate::variants::patch(prj, &was, &now);
            *prj = with;
            report.warnings.extend(crate::variants::warning(&file_name(source), &left));
            report.warnings.extend(crate::prj::Prj::parse(&String::from_utf8_lossy(prj)).misplaced_warning());
        }
        *prj = crate::prj::with_documents(prj, &new.iter().map(|f| f.0.clone()).collect::<Vec<_>>());
    }
    files.extend(new);
    // In the order the project lists them, the new ones last.
    let place = |f: &str| rel.iter().position(|r| r.to_string_lossy().replace('\\', "/") == f).unwrap_or(rel.len());
    files.sort_by_key(|f| place(&f.0));
    report.files = files.iter().map(|f| f.0.clone()).collect();
    let mut out = (files, report);
    new::alternates::finish(project, Some(source), parts, &mut out)?;
    Ok(out)
}

/// The sheet that the Altium document `file` was read into, of those that have its name: one made
/// here can have it too.
fn sheet_of(p: &Project, file: &str) -> Option<usize> {
    holder(p.sheets.iter().map(|s| (s.file.as_str(), s.imported)), file)
}

/// [`sheet_of`] for a board.
fn board_of(p: &Project, file: &str) -> Option<usize> {
    holder(p.boards.iter().map(|b| (b.file.as_str(), b.imported)), file)
}

fn holder<'a>(docs: impl Iterator<Item = (&'a str, u32)>, file: &str) -> Option<usize> {
    docs.enumerate().filter(|(_, d)| d.0.eq_ignore_ascii_case(file)).min_by_key(|(_, d)| d.1 == 0).map(|(k, _)| k)
}

/// With a lone document as `source`, name the sheets or boards that it is not (a project gets them
/// as new files). And name the documents of `source` that the design no longer has.
fn documents_left_out(project: &Project, source: &Path, names: &[String], report: &mut Report) {
    let lone = ext(source);
    if lone != "prjpcb" {
        let written = |held: Option<usize>, k: usize, file: &str| held == Some(k) && names.iter().any(|r| r.eq_ignore_ascii_case(file));
        let sheets = project.sheets.iter().enumerate().map(|(k, s)| ("schdoc", "sheet", &s.file, &s.name, written(sheet_of(project, &s.file), k, &s.file)));
        let boards = project.boards.iter().enumerate().map(|(k, b)| ("pcbdoc", "board", &b.file, &b.name, written(board_of(project, &b.file), k, &b.file)));
        for (ext, kind, file, name, _) in sheets.chain(boards).filter(|d| !d.4) {
            let doc = if file.is_empty() { name } else { file };
            let what = "is not in the Altium original, so it was not written: export.altium writes only the document that `source` names (give the .PrjPcb as `source`, or export the whole design as new files with no `source`)";
            if ext == lone {
                report.warnings.push(format!("{doc}: {kind} {name} {what}"));
            }
            report.unwritten.push(Unwritten { file: doc.clone(), object: format!("{kind} {name}"), what: what.into() });
        }
    }
    let listed = if lone == "prjpcb" { " and the .PrjPcb still lists it" } else { "" };
    for name in names.iter().filter(|r| matches!(ext(Path::new(r)).as_str(), "schdoc" | "pcbdoc")) {
        let kind = ext(Path::new(name));
        let kept = project.sheets.iter().any(|s| kind == "schdoc" && s.file.eq_ignore_ascii_case(name)) || project.boards.iter().any(|b| kind == "pcbdoc" && b.file.eq_ignore_ascii_case(name));
        if !kept {
            report.warnings.push(format!("{name}: no longer in the design, but it was copied as the original has it{listed}: remove it in Altium"));
        }
    }
}

/// Every object of `b` that came from `file`, keyed by (stream, record), with the placement of
/// the component it belongs to.
fn by_origin<'a>(b: &'a Board, file: &str) -> BTreeMap<(String, u32), (&'a Item, Option<Placement>)> {
    let mut out = BTreeMap::new();
    let mut add = |it: &'a Item, pl: Option<Placement>| {
        if let Some(Origin { file: f, stream, index }) = &it.origin
            && f == file
            && stream != "Board6"
            // Pour cutouts reuse the origin of the track or arc they were made from.
            && (stream == "Regions6" || !matches!(it.kind, Kind::Region { kind: RegionKind::Cutout, .. }))
        {
            out.entry((stream.clone(), *index)).or_insert((it, pl));
        }
    };
    b.items.iter().chain(&b.shelved).for_each(|it| add(it, None));
    for c in &b.components {
        c.footprint.items.iter().for_each(|it| add(it, Some(c.placement.xf())));
    }
    out
}

fn norm(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if (a - 360.0).abs() < 1e-9 { 0.0 } else { a }
}

fn u(v: i64) -> f64 {
    f64::from(ap::nm_to_units(v))
}

struct Conv<'a> {
    cx: Ctx<'a>,
    nets: usize,
}

impl Conv<'_> {
    /// The Altium layer that imports as `l`, by its [`AL::number`].
    fn layer(&self, l: Layer) -> Option<f64> {
        // Copper only goes on the file's own copper layers: any other id is unused, and an
        // internal plane's position has no signal layer at all.
        let other = if matches!(l, Layer::Copper(_)) { 0..0 } else { 1..75u8 };
        let high = if let Layer::Mechanical(n @ 17..=32) = l { AL::Mechanical(n).number() } else { None };
        high.or_else(|| self.cx.copper.iter().copied().chain(other).find(|&id| self.cx.layer(AL::from_id(id)) == l).map(u32::from)).map(f64::from)
    }
    /// Board-space layer of a footprint item.
    fn side(&self, pl: Option<Placement>, l: Layer) -> Option<f64> {
        self.layer(if pl.is_some_and(|p| p.mirror) { self.cx.flip(l) } else { l })
    }
    fn net(&self, n: Option<NetId>) -> Option<f64> {
        match n {
            None => Some(-1.0),
            Some(NetId(k)) => ((k as usize) < self.nets.min(0xFFFF)).then_some(f64::from(k)),
        }
    }
}

/// Why `k` cannot be put where it is: an Altium internal plane is negative.
fn on_plane(k: &Kind) -> Option<String> {
    let l = match k {
        Kind::Track { layer, .. } | Kind::Arc { layer, .. } | Kind::Fill { layer, .. } => *layer,
        Kind::Text(t) => t.layer,
        _ => return None,
    };
    matches!(l, Layer::Plane(_)).then(|| format!("layer {l:?} is an internal plane, which Altium reads as negative, so copper drawn there would cut the plane"))
}

fn at(pl: Option<Placement>, p: Point) -> Point {
    pl.map_or(p, |pl| pl.apply(p))
}

/// The fields we write back for one object, in board space and Altium units, or `None` with the
/// reason it cannot be written.
fn fields(cv: &Conv, it: &Item, pl: Option<Placement>) -> Result<Vec<f64>, String> {
    let lay = |l: Layer| cv.side(pl, l).ok_or_else(|| format!("layer {l:?} has no Altium layer in this file"));
    let net = cv.net(it.net).ok_or_else(|| "its net is new (add the net in Altium first)".to_string())?;
    Ok(match &it.kind {
        Kind::Track { layer, a, b, width } => {
            let (a, b) = (at(pl, *a), at(pl, *b));
            vec![lay(*layer)?, net, u(a.x), u(a.y), u(b.x), u(b.y), u(*width)]
        }
        Kind::Arc { layer, arc, width } => {
            let mut a = *arc;
            if let Some(pl) = pl {
                a = Arc { centre: pl.apply(a.centre), radius: a.radius, start: pl.angle(a.start), sweep: if pl.mirror { -a.sweep } else { a.sweep } };
            }
            if a.sweep < 0.0 {
                (a.start, a.sweep) = (a.start + a.sweep, -a.sweep);
            }
            let start = norm(a.start);
            let end = if a.sweep >= 360.0 { start + 360.0 } else { norm(start + a.sweep) };
            vec![lay(*layer)?, net, u(a.centre.x), u(a.centre.y), u(a.radius), start, end, u(*width)]
        }
        Kind::Via(v) => {
            let p = at(pl, v.at);
            // A part's via may end on an internal plane, held by its place in the stack once the
            // part has been on the bottom ([`Ctx::flip_via`]).
            let id = |l: Layer| if pl.is_some() { cv.cx.place(l).map(|k| f64::from(cv.cx.copper[k])) } else { cv.layer(l) };
            let l = |l: Layer| id(l).ok_or_else(|| format!("layer {l:?} has no Altium layer in this file"));
            let v = if pl.is_some_and(|pl| pl.mirror) { v.flipped(|l| cv.cx.flip_via(l)) } else { v.clone() };
            let tented = |open: bool| f64::from(u8::from(!open));
            vec![net, u(p.x), u(p.y), u(v.diameter), u(v.hole), l(v.from)?, l(v.to)?, tented(v.mask.open.top), tented(v.mask.open.bottom), v.mask.expansion.map_or(UNSET, u)]
        }
        Kind::Pad(p) => {
            let q = at(pl, p.at);
            // The model's stacks are footprint sides; on a bottom part they land the other way up.
            let (fp_top, fp_bottom) = ((p.shape, p.size), p.bottom.unwrap_or((p.shape, p.size)));
            let ((ts, tz), (bs, bz)) = if pl.is_some_and(|pl| pl.mirror) { (fp_bottom, fp_top) } else { (fp_top, fp_bottom) };
            let (ms, mz) = p.mid.unwrap_or(fp_top);
            let hole = p.hole.as_ref();
            let tented = if pl.is_some_and(|pl| pl.mirror) { p.expansion.tented.swapped() } else { p.expansion.tented };
            vec![
                u(q.x),
                u(q.y),
                pl.map_or(p.angle, |pl| pl.angle(p.angle)),
                net,
                lay(p.layer)?,
                u(tz.x),
                u(tz.y),
                shape_code(ts),
                corner(ts),
                u(bz.x),
                u(bz.y),
                shape_code(bs),
                hole.map_or(0.0, |h| u(h.diameter)),
                // Altium's pads without a hole say plated too.
                f64::from(u8::from(hole.is_none_or(|h| h.plated))),
                p.expansion.mask.map_or(UNSET, u),
                p.expansion.paste.map_or(UNSET, u),
                u(mz.x),
                u(mz.y),
                shape_code(ms),
                f64::from(u8::from(tented.top)),
                f64::from(u8::from(tented.bottom)),
                corner(bs),
                corner(ms),
            ]
        }
        Kind::Text(t) => {
            let q = at(pl, t.at);
            let mirror = t.mirror ^ pl.is_some_and(|pl| pl.mirror);
            vec![u(q.x), u(q.y), pl.map_or(t.angle, |pl| norm(if pl.mirror { pl.rotation - t.angle } else { pl.rotation + t.angle })), net, lay(t.layer)?, u(t.height), u(t.stroke), f64::from(u8::from(mirror))]
        }
        Kind::Fill { layer, a, b, angle } => {
            let (mut a, mut b, mut ang) = (*a, *b, *angle);
            if let Some(pl) = pl {
                let c = pl.apply(pt((a.x + b.x) / 2, (a.y + b.y) / 2));
                let h = pt((b.x - a.x).abs() / 2, (b.y - a.y).abs() / 2);
                (a, b) = (c - h, c + h);
                ang = norm(if pl.mirror { -ang } else { ang } + pl.rotation);
            }
            vec![lay(*layer)?, net, u(a.x), u(a.y), u(b.x), u(b.y), ang]
        }
        _ => return Err("this kind of object is not written back yet".into()),
    })
}

/// Whether a pad's [`fields`] give the inner layers and the bottom the top's size and shape.
fn same_on_every_layer(f: &[f64]) -> bool {
    f[5..8] == f[9..12] && f[5..8] == f[16..19] && f[8] == f[21] && f[8] == f[22]
}

/// An expansion that follows the board rules.
const UNSET: f64 = f64::MIN;

/// Altium's pad shape byte (rounded rectangles are 9 in the per-layer block).
fn shape_code(s: PadShape) -> f64 {
    match s {
        PadShape::Round => 1.0,
        PadShape::Rect => 2.0,
        PadShape::Octagon => 3.0,
        PadShape::RoundRect(_) => 9.0,
    }
}

fn corner(s: PadShape) -> f64 {
    if let PadShape::RoundRect(r) = s { f64::from(r) } else { 0.0 }
}

/// Whether `k` differs from `like` in something [`fields`] (and the pad name) does not cover:
/// a slot or a text string.
fn other_fields_differ(k: &Kind, like: &Kind) -> bool {
    match (k, like) {
        (Kind::Pad(a), Kind::Pad(b)) => a.hole.as_ref().and_then(|h| h.slot) != b.hole.as_ref().and_then(|h| h.slot),
        (Kind::Text(_), Kind::Text(_)) | (Kind::Track { .. }, Kind::Track { .. }) | (Kind::Arc { .. }, Kind::Arc { .. }) | (Kind::Via(_), Kind::Via(_)) | (Kind::Fill { .. }, Kind::Fill { .. }) => false,
        _ => true,
    }
}

fn set_net<P: Primitive>(p: &mut P, v: f64) {
    p.set_net((v >= 0.0).then_some(v as u16));
}

/// Write field `k` of a record of `stream` (indices as in [`fields`]).
fn put(doc: &mut PcbDoc, stream: &str, i: usize, k: usize, v: f64) {
    let iv = v as i32;
    match stream {
        "Tracks6" => {
            let t = &mut doc.tracks_mut()[i];
            match k {
                0 => _ = t.set_layer(AL::from_v7_id(v as u32)),
                1 => set_net(t, v),
                2 => t.set_x1(iv),
                3 => t.set_y1(iv),
                4 => t.set_x2(iv),
                5 => t.set_y2(iv),
                _ => t.set_width(iv),
            }
        }
        "Arcs6" => {
            let t = &mut doc.arcs_mut()[i];
            match k {
                0 => _ = t.set_layer(AL::from_v7_id(v as u32)),
                1 => set_net(t, v),
                2 => t.set_cx(iv),
                3 => t.set_cy(iv),
                4 => t.set_radius(iv),
                5 => t.set_start_angle(v),
                6 => t.set_end_angle(v),
                _ => t.set_width(iv),
            }
        }
        "Vias6" => {
            let t = &mut doc.vias_mut()[i];
            let was = (t.tented(), t.mask_from_rule());
            match k {
                0 => set_net(t, v),
                1 => t.set_x(iv),
                2 => t.set_y(iv),
                3 => t.set_diameter(iv),
                4 => t.set_hole(iv),
                5 => {
                    let to = t.to_layer_id();
                    t.set_layers(v as u8, to);
                }
                6 => {
                    let from = t.from_layer_id();
                    t.set_layers(from, v as u8);
                }
                7 => t.set_tented(v != 0.0, t.tented().1),
                8 => t.set_tented(t.tented().0, v != 0.0),
                _ => t.set_mask_expansion((v != UNSET).then_some(iv)),
            }
            if (t.tented(), t.mask_from_rule()) != was {
                t.own_tenting();
            }
        }
        "Pads6" => {
            let t = &mut doc.pads_mut()[i];
            // The main record keeps rounded rectangles as round; the per-layer block (32 slots:
            // top, 30 inner, bottom) has the real shape at 532 and corner radius at 564.
            let main = |v: f64| if v == 9.0 { 1 } else { v as u8 };
            // A slot along the pad's Y was read as the pad turned a quarter with its sizes swapped.
            let turned = t.slot_along_y();
            let k = match k {
                5 | 9 | 16 if turned => k + 1,
                6 | 10 | 17 if turned => k - 1,
                k => k,
            };
            match k {
                0 => t.set_x(iv),
                1 => t.set_y(iv),
                2 => t.set_rotation(if turned { (v - 90.0).rem_euclid(360.0) } else { v }),
                3 => set_net(t, v),
                4 => _ = t.set_layer(AL::from_v7_id(v as u32)),
                5 => t.set_top_size_x(iv),
                6 => t.set_top_size_y(iv),
                7 => {
                    t.set_shapes(main(v), t.mid_shape(), t.bottom_shape());
                    t.patch_size_shape(532, &[v as u8]);
                }
                8 => _ = t.patch_size_shape(564, &[v as u8]),
                9 => t.set_bottom_size_x(iv),
                10 => t.set_bottom_size_y(iv),
                11 => {
                    t.set_shapes(t.top_shape(), t.mid_shape(), main(v));
                    t.patch_size_shape(563, &[v as u8]);
                }
                12 => t.set_hole(iv),
                13 => t.set_plated(v != 0.0),
                // Expansion values (paste 86, mask 90) and modes (101, 102): 2 manual, 1 rules.
                14 => {
                    t.patch(102, &[if v == UNSET { 1 } else { 2 }]);
                    if v != UNSET {
                        t.patch(90, &iv.to_le_bytes());
                    }
                }
                15 => {
                    t.patch(101, &[if v == UNSET { 1 } else { 2 }]);
                    if v != UNSET {
                        t.patch(86, &iv.to_le_bytes());
                    }
                }
                // The inner layers: the top's size and shape unless the pad has its own.
                16 => t.set_mid_size_x(iv),
                17 => t.set_mid_size_y(iv),
                18 => {
                    t.set_shapes(t.top_shape(), main(v), t.bottom_shape());
                    t.patch_size_shape(533, &[v as u8; 30]);
                }
                19 => t.set_tented(v != 0.0, t.tented().1),
                20 => t.set_tented(t.tented().0, v != 0.0),
                21 => _ = t.patch_size_shape(595, &[v as u8]),
                _ => _ = t.patch_size_shape(565, &[v as u8; 30]),
            }
        }
        "Texts6" => {
            let t = &mut doc.texts_mut()[i];
            match k {
                0 => t.set_x(iv),
                1 => t.set_y(iv),
                2 => t.set_rotation(v),
                3 => set_net(t, v),
                4 => _ = t.set_layer(AL::from_v7_id(v as u32)),
                5 => t.set_height(iv),
                6 => t.set_stroke_width(iv),
                _ => t.set_mirrored(v != 0.0),
            }
        }
        "Fills6" => {
            let t = &mut doc.fills_mut()[i];
            match k {
                0 => _ = t.set_layer(AL::from_v7_id(v as u32)),
                1 => set_net(t, v),
                2 => t.set_x1(iv),
                3 => t.set_y1(iv),
                4 => t.set_x2(iv),
                5 => t.set_y2(iv),
                _ => t.set_rotation(v),
            }
        }
        _ => {}
    }
}

/// Altium's usual colours of a port's border and name, and of its inside.
pub(crate) const PORT_LINE: i64 = 128;
pub(crate) const PORT_FILL: i64 = 8_454_143;
/// The colour Altium gives a new signal harness.
pub(crate) const HARNESS_LINE: i64 = 15_187_117;
const STREAMS: [&str; 6] = ["Tracks6", "Arcs6", "Vias6", "Pads6", "Texts6", "Fills6"];

/// Altium's float format in property records (` 9.00000000000000E+0001`), or plain digits when
/// the original value was written that way.
fn fmt_float(v: f64, like: &str) -> String {
    if !like.contains(['E', 'e']) {
        let s = format!("{v:.6}");
        return s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if v == 0.0 {
        return " 0.00000000000000E+0000".into();
    }
    let e = v.abs().log10().floor() as i32;
    let m = v.abs() / 10f64.powi(e);
    let (m, e) = if format!("{m:.14}").starts_with("10") { (m / 10.0, e + 1) } else { (m, e) };
    format!("{}{m:.14}E{}{:04}", if v < 0.0 { '-' } else { ' ' }, if e < 0 { '-' } else { '+' }, e.abs())
}

/// A length in mil the way Altium writes it (`4370mil`, `4370.5mil`).
fn fmt_mil(units: i32) -> String {
    let s = format!("{:.4}", f64::from(units) / 10_000.0);
    format!("{}mil", s.trim_end_matches('0').trim_end_matches('.'))
}

/// Set the string of Texts6 record `i`: the narrow copy and its WideStrings6 twin.
/// The Altium font of a text: (name, bold, italic) for TrueType, none for stroke.
fn true_type(t: &coppercraft_model::pcb::Text) -> Option<(&str, bool, bool)> {
    match &t.font {
        coppercraft_model::pcb::TextFont::Stroke | coppercraft_model::pcb::TextFont::StrokeAltium => None,
        coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } => Some((family.as_str(), *bold, *italic)),
    }
}

fn set_text_string(doc: &mut PcbDoc, i: usize, s: &str) {
    let narrow: String = s.chars().map(|c| if c.is_ascii() { c } else { '?' }).collect();
    let t = &mut doc.texts_mut()[i];
    t.set_text(&narrow);
    if let Some(w) = t.wide_index()
        && let Some(w) = doc.wide_strings_mut().iter_mut().find(|x| x.index() == w)
    {
        w.set_text(s);
    }
}

/// Whether Texts6 record `i` is a component's designator (`Some(true)`) or comment
/// (`Some(false)`) string, which follow the component rather than the text item.
fn special_text(doc: &PcbDoc, i: usize) -> Option<bool> {
    let t = doc.texts().get(i)?;
    t.component()?;
    let m = t.prim().sub(0);
    if m.get(41) == Some(&1) {
        Some(true)
    } else if m.get(40) == Some(&1) {
        Some(false)
    } else {
        None
    }
}

/// A boolean property in the case style the record already uses (`TRUE`, `True`).
fn set_bool(rec: &mut PropRecord, key: &str, v: bool) {
    let lower = rec.get(key).is_some_and(|l| l.chars().any(|c| c.is_ascii_lowercase()));
    let s = if v { "TRUE" } else { "FALSE" };
    rec.set(key, &if lower { s[..1].to_string() + &s[1..].to_ascii_lowercase() } else { s.to_string() });
}

fn param<'a>(c: &'a coppercraft_model::pcb::Component, name: &str) -> Option<&'a str> {
    c.params.iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.value.as_str())
}

/// Altium separates the values of a record with `|`, so a part's texts cannot hold one.
fn bars(file: &str, c: &coppercraft_model::pcb::Component) -> Option<String> {
    let has = c.designator.contains('|') || c.footprint.name.contains('|') || param(c, "Description").is_some_and(|d| d.contains('|'));
    has.then(|| format!("{file}: part {} has a | in its designator, description or footprint name, which Altium's records cannot hold: it was written as ?", c.designator))
}

/// Write the properties of a kept component that are not its placement: designator (with its
/// designator texts), comment (with its comment texts), description and lock.
fn put_component_props(doc: &mut PcbDoc, i: usize, c: &coppercraft_model::pcb::Component, was: &coppercraft_model::pcb::Component, file: &str, report: &mut Report) -> bool {
    let mut any = false;
    if (&c.designator, param(c, "Description")) != (&was.designator, param(was, "Description")) {
        report.warnings.extend(bars(file, c));
    }
    let texts = |doc: &PcbDoc, designator: bool, old: &str| -> Vec<usize> {
        (0..doc.texts().len()).filter(|&t| doc.texts()[t].component() == Some(i as u16) && special_text(doc, t) == Some(designator) && doc.text_string(&doc.texts()[t]) == old).collect()
    };
    if c.designator != was.designator {
        // A part of a repeated sheet has two names: its own on the board and the one on the sheet.
        let shown = crate::pcb::names(doc).swap_remove(i).unwrap_or_else(|| was.designator.clone());
        let sheet = doc.designator(i).unwrap_or_else(|| shown.clone());
        let source = if sheet == shown { Some(c.designator.as_str()) } else { shown.strip_prefix(sheet.as_str()).and_then(|channel| c.designator.strip_suffix(channel)).filter(|d| !d.is_empty()) };
        if let Some(source) = source.filter(|s| *s != sheet) {
            doc.components_mut()[i].set("SOURCEDESIGNATOR", source);
        }
        for t in texts(doc, true, &shown) {
            set_text_string(doc, t, &c.designator);
            *report.changed.entry("Texts6".into()).or_default() += 1;
        }
        any = true;
    }
    if let (Some(new), Some(old)) = (param(c, "Comment"), param(was, "Comment"))
        && new != old
    {
        for t in texts(doc, false, old) {
            set_text_string(doc, t, new);
            *report.changed.entry("Texts6".into()).or_default() += 1;
        }
    }
    if param(c, "Description") != param(was, "Description") {
        doc.components_mut()[i].set("SOURCEDESCRIPTION", param(c, "Description").unwrap_or_default());
        any = true;
    }
    // A project imported before the height was read has none, which leaves Altium's.
    if let Some(h) = param(c, COMPONENT_HEIGHT).filter(|h| param(was, COMPONENT_HEIGHT) != Some(*h)) {
        doc.components_mut()[i].set("HEIGHT", h);
        any = true;
    }
    if c.locked != was.locked {
        set_bool(&mut doc.components_mut()[i], "LOCKED", c.locked);
        any = true;
    }
    let other = |c: &coppercraft_model::pcb::Component| c.params.iter().filter(|p| !["Comment", "Description", COMPONENT_KIND, COMPONENT_HEIGHT].iter().any(|n| p.name.eq_ignore_ascii_case(n))).map(|p| (p.name.clone(), p.value.clone())).collect::<Vec<_>>();
    if other(c) != other(was) || (param(c, "Comment").is_none() && param(was, "Comment").is_some()) {
        report.warnings.push(format!("{file}: parameters of {} other than Comment and Description are not written back to the PcbDoc yet (they live on the schematic: change them there)", c.designator));
    }
    any |= put_part_type(&mut doc.components_mut()[i], c, was, file, report);
    // A part added again under its old name can come with a new part on the sheet.
    if c.unique_id.starts_with('\\') && c.unique_id != was.unique_id {
        doc.components_mut()[i].set("SOURCEUNIQUEID", &c.unique_id);
        any = true;
    }
    if c.footprint.name != was.footprint.name || parts::swapped(c, was) {
        parts::name_footprint(doc, i, c);
        any = true;
    }
    any
}

/// Write a board part's Type when it changed. A project imported before the Type was read has
/// none on its parts, so losing it is reported and Altium's stays.
fn put_part_type(rec: &mut PropRecord, c: &coppercraft_model::pcb::Component, was: &coppercraft_model::pcb::Component, file: &str, report: &mut Report) -> bool {
    if c.kind() == was.kind() {
        return false;
    }
    match c.kind().map(crate::part_type::field) {
        Some(Ok(Some((k, n)))) => {
            crate::part_type::FIELDS.iter().for_each(|f| _ = rec.remove(f));
            rec.set(k, &n.to_string());
            true
        }
        _ => {
            report.warnings.push(format!("{file}: the Type of {} is not written back, and stays as Altium has it: change it there", c.designator));
            false
        }
    }
}

/// Move a Components6 record to `pl`, flipping it to the other side when its mirror changed.
fn put_component(rec: &mut PropRecord, old: BoardPlacement, pl: BoardPlacement) {
    if old.mirror != pl.mirror {
        let lower = rec.get("LAYER").is_some_and(|l| l.chars().any(|c| c.is_ascii_lowercase()));
        let side = if pl.mirror { "BOTTOM" } else { "TOP" };
        rec.set("LAYER", &if lower { side[..1].to_string() + &side[1..].to_ascii_lowercase() } else { side.to_string() });
    }
    if old.at.x != pl.at.x {
        rec.set("X", &fmt_mil(ap::nm_to_units(pl.at.x)));
    }
    if old.at.y != pl.at.y {
        rec.set("Y", &fmt_mil(ap::nm_to_units(pl.at.y)));
    }
    if old.rotation != pl.rotation {
        let like = rec.get("ROTATION").unwrap_or_default();
        rec.set("ROTATION", &fmt_float(norm(pl.rotation), &like));
    }
}

/// `(x, y)` turned by `deg`, exactly for quarter turns.
fn turn(x: f64, y: f64, deg: f64) -> (f64, f64) {
    let d = norm(deg);
    if d == 0.0 {
        (x, y)
    } else if d == 90.0 {
        (-y, x)
    } else if d == 180.0 {
        (-x, -y)
    } else if d == 270.0 {
        (y, -x)
    } else {
        let (s, c) = d.to_radians().sin_cos();
        (x * c - y * s, x * s + y * c)
    }
}

/// A component move in Altium units: a board point through the old placement's frame into the
/// new one, the same mapping the import and [`fields`] use for footprint primitives.
#[derive(Clone, Copy)]
struct Move {
    old: Placement,
    new: Placement,
}

impl Move {
    fn p(&self, x: f64, y: f64) -> (f64, f64) {
        let (o, n) = (self.old, self.new);
        let (x, y) = turn(x - u(o.at.x), y - u(o.at.y), -o.rotation);
        let x = if o.mirror != n.mirror { -x } else { x };
        let (x, y) = turn(x, y, n.rotation);
        (x + u(n.at.x), y + u(n.at.y))
    }
    /// A board angle of something drawn in the footprint (pads, arcs, model rotation).
    fn angle(&self, a: f64) -> f64 {
        let (o, n) = (self.old, self.new);
        let d = a - o.rotation;
        norm(if o.mirror != n.mirror { 180.0 - d } else { d } + n.rotation)
    }
}

/// The Altium layer `l` becomes when its component changes side, `None` when it stays.
fn flipped(cv: &Conv, l: AL) -> Option<AL> {
    let m = cv.cx.layer(l);
    let f = cv.cx.flip(m);
    (f != m).then(|| cv.layer(f).map(|id| AL::from_v7_id(id as u32))).flatten()
}

/// The one byte Altium layer and its `V7_LAYER` name for a footprint object on `l` in `doc`
/// (written as `file`), of a part on the other side of the board when there is a `flip`.
pub(super) fn footprint_layer(doc: &PcbDoc, file: &str, flip: Option<Flip>, l: Layer) -> Option<(u8, String)> {
    let cv = Conv { cx: Ctx::new(file, doc, &[]), nets: 0 };
    let al = AL::from_v7_id(cv.layer(flip.map_or(l, |f| l.other_side(f)))? as u32);
    Some((al.byte(), object_layer_name(al)?))
}

/// The `V7_LAYER` name of any layer a footprint object can be on.
fn object_layer_name(l: AL) -> Option<String> {
    v7_name(l).or_else(|| {
        Some(match l {
            AL::Mechanical(k) => format!("MECHANICAL{k}"),
            AL::Plane(k) => format!("PLANE{k}"),
            AL::KeepOut => "KEEPOUT".into(),
            AL::MultiLayer => "MULTILAYER".into(),
            AL::DrillGuide => "DRILLGUIDE".into(),
            AL::DrillDrawing => "DRILLDRAWING".into(),
            _ => return None,
        })
    })
}

/// The `V7_LAYER` name of a signal, overlay, paste or solder layer.
fn v7_name(l: AL) -> Option<String> {
    Some(match l {
        AL::Top => "TOP".into(),
        AL::Bottom => "BOTTOM".into(),
        AL::Mid(k) => format!("MID{k}"),
        AL::TopOverlay => "TOPOVERLAY".into(),
        AL::BottomOverlay => "BOTTOMOVERLAY".into(),
        AL::TopPaste => "TOPPASTE".into(),
        AL::BottomPaste => "BOTTOMPASTE".into(),
        AL::TopSolder => "TOPSOLDER".into(),
        AL::BottomSolder => "BOTTOMSOLDER".into(),
        _ => return None,
    })
}

/// Whether record `i` of `stream` is a keepout import revision `rev` read as a region.
fn keepout_region(doc: &PcbDoc, cv: &Conv, stream: &str, i: usize, rev: u32) -> bool {
    let layer = match stream {
        "Tracks6" => doc.tracks()[i].layer(),
        "Arcs6" => doc.arcs()[i].layer(),
        "Fills6" => doc.fills()[i].layer(),
        "Regions6" => doc.regions()[i].v7_layer().unwrap_or(doc.regions()[i].layer()),
        _ => return false,
    };
    keepout::is_region(rev, keepout::flagged(doc, stream, i), cv.cx.layer(layer))
}

/// How many keepouts on copper layers the file has, which a board from before
/// [`keepout::KEEPOUT_REV`] has as copper.
fn copper_keepouts(doc: &PcbDoc, cv: &Conv) -> usize {
    let streams = [("Tracks6", doc.tracks().len()), ("Arcs6", doc.arcs().len()), ("Fills6", doc.fills().len()), ("Regions6", doc.regions().len())];
    streams.into_iter().map(|(s, n)| (0..n).filter(|&i| keepout_region(doc, cv, s, i, keepout::KEEPOUT_REV)).count()).sum()
}

/// Move record `i` of a keepout drawn as a track, arc or fill, which is a region here.
fn move_keepout(doc: &mut PcbDoc, cv: &Conv, stream: &str, i: usize, m: &Move) {
    let flips = m.old.mirror != m.new.mirror;
    let r = |(x, y): (f64, f64)| (x.round() as i32, y.round() as i32);
    let p = |x: i32, y: i32| r(m.p(f64::from(x), f64::from(y)));
    let side = |l: AL| if flips { flipped(cv, l) } else { None };
    match stream {
        "Tracks6" => {
            let t = &mut doc.tracks_mut()[i];
            let (a, b) = (p(t.x1(), t.y1()), p(t.x2(), t.y2()));
            t.set_x1(a.0);
            t.set_y1(a.1);
            t.set_x2(b.0);
            t.set_y2(b.1);
            if let Some(l) = side(t.layer()) {
                t.set_layer(l);
            }
        }
        "Arcs6" => {
            let t = &mut doc.arcs_mut()[i];
            let (c, (s, e)) = (p(t.cx(), t.cy()), (t.start_angle(), t.end_angle()));
            t.set_cx(c.0);
            t.set_cy(c.1);
            // Seen from the other side it runs the other way; a full circle starts anywhere.
            if (e - s).abs() < 360.0 && s != e {
                let (s, e) = if flips { (e, s) } else { (s, e) };
                t.set_start_angle(m.angle(s));
                t.set_end_angle(m.angle(e));
            }
            if let Some(l) = side(t.layer()) {
                t.set_layer(l);
            }
        }
        "Fills6" => {
            let t = &mut doc.fills_mut()[i];
            let (x, y) = m.p((f64::from(t.x1()) + f64::from(t.x2())) / 2.0, (f64::from(t.y1()) + f64::from(t.y2())) / 2.0);
            let (w, h) = (f64::from(t.x2() - t.x1()).abs() / 2.0, f64::from(t.y2() - t.y1()).abs() / 2.0);
            let (a, b, turn) = (r((x - w, y - h)), r((x + w, y + h)), m.angle(t.rotation()));
            t.set_x1(a.0);
            t.set_y1(a.1);
            t.set_x2(b.0);
            t.set_y2(b.1);
            t.set_rotation(if flips { norm(turn - 180.0) } else { turn });
            if let Some(l) = side(t.layer()) {
                t.set_layer(l);
            }
        }
        _ => {}
    }
}

/// Records of a moved component that have no native twin to compare: regions, keepouts drawn as
/// something else (from import revision `rev` they are regions here) and 3D bodies
/// (both encodings), and designator or comment texts that are hidden. They move rigidly.
fn carry(doc: &mut PcbDoc, cv: &Conv, ci: u16, m: Move, rev: u32, seen: &dyn Fn(u32) -> bool, report: &mut Report) {
    let f = |x, y| m.p(x, y);
    let angle = |a| m.angle(a);
    let flips = m.old.mirror != m.new.mirror;
    let rigid = ap::Rigid { f: &f, angle: &angle, mirrors: flips };
    // A flipped component's layers swap sides: the layer byte, and `V7_LAYER` when it is written.
    let side = |props: &mut PropRecord, now: AL| -> Option<u8> {
        let to = flipped(cv, props.get("V7_LAYER").and_then(|n| AL::from_v7_name(&n)).unwrap_or(now))?;
        // Only the name tells Mechanical 17 to 32 apart.
        if props.get("V7_LAYER").is_some() || to.id().is_none() {
            props.set("V7_LAYER", &object_layer_name(to)?);
        }
        Some(to.byte())
    };
    let count = |report: &mut Report, s: &str| *report.changed.entry(s.into()).or_default() += 1;
    for (shape, s) in [(false, "Regions6"), (true, "ShapeBasedRegions6")] {
        let rs = if shape { doc.shape_regions_mut() } else { doc.regions_mut() };
        for r in rs.iter_mut().filter(|r| r.component() == Some(ci)) {
            r.transform(shape, &rigid);
            let mut props = r.props();
            if flips && let Some(id) = side(&mut props, r.layer()) {
                r.set_layer_id(id);
                r.set_props(&props);
            }
            count(report, s);
        }
    }
    for (s, n) in [("Tracks6", doc.tracks().len()), ("Arcs6", doc.arcs().len()), ("Fills6", doc.fills().len())] {
        for i in 0..n {
            if owner_of(doc, s, i) == Some(ci) && keepout_region(doc, cv, s, i, rev) {
                move_keepout(doc, cv, s, i, &m);
                count(report, s);
            }
        }
    }
    for (shape, s) in [(false, "ComponentBodies6"), (true, "ShapeBasedComponentBodies6")] {
        let bs = if shape { doc.shape_bodies_mut() } else { doc.bodies_mut() };
        for b in bs.iter_mut().filter(|b| b.component() == Some(ci)) {
            b.transform(shape, &rigid);
            let mut props = b.props();
            let len = |k: &str| props.get(k).and_then(|v| ap::units::parse_length(&v)).map(f64::from);
            let at = (len("MODEL.2D.X"), len("MODEL.2D.Y"));
            if let (Some(x), Some(y)) = at {
                let (x, y) = m.p(x, y);
                props.set("MODEL.2D.X", &fmt_mil(x.round() as i32));
                props.set("MODEL.2D.Y", &fmt_mil(y.round() as i32));
            }
            if let Some(r) = props.get_f64("MODEL.2D.ROTATION") {
                let like = props.get("MODEL.2D.ROTATION").unwrap_or_default();
                props.set("MODEL.2D.ROTATION", &fmt_float(m.angle(r), &like));
            }
            if flips && let Some(id) = side(&mut props, b.layer()) {
                b.set_layer_id(id);
            }
            b.set_props(&props);
            count(report, s);
        }
    }
    for (i, t) in doc.texts_mut().iter_mut().enumerate() {
        if t.component() == Some(ci) && !seen(i as u32) {
            let (x, y) = m.p(f64::from(t.x()), f64::from(t.y()));
            t.set_x(x.round() as i32);
            t.set_y(y.round() as i32);
            // Record angles, not frame angles: this is also right for a text that changes side.
            let turned = m.angle(t.rotation());
            if turned != norm(t.rotation()) {
                t.set_rotation(turned);
            }
            if flips {
                t.set_mirrored(!t.mirrored());
                if let Some(l) = flipped(cv, t.layer()) {
                    t.set_layer(l);
                }
            }
            count(report, "Texts6");
        }
    }
}

/// The vertex number of an outline key (`VX12` with prefix `VX` is 12).
fn vertex_no(key: &str, prefix: &str) -> Option<usize> {
    key.strip_prefix(prefix).filter(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))?.parse().ok()
}

const VERTEX_KEYS: [&str; 8] = ["VX", "VY", "KIND", "CX", "CY", "SA", "EA", "R"];

/// Write an edited pour into its Polygons6 record `i`: net, name, pour order, island removal and
/// outline. The fill stays as Altium poured it: it moves with a pour moved whole and takes a new
/// net with it, and a warning asks for a repour in Altium whenever the outline or net changed.
/// Returns whether anything was written.
fn write_pour(doc: &mut PcbDoc, cv: &Conv, i: usize, (now, net): (&Pour, Option<NetId>), (was, was_net): (&Pour, Option<NetId>), file: &str, report: &mut Report) -> bool {
    let name = &now.name;
    let warn = |report: &mut Report, msg: String| report.warnings.push(format!("{file}: polygon {name} {msg}"));
    if i >= doc.polygons().len() {
        return false;
    }
    if now.layer != was.layer {
        warn(report, "moved to another layer, which is not written back yet (change its layer in Altium)".into());
        return false;
    }
    if now.settings != was.settings {
        warn(report, "has its own pour settings, which are not written back yet (set them in Altium's polygon dialog)".into());
    }
    let (mut any, mut repour) = (false, None);
    let mut renet = None;
    let mut shift = None;
    {
        let rec = &mut doc.polygons_mut()[i];
        if net != was_net {
            match cv.net(net) {
                None => warn(report, "is on a net that is new here, which is not written back (add the net in Altium first)".into()),
                Some(v) => {
                    if v < 0.0 {
                        rec.remove("NET");
                    } else {
                        rec.set("NET", &(v as u32).to_string());
                    }
                    renet = Some(v);
                    repour = Some("is on a new net");
                }
            }
        }
        // Boards imported before the character codes were read have them as the name.
        let name = crate::pcb::polygon_name(&now.name);
        if name != was.name {
            rec.set("NAME", &crate::pcb::polygon_codes(&name));
            any = true;
        }
        if now.order != was.order {
            rec.set("POURINDEX", &now.order.to_string());
            any = true;
        }
        if now.remove_islands != was.remove_islands {
            set_bool(rec, "REMOVEDEAD", now.remove_islands);
            any = true;
        }
        if now.outline != was.outline && now.outline.len() >= 3 && !was.outline.is_empty() {
            let n = rec.pairs().iter().filter_map(|(k, _)| vertex_no(k, "VX")).max().map_or(0, |m| m + 1);
            let arc = |rec: &PropRecord, k: usize| rec.get_i64(&format!("KIND{k}")) == Some(1);
            let d = (now.outline[0].x - was.outline[0].x, now.outline[0].y - was.outline[0].y);
            let moved = now.outline.len() == was.outline.len() && now.outline.iter().zip(&was.outline).all(|(a, b)| (a.x - b.x, a.y - b.y) == d);
            if moved {
                // Moved whole: every vertex and arc centre shifts, arcs and all.
                let du = (ap::nm_to_units(d.0), ap::nm_to_units(d.1));
                for k in 0..n {
                    let keys: &[(&str, i32)] = if arc(rec, k) { &[("VX", du.0), ("VY", du.1), ("CX", du.0), ("CY", du.1)] } else { &[("VX", du.0), ("VY", du.1)] };
                    for &(key, by) in keys {
                        let key = format!("{key}{k}");
                        if let Some(v) = rec.get(&key).and_then(|v| ap::units::parse_length(&v)) {
                            rec.set(&key, &fmt_mil(v + by));
                        }
                    }
                }
                shift = Some((f64::from(du.0), f64::from(du.1)));
                repour = Some("moved (its fill moved with it)");
            } else {
                pours::reshape(rec, &now.outline);
                repour = Some("changed shape (its fill is from before the edit)");
            }
        }
        any |= repour.is_some();
    }
    let rigid_f = |x: f64, y: f64| shift.map_or((x, y), |(dx, dy)| (x + dx, y + dy));
    let same = |a: f64| a;
    let rigid = ap::Rigid { f: &rigid_f, angle: &same, mirrors: false };
    for (shape, s) in [(false, "Regions6"), (true, "ShapeBasedRegions6")] {
        let rs = if shape { doc.shape_regions_mut() } else { doc.regions_mut() };
        let mut n = 0;
        for r in rs.iter_mut().filter(|r| r.polygon() == Some(i as u16)) {
            if let Some(v) = renet {
                set_net(r, v);
            }
            if shift.is_some() {
                r.transform(shape, &rigid);
            }
            n += usize::from(renet.is_some() || shift.is_some());
        }
        if n > 0 {
            *report.changed.entry(s.into()).or_default() += n;
        }
    }
    if let Some(why) = repour {
        warn(report, format!("{why}: repour it in Altium (Tools > Polygon Pours > Repour All) before making outputs"));
    }
    any
}

/// Whether a part on the bottom has a via that does not go right through.
fn blind_in_bottom_part(b: &Board) -> bool {
    let through = (Layer::Copper(0), Layer::Copper(b.stack.copper_count().max(2) as u8 - 1));
    b.components.iter().filter(|c| c.bottom()).flat_map(|c| &c.footprint.items).any(|i| matches!(&i.kind, Kind::Via(v) if (v.from, v.to) != through))
}

/// Read the pads of `reference` as import revision `rev` did: before [`crate::pcb::MID_REV`]
/// without their own inner size, and before [`crate::pcb::LAYERS_REV`] without one from a size for
/// each layer. So a board that never had it does not flatten the file's.
fn forget_mids(reference: &mut Board, doc: &PcbDoc, rev: u32) {
    let forget = |it: &mut Item, mirror: bool| {
        let layers = it.origin.as_ref().and_then(|o| doc.pads().get(o.index as usize)).is_some_and(|a| a.stack_mode() == 2);
        if let Kind::Pad(p) = &mut it.kind
            && (rev < crate::pcb::MID_REV || layers)
        {
            // Turning a bottom part's sides over kept the board's top size, which stood in for it.
            p.mid = p.bottom.filter(|b| rev >= crate::pcb::MID_REV && mirror && *b != (p.shape, p.size));
        }
    };
    reference.items.iter_mut().for_each(|it| forget(it, false));
    for c in reference.components.iter_mut() {
        let mirror = c.placement.xf().mirror;
        c.footprint.items.iter_mut().for_each(|it| forget(it, mirror));
    }
}

/// Pad `now` with the shape `was` has on the board's bottom, where it has the one an import read there
/// before the bottom's own corner radius was. `mirror`: the part was on the bottom in the file, so that
/// side is its top. `rev`: the project's import revision, as in [`forget_mids`].
fn own_bottom(a: &ap::Pad, now: &Item, was: &Item, mirror: bool, rev: u32) -> Option<Item> {
    let (Kind::Pad(p), Kind::Pad(then)) = (&now.kind, &was.kind) else { return None };
    let under = |p: &Pad| if mirror { p.shape } else { p.bottom.map_or(p.shape, |b| b.0) };
    if a.layer() != AL::MultiLayer || a.stack_mode() == 0 || under(p) == under(then) || under(p) != crate::pcb::plain_bottom(a) {
        return None;
    }
    let mut p = p.clone();
    let top = (p.shape, p.size);
    if mirror {
        (p.bottom, p.mid, p.shape) = (p.bottom.or(Some(top)), p.mid.or((rev >= crate::pcb::MID_REV).then_some(top)), under(then));
    } else {
        p.bottom = Some((under(then), p.bottom.map_or(p.size, |b| b.1)));
    }
    Some(Item { kind: Kind::Pad(p), ..now.clone() })
}

/// A pad's size and shape on the inner layers.
fn mid(p: &Pad) -> (PadShape, Point) {
    p.mid.unwrap_or((p.shape, p.size))
}

/// The inner layers of pad `a`, whose copper there the project has as it was read, `then`: true
/// when that is not what the file has, so writing the pad must leave them as they are.
fn inner_unread(a: &ap::Pad, then: &Pad) -> bool {
    match crate::pcb::inner(a) {
        Ok(own) => own.is_some_and(|own| own != mid(then)),
        Err(()) => true,
    }
}

/// Write the inner layers of pad `i`, whose edit from `b` to `a` its middle fields
/// cannot take: it has a size for each layer, or inner copper the project never read. False, with
/// nothing done, for any other pad.
fn write_inner((doc, i): (&mut PcbDoc, usize), a: &Pad, b: &Pad, any: &mut bool, report: &mut Report, file: &str) -> bool {
    let first = crate::pcb::first_apart(doc, &doc.pads()[i]);
    let t = &mut doc.pads_mut()[i];
    let unread = inner_unread(t, b);
    let layers = t.stack_mode() == 2;
    // A pad whose unread inner size was set since is written like any other.
    if !layers && (!unread || a.mid != b.mid) {
        return false;
    }
    let uneven = first || layers && crate::pcb::inner(t).is_err();
    if uneven && a.mid != b.mid {
        report.warnings.push(format!("{file}: the new inner size of pad {} was not written back: its inner layers have a size each in Altium, which are not read, so change them there", a.name));
    } else if !uneven && mid(a) != mid(b) && (!unread || a.mid != b.mid) {
        let (shape, size) = mid(a);
        let size = if t.slot_along_y() { (size.y, size.x) } else { (size.x, size.y) };
        t.set_inner_layers((ap::nm_to_units(size.0), ap::nm_to_units(size.1)), shape_code(shape) as u8, corner(shape) as u8);
        *any = true;
    }
    true
}

/// Pours shelved or restored since the import: SHELVED follows, and a shelved polygon's poured
/// copper is taken out of the file. Returns the polygons it wrote.
fn write_shelf(board: &Board, reference: &Board, doc: &mut PcbDoc, file: &str, report: &mut Report) -> Vec<u32> {
    let shelf = |b: &Board| -> BTreeSet<u32> { b.shelved.iter().filter_map(|it| it.origin.as_ref().filter(|o| o.file == file && o.stream == "Polygons6").map(|o| o.index)).collect() };
    let (now, was) = (shelf(board), shelf(reference));
    let mut wrote = vec![];
    for (i, shelved) in now.difference(&was).map(|&i| (i, true)).chain(was.difference(&now).map(|&i| (i, false))) {
        let Some((pour, _)) = board.items.iter().chain(&board.shelved).find_map(|it| match (&it.kind, &it.origin) {
            (Kind::Pour(p), Some(o)) if o.file == file && o.stream == "Polygons6" && o.index == i => Some((p, it)),
            _ => None,
        }) else {
            continue; // Deleted, which is warned about with the other deletions.
        };
        // An import from before there was a shelf holds it on the board, empty and never poured.
        if !shelved && pour.fill.is_empty() && pour.poured == 0 {
            continue;
        }
        let k = i as usize;
        if k >= doc.polygons().len() {
            continue;
        }
        set_bool(&mut doc.polygons_mut()[k], "SHELVED", shelved);
        wrote.push(i);
        let name = &pour.name;
        if !shelved {
            report.warnings.push(format!("{file}: polygon {name} was restored, and its fill is not written back: repour it in Altium (Tools > Polygon Pours > Repour All) before making outputs"));
            continue;
        }
        let mine = Some(i as u16);
        for stream in ["Regions6", "ShapeBasedRegions6"] {
            let rs = if stream == "Regions6" { doc.regions() } else { doc.shape_regions() };
            let idx: Vec<usize> = rs.iter().enumerate().filter(|(_, r)| r.polygon() == mine).map(|(n, _)| n).collect();
            if !idx.is_empty() {
                *report.deleted.entry(stream.into()).or_default() += idx.len();
                delete(doc, stream, &idx);
            }
        }
        // A hatched polygon's copper is tracks and arcs, imported as their own objects.
        if doc.tracks().iter().any(|t| t.polygon() == mine) || doc.arcs().iter().any(|a| a.polygon() == mine) {
            report.warnings.push(format!("{file}: polygon {name} is shelved, but its hatching tracks are still in the file: shelve it in Altium too (Tools > Polygon Pours)"));
        }
    }
    wrote
}

/// The pours whose copper in the file, which is what Altium poured, no longer suits the board:
/// their fill is not the imported one, or something they are poured around or from changed.
/// Judged against `reference`, the board as the file has it, so an untouched board has none.
/// The areas of a split plane are left out: the file has no copper for them, Altium makes it.
fn pours_to_repour(board: &Board, reference: &Board, doc: &PcbDoc, file: &str) -> Vec<String> {
    fn of<'a>(it: &'a Item, file: &str) -> Option<(u32, &'a Pour)> {
        match (&it.kind, &it.origin) {
            (Kind::Pour(p), Some(o)) if o.file == file && o.stream == "Polygons6" && !matches!(p.layer, Layer::Plane(_)) => Some((o.index, p)),
            _ => None,
        }
    }
    let was: BTreeMap<u32, &Pour> = reference.items.iter().filter_map(|it| of(it, file)).collect();
    if was.is_empty() {
        return vec![];
    }
    // Stamp the reference's pours, then ask which of those stamps the board's pours still match.
    // A pour's stamp depends on its own layer only, so the slow ones, of planes, are left out.
    let no_planes = |b: &Board| {
        let mut b = b.clone();
        b.items.retain(|it| !matches!(&it.kind, Kind::Pour(p) if matches!(p.layer, Layer::Plane(_))));
        b
    };
    let mut stamped = no_planes(reference);
    let ids: Vec<_> = stamped.items.iter().filter(|it| of(it, file).is_some()).map(|it| it.id).collect();
    coppercraft_pour::restamp(&mut stamped, &ids);
    let stamps: BTreeMap<u32, u64> = stamped.items.iter().filter_map(|it| of(it, file)).map(|(i, p)| (i, p.poured)).collect();
    let mut now = no_planes(board);
    for it in &mut now.items {
        let Some(&stamp) = of(it, file).and_then(|(i, _)| stamps.get(&i)) else { continue };
        if let Kind::Pour(p) = &mut it.kind {
            p.poured = stamp;
        }
    }
    let stale = coppercraft_pour::stale(&now);
    // A polygon with no copper in the file, poured solid or hatched, has nothing to be wrong.
    let has_copper = |i: u32, p: &Pour| !p.fill.is_empty()
        || doc.shape_regions().iter().any(|r| r.polygon() == Some(i as u16))
        || doc.tracks().iter().any(|t| t.polygon() == Some(i as u16))
        || doc.arcs().iter().any(|a| a.polygon() == Some(i as u16));
    now.items.iter().filter_map(|it| {
        let (i, p) = of(it, file)?;
        let was = *was.get(&i)?;
        (p.fill != was.fill || stale.contains(&it.id) && has_copper(i, was)).then(|| if p.name.is_empty() { i.to_string() } else { p.name.clone() })
    }).collect()
}

/// The voids the import made in internal planes from tracks, arcs and fills, by the record each
/// came from. [`by_origin`] leaves them out, so an edit to one is found here. (Voids from regions
/// are compared with the other regions.)
fn voids<'a>(b: &'a Board, file: &str) -> BTreeMap<(&'a str, u32), Vec<(Layer, &'a Polygon)>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for it in &b.items {
        if let (Some(Origin { file: f, stream, index }), Kind::Region { layer, polygon, kind: RegionKind::Cutout }) = (&it.origin, &it.kind)
            && f == file
            && matches!(stream.as_str(), "Tracks6" | "Arcs6" | "Fills6")
        {
            out.entry((stream.as_str(), *index)).or_default().push((*layer, polygon));
        }
    }
    out
}

/// `kind` without what [`write_pour`] never writes, a pour's fill and hash. An untouched pour must
/// not get there: opening its record for writing encodes the file anew.
fn as_written(kind: &Kind) -> std::borrow::Cow<'_, Kind> {
    match kind {
        Kind::Pour(p) => std::borrow::Cow::Owned(Kind::Pour(Pour { fill: Default::default(), poured: 0, ..p.clone() })),
        _ => std::borrow::Cow::Borrowed(kind),
    }
}

/// Patch `doc` so it matches `board`, recording what changed in `report`. `original` has the
/// project's 3D models when `doc` is the file the board is from. One written from scratch gets
/// its design rules, layer stack and 3D bodies elsewhere.
fn write_board(board: &Board, known: &copper::Known, sheets: &[Shared<Sheet>], original: Option<&[coppercraft_model::Model]>, doc: &mut PcbDoc, file: &str, report: &mut Report) {
    // Nothing here looks at the fill of a plane, or at a pour's hash: see [`as_written`] and
    // [`pours_to_repour`].
    let read = |doc: &PcbDoc| crate::pcb::unpoured(&mut Project::new("reference"), doc, file, &mut vec![], board.imported, board.layer_pairs.clone()).0;
    let mut reference = read(doc);
    // Renumber first, so what follows compares like with like.
    let plan = nets::plan(board, &reference, file);
    nets::apply(&plan, board, doc, file, report);
    reference = read(doc);
    crate::params_from_schematic(sheets, &mut reference);
    if board.imported < crate::pcb::LAYERS_REV {
        forget_mids(&mut reference, doc, board.imported);
    }
    classes::sync(board, &reference, doc, file, report);
    sync_pairs(board, doc, file, report);
    let cut = if original.is_some() { outline::sync(board, &reference, doc, file, report) } else { vec![] };
    outline::warn_splits(board, file, report);
    let cv = Conv { cx: Ctx::new(file, doc, &board.layer_pairs), nets: doc.nets().len() };
    let as_copper = if board.imported < keepout::KEEPOUT_REV { copper_keepouts(doc, &cv) } else { 0 };
    if as_copper > 0 {
        report.warnings.push(format!("{file}: {as_copper} keepout(s) in the Altium file are copper in this board, which was imported by an older CopperCraft. They stay keepouts in the Altium file, but fab files made here have them as copper: import it again before making any"));
    }
    let warn = |report: &mut Report, msg: String| report.warnings.push(format!("{file}: {msg}"));

    let settled = parts::adopted(board, &reference, file);
    let board = settled.as_ref().unwrap_or(board);
    let remade = shapes::remade(board, &reference, file);
    let board = remade.as_ref().unwrap_or(board);
    let cur = by_origin(board, file);
    let old = by_origin(&reference, file);
    // While the records are as the import found them.
    if let Some(w) = shapes::old_polygons(doc, board, &reference, file) {
        warn(report, w);
    }
    let seen = |i: u32| cur.contains_key(&("Texts6".to_string(), i));

    // Components first: their records, then their primitives follow through the comparison below
    // (or move rigidly in [`carry`] when they have no native twin).
    let refs: BTreeMap<u32, BoardPlacement> = reference.components.iter().filter_map(|c| Some((c.origin.as_ref()?.index, c.placement))).collect();
    let ref_comps: BTreeMap<u32, &coppercraft_model::pcb::Component> = reference.components.iter().filter_map(|c| Some((c.origin.as_ref()?.index, &**c))).collect();
    let mut owners: BTreeMap<u16, &coppercraft_model::pcb::Component> = BTreeMap::new();
    let mut swapped = BTreeSet::new();
    for c in &board.components {
        let Some(o) = c.origin.as_ref().filter(|o| o.file == file && o.stream == "Components6") else { continue };
        let Some(&wc) = ref_comps.get(&o.index) else { continue };
        let i = o.index as usize;
        if i >= doc.components().len() {
            continue;
        }
        owners.insert(o.index as u16, c);
        let mut any = put_component_props(doc, i, c, wc, file, report);
        let was = wc.placement;
        if was != c.placement {
            put_component(&mut doc.components_mut()[i], was, c.placement);
            any = true;
        }
        if parts::swapped(c, wc) {
            swapped.insert(o.index as u16);
        } else if was != c.placement {
            carry(doc, &cv, o.index as u16, Move { old: was.xf(), new: c.placement.xf() }, board.imported, &seen, report);
        }
        if any {
            *report.changed.entry("Components6".into()).or_default() += 1;
        }
    }

    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut unread_bottoms = vec![];
    let mut written_pours = BTreeSet::new();
    for (key, &(it, pl)) in &cur {
        let Some(&(was, wpl)) = old.get(key) else { continue };
        if as_written(&it.kind) == as_written(&was.kind) && it.net == was.net && pl == wpl {
            continue;
        }
        let stream = key.0.as_str();
        // A footprint region or keepout that only rode along with its component was moved by `carry`.
        if matches!(was.kind, Kind::Region { .. }) && it.kind == was.kind && it.net == was.net {
            continue;
        }
        if stream == crate::mask::OPENINGS {
            // One that moved with its copper is where Altium will make it.
            let by = |of: &BTreeMap<_, (&Item, _)>, o: &Item| crate::mask::opens(doc, key.1 as usize).and_then(|(s, k)| coppercraft_model::bare::grown_by(&of.get(&(s.to_string(), k as u32))?.0.kind, &o.kind));
            if by(&old, was).zip(by(&cur, it)).is_some_and(|(a, b)| (a - b).abs() < 3_000.0) {
                continue;
            }
            warn(report, format!("the solder mask or paste opening Altium makes over {} was changed here, which is not written back: change its Solder Mask or Paste Mask Expansion in Altium", crate::mask::opens(doc, key.1 as usize).map_or_else(String::new, |(s, k)| format!("{s} record {k}"))));
            continue;
        }
        if matches!(was.kind, Kind::Region { .. }) {
            let i = key.1 as usize;
            let done = if stream == "Regions6" {
                shapes::edit_region(doc, &cv, i, (it, was), pl, file)
            } else if shapes::edit_keepout(doc, &cv, (stream, i), it, was, pl) {
                Ok(())
            } else {
                Err("a keepout can only be on copper or on the keepout layer")
            };
            match done {
                Ok(()) => *report.changed.entry(stream.into()).or_default() += 1,
                Err(why) => warn(report, format!("{stream} record {i} is a region that was changed here, and the file keeps it as it was: {why}")),
            }
            continue;
        }
        if let (Kind::Pour(a), Kind::Pour(b)) = (&it.kind, &was.kind)
            && stream == "Polygons6"
        {
            if write_pour(doc, &cv, key.1 as usize, (a, it.net), (b, was.net), file, report) {
                *report.changed.entry(stream.into()).or_default() += 1;
                written_pours.insert(key.1);
            }
            continue;
        }
        if !STREAMS.contains(&stream) || other_fields_differ(&it.kind, &was.kind) {
            *skipped.entry(stream.to_string()).or_default() += 1;
            continue;
        }
        // Only a move onto a plane: what the file already draws there stays editable.
        if let Some(e) = on_plane(&it.kind).filter(|_| on_plane(&was.kind).is_none()) {
            warn(report, format!("{stream} record {} was not written back: {e}", key.1));
            continue;
        }
        let kept = doc.pads().get(key.1 as usize).filter(|_| stream == "Pads6").and_then(|a| own_bottom(a, it, was, wpl.is_some_and(|pl| pl.mirror), board.imported));
        if let (Some(_), Kind::Pad(p)) = (&kept, &it.kind) {
            unread_bottoms.push(owner_of(doc, stream, key.1 as usize).and_then(|c| owners.get(&c)).map_or_else(|| format!("free pad {}", p.name), |c| format!("{}.{}", c.designator, p.name)));
        }
        let it = kept.as_ref().unwrap_or(it);
        let (now, then) = match (fields(&cv, it, pl), fields(&cv, was, wpl)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                warn(report, format!("{stream} record {} was not written back: {e}", key.1));
                continue;
            }
        };
        let i = key.1 as usize;
        // A simple pad that gets a stack: the file's other layers may hold anything until then.
        let restack = stream == "Pads6" && now != then && !same_on_every_layer(&now) && doc.pads()[i].stack_mode() == 0;
        if stream == "Pads6" && [7, 11, 18].iter().any(|k| now[*k] == 9.0) && (restack || [7, 8, 11, 18, 21, 22].iter().any(|k| now[*k] != then[*k])) && doc.pads()[i].prim().sub(5).len() < 596 {
            warn(report, format!("Pads6 record {i} was not written back: this pad has no per-layer block to hold a rounded rectangle (make it rounded in Altium once, then edit it here)"));
            continue;
        }
        let mut any = false;
        if let (Kind::Pad(a), Kind::Pad(b)) = (&it.kind, &was.kind)
            && a.name != b.name
        {
            doc.pads_mut()[i].set_name(&a.name);
            any = true;
        }
        if let (Kind::Text(a), Kind::Text(b)) = (&it.kind, &was.kind)
            && a.text != b.text
        {
            // Designator and comment strings follow their component (written above).
            let owner = owner_of(doc, stream, i).and_then(|c| owners.get(&c).copied());
            match (special_text(doc, i), owner) {
                (Some(true), Some(c)) if c.designator == a.text => {}
                (Some(false), Some(c)) if param(c, "Comment") == Some(a.text.as_str()) => {}
                (Some(d), _) => warn(report, format!("Texts6 record {i} was not written back: a {} text shows its component's {0}, so change the component instead", if d { "designator" } else { "comment" })),
                (None, _) => {
                    set_text_string(doc, i, &a.text);
                    any = true;
                }
            }
        }
        if let (Kind::Text(a), Kind::Text(b)) = (&it.kind, &was.kind)
            && a.font != b.font
        {
            if doc.texts_mut()[i].set_true_type(true_type(a)) {
                any = true;
            } else {
                warn(report, format!("Texts6 record {i} font was not written back: the record is too short to hold a font"));
            }
        }
        // Most pads' inner layers are the record's middle fields (16 to 18); the others are written here.
        let inner = if let (Kind::Pad(a), Kind::Pad(b)) = (&it.kind, &was.kind) { write_inner((doc, i), a, b, &mut any, report, file) } else { false };
        // A via its rule covers has no flag for it: one opened here needs a mask of its own. A
        // board from before the rules were read was compared with the flags alone.
        if stream == "Vias6" && board.imported >= crate::pcb::TENT_REV && now[7..9] != then[7..9] {
            let v = &mut doc.vias_mut()[i];
            if v.tented() != (then[7] != 0.0, then[8] != 0.0) {
                v.set_tented(now[7] != 0.0, now[8] != 0.0);
                v.own_mask();
            }
        }
        // A pad is here where its copper is. Its offset may count only after the edit: one with a hole
        // is drawn on the hole, and a part turned over has its pads on another layer.
        let offset = stream == "Pads6" && board.imported >= crate::pcb::PADS_REV && doc.pads()[i].furthest_offset() > 0.0;
        let placed = offset && (doc.pads()[i].copper_offset().is_some() || then[12] != 0.0 && now[12] == 0.0);
        for (k, (a, b)) in now.iter().zip(&then).enumerate().filter(|(k, _)| !(inner && matches!(k, 16..=18 | 22))) {
            if a != b || restack && matches!(k, 5..=11 | 16..=18 | 21 | 22) {
                put(doc, stream, i, k, *a);
                any = true;
            }
        }
        if offset && (placed || doc.pads()[i].copper_offset().is_some()) && [0, 1, 2, 4, 12].iter().any(|k| now[*k] != then[*k]) {
            doc.pads_mut()[i].set_copper_at(now[0] as i32, now[1] as i32);
        }
        // Altium reads the middle and bottom sizes only in a top, middle, bottom stack.
        if restack {
            ap::build::set_pad_mode(&mut doc.pads_mut()[i], 1);
        }
        if any {
            *report.changed.entry(stream.into()).or_default() += 1;
        }
    }
    if let Some((count, names)) = crate::pcb::some_of(&unread_bottoms) {
        warn(report, format!("{count} keep the shape the Altium file has on the bottom, which is not the one here: {names}. An older CopperCraft read a rounded bottom wrong, so if this board was imported by one, import it again before making fab files. If you changed the bottom here, change it in Altium too"));
    }
    for (stream, n) in skipped {
        warn(report, format!("{n} edited {stream} objects are not written back yet (pad slots are not)"));
    }
    // Before the deletions, while the records are where the import found them.
    let (unflagged, unsure) = write_pad_flags(board, &reference, doc, &cv, &cur, &old, report);
    // Deletions. A deleted part goes with all it owns, and one with another footprint loses the old
    // one's objects. Designator and comment texts of the other parts stay, and so do pours.
    let kept: BTreeSet<u32> = board.components.iter().filter_map(|c| c.origin.as_ref().filter(|o| o.file == file).map(|o| o.index)).collect();
    let lost: BTreeSet<u16> = refs.keys().filter(|k| !kept.contains(k)).map(|&k| k as u16).collect();
    let mut gone: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut stuck: BTreeMap<&str, usize> = BTreeMap::new();
    for (stream, i) in old.keys().filter(|k| !cur.contains_key(*k)) {
        let i = *i as usize;
        let owner = owner_of(doc, stream, i);
        let ok = (STREAMS.contains(&stream.as_str()) || stream == "Regions6") && !(stream == "Texts6" && owner.is_some());
        if owner.is_some_and(|c| lost.contains(&c) || swapped.contains(&c)) {
            continue; // With its part, below.
        }
        if stream == crate::mask::OPENINGS {
            crate::mask::close(doc, i);
            *report.deleted.entry(stream.clone()).or_default() += 1;
        } else if ok {
            gone.entry(stream.as_str()).or_default().push(i);
        } else {
            *stuck.entry(stream.as_str()).or_default() += 1;
        }
    }
    if let Some(regions) = gone.get_mut("Regions6") {
        let (copies, alone) = shapes::copies(doc, regions);
        regions.retain(|i| !alone.contains(i));
        if !alone.is_empty() {
            stuck.insert("Regions6", alone.len());
        }
        gone.entry("ShapeBasedRegions6").or_default().extend(copies);
    }
    for (stream, i) in cut {
        gone.entry(stream).or_default().push(i);
    }
    for (stream, n) in stuck {
        warn(report, format!("{n} {stream} objects deleted here are still in the Altium file (deleting these is not written back yet)"));
    }
    parts::remove(doc, &lost, &swapped, |stream, i| cur.contains_key(&(stream.to_string(), i)), &mut gone);
    for (stream, idx) in gone {
        *report.deleted.entry(stream.into()).or_default() += idx.len();
        delete(doc, stream, &idx);
    }
    for i in write_shelf(board, &reference, doc, file, report) {
        if !written_pours.contains(&i) {
            *report.changed.entry("Polygons6".into()).or_default() += 1;
        }
    }
    let pours = pours_to_repour(board, &reference, doc, file);
    if !pours.is_empty() {
        warn(report, format!("the copper of polygon {} in the file is still what Altium poured, and it no longer suits the board: repour in Altium (Tools > Polygon Pours > Repour All) before making outputs", pours.join(", ")));
    }
    let now = voids(board, file);
    for ((stream, i), was) in voids(&reference, file) {
        if now.get(&(stream, i)) != Some(&was) {
            warn(report, format!("{stream} record {i} is a void in an internal plane, and moving or deleting it is not written back: the file keeps it as it was (change it in Altium)"));
        }
    }
    let mut unflagged = unflagged;
    // Where each part is in the file now: `None` for a new one.
    let place = |c: &coppercraft_model::pcb::Component| parts::index(c, file).map(|i| (i as usize - lost.range(..i as u16).count(), swapped.contains(&(i as u16))));
    unflagged.extend(add_new(board, known, doc, &cv, report, file, place));
    warn_full_pads(board, &unflagged, unsure, file, report);
    if let Some(models) = original {
        new::bodies(board, models, |c| c.origin.is_none() || place(c).is_some_and(|(_, swapped)| swapped), doc, file, report);
        setup::write_rules(board, &reference, |scope| plan.scope(scope), doc, file, report);
        setup::write_stack(board, doc, file, report);
        setup::check_profiles(board, &reference, file, report);
    }
}

/// The component that owns record `i` of a primitive stream.
fn owner_of(doc: &PcbDoc, stream: &str, i: usize) -> Option<u16> {
    match stream {
        "Tracks6" => doc.tracks().get(i)?.component(),
        "Arcs6" => doc.arcs().get(i)?.component(),
        "Vias6" => doc.vias().get(i)?.component(),
        "Pads6" => doc.pads().get(i)?.component(),
        "Fills6" => doc.fills().get(i)?.component(),
        "Texts6" => doc.texts().get(i)?.component(),
        "Regions6" => doc.regions().get(i)?.component(),
        crate::mask::OPENINGS => crate::mask::opens(doc, i).and_then(|(s, k)| owner_of(doc, s, k)),
        _ => None,
    }
}

/// `PRIMITIVEOBJECTID` of a primitive stream in the per-primitive information streams.
pub(crate) fn object_id(stream: &str) -> &'static str {
    match stream {
        "Tracks6" => "Track",
        "Arcs6" => "Arc",
        "Vias6" => "Via",
        "Pads6" => "Pad",
        "Fills6" => "Fill",
        "Texts6" => "Text",
        "Regions6" => "Region",
        "ComponentBodies6" => "ComponentBody",
        "Components6" => "Component",
        _ => "",
    }
}

/// Streams of information about primitives, by (`PRIMITIVEOBJECTID`, `PRIMITIVEINDEX`).
pub const INDEXED: [&str; 2] = ["UniqueIDPrimitiveInformation", "ExtendedPrimitiveInformation"];

fn remove_at<T>(v: &mut Vec<T>, gone: &BTreeSet<usize>) {
    let mut k = 0;
    v.retain(|_| {
        k += 1;
        !gone.contains(&(k - 1))
    });
}

/// Remove records `idx` of `stream` and renumber what refers to the ones after them.
/// Header counts follow when the document is encoded.
fn delete(doc: &mut PcbDoc, stream: &str, idx: &[usize]) {
    let gone: BTreeSet<usize> = idx.iter().copied().collect();
    match stream {
        "Tracks6" => remove_at(doc.tracks_mut(), &gone),
        "Arcs6" => remove_at(doc.arcs_mut(), &gone),
        "Vias6" => remove_at(doc.vias_mut(), &gone),
        "Pads6" => remove_at(doc.pads_mut(), &gone),
        "Fills6" => remove_at(doc.fills_mut(), &gone),
        "Texts6" => remove_at(doc.texts_mut(), &gone),
        "Regions6" => remove_at(doc.regions_mut(), &gone),
        "ShapeBasedRegions6" => remove_at(doc.shape_regions_mut(), &gone),
        "ComponentBodies6" => remove_at(doc.bodies_mut(), &gone),
        "ShapeBasedComponentBodies6" => remove_at(doc.shape_bodies_mut(), &gone),
        "Components6" => {
            parts::close_lists(doc, &gone);
            remove_at(doc.components_mut(), &gone);
            parts::renumber(doc, &gone);
        }
        _ => return,
    }
    close_up(doc, object_id(stream), &gone);
}

/// Records `gone` of kind `object` ("Track", "Rule") were removed: give every record that names
/// one by number its new number. Information about a removed object goes with it, as does a
/// violation or waiver of one. A dimension stays, attached to nothing there.
fn close_up(doc: &mut PcbDoc, object: &str, gone: &BTreeSet<usize>) {
    /// False when the number under `key` is of a removed record.
    fn follow<const P: usize>(r: &mut PropRec<P>, key: &str, gone: &BTreeSet<usize>) -> bool {
        let Some(k) = r.get_i64(key).and_then(|k| usize::try_from(k).ok()) else { return true };
        let before = gone.range(..k).count();
        if before > 0 && !gone.contains(&k) {
            r.set(key, &(k - before).to_string());
        }
        !gone.contains(&k)
    }
    let is = |v: Option<String>| v.is_some_and(|v| !object.is_empty() && v.eq_ignore_ascii_case(object));
    for (name, data) in &mut doc.streams {
        match data {
            ap::Data::Props(r) if INDEXED.contains(&name.as_str()) => r.items.retain_mut(|r| !is(r.get("PRIMITIVEOBJECTID")) || follow(r, "PRIMITIVEINDEX", gone)),
            // WaivedViolations, and a stream for each kind of violation.
            ap::Data::Props(r) if r.items.first().is_some_and(|r| r.contains("RULEINDEX")) => r.items.retain_mut(|r| {
                (object != "Rule" || follow(r, "RULEINDEX", gone)) && [1, 2].into_iter().all(|n| !["ID", "KIND"].iter().any(|k| is(r.get(&format!("PRIM{n}{k}")))) || follow(r, &format!("PRIM{n}INDEX"), gone))
            }),
            ap::Data::Rules(r) if name == "Dimensions6" => {
                for r in &mut r.items {
                    let ends = (0..).take_while(|n| r.contains(&format!("REFERENCE{n}PRIM"))).count();
                    for n in 0..ends {
                        let key = |k: &str| format!("REFERENCE{n}{k}");
                        if is(r.get(&key("OBJECTSTRING"))) && !follow(r, &key("PRIM"), gone) {
                            // As Altium writes an end that is on no object.
                            [("PRIM", "-1"), ("OBJECTID", "-1"), ("OBJECTSTRING", "NoObject"), ("ANCHOR", "-1")].iter().for_each(|(k, v)| r.set(&key(k), v));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Altium's ids of the inner `layers` a record can have no pad on.
fn mid_ids(cv: &Conv, layers: &[Layer]) -> Vec<u8> {
    layers.iter().filter_map(|&l| cv.layer(l)).map(|id| id as u8).filter(|id| (2..=31).contains(id)).collect()
}

/// Set via or pad record `n` to have no pad on the inner `layers`. Flags for layers the file does
/// not use are kept. False when the record cannot hold them.
fn put_pad_flags(doc: &mut PcbDoc, cv: &Conv, stream: &str, n: usize, layers: &[Layer]) -> bool {
    let pad = stream == "Pads6";
    let had = if pad { doc.pads()[n].unused_layer_ids() } else { doc.vias()[n].unused_layer_ids() };
    let mut ids: Vec<u8> = had.iter().copied().filter(|id| !cv.cx.copper.contains(id)).collect();
    ids.extend(mid_ids(cv, layers));
    ids.sort_unstable();
    ids.dedup();
    ids == had || if pad { doc.pads_mut()[n].set_unused_layer_ids(&ids) } else { doc.vias_mut()[n].set_unused_layer_ids(&ids) }
}

/// The inner layers each via and pad of the board has no pad on, by its item.
fn removed_pads(board: &Board) -> BTreeMap<coppercraft_model::Id, BTreeSet<Layer>> {
    let parts: std::collections::HashMap<_, _> = board.components.iter().map(|c| (c.id, c)).collect();
    let mut out = BTreeMap::new();
    for s in board.stripped.iter().filter(|s| !s.layers.is_empty()) {
        let layers: BTreeSet<Layer> = s.layers.iter().copied().collect();
        let Some(name) = &s.pad else {
            out.insert(s.id, layers);
            continue;
        };
        for i in parts.get(&s.id).iter().flat_map(|c| &c.footprint.items) {
            if matches!(&i.kind, Kind::Pad(p) if p.name == *name) {
                out.insert(i.id, layers.clone());
            }
        }
    }
    out
}

/// The vias and pads whose removed pads changed since the import get new flags in their records; every
/// other record is left alone. `cur` and `old` are the board's and the original's items by
/// record. Returns the vias whose records could not hold them, and how many others lose pads here
/// with no [`ap::Via::has_removed_entry`]: no Altium file seen has flags without it, so what Altium
/// does with them is not known.
fn write_pad_flags(board: &Board, reference: &Board, doc: &mut PcbDoc, cv: &Conv, cur: &BTreeMap<(String, u32), (&Item, Option<Placement>)>, old: &BTreeMap<(String, u32), (&Item, Option<Placement>)>, report: &mut Report) -> (Vec<coppercraft_model::Id>, usize) {
    let (mut failed, mut unsure) = (vec![], 0);
    let (now, then) = (removed_pads(board), removed_pads(reference));
    for (key, &(it, pl)) in cur {
        let Some(&(was, wpl)) = old.get(key) else { continue };
        let layers = now.get(&it.id);
        if !matches!((key.0.as_str(), &it.kind), ("Vias6", Kind::Via(_)) | ("Pads6", Kind::Pad(_))) || layers == then.get(&was.id) {
            continue;
        }
        let layers: Vec<Layer> = layers.into_iter().flatten().copied().collect();
        let via = |doc: &PcbDoc| (key.0 == "Vias6").then(|| doc.vias()[key.1 as usize].clone());
        let had = via(doc).map_or(vec![], |v| v.unused_layer_ids());
        if !put_pad_flags(doc, cv, &key.0, key.1 as usize, &layers) {
            failed.push(it.id);
        } else if it.kind == was.kind && it.net == was.net && pl == wpl {
            // Not already counted as edited.
            *report.changed.entry(key.0.clone()).or_default() += 1;
        }
        unsure += usize::from(via(doc).is_some_and(|v| !v.has_removed_entry() && v.unused_layer_ids().iter().any(|id| !had.contains(id))));
    }
    (failed, unsure)
}

/// The vias and through-hole pads in `unflagged` have inner pads removed, and are written full: say
/// where. And say how many vias (`unsure`) may be read as full.
fn warn_full_pads(board: &Board, unflagged: &[coppercraft_model::Id], unsure: usize, file: &str, report: &mut Report) {
    if unsure > 0 {
        let vias = if unsure == 1 { "1 via".into() } else { format!("{unsure} vias") };
        report.warnings.push(format!("{file}: the removed inner pads of {vias} may come back in Altium, where they can short to copper poured close to them: run Remove Unused Pad Shapes there and repour before making fab files"));
    }
    let removed = removed_pads(board);
    let items = board.items.iter().map(|i| (&**i, None)).chain(board.components.iter().flat_map(|c| c.footprint.items.iter().map(|i| (i, Some(c.placement.xf())))));
    let full: Vec<String> = items
        .filter(|(i, _)| unflagged.contains(&i.id) && removed.contains_key(&i.id))
        .filter_map(|(i, pl)| {
            let at = match &i.kind {
                Kind::Via(v) => v.at,
                Kind::Pad(p) => p.at,
                _ => return None,
            };
            let p = pl.map_or(at, |p| p.apply(at));
            Some(format!("({:.3}, {:.3}) mm", p.x as f64 / 1e6, p.y as f64 / 1e6))
        })
        .collect();
    if !full.is_empty() {
        let more = if full.len() > 5 { format!(" and {} more", full.len() - 5) } else { String::new() };
        let at = full[..full.len().min(5)].join(", ");
        report.warnings.push(format!("{file}: {} vias or through-hole pads have inner pads removed that the written file still has full (their records have no place for it), so they can short to copper placed near them: do Remove Unused Pad Shapes in Altium and run its DRC before making outputs: at {at}{more}", full.len()));
    }
}

/// DifferentialPairs6 follows the board's pairs. Untouched when they match the file; otherwise
/// the records go in the board's order, a pair keeping its record (and unique id) by name.
fn sync_pairs(board: &Board, doc: &mut PcbDoc, file: &str, report: &mut Report) {
    let key = |r: &PropRecord| (r.get("NAME").unwrap_or_default(), r.get("POSITIVENETNAME").unwrap_or_default(), r.get("NEGATIVENETNAME").unwrap_or_default());
    let want: Vec<(String, String, String)> = board.pairs.iter().map(|p| (p.name.clone(), p.positive.clone(), p.negative.clone())).collect();
    if doc.diff_pairs().iter().map(key).collect::<Vec<_>>() == want {
        return;
    }
    let old = doc.diff_pairs().to_vec();
    let mut used = vec![false; old.len()];
    let mut out = vec![];
    for (name, pos, neg) in &want {
        let found = old.iter().enumerate().position(|(i, r)| !used[i] && r.get("NAME").as_deref() == Some(name.as_str()));
        let rec = match found {
            Some(i) => {
                used[i] = true;
                let mut r = old[i].clone();
                r.set("POSITIVENETNAME", pos);
                r.set("NEGATIVENETNAME", neg);
                if r != old[i] || i != out.len() {
                    *report.changed.entry("DifferentialPairs6".into()).or_default() += 1;
                }
                r
            }
            None => {
                *report.added.entry("DifferentialPairs6".into()).or_default() += 1;
                let uid = letters(&format!("{file}/pair/{name}"), 0);
                PropRecord::from_pairs(&[
                    ("SELECTION", "FALSE"),
                    ("LAYER", "TOP"),
                    ("LOCKED", "FALSE"),
                    ("POLYGONOUTLINE", "FALSE"),
                    ("USERROUTED", "TRUE"),
                    ("KEEPOUT", "FALSE"),
                    ("UNIONINDEX", "0"),
                    ("POSITIVENETNAME", pos.as_str()),
                    ("NEGATIVENETNAME", neg.as_str()),
                    ("NAME", name.as_str()),
                    ("GATHERCONTROL", "FALSE"),
                    ("UNIQUEID", uid.as_str()),
                ])
            }
        };
        out.push(rec);
    }
    let gone = used.iter().filter(|u| !**u).count();
    if gone > 0 {
        *report.deleted.entry("DifferentialPairs6".into()).or_default() += gone;
    }
    *doc.diff_pairs_mut() = out;
}

/// Append everything that has no Altium origin: free primitives and pours, new components with
/// every primitive of their footprint, and new primitives of the others, each with a fresh unique
/// id. `place` has the record of a component that is in the file, and whether its footprint is new.
/// Returns the new vias whose records could not hold their removed pads.
fn add_new(board: &Board, known: &copper::Known, doc: &mut PcbDoc, cv: &Conv, report: &mut Report, file: &str, place: impl Fn(&coppercraft_model::pcb::Component) -> Option<(usize, bool)>) -> Vec<coppercraft_model::Id> {
    let mut regions = 0;
    let mut unflagged = vec![];
    let removed = removed_pads(board);
    let rules = connect::Rules::of(board);
    let mut fresh = Fresh::new(doc, known);
    for it in board.items.iter().filter(|it| it.origin.is_none()) {
        match &it.kind {
            Kind::Pour(p) => add_pour(doc, cv, p, it.net, Some(known.stale.contains(&it.id)), file, report),
            Kind::Region { layer, polygon, kind } if copper::add_region(doc, None, *layer, polygon, *kind, cv.net(it.net), file) => {
                known.keep_out(doc, it);
                *report.added.entry("Regions6".into()).or_default() += 1;
            }
            Kind::Region { .. } => regions += 1,
            _ => {
                match add_item(doc, cv, it, None, removed.get(&it.id), file, &mut fresh) {
                    Err(e) => report.warnings.push(format!("{file}: a new {} was not written: {e}", kind_name(&it.kind))),
                    Ok(flagged) => {
                        rules.fill(doc, it, None);
                        unflagged.extend((!flagged).then_some(it.id));
                        *report.added.entry(stream_of(&it.kind).into()).or_default() += 1;
                    }
                }
            }
        }
    }
    for it in board.shelved.iter().filter(|it| it.origin.is_none()) {
        if let Kind::Pour(p) = &it.kind {
            add_pour(doc, cv, p, it.net, None, file, report);
        }
    }
    for c in &board.components {
        let (ci, redrawn) = match (&c.origin, place(c)) {
            (Some(_), Some((ci, _))) if ci >= doc.components().len() => continue,
            (Some(_), Some(at)) => at,
            (Some(_), None) => continue,
            (None, _) => {
                let ci = doc.components().len();
                if ci >= 0xFFFF {
                    report.warnings.push(format!("{file}: {} was not written: the file has no room for more components", c.designator));
                    continue;
                }
                report.warnings.extend(bars(file, c));
                let rec = component_record(&mut fresh, c, file, ci);
                doc.components_mut().push(rec);
                *report.added.entry("Components6".into()).or_default() += 1;
                (ci, true)
            }
        };
        let owner = Owner { index: ci as u16, c, flip: board.flip() };
        let hidden: Vec<Item> = part_texts::hidden(c, known).filter(|_| redrawn).collect();
        for it in c.footprint.items.iter().filter(|it| c.origin.is_none() || it.origin.is_none()).chain(&hidden) {
            // Filled shapes go with the part: a pin 1 mark, a thermal pad's paste windows, copper, a pour cutout.
            if let Kind::Region { layer, polygon, kind } = &it.kind
                && copper::add_region(doc, Some(owner), *layer, polygon, *kind, cv.net(it.net), file)
            {
                known.keep_out(doc, it);
                *report.added.entry("Regions6".into()).or_default() += 1;
                continue;
            }
            if matches!(it.kind, Kind::Region { .. } | Kind::Pour(_)) {
                regions += 1;
                continue;
            }
            match add_item(doc, cv, it, Some(owner), removed.get(&it.id), file, &mut fresh) {
                Ok(flagged) => {
                    rules.fill(doc, it, Some(owner));
                    unflagged.extend((!flagged).then_some(it.id));
                    *report.added.entry(stream_of(&it.kind).into()).or_default() += 1;
                }
                Err(e) => report.warnings.push(format!("{file}: a {} of {} was not written: {e}", kind_name(&it.kind), c.designator)),
            }
        }
    }
    if regions > 0 {
        report.warnings.push(format!("{file}: {regions} new regions were not written (a board cutout with a hole in it, a pour inside a part, or a shape on a layer this file does not have): draw them in Altium"));
    }
    unflagged
}

/// A new component that footprint primitives are being written for.
#[derive(Clone, Copy)]
struct Owner<'a> {
    index: u16,
    c: &'a coppercraft_model::pcb::Component,
    /// The board from its other side.
    flip: Flip,
}

fn stream_of(k: &Kind) -> &'static str {
    match k {
        Kind::Track { .. } => "Tracks6",
        Kind::Arc { .. } => "Arcs6",
        Kind::Via(_) => "Vias6",
        Kind::Pad(_) => "Pads6",
        Kind::Fill { .. } => "Fills6",
        Kind::Text(_) => "Texts6",
        Kind::Pour(_) => "Polygons6",
        _ => "Regions6",
    }
}

fn kind_name(k: &Kind) -> &'static str {
    match k {
        Kind::Track { .. } => "track",
        Kind::Arc { .. } => "arc",
        Kind::Via(_) => "via",
        Kind::Pad(_) => "pad",
        Kind::Fill { .. } => "fill",
        Kind::Text(_) => "text",
        Kind::Pour(_) => "pour",
        // Dimensions6 is not read or written yet.
        Kind::Dimension(_) => "dimension",
        _ => "region",
    }
}

/// Append one primitive. Free tracks, arcs and vias copy a free record of the file when it has
/// one (so flags we do not model keep the file's habits); everything else is built from scratch.
/// On the keepout layer everything is a keepout; `fresh` knows those on a copper layer.
fn add_item(doc: &mut PcbDoc, cv: &Conv, it: &Item, owner: Option<Owner>, removed: Option<&BTreeSet<Layer>>, file: &str, fresh: &mut Fresh) -> Result<bool, String> {
    use ap::build;
    let keepout = fresh.known.keepouts.contains(&it.id);
    let kinds = fresh.known.kinds(it.id);
    let pl = owner.map(|o| o.c.placement.xf());
    if let Some(e) = on_plane(&it.kind).filter(|_| !fresh.known.negative) {
        return Err(e);
    }
    let f = fields(cv, it, pl)?;
    let stream = stream_of(&it.kind);
    let free = |p: &ap::Prim| p.sub(0).get(5..9) == Some(&[0xFF; 4][..]);
    let n = match &it.kind {
        Kind::Track { .. } => {
            let t = doc.tracks().iter().find(|t| owner.is_none() && free(t.prim())).cloned().unwrap_or_else(build::track);
            doc.tracks_mut().push(t);
            doc.tracks().len() - 1
        }
        Kind::Arc { .. } => {
            let t = doc.arcs().iter().find(|t| owner.is_none() && free(t.prim())).cloned().unwrap_or_else(build::arc);
            doc.arcs_mut().push(t);
            doc.arcs().len() - 1
        }
        Kind::Via(_) => {
            // One with all its pads: which are removed is the new via's own.
            let t = doc.vias().iter().find(|t| owner.is_none() && free(t.prim()) && t.unused_layer_ids().is_empty()).cloned().unwrap_or_else(build::via);
            doc.vias_mut().push(t);
            doc.vias().len() - 1
        }
        Kind::Pad(p) => {
            if p.name.len() > 255 {
                return Err("its name is longer than 255 letters".into());
            }
            doc.pads_mut().push(build::pad(&p.name));
            doc.pads().len() - 1
        }
        Kind::Fill { .. } => {
            doc.fills_mut().push(build::fill());
            doc.fills().len() - 1
        }
        Kind::Text(t) => {
            let (s, role) = part_texts::role(it, t, owner.map(|o| o.c), fresh.known);
            let wide = fresh.wide;
            fresh.wide += 1;
            doc.wide_strings_mut().push(build::wide_string(wide, &s));
            let mut x = build::text(&s, wide, role);
            x.set_true_type(true_type(t));
            if let Some(b) = &t.text_box {
                x.set_text_box(ap::nm_to_units(b.width), ap::nm_to_units(b.height), b.justify);
            }
            doc.texts_mut().push(x);
            doc.texts().len() - 1
        }
        _ => return Err("this kind of object is not written yet".into()),
    };
    let comp = owner.map(|o| o.index);
    let none = 0xFFFFu16.to_le_bytes();
    match stream {
        "Tracks6" => {
            let t = &mut doc.tracks_mut()[n];
            t.patch(5, &none);
            t.set_component(comp);
        }
        "Arcs6" => {
            let t = &mut doc.arcs_mut()[n];
            t.patch(5, &none);
            t.set_component(comp);
        }
        "Vias6" => {
            let t = &mut doc.vias_mut()[n];
            t.patch(5, &none);
            t.set_component(comp);
        }
        "Pads6" => doc.pads_mut()[n].set_component(comp),
        "Fills6" => doc.fills_mut()[n].set_component(comp),
        _ => doc.texts_mut()[n].set_component(comp),
    }
    for (k, v) in f.iter().enumerate() {
        put(doc, stream, n, k, *v);
    }
    let mut flagged = true;
    let removed: Vec<Layer> = removed.into_iter().flatten().copied().collect();
    match &it.kind {
        Kind::Via(_) => {
            let t = &mut doc.vias_mut()[n];
            build::simple_via(t);
            t.set_removed_entry(!mid_ids(cv, &removed).is_empty());
            flagged = put_pad_flags(doc, cv, stream, n, &removed);
        }
        Kind::Pad(p) => {
            let t = &mut doc.pads_mut()[n];
            // Top, middle and bottom stack when the sides differ.
            build::set_pad_mode(t, u8::from(!same_on_every_layer(&f)));
            if let Some(slot) = p.hole.as_ref().and_then(|h| h.slot) {
                build::set_pad_slot(t, ap::nm_to_units(slot), 0.0);
            }
            flagged = put_pad_flags(doc, cv, stream, n, &removed);
        }
        Kind::Track { layer, .. } => keepout::set(&mut doc.tracks_mut()[n], keepout || *layer == Layer::KeepOut, keepout::TRACK, kinds),
        Kind::Arc { layer, .. } => keepout::set(&mut doc.arcs_mut()[n], keepout || *layer == Layer::KeepOut, keepout::ARC, kinds),
        Kind::Fill { layer, .. } => keepout::set(&mut doc.fills_mut()[n], keepout || *layer == Layer::KeepOut, keepout::FILL, kinds),
        _ => {}
    }
    fresh.give_unique_id(doc, stream, n, file);
    Ok(flagged)
}

/// A Components6 record for a new component. Its unique id links it to the schematic part with
/// the same id (see [`altium_id`]).
fn component_record(fresh: &mut Fresh, c: &coppercraft_model::pcb::Component, file: &str, ci: usize) -> PropRecord {
    let id = fresh.id(&format!("{file}/Components6/{ci}"));
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let pl = c.placement;
    // One with a backslash already is Altium's path to the part.
    let source = if c.unique_id.is_empty() || c.unique_id.starts_with('\\') { c.unique_id.clone() } else { format!("\\{}", altium_id(&c.unique_id)) };
    let mut kv: Vec<(&str, String)> = vec![
        ("SELECTION", "FALSE".into()),
        ("LAYER", if pl.mirror { "BOTTOM" } else { "TOP" }.into()),
        ("LOCKED", tf(c.locked).into()),
        ("POLYGONOUTLINE", "FALSE".into()),
        ("USERROUTED", "TRUE".into()),
        ("KEEPOUT", "FALSE".into()),
        ("UNIONINDEX", "0".into()),
        ("PRIMITIVELOCK", "TRUE".into()),
        ("X", fmt_mil(ap::nm_to_units(pl.at.x))),
        ("Y", fmt_mil(ap::nm_to_units(pl.at.y))),
        ("PATTERN", c.footprint.name.clone()),
        ("NAMEON", tf(part_texts::shows(c, true, fresh.known)).into()),
        ("COMMENTON", tf(part_texts::shows(c, false, fresh.known)).into()),
        ("GROUPNUM", "0".into()),
        ("COUNT", "0".into()),
        ("ROTATION", fmt_float(norm(pl.rotation), "E")),
        ("HEIGHT", param(c, COMPONENT_HEIGHT).unwrap_or("0mil").into()),
        ("NAMEAUTOPOSITION", "0".into()),
        ("COMMENTAUTOPOSITION", "0".into()),
        ("UNIQUEID", id),
        ("SOURCEDESIGNATOR", c.designator.clone()),
        ("SOURCEUNIQUEID", source),
        ("SOURCELIBREFERENCE", c.footprint.name.clone()),
        ("SOURCEDESCRIPTION", param(c, "Description").unwrap_or_default().into()),
        ("FOOTPRINTDESCRIPTION", c.footprint.description.clone()),
    ];
    if let Some(Ok(Some((k, n)))) = c.kind().map(crate::part_type::field) {
        kv.push((k, n.to_string()));
    }
    PropRecord::from_pairs(&kv)
}

/// Altium's eight capital letter unique id for a native one (kept when it already is one).
pub(crate) fn altium_id(native: &str) -> String {
    if native.len() == 8 && native.bytes().all(|b| b.is_ascii_uppercase()) { native.to_string() } else { letters(native, 0) }
}

/// Append a new pour as a Polygons6 record, with its copper. `stale` is whether that no longer
/// suits the board, and none for a shelved pour.
fn add_pour(doc: &mut PcbDoc, cv: &Conv, p: &Pour, net: Option<NetId>, stale: Option<bool>, file: &str, report: &mut Report) {
    let warn = |report: &mut Report, msg: &str| report.warnings.push(format!("{file}: new polygon {} {msg}", p.name));
    let Some(layer) = cv.layer(p.layer).map(|l| AL::from_id(l as u8)).and_then(v7_name) else {
        return warn(report, &format!("was not written: layer {:?} has no Altium signal layer in this file", p.layer));
    };
    let Some(net) = cv.net(net) else { return warn(report, "is on a net the file does not have and was not written") };
    if p.outline.len() < 3 {
        return warn(report, "has fewer than three corners and was not written");
    }
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let mut kv: Vec<(String, String)> = [
        ("LAYER", layer),
        ("LOCKED", "FALSE".into()),
        ("POLYGONOUTLINE", "FALSE".into()),
        ("USERROUTED", "TRUE".into()),
        ("KEEPOUT", "FALSE".into()),
        ("UNIONINDEX", "0".into()),
        ("POLYGONTYPE", "Polygon".into()),
        ("POUROVER", "TRUE".into()),
        // Of no net all copper is dead: Altium would drop what is kept here.
        ("REMOVEDEAD", tf(p.remove_islands && (net >= 0.0 || p.settings.remove_dead)).into()),
        ("GRIDSIZE", "5mil".into()),
        ("TRACKWIDTH", "8mil".into()),
        ("HATCHSTYLE", "Solid".into()),
        ("USEOCTAGONS", "FALSE".into()),
        ("MINPRIMLENGTH", "3mil".into()),
        ("SHELVED", tf(stale.is_none()).into()),
        ("REMOVEISLANDSBYAREA", "TRUE".into()),
        ("ISLANDAREATHRESHOLD", "2500000000".into()),
        ("NAME", crate::pcb::polygon_codes(&p.name)),
        ("POURINDEX", p.order.to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    if net >= 0.0 {
        kv.insert(1, ("NET".into(), (net as u32).to_string()));
    }
    corners(&p.outline, &mut kv);
    doc.polygons_mut().push(PropRecord::from_pairs(&kv));
    *report.added.entry("Polygons6".into()).or_default() += 1;
    let Some(stale) = stale else { return };
    copper::add_fill(doc, p.layer, &p.fill, file);
    *report.added.entry("Regions6".into()).or_default() += p.fill.len();
    if stale && p.fill.is_empty() {
        warn(report, "has no fill yet: pour it in Altium (Tools > Polygon Pours > Repour All) before making outputs");
    } else if stale {
        warn(report, "has copper that is out of date, written as it is: repour it here and export again, or in Altium (Tools > Polygon Pours > Repour All), before making outputs");
    }
}

/// The corners of a polygon record. Altium repeats the first one at the end.
fn corners(outline: &[Point], kv: &mut Vec<(String, String)>) {
    for (k, q) in outline.iter().chain(outline.first()).enumerate() {
        for (key, v) in [("KIND", "0".to_string()), ("VX", fmt_mil(ap::nm_to_units(q.x))), ("VY", fmt_mil(ap::nm_to_units(q.y))), ("CX", "0mil".into()), ("CY", "0mil".into()), ("SA", fmt_float(0.0, "E")), ("EA", fmt_float(0.0, "E")), ("R", "0mil".into())] {
            kv.push((format!("{key}{k}"), v));
        }
    }
}

/// What new records must not repeat, read from the file once: a big board adds 100,000 of them.
struct Fresh<'a> {
    /// Every unique id in the document (primitives and components).
    ids: std::collections::HashSet<String>,
    /// The first unique id entry for each kind of primitive.
    entries: BTreeMap<&'static str, PropRecord>,
    /// The next free number in the wide string table.
    wide: u32,
    known: &'a copper::Known,
}

impl<'a> Fresh<'a> {
    fn new(doc: &PcbDoc, known: &'a copper::Known) -> Self {
        let mut ids: std::collections::HashSet<String> = doc.components().iter().filter_map(|c| c.get("UNIQUEID")).collect();
        if let Some(ap::Data::Props(r)) = doc.streams.get("UniqueIDPrimitiveInformation") {
            ids.extend(r.items.iter().filter_map(|p| p.get("UNIQUEID")));
        }
        Self { ids, entries: BTreeMap::new(), wide: doc.wide_strings().iter().map(|w| w.index() + 1).max().unwrap_or(0), known }
    }

    /// An unused unique id made from `seed`.
    fn id(&mut self, seed: &str) -> String {
        let id = (0..).map(|k| letters(seed, k)).find(|id| !self.ids.contains(id)).unwrap_or_default();
        self.ids.insert(id.clone());
        id
    }

    /// Give new record `n` of `stream` its own unique id, the way Altium does, when the file keeps
    /// unique ids for that kind of primitive. The entry is a copy of an existing one for the kind.
    fn give_unique_id(&mut self, doc: &mut PcbDoc, stream: &str, n: usize, file: &str) {
        let obj = object_id(stream);
        let Some(ap::Data::Props(r)) = doc.streams.get_mut("UniqueIDPrimitiveInformation") else { return };
        let mut rec = self
            .entries
            .entry(obj)
            .or_insert_with(|| {
                let first = r.items.iter().find(|p| p.get("PRIMITIVEOBJECTID").is_some_and(|o| o.eq_ignore_ascii_case(obj)));
                // A file written from scratch has none to copy.
                first.cloned().unwrap_or_else(|| PropRecord::from_pairs(&[("PRIMITIVEINDEX", "0"), ("PRIMITIVEOBJECTID", obj), ("UNIQUEID", "")]))
            })
            .clone();
        rec.set("PRIMITIVEINDEX", &n.to_string());
        rec.set("UNIQUEID", &self.id(&format!("{file}/{stream}/{n}")));
        r.items.push(rec);
    }
}

/// Eight capital letters, the form Altium gives every object. Derived from the file, stream,
/// record and attempt so exporting twice gives the same bytes.
fn letters(seed: &str, attempt: u32) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.bytes().chain(attempt.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    (0..8).map(|k| char::from(b'A' + ((h >> (k * 8)) % 26) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altium_number_formats() {
        assert_eq!(fmt_float(90.0, " 0.00000000000000E+0000"), " 9.00000000000000E+0001");
        assert_eq!(fmt_float(0.0, "1E0"), " 0.00000000000000E+0000");
        assert_eq!(fmt_float(270.5, "90"), "270.5");
        assert_eq!(fmt_float(0.25, "E"), " 2.50000000000000E-0001");
        assert_eq!(fmt_mil(43_700_000), "4370mil");
        assert_eq!(fmt_mil(43_705_000), "4370.5mil");
        assert_eq!(fmt_mil(-5), "-0.0005mil");
    }
}

#[cfg(test)]
mod side_tests {
    use super::*;

    #[test]
    fn a_flipped_part_takes_its_paired_mechanical_layers_across() {
        let cv = Conv { cx: Ctx { file: "a.PcbDoc", copper: vec![1, 32], high: true, flip: 2.into() }, nets: 0 };
        for (from, to) in [(15, 16), (16, 15)] {
            let now = flipped(&cv, AL::Mechanical(from));
            assert_eq!(now, Some(AL::Mechanical(to)));
            assert_eq!(now.and_then(object_layer_name), Some(format!("MECHANICAL{to}")));
        }
    }
}
