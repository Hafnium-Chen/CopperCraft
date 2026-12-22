//! The built-in commands. Lengths in params are numbers of nanometres or strings with a unit
//! ("100mil", "2.54mm", "0.1in"); points are `[x, y]` pairs of lengths.

use crate::{Command, Error, Result, Sel, Session, params};
use coppercraft_model::geom::{BoardPlacement, Coord, Point, pt};
use coppercraft_model::{Id, pcb, sch};
use serde::Deserialize;
use serde_json::{Value, json};

/// A length: nanometres, or a string with a unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Len(pub Coord);

impl<'de> Deserialize<'de> for Len {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Len, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(f64),
            S(String),
        }
        match Raw::deserialize(d)? {
            Raw::N(n) => Ok(Len(n.round() as Coord)),
            Raw::S(s) => parse_len(&s).map(Len).ok_or_else(|| serde::de::Error::custom(format!("`{s}` is not a length (try \"100mil\" or \"2.54mm\")"))),
        }
    }
}

pub fn parse_len(s: &str) -> Option<Coord> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let v: f64 = num.trim().parse().ok()?;
    let nm = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "nm" => v,
        "um" => v * 1e3,
        "mm" => v * 1e6,
        "mil" | "mils" => v * 25_400.0,
        "in" | "inch" => v * 25_400_000.0,
        _ => return None,
    };
    Some(nm.round() as Coord)
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct P(pub Len, pub Len);

impl P {
    pub fn pt(self) -> Point {
        pt(self.0.0, self.1.0)
    }
}

macro_rules! cmd {
    ($name:ident, $id:literal, $title:literal, $help:literal, edits: $edits:literal, example: $ex:expr, run: $run:expr) => {
        static $name: Command = Command { id: $id, title: $title, help: $help, example: || $ex, edits: $edits, run: $run };
    };
}

mod altium;
mod dimension_more;
mod fab_table;
mod impedance;
mod areas;
mod align;
mod trackedit;
mod selmore;
mod boardshape;
mod planning;
mod routeclean;
mod libupdate;
mod stdlib;
mod fanout_more;
mod nettools;
mod convert;
mod padvia;
mod netedit;
mod reroute;
pub mod via_net;
mod dim_object;
mod paste_special;
mod backanno;
mod board;
mod check;
pub use check::NO_ERC_RULES;
mod classes;
mod comp_params;
mod design;
pub use design::{next_unit, schematic_part_params};
pub mod drc_report;
mod templates;
mod outjob_edit;
mod designators;
mod reset_designators;
mod place_more;
mod docs;
mod drag;
mod drag_push;
mod drawing;
mod blanket;
mod sch_audit;
mod sch_design;
mod sch_more;
mod edit2;
pub use edit2::unannotated;
mod kicad;
mod find;
mod labels;
mod wire_vertex;
pub mod libs;
pub mod supplier;
mod bom;
pub mod library;
mod net;
mod objects;
mod netreports;
mod variants;
mod paste;
pub use paste::{PASTE_ARRAY_LIMIT, paste_array_copies, paste_array_position};
pub mod part;
pub mod part_fp;
mod side;
mod place;
mod pour;
pub mod pour_manage;
mod recover;
mod history;
mod save_as;
mod add_existing;
mod pcb_route;
mod ipc2581;
mod step;
mod fab_outputs;
mod panelize;
mod pdf;
mod sch_route;
mod rules;
mod harness;
mod sheets;
pub mod sheet_sync;
mod select;
mod frames;
pub(crate) use frames::stamp as frame_stamp;
pub(crate) use pour::follow as follow_pours;
pub mod stackup;
mod stitch;
mod stack_layer;
mod board_edit;
pub mod pad_array;
mod vcs;

/// The box the selection fills (each object's extent, as Align uses), for View > Selected Objects;
/// None when nothing is selected.
pub fn selection_extent(s: &Session) -> Option<coppercraft_model::geom::Rect> {
    s.selection.iter().filter_map(|&sel| edit2::extent(s, sel)).reduce(|a, b| a.union(b))
}

pub fn all() -> Vec<&'static Command> {
    let mut v = vec![
        &PROJECT_NEW, &PROJECT_OPEN, &PROJECT_SAVE, &PROJECT_SUMMARY, &EDIT_UNDO, &EDIT_REDO, &EDIT_SELECT, &EDIT_DELETE, &EDIT_MOVE, &EDIT_ROTATE,
        &SCH_SHEET_ADD, &SCH_WIRE, &SCH_NET_LABEL, &SCH_POWER, &SCH_JUNCTION, &SCH_SET_PARAM, &SCH_ANNOTATE, &SCH_ANNOTATE_PREVIEW, &PCB_BOARD_ADD, &PCB_TRACK, &PCB_VIA, &PCB_MOVE_COMPONENT, &INSPECT_LIST,
    ];
    v.extend(altium::all());
    v.extend(fab_outputs::all());
    v.extend(areas::all());
    v.extend(align::all());
    v.extend(trackedit::all());
    v.extend(selmore::all());
    v.extend(boardshape::all());
    v.extend(planning::all());
    v.extend(routeclean::all());
    v.extend(libupdate::all());
    v.extend(stdlib::all());
    v.extend(fanout_more::all());
    v.extend(nettools::all());
    v.extend(convert::all());
    v.extend(padvia::all());
    v.extend(netedit::all());
    v.extend(reroute::all());
    v.extend(dim_object::all());
    v.extend(dimension_more::all());
    v.extend(fab_table::all());
    v.extend(impedance::all());
    v.extend(paste_special::all());
    v.extend(backanno::all());
    v.extend(design::all());
    v.extend(docs::all());
    v.extend(board::all());
    v.extend(check::all());
    v.extend(classes::all());
    v.extend(comp_params::all());
    v.extend(templates::all());
    v.extend(outjob_edit::all());
    v.extend(designators::all());
    v.extend(reset_designators::all());
    v.extend(place_more::all());
    v.extend(drag::all());
    v.extend(drawing::all());
    v.extend(sch_more::all());
    v.extend(blanket::all());
    v.extend(sch_audit::all());
    v.extend(sch_design::all());
    v.extend(edit2::all());
    v.extend(kicad::all());
    v.extend(library::all());
    v.extend(libs::all());
    v.extend(supplier::all());
    v.extend(bom::all());
    v.extend(labels::all());
    v.extend(wire_vertex::all());
    v.extend(find::all());
    v.extend(place::all());
    v.extend(net::all());
    v.extend(objects::all());
    v.extend(paste::all());
    v.extend(netreports::all());
    v.extend(variants::all());
    v.extend(part::all());
    v.extend(part_fp::all());
    v.extend(side::all());
    v.extend(rules::all());
    v.extend(pcb_route::all());
    v.extend(stitch::all());
    v.extend(pdf::all());
    v.extend(drc_report::all());
    v.extend(ipc2581::all());
    v.extend(step::all());
    v.extend(panelize::all());
    v.extend(pour::all());
    v.extend(pour_manage::all());
    v.extend(vcs::all());
    v.extend(recover::all());
    v.extend(history::all());
    v.extend(save_as::all());
    v.extend(add_existing::all());
    v.extend(sheets::all());
    v.extend(sheet_sync::all());
    v.extend(select::all());
    v.extend(frames::all());
    v.extend(harness::all());
    v.extend(stackup::all());
    v.extend(stack_layer::all());
    v.extend(board_edit::all());
    v.extend(pad_array::all());
    v
}

// ---- project

cmd!(PROJECT_NEW, "project.new", "New Project", "Start an empty project (the current one is closed without saving).", edits: false,
    example: json!({"name": "Demo"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String }
        let a: A = params("project.new", v)?;
        s.replace(coppercraft_model::Project::new(&a.name), None);
        Ok(json!({}))
    });

cmd!(PROJECT_OPEN, "project.open", "Open Project", "Open a .ccprj project, or a lone .ccsch or .ccpcb. If an autosave newer than the files is waiting (after a crash), the result has `recovery`; run project.recover to get it back.", edits: false,
    example: json!({"path": "/path/to/design.ccprj"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: std::path::PathBuf }
        let a: A = params("project.open", v)?;
        let p = coppercraft_model::file::open(&a.path).map_err(|e| Error::Refused(e.to_string()))?;
        let recovery = crate::autosave::pending(Some(&a.path));
        s.replace(p, Some(a.path));
        Ok(json!({"recovery": recovery}))
    });

cmd!(PROJECT_SAVE, "project.save", "Save Project", "Save as text files for git: the .ccprj and its .ccsch/.ccpcb documents beside it, to `path` (a .ccprj, or a folder for <name>.ccprj) or where it was opened from. An Untitled project takes its name from the file (or folder) it is first saved to. The first save of a new project outside any git repository makes one there (see vcs.commit).", edits: false,
    example: json!({"path": "/path/to/design.ccprj"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { path: Option<std::path::PathBuf> }
        let a: A = params("project.save", v)?;
        let (first, old) = (s.path.is_none(), s.path.clone());
        let path = a.path.or(s.path.clone()).ok_or_else(|| Error::Refused("no path to save to".into()))?;
        name_from_path(s, &path);
        let path = coppercraft_model::file::save(&s.project, &path).map_err(|e| Error::Refused(e.to_string()))?;
        s.path = Some(path.clone());
        save_project_lib(s, &path)?;
        let repo = if first { vcs::ensure_repo(&path)? } else { None };
        crate::autosave::clear(old.as_deref());
        crate::autosave::clear(Some(&path));
        s.dirty = false;
        s.refresh_stamp();
        Ok(json!({"path": path, "new_repository": repo}))
    });

/// After a save: write `<project>.cclib` with the parts the design uses, and list it in the
/// `.ccprj` (saved again when that adds the entry).
pub(crate) fn save_project_lib(s: &mut Session, path: &std::path::Path) -> Result<()> {
    let listed = s.project.libraries.len();
    if s.write_project_lib()?.is_some() && s.project.libraries.len() != listed {
        coppercraft_model::file::save(&s.project, path).map_err(|e| Error::Refused(e.to_string()))?;
    }
    Ok(())
}

/// An "Untitled" (or unnamed) project takes its name from where it is first saved: the file's
/// name for a .ccprj (`rt.ccprj` names it "rt"), else the folder's.
pub(crate) fn name_from_path(s: &mut Session, path: &std::path::Path) {
    let n = s.project.name.trim();
    if !n.is_empty() && !n.eq_ignore_ascii_case("untitled") {
        return;
    }
    let name = if path.extension().is_some() { path.file_stem() } else { path.file_name() };
    if let Some(name) = name.map(|x| x.to_string_lossy().trim().to_string()).filter(|x| !x.is_empty() && !x.eq_ignore_ascii_case("untitled")) {
        s.project.name = name;
    }
}

cmd!(PROJECT_SUMMARY, "project.summary", "Summary", "Counts of everything in the project.", edits: false,
    example: json!({}),
    run: |s, _| {
        let p = &s.project;
        let sheets: Vec<Value> = p.sheets.iter().map(|sh| {
            let count = |f: fn(&sch::Kind) -> bool| sh.items.iter().filter(|i| f(&i.kind)).count();
            json!({"name": sh.name, "components": count(|k| matches!(k, sch::Kind::Component(_))), "wires": count(|k| matches!(k, sch::Kind::Wire{..})), "items": sh.items.len()})
        }).collect();
        let boards: Vec<Value> = p.boards.iter().map(|b| {
            let count = |f: fn(&pcb::Kind) -> bool| b.items.iter().filter(|i| f(&i.kind)).count();
            json!({"name": b.name, "components": b.components.len(), "nets": b.nets.len(), "tracks": count(|k| matches!(k, pcb::Kind::Track{..})),
                   "arcs": count(|k| matches!(k, pcb::Kind::Arc{..})), "vias": count(|k| matches!(k, pcb::Kind::Via(_))), "copper_layers": b.stack.copper_count()})
        }).collect();
        Ok(json!({"name": p.name, "sheets": sheets, "boards": boards, "undo": s.can_undo(), "dirty": s.dirty}))
    });

// ---- edit

cmd!(EDIT_UNDO, "edit.undo", "Undo", "Undo the last change, or the last `steps` changes (edit.history lists them).", edits: false, example: json!({}),
    run: |s, v| {
        let n = history::steps("edit.undo", v, s.history().0.len())?;
        Ok(json!({"undone": (0..n).filter_map(|_| s.undo()).collect::<Vec<_>>()}))
    });
cmd!(EDIT_REDO, "edit.redo", "Redo", "Redo the last undone change, or the next `steps` of them.", edits: false, example: json!({}),
    run: |s, v| {
        let n = history::steps("edit.redo", v, s.history().1.len())?;
        Ok(json!({"redone": (0..n).filter_map(|_| s.redo()).collect::<Vec<_>>()}))
    });

cmd!(EDIT_SELECT, "edit.select", "Select", "Replace the selection (empty clears it). Selecting one member of a union selects the whole union.", edits: false,
    example: json!({"items": [{"in": "sheet", "sheet": 0, "id": 12}]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { items: Vec<Sel> }
        s.selection = params::<A>("edit.select", v)?.items;
        convert::expand_unions(s);
        Ok(json!({"selected": s.selection.len()}))
    });

#[derive(Deserialize, Default)]
struct Targets {
    #[serde(default)]
    items: Option<Vec<Sel>>,
}

fn targets(s: &Session, t: Targets) -> Result<Vec<Sel>> {
    let items = t.items.unwrap_or_else(|| s.selection.clone());
    if items.is_empty() {
        return Err(Error::Refused("nothing selected".into()));
    }
    Ok(items)
}

cmd!(EDIT_DELETE, "edit.delete", "Delete", "Delete `items`, or the selection.", edits: true,
    example: json!({"items": [{"in": "board", "board": 0, "id": 40}]}),
    run: |s, v| {
        let items = targets(s, params("edit.delete", v)?)?;
        let mut n = 0;
        for sel in &items {
            match *sel {
                Sel::Sheet { sheet, id } => {
                    let sh = sheet_mut(s, sheet)?;
                    let before = sh.items.len();
                    sh.items.retain(|i| i.id != Id(id));
                    n += before - sh.items.len();
                }
                Sel::Board { board, id } => {
                    let b = board_mut(s, board)?;
                    let before = b.items.len() + b.components.len();
                    b.items.retain(|i| i.id != Id(id));
                    b.components.retain(|c| c.id != Id(id));
                    n += before - b.items.len() - b.components.len();
                }
            }
        }
        s.selection.retain(|x| !items.contains(x));
        Ok(json!({"deleted": n}))
    });

#[derive(Deserialize)]
struct MoveArgs {
    #[serde(flatten)]
    t: Targets,
    dx: Len,
    dy: Len,
}

cmd!(EDIT_MOVE, "edit.move", "Move", "Move `items` (or the selection) by dx, dy.", edits: true,
    example: json!({"dx": "100mil", "dy": 0}),
    run: |s, v| {
        let a: MoveArgs = params("edit.move", v)?;
        let d = pt(a.dx.0, a.dy.0);
        for sel in targets(s, a.t)? {
            transform(s, sel, &|p| p + d, 0.0)?;
        }
        Ok(json!({}))
    });

#[derive(Deserialize)]
struct RotateArgs {
    #[serde(flatten)]
    t: Targets,
    #[serde(default = "ninety")]
    angle: f64,
    about: Option<P>,
}
fn ninety() -> f64 {
    90.0
}

cmd!(EDIT_ROTATE, "edit.rotate", "Rotate", "Rotate `items` (or the selection) counter-clockwise about `about`, or each about itself.", edits: true,
    example: json!({"angle": 90}),
    run: |s, v| {
        let a: RotateArgs = params("edit.rotate", v)?;
        for sel in targets(s, a.t)? {
            let c = a.about.map(P::pt).unwrap_or_else(|| anchor(s, sel).unwrap_or_default());
            let ang = a.angle;
            transform(s, sel, &|p| (p - c).rotated(ang) + c, ang)?;
        }
        Ok(json!({}))
    });

pub(crate) fn sheet_mut(s: &mut Session, i: usize) -> Result<&mut sch::Sheet> {
    s.project.sheets.get_mut(i).ok_or_else(|| Error::Refused(format!("no sheet {i}")))
}
pub(crate) fn board_mut(s: &mut Session, i: usize) -> Result<&mut pcb::Board> {
    s.project.boards.get_mut(i).ok_or_else(|| Error::Refused(format!("no board {i}")))
}

/// The point a schematic item rotates about, and its Location in Properties.
pub fn sch_anchor(i: &sch::Item) -> Point {
    match &i.kind {
            sch::Kind::Component(c) => c.placement.at,
            sch::Kind::Wire { points } | sch::Kind::Bus { points } => points[0],
            sch::Kind::NetLabel(l) => l.at,
            sch::Kind::PowerPort(p) => p.at,
            sch::Kind::Port(p) => p.at,
            sch::Kind::Junction { at } | sch::Kind::NoErc { at, .. } => *at,
            sch::Kind::BusEntry { a, .. } => *a,
            sch::Kind::SheetSymbol(x) => x.at,
            sch::Kind::HarnessConnector(x) => x.at,
            sch::Kind::SignalHarness { points, .. } => points[0],
            sch::Kind::Text(t) => t.at,
            sch::Kind::Shape(sh) => sh.bbox().centre(),
            sch::Kind::TextFrame(f) => f.a,
            sch::Kind::ParameterSet(p) => p.at,
            sch::Kind::CompileMask { a, .. } => *a,
            sch::Kind::Blanket(b) => b.points.first().copied().unwrap_or_default(),
    }
}

/// The point an object rotates about by default.
fn anchor(s: &Session, sel: Sel) -> Option<Point> {
    match sel {
        Sel::Sheet { sheet, id } => s.project.sheets.get(sheet)?.items.iter().find(|i| i.id == Id(id)).map(sch_anchor),
        Sel::Board { board, id } => {
            let b = s.project.boards.get(board)?;
            b.components.iter().find(|c| c.id == Id(id)).map(|c| c.placement.at).or_else(|| b.items.iter().find(|i| i.id == Id(id)).map(|i| match &i.kind {
                pcb::Kind::Track { a, .. } => *a,
                pcb::Kind::Arc { arc, .. } => arc.centre,
                pcb::Kind::Via(v) => v.at,
                pcb::Kind::Pad(p) => p.at,
                pcb::Kind::Fill { a, .. } => *a,
                pcb::Kind::Text(t) => t.at,
                pcb::Kind::Region { polygon, .. } => polygon.bbox().centre(),
                pcb::Kind::Pour(p) => p.outline.first().copied().unwrap_or_default(),
                pcb::Kind::Dimension(d) => d.anchor(),
            }))
        }
    }
}

/// Apply a point map (and a rotation for angled objects) to one object.
pub(crate) fn transform(s: &mut Session, sel: Sel, f: &dyn Fn(Point) -> Point, turn: f64) -> Result<()> {
    let spin = |a: &mut f64| *a = (*a + turn).rem_euclid(360.0);
    match sel {
        Sel::Sheet { sheet, id } => {
            let item = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no item {id}")))?;
            match &mut item.kind {
                sch::Kind::Component(c) => {
                    c.placement.at = f(c.placement.at);
                    spin(&mut c.placement.rotation);
                }
                sch::Kind::Wire { points } | sch::Kind::Bus { points } => points.iter_mut().for_each(|p| *p = f(*p)),
                sch::Kind::BusEntry { a, b } => (*a, *b) = (f(*a), f(*b)),
                sch::Kind::Junction { at } | sch::Kind::NoErc { at, .. } => *at = f(*at),
                sch::Kind::NetLabel(l) => (l.at, l.angle) = (f(l.at), (l.angle + turn).rem_euclid(360.0)),
                sch::Kind::PowerPort(p) => (p.at, p.angle) = (f(p.at), (p.angle + turn).rem_euclid(360.0)),
                sch::Kind::Port(p) => p.at = f(p.at),
                sch::Kind::SheetSymbol(x) => x.at = f(x.at),
                sch::Kind::HarnessConnector(x) => x.at = f(x.at),
                sch::Kind::SignalHarness { points, .. } => points.iter_mut().for_each(|p| *p = f(*p)),
                sch::Kind::Text(t) => (t.at, t.angle) = (f(t.at), (t.angle + turn).rem_euclid(360.0)),
                sch::Kind::Shape(sh) => sh.map(f, turn),
                sch::Kind::ParameterSet(p) => (p.at, p.angle) = (f(p.at), (p.angle + turn).rem_euclid(360.0)),
                sch::Kind::TextFrame(sch::TextFrame { a, b, .. }) | sch::Kind::CompileMask { a, b } => (*a, *b) = (f(*a), f(*b)),
                sch::Kind::Blanket(b) => b.points.iter_mut().for_each(|q| *q = f(*q)),
            }
        }
        Sel::Board { board, id } => {
            let b = board_mut(s, board)?;
            if let Some(c) = b.components.iter_mut().find(|c| c.id == Id(id)) {
                if c.locked {
                    return Err(Error::Refused(format!("{0} is locked; unlock it first with pcb.unlock {{\"designators\": [\"{0}\"]}}", c.designator)));
                }
                c.placement.at = f(c.placement.at);
                spin(&mut c.placement.rotation);
                return Ok(());
            }
            let item = b.items.iter_mut().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no board item {id}")))?;
            match &mut item.kind {
                pcb::Kind::Track { a, b, .. } => (*a, *b) = (f(*a), f(*b)),
                pcb::Kind::Arc { arc, .. } => {
                    arc.centre = f(arc.centre);
                    arc.start += turn;
                }
                pcb::Kind::Via(v) => v.at = f(v.at),
                pcb::Kind::Pad(p) => (p.at, p.angle) = (f(p.at), (p.angle + turn).rem_euclid(360.0)),
                pcb::Kind::Text(t) => (t.at, t.angle) = (f(t.at), (t.angle + turn).rem_euclid(360.0)),
                pcb::Kind::Region { polygon, .. } => polygon.outline.iter_mut().chain(polygon.holes.iter_mut().flatten()).for_each(|p| *p = f(*p)),
                pcb::Kind::Pour(p) => {
                    p.outline.iter_mut().for_each(|q| *q = f(*q));
                    p.fill.clear();
                }
                pcb::Kind::Fill { a, b, angle, .. } => {
                    // A fill is a rectangle turned by `angle` about its middle: move the middle, turn the angle.
                    let half = |a: i64, b: i64| ((i128::from(a) + i128::from(b)) / 2) as i64;
                    let mid = pt(half(a.x, b.x), half(a.y, b.y));
                    let to = f(mid);
                    let dx = i128::from(to.x) - i128::from(mid.x);
                    let dy = i128::from(to.y) - i128::from(mid.y);
                    let shift = |p: Point| Some(pt(i64::try_from(i128::from(p.x) + dx).ok()?, i64::try_from(i128::from(p.y) + dy).ok()?));
                    let (Some(start), Some(end)) = (shift(*a), shift(*b)) else {
                        return Err(Error::Refused("the moved fill goes beyond the coordinate range".into()));
                    };
                    (*a, *b) = (start, end);
                    spin(angle);
                }
                pcb::Kind::Dimension(d) => d.map(f, turn),
            }
        }
    }
    Ok(())
}

fn reflect(s: &mut Session, sel: Sel, f: &dyn Fn(Point) -> Point, swap_x: bool) -> Result<()> {
    transform(s, sel, f, 0.0)?;
    if let Sel::Sheet { sheet, id } = sel
        && let Some(sch::Item { kind: sch::Kind::Component(c), .. }) = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id == Id(id))
    {
        // A placement mirrors in local coordinates before it rotates. A document-axis
        // reflection reverses that rotation and, for a Y flip, adds a half turn.
        let half_turn = if swap_x { 0.0 } else { 180.0 };
        c.placement.rotation = (half_turn - c.placement.rotation).rem_euclid(360.0);
        c.placement.mirror = !c.placement.mirror;
    }
    Ok(())
}

// ---- schematic

pub(crate) fn push_sch(s: &mut Session, sheet: usize, kind: sch::Kind) -> Result<Value> {
    let id = s.project.new_id();
    sheet_mut(s, sheet)?.items.push(sch::Item { id, origin: None, kind });
    Ok(json!({"id": id.0}))
}

cmd!(SCH_SHEET_ADD, "sch.sheet.add", "Add Sheet", "Add an empty sheet. Optional `size` (A4 A3 A2 A1 A0 A B C D E, default A4), `orientation` (landscape or portrait), `template`, `title`, `rev`, `drawn_by`, `date`, `company` fill the title block.", edits: true,
    example: json!({"name": "Power", "size": "A4", "title": "Power supply", "rev": "A"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String, #[serde(flatten)] f: sheets::SheetFields }
        let a: A = params("sch.sheet.add", v)?;
        let id = s.project.new_id();
        let mut sheet = sch::Sheet { id, name: a.name.clone(), file: format!("{}.SchDoc", a.name), size: coppercraft_model::frame::paper_size(&coppercraft_model::frame::PAPERS[0], coppercraft_model::frame::Orientation::Landscape), ..Default::default() };
        sheets::apply_sheet_fields(&coppercraft_model::frame::templates(&s.project), &mut sheet, a.f)?;
        s.project.sheets.push(sheet);
        Ok(json!({"sheet": s.project.sheets.len() - 1}))
    });

cmd!(SCH_WIRE, "sch.place.wire", "Wire", "Place a wire through `points`.", edits: true,
    example: json!({"sheet": 0, "points": [["1000mil", "1000mil"], ["1500mil", "1000mil"]]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, points: Vec<P> }
        let a: A = params("sch.place.wire", v)?;
        if a.points.len() < 2 {
            return Err(Error::Refused("a wire needs two points".into()));
        }
        push_sch(s, a.sheet, sch::Kind::Wire { points: a.points.into_iter().map(P::pt).collect() })
    });

cmd!(SCH_NET_LABEL, "sch.place.net_label", "Net Label", "Place a net label: `text` names the net of the wire or pin end at `at`. `angle` (0, 90, 180 or 270, counter-clockwise) points the label away from that end: 0 reads to the right, 180 suits a pin on a part's left side and still reads left to right, ending at `at`. `font` is \"stroke\" (the schematic default) or a bundled family (Inter, JetBrains Mono, Liberation Sans), with `bold` and `italic`.", edits: true,
    example: json!({"sheet": 0, "at": ["1200mil", "1000mil"], "text": "SDA", "angle": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: P, text: String, #[serde(default)] angle: f64, font: Option<String>, bold: Option<bool>, italic: Option<bool> }
        let a: A = params("sch.place.net_label", v)?;
        let font = board::font_arg(&Default::default(), a.font.as_deref(), a.bold, a.italic)?;
        push_sch(s, a.sheet, sch::Kind::NetLabel(sch::Label { at: a.at.pt(), text: a.text, angle: a.angle, size: 0, font }))
    });

cmd!(SCH_POWER, "sch.place.power_port", "Power Port", "Place a power port on net `net`.", edits: true,
    example: json!({"sheet": 0, "at": ["1000mil", "900mil"], "net": "GND", "style": "power_ground"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: P, net: String, #[serde(default)] style: sch::PowerStyle, #[serde(default)] angle: f64 }
        let a: A = params("sch.place.power_port", v)?;
        push_sch(s, a.sheet, sch::Kind::PowerPort(sch::PowerPort { at: a.at.pt(), net: a.net, style: a.style, angle: a.angle, show_net: true, label: Point::ZERO, ..Default::default() }))
    });

cmd!(SCH_JUNCTION, "sch.place.manual_junction", "Manual Junction", "Place a junction dot.", edits: true,
    example: json!({"sheet": 0, "at": ["1200mil", "1000mil"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: usize, at: P }
        let a: A = params("sch.place.manual_junction", v)?;
        push_sch(s, a.sheet, sch::Kind::Junction { at: a.at.pt() })
    });

cmd!(SCH_SET_PARAM, "sch.set_param", "Set Parameter", "Set a component's designator (name \"Designator\") or a parameter such as Value or MPN, adding it if new. Name the component by `designator` (\"R1\", any sheet) or by `sheet` and item `id`.", edits: true,
    example: json!({"designator": "R1", "name": "MPN", "value": "RC0603FR-0710KL"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(default)] sheet: usize, id: Option<u64>, designator: Option<String>, name: String, value: String }
        let a: A = params("sch.set_param", v)?;
        let (sheet, id) = match (a.id, &a.designator) {
            (Some(id), _) => (a.sheet, id),
            (None, Some(d)) => {
                // Every unit of a multi-unit part takes a parameter, so set it on each one.
                let hits: Vec<(usize, u64)> = s.project.sheets.iter().enumerate().flat_map(|(si, sh)| sh.items.iter().filter(|i| matches!(&i.kind, sch::Kind::Component(c) if c.designator == *d)).map(move |i| (si, i.id.0))).collect();
                let Some(&first) = hits.first() else { return Err(Error::Refused(format!("no component {d} on any sheet (sch.tools.find_component lists them)"))) };
                if !a.name.eq_ignore_ascii_case("designator") {
                    for &(si, id) in &hits[1..] {
                        if let Some(sch::Kind::Component(c)) = s.project.sheets[si].items.iter_mut().find(|i| i.id == Id(id)).map(|i| &mut i.kind) {
                            sheets::set_param(&mut c.params, &sheets::canonical(&a.name), a.value.clone());
                        }
                    }
                }
                first
            }
            (None, None) => return Err(Error::Refused("say which component: `designator` (\"R1\") or `sheet` and `id`".into())),
        };
        if a.name.eq_ignore_ascii_case("designator") {
            rename_sch_component(s, sheet, id, &a.value)?;
        } else {
            let item = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no item {id} on sheet {sheet}")))?;
            let sch::Kind::Component(c) = &mut item.kind else { return Err(Error::Refused("not a component".into())) };
            sheets::set_param(&mut c.params, &sheets::canonical(&a.name), a.value);
        }
        Ok(json!({}))
    });

/// Rename all units of the selected schematic component's package.
fn rename_sch_component(s: &mut Session, sheet: usize, id: u64, name: &str) -> Result<()> {
    let item = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no item {id} on sheet {sheet}")))?;
    let sch::Kind::Component(c) = &mut item.kind else { return Err(Error::Refused("not a component".into())) };
    let old = std::mem::replace(&mut c.designator, name.to_string());
    if c.part_count > 1 {
        let lib = c.lib_ref.clone();
        for item in s.project.sheets.iter_mut().flat_map(|sheet| &mut sheet.items) {
            if let sch::Kind::Component(unit) = &mut item.kind
                && unit.designator == old && unit.lib_ref == lib && unit.part_count > 1
            {
                unit.designator = name.to_string();
            }
        }
    }
    Ok(())
}

/// The order a sheet's parts are numbered in (Altium's Processing Order).
#[derive(Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AnnotateOrder {
    /// Row by row from the top, each row left to right (the default).
    #[default]
    AcrossThenDown,
    /// Row by row from the bottom, each row left to right.
    AcrossThenUp,
    /// Column by column from the left, each column top to bottom.
    DownThenAcross,
    /// Column by column from the left, each column bottom to top.
    UpThenAcross,
}

#[derive(Deserialize, Default)]
struct AnnotateParams {
    #[serde(default)]
    order: AnnotateOrder,
    /// Sheet indexes to number; every sheet when absent.
    sheets: Option<Vec<usize>>,
}

fn annotate(s: &mut Session, p: &AnnotateParams) -> usize {
    let mut used: std::collections::HashSet<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
    let mut todo: Vec<(usize, usize)> = vec![];
    for (si, sheet) in s.project.sheets.iter().enumerate() {
        if p.sheets.as_ref().is_some_and(|l| !l.contains(&si)) {
            continue;
        }
        let mut order: Vec<usize> = (0..sheet.items.len()).filter(|&i| matches!(&sheet.items[i].kind, sch::Kind::Component(c) if c.designator.ends_with('?'))).collect();
        order.sort_by_key(|&i| match &sheet.items[i].kind {
            sch::Kind::Component(c) => {
                let (x, y) = (c.placement.at.x, c.placement.at.y);
                match p.order {
                    AnnotateOrder::AcrossThenDown => (-y, x),
                    AnnotateOrder::AcrossThenUp => (y, x),
                    AnnotateOrder::DownThenAcross => (x, -y),
                    AnnotateOrder::UpThenAcross => (x, y),
                }
            }
            _ => (0, 0),
        });
        todo.extend(order.into_iter().map(|i| (si, i)));
    }
    // The units of one multi-unit part (U?A, U?B) share a number: a unit joins the open group
    // of its part when that group lacks its unit, otherwise it starts a new one.
    let mut groups: Vec<(String, String, Vec<u32>, String)> = vec![];
    let mut n = 0;
    for (si, i) in todo {
        let item = &mut s.project.sheets[si].items[i];
        let sch::Kind::Component(c) = &mut item.kind else { continue };
        let prefix = c.designator.trim_end_matches('?').to_string();
        let open = (c.part_count > 1).then(|| groups.iter().position(|g| g.0 == prefix && g.1 == c.lib_ref && !g.2.contains(&c.part) && g.2.len() < c.part_count as usize)).flatten();
        let name = match open {
            Some(g) => {
                groups[g].2.push(c.part);
                groups[g].3.clone()
            }
            None => {
                let k = (1..).find(|k| !used.contains(&format!("{prefix}{k}"))).unwrap();
                let name = format!("{prefix}{k}");
                used.insert(name.clone());
                if c.part_count > 1 {
                    groups.push((prefix, c.lib_ref.clone(), vec![c.part], name.clone()));
                }
                name
            }
        };
        c.designator = name;
        n += 1;
    }
    n
}

cmd!(SCH_ANNOTATE, "sch.tools.annotate", "Annotate Schematics", "Number every designator ending in `?` (R? -> next free R number). `order` is the processing order within a sheet: across_then_down (default: row by row from the top, left to right), across_then_up, down_then_across (column by column) or up_then_across. `sheets` limits it to those sheet indexes.", edits: true,
    example: json!({"order": "across_then_down"}),
    run: |s, v| {
        let p: AnnotateParams = params("sch.tools.annotate", v)?;
        Ok(json!({"annotated": annotate(s, &p)}))
    });

cmd!(SCH_ANNOTATE_PREVIEW, "sch.tools.annotation.preview", "Annotate Preview", "List the designator changes Annotate would make, without changing anything: `changes` has the sheet, item id, current and proposed designator of each. Takes the same `order` and `sheets` as sch.tools.annotate, and `all: true` to preview Force Annotate (every part numbered again).", edits: false,
    example: json!({"order": "across_then_down", "all": false}),
    run: |s, v| {
        #[derive(Deserialize, Default)]
        struct A {
            #[serde(default)]
            all: bool,
        }
        let a: A = params("sch.tools.annotation.preview", v.clone())?;
        let p: AnnotateParams = params("sch.tools.annotation.preview", v)?;
        let saved = s.project.clone();
        let designators = |p: &coppercraft_model::Project| -> Vec<(usize, u64, String)> {
            let mut v = vec![];
            for (si, sheet) in p.sheets.iter().enumerate() {
                for i in &sheet.items {
                    if let sch::Kind::Component(c) = &i.kind {
                        v.push((si, i.id.0, c.designator.clone()));
                    }
                }
            }
            v
        };
        let before = designators(&saved);
        if a.all {
            reset_designators::reset(s, |si, _, _| p.sheets.as_ref().is_none_or(|l| l.contains(&si)));
        }
        annotate(s, &p);
        let after: std::collections::HashMap<u64, String> = designators(&s.project).into_iter().map(|(_, id, d)| (id, d)).collect();
        s.project = saved;
        let changes: Vec<Value> = before.into_iter().filter_map(|(si, id, was)| {
            let now = after.get(&id)?;
            (*now != was).then(|| json!({"sheet": si, "id": id, "from": was, "to": now}))
        }).collect();
        Ok(json!({"changes": changes}))
    });

// ---- board

cmd!(PCB_BOARD_ADD, "pcb.board.add", "Add Board", "Add an empty two-layer board, with starter design rules for common low-cost fabs (rules.list shows them).", edits: true,
    example: json!({"name": "Main"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { name: String }
        let a: A = params("pcb.board.add", v)?;
        let id = s.project.new_id();
        let copper = |i: u8, name: &str| pcb::StackLayer { layer: Some(pcb::Layer::Copper(i)), name: name.into(), kind: pcb::StackKind::Signal, thickness: 35_000, material: "Copper".into(), dielectric_constant: None };
        let core = pcb::StackLayer { layer: None, name: "Core".into(), kind: pcb::StackKind::Dielectric, thickness: 1_510_000, material: "FR-4".into(), dielectric_constant: Some(4.5) };
        s.project.boards.push(pcb::Board { id, name: a.name.clone(), file: format!("{}.PcbDoc", a.name), stack: pcb::LayerStack { layers: vec![copper(0, "Top Layer"), core, copper(1, "Bottom Layer")] }, rules: coppercraft_model::rules::RuleSet::starter().rules, ..Default::default() });
        Ok(json!({"board": s.project.boards.len() - 1}))
    });

fn net_of(b: &mut pcb::Board, name: Option<String>) -> Option<pcb::NetId> {
    let name = name?;
    Some(b.net(&name).unwrap_or_else(|| {
        b.nets.push(pcb::Net { name });
        pcb::NetId(b.nets.len() as u32 - 1)
    }))
}

cmd!(PCB_TRACK, "pcb.place.line", "Track", "Place tracks along `points` on a copper layer (0 = top).", edits: true,
    example: json!({"board": 0, "layer": 0, "points": [["1000mil", "1000mil"], ["1500mil", "1000mil"]], "width": "10mil", "net": "GND"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { board: usize, layer: u8, points: Vec<P>, width: Len, net: Option<String> }
        let a: A = params("pcb.place.line", v)?;
        if a.points.len() < 2 {
            return Err(Error::Refused("a track needs two points".into()));
        }
        let ids: Vec<Id> = (1..a.points.len()).map(|_| s.project.new_id()).collect();
        let b = board_mut(s, a.board)?;
        let net = net_of(b, a.net);
        for (w, id) in a.points.windows(2).zip(&ids) {
            b.items.push(pcb::Item { id: *id, origin: None, net, kind: pcb::Kind::Track { layer: pcb::Layer::Copper(a.layer), a: w[0].pt(), b: w[1].pt(), width: a.width.0 } });
        }
        Ok(json!({"ids": ids.iter().map(|i| i.0).collect::<Vec<_>>()}))
    });

cmd!(PCB_VIA, "pcb.place.via", "Via", "Place a through via. Without a net it takes the net of the copper it lands on (a track, pad, via or pour, on any layer), and the pours around it are repoured. Where it touches two or more nets it refuses until `net` names one; `\"net\": \"\"` places it on no net.", edits: true,
    example: json!({"board": 0, "at": ["1500mil", "1000mil"], "diameter": "24mil", "hole": "12mil", "net": "GND"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { board: usize, at: P, diameter: Len, hole: Len, net: Option<String> }
        let a: A = params("pcb.place.via", v)?;
        let id = s.project.new_id();
        let b = board_mut(s, a.board)?;
        let bottom = pcb::Layer::Copper(b.stack.copper_count().max(2) as u8 - 1);
        let at = a.at.pt();
        let net = match a.net {
            Some(n) if n.is_empty() => None,
            Some(n) => net_of(b, Some(n)),
            None => match via_net::touching_nets(b, at, a.diameter.0)[..] {
                [] => None,
                [one] => Some(one),
                ref many => {
                    let names: Vec<&str> = many.iter().filter_map(|n| b.net_name(*n)).collect();
                    let mm = |c: coppercraft_model::geom::Coord| c as f64 / 1e6;
                    return Err(Error::Refused(format!("the via at ({:.2}mm, {:.2}mm) touches {}; pass \"net\" to say which (or \"net\": \"\" for no net)", mm(at.x), mm(at.y), via_net::and_list(&names))));
                }
            },
        };
        b.items.push(pcb::Item { id, origin: None, net, kind: pcb::Kind::Via(pcb::Via { at, diameter: a.diameter.0, hole: a.hole.0, from: pcb::Layer::Copper(0), to: bottom }) });
        let set = coppercraft_pour::Settings::from_board(b);
        let stale = coppercraft_pour::stale(b);
        for &p in &stale {
            coppercraft_pour::repour(b, p, &set).map_err(|e| Error::Refused(format!("could not repour pour {} around the via: {e}", p.0)))?;
        }
        Ok(json!({"id": id.0, "net": net.and_then(|n| b.net_name(n)), "repoured": stale.iter().map(|p| p.0).collect::<Vec<_>>()}))
    });

cmd!(PCB_MOVE_COMPONENT, "pcb.component.place", "Place Component", "Move a component by designator to `at`, with optional rotation and side. Rotation is Altium's number on either side: a bottom part (`bottom: true`) is flipped top to bottom in its own frame, then turned by `rotation`.", edits: true,
    example: json!({"board": 0, "designator": "R1", "at": ["2000mil", "1500mil"], "rotation": 90, "bottom": false}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { board: usize, designator: String, at: P, rotation: Option<f64>, bottom: Option<bool> }
        let a: A = params("pcb.component.place", v)?;
        let b = board_mut(s, a.board)?;
        let c = b.components.iter_mut().find(|c| c.designator == a.designator).ok_or_else(|| Error::Refused(format!("no component {}", a.designator)))?;
        c.placement = BoardPlacement { at: a.at.pt(), rotation: a.rotation.unwrap_or(c.placement.rotation), mirror: a.bottom.unwrap_or(c.placement.mirror) };
        Ok(json!({"id": c.id.0}))
    });

cmd!(INSPECT_LIST, "inspect.list", "List Objects", "List a sheet's or board's objects with ids (first `limit`, default 50).", edits: false,
    example: json!({"board": 0, "limit": 20}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { sheet: Option<usize>, board: Option<usize>, limit: Option<usize> }
        let a: A = params("inspect.list", v)?;
        let limit = a.limit.unwrap_or(50);
        if let Some(i) = a.sheet {
            let sh = s.project.sheets.get(i).ok_or_else(|| Error::Refused(format!("no sheet {i}")))?;
            return Ok(Value::Array(sh.items.iter().take(limit).map(|it| json!({"id": it.id.0, "item": it.kind})).collect()));
        }
        let i = a.board.unwrap_or(0);
        let b = s.project.boards.get(i).ok_or_else(|| Error::Refused(format!("no board {i}")))?;
        let comps = b.components.iter().map(|c| json!({"id": c.id.0, "designator": c.designator, "at": c.placement.at, "rotation": c.placement.rotation, "bottom": c.placement.mirror}));
        let items = b.items.iter().map(|it| json!({"id": it.id.0, "net": it.net.and_then(|n| b.net_name(n)), "item": it.kind}));
        Ok(Value::Array(comps.chain(items).take(limit).collect()))
    });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_take_units() {
        assert_eq!(parse_len("100mil"), Some(2_540_000));
        assert_eq!(parse_len("2.54 mm"), Some(2_540_000));
        assert_eq!(parse_len("0.1in"), Some(2_540_000));
        assert_eq!(parse_len("12"), Some(12));
        assert_eq!(parse_len("3 furlongs"), None);
    }

    #[test]
    fn script_edits_and_undo() {
        let mut s = Session::default();
        let out = s
            .run_script(&json!([
                {"command": "sch.sheet.add", "params": {"name": "Main"}},
                {"command": "sch.place.wire", "params": {"sheet": 0, "points": [["0mil", "0mil"], ["100mil", "0mil"]]}},
                {"command": "sch.place.power_port", "params": {"sheet": 0, "at": ["0mil", "0mil"], "net": "GND"}},
                {"command": "pcb.board.add", "params": {"name": "Main"}},
                {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "points": [[0, 0], ["1mm", 0], ["1mm", "1mm"]], "width": "0.2mm", "net": "GND"}},
            ]))
            .unwrap();
        let wire = out[1]["id"].as_u64().unwrap();
        assert_eq!(s.project.boards[0].items.len(), 2);
        assert_eq!(s.project.boards[0].nets[0].name, "GND");
        s.run("edit.move", json!({"items": [{"in": "sheet", "sheet": 0, "id": wire}], "dx": "50mil", "dy": 0})).unwrap();
        let sch::Kind::Wire { points } = &s.project.sheets[0].items[0].kind else { panic!() };
        assert_eq!(points[0], pt(1_270_000, 0));
        assert_eq!(s.undo().as_deref(), Some("Move"));
        let sch::Kind::Wire { points } = &s.project.sheets[0].items[0].kind else { panic!() };
        assert_eq!(points[0], pt(0, 0));
        assert_eq!(s.redo().as_deref(), Some("Move"));
        // A failing step leaves the project untouched and names the step.
        let before = s.project.clone();
        let err = s.run_script(&json!([{"command": "edit.delete", "params": {"items": []}}])).unwrap_err().to_string();
        assert!(err.contains("step 1") && err.contains("nothing selected"), "{err}");
        assert_eq!(s.project, before);
    }

    #[test]
    fn annotate_numbers_question_marks() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let comp = |d: &str, y: i64| sch::Kind::Component(sch::Component {
            designator: d.into(), part: 1, part_count: 1, placement: coppercraft_model::geom::Placement { at: pt(0, y), ..Default::default() }, symbol: Default::default(),
            lib_ref: "RES".into(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None,
        });
        for (d, y) in [("R1", 0), ("R?", 10), ("R?", 20), ("C?", 0)] {
            push_sch(&mut s, 0, comp(d, y)).unwrap();
        }
        assert_eq!(s.run("sch.tools.annotate", json!({})).unwrap()["annotated"], 3);
        let names: Vec<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        assert_eq!(names, ["R1", "R3", "R2", "C1"]);
    }

    #[test]
    fn annotate_preview_matches_apply_for_every_order_and_changes_nothing() {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "A"})).unwrap();
        let comp = |d: &str, x: i64, y: i64| sch::Kind::Component(sch::Component {
            designator: d.into(), part: 1, part_count: 1, placement: coppercraft_model::geom::Placement { at: pt(x, y), ..Default::default() }, symbol: Default::default(),
            lib_ref: "RES".into(), description: String::new(), params: vec![], footprints: vec![], unique_id: String::new(), shown: None,
        });
        for (x, y) in [(0, 0), (10, 0), (0, 10), (10, 10)] {
            push_sch(&mut s, 0, comp("R?", x, y)).unwrap();
        }
        let original = s.project.clone();
        for order in ["across_then_down", "across_then_up", "down_then_across", "up_then_across"] {
            let preview = s.run("sch.tools.annotation.preview", json!({"order": order})).unwrap();
            assert_eq!(s.project, original, "a preview changes nothing");
            let proposed: Vec<String> = preview["changes"].as_array().unwrap().iter().map(|c| c["to"].as_str().unwrap().to_string()).collect();
            s.run("sch.tools.annotate", json!({"order": order})).unwrap();
            let applied: Vec<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
            assert_eq!(proposed, applied, "{order}");
            s.undo().unwrap();
            assert_eq!(s.project, original);
        }
        // Items are (0,0) (10,0) (0,10) (10,10): the top row is y = 10.
        s.run("sch.tools.annotate", json!({"order": "across_then_down"})).unwrap();
        let names: Vec<String> = s.project.sch_components().map(|(_, c)| c.designator.clone()).collect();
        assert_eq!(names, ["R3", "R4", "R1", "R2"]);
    }

    #[test]
    fn every_command_has_unique_id_and_parsable_example() {
        let s = Session::default();
        let mut ids: Vec<&str> = s.commands().iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), s.commands().len());
        for c in s.commands() {
            assert!((c.example)().is_object(), "{}", c.id);
        }
    }
}
