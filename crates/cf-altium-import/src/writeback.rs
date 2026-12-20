//! Write an imported project back over the Altium files it came from.
//!
//! Nothing is regenerated: each PcbDoc is read again, the original file is imported a second
//! time as a reference, and every native object is compared with its reference twin (matched by
//! its [`Origin`]). Only fields that differ are written into the original record, so an untouched
//! file comes back byte for byte and a moved track changes only that track's bytes.
//!
//! Written back: tracks, arcs, vias, pads, fills and texts (position, size, layer, net), component
//! moves and rotations (Components6 plus their primitives), and new free tracks, arcs and vias.
//! Everything else that was edited is listed in [`Report::warnings`], never dropped silently.

use crate::pcb::Ctx;
use crate::{Error, file_name};
use cf_altium::pcb::{self as ap, Layer as AL, PcbDoc, Primitive, PropRecord};
use cf_model::geom::{Arc, Placement, Point, pt};
use cf_model::pcb::{Board, Item, Kind, Layer, NetId};
use cf_model::{Origin, Project};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What [`export`] wrote.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Files written, relative to the output folder.
    pub files: Vec<String>,
    /// Altium records changed or added, per stream (`Tracks6` -> 1).
    pub changed: BTreeMap<String, usize>,
    pub added: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| Error::Read { path: path.display().to_string(), msg: e.to_string() }
}

/// Write `project` back as Altium files into `dir`, starting from the originals at `source` (a
/// `.PrjPcb` with its documents, or one `.PcbDoc`/`.SchDoc`). Files whose design was not edited
/// are copied unchanged; schematics are always copied unchanged. Refuses to write over `source`.
pub fn export(project: &Project, source: &Path, dir: &Path) -> Result<Report, Error> {
    let src_dir = source.parent().unwrap_or(Path::new("."));
    if std::fs::canonicalize(dir).ok().is_some_and(|d| std::fs::canonicalize(src_dir).ok() == Some(d)) {
        return Err(Error::Read { path: dir.display().to_string(), msg: "is the folder the Altium originals are in; choose another folder so the originals are kept".into() });
    }
    let (files, report) = render(project, source)?;
    for (rel, bytes) in files {
        let to = dir.join(&rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&to, bytes).map_err(io(&to))?;
    }
    Ok(report)
}

/// [`export`] in memory: each file's path relative to the output folder and its bytes.
pub fn render(project: &Project, source: &Path) -> Result<(Vec<(String, Vec<u8>)>, Report), Error> {
    let src_dir = source.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut rel: Vec<PathBuf> = vec![];
    match ext(source).as_str() {
        "prjpcb" => {
            let text = std::fs::read(source).map_err(io(source))?;
            rel.push(PathBuf::from(file_name(source)));
            for d in crate::prj::Prj::parse(&String::from_utf8_lossy(&text)).documents() {
                let r = PathBuf::from(d.replace('\\', "/"));
                if src_dir.join(&r).is_file() {
                    rel.push(r);
                }
            }
        }
        "pcbdoc" | "schdoc" => rel.push(PathBuf::from(file_name(source))),
        _ => return Err(Error::NotAltium(file_name(source))),
    }
    let mut report = Report::default();
    let mut files = vec![];
    for r in rel {
        let from = src_dir.join(&r);
        let bytes = std::fs::read(&from).map_err(io(&from))?;
        let name = file_name(&from);
        let out = match (ext(&from).as_str(), project.boards.iter().find(|b| b.file.eq_ignore_ascii_case(&name))) {
            ("pcbdoc", Some(board)) => {
                let mut doc = PcbDoc::from_bytes(&bytes).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?;
                write_board(board, &mut doc, &name, &mut report);
                cf_altium::patch::pcb_doc(&doc, &bytes).map_err(|e| Error::Read { path: name.clone(), msg: e.to_string() })?
            }
            _ => bytes,
        };
        let rel = r.to_string_lossy().replace('\\', "/");
        report.files.push(rel.clone());
        files.push((rel, out));
    }
    Ok((files, report))
}

/// Every object of `b` that came from `file`, keyed by (stream, record), with the placement of
/// the component it belongs to.
fn by_origin<'a>(b: &'a Board, file: &str) -> BTreeMap<(String, u32), (&'a Item, Option<Placement>)> {
    let mut out = BTreeMap::new();
    let mut add = |it: &'a Item, pl: Option<Placement>| {
        if let Some(Origin { file: f, stream, index }) = &it.origin
            && f == file
            && stream != "Board6"
        {
            // Pour cutouts reuse the origin of the track they came from: the first (the track) wins.
            out.entry((stream.clone(), *index)).or_insert((it, pl));
        }
    };
    b.items.iter().for_each(|it| add(it, None));
    for c in &b.components {
        c.footprint.items.iter().for_each(|it| add(it, Some(c.placement)));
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
    /// The one byte Altium layer that imports as `l`.
    fn layer(&self, l: Layer) -> Option<f64> {
        (1..=74u8).find(|&id| self.cx.layer(AL::from_id(id)) == l).map(f64::from)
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
            let l = |l: Layer| cv.layer(l).ok_or_else(|| format!("layer {l:?} has no Altium layer in this file"));
            vec![net, u(p.x), u(p.y), u(v.diameter), u(v.hole), l(v.from)?, l(v.to)?]
        }
        Kind::Pad(p) => {
            let q = at(pl, p.at);
            vec![u(q.x), u(q.y), pl.map_or(p.angle, |pl| pl.angle(p.angle))]
        }
        Kind::Text(t) => {
            let q = at(pl, t.at);
            vec![u(q.x), u(q.y), pl.map_or(t.angle, |pl| norm(t.angle + pl.rotation))]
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

/// A copy of `k` with the fields [`fields`] covers reset to `like`'s, to tell whether anything
/// else (pad size, text string, ...) was edited too.
fn other_fields_differ(k: &Kind, like: &Kind) -> bool {
    match (k, like) {
        (Kind::Pad(a), Kind::Pad(b)) => {
            let mut a = a.clone();
            (a.at, a.angle) = (b.at, b.angle);
            a != *b
        }
        (Kind::Text(a), Kind::Text(b)) => {
            let mut a = a.clone();
            (a.at, a.angle) = (b.at, b.angle);
            a != *b
        }
        (Kind::Track { .. }, Kind::Track { .. }) | (Kind::Arc { .. }, Kind::Arc { .. }) | (Kind::Via(_), Kind::Via(_)) | (Kind::Fill { .. }, Kind::Fill { .. }) => false,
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
                0 => t.set_layer_id(v as u8),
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
                0 => t.set_layer_id(v as u8),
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
                _ => {
                    let from = t.from_layer_id();
                    t.set_layers(from, v as u8);
                }
            }
        }
        "Pads6" => {
            let t = &mut doc.pads_mut()[i];
            match k {
                0 => t.set_x(iv),
                1 => t.set_y(iv),
                _ => t.set_rotation(v),
            }
        }
        "Texts6" => {
            let t = &mut doc.texts_mut()[i];
            match k {
                0 => t.set_x(iv),
                1 => t.set_y(iv),
                _ => t.set_rotation(v),
            }
        }
        "Fills6" => {
            let t = &mut doc.fills_mut()[i];
            match k {
                0 => t.set_layer_id(v as u8),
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

/// Move a Components6 record to `pl`; false (and nothing changed) for a side change.
fn put_component(rec: &mut PropRecord, old: Placement, pl: Placement) -> bool {
    if old.mirror != pl.mirror {
        return false;
    }
    if old.at.x != pl.at.x {
        rec.set("X", &fmt_mil(ap::nm_to_units(pl.at.x)));
    }
    if old.at.y != pl.at.y {
        rec.set("Y", &fmt_mil(ap::nm_to_units(pl.at.y)));
    }
    if old.rotation != pl.rotation {
        let like = rec.get("ROTATION").unwrap_or_default();
        rec.set("ROTATION", &fmt_float(norm(pl.rotation - if pl.mirror { 180.0 } else { 0.0 }), &like));
    }
    true
}

/// Patch `doc` so it matches `board`, recording what changed in `report`.
fn write_board(board: &Board, doc: &mut PcbDoc, file: &str, report: &mut Report) {
    let mut scratch = Project::new("reference");
    let reference = crate::pcb::board(&mut scratch, doc, file, &mut vec![]);
    let cv = Conv { cx: Ctx { file, copper: doc.copper_layers().iter().map(|l| l.id).collect() }, nets: doc.nets().len() };
    let warn = |report: &mut Report, msg: String| report.warnings.push(format!("{file}: {msg}"));

    // Components first: their records, then their primitives follow through the comparison below.
    let refs: BTreeMap<u32, Placement> = reference.components.iter().filter_map(|c| Some((c.origin.as_ref()?.index, c.placement))).collect();
    for c in &board.components {
        let Some(o) = c.origin.as_ref().filter(|o| o.file == file && o.stream == "Components6") else { continue };
        let Some(&old) = refs.get(&o.index) else { continue };
        if old == c.placement {
            continue;
        }
        let i = o.index as usize;
        match doc.components_mut().get_mut(i).map(|rec| put_component(rec, old, c.placement)) {
            Some(true) => {
                *report.changed.entry("Components6".into()).or_default() += 1;
                if !c.footprint.bodies.is_empty() {
                    warn(report, format!("the 3D bodies of {} keep their old position (component bodies are not written back yet)", c.designator));
                }
            }
            Some(false) => warn(report, format!("{} moved to the other side; flipping a component is not written back yet", c.designator)),
            None => {}
        }
    }

    let cur = by_origin(board, file);
    let old = by_origin(&reference, file);
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    for (key, &(it, pl)) in &cur {
        let Some(&(was, wpl)) = old.get(key) else { continue };
        if it.kind == was.kind && it.net == was.net && pl == wpl {
            continue;
        }
        let stream = key.0.as_str();
        let net_unwritten = matches!(it.kind, Kind::Pad(_) | Kind::Text(_)) && it.net != was.net;
        if !STREAMS.contains(&stream) || net_unwritten || other_fields_differ(&it.kind, &was.kind) {
            *skipped.entry(stream.to_string()).or_default() += 1;
            continue;
        }
        let (now, then) = match (fields(&cv, it, pl), fields(&cv, was, wpl)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                warn(report, format!("{stream} record {} was not written back: {e}", key.1));
                continue;
            }
        };
        let mut any = false;
        for (k, (a, b)) in now.iter().zip(&then).enumerate() {
            if a != b {
                put(doc, stream, key.1 as usize, k, *a);
                any = true;
            }
        }
        if any {
            *report.changed.entry(stream.into()).or_default() += 1;
        }
    }
    for (stream, n) in skipped {
        warn(report, format!("{n} edited {stream} objects are not written back yet (only position, size, layer and net of tracks, arcs, vias, fills, and position of pads and texts are)"));
    }
    let gone: BTreeMap<&str, usize> = old.keys().filter(|k| !cur.contains_key(*k)).fold(BTreeMap::new(), |mut m, k| {
        *m.entry(k.0.as_str()).or_default() += 1;
        m
    });
    for (stream, n) in gone {
        warn(report, format!("{n} {stream} objects deleted here are still in the Altium file (deleting is not written back yet)"));
    }
    add_new(board, doc, &cv, report, file);
}

/// Append free tracks, arcs and vias that have no Altium origin, cloned from an existing record of
/// the same kind so every field we do not set (flags, keepout options) has a sensible value.
fn add_new(board: &Board, doc: &mut PcbDoc, cv: &Conv, report: &mut Report, file: &str) {
    let none = 0xFFFFu16.to_le_bytes();
    for it in board.items.iter().filter(|it| it.origin.is_none()) {
        let (stream, n) = match &it.kind {
            Kind::Track { .. } => ("Tracks6", doc.tracks().len()),
            Kind::Arc { .. } => ("Arcs6", doc.arcs().len()),
            Kind::Via(_) => ("Vias6", doc.vias().len()),
            _ => {
                report.warnings.push(format!("{file}: new objects other than tracks, arcs and vias are not written back yet"));
                continue;
            }
        };
        let f = match fields(cv, it, None) {
            Ok(f) => f,
            Err(e) => {
                report.warnings.push(format!("{file}: a new {stream} object was not written: {e}"));
                continue;
            }
        };
        // Prefer a free (no component, no polygon) record as the template.
        let free = |p: &ap::Prim| p.sub(0).get(5..9) == Some(&[0xFF; 4][..]);
        let ok = match stream {
            "Tracks6" => doc.tracks().iter().find(|t| free(t.prim())).or(doc.tracks().first()).cloned().map(|t| doc.tracks_mut().push(t)),
            "Arcs6" => doc.arcs().iter().find(|t| free(t.prim())).or(doc.arcs().first()).cloned().map(|t| doc.arcs_mut().push(t)),
            _ => doc.vias().iter().find(|t| free(t.prim())).or(doc.vias().first()).cloned().map(|t| doc.vias_mut().push(t)),
        };
        if ok.is_none() {
            report.warnings.push(format!("{file}: a new {stream} object was not written: the file has no {stream} record to start from"));
            continue;
        }
        // Detach from any polygon or component, then set every field.
        match stream {
            "Tracks6" => {
                let t = doc.tracks_mut().last_mut().unwrap();
                t.patch(5, &none);
                t.patch(7, &none);
            }
            "Arcs6" => {
                let t = doc.arcs_mut().last_mut().unwrap();
                t.patch(5, &none);
                t.patch(7, &none);
            }
            _ => {
                let t = doc.vias_mut().last_mut().unwrap();
                t.patch(5, &none);
                t.patch(7, &none);
            }
        }
        for (k, v) in f.iter().enumerate() {
            put(doc, stream, n, k, *v);
        }
        *report.added.entry(stream.into()).or_default() += 1;
    }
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
