//! A whole project as new Altium files, with no originals to start from: a PrjPcb, one SchDoc
//! per sheet and one PcbDoc per board. Boards go through the same writer as an edited board
//! (every object is new), sheets are written record by record here.

use super::ends::{Ends, e5};
use super::{Rendered, Report, altium_id, copper::Known, letters, settings, write_board};
use crate::Error;
use coppercraft_altium::pcb::build::{self, CopperLayer, Dielectric};
use coppercraft_altium::pcb::{OutlineArc, OutlineVertex, PcbDoc, Primitive, PropRecord, nm_to_units};
use coppercraft_altium::sch::{PLAIN_POINTS, Record, RecordType as T, point_names};
use coppercraft_model::{Param, Project};
use coppercraft_model::expansion::{Expansions, MASK_GROWTH};
use coppercraft_model::geom::{Placement, Point, to_mm};
use coppercraft_model::pcb::{Board, Component as PcbComponent, Edge, Item, Kind as PcbKind, Layer, Rule, RuleKind, StackKind, StackLayer};
use coppercraft_model::sch::{Component, Justify, Kind, LabelRoom, PinType, PortIo, PowerStyle, Shape, Sheet, Side};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Write `project` as new Altium files into `dir`: `<name>.PrjPcb`, its SchDocs and PcbDocs.
pub fn export_new(project: &Project, dir: &Path) -> Result<Report, Error> {
    export_new_with(project, &[], dir)
}

/// [`export_new`] with the library's `parts`, for the symbols of the alternates that variants fit.
pub fn export_new_with(project: &Project, parts: &[coppercraft_parts::Part], dir: &Path) -> Result<Report, Error> {
    let (files, report) = render_new_with(project, parts)?;
    // Written from scratch, a file holds only what CopperCraft models: never over an existing one.
    if let Some(to) = files.iter().map(|(rel, _)| dir.join(rel)).find(|to| to.symlink_metadata().is_ok()) {
        return Err(Error::Read { path: to.display().to_string(), msg: "already exists (nothing was written); choose an empty folder, or pass `source` with the original Altium project so its files are used as the base".into() });
    }
    super::put_files(&files, dir)?;
    Ok(report)
}

/// A name safe as a file name, or `fallback` when nothing is left.
fn safe(name: &str, fallback: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    if s.trim().is_empty() { fallback.into() } else { s.trim().to_string() }
}

/// `file` if it already ends in `ext` (any case), else a name made from `name`. Never one of
/// `taken`.
fn file_for(file: &str, name: &str, ext: &str, fallback: &str, taken: &mut BTreeSet<String>) -> String {
    let base = if file.to_ascii_lowercase().ends_with(&ext.to_ascii_lowercase()) { safe(file, fallback) } else { format!("{}{ext}", safe(name, fallback)) };
    let stem = base[..base.len() - ext.len()].to_string();
    let out = (1..).map(|k| if k == 1 { base.clone() } else { format!("{stem}_{k}{ext}") }).find(|f| !taken.contains(&f.to_ascii_lowercase())).unwrap_or(base);
    taken.insert(out.to_ascii_lowercase());
    out
}

/// The file a sheet symbol's `file` is written as. Its ending may not be the sheet's own, as in
/// the netlist: a sheet made in CopperCraft is a .ccsch.
fn written_as(renamed: &BTreeMap<String, String>, file: &str) -> String {
    let stem = |f: &str| f.rsplit_once('.').map_or(f, |x| x.0).to_string();
    let low = file.to_ascii_lowercase().replace('\\', "/");
    renamed.get(&low).or_else(|| renamed.iter().find(|(f, _)| !low.is_empty() && stem(f) == stem(&low)).map(|x| x.1)).cloned().unwrap_or_else(|| file.into())
}

/// [`export_new`] in memory: each file's name and bytes.
pub fn render_new(project: &Project) -> Result<Rendered, Error> {
    render_new_with(project, &[])
}

/// [`render_new`] with the library's `parts`.
pub fn render_new_with(project: &Project, parts: &[coppercraft_parts::Part]) -> Result<Rendered, Error> {
    let mut report = Report::default();
    let mut files = vec![];
    let mut taken = BTreeSet::new();
    let prj = file_for("", &project.name, ".PrjPcb", "Project", &mut taken);
    let sheet_files: Vec<String> = project.sheets.iter().map(|s| file_for(&s.file, &s.name, ".SchDoc", "Sheet", &mut taken)).collect();
    let board_files: Vec<String> = project.boards.iter().map(|b| file_for(&b.file, &b.name, ".PcbDoc", "Board", &mut taken)).collect();
    // Sheet symbols name their child sheet by its file: follow any renaming.
    let renamed: BTreeMap<String, String> = project.sheets.iter().zip(&sheet_files).map(|(s, f)| (s.file.to_ascii_lowercase(), f.clone())).collect();
    // What each schematic part was written as, so board parts link to it.
    let mut links = Links::of(project);
    let flow = added::harnesses(project);
    let mut harness_files = vec![];
    for (si, file) in sheet_files.iter().enumerate() {
        let new = added::sheet(project, si, file, &renamed, &flow, &mut links, &mut report)?;
        harness_files.extend(new.iter().skip(1).map(|f| f.0.clone()));
        files.extend(new);
    }
    report.warnings.extend(links.unit_warning(&prj));
    report.warnings.extend(compile::warnings(project, &prj));
    for (board, file) in project.boards.iter().zip(&board_files) {
        files.push((file.clone(), added::board(project, board, file, &links, &mut report)?));
    }
    let scope = crate::prj::scope_line(coppercraft_connect::altium_scope(project));
    let naming: String = coppercraft_connect::NAMING_PARAMS.iter().map(|n| crate::prj::naming_line(project, n) + "\r\n").collect();
    let format = coppercraft_model::param(&project.params, coppercraft_connect::channel_names::FORMAT_PARAM).map(|f| format!("{}={f}\r\n", coppercraft_connect::channel_names::FORMAT_PARAM)).unwrap_or_default();
    let mut text = format!("[Design]\r\nVersion=1.0\r\n{scope}\r\n{naming}{format}ChannelRoomNamingStyle=0\r\nOutputPath=Project Outputs\r\n");
    for (k, f) in sheet_files.iter().chain(&board_files).chain(&harness_files).enumerate() {
        text.push_str(&crate::prj::document(k + 1, f));
    }
    if !project.variants.is_empty() {
        let paths = links::Paths::new(project, &links);
        let path = |key: &str, own: &str| paths.of(key, own).map(|p| p.0).or_else(|| own.starts_with('\\').then(|| own.to_string()));
        let variants = crate::variants::build(project, &project.variants, path);
        let (with, left) = crate::variants::patch(text.as_bytes(), &[], &variants);
        text = String::from_utf8_lossy(&with).trim_start_matches('\u{feff}').to_string();
        report.warnings.extend(crate::variants::warning(&prj, &left));
    }
    // The net options have their own lines above and the check levels sections of their own; only what those
    // cannot hold is a parameter. Altium has the parameters first.
    let params: Vec<_> = project.params.iter().filter(|p| !crate::erc_levels::fits(p) && !coppercraft_connect::is_net_option(&p.name)).collect();
    if !params.is_empty() {
        text.push_str("\r\n");
        for (k, p) in params.iter().enumerate() {
            text.push_str(&format!("[Parameter{}]\r\nName={}\r\nValue={}\r\n", k + 1, p.name, p.value));
        }
    }
    text.push_str(&crate::erc_levels::sections(&project.params));
    // Altium marks a project file with letters outside ASCII as UTF-8.
    if !text.is_ascii() {
        text.insert(0, '\u{feff}');
    }
    files.insert(0, (prj, text.into_bytes()));
    report.files = files.iter().map(|(f, _)| f.clone()).collect();
    let mut out = (files, report);
    alternates::finish(project, None, parts, &mut out)?;
    Ok(out)
}

/// `sheet` as it comes back from a new Altium file: with the fonts and colours Altium spells out,
/// and lengths as it counts them. None when it cannot be written.
pub fn there_and_back(project: &Project, sheet: &Sheet) -> Option<Sheet> {
    let bytes = sheet_doc(sheet, &project.images, &sheet.file, &BTreeMap::new(), &mut Links::default(), &mut Report::default()).ok()?;
    let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).ok()?).ok()?;
    Some(crate::sheet(&mut Project::new(""), &doc, &sheet.file, &mut vec![]))
}

// ---------------------------------------------------------------------------------------------
// PcbDoc

/// `c` (0xRRGGBB) as Altium stores it, or its own number `usual` for no choice.
fn colour(c: Option<u32>, usual: i64) -> i64 {
    c.map_or(usual, |c| i64::from(crate::sch::rgb(c.into())))
}

/// The Altium id of each inner copper layer of `was` (its places in the stack are `inner`). A signal
/// layer keeps the one its file gave it, since the per-layer keys of the rules go by it; the others
/// take the first free ones, those that were planes last: no rule speaks of them.
fn mid_ids(was: &Board, inner: &[usize]) -> Result<BTreeMap<usize, u8>, String> {
    let ls = &was.stack.layers;
    let mut ids = BTreeMap::new();
    let (planes, mut rest): (Vec<usize>, Vec<usize>) = inner.iter().partition(|&&i| ls[i].kind == StackKind::Plane);
    rest.retain(|&i| {
        let own = ls[i].altium.filter(|id| (2..=31).contains(id) && !ids.values().any(|v| v == id));
        own.map(|id| ids.insert(i, id)).is_none()
    });
    for i in rest.into_iter().chain(planes) {
        let free = (2..=31).find(|n| !ids.values().any(|v| v == n)).ok_or("the stack has more copper layers than Altium allows")?;
        ids.insert(i, free);
    }
    Ok(ids)
}

/// The copper layers of the stack `ls` as Altium layers: the first is Top (1), the last Bottom (32)
/// and those between them mid layers or planes. `was` is the board before [`super::planes::prepare`].
fn copper(ls: &[StackLayer], was: &Board, joined: &mut Vec<String>) -> Result<Vec<CopperLayer>, String> {
    let cu: Vec<usize> = (0..ls.len()).filter(|&i| matches!(ls[i].kind, StackKind::Signal | StackKind::Plane)).collect();
    let [first, inner @ .., last] = &cu[..] else {
        let side = |id, name: &str| CopperLayer { id, name: name.into(), thickness: nm_to_units(35_000), dielectric: Dielectric { height: nm_to_units(1_500_000), ..Default::default() } };
        return Ok(vec![side(1, "Top Layer"), side(32, "Bottom Layer")]);
    };
    let plane = |i: usize| ls[i].altium.filter(|_| ls[i].kind == StackKind::Plane);
    let mut ids = mid_ids(was, &inner.iter().copied().filter(|&i| plane(i).is_none()).collect::<Vec<_>>())?;
    ids.extend(inner.iter().filter_map(|&i| Some((i, plane(i)?))));
    ids.extend([(*first, 1), (*last, 32)]);
    let mut out = vec![];
    for (i, id) in ids {
        let l = &ls[i];
        // Altium's older keys hold one dielectric a gap: several plies go as one of their height.
        let plies: Vec<_> = ls[i + 1..].iter().take_while(|d| d.kind == StackKind::Dielectric).collect();
        let dielectric = plies.first().map_or_else(Dielectric::default, |d| Dielectric {
            height: nm_to_units(plies.iter().map(|d| d.thickness).sum()),
            constant: d.dielectric_constant.unwrap_or(4.8),
            material: if d.material.is_empty() { "FR-4".into() } else { d.material.clone() },
            ply: d.ply.map(super::setup::ply_code),
        });
        if plies.len() > 1 {
            joined.push(l.name.clone());
        }
        out.push(CopperLayer { id, name: l.name.clone(), thickness: nm_to_units(l.thickness), dielectric });
    }
    Ok(out)
}

pub(super) fn norm(a: f64) -> f64 {
    a.rem_euclid(360.0)
}

/// Board6 outline vertices: each edge from its start, arcs with their centre and angles.
pub(super) fn outline(edges: &[Edge]) -> Vec<OutlineVertex> {
    let u = |v: i64| nm_to_units(v);
    // An arc over a half turn goes as two halves, so a full circle keeps distinct ends.
    let halves = edges.iter().flat_map(|e| match e {
        Edge::Arc { arc } if arc.sweep.abs() > 180.0 => {
            let h = arc.sweep / 2.0;
            vec![Edge::Arc { arc: coppercraft_model::geom::Arc { sweep: h, ..*arc } }, Edge::Arc { arc: coppercraft_model::geom::Arc { start: arc.start + h, sweep: h, ..*arc } }]
        }
        e => vec![e.clone()],
    });
    halves
        .map(|e| match &e {
            Edge::Line { a, .. } => OutlineVertex { x: u(a.x), y: u(a.y), arc: None },
            Edge::Arc { arc } => {
                let s = arc.start_point();
                let (sa, ea) = if arc.sweep >= 0.0 { (arc.start, arc.start + arc.sweep) } else { (arc.start + arc.sweep, arc.start) };
                let arc = OutlineArc { cx: u(arc.centre.x), cy: u(arc.centre.y), radius: u(arc.radius), start_angle: norm(sa), end_angle: norm(ea) };
                OutlineVertex { x: u(s.x), y: u(s.y), arc: Some(arc) }
            }
        })
        .collect()
}

fn board_doc(b: &Board, models: &[coppercraft_model::Model], file: &str, lib_refs: &BTreeMap<coppercraft_model::Id, String>, report: &mut Report) -> Result<Vec<u8>, String> {
    // Every object is new: the board's own origins (if it was imported) point at another file.
    let mut nb = b.clone();
    nb.file = file.into();
    let planes = super::planes::prepare(&mut nb, file, report);
    let mut joined = vec![];
    let mut ring = outline(&b.outline);
    // Altium repeats the first vertex at the end. Without it the last edge is none to it, and it
    // drops the line there that keeps each plane back from the board's edge.
    ring.extend(ring.first().cloned().map(|v| OutlineVertex { arc: None, ..v }));
    let mut record = build::board_record(&copper(&nb.stack.layers, b, &mut joined)?, &ring);
    if !joined.is_empty() {
        report.warnings.push(format!("{file}: the dielectric plies below {} are written as one of their total thickness, with the first one's material and Dk: split them in Altium under Design > Layer Stack Manager", joined.join(", ")));
    }
    super::setup::mask_keys(b, &mut record);
    crate::pcb::write_layer_pairs(&mut record, b);
    crate::impedance::write_profiles(&mut record, &b.impedance);
    let mut doc = PcbDoc::blank(record);
    for c in &b.cutouts {
        cutout(c, None, &mut doc);
        *report.added.entry("Regions6".into()).or_default() += 1;
    }
    classes(b, &mut doc, file);
    rules(b, &nb.rules, &mut doc, file, report);
    report.planes.extend(planes.to_fill(b, &nb, &doc, file));
    // Compared before a plane becomes a signal layer, which its pours were not poured on.
    let known = Known { stale: coppercraft_pour::stale(b).into_iter().collect(), negative: true, ..Known::forget(&mut nb) };
    write_board(&nb, &known, &[], None, &mut doc, file, report);
    planes.finish(&mut doc, &known, file, report);
    if let Some(r) = doc.board_records_mut().first_mut() {
        super::stack_v8::write(r);
    }
    // Every part is new, so the records are in the board's order.
    for (rec, c) in doc.components_mut().iter_mut().zip(&nb.components) {
        rec.set("SOURCELIBREFERENCE", lib_refs.get(&c.id).map_or("", String::as_str));
    }
    bodies(&nb, models, |_| true, &mut doc, file, report);
    doc.to_bytes().map_err(|e| e.to_string())
}

/// ComponentBodies6 and its shape based twin for every footprint body of the parts `of`, each distinct STEP model
/// embedded once in Models. Altium's model CHECKSUM is left 0.
pub(super) fn bodies(b: &Board, models: &[coppercraft_model::Model], of: impl Fn(&coppercraft_model::pcb::Component) -> bool, doc: &mut PcbDoc, file: &str, report: &mut Report) {
    let u = |v: i64| nm_to_units(v);
    let mil = |v: i64| build::mil(nm_to_units(v));
    let mut guids: BTreeMap<coppercraft_model::Id, (String, String)> = BTreeMap::new();
    let mut skipped = 0;
    let (mut unread, mut sized) = (BTreeSet::new(), BTreeSet::new());
    for c in b.components.iter().filter(|c| of(c)) {
        let Some(ci) = doc.components().iter().position(|r| r.get("SOURCEDESIGNATOR").as_deref() == Some(c.designator.as_str())) else {
            skipped += c.footprint.bodies.len();
            continue;
        };
        let pl = c.placement.xf();
        for body in &c.footprint.bodies {
            let Some((layer, v7)) = super::footprint_layer(doc, file, pl.mirror.then(|| b.flip()), body.layer) else {
                skipped += 1;
                continue;
            };
            let model = body.model.and_then(|id| models.iter().find(|m| m.id == id && !m.step.is_empty()));
            if model.is_none() && body.has_model() {
                unread.insert(c.footprint.name.as_str());
            }
            if model.is_some() && body.placement.is_some_and(|p| p.scaled()) {
                sized.insert(c.footprint.name.as_str());
            }
            // Only there to carry a model, which is not in the project.
            if model.is_none() && body.outline.len() < 3 && body.height == 0 {
                continue;
            }
            let (guid, checksum) = model.map(|m| {
                guids
                    .entry(m.id)
                    .or_insert_with(|| {
                        if let Some(there) = embedded(doc, m) {
                            return there;
                        }
                        *report.added.entry("Models".into()).or_default() += 1;
                        (embed_model(doc, m), "0".into())
                    })
                    .clone()
            }).unzip();
            let param = |k: &str| body.params.iter().find(|p| p.name == k).map(|p| p.value.clone());
            // A body needs an outline: one with only a model gets a 1 mm square at the model.
            let at = body.placement.map(|p| p.offset).unwrap_or_default();
            let outline: Vec<Point> = if body.outline.len() >= 3 {
                body.outline.clone()
            } else {
                [(-1, -1), (1, -1), (1, 1), (-1, 1)].iter().map(|&(x, y)| Point { x: at.x + x * 500_000, y: at.y + y * 500_000 }).collect()
            };
            let verts: Vec<OutlineVertex> = outline.iter().map(|&p| pl.apply(p)).map(|p| OutlineVertex { x: u(p.x), y: u(p.y), arc: None }).collect();
            let mp = if model.is_some() { body.model_place() } else { body.placement.unwrap_or_default() };
            let at = pl.apply(mp.offset);
            let angle = norm(if pl.mirror { pl.rotation + 180.0 - mp.angle } else { pl.rotation + mp.angle });
            let kind = param("MODEL.MODELTYPE").unwrap_or_else(|| (if guid.is_some() { "1" } else { "0" }).into());
            let f3 = |v: f64| format!("{v:.3}");
            let mut p: Vec<(String, String)> = vec![];
            let mut put = |k: &str, v: String| p.push((k.into(), v));
            put("V7_LAYER", v7);
            put("NAME", param("NAME").unwrap_or_else(|| " ".into()));
            put("KIND", "0".into());
            put("SUBPOLYINDEX", "-1".into());
            put("UNIONINDEX", "0".into());
            put("ARCRESOLUTION", "0.5mil".into());
            // The same in both streams: with TRUE in the second, Altium reads two bodies.
            put("ISSHAPEBASED", "FALSE".into());
            put("CAVITYHEIGHT", "0mil".into());
            put("STANDOFFHEIGHT", mil(body.standoff));
            put("OVERALLHEIGHT", mil(body.height));
            put("BODYPROJECTION", (if pl.mirror { "1" } else { "0" }).into());
            put("ARCRESOLUTION", "0.5mil".into());
            put("BODYCOLOR3D", param("BODYCOLOR3D").unwrap_or_else(|| "8421504".into()));
            put("BODYOPACITY3D", param("BODYOPACITY3D").unwrap_or_else(|| "1.000".into()));
            put("IDENTIFIER", param("IDENTIFIER").unwrap_or_default());
            put("TEXTURE", String::new());
            for k in ["TEXTURECENTERX", "TEXTURECENTERY", "TEXTURESIZEX", "TEXTURESIZEY"] {
                put(k, "0mil".into());
            }
            put("TEXTUREROTATION", "0.000".into());
            put("MODELID", guid.clone().unwrap_or_default());
            put("MODEL.CHECKSUM", checksum.unwrap_or_else(|| "0".into()));
            put("MODEL.EMBED", (if guid.is_some() { "TRUE" } else { "FALSE" }).into());
            put("MODEL.NAME", param("MODEL.NAME").or_else(|| model.map(|m| m.name.clone())).unwrap_or_default());
            put("MODEL.2D.X", build::mil(u(at.x)));
            put("MODEL.2D.Y", build::mil(u(at.y)));
            put("MODEL.2D.ROTATION", f3(angle));
            put("MODEL.3D.ROTX", f3(mp.rotation[0]));
            put("MODEL.3D.ROTY", f3(mp.rotation[1]));
            put("MODEL.3D.ROTZ", f3(mp.rotation[2]));
            put("MODEL.3D.DZ", mil(mp.dz));
            put("MODEL.SNAPCOUNT", "0".into());
            put("MODEL.MODELTYPE", kind.clone());
            match kind.as_str() {
                "1" => put("MODEL.MODELSOURCE", "Undefined".into()),
                "2" => {
                    put("MODEL.CYLINDER.RADIUS", param("MODEL.CYLINDER.RADIUS").unwrap_or_else(|| "0mil".into()));
                    put("MODEL.CYLINDER.HEIGHT", param("MODEL.CYLINDER.HEIGHT").unwrap_or_else(|| mil(body.height - body.standoff)));
                }
                _ => {
                    put("MODEL.EXTRUDED.MINZ", mil(body.standoff));
                    put("MODEL.EXTRUDED.MAXZ", mil(body.height));
                }
            }
            let props = PropRecord::from_pairs(&p);
            for shape in [false, true] {
                let rec = build::body(layer, ci as u16, &props, &verts, shape);
                if shape { doc.shape_bodies_mut() } else { doc.bodies_mut() }.push(rec);
            }
            *report.added.entry("ComponentBodies6".into()).or_default() += 1;
        }
    }
    if skipped > 0 {
        report.warnings.push(format!("{file}: {skipped} 3D bodies have no Altium layer or component and are not written"));
    }
    let names = |s: &BTreeSet<&str>| s.iter().copied().collect::<Vec<_>>().join(", ");
    if !unread.is_empty() {
        report.warnings.push(format!("{file}: 3D models of footprint(s) {} are not in the project file and are not written: set the folder their paths name, or attach the STEP files to the parts (part.model.set) and run Update PCB", names(&unread)));
    }
    if !sized.is_empty() {
        report.warnings.push(format!("{file}: 3D models of footprint(s) {} are scaled, which Altium cannot do, and are written at their own size: scale the STEP files themselves", names(&sized)));
    }
}

/// The id and checksum of model `m` when the file has it already.
fn embedded(doc: &PcbDoc, m: &coppercraft_model::Model) -> Option<(String, String)> {
    let k = doc.models().iter().enumerate().position(|(k, r)| r.name().as_deref() == Some(m.name.as_str()) && doc.model_step(k).as_deref() == Some(&m.step[..]))?;
    let r = &doc.models()[k];
    Some((r.id()?, r.0.get("CHECKSUM").unwrap_or_else(|| "0".into())))
}

/// Store `m`'s STEP data in the board's Models, and return its GUID.
fn embed_model(doc: &mut PcbDoc, m: &coppercraft_model::Model) -> String {
    let guid = model_guid(&m.step, m.id.0);
    let props = PropRecord::from_pairs(&[
        ("EMBED", "TRUE"),
        ("MODELSOURCE", "Undefined"),
        ("ID", guid.as_str()),
        ("ROTX", "0.000"),
        ("ROTY", "0.000"),
        ("ROTZ", "0.000"),
        ("DZ", "0"),
        ("CHECKSUM", "0"),
        ("NAME", m.name.as_str()),
    ]);
    build::add_model(doc, props, &m.step);
    guid
}

/// An Altium style GUID for a model, from its STEP data and id.
fn model_guid(step: &[u8], seed: u64) -> String {
    let fnv = |basis: u64| step.iter().fold(basis ^ seed, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let (a, b) = (fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
    format!("{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}", a >> 32, (a >> 16) & 0xFFFF, a & 0xFFFF, b >> 48, b & 0xFFFF_FFFF_FFFF)
}

/// A board cutout: a multi-layer region marked ISBOARDCUTOUT, written both ways Altium keeps
/// regions (Regions6 points, ShapeBasedRegions6 arcs). `part` is the component it belongs to.
pub(super) fn cutout(c: &[Edge], part: Option<u16>, doc: &mut PcbDoc) {
    if c.len() < 2 && !matches!(c.first(), Some(Edge::Arc { .. })) {
        return;
    }
    let verts = outline(c);
    for shape in [false, true] {
        let props = PropRecord::from_pairs(&[
            ("V7_LAYER", "MULTILAYER"),
            ("NAME", " "),
            ("LAYER", "MULTILAYER"),
            ("KEEPOUT", "FALSE"),
            ("ISBOARDCUTOUT", "TRUE"),
            ("KIND", "0"),
            ("SUBPOLYINDEX", "-1"),
            ("UNIONINDEX", "0"),
            ("ARCRESOLUTION", "0.5mil"),
            ("ISSHAPEBASED", "FALSE"),
            ("CAVITYHEIGHT", "0mil"),
        ]);
        let mut reg = build::region(74, &props, &verts, shape);
        if part.is_some() {
            reg.set_component(part);
        }
        if shape { doc.shape_regions_mut() } else { doc.regions_mut() }.push(reg);
    }
}

/// Classes6: Altium's superclasses (every net, component, pad, layer...) and the board's net
/// and component classes. The model has no layer classes of its own.
fn classes(b: &Board, doc: &mut PcbDoc, file: &str) {
    let supers = [
        ("All Nets", 0),
        ("All Components", 1),
        ("All From-Tos", 2),
        ("All Pads", 3),
        ("All Layers", 4),
        ("Component Layers", 4),
        ("Electrical Layers", 4),
        ("Signal Layers", 4),
        ("All Differential Pairs", 6),
        ("All Polygons", 7),
    ];
    for (name, kind) in supers {
        doc.classes_mut().push(super::classes::record(file, name, kind, true, &[]));
    }
    for c in &b.classes {
        doc.classes_mut().push(super::classes::record(file, &c.name, super::classes::NET, false, &c.nets));
    }
    for c in &b.component_classes {
        doc.classes_mut().push(super::classes::record(file, &c.name, super::classes::COMPONENT, false, &c.components));
    }
    for c in &b.pair_classes {
        doc.classes_mut().push(super::classes::record(file, &c.name, super::classes::PAIR, false, &c.pairs));
    }
    for c in &b.pad_classes {
        doc.classes_mut().push(super::classes::record(file, &c.name, super::classes::PAD, false, &c.pads));
    }
    for c in &b.polygon_classes {
        doc.classes_mut().push(super::classes::record(file, &c.name, super::classes::POLYGON, false, &c.polygons));
    }
}

/// The solder mask rule to add, after all others, where a pad or open via has no expansion of its
/// own and no rule gives it one: such a pad says in Altium's file that it follows the rules.
fn mask_rule(b: &Board) -> Option<Rule> {
    let rules = Expansions::of(b);
    let bare = |i: &Item, part: Option<&PcbComponent>| match &i.kind {
        PcbKind::Pad(p) => matches!(p.layer, Layer::Copper(_) | Layer::MultiLayer) && rules.of_item(i, part).mask.is_none(),
        PcbKind::Via(v) => !v.mask.open.is_none() && rules.of_item(i, part).mask.is_none(),
        _ => false,
    };
    let found = b.items.iter().any(|i| bare(i, None)) || b.components.iter().any(|c| c.footprint.items.iter().any(|i| bare(i, Some(c))));
    found.then(|| {
        let name = (0..).map(|n| if n == 0 { "SolderMaskDefault".to_string() } else { format!("SolderMaskDefault_{n}") }).find(|n| b.rules.iter().all(|r| r.name() != n)).unwrap_or_default();
        let last = b.rules.iter().filter(|r| r.kind() == RuleKind::SolderMaskExpansion).map(Rule::priority).max().unwrap_or(0);
        let mut r = Rule::new(RuleKind::SolderMaskExpansion, &name, last + 1);
        r.set("EXPANSION", format!("{}mm", to_mm(MASK_GROWTH)));
        r
    })
}

/// Rules6: every rule as its own ordered properties after its 2 byte kind. Kinds with no known
/// Altium number (signal integrity, ours) are left out and named in a warning. `rules` are those
/// of `b`, with any the planes need. Each kind is numbered from 1 and has its first rule last:
/// Altium threw away the priorities of two boards with one of 77 and 85 and numbered the rules
/// again from the end of the file, and so the same rule wins.
fn rules(b: &Board, rules: &[Rule], doc: &mut PcbDoc, file: &str, report: &mut Report) {
    let mut skipped = BTreeSet::new();
    let mut all = rules.to_vec();
    let mut unwritten: Vec<(String, String)> = all.iter().filter_map(|r| Some((r.name().into(), super::setup::stale_sizes(r, b)?))).collect();
    if let Some(r) = mask_rule(b) {
        report.warnings.push(format!("{file}: no rule of the board gives some pads or open vias their solder mask expansion, so the rule {} was added with the {} mm our Gerbers use", r.name(), to_mm(MASK_GROWTH)));
        all.push(r);
    }
    crate::impedance::to_altium(&mut all, &b.impedance);
    all.sort_by_key(Rule::priority);
    let mut last: BTreeMap<String, i64> = BTreeMap::new();
    for r in &mut all {
        let n = last.entry(r.kind().name().to_string()).or_default();
        *n += 1;
        r.set_priority(*n);
    }
    all.reverse();
    for (i, r) in all.iter().enumerate() {
        let Some(code) = r.kind().rules6_code() else {
            skipped.insert(r.kind().name().to_string());
            continue;
        };
        let mut r = r.clone();
        if r.unique_id().is_empty() {
            r.set_unique_id(&letters(&format!("{file}/rule/{i}/{}", r.name()), 0));
        }
        if super::setup::by_boundary(&r) {
            unwritten.push((r.name().into(), super::setup::BOUNDARY_LOST.into()));
        }
        r.remove(super::setup::BOUNDARY);
        doc.rules_mut().push(super::setup::rule_record(code, &r));
    }
    report.lost(file, "the design rules", unwritten);
    super::setup::waivers(b, file, report);
    super::setup::missing_nets(doc, b, &Board::default(), file, report);
    if !skipped.is_empty() {
        let kinds: Vec<String> = skipped.into_iter().collect();
        report.warnings.push(format!("{file}: rules of kind {} have no Altium rule number and are not written", kinds.join(", ")));
    }
}

// ---------------------------------------------------------------------------------------------
// SchDoc

/// The file name a picture goes under in a SchDoc's `Storage`.
pub(super) fn picture_name(hash: &str) -> String {
    format!("picture-{}.png", &hash[..hash.len().min(12)])
}

/// An image record placing the picture stored as `name`.
pub(super) fn picture_record(m: &coppercraft_model::sch::Image, name: &str) -> Record {
    let (lo, hi) = (Point { x: m.a.x.min(m.b.x), y: m.a.y.min(m.b.y) }, Point { x: m.a.x.max(m.b.x), y: m.a.y.max(m.b.y) });
    R::new(T::Image).s("OWNERPARTID", -1).s("LINEWIDTH", 1).at(lo).corner(hi).flag("BORDERON", m.border).flag("KEEPASPECT", m.keep_aspect).flag("EMBEDIMAGE", true).text("FILENAME", name).done()
}

/// One picture's block in the `Storage` stream: a flagged length, 0xD0, the file name, then the
/// zlib-compressed bytes behind their own length.
pub(super) fn storage_block(name: &str, png: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    let _ = z.write_all(png);
    let z = z.finish().unwrap_or_default();
    let mut body = vec![0xD0, name.len().min(255) as u8];
    body.extend_from_slice(&name.as_bytes()[..name.len().min(255)]);
    body.extend_from_slice(&(z.len() as u32).to_le_bytes());
    body.extend_from_slice(&z);
    let mut out = (body.len() as u32 | 1 << 24).to_le_bytes().to_vec();
    out.extend(body);
    out
}

/// A `Storage` stream with `blocks` added after those already in `existing`.
pub(super) fn storage_stream(existing: Option<&[u8]>, blocks: &[Vec<u8>]) -> coppercraft_altium::Result<Vec<u8>> {
    let existing = existing.unwrap_or_default();
    let (old_header, rest) = match existing.get(..4) {
        Some(n) => {
            let len = (u32::from_le_bytes([n[0], n[1], n[2], n[3]]) & 0x00FF_FFFF) as usize;
            (existing.get(4..4 + len).unwrap_or_default(), existing.get(4 + len..).unwrap_or_default())
        }
        None => (&[][..], &[][..]),
    };
    let weight = String::from_utf8_lossy(old_header).split("WEIGHT=").nth(1).and_then(|w| w.trim_end_matches('\0').split('|').next().and_then(|w| w.parse::<usize>().ok())).unwrap_or(0);
    let header = R(vec![("HEADER".into(), b"Icon storage".to_vec())]).s("WEIGHT", weight + blocks.len()).done();
    let mut out = coppercraft_altium::sch::RecordStream { records: vec![header], trailing: vec![] }.encode()?;
    out.extend_from_slice(rest);
    blocks.iter().for_each(|b| out.extend_from_slice(b));
    Ok(out)
}

/// One text record under construction.
struct R(Vec<(String, Vec<u8>)>);

impl R {
    fn new(t: T) -> R {
        R(vec![("RECORD".into(), t.to_i32().to_string().into_bytes())])
    }
    fn s(mut self, k: &str, v: impl ToString) -> R {
        self.0.push((k.into(), v.to_string().into_bytes()));
        self
    }
    /// A text value: as it is when plain ASCII, else with a `%UTF8%` twin as Altium writes it.
    fn text(mut self, k: &str, v: &str) -> R {
        let v = v.replace('|', "?");
        if v.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            return self.s(k, v);
        }
        self.0.push((format!("%UTF8%{k}"), v.as_bytes().to_vec()));
        let plain = coppercraft_altium::sch::encode_cp1252(&v.replace(char::is_control, "?")).0;
        self.0.push((k.into(), plain));
        self
    }
    fn int(self, k: &str, v: i64) -> R {
        if v != 0 { self.s(k, v) } else { self }
    }
    fn flag(self, k: &str, on: bool) -> R {
        if on { self.s(k, "T") } else { self }
    }
    /// A length or coordinate: whole 10 mil units, and the rest in `_FRAC`.
    fn c(self, k: &str, nm: i64) -> R {
        self.steps(k, e5(nm))
    }
    /// [`R::c`] of a length in 1/100000 mil, whole steps as from [`e5`].
    fn steps(self, k: &str, v: i64) -> R {
        let (units, frac) = (v.div_euclid(1_000_000), v.rem_euclid(1_000_000) / 10);
        let r = self.s(k, units);
        if frac != 0 { r.s(&format!("{k}_FRAC"), frac) } else { r }
    }
    fn at(self, p: Point) -> R {
        self.c("LOCATION.X", p.x).c("LOCATION.Y", p.y)
    }
    fn corner(self, p: Point) -> R {
        self.c("CORNER.X", p.x).c("CORNER.Y", p.y)
    }
    fn points(self, pts: &[Point]) -> R {
        let mut r = self.s("LOCATIONCOUNT", pts.len().min(PLAIN_POINTS));
        for (i, p) in pts.iter().enumerate() {
            if i == PLAIN_POINTS {
                r = r.s("EXTRALOCATIONCOUNT", pts.len() - i);
            }
            let [x, y] = point_names(i + 1);
            r = r.c(&x, p.x).c(&y, p.y);
        }
        r
    }
    fn owner(self, o: Option<(usize, u32)>) -> R {
        match o {
            Some((i, part)) => self.s("OWNERINDEX", i).s("OWNERPARTID", part),
            None => self,
        }
    }
    fn done(self) -> Record {
        Record::new_text(self.0)
    }
}

/// Altium line widths: smallest, small, medium, large (1, 10, 30, 50 mil).
fn line_width(nm: i64) -> i64 {
    let mil = nm as f64 / 25_400.0;
    [1.0, 10.0, 30.0, 50.0].iter().enumerate().min_by(|a, b| (a.1 - mil).abs().total_cmp(&(b.1 - mil).abs())).map_or(0, |(i, _)| i as i64)
}

fn quarter(a: f64) -> i64 {
    (norm(a) / 90.0).round() as i64 % 4
}

pub(super) fn justification(j: Justify) -> i64 {
    use Justify::*;
    [BottomLeft, BottomCentre, BottomRight, MiddleLeft, MiddleCentre, MiddleRight, TopLeft, TopCentre, TopRight].iter().position(|&x| x == j).unwrap_or(0) as i64
}

/// Justification of an anchor: (0, 0) bottom left ... (1, 1) top right.
fn anchor_justification((x, y): (f64, f64)) -> i64 {
    let k = |v: f64| (v * 2.0).round().clamp(0.0, 2.0) as i64;
    k(y) * 3 + k(x)
}

const BODY: i64 = 11_599_871;
const LINE: i64 = 128;
const BLUE: i64 = 8_388_608;

/// The symbol frame of a part into the sheet: the inverse of the importer's frame.
struct Frame(Placement);

impl Frame {
    fn p(&self, q: Point) -> Point {
        self.0.apply(q)
    }
    /// A direction that mirrors with the part (pins, arcs, parameters).
    fn angle(&self, a: f64) -> f64 {
        norm(if self.0.mirror { self.0.rotation + 180.0 - a } else { a + self.0.rotation })
    }
    /// Text turns with the part but is never mirrored.
    fn text_angle(&self, a: f64) -> f64 {
        norm(a + self.0.rotation)
    }
    fn swaps(&self) -> bool {
        (self.0.rotation.rem_euclid(180.0) - 90.0).abs() < 1.0
    }
}

const SHEET_FRAME: Frame = Frame(Placement { at: Point::ZERO, rotation: 0.0, mirror: false });

/// The first field of every sheet stream.
const HEADER: &[u8] = b"Protel for Windows - Schematic Capture Binary File Version 5.0";

/// How far an entry sits from the top (or left end) of its box, in 1/100000 mil. Altium leaves out
/// either field when it is 0.
fn from_top(r: R, down: i64) -> R {
    let (steps, rest) = super::ends::from_top(down);
    r.int("DISTANCEFROMTOP", steps).int("DISTANCEFROMTOP_FRAC1", rest)
}

/// The writer of one sheet: records in order and the font table they use.
struct W {
    recs: Vec<Record>,
    /// Size in points, name, bold, italic.
    fonts: Vec<(i64, String, bool, bool, bool)>,
    ids: BTreeSet<String>,
    skipped: BTreeMap<&'static str, usize>,
    links: Links,
    /// `Storage` blocks for the pictures written so far, and the file name each hash went under.
    pictures: Vec<Vec<u8>>,
    named: BTreeMap<String, String>,
    ends: Ends,
}

impl W {
    /// Font id (from 1) for text `size` nanometres high in the schematic default (Times New
    /// Roman): Altium sizes are points of 10 mil.
    fn font(&mut self, size: i64) -> i64 {
        self.font_in(size, &coppercraft_model::pcb::TextFont::Stroke, false)
    }
    /// `r` with its own FONTID, when `font` is not the default.
    fn label_font(&mut self, r: R, font: &coppercraft_model::sch::Font) -> R {
        if font.is_default() { r } else { r.s("FONTID", self.own_font(font)) }
    }
    /// The font id for a port's, sheet symbol's or the sheet's own font.
    fn own_font(&mut self, font: &coppercraft_model::sch::Font) -> i64 {
        self.font_in(font.height(), &font.face, false)
    }
    /// [`W::font`] in `font`: a bundled family under the name Altium knows it by.
    fn font_in(&mut self, size: i64, font: &coppercraft_model::pcb::TextFont, underline: bool) -> i64 {
        let pts = ((size as f64 / 254_000.0).round() as i64).max(1);
        let want = match font {
            coppercraft_model::pcb::TextFont::Stroke | coppercraft_model::pcb::TextFont::StrokeAltium => (pts, "Times New Roman".to_string(), false, false, underline),
            coppercraft_model::pcb::TextFont::TrueType { family, bold, italic } => (pts, super::sch::altium_family(family).to_string(), *bold, *italic, underline),
        };
        let i = self.fonts.iter().position(|f| *f == want).unwrap_or_else(|| {
            self.fonts.push(want);
            self.fonts.len() - 1
        });
        i as i64 + 1
    }
    fn push(&mut self, r: Record) -> usize {
        self.recs.push(r);
        self.recs.len() - 1
    }
    /// A Parameter Set directive (record 43) at `at` with its parameters as children, stacked
    /// below it.
    fn param_set(&mut self, at: Point, angle: f64, name: &str, params: &[Param], hidden: &[String], seed: &str) {
        let me = self.recs.len() - 1;
        let unique = self.unique("", seed);
        let font = self.font(coppercraft_model::sch_look::TEXT_H);
        self.push(R::new(T::WarningSign).s("OWNERPARTID", -1).s("COLOR", LINE).at(at).int("ORIENTATION", quarter(angle)).text("NAME", name).s("UNIQUEID", unique).done());
        for (k, p) in params.iter().enumerate() {
            let below = Point { x: at.x, y: at.y - 2_540_000 * (k as i64 + 1) };
            self.push(R::new(T::Parameter).s("OWNERINDEX", me).s("OWNERPARTID", -1).s("COLOR", LINE).s("FONTID", font).flag("ISHIDDEN", hidden.contains(&p.name)).at(below).text("NAME", &p.name).text("TEXT", &p.value).done());
        }
    }
    fn net_label(&mut self, l: &coppercraft_model::sch::Label, color: Option<u32>) -> R {
        let font = self.font_in(l.height(), &l.font, false);
        R::new(T::NetLabel).int("COLOR", ink(color, LINE)).s("FONTID", font).at(l.at).int("ORIENTATION", quarter(l.angle)).int("JUSTIFICATION", justification(l.justify)).text("TEXT", &l.text)
    }
    fn unique(&mut self, native: &str, seed: &str) -> String {
        let want = if native.is_empty() { letters(seed, 0) } else { altium_id(native) };
        let id = std::iter::once(want).chain((1..).map(|k| letters(seed, k))).find(|id| !self.ids.contains(id)).unwrap_or_default();
        self.ids.insert(id.clone());
        id
    }

    /// A graphic in frame `f`, owned by `owner` when it belongs to a part.
    fn shape(&mut self, s: &Shape, f: &Frame, owner: Option<(usize, u32)>) {
        let solid = |r: R, filled: bool, body: bool| match (filled, body) {
            (true, _) => r.flag("ISSOLID", true).s("AREACOLOR", LINE),
            (false, true) => r.flag("ISSOLID", true).s("AREACOLOR", BODY),
            (false, false) => r.s("AREACOLOR", BODY),
        };
        let boxed = |a: Point, b: Point| {
            let (a, b) = (f.p(a), f.p(b));
            (Point { x: a.x.min(b.x), y: a.y.min(b.y) }, Point { x: a.x.max(b.x), y: a.y.max(b.y) })
        };
        let r = match s {
            Shape::Line { a, b, width } => R::new(T::Line).owner(owner).at(f.p(*a)).corner(f.p(*b)).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE),
            Shape::Polyline { points, width } => R::new(T::Polyline).owner(owner).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE).points(&points.iter().map(|q| f.p(*q)).collect::<Vec<_>>()),
            Shape::Bezier { points, width } => R::new(T::Bezier).owner(owner).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE).points(&points.iter().map(|q| f.p(*q)).collect::<Vec<_>>()),
            Shape::Polygon { points, width, filled } => solid(R::new(T::Polygon).owner(owner).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE), *filled, false).points(&points.iter().map(|q| f.p(*q)).collect::<Vec<_>>()),
            Shape::Rect { a, b, width, filled } => {
                let (a, b) = boxed(*a, *b);
                solid(R::new(T::Rectangle).owner(owner).at(a).corner(b).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE), *filled, true)
            }
            Shape::RoundRect { a, b, radius, width, filled } => {
                let (a, b) = boxed(*a, *b);
                let rad = if f.swaps() { Point { x: radius.y, y: radius.x } } else { *radius };
                solid(R::new(T::RoundRect).owner(owner).at(a).corner(b).c("CORNERXRADIUS", rad.x).c("CORNERYRADIUS", rad.y).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE), *filled, true)
            }
            Shape::Arc { arc, width } => {
                let s = f.angle(arc.start);
                let w = if f.0.mirror { -arc.sweep } else { arc.sweep };
                let (sa, ea) = if w >= 0.0 { (s, s + w) } else { (s + w, s) };
                let (sa, ea) = (norm(sa), norm(sa) + (ea - sa));
                let ang = |v: f64| format!("{:.3}", v);
                R::new(T::Arc).owner(owner).at(f.p(arc.centre)).c("RADIUS", arc.radius).s("STARTANGLE", ang(sa)).s("ENDANGLE", ang(ea)).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE)
            }
            Shape::Ellipse { centre, radius, width, filled } => {
                let rad = if f.swaps() { Point { x: radius.y, y: radius.x } } else { *radius };
                solid(R::new(T::Ellipse).owner(owner).at(f.p(*centre)).c("RADIUS", rad.x).c("SECONDARYRADIUS", rad.y).int("LINEWIDTH", line_width(*width)).s("COLOR", LINE), *filled, false)
            }
            Shape::Text(t) => {
                let font = self.font_in(t.size, &t.font, false);
                R::new(T::Label).owner(owner).at(f.p(t.at)).int("ORIENTATION", quarter(f.text_angle(t.angle))).int("JUSTIFICATION", justification(t.justify)).s("FONTID", font).s("COLOR", LINE).text("TEXT", &t.text)
            }
        };
        self.push(r.done());
    }

    fn component(&mut self, id: coppercraft_model::Id, c: &Component, room: &LabelRoom, seed: &str) {
        let pl = Placement { at: c.placement.at, rotation: quarter(c.placement.rotation) as f64 * 90.0, mirror: c.placement.mirror };
        let f = Frame(pl);
        // Each unit of a part has an id of its own, as in Altium.
        let uid = if c.unique_id.is_empty() { self.unique("", seed) } else { altium_id(&c.unique_id) };
        self.links.items.insert(id, (uid.clone(), c.lib_ref.clone()));
        let me = self.recs.len() - 1; // OWNERINDEX counts objects after the header record
        let r = R::new(T::Component)
            .text("LIBREFERENCE", &c.lib_ref)
            .text("COMPONENTDESCRIPTION", &c.description)
            .s("PARTCOUNT", c.part_count.max(1) + 1)
            .s("DISPLAYMODECOUNT", 1)
            .int("ORIENTATION", quarter(pl.rotation))
            .flag("ISMIRRORED", pl.mirror)
            .s("CURRENTPARTID", c.part.max(1))
            .s("OWNERPARTID", -1)
            .at(pl.at)
            .s("COLOR", LINE)
            .s("AREACOLOR", BODY)
            .text("DESIGNITEMID", c.design_item_id());
        let r = match crate::part_type::field(c.attrs.kind) {
            Ok(Some((k, n))) => r.s(k, n),
            _ => r,
        };
        let r = r.s("UNIQUEID", uid);
        self.push(r.done());
        self.unit(me, &c.symbol, c.part.max(1), c.part_count > 1, &f);
        for (u, symbol) in self.links.other_units(c) {
            self.unit(me, &symbol, u, true, &f);
        }
        // Designator and parameters: exactly the shown ones visible, as the importer reads them;
        // with no list, Coppercraft's automatic places (designator above, comment below). The
        // comment drawn there is the Comment parameter, else the Value.
        let (auto_d, auto_k) = room.labels(c);
        let drawn = if coppercraft_model::param(&c.params, "Comment").is_some() { "Comment" } else { "Value" };
        let shown = |name: &str| c.shown.as_ref().and_then(|l| l.iter().find(|t| t.name.eq_ignore_ascii_case(name)));
        // Text placed or sized by hand is written as it draws, not as it was imported.
        let by_hand = |name: &str| {
            use coppercraft_model::part_text::{self, COMMENT_TEXT, DESIGNATOR_TEXT};
            let key = match () {
                _ if name.eq_ignore_ascii_case("Designator") => DESIGNATOR_TEXT,
                _ if name.eq_ignore_ascii_case(drawn) || name.eq_ignore_ascii_case("Comment") => COMMENT_TEXT,
                _ => return false,
            };
            let t = part_text::get(c, key);
            t.at.is_some() || t.auto || t.size > 0
        };
        let place = |w: &mut W, r: R, name: &str| -> R {
            if let Some(t) = shown(name).filter(|_| !by_hand(name)) {
                let font = w.font(t.size);
                return r.at(f.p(t.at)).int("ORIENTATION", quarter(f.angle(t.angle))).int("JUSTIFICATION", justification(t.justify)).s("FONTID", font).flag("SHOWNAME", t.show_name);
            }
            let auto = match () {
                _ if c.shown.is_some() && !by_hand(name) => None,
                _ if name.eq_ignore_ascii_case("Designator") => Some(&auto_d),
                _ if name.eq_ignore_ascii_case(drawn) => auto_k.as_ref(),
                _ => None,
            };
            match auto {
                Some(l) => {
                    let font = w.font(l.size);
                    r.at(l.at).int("ORIENTATION", quarter(l.angle)).int("JUSTIFICATION", anchor_justification(l.anchor)).s("FONTID", font)
                }
                None => r.at(pl.at).flag("ISHIDDEN", true),
            }
        };
        for key in [coppercraft_model::part_text::DESIGNATOR_TEXT, coppercraft_model::part_text::COMMENT_TEXT] {
            if !coppercraft_model::part_text::get(c, key).font.is_default() {
                *self.skipped.entry("fonts chosen for part texts").or_default() += 1;
            }
        }
        let d = R::new(T::Designator).s("OWNERINDEX", me).s("OWNERPARTID", -1).s("NAME", "Designator").s("COLOR", BLUE).s("READONLYSTATE", 1).text("TEXT", &c.designator);
        let d = place(self, d, "Designator").done();
        self.push(d);
        // Names starting with `_` are our own notes on the part.
        for p in c.params.iter().filter(|p| !p.name.starts_with('_')) {
            let r = R::new(T::Parameter).s("OWNERINDEX", me).s("OWNERPARTID", -1).s("COLOR", BLUE).text("NAME", &p.name).text("TEXT", &p.value);
            let r = place(self, r, &p.name).done();
            self.push(r);
        }
        if !c.footprints.is_empty() {
            let list = self.push(R::new(T::ImplementationList).s("OWNERINDEX", me).done()) - 1;
            for (k, fp) in c.footprints.iter().enumerate() {
                let r = R::new(T::Implementation).s("OWNERINDEX", list).text("MODELNAME", fp).s("MODELTYPE", "PCBLIB").s("DATAFILECOUNT", 1).text("MODELDATAFILEENTITY0", fp).s("MODELDATAFILEKIND0", "PCBLib").flag("ISCURRENT", k == 0);
                self.push(r.done());
            }
        }
    }
}

/// An object's own colour as Altium numbers it, else `usual`.
fn ink(own: Option<u32>, usual: impl Into<i64>) -> i64 {
    own.map_or(usual.into(), |c| i64::from(crate::sch::rgb(c.into())))
}

const IO: [PortIo; 4] = [PortIo::Unspecified, PortIo::Output, PortIo::Input, PortIo::Bidirectional];

fn io_type(io: PortIo) -> i64 {
    IO.iter().position(|&x| x == io).unwrap_or(0) as i64
}

fn sheet_doc(sheet: &Sheet, images: &BTreeMap<String, Vec<u8>>, file: &str, renamed: &BTreeMap<String, String>, links: &mut Links, report: &mut Report) -> coppercraft_altium::Result<Vec<u8>> {
    let mut w = W { recs: vec![], fonts: vec![], ids: std::mem::take(&mut links.ids), skipped: BTreeMap::new(), links: std::mem::take(links), pictures: vec![], named: BTreeMap::new(), ends: Ends::new(sheet) };
    // Font 1 is the system font, which pins and everything without a font of its own use.
    w.font(sheet.system_font.height());
    // The header record, then the sheet record (object 0), filled in once the fonts are known.
    w.push(R(vec![]).done());
    w.push(R::new(T::Sheet).done());
    let room = LabelRoom::new(sheet);
    for (n, it) in sheet.items.iter().enumerate() {
        let seed = format!("{file}/{n}");
        let r = match &it.kind {
            Kind::Component(c) => {
                w.component(it.id, c, &room, &seed);
                continue;
            }
            Kind::Shape(s) => {
                w.shape(s, &SHEET_FRAME, None);
                continue;
            }
            Kind::Text(t) => {
                w.shape(&Shape::Text(t.clone()), &SHEET_FRAME, None);
                continue;
            }
            Kind::TextFrame(f) => {
                let font = w.font_in(f.size, &f.font, f.style.underline);
                let r = R::new(if f.note { T::Note } else { T::TextFrame }).s("OWNERPARTID", -1).at(f.a).corner(f.b).s("FONTID", font).s("COLOR", colour(f.style.border_color, LINE)).s("AREACOLOR", colour(f.style.fill_color, if f.note { 0x00A8_F5FF } else { BODY })).flag("COLLAPSED", f.is_collapsed()).flag("SHOWBORDER", f.border).flag("ISSOLID", f.fill).flag("WORDWRAP", !f.style.no_wrap).flag("CLIPTORECT", true).int("ALIGNMENT", crate::sch::align_code(f.style.align)).text("TEXT", &f.text.replace("\r\n", "\n").replace('\n', "~1"));
                let r = match f.color {
                    Some(c) => r.int("TEXTCOLOR", i64::from(crate::sch::rgb(c.into()))),
                    None => r,
                };
                if f.note { r.text("AUTHOR", &f.author) } else { r }
            }
            Kind::Wire { points, style } => {
                let (width, color) = crate::sch::line_fields(style, crate::sch::WIRE_WIDTH);
                R::new(T::Wire).s("LINEWIDTH", width).s("COLOR", color).points(points)
            }
            Kind::Bus { points, style } => {
                let (width, color) = crate::sch::line_fields(style, crate::sch::BUS_WIDTH);
                R::new(T::Bus).s("LINEWIDTH", width).s("COLOR", color).points(points)
            }
            Kind::BusEntry { a, b } => R::new(T::BusEntry).s("LINEWIDTH", 1).s("COLOR", BLUE).at(*a).corner(*b),
            Kind::Junction { at } => R::new(T::Junction).s("COLOR", BLUE).at(*at),
            Kind::NoErc { at, violation: None } => R::new(T::NoErc).s("COLOR", LINE).at(*at),
            Kind::NetLabel(l) => w.net_label(l, it.style.color),
            Kind::PowerPort(p) => {
                let style = PowerStyle::ALL.iter().position(|&s| s == p.style).unwrap_or(2);
                let r = w.label_font(R::new(T::PowerPort), &p.font);
                r.int("COLOR", ink(it.style.color, LINE)).int("STYLE", style as i64).at(p.at).int("ORIENTATION", quarter(p.angle)).s("SHOWNETNAME", if p.show_net { "T" } else { "F" }).text("TEXT", &p.net)
            }
            Kind::Port(p) => {
                let r = w.label_font(R::new(T::Port), &p.font)
                .int("STYLE", p.style_code())
                .int("IOTYPE", io_type(p.io))
                .int("ALIGNMENT", p.align.code())
                .steps("WIDTH", w.ends.width(p))
                .c("HEIGHT", p.height)
                .int("AREACOLOR", ink(it.style.fill, super::PORT_FILL))
                .int("COLOR", ink(it.style.color, LINE))
                .int("TEXTCOLOR", ink(p.text_color, LINE))
                .at(p.at)
                .text("NAME", &p.name);
                harness::typed(r, w.links.carried.get(&(n, 0)))
            }
            Kind::SheetSymbol(s) => {
                let me = w.recs.len() - 1;
                let unique = w.unique("", &seed);
                w.links.items.insert(it.id, (unique.clone(), String::new()));
                let places: Vec<(Side, i64)> = s.entries.iter().map(|e| (e.side, e.offset)).collect();
                let (size, down) = w.ends.edges(s.at, s.size, &places);
                w.push(R::new(T::SheetSymbol).s("OWNERPARTID", -1).at(s.at).steps("XSIZE", size.0).steps("YSIZE", size.1).s("COLOR", LINE).s("AREACOLOR", BODY).flag("ISSOLID", true).s("UNIQUEID", unique).done());
                let (font, file_font) = (w.own_font(&s.name_font), w.own_font(&s.file_font));
                let below = Point { x: s.at.x, y: s.at.y - s.size.y - 1_270_000 };
                w.push(R::new(T::SheetName).s("OWNERINDEX", me).s("COLOR", LINE).s("FONTID", font).at(Point { x: s.at.x, y: s.at.y + 500_000 }).text("TEXT", &s.name).done());
                let child = written_as(renamed, &s.file);
                w.push(R::new(T::FileName).s("OWNERINDEX", me).s("COLOR", LINE).s("FONTID", file_font).at(below).text("TEXT", &child).done());
                for (k, (e, down)) in s.entries.iter().zip(down).enumerate() {
                    let side = [Side::Left, Side::Right, Side::Top, Side::Bottom].iter().position(|&x| x == e.side).unwrap_or(0);
                    let r = from_top(R::new(T::SheetEntry).s("OWNERINDEX", me).s("OWNERPARTID", -1).int("SIDE", side as i64), down).int("IOTYPE", io_type(e.io)).s("STYLE", 3).s("COLOR", LINE).s("AREACOLOR", BODY).s("TEXTCOLOR", LINE).text("NAME", &e.name);
                    let r = if e.font.is_default() { r } else { r.s("TEXTFONTID", w.own_font(&e.font)) };
                    w.push(harness::typed(r, w.links.carried.get(&(n, k))).done());
                }
                continue;
            }
            Kind::CompileMask { a, b } => {
                w.push(mask_record(*a, *b));
                continue;
            }
            // A blanket is a dashed polygon; its parameters ride on a Parameter Set directive
            // touching its first corner, as Altium attaches them.
            Kind::Blanket(b) => {
                w.push(R::new(T::Blanket).s("OWNERPARTID", -1).s("LINEWIDTH", 1).s("LINESTYLE", 1).s("COLOR", LINE).s("AREACOLOR", BODY).flag("ISSOLID", true).flag("TRANSPARENT", true).points(&b.points).done());
                if b.tag.is_some() || !b.name.is_empty() || !b.params.is_empty() {
                    let (at, angle) = b.tag.unwrap_or((b.points.first().copied().unwrap_or_default(), 0.0));
                    w.param_set(at, angle, &b.name, &b.params, &b.hidden, &seed);
                }
                continue;
            }
            Kind::ParameterSet(p) => {
                w.param_set(p.at, p.angle, &p.name, &p.params, &p.hidden, &seed);
                continue;
            }
            Kind::Image(m) => {
                let Some(png) = images.get(&m.hash) else {
                    *w.skipped.entry("pictures missing from the project").or_default() += 1;
                    continue;
                };
                let name = picture_name(&m.hash);
                if w.named.insert(m.hash.clone(), name.clone()).is_none() {
                    w.pictures.push(storage_block(&name, png));
                }
                w.push(picture_record(m, &name));
                continue;
            }
            // Written to a stream of their own below; a name becomes a net label on the harness.
            Kind::HarnessConnector(_) => continue,
            Kind::SignalHarness { points, name } => {
                let Some(l) = harness::label(points, name) else { continue };
                w.net_label(&l, None)
            }
            other => {
                *w.skipped.entry(kind_name(other)).or_default() += 1;
                continue;
            }
        };
        w.push(r.done());
    }
    for p in &sheet.params {
        w.push(R::new(T::Parameter).s("OWNERINDEX", 0).s("COLOR", LINE).flag("ISHIDDEN", true).text("NAME", &p.name).text("TEXT", &p.value).done());
    }
    for (what, n) in std::mem::take(&mut w.skipped) {
        report.warnings.push(format!("{file}: {n} {what} not written (Altium files from scratch do not carry these yet)"));
    }
    // The sheet record: a custom sheet of the drawing's size and the font table.
    let system = if sheet.system_font.is_default() { 1 } else { w.own_font(&sheet.system_font) };
    let mut sh = R::new(T::Sheet).s("FONTIDCOUNT", w.fonts.len());
    for (i, (pts, name, bold, italic, underline)) in w.fonts.iter().enumerate() {
        sh = sh.s(&format!("SIZE{}", i + 1), pts).s(&format!("FONTNAME{}", i + 1), name);
        for (k, on) in [("BOLD", bold), ("ITALIC", italic), ("UNDERLINE", underline)] {
            if *on {
                sh = sh.s(&format!("{k}{}", i + 1), "T");
            }
        }
    }
    let size = if sheet.size.x > 0 && sheet.size.y > 0 { sheet.size } else { Point { x: 279_400_000, y: 215_900_000 } };
    sh = sh
        .s("USEMBCS", "T")
        .s("ISBOC", "T")
        .s("HOTSPOTGRIDON", "T")
        .s("HOTSPOTGRIDSIZE", 4)
        .s("SYSTEMFONT", system)
        .flag("BORDERON", settings::border(sheet))
        .flag("TITLEBLOCKON", settings::title_block(&sheet.template))
        .s("SHEETNUMBERSPACESIZE", 4)
        .int("AREACOLOR", ink(sheet.frame.sheet_color, crate::sch::PAPER_COLOR))
        .s("SNAPGRIDON", "T")
        .s("SNAPGRIDSIZE", 10)
        .s("VISIBLEGRIDON", "T")
        .s("VISIBLEGRIDSIZE", 10)
        .flag("USECUSTOMSHEET", true)
        .c("CUSTOMX", size.x)
        .c("CUSTOMY", size.y)
        .s("CUSTOMXZONES", settings::zones(sheet.frame.x_zones, settings::ZONES.0))
        .s("CUSTOMYZONES", settings::zones(sheet.frame.y_zones, settings::ZONES.1))
        .s("CUSTOMMARGINWIDTH", settings::margin(sheet))
        .s("DISPLAY_UNIT", sheet.display_unit.unwrap_or_else(|| display_unit(&w.recs)));
    w.recs[1] = sh.done();
    w.recs[0] = R(vec![("HEADER".into(), HEADER.to_vec())]).s("WEIGHT", w.recs.len() - 1).done();
    let extra = harness::stream(&mut w, sheet, file);
    w.links.ids = w.ids;
    *links = w.links;
    let header = coppercraft_altium::sch::RecordStream { records: w.recs, trailing: vec![] };
    let storage = storage_stream(None, &w.pictures)?;
    let mut c = coppercraft_altium::ole::Compound::default();
    c.streams.push(coppercraft_altium::ole::Stream { path: "/FileHeader".into(), data: header.encode()? });
    c.streams.push(coppercraft_altium::ole::Stream { path: "/Storage".into(), data: storage });
    if let Some(extra) = extra {
        c.streams.push(coppercraft_altium::ole::Stream { path: "/Additional".into(), data: extra.encode()? });
    }
    c.to_bytes()
}

/// The unit for a sheet that has none of its own: mm (1) when something that connects is off the
/// 5 mil grid, else Altium's default (4). With the default, Altium leaves a wire that ends a few
/// nanometres from its pin unconnected, as they do on a sheet drawn in mm.
fn display_unit(recs: &[Record]) -> u8 {
    let connects = |r: &&Record| matches!(r.kind(), Some(T::Wire | T::Bus | T::BusEntry | T::Junction | T::Pin | T::PowerPort | T::NetLabel | T::Port | T::SheetSymbol));
    let off = |r: &Record| r.fields().iter().any(|(k, v)| k.ends_with("_FRAC") && v != b"50000");
    if recs.iter().filter(connects).any(off) { 1 } else { 4 }
}

/// A compile mask's record, with the fields AltiumSharp names for it.
pub(super) fn mask_record(a: Point, b: Point) -> Record {
    R::new(T::CompileMask).s("OWNERPARTID", -1).at(a).corner(b).s("COLOR", LINE).s("AREACOLOR", BODY).done()
}

pub(super) mod added;
pub(super) mod alternates;
mod compile;
mod fit;
mod harness;
mod libs;
mod links;
use links::Links;
pub use libs::{Models, export_library, render_library};

fn kind_name(k: &Kind) -> &'static str {
    match k {
        Kind::NoErc { violation: Some(_), .. } => "specific ERC waivers",
        _ => "objects of other kinds",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::geom::pt;
    use coppercraft_model::sch::{Item, Label, Pin, Port, PortAlign, PortStyle, PowerPort, Symbol};

    fn part() -> Component {
        Component {
            designator: "R1".into(),
            part: 1,
            part_count: 1,
            placement: Placement { at: pt(25_400_000, 25_400_000), rotation: 90.0, mirror: false },
            symbol: Symbol {
                pins: vec![
                    Pin { number: "1".into(), name: "A".into(), at: pt(-2_540_000, 0), length: 2_540_000, angle: 180.0, electrical: PinType::Passive, hidden: false, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None },
                    Pin { number: "2".into(), name: "B".into(), at: pt(2_540_000, 0), length: 2_540_000, angle: 0.0, electrical: PinType::Passive, hidden: false, hide_number: false, hide_name: false, part: 0, number_size: 0, name_size: 0, hidden_net: None, no_connect: false, own_name: None },
                ],
                shapes: vec![Shape::Rect { a: pt(-2_540_000, -1_016_000), b: pt(2_540_000, 1_016_000), width: 254_000, filled: false }],
                ..Default::default()
            },
            lib_ref: "Resistor".into(),
            description: "Résistance".into(),
            params: vec![coppercraft_model::Param { name: "Comment".into(), value: "10k".into() }],
            footprints: vec!["R0603".into()],
            unique_id: "ABCDEFGH".into(),
            shown: None, attrs: Default::default(),
        }
    }

    /// A 2x1 pixel 24 bit BMP.
    fn bmp() -> Vec<u8> {
        let mut b = b"BM".to_vec();
        b.extend(62u32.to_le_bytes());
        b.extend([0; 4]);
        b.extend(54u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(2i32.to_le_bytes());
        b.extend(1i32.to_le_bytes());
        b.extend([1, 0, 24, 0]);
        b.extend([0; 24]);
        b.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn pictures_go_through_storage_and_back() {
        let png = crate::pictures::to_png(&bmp()).expect("a BMP converts to PNG");
        assert!(png.starts_with(b"\x89PNG"));
        let mut p = Project::new("scratch");
        let hash = p.add_image(png);
        let m = coppercraft_model::sch::Image { a: pt(0, 0), b: pt(20_320_000, 10_160_000), hash: hash.clone(), keep_aspect: true, border: false };
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: vec![Item { id: Default::default(), origin: None, style: Default::default(), kind: Kind::Image(m.clone()) }.into()], ..Default::default() };
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &p.images, "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let mut q = Project::new("back");
        let back = crate::sch::sheet(&mut q, &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.items[0].kind, Kind::Image(m), "the same picture, in the same place");
        assert_eq!(q.images.len(), 1);
        // An Altium file keeps its pictures as BMP: those import as PNG too.
        let stream = storage_stream(None, &[storage_block("logo.bmp", &bmp())]).unwrap();
        let found = crate::pictures::storage(&stream);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].0.as_str(), found[0].1.as_slice()), ("logo.bmp", bmp().as_slice()));
        assert!(crate::pictures::find(&found, "C:\\art\\LOGO.BMP").is_some(), "a record may name the file with its folder");
    }

    #[test]
    fn a_picture_owned_by_the_sheet_template_is_imported() {
        let mut p = Project::new("scratch");
        let hash = p.add_image(crate::pictures::to_png(&bmp()).unwrap());
        let m = coppercraft_model::sch::Image { a: pt(0, 0), b: pt(20_320_000, 10_160_000), hash, keep_aspect: true, border: false };
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: vec![Item { id: Default::default(), origin: None, style: Default::default(), kind: Kind::Image(m) }.into()], ..Default::default() };
        let bytes = sheet_doc(&sheet, &p.images, "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        // The title block logo of an Altium sheet is a picture that a template record owns.
        let picture = doc.objects().iter().position(|r| r.kind() == Some(coppercraft_altium::sch::RecordType::Image)).expect("the picture record");
        doc.header.records.push(coppercraft_altium::sch::Record::new_text(vec![("RECORD".into(), b"39".to_vec()), ("FILENAME".into(), b"A3.SchDot".to_vec())]));
        let template = doc.objects().len() - 1;
        doc.objects_mut()[picture].set("OWNERINDEX", template.to_string());
        let mut q = Project::new("back");
        let back = crate::sch::sheet(&mut q, &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!(back.items.len(), 1, "the logo is imported once");
        assert!(matches!(back.items[0].kind, Kind::Image(_)));
        assert_eq!(q.images.len(), 1);
    }

    #[test]
    fn notes_frames_and_hidden_directive_parameters_survive_a_fresh_export() {
        use coppercraft_model::sch::{ParameterSet, TextFrame};
        let frame = |note: bool| TextFrame { a: pt(0, 20_320_000), b: pt(30_480_000, 0), text: "Line one\nLine two".into(), size: 2_032_000, border: !note, fill: false, note, author: if note { "TH".into() } else { String::new() }, font: Default::default(), color: None, style: Default::default() };
        let set = ParameterSet { at: pt(50_800_000, 0), angle: 0.0, name: "Net".into(), params: vec![Param { name: "A".into(), value: "1".into() }, Param { name: "B".into(), value: "2".into() }], hidden: vec!["B".into()], ..Default::default() };
        let kinds = [Kind::TextFrame(frame(false)), Kind::TextFrame(frame(true)), Kind::ParameterSet(set.clone())];
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: kinds.iter().cloned().map(|kind| Item { id: Default::default(), origin: None, style: Default::default(), kind }.into()).collect(), ..Default::default() };
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let back = crate::sch::sheet(&mut Project::new("back"), &doc, "Main.SchDoc", &mut vec![]);
        let got: Vec<&Kind> = back.items.iter().map(|i| &i.kind).collect();
        assert_eq!(got.len(), 3);
        for (want, got) in kinds.iter().zip(got) {
            match (want, got) {
                (Kind::TextFrame(w), Kind::TextFrame(g)) => assert_eq!((&w.text, w.a, w.b, w.note, &w.author, w.border), (&g.text, g.a, g.b, g.note, &g.author, g.border)),
                _ => assert_eq!(want, got),
            }
        }
    }

    #[test]
    fn internal_parameters_stay_out_of_a_new_sheet() {
        let mut c = part();
        c.params.push(Param { name: "_FootprintName".into(), value: "R0402".into() });
        c.params.push(Param { name: "Tolerance".into(), value: "1%".into() });
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: vec![Item { id: Default::default(), origin: None, style: Default::default(), kind: Kind::Component(c) }.into()], ..Default::default() };
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let names: Vec<_> = doc.objects().iter().filter(|r| r.kind() == Some(T::Parameter)).filter_map(|r| r.get_str("NAME")).collect();
        assert!(names.iter().any(|n| *n == "Comment") && names.iter().any(|n| *n == "Tolerance"), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with('_')), "{names:?}");
    }

    #[test]
    fn a_value_drawn_on_the_sheet_stays_drawn() {
        // A part placed in CopperCraft has a Value and no Comment; its sheet shows the value.
        let mut c = part();
        c.params = vec![coppercraft_model::Param { name: "Value".into(), value: "5.1k".into() }];
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: vec![Item { id: Default::default(), origin: None, style: Default::default(), kind: Kind::Component(c) }.into()], ..Default::default() };
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let back = crate::sch::sheet(&mut Project::new("scratch"), &doc, "Main.SchDoc", &mut vec![]);
        let Kind::Component(c) = &back.items[0].kind else { panic!("no part") };
        let shown: Vec<&str> = c.shown.as_ref().unwrap().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(shown, ["Designator", "Value"]);
        // No parameter is invented to do it.
        assert_eq!(c.params.len(), 1);
    }

    #[test]
    fn a_sheet_from_scratch_reads_back() {
        let mut p = Project::new("scratch");
        let items = vec![
            Kind::Component(part()),
            Kind::Wire { points: vec![pt(0, 0), pt(25_400_000, 0), pt(25_400_000, 12_700_000)], style: Default::default() },
            Kind::NetLabel(Label { at: pt(5_080_000, 0), text: "VIN".into(), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() }),
            Kind::PowerPort(PowerPort { at: pt(0, 0), net: "GND".into(), style: PowerStyle::PowerGround, angle: 270.0, show_net: true, label: Point::ZERO, ..Default::default() }),
            Kind::Junction { at: pt(25_400_000, 0) },
        ];
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: items.into_iter().map(|kind| Item { id: Default::default(), origin: None, style: Default::default(), kind }.into()).collect(), ..Default::default() };
        p.sheets.push(sheet.clone().into());
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let kinds: Vec<&Kind> = back.items.iter().map(|i| &i.kind).collect();
        assert_eq!(kinds.len(), 5);
        let Kind::Component(c) = kinds[0] else { panic!("no part") };
        let want = part();
        assert_eq!((c.designator.as_str(), c.lib_ref.as_str(), c.description.as_str(), c.unique_id.as_str()), ("R1", "Resistor", "Résistance", "ABCDEFGH"));
        assert_eq!(c.placement, want.placement);
        assert_eq!(c.footprints, want.footprints);
        // Pins come back where they were, as the same connection points.
        for (a, b) in c.symbol.pins.iter().zip(&want.symbol.pins) {
            assert_eq!((a.number.as_str(), a.at, a.length, a.angle), (b.number.as_str(), b.at, b.length, b.angle));
        }
        assert!(matches!(c.symbol.shapes[..], [Shape::Rect { filled: false, .. }]));
        let shown: Vec<&str> = c.shown.as_ref().unwrap().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(shown, ["Designator", "Comment"]);
        assert_eq!(kinds[1], &Kind::Wire { points: vec![pt(0, 0), pt(25_400_000, 0), pt(25_400_000, 12_700_000)], style: Default::default() });
        assert!(matches!(kinds[2], Kind::NetLabel(l) if l.text == "VIN" && l.at == pt(5_080_000, 0)));
        assert!(matches!(kinds[3], Kind::PowerPort(pp) if pp.net == "GND" && pp.style == PowerStyle::PowerGround && pp.angle == 270.0));
        assert_eq!(back.size, sheet.size);
    }

    fn one_sheet(kinds: Vec<Kind>) -> Sheet {
        Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: kinds.into_iter().map(|kind| Item { id: Default::default(), origin: None, style: Default::default(), kind }.into()).collect(), ..Default::default() }
    }

    #[test]
    fn wire_and_bus_width_and_colour_survive_a_round_trip_with_one_default_each() {
        use coppercraft_model::sch::{LineStyle, LineWidth};
        let line = vec![pt(0, 0), pt(25_400_000, 0)];
        let red = LineStyle { width: Some(LineWidth::Large), color: Some(0xFF0000) };
        let sheet = one_sheet(vec![
            Kind::Wire { points: line.clone(), style: red.clone() },
            // A Large bus is the bus default, which the model stores as no width at all.
            Kind::Bus { points: line.clone(), style: LineStyle { width: Some(LineWidth::Medium), ..red.clone() } },
            Kind::Wire { points: line.clone(), style: Default::default() },
            Kind::Bus { points: line.clone(), style: Default::default() },
        ]);
        let mut p = Project::new("scratch");
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let kinds: Vec<&Kind> = back.items.iter().map(|i| &i.kind).collect();
        assert_eq!(kinds, sheet.items.iter().map(|i| &i.kind).collect::<Vec<_>>());
    }

    #[test]
    fn an_untouched_part_writes_back_and_only_a_changed_type_or_lock_is_refused() {
        use coppercraft_model::geom::Placement;
        let sheet = one_sheet(vec![Kind::Component(part())]);
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let n = doc.objects().len();
        let kids: Vec<Vec<usize>> = (0..n).map(|i| doc.children(i).collect()).collect();
        let at = (0..n).find(|&i| doc.objects()[i].kind() == Some(coppercraft_altium::sch::RecordType::Component)).unwrap();
        let was = part();
        // Moved, attributes as imported: written.
        let mut moved = part();
        moved.placement = Placement { at: moved.placement.at + pt(2_540_000, 0), ..moved.placement };
        assert_eq!(super::super::sch::component(&mut doc, &kids, at, &was, &moved, &Ends::default()), (vec![], true));
        // Lock changed by the user: refused, naming what could not be written.
        let mut locked = part();
        locked.attrs.locked = true;
        let (left, there) = super::super::sch::component(&mut doc, &kids, at, &was, &locked, &Ends::default());
        assert!(there && left.len() == 1 && left[0].contains("lock"), "{left:?}");
    }

    #[test]
    fn label_colours_and_the_paper_are_written() {
        let label = |k: Kind, color, fill| coppercraft_model::sch::Item { style: coppercraft_model::sch::Style { color, fill, ..Default::default() }, id: Default::default(), origin: None, kind: k };
        let mut sheet = one_sheet(vec![]);
        let port = coppercraft_model::sch::Port { name: "TX".into(), text_color: Some(0x0000FF), ..Default::default() };
        sheet.items = [
            label(Kind::NetLabel(serde_json::from_value(serde_json::json!({"at": [0, 0], "text": "SDA", "angle": 0.0})).unwrap()), Some(0x0000FF), None),
            label(Kind::Port(port), Some(0x0000FF), Some(0x00FF00)),
        ].map(Into::into).into();
        (sheet.frame.sheet_color, sheet.frame.hide_border) = (Some(0x0000FF), true);
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let get = |t: T, k: &str| doc.objects().iter().find(|r| r.kind() == Some(t)).unwrap().get_i64(k);
        // Altium numbers colours blue first.
        let blue = Some(0xFF_0000);
        assert_eq!([get(T::NetLabel, "COLOR"), get(T::Port, "COLOR"), get(T::Port, "TEXTCOLOR"), get(T::Sheet, "AREACOLOR")], [blue; 4]);
        assert_eq!(get(T::Port, "AREACOLOR"), Some(0xFF00));
        assert_ne!(doc.objects()[0].get_bool("BORDERON"), Some(true));
    }

    #[test]
    fn data_the_altium_sheet_cannot_hold_is_refused_by_name() {
        let mut p = Project::new("scratch");
        let mut sheet = one_sheet(vec![Kind::Component(part())]);
        sheet.frame.border_color = Some(0x123456);
        p.sheets.push(sheet.clone().into());
        let e = render_new(&p).unwrap_err().to_string();
        assert!(e.contains("border_color"), "{e}");
        sheet.frame.border_color = None;
        // A Design Item ID is written, so it is not refused.
        let Kind::Component(c) = &mut sheet.items[0].kind else { unreachable!() };
        c.attrs.design_item_id = "RES-1K-0603".into();
        p.sheets[0] = sheet.clone().into();
        let (files, _) = render_new(&p).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&files.iter().find(|f| f.0.ends_with(".SchDoc")).unwrap().1).unwrap()).unwrap();
        let ids: Vec<_> = doc.objects().iter().filter_map(|r| r.get_str("DESIGNITEMID")).collect();
        assert_eq!(ids, ["RES-1K-0603"]);
        let Kind::Component(c) = &mut sheet.items[0].kind else { unreachable!() };
        c.attrs.locked = true;
        p.sheets[0] = sheet.into();
        let e = render_new(&p).unwrap_err().to_string();
        assert!(e.contains("R1"), "{e}");
    }

    #[test]
    fn fonts_go_into_the_font_table_under_altium_names() {
        use coppercraft_model::pcb::TextFont;
        let tt = |family: &str, bold, italic| TextFont::TrueType { family: family.into(), bold, italic };
        let mut p = Project::new("scratch");
        let items = vec![
            Kind::NetLabel(Label { at: pt(5_080_000, 0), text: "VIN".into(), angle: 0.0, size: 0, justify: Default::default(), font: tt("Inter", true, false) }),
            Kind::Text(coppercraft_model::sch::Text { at: pt(0, 5_080_000), text: "Note".into(), size: 2_540_000, angle: 0.0, justify: Justify::BottomLeft, font: tt("Liberation Sans", false, true) }),
            Kind::NetLabel(Label { at: pt(0, 0), text: "GND".into(), angle: 0.0, size: 0, justify: Default::default(), font: tt("JetBrains Mono", false, false) }),
        ];
        let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), items: items.into_iter().map(|kind| Item { id: Default::default(), origin: None, style: Default::default(), kind }.into()).collect(), ..Default::default() };
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let names: Vec<String> = doc.objects()[0].fields().iter().filter(|(k, _)| k.starts_with("FONTNAME")).map(|(_, v)| String::from_utf8_lossy(v).into_owned()).collect();
        assert!(names.iter().any(|n| n == "Arial") && names.iter().any(|n| n == "Courier New") && names.iter().any(|n| n == "Inter"), "{names:?}");
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let fonts: Vec<TextFont> = back
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::NetLabel(l) => Some(l.font.clone()),
                Kind::Text(t) => Some(t.font.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(fonts, [tt("Inter", true, false), tt("Arial", false, true), tt("JetBrains Mono", false, false)]);

        // Write-back of a font change: a matching entry is reused, a new look adds one, and
        // the default is Times New Roman.
        let mut doc = doc;
        let count = |doc: &coppercraft_altium::sch::SchDoc| doc.objects()[0].get_i64("FONTIDCOUNT").unwrap();
        let label = |doc: &coppercraft_altium::sch::SchDoc, text: &str| doc.objects().iter().position(|r| r.kind() == Some(T::NetLabel) && r.get_str("TEXT").as_deref() == Some(text)).unwrap();
        let n = count(&doc);
        let vin = label(&doc, "VIN");
        super::super::fonts::set_face(&mut doc, vin, &tt("JetBrains Mono", false, false)).unwrap();
        assert_eq!(count(&doc), n, "the Courier New entry is reused");
        let gnd = label(&doc, "GND");
        super::super::fonts::set_face(&mut doc, gnd, &tt("Liberation Sans", true, false)).unwrap();
        assert_eq!(count(&doc), n + 1);
        assert_eq!(doc.objects()[0].get_str(&format!("FONTNAME{}", n + 1)).as_deref(), Some("Arial"));
        assert_eq!(doc.objects()[0].get_bool(&format!("BOLD{}", n + 1)), Some(true));
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let font_of = |text: &str| back.items.iter().find_map(|i| match &i.kind {
            Kind::NetLabel(l) if l.text == text => Some(l.font.clone()),
            _ => None,
        });
        assert_eq!(font_of("VIN"), Some(tt("JetBrains Mono", false, false)));
        assert_eq!(font_of("GND"), Some(tt("Arial", true, false)));
    }

    fn port(name: &str, y: i64, style: PortStyle, align: PortAlign, vertical: bool) -> Kind {
        Kind::Port(Port { at: pt(0, y), name: name.into(), io: PortIo::Input, width: 7_620_000, height: 2_540_000, vertical, style, align, ..Default::default() })
    }

    #[test]
    fn port_style_and_alignment_survive_import_and_write_back() {
        let mut p = Project::new("scratch");
        let want = [
            (PortStyle::None, PortAlign::Left, false),
            (PortStyle::Left, PortAlign::Right, false),
            (PortStyle::Right, PortAlign::Center, false),
            (PortStyle::LeftRight, PortAlign::Left, true),
            (PortStyle::Right, PortAlign::Right, true),
        ];
        let kinds = want.iter().enumerate().map(|(n, &(s, a, v))| port(&format!("P{n}"), n as i64 * 5_080_000, s, a, v)).collect();
        let sheet = one_sheet(kinds);
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        // The records carry Altium's own codes: ALIGNMENT 0 Center, 1 Left, 2 Right.
        let codes: Vec<(i64, i64)> = doc.objects().iter().filter(|r| r.kind() == Some(T::Port)).map(|r| (r.get_i64("STYLE").unwrap_or(0), r.get_i64("ALIGNMENT").unwrap_or(0))).collect();
        assert_eq!(codes, [(0, 1), (1, 2), (2, 0), (7, 1), (6, 2)]);
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let got: Vec<(PortStyle, PortAlign, bool)> = back.items.iter().filter_map(|i| match &i.kind { Kind::Port(q) => Some((q.style, q.align, q.vertical)), _ => None }).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn a_hidden_pin_net_and_a_compile_mask_survive_a_fresh_export() {
        let mut c = part();
        c.symbol.pins[0].hidden = true;
        c.symbol.pins[0].hidden_net = Some("+3V3".into());
        let mask = Kind::CompileMask { a: pt(0, 0), b: pt(12_700_000, 7_620_000) };
        let sheet = one_sheet(vec![Kind::Component(c), mask.clone()]);
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let back = crate::sch::sheet(&mut Project::new("scratch"), &doc, "Main.SchDoc", &mut vec![]);
        let pins = back.items.iter().find_map(|i| if let Kind::Component(c) = &i.kind { Some(&c.symbol.pins) } else { None }).unwrap();
        assert_eq!((pins[0].hidden_net.as_deref(), pins[1].hidden_net.as_deref()), (Some("+3V3"), None));
        assert!(back.items.iter().any(|i| i.kind == mask));
    }

    #[test]
    fn a_new_ports_colours_are_written() {
        let port = Port { at: pt(0, 0), name: "SIG".into(), io: PortIo::Input, width: 15_240_000, height: 2_540_000, vertical: false, text_color: Some(0x11_2233), ..Default::default() };
        let mut sheet = one_sheet(vec![Kind::Port(port)]);
        (sheet.items[0].style.color, sheet.items[0].style.fill) = (Some(0xFF_0000), Some(0x00_FF00));
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let mut p = Project::new("scratch");
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!((back.items[0].style.color, back.items[0].style.fill), (Some(0xFF_0000), Some(0x00_FF00)));
        assert!(matches!(&back.items[0].kind, Kind::Port(p) if p.text_color == Some(0x11_2233)));
        // The same colours changed on the imported port go back to its record.
        let (mut doc, mut edited) = (doc, back);
        (edited.items[0].style.color, edited.items[0].style.fill) = (Some(0x00_00FF), None);
        let Kind::Port(q) = &mut edited.items[0].kind else { panic!("a port") };
        q.text_color = Some(0x33_2211);
        let mut report = Report::default();
        crate::writeback::sch::write_sheet(&p, &p, &edited, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let again = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!((&again.items[0].kind, again.items[0].style.color, again.items[0].style.fill), (&edited.items[0].kind, Some(0x00_00FF), None));
    }

    #[test]
    fn gost_power_ports_and_label_and_note_options_survive_a_round_trip() {
        use coppercraft_model::sch::{FrameStyle, TextFrame};
        // A power port's text is written in the sheet's own font.
        let sheet_font = coppercraft_model::sch::Font { size: 2_540_000, face: coppercraft_model::pcb::TextFont::TrueType { family: "Times New Roman".into(), bold: false, italic: false } };
        let mut kinds: Vec<Kind> = [PowerStyle::GostArrow, PowerStyle::GostPowerGround, PowerStyle::GostEarth, PowerStyle::GostBar]
            .iter()
            .enumerate()
            .map(|(i, &style)| Kind::PowerPort(PowerPort { at: pt(i as i64 * 5_080_000, 0), net: format!("G{i}"), style, angle: 90.0, show_net: true, label: Default::default(), font: sheet_font.clone() }))
            .collect();
        let font = coppercraft_model::pcb::TextFont::TrueType { family: "Arial".into(), bold: true, italic: false };
        kinds.push(Kind::NetLabel(Label { at: pt(0, 25_400_000), text: "SDA".into(), angle: 0.0, size: 2_540_000, justify: Justify::TopRight, font: font.clone() }));
        kinds.push(Kind::TextFrame(TextFrame {
            a: pt(0, 60_960_000), b: pt(30_480_000, 40_640_000), text: "Check".into(), size: 2_540_000, border: true, fill: true, note: true, author: "TH".into(), font, color: Some(0x11_2233),
            style: FrameStyle { underline: true, collapsed: true, border_color: Some(0x44_5566), fill_color: Some(0x77_8899), ..Default::default() },
        }));
        let mut report = Report::default();
        let bytes = sheet_doc(&one_sheet(kinds.clone()), &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let codes: Vec<_> = doc.objects().iter().filter(|r| r.kind() == Some(T::PowerPort)).map(|r| r.get_i64("STYLE")).collect();
        assert_eq!(codes, [Some(7), Some(8), Some(9), Some(10)]);
        let back = crate::sch::sheet(&mut Project::new("back"), &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!(back.items.iter().map(|i| i.kind.clone()).collect::<Vec<_>>(), kinds);
    }

    #[test]
    fn an_imported_notes_move_colour_and_alignment_go_back() {
        use coppercraft_model::sch::TextFrame;
        let note = TextFrame { a: pt(0, 20_320_000), b: pt(30_480_000, 0), text: "Line one\nLine two".into(), size: 2_032_000, border: true, fill: true, note: true, author: "TH".into(), font: Default::default(), color: None, style: Default::default() };
        let sheet = one_sheet(vec![Kind::TextFrame(note)]);
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let mut p = Project::new("scratch");
        let mut edited = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let Kind::TextFrame(f) = &mut edited.items[0].kind else { panic!("a note") };
        (f.a, f.b) = (f.a + pt(2_540_000, 5_080_000), f.b + pt(2_540_000, 5_080_000));
        (f.color, f.style.align) = (Some(0x11_22_33), coppercraft_model::sch::FrameAlign::Right);
        let want = f.clone();
        let mut report = Report::default();
        crate::writeback::sch::write_sheet(&p, &p, &edited, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let back = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        assert_eq!(back.items[0].kind, Kind::TextFrame(want));
    }

    #[test]
    fn a_text_frames_colours_and_wrap_are_written_and_an_object_style_change_is_reported() {
        use coppercraft_model::sch::TextFrame;
        let note = TextFrame { a: pt(0, 20_320_000), b: pt(30_480_000, 0), text: "Note".into(), size: 2_032_000, border: true, fill: true, note: false, author: String::new(), font: Default::default(), color: None, style: Default::default() };
        let bytes = sheet_doc(&one_sheet(vec![Kind::TextFrame(note)]), &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let mut p = Project::new("scratch");
        let mut edited = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let Kind::TextFrame(f) = &mut edited.items[0].kind else { panic!("a frame") };
        (f.style.border_color, f.style.fill_color, f.style.no_wrap) = (Some(0xFF_0000), Some(0x00_FF00), true);
        let mut report = Report::default();
        crate::writeback::sch::write_sheet(&p, &p, &edited, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let frame = doc.objects().iter().find(|r| r.location().is_some() && r.get("CORNER.X").is_some()).expect("the frame record");
        assert_eq!((frame.get_i64("COLOR"), frame.get_i64("AREACOLOR"), frame.get_bool("WORDWRAP").unwrap_or(false)), (Some(0x0000FF), Some(0x00FF00), false));
        let mut edited = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        edited.items[0].style.color = Some(0x12_3456);
        let before = doc.header.records.clone();
        let mut report = Report::default();
        crate::writeback::sch::write_sheet(&p, &p, &edited, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
        assert_eq!(doc.header.records, before);
        assert!(report.warnings.len() == 1 && report.warnings[0].contains("colour, fill and line style"), "{:?}", report.warnings);
    }

    #[test]
    fn an_untouched_project_name_label_is_not_written_back() {
        use coppercraft_model::sch::Text;
        let label = Text { at: pt(2_540_000, 2_540_000), text: "=ProjectName".into(), size: 2_540_000, angle: 0.0, justify: Default::default(), font: Default::default() };
        let bytes = sheet_doc(&one_sheet(vec![Kind::Text(label)]), &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let imported = Project::new("Board");
        let mut p = imported.clone();
        let sheet = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        assert!(matches!(&sheet.items[0].kind, Kind::Text(t) if t.text == "Board.PrjPcb"), "{:?}", sheet.items[0].kind);
        let before = doc.header.records.clone();
        for name in ["Board", "Renamed"] {
            p.name = name.into();
            let mut report = Report::default();
            crate::writeback::sch::write_sheet(&p, &imported, &sheet, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
            assert_eq!(doc.header.records, before, "{name}");
            assert!(report.changed.is_empty() && report.warnings.is_empty(), "{name}: {:?}", report.warnings);
        }
    }

    #[test]
    fn a_sheet_from_an_older_import_is_refused_and_nothing_written() {
        let bytes = sheet_doc(&one_sheet(vec![]), &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
        let dir = std::env::temp_dir().join(format!("coppercraft-old-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (source, out) = (dir.join("Main.SchDoc"), dir.join("out"));
        std::fs::write(&source, bytes).unwrap();
        let mut p = crate::import(&source).unwrap().project;
        assert!(crate::writeback::render(&p, &source).is_ok());
        // 0.1.0's import, whose unread fields write-back knows.
        p.sheets[0].imported = 1;
        assert!(crate::writeback::render(&p, &source).is_ok());
        p.sheets[0].imported = 0;
        let err = crate::writeback::export(&p, &source, &out).unwrap_err().to_string();
        assert!(err.contains("import it again first"), "{err}");
        assert!(!out.exists(), "nothing was written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_port_without_an_alignment_is_centred_like_the_model_default() {
        assert_eq!(PortAlign::default(), PortAlign::Center);
        assert_eq!(PortAlign::from_code(0), PortAlign::default());
    }

    #[test]
    fn editing_an_existing_ports_style_is_refused_naming_the_port() {
        let mut p = Project::new("scratch");
        let sheet = one_sheet(vec![port("CLK", 0, PortStyle::Right, PortAlign::Left, false), port("DATA", 5_080_000, PortStyle::Right, PortAlign::Left, false)]);
        let mut report = Report::default();
        let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut report).unwrap();
        let mut doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
        let mut edited = crate::sch::sheet(&mut p, &doc, "Main.SchDoc", &mut vec![]);
        let before = doc.header.records.clone();
        for it in &mut edited.items {
            if let Kind::Port(q) = &mut it.kind
                && q.name == "CLK"
            {
                q.style = PortStyle::LeftRight;
                q.align = PortAlign::Right;
            }
        }
        let mut report = Report::default();
        super::super::sch::write_sheet(&p, &p, &edited, &mut doc, &mut added::Added::new(&p, &[]), &mut report);
        assert_eq!(doc.header.records, before, "nothing was written for the refused port");
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert!(report.warnings[0].contains("port CLK") && report.warnings[0].contains("not written back"), "{:?}", report.warnings);
    }

    #[test]
    fn sheet_templates_round_trip_through_the_border_flags() {
        for template in ["Standard", "Edge Border", "None"] {
            let sheet = Sheet { name: "Main".into(), file: "Main.SchDoc".into(), size: pt(279_400_000, 215_900_000), template: template.into(), ..Default::default() };
            let bytes = sheet_doc(&sheet, &BTreeMap::new(), "Main.SchDoc", &BTreeMap::new(), &mut Links::default(), &mut Report::default()).unwrap();
            let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(&bytes).unwrap()).unwrap();
            let back = crate::sch::sheet(&mut Project::new("scratch"), &doc, "Main.SchDoc", &mut vec![]);
            assert_eq!(back.template, template, "the border style survives export and import");
        }
    }

    #[test]
    fn a_sheet_symbol_names_its_sheet_whatever_ending_either_has() {
        for (sheet, symbol) in [("Power.ccsch", "Power.ccsch"), ("Power.SchDoc", "Power.ccsch"), ("Power.ccsch", "Power.SchDoc")] {
            let mut p = Project::new("scratch");
            let ss = coppercraft_model::sch::SheetSymbol { size: pt(10_000_000, 10_000_000), name: "Power".into(), file: symbol.into(), ..Default::default() };
            p.sheets.push(one_sheet(vec![Kind::SheetSymbol(ss)]).into());
            p.sheets.push(Sheet { name: "Power".into(), file: sheet.into(), ..Default::default() }.into());
            let (files, _) = render_new(&p).unwrap();
            let main = &files.iter().find(|f| f.0 == "Main.SchDoc").unwrap().1;
            let doc = coppercraft_altium::sch::SchDoc::from_compound(coppercraft_altium::ole::Compound::from_bytes(main).unwrap()).unwrap();
            let back = crate::sch::sheet(&mut Project::new("scratch"), &doc, "Main.SchDoc", &mut vec![]);
            let named: Vec<&str> = back.items.iter().filter_map(|i| if let Kind::SheetSymbol(s) = &i.kind { Some(s.file.as_str()) } else { None }).collect();
            assert_eq!(named, ["Power.SchDoc"], "{sheet} {symbol}");
            assert!(files.iter().any(|f| f.0 == "Power.SchDoc"));
        }
    }
}
