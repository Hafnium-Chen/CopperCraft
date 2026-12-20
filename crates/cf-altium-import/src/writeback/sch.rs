//! SchDoc write-back: the same diff as for boards. The original sheet is imported again as a
//! reference, every item is matched with its twin by record index, and only the fields that
//! differ are written into the original `/FileHeader` records.
//!
//! Written back: moved components (with every record they own), designator and parameter
//! values, wires and buses (vertices), junctions, no-ERC marks, bus entries, net labels, power
//! ports, ports, free texts (position, text, orientation) and moved text frames.

use super::Report;
use cf_altium::sch::{Record, RecordType as T, SchDoc};
use cf_model::geom::Point;
use cf_model::sch::{Component, Item, Kind, Sheet};
use cf_model::{Origin, Project};
use std::collections::BTreeMap;

/// Nanometres to Altium's 1/100000 mil, rounded.
pub(crate) fn e5(nm: i64) -> i64 {
    let n = nm as i128 * 2000;
    ((n + if n >= 0 { 254 } else { -254 }) / 508) as i64
}

/// Write coordinate `name` (with `name_FRAC`) as `v` in 1/100000 mil, leaving out zero parts
/// that were not there, as Altium does.
fn set_coord(r: &mut Record, name: &str, v: i64) {
    let (units, frac) = (v.div_euclid(1_000_000), v.rem_euclid(1_000_000) / 10);
    let fk = format!("{name}_FRAC");
    if units != 0 || r.get(name).is_some() {
        r.set(name, units.to_string());
    }
    if frac != 0 {
        r.set(&fk, frac.to_string());
    } else if r.get(&fk).is_some() {
        r.remove(&fk);
    }
}

fn shift(r: &mut Record, name: &str, by: i64) {
    if by != 0 {
        let v = r.coord(name).unwrap_or(0);
        set_coord(r, name, v + by);
    }
}

fn move_pair(r: &mut Record, x: &str, y: &str, d: Point) {
    shift(r, x, e5(d.x));
    shift(r, y, e5(d.y));
}

fn move_at(r: &mut Record, d: Point) {
    move_pair(r, "LOCATION.X", "LOCATION.Y", d);
}

/// Kinds that always have a location and a corner, even when Altium left a zero one out.
fn has_at(k: Option<T>) -> bool {
    matches!(
        k,
        Some(T::Pin | T::Label | T::Designator | T::Line | T::Rectangle | T::RoundRect | T::Arc | T::EllipticalArc | T::Ellipse | T::Piechart | T::Image | T::TextFrame | T::Note)
    )
}

fn has_corner(k: Option<T>) -> bool {
    matches!(k, Some(T::Line | T::Rectangle | T::RoundRect | T::Image | T::TextFrame | T::Note))
}

/// Move every point of a record (a component or one of its children) by `d`.
fn move_all(r: &mut Record, d: Point) {
    let k = r.kind();
    for (x, y, always) in [("LOCATION.X", "LOCATION.Y", has_at(k)), ("CORNER.X", "CORNER.Y", has_corner(k))] {
        if always || r.coord(x).is_some() || r.coord(y).is_some() {
            move_pair(r, x, y, d);
        }
    }
    for i in 1..=r.get_i64("LOCATIONCOUNT").unwrap_or(0) {
        move_pair(r, &format!("X{i}"), &format!("Y{i}"), d);
    }
}

/// An angle as Altium's ORIENTATION (quarter turns).
fn quarter(a: f64) -> Result<i64, &'static str> {
    let q = a.rem_euclid(360.0) / 90.0;
    if (q - q.round()).abs() > 1e-6 {
        return Err("angles other than quarter turns");
    }
    Ok(q.round() as i64 % 4)
}

fn set_orientation(r: &mut Record, was: f64, now: f64) -> Result<(), &'static str> {
    let (a, b) = (quarter(was)?, quarter(now)?);
    if a != b {
        if b == 0 { r.remove("ORIENTATION") } else { r.set("ORIENTATION", b.to_string()) }
    }
    Ok(())
}

/// Text Altium can store as it is: printable ASCII without the record separator.
fn set_text(r: &mut Record, key: &str, was: &str, now: &str) -> Result<(), &'static str> {
    if was != now {
        if !now.bytes().all(|b| (b' '..=b'~').contains(&b) && b != b'|') {
            return Err("texts with characters other than plain ASCII");
        }
        r.set(key, now.as_bytes().to_vec());
    }
    Ok(())
}

fn set_vertices(r: &mut Record, a: &[Point], b: &[Point]) {
    let n = |i: usize, c: char| format!("{c}{}", i + 1);
    for (i, q) in b.iter().enumerate() {
        match a.get(i) {
            Some(p) if p == q => {}
            Some(p) => move_pair(r, &n(i, 'X'), &n(i, 'Y'), *q - *p),
            None => {
                set_coord(r, &n(i, 'X'), e5(q.x));
                set_coord(r, &n(i, 'Y'), e5(q.y));
            }
        }
    }
    if a.len() != b.len() {
        r.set("LOCATIONCOUNT", b.len().to_string());
        for i in b.len()..a.len() {
            for c in ['X', 'Y'] {
                r.remove(&n(i, c));
                r.remove(&format!("{}_FRAC", n(i, c)));
            }
        }
    }
}

/// The records owned by `i`, at any depth.
fn descendants(kids: &[Vec<usize>], i: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut todo = vec![i];
    while let Some(k) = todo.pop() {
        for &c in &kids[k] {
            if !out.contains(&c) && c != i {
                out.push(c);
                todo.push(c);
            }
        }
    }
    out
}

fn component(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, a: &Component, b: &Component) -> Result<(), &'static str> {
    if a.placement.rotation != b.placement.rotation || a.placement.mirror != b.placement.mirror {
        return Err("component rotations and mirrors");
    }
    if a.params.len() != b.params.len() || a.params.iter().zip(&b.params).any(|(p, q)| p.name != q.name) {
        return Err("added, removed or renamed component parameters");
    }
    let mut same = a.clone();
    same.placement.at = b.placement.at;
    same.designator.clone_from(&b.designator);
    same.params.clone_from(&b.params);
    if &same != b {
        return Err("component symbols, footprints and other properties");
    }
    let d = b.placement.at - a.placement.at;
    let mut owned = descendants(kids, i);
    if d != Point::ZERO {
        if owned.iter().any(|&k| !doc.objects()[k].is_text()) {
            return Err("moves of components with binary records");
        }
        owned.push(i);
        for k in owned {
            move_all(&mut doc.objects_mut()[k], d);
        }
    }
    if a.designator != b.designator {
        let Some(k) = doc.designator_record(i) else { return Err("designators of parts without a designator record") };
        set_text(&mut doc.objects_mut()[k], "TEXT", &a.designator, &b.designator)?;
    }
    for (p, q) in a.params.iter().zip(&b.params).filter(|(p, q)| p.value != q.value) {
        let k = kids[i]
            .iter()
            .copied()
            .find(|&k| doc.objects()[k].kind() == Some(T::Parameter) && doc.objects()[k].get_str("NAME").is_some_and(|n| n.eq_ignore_ascii_case(&p.name)))
            .ok_or("parameters the part does not store")?;
        set_text(&mut doc.objects_mut()[k], "TEXT", &p.value, &q.value)?;
    }
    Ok(())
}

/// Write one item's changes into record `i`; the error names what could not be written.
fn write_item(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, was: &Kind, now: &Kind) -> Result<(), &'static str> {
    if let (Kind::Component(a), Kind::Component(b)) = (was, now) {
        return component(doc, kids, i, a, b);
    }
    let r = &mut doc.objects_mut()[i];
    if !r.is_text() {
        return Err("binary records");
    }
    match (was, now) {
        (Kind::Wire { points: a }, Kind::Wire { points: b }) | (Kind::Bus { points: a }, Kind::Bus { points: b }) => {
            if b.len() < 2 {
                return Err("wires with fewer than two points");
            }
            set_vertices(r, a, b);
        }
        (Kind::Junction { at: a }, Kind::Junction { at: b }) | (Kind::NoErc { at: a }, Kind::NoErc { at: b }) => move_at(r, *b - *a),
        (Kind::BusEntry { a, b }, Kind::BusEntry { a: c, b: d }) => {
            move_at(r, *c - *a);
            move_pair(r, "CORNER.X", "CORNER.Y", *d - *b);
        }
        (Kind::NetLabel(a), Kind::NetLabel(b)) => {
            if a.size != b.size {
                return Err("net label sizes");
            }
            move_at(r, b.at - a.at);
            set_text(r, "TEXT", &a.text, &b.text)?;
            set_orientation(r, a.angle, b.angle)?;
        }
        (Kind::PowerPort(a), Kind::PowerPort(b)) => {
            if a.style != b.style || a.label != b.label {
                return Err("power port styles and label offsets");
            }
            move_at(r, b.at - a.at);
            set_text(r, "TEXT", &a.net, &b.net)?;
            set_orientation(r, a.angle, b.angle)?;
            if a.show_net != b.show_net {
                r.set("SHOWNETNAME", if b.show_net { "T" } else { "F" });
            }
        }
        (Kind::Port(a), Kind::Port(b)) => {
            if (a.io, a.width, a.height, a.vertical) != (b.io, b.width, b.height, b.vertical) {
                return Err("port sizes, styles and directions");
            }
            move_at(r, b.at - a.at);
            set_text(r, "NAME", &a.name, &b.name)?;
        }
        (Kind::Text(a), Kind::Text(b)) if r.kind() == Some(T::Label) => {
            if (a.size, a.justify) != (b.size, b.justify) {
                return Err("text sizes and justification");
            }
            move_at(r, b.at - a.at);
            set_text(r, "TEXT", &a.text, &b.text)?;
            set_orientation(r, a.angle, b.angle)?;
        }
        // A text frame imports as text at its top left corner: it can move as a whole.
        (Kind::Text(a), Kind::Text(b)) if (a.text.as_str(), a.size, a.angle, a.justify) == (b.text.as_str(), b.size, b.angle, b.justify) => {
            let d = b.at - a.at;
            move_at(r, d);
            move_pair(r, "CORNER.X", "CORNER.Y", d);
        }
        (Kind::Text(_), Kind::Text(_)) => return Err("text frame edits other than moves"),
        (Kind::Shape(_), Kind::Shape(_)) => return Err("sheet graphics"),
        (Kind::SheetSymbol(_), Kind::SheetSymbol(_)) => return Err("sheet symbols"),
        _ => return Err("objects that changed kind"),
    }
    Ok(())
}

/// Write `sheet` into `doc`, the SchDoc it was imported from.
pub(super) fn write_sheet(project: &Project, sheet: &Sheet, doc: &mut SchDoc, report: &mut Report) {
    let file = sheet.file.as_str();
    let mut scratch = Project::new("reference");
    scratch.params.clone_from(&project.params);
    let reference = crate::sch::sheet(&mut scratch, doc, file, &mut vec![]);
    let key = |it: &Item| match &it.origin {
        Some(Origin { file: f, stream, index }) if f == file => Some((stream.clone(), *index as usize)),
        _ => None,
    };
    let old: BTreeMap<(String, usize), &Item> = reference.items.iter().filter_map(|it| Some((key(it)?, it))).collect();
    let objs = doc.objects();
    let mut kids: Vec<Vec<usize>> = vec![vec![]; objs.len()];
    for (i, r) in objs.iter().enumerate() {
        if let Some(o) = r.owner_index().filter(|&o| o < objs.len()) {
            kids[o].push(i);
        }
    }
    let before = doc.header.records.clone();
    let mut seen = std::collections::BTreeSet::new();
    let mut stuck: BTreeMap<&str, usize> = BTreeMap::new();
    let mut new = 0;
    for it in &sheet.items {
        let Some(k) = key(it) else {
            new += usize::from(it.origin.is_none());
            continue;
        };
        let Some(was) = old.get(&k) else { continue };
        seen.insert(k.clone());
        if was.kind == it.kind {
            continue;
        }
        if k.0 != "FileHeader" {
            *stuck.entry("harness objects").or_default() += 1;
            continue;
        }
        let snapshot = doc.header.records.clone();
        if let Err(what) = write_item(doc, &kids, k.1, &was.kind, &it.kind) {
            doc.header.records = snapshot;
            *stuck.entry(what).or_default() += 1;
        }
    }
    let changed = doc.header.records.iter().zip(&before).filter(|(a, b)| a != b).count();
    if changed > 0 {
        *report.changed.entry("FileHeader".into()).or_default() += changed;
    }
    for (what, n) in stuck {
        report.warnings.push(format!("{file}: {n} edited objects were not written back ({what} are not written to SchDoc yet)"));
    }
    if new > 0 {
        report.warnings.push(format!("{file}: {new} new objects were not written back (new schematic objects are not written to SchDoc yet)"));
    }
    let deleted = old.keys().filter(|k| !seen.contains(*k)).count();
    if deleted > 0 {
        report.warnings.push(format!("{file}: {deleted} deleted objects are still in the SchDoc (deleting from a SchDoc is not supported yet)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cf_model::geom::pt;

    #[test]
    fn nanometres_round_trip_through_altium_units() {
        assert_eq!(e5(254), 1000);
        assert_eq!(e5(2_540_000), 10_000_000);
        assert_eq!(e5(-254), -1000);
        let mut r = Record::new_text(vec![("RECORD".into(), b"29".to_vec()), ("LOCATION.X".into(), b"100".to_vec()), ("LOCATION.Y".into(), b"50".to_vec())]);
        move_at(&mut r, pt(2_540_000 / 4, -2_540_000));
        assert_eq!(r.location(), Some((102_500_000, 40_000_000)));
        assert_eq!(r.get_str("LOCATION.X_FRAC").as_deref(), Some("50000"));
        move_at(&mut r, pt(2_540_000 / 4 * 3, 0));
        assert_eq!(r.get("LOCATION.X_FRAC"), None);
        assert_eq!(r.location(), Some((110_000_000, 40_000_000)));
    }
}
