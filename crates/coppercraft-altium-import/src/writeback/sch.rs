//! SchDoc write-back: the same diff as for boards. The original sheet is imported again as a
//! reference, every item is matched with its twin by record index, and only the fields that
//! differ are written into the original `/FileHeader` records.
//!
//! Written back: parts moved, turned or mirrored (with every record they own), designator and
//! parameter values, wires and buses (vertices), junctions, no-ERC marks, bus entries, net labels,
//! power ports, ports, free texts (position, text, orientation), the font of net labels, texts and
//! text frames (the sheet's font table gains an entry when none matches), moved text frames and sheet
//! symbols (position, size, name, file and their entries). New objects are copies of one of their
//! kind already on the sheet (a new part copies a part with the same symbol) with fresh unique
//! ids, or written as on a new sheet when there is none; deleted objects go with everything they own, and OWNERINDEX is renumbered.

use super::new::added::{Added, fits};
use super::{Report, fmt_float, letters, older};
use coppercraft_altium::sch::{Record, RecordType as T, SchDoc};
use coppercraft_model::geom::Point;
use coppercraft_model::sch::{Component, Item, Kind, PortIo, PowerStyle, SheetSymbol, Side, Sheet};
use coppercraft_model::{Origin, Param, Project};
use std::collections::{BTreeMap, BTreeSet};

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

fn set_at(r: &mut Record, p: Point) {
    set_coord(r, "LOCATION.X", e5(p.x));
    set_coord(r, "LOCATION.Y", e5(p.y));
}

/// Kinds that always have a location and a corner, even when Altium left a zero one out.
fn has_at(k: Option<T>) -> bool {
    matches!(
        k,
        Some(
            T::Component
                | T::Pin
                | T::Label
                | T::Designator
                | T::Line
                | T::Rectangle
                | T::RoundRect
                | T::Arc
                | T::EllipticalArc
                | T::Ellipse
                | T::Piechart
                | T::Image
                | T::TextFrame
                | T::Note
                | T::SheetSymbol
        )
    )
}

fn has_corner(k: Option<T>) -> bool {
    matches!(k, Some(T::Line | T::Rectangle | T::RoundRect | T::Image | T::TextFrame | T::Note))
}

/// Move every point of a record (a sheet symbol or one of its children) by `d`.
fn move_all(r: &mut Record, d: Point) {
    let k = r.kind();
    for (x, y, always) in [("LOCATION.X", "LOCATION.Y", has_at(k)), ("CORNER.X", "CORNER.Y", has_corner(k))] {
        if always || r.coord(x).is_some() || r.coord(y).is_some() {
            move_pair(r, x, y, d);
        }
    }
    for i in 1..=r.count("LOCATIONCOUNT") {
        move_pair(r, &format!("X{i}"), &format!("Y{i}"), d);
    }
}

fn norm(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if (a - 360.0).abs() < 1e-9 { 0.0 } else { a }
}

/// An angle as Altium's ORIENTATION (quarter turns).
fn quarter(a: f64) -> Result<i64, &'static str> {
    let q = a.rem_euclid(360.0) / 90.0;
    if (q - q.round()).abs() > 1e-6 {
        return Err("angles other than quarter turns");
    }
    Ok(q.round() as i64 % 4)
}

/// A wire's or bus's width and colour, as Altium's LINEWIDTH and COLOR (BGR).
fn set_line_style(r: &mut Record, style: &coppercraft_model::sch::LineStyle, bus: bool) {
    let (width, color) = crate::sch::line_fields(style, if bus { crate::sch::BUS_WIDTH } else { crate::sch::WIRE_WIDTH });
    set_int(r, "LINEWIDTH", width);
    set_int(r, "COLOR", color);
}

/// Set a whole-number field, leaving it out when zero as Altium does.
fn set_int(r: &mut Record, key: &str, v: i64) {
    if r.get_i64(key).unwrap_or(0) != v {
        if v == 0 { r.remove(key) } else { r.set(key, v.to_string()) }
    }
}

fn set_orientation(r: &mut Record, was: f64, now: f64) -> Result<(), &'static str> {
    if quarter(was)? != quarter(now)? {
        set_int(r, "ORIENTATION", quarter(now)?);
    }
    Ok(())
}

fn set_angle(r: &mut Record, key: &str, v: f64) {
    let old = r.get_str(key);
    if (old.as_deref().and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0) - v).abs() < 1e-9 {
        return;
    }
    if v == 0.0 { r.remove(key) } else { r.set(key, fmt_float(v, old.as_deref().unwrap_or(""))) }
}

fn set_flag(r: &mut Record, key: &str, on: bool) {
    if r.get_bool(key).unwrap_or(false) != on {
        if on { r.set(key, "T") } else { r.remove(key) }
    }
}

/// Set a text, unless it holds the record separator or a line break.
fn put_text(r: &mut Record, key: &str, now: &str) -> Result<(), &'static str> {
    if now.contains(|c: char| c == '|' || c.is_control()) {
        return Err("texts with a | or a line break in them");
    }
    r.set_text(key, now);
    Ok(())
}

fn set_text(r: &mut Record, key: &str, was: &str, now: &str) -> Result<(), &'static str> {
    if was != now { put_text(r, key, now) } else { Ok(()) }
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

/// The records owned by `i`, at any depth, in file order.
fn descendants(kids: &[Vec<usize>], i: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut todo = vec![i];
    while let Some(k) = todo.pop() {
        for &c in kids.get(k).map(Vec::as_slice).unwrap_or(&[]) {
            if !out.contains(&c) && c != i {
                out.push(c);
                todo.push(c);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A part's placement in 1/100000 mil: mirror left to right, then quarter turns, then move.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame5 {
    at: (i64, i64),
    q: i64,
    mirror: bool,
}

fn turn((x, y): (i64, i64), q: i64) -> (i64, i64) {
    match q.rem_euclid(4) {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    }
}

impl Frame5 {
    fn of(r: &Record, rotation: f64, mirror: bool) -> Result<Frame5, &'static str> {
        Ok(Frame5 { at: (r.coord("LOCATION.X").unwrap_or(0), r.coord("LOCATION.Y").unwrap_or(0)), q: quarter(rotation)?, mirror })
    }
    fn moved(&self, d: Point, rotation: f64, mirror: bool) -> Result<Frame5, &'static str> {
        Ok(Frame5 { at: (self.at.0 + e5(d.x), self.at.1 + e5(d.y)), q: quarter(rotation)?, mirror })
    }
    fn unapply(&self, p: (i64, i64)) -> (i64, i64) {
        let (x, y) = turn((p.0 - self.at.0, p.1 - self.at.1), -self.q);
        if self.mirror { (-x, y) } else { (x, y) }
    }
    fn apply(&self, p: (i64, i64)) -> (i64, i64) {
        let (x, y) = turn(if self.mirror { (-p.0, p.1) } else { p }, self.q);
        (x + self.at.0, y + self.at.1)
    }
    /// A sheet angle in the part's own frame, as the import reads it.
    fn to_frame(&self, a: f64) -> f64 {
        let d = a - self.q as f64 * 90.0;
        if self.mirror { 180.0 - d } else { d }
    }
    fn to_sheet(&self, f: f64) -> f64 {
        (if self.mirror { 180.0 - f } else { f }) + self.q as f64 * 90.0
    }
    fn swaps(&self) -> bool {
        self.q % 2 != 0
    }
}

fn swap_coords(r: &mut Record, a: &str, b: &str, b_defaults_to_a: bool) {
    let x = r.coord(a).unwrap_or(0);
    let y = r.coord(b).unwrap_or(if b_defaults_to_a { x } else { 0 });
    if x != y {
        set_coord(r, a, y);
        set_coord(r, b, x);
    }
}

/// Re-place one record of a part (stored in sheet space) from part frame `o` to `n`.
fn place(r: &mut Record, o: &Frame5, n: &Frame5) {
    let k = r.kind();
    let map = |r: &mut Record, x: &str, y: &str| {
        let p = (r.coord(x).unwrap_or(0), r.coord(y).unwrap_or(0));
        let q = n.apply(o.unapply(p));
        if q.0 != p.0 {
            set_coord(r, x, q.0);
        }
        if q.1 != p.1 {
            set_coord(r, y, q.1);
        }
    };
    for (x, y, always) in [("LOCATION.X", "LOCATION.Y", has_at(k)), ("CORNER.X", "CORNER.Y", has_corner(k))] {
        if always || r.coord(x).is_some() || r.coord(y).is_some() {
            map(r, x, y);
        }
    }
    for i in 1..=r.count("LOCATIONCOUNT") {
        map(r, &format!("X{i}"), &format!("Y{i}"));
    }
    if (o.q, o.mirror) == (n.q, n.mirror) {
        return;
    }
    let t = |a: f64| n.to_sheet(o.to_frame(a));
    let tq = |q: i64| (t(q as f64 * 90.0) / 90.0).round().rem_euclid(4.0) as i64;
    match k {
        Some(T::Pin) => {
            let c = r.get_i64("PINCONGLOMERATE").unwrap_or(0);
            set_int(r, "PINCONGLOMERATE", (c & !3) | tq(c & 3));
        }
        Some(T::Designator | T::Parameter) => {
            let q = r.get_i64("ORIENTATION").unwrap_or(0);
            set_int(r, "ORIENTATION", tq(q));
        }
        // Graphic text turns with the part but is never mirrored.
        Some(T::Label) => {
            let q = r.get_i64("ORIENTATION").unwrap_or(0);
            set_int(r, "ORIENTATION", (q - o.q + n.q).rem_euclid(4));
        }
        Some(T::Arc | T::EllipticalArc | T::Piechart) => {
            let (s, e) = (r.get_f64("STARTANGLE").unwrap_or(0.0), r.get_f64("ENDANGLE").unwrap_or(0.0));
            let span = e - s;
            // Mirrored, the arc runs the other way: its end becomes its start.
            let ns = norm(t(if o.mirror != n.mirror { e } else { s }));
            let ne = if span != 0.0 && span.rem_euclid(360.0) == 0.0 { ns + 360.0 } else { norm(ns + span) };
            set_angle(r, "STARTANGLE", ns);
            set_angle(r, "ENDANGLE", ne);
            if k == Some(T::EllipticalArc) && o.swaps() != n.swaps() {
                swap_coords(r, "RADIUS", "SECONDARYRADIUS", true);
            }
        }
        Some(T::RoundRect) if o.swaps() != n.swaps() => swap_coords(r, "CORNERXRADIUS", "CORNERYRADIUS", false),
        Some(T::Ellipse) if o.swaps() != n.swaps() => swap_coords(r, "RADIUS", "SECONDARYRADIUS", true),
        _ => {}
    }
}

/// Re-place part `i` and every record it owns; false when it has binary records.
fn place_part(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, o: &Frame5, n: &Frame5) -> Result<(), &'static str> {
    if o == n {
        return Ok(());
    }
    let mut owned = descendants(kids, i);
    if owned.iter().any(|&k| !doc.objects()[k].is_text()) {
        return Err(UNLIKE[1]);
    }
    owned.push(i);
    for k in owned {
        place(&mut doc.objects_mut()[k], o, n);
    }
    let r = &mut doc.objects_mut()[i];
    set_int(r, "ORIENTATION", n.q);
    set_flag(r, "ISMIRRORED", n.mirror);
    Ok(())
}

/// Whether `p` is an Altium parameter, not one of CopperCraft's own (label places, a chosen
/// footprint), which Altium has no record for and which never stop a part being written. Only
/// the names CopperCraft writes: an Altium sheet may have its own that start with `_`.
fn altium_param(p: &&Param) -> bool {
    use coppercraft_model::part_text::{COMMENT_TEXT, DESIGNATOR_TEXT};
    use coppercraft_model::sch::{COMMENT_OFFSET, DESIGNATOR_OFFSET};
    ![DESIGNATOR_OFFSET, COMMENT_OFFSET, DESIGNATOR_TEXT, COMMENT_TEXT, "_Footprint", "_FootprintName"].contains(&p.name.as_str())
}

/// What of `b`'s own parameters the SchDoc cannot take, so the export has to say so.
fn unwritten(a: Option<&Component>, b: &Component) -> Vec<&'static str> {
    let differs = |name: &str| coppercraft_model::param(&b.params, name) != a.and_then(|a| coppercraft_model::param(&a.params, name));
    let mut out = vec![];
    if differs(coppercraft_model::sch::DESIGNATOR_OFFSET) || differs(coppercraft_model::sch::COMMENT_OFFSET) {
        out.push("where its designator or comment text was moved to");
    }
    if differs(coppercraft_model::part_text::DESIGNATOR_TEXT) || differs(coppercraft_model::part_text::COMMENT_TEXT) {
        out.push("the place, rotation, font or size set on its designator or comment text");
    }
    if differs("_Footprint") || differs("_FootprintName") {
        out.push("the footprint chosen for it");
    }
    out
}

/// The project part `b` was imported before pins kept their Connect To net and symbols their other
/// display modes, or placed from a library without them: Altium's own copy keeps them, so they are
/// no difference.
fn without_unread(a: &Component, b: &Component) -> Component {
    let mut a = a.clone();
    if b.symbol.modes.is_none() {
        a.symbol.modes = None;
    }
    for (p, q) in a.symbol.pins.iter_mut().zip(&b.symbol.pins).filter(|(_, q)| q.hidden_net.is_none()) {
        p.hidden_net.clone_from(&q.hidden_net);
    }
    a
}

/// The names of a part's Altium parameters, in order.
fn names(c: &Component) -> impl Iterator<Item = &String> {
    c.params.iter().filter(altium_param).map(|p| &p.name)
}

/// `b` is `a` with only its placement, designator, parameters, unique id and CopperCraft's own
/// parameters (with the footprint list a footprint choice rewrites) changed.
fn same_part(a: &Component, b: &Component) -> bool {
    let mut same = without_unread(a, b);
    same.attrs = b.attrs.clone();
    same.placement = b.placement;
    same.designator.clone_from(&b.designator);
    same.unique_id.clone_from(&b.unique_id);
    if unwritten(Some(a), b).contains(&"the footprint chosen for it") {
        same.footprints.clone_from(&b.footprints);
    }
    same.params.clone_from(&b.params);
    &same == b
}

/// Write designator and parameter values of part `i` that differ from `a`'s. What could not be
/// written goes to `left`.
fn part_texts(doc: &mut SchDoc, i: usize, a: &Component, b: &Component, left: &mut Vec<&'static str>) {
    if a.designator != b.designator {
        left.extend(match doc.designator_record(i) {
            Some(k) => put_text(&mut doc.objects_mut()[k], "TEXT", &b.designator).err(),
            None => Some("designators of parts without a designator record"),
        });
    }
    let mut pairs: Vec<(&Param, &Param)> = vec![];
    if names(a).eq(names(b)) {
        pairs.extend(a.params.iter().filter(altium_param).zip(b.params.iter().filter(altium_param)));
    } else {
        left.push("added, deleted and renamed parameters");
        pairs.extend(b.params.iter().filter(altium_param).filter_map(|q| Some((a.params.iter().find(|p| p.name == q.name)?, q))));
    }
    for (p, q) in pairs.into_iter().filter(|(p, q)| p.value != q.value) {
        let k = doc.children(i).find(|&k| doc.objects()[k].kind() == Some(T::Parameter) && doc.objects()[k].get_str("NAME").is_some_and(|n| n.eq_ignore_ascii_case(&p.name)));
        left.extend(match k {
            Some(k) => put_text(&mut doc.objects_mut()[k], "TEXT", &q.value).err(),
            None => Some("parameters the part does not store"),
        });
    }
}

/// Write a part's Type. A sheet imported before the Type was read has Standard for every part, so
/// going back to Standard is refused: it would wipe a type set in Altium.
fn put_part_type(r: &mut Record, kind: coppercraft_model::sch::PartType) -> Result<(), &'static str> {
    let (key, n) = crate::part_type::field(kind)?.ok_or("part Types set back to Standard (set the Type the part has in Altium, or make it Standard there)")?;
    crate::part_type::FIELDS.iter().for_each(|f| r.remove(f));
    r.set(key, n.to_string().into_bytes());
    Ok(())
}

/// Write what changed of part `i` from `a` to `b`: all that can be, as its wires are written where
/// they now are. Returns what could not be written, and whether the part is where `b` has it.
pub(super) fn component(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, a: &Component, b: &Component) -> (Vec<&'static str>, bool) {
    let mut left = vec![];
    // A Design Item ID set on the part is written. An empty one leaves the record's own alone:
    // a sheet imported before the ID was read has none, and must not wipe Altium's.
    if !b.attrs.design_item_id.is_empty() && b.design_item_id() != a.design_item_id() {
        left.extend(put_text(&mut doc.objects_mut()[i], "DESIGNITEMID", b.design_item_id()).err());
    }
    if a.attrs.kind != b.attrs.kind {
        left.extend(put_part_type(&mut doc.objects_mut()[i], b.attrs.kind).err());
    }
    let same = coppercraft_model::sch::PartAttrs { design_item_id: b.attrs.design_item_id.clone(), kind: b.attrs.kind, ..a.attrs.clone() };
    if same != b.attrs {
        left.push("part locks (unlock them, or edit the SchDoc in Altium)");
    }
    if !same_part(a, b) {
        left.push("part symbols, footprints and descriptions");
    }
    let o = Frame5::of(&doc.objects()[i], a.placement.rotation, a.placement.mirror);
    let placed = o.and_then(|o| place_part(doc, kids, i, &o, &o.moved(b.placement.at - a.placement.at, b.placement.rotation, b.placement.mirror)?));
    let there = placed.is_ok() || a.placement == b.placement;
    if a.placement != b.placement {
        left.extend(placed.err());
    }
    part_texts(doc, i, a, b, &mut left);
    left.dedup();
    (left, there)
}

const IO: [PortIo; 4] = [PortIo::Unspecified, PortIo::Output, PortIo::Input, PortIo::Bidirectional];
const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];
const STYLES: [PowerStyle; 11] = PowerStyle::ALL;

fn index_of<X: PartialEq>(all: &[X], x: &X) -> i64 {
    all.iter().position(|y| y == x).unwrap_or(0) as i64
}

fn sheet_symbol(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, a: &SheetSymbol, b: &SheetSymbol) -> Result<(), &'static str> {
    if a.entries.len() != b.entries.len() {
        return Err("added or removed sheet entries");
    }
    let mut owned = descendants(kids, i);
    if owned.iter().any(|&k| !doc.objects()[k].is_text()) {
        return Err("sheet symbols with binary records");
    }
    let d = b.at - a.at;
    if d != Point::ZERO {
        owned.push(i);
        for &k in &owned {
            move_all(&mut doc.objects_mut()[k], d);
        }
    }
    let r = &mut doc.objects_mut()[i];
    for (key, was, now) in [("XSIZE", a.size.x, b.size.x), ("YSIZE", a.size.y, b.size.y)] {
        shift(r, key, e5(now) - e5(was));
    }
    let child = |doc: &SchDoc, t: T| kids[i].iter().copied().find(|&k| doc.objects()[k].kind() == Some(t));
    for (t, was, now) in [(T::SheetName, &a.name, &b.name), (T::FileName, &a.file, &b.file)] {
        if was != now {
            let k = child(doc, t).ok_or("sheet symbols without a name or file record")?;
            put_text(&mut doc.objects_mut()[k], "TEXT", now)?;
        }
    }
    let entries: Vec<usize> = kids[i].iter().copied().filter(|&k| doc.objects()[k].kind() == Some(T::SheetEntry)).collect();
    for ((&k, p), q) in entries.iter().zip(&a.entries).zip(&b.entries) {
        let r = &mut doc.objects_mut()[k];
        set_text(r, "NAME", &p.name, &q.name)?;
        if p.io != q.io {
            set_int(r, "IOTYPE", index_of(&IO, &q.io));
        }
        if p.side != q.side {
            set_int(r, "SIDE", index_of(&SIDES, &q.side));
        }
        if p.offset != q.offset {
            // 100 mil steps and millionths of a step.
            const STEP: i64 = 2_540_000;
            set_int(r, "DISTANCEFROMTOP", q.offset.div_euclid(STEP));
            set_int(r, "DISTANCEFROMTOP_FRAC1", (q.offset.rem_euclid(STEP) * 100 + 127) / 254);
        }
    }
    Ok(())
}

/// Write the border and fill colours of a port that differ from those its record has.
fn port_colours(r: &mut Record, was: &coppercraft_model::sch::Style, now: &coppercraft_model::sch::Style) {
    for (key, usual, was, now) in [("COLOR", super::PORT_LINE, was.color, now.color), ("AREACOLOR", super::PORT_FILL, was.fill, now.fill)] {
        if was != now {
            set_int(r, key, now.map_or(usual, |c| i64::from(crate::sch::rgb(c.into()))));
        }
    }
}

/// The record colour of a port's name.
pub(super) fn port_text(p: &coppercraft_model::sch::Port) -> i64 {
    p.text_color.map_or(super::PORT_LINE, |c| i64::from(crate::sch::rgb(c.into())))
}

/// Whether an edit changed a font that [`write_item`] does not write.
fn font_changed(was: &Kind, now: &Kind) -> bool {
    match (was, now) {
        (Kind::PowerPort(a), Kind::PowerPort(b)) => a.font != b.font,
        (Kind::Port(a), Kind::Port(b)) => a.font != b.font,
        (Kind::SheetSymbol(a), Kind::SheetSymbol(b)) => a.name_font != b.name_font || a.file_font != b.file_font || a.entries.iter().zip(&b.entries).any(|(p, q)| p.font != q.font),
        _ => false,
    }
}

/// What of a sheet Altium's file does not get in full.
pub(super) fn sheet_warnings(file: &str, sheet: &Sheet) -> Vec<String> {
    off_sheet_warning(file, sheet).into_iter().chain(typed_parameter_warning(file, sheet)).collect()
}

/// The texts of `items`, all new in the file, that hold a `|`, which ends a value in Altium's
/// records: they are written with a `?`.
pub(super) fn bar_warning<'a>(file: &str, items: impl Iterator<Item = &'a Item>) -> Option<String> {
    let has = items.filter(|i| serde_json::to_string(&i.kind).is_ok_and(|s| s.contains('|')));
    let mut names: Vec<&str> = has.map(|i| if let Kind::Component(c) = &i.kind { c.designator.as_str() } else { i.kind.title() }).collect();
    names.sort_unstable();
    names.dedup();
    (!names.is_empty()).then(|| format!("{file}: {} has a | in its texts, which Altium's records cannot hold: it was written as ?", names.join(", ")))
}

/// Parameters go out as text: where a SchDoc keeps their type is not known.
fn typed_parameter_warning(file: &str, sheet: &Sheet) -> Option<String> {
    let mut names: Vec<&str> = sheet.items.iter().filter_map(|i| if let Kind::ParameterSet(p) = &i.kind { Some(p.types.keys().map(String::as_str)) } else { None }).flatten().collect();
    names.sort_unstable();
    names.dedup();
    (!names.is_empty()).then(|| format!("{file}: parameter {} is written without its type, so Altium has it as a String: set the type there in the directive's Properties", names.join(", ")))
}

/// Altium's off sheet connectors are not written: they go out as Unspecified ports, and Unspecified
/// sheet entries. Names them.
fn off_sheet_warning(file: &str, sheet: &Sheet) -> Option<String> {
    let mut names: Vec<&str> = sheet.items.iter().flat_map(|i| match &i.kind {
        Kind::Port(p) if p.io == PortIo::OffSheet => vec![p.name.as_str()],
        Kind::SheetSymbol(s) => s.entries.iter().filter(|e| e.io == PortIo::OffSheet).map(|e| e.name.as_str()).collect(),
        _ => vec![],
    }).collect();
    names.sort_unstable();
    names.dedup();
    (!names.is_empty()).then(|| format!("{file}: off-sheet connector {} is written as an Unspecified port, so Altium may not join it across sheets: replace it in Altium with an Off Sheet Connector", names.join(", ")))
}

/// Write a text frame's or note's changes into its record.
fn text_frame(r: &mut Record, a: &coppercraft_model::sch::TextFrame, b: &coppercraft_model::sch::TextFrame) -> Result<(), &'static str> {
    if (a.size, a.note, &a.font, a.style.underline) != (b.size, b.note, &b.font, b.style.underline) {
        return Err("text frame sizes, fonts and note status");
    }
    if a.style.collapsed != b.style.collapsed {
        set_flag(r, "COLLAPSED", b.style.collapsed);
    }
    move_at(r, b.a - a.a);
    move_pair(r, "CORNER.X", "CORNER.Y", b.b - a.b);
    if a.color != b.color {
        match b.color {
            Some(c) => r.set("TEXTCOLOR", crate::sch::rgb(c.into()).to_string()),
            None => r.remove("TEXTCOLOR"),
        }
    }
    if a.style.align != b.style.align {
        set_int(r, "ALIGNMENT", crate::sch::align_code(b.style.align));
    }
    for (key, was, now) in [("COLOR", a.style.border_color, b.style.border_color), ("AREACOLOR", a.style.fill_color, b.style.fill_color)] {
        if let Some(c) = now.filter(|_| was != now) {
            r.set(key, crate::sch::rgb(c.into()).to_string());
        }
    }
    if a.style.no_wrap != b.style.no_wrap {
        set_flag(r, "WORDWRAP", !b.style.no_wrap);
    }
    set_text(r, "TEXT", &a.text.replace('\n', "~1"), &b.text.replace('\n', "~1"))?;
    set_text(r, "AUTHOR", &a.author, &b.author)?;
    set_flag(r, "SHOWBORDER", b.border);
    set_flag(r, "ISSOLID", b.fill);
    Ok(())
}

/// Write one item's changes into record `i`; the error names what could not be written.
pub(super) fn write_item(doc: &mut SchDoc, kids: &[Vec<usize>], i: usize, was: &Kind, now: &Kind) -> Result<(), &'static str> {
    if let (Kind::SheetSymbol(a), Kind::SheetSymbol(b)) = (was, now) {
        return sheet_symbol(doc, kids, i, a, b);
    }
    let r = &mut doc.objects_mut()[i];
    if !r.is_text() {
        return Err("binary records");
    }
    match (was, now) {
        (Kind::Wire { points: a, style: sa }, Kind::Wire { points: b, style: sb }) | (Kind::Bus { points: a, style: sa }, Kind::Bus { points: b, style: sb }) => {
            if b.len() < 2 {
                return Err("wires with fewer than two points");
            }
            set_vertices(r, a, b);
            if sa != sb {
                set_line_style(r, sb, matches!(now, Kind::Bus { .. }));
            }
        }
        (Kind::Junction { at: a }, Kind::Junction { at: b }) | (Kind::NoErc { at: a, violation: None }, Kind::NoErc { at: b, violation: None }) => move_at(r, *b - *a),
        (Kind::BusEntry { a, b }, Kind::BusEntry { a: c, b: d }) | (Kind::CompileMask { a, b }, Kind::CompileMask { a: c, b: d }) => {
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
            if a.justify != b.justify {
                set_int(r, "JUSTIFICATION", super::new::justification(b.justify));
            }
        }
        (Kind::PowerPort(a), Kind::PowerPort(b)) => {
            if a.label != b.label {
                return Err("power port label offsets");
            }
            move_at(r, b.at - a.at);
            set_text(r, "TEXT", &a.net, &b.net)?;
            set_orientation(r, a.angle, b.angle)?;
            if a.style != b.style {
                set_int(r, "STYLE", index_of(&STYLES, &b.style));
            }
            if a.show_net != b.show_net {
                r.set("SHOWNETNAME", if b.show_net { "T" } else { "F" });
            }
        }
        (Kind::Port(a), Kind::Port(b)) => {
            if (a.width, a.height, a.vertical, a.style, a.align) != (b.width, b.height, b.vertical, b.style, b.align) {
                return Err("port sizes and styles");
            }
            move_at(r, b.at - a.at);
            set_text(r, "NAME", &a.name, &b.name)?;
            if a.io != b.io {
                set_int(r, "IOTYPE", index_of(&IO, &b.io));
            }
            if a.text_color != b.text_color {
                set_int(r, "TEXTCOLOR", port_text(b));
            }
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
        (Kind::TextFrame(a), Kind::TextFrame(b)) => text_frame(r, a, b)?,
        (Kind::Image(a), Kind::Image(b)) if a.hash == b.hash => {
            set_at(r, Point { x: b.a.x.min(b.b.x), y: b.a.y.min(b.b.y) });
            set_coord(r, "CORNER.X", e5(b.a.x.max(b.b.x)));
            set_coord(r, "CORNER.Y", e5(b.a.y.max(b.b.y)));
            set_flag(r, "KEEPASPECT", b.keep_aspect);
            set_flag(r, "BORDERON", b.border);
        }
        (Kind::Image(_), Kind::Image(_)) => return Err("replaced pictures"),
        (Kind::Shape(_), Kind::Shape(_)) => return Err("sheet graphics"),
        (Kind::ParameterSet(_), Kind::ParameterSet(_)) => return Err("moved or changed net classes and other net parameters (directives)"),
        (Kind::Blanket(_), Kind::Blanket(_)) => return Err("blankets"),
        _ => return Err("objects that changed kind"),
    }
    match (was, now) {
        (Kind::NetLabel(a), Kind::NetLabel(b)) if a.font != b.font => set_font(doc, i, &b.font),
        (Kind::Text(a), Kind::Text(b)) if a.font != b.font => set_font(doc, i, &b.font),
        _ => Ok(()),
    }
}

/// The name Altium knows a bundled family by: Liberation Sans has Arial's metrics, and Windows
/// has no JetBrains Mono.
pub(super) fn altium_family(family: &str) -> &str {
    match family {
        "Liberation Sans" => "Arial",
        "JetBrains Mono" => "Courier New",
        f => f,
    }
}

/// Point object `i` (a net label, label or text frame) at the sheet's font entry for `font`, at
/// the size and rotation its own entry has. An entry whose name maps to the same family keeps
/// its name (an Arial text made bold stays Arial). With no matching entry the table (on the
/// sheet record, object 0) gains one. The schematic default is Altium's Times New Roman.
pub(super) fn set_font(doc: &mut SchDoc, i: usize, font: &coppercraft_model::pcb::TextFont) -> Result<(), &'static str> {
    use coppercraft_model::pcb::TextFont;
    let sheet = doc.objects().first().filter(|r| r.kind() == Some(T::Sheet) && r.is_text()).ok_or("sheets without a font table")?;
    let count = sheet.count("FONTIDCOUNT");
    let cur = doc.objects()[i].get_i64("FONTID").unwrap_or(1).clamp(1, count.max(1));
    let field = |k: &str, j: i64| sheet.get_str(&format!("{k}{j}")).unwrap_or_default();
    let flag = |k: &str, j: i64| sheet.get_bool(&format!("{k}{j}")).unwrap_or(false);
    let cur_name = field("FONTNAME", cur);
    let (name, bold, italic) = match font {
        TextFont::Stroke | TextFont::StrokeAltium => ("Times New Roman".to_string(), false, false),
        TextFont::TrueType { family, bold, italic } if crate::family_of(&cur_name) == family.as_str() && !cur_name.is_empty() => (cur_name.clone(), *bold, *italic),
        TextFont::TrueType { family, bold, italic } => (altium_family(family).to_string(), *bold, *italic),
    };
    let same_cell = |j: i64| ["SIZE", "ROTATION", "UNDERLINE", "STRIKEOUT"].iter().all(|k| field(k, j) == field(k, cur));
    let found = (1..=count).find(|&j| same_cell(j) && field("FONTNAME", j).eq_ignore_ascii_case(&name) && flag("BOLD", j) == bold && flag("ITALIC", j) == italic);
    let id = match found {
        Some(j) => j,
        None => {
            let j = count + 1;
            let copy: Vec<(String, String)> = ["SIZE", "ROTATION", "UNDERLINE", "STRIKEOUT"].iter().filter(|k| !field(k, cur).is_empty()).map(|k| (format!("{k}{j}"), field(k, cur))).collect();
            let sheet = &mut doc.objects_mut()[0];
            for (k, v) in copy {
                sheet.set(&k, v);
            }
            sheet.set(&format!("FONTNAME{j}"), name);
            for (k, on) in [("BOLD", bold), ("ITALIC", italic)] {
                if on {
                    sheet.set(&format!("{k}{j}"), "T");
                }
            }
            sheet.set("FONTIDCOUNT", j.to_string());
            j
        }
    };
    if id != cur || doc.objects()[i].get("FONTID").is_none() {
        doc.objects_mut()[i].set("FONTID", id.to_string());
    }
    Ok(())
}

/// Every unique id in the file.
fn unique_ids(doc: &SchDoc) -> BTreeSet<String> {
    doc.header.records.iter().chain(doc.additional.iter().flat_map(|a| &a.records)).filter_map(|r| r.get_str("UNIQUEID")).collect()
}

/// A copy of a record as a new object: its own unique id, and no index in the sheet (Altium
/// numbers it on load).
fn fresh(r: &mut Record, ids: &mut BTreeSet<String>, seed: &str) {
    r.remove("INDEXINSHEET");
    if r.get("UNIQUEID").is_some() {
        let id = (0..).map(|k| letters(seed, k)).find(|id| !ids.contains(id)).unwrap_or_default();
        ids.insert(id.clone());
        r.set("UNIQUEID", id);
    }
}

/// Drop every point field of a record, before writing the new object's own.
fn clear_points(r: &mut Record) {
    let keys: Vec<String> = r
        .fields()
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| {
            let u = k.to_ascii_uppercase();
            let base = u.trim_end_matches("_FRAC");
            base.starts_with("LOCATION") || base.starts_with("CORNER.") || ((base.starts_with('X') || base.starts_with('Y')) && base.len() > 1 && base[1..].bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    for k in keys {
        r.remove(&k);
    }
}

/// Whether `t` (a reference item) can be the pattern for new item `k`: same kind and look.
fn pattern(t: &Kind, k: &Kind) -> bool {
    match (t, k) {
        (Kind::NetLabel(a), Kind::NetLabel(b)) => a.size == b.size,
        (Kind::PowerPort(a), Kind::PowerPort(b)) => a.style == b.style,
        (Kind::Port(a), Kind::Port(b)) => a.vertical == b.vertical,
        (Kind::Text(a), Kind::Text(b)) => (a.size, a.justify) == (b.size, b.justify),
        (Kind::TextFrame(a), Kind::TextFrame(b)) => (a.size, a.note, a.style.underline) == (b.size, b.note, b.style.underline),
        _ => std::mem::discriminant(t) == std::mem::discriminant(k),
    }
}

/// Why [`add`] can find nothing on the sheet to copy: such an object is written as on a new sheet.
const UNLIKE: [&str; 4] = ["new parts unlike every part already on the sheet", "parts with binary records", "new objects of a kind or look the sheet has none of to copy", "new objects of this kind"];

/// Append new item `it` as a copy of a like object already on the sheet.
/// Pictures added to a sheet: their `Storage` blocks, and the file name each hash went under.
#[derive(Default)]
struct Pictures {
    blocks: Vec<Vec<u8>>,
    named: BTreeMap<String, String>,
}

#[allow(clippy::too_many_arguments)]
fn add(doc: &mut SchDoc, kids: &[Vec<usize>], refs: &[(usize, &Item)], it: &Kind, ids: &mut BTreeSet<String>, seed: &str, images: &BTreeMap<String, Vec<u8>>, pics: &mut Pictures) -> Result<(), &'static str> {
    if let Kind::Image(m) = it {
        let png = images.get(&m.hash).ok_or("pictures missing from the project")?;
        let name = super::new::picture_name(&m.hash);
        let mut r = super::new::picture_record(m, &name);
        fresh(&mut r, ids, seed);
        doc.header.records.push(r);
        if pics.named.insert(m.hash.clone(), name.clone()).is_none() {
            pics.blocks.push(super::new::storage_block(&name, png));
        }
        return Ok(());
    }
    if let Kind::CompileMask { a, b } = it {
        let mut r = super::new::mask_record(*a, *b);
        fresh(&mut r, ids, seed);
        doc.header.records.push(r);
        return Ok(());
    }
    let like = |want: Option<T>| {
        refs.iter().find(|(i, t)| pattern(&t.kind, it) && doc.objects()[*i].is_text() && want.is_none_or(|w| doc.objects()[*i].kind() == Some(w))).map(|(i, _)| *i)
    };
    if let Kind::Component(c) = it {
        let (ti, tc) = refs
            .iter()
            .find_map(|(i, t)| match &t.kind {
                Kind::Component(tc) if same_part(tc, c) => Some((*i, tc)),
                _ => None,
            })
            .ok_or(UNLIKE[0])?;
        let mut tree = vec![ti];
        tree.extend(descendants(kids, ti));
        if tree.iter().any(|&k| !doc.objects()[k].is_text()) {
            return Err(UNLIKE[1]);
        }
        let base = doc.objects().len();
        let at: BTreeMap<usize, usize> = tree.iter().enumerate().map(|(k, &o)| (o, base + k)).collect();
        let o = Frame5::of(&doc.objects()[ti], tc.placement.rotation, tc.placement.mirror)?;
        let n = o.moved(c.placement.at - tc.placement.at, c.placement.rotation, c.placement.mirror)?;
        for (k, &src) in tree.iter().enumerate() {
            let mut r = doc.objects()[src].clone();
            if let Some(&m) = r.owner_index().and_then(|w| at.get(&w)) {
                r.set("OWNERINDEX", m.to_string());
            }
            place(&mut r, &o, &n);
            if k == 0 {
                set_int(&mut r, "ORIENTATION", n.q);
                set_flag(&mut r, "ISMIRRORED", n.mirror);
            }
            fresh(&mut r, ids, &format!("{seed}/{k}"));
            // The board links its part by this id, as a design written from scratch does. Parts of
            // a multi-part component share it.
            if k == 0 && !c.unique_id.is_empty() {
                let id = super::altium_id(&c.unique_id);
                if ids.insert(id.clone()) || c.part_count > 1 {
                    r.set("UNIQUEID", id);
                }
            }
            doc.header.records.push(r);
        }
        let mut left = vec![];
        part_texts(doc, base, tc, c, &mut left);
        return left.first().map_or(Ok(()), |what| Err(*what));
    }
    if matches!(it, Kind::PowerPort(p) if p.label != Point::default()) {
        return Err("power port label offsets");
    }
    let want = matches!(it, Kind::Text(_)).then_some(T::Label);
    let ti = like(want).ok_or(UNLIKE[2])?;
    let mut r = doc.objects()[ti].clone();
    clear_points(&mut r);
    match it {
        Kind::Wire { points, style } | Kind::Bus { points, style } => {
            if points.len() < 2 {
                return Err("wires with fewer than two points");
            }
            set_line_style(&mut r, style, matches!(it, Kind::Bus { .. }));
            r.set("LOCATIONCOUNT", points.len().to_string());
            for (i, p) in points.iter().enumerate() {
                set_coord(&mut r, &format!("X{}", i + 1), e5(p.x));
                set_coord(&mut r, &format!("Y{}", i + 1), e5(p.y));
            }
        }
        Kind::Junction { at } | Kind::NoErc { at, violation: None } => set_at(&mut r, *at),
        Kind::BusEntry { a, b } => {
            set_at(&mut r, *a);
            set_coord(&mut r, "CORNER.X", e5(b.x));
            set_coord(&mut r, "CORNER.Y", e5(b.y));
        }
        Kind::NetLabel(l) => {
            set_at(&mut r, l.at);
            put_text(&mut r, "TEXT", &l.text)?;
            set_int(&mut r, "ORIENTATION", quarter(l.angle)?);
            set_int(&mut r, "JUSTIFICATION", super::new::justification(l.justify));
        }
        Kind::PowerPort(p) => {
            set_at(&mut r, p.at);
            put_text(&mut r, "TEXT", &p.net)?;
            set_int(&mut r, "ORIENTATION", quarter(p.angle)?);
            r.set("SHOWNETNAME", if p.show_net { "T" } else { "F" });
        }
        Kind::Port(p) => {
            set_at(&mut r, p.at);
            put_text(&mut r, "NAME", &p.name)?;
            set_int(&mut r, "IOTYPE", index_of(&IO, &p.io));
            set_int(&mut r, "STYLE", p.style_code());
            set_int(&mut r, "ALIGNMENT", p.align.code());
            set_int(&mut r, "TEXTCOLOR", port_text(p));
            set_coord(&mut r, "WIDTH", e5(p.width));
            set_coord(&mut r, "HEIGHT", e5(p.height));
        }
        Kind::Text(t) => {
            set_at(&mut r, t.at);
            put_text(&mut r, "TEXT", &t.text)?;
            set_int(&mut r, "ORIENTATION", quarter(t.angle)?);
        }
        Kind::TextFrame(f) => {
            set_at(&mut r, f.a);
            set_coord(&mut r, "CORNER.X", e5(f.b.x));
            set_coord(&mut r, "CORNER.Y", e5(f.b.y));
            put_text(&mut r, "TEXT", &f.text.replace('\n', "~1"))?;
            if f.note {
                put_text(&mut r, "AUTHOR", &f.author)?;
            }
            set_flag(&mut r, "SHOWBORDER", f.border);
            set_flag(&mut r, "ISSOLID", f.fill);
            if let Some(c) = f.color {
                set_int(&mut r, "TEXTCOLOR", i64::from(crate::sch::rgb(c.into())));
            }
            if crate::sch::frame_align(r.get_i64("ALIGNMENT").unwrap_or(0)) != f.style.align {
                set_int(&mut r, "ALIGNMENT", crate::sch::align_code(f.style.align));
            }
            for (key, colour) in [("COLOR", f.style.border_color), ("AREACOLOR", f.style.fill_color)] {
                if let Some(c) = colour {
                    set_int(&mut r, key, i64::from(crate::sch::rgb(c.into())));
                }
            }
            if f.style.no_wrap {
                set_flag(&mut r, "WORDWRAP", false);
            }
            set_flag(&mut r, "COLLAPSED", f.is_collapsed());
        }
        _ => return Err(UNLIKE[3]),
    }
    fresh(&mut r, ids, seed);
    doc.header.records.push(r);
    // The copy has its pattern's font; give it its own.
    let new = doc.objects().len() - 1;
    match (it, &refs.iter().find(|(i, _)| *i == ti).map(|(_, t)| &t.kind)) {
        (Kind::NetLabel(l), Some(Kind::NetLabel(t))) if l.font != t.font => set_font(doc, new, &l.font),
        (Kind::Text(l), Some(Kind::Text(t))) if l.font != t.font => set_font(doc, new, &l.font),
        _ => Ok(()),
    }
}

/// Remove objects `gone` (indices into the objects) and everything they own, renumbering
/// OWNERINDEX. Returns how many records went.
fn delete(doc: &mut SchDoc, kids: &[Vec<usize>], gone: &[usize]) -> usize {
    let mut del: BTreeSet<usize> = BTreeSet::new();
    for &g in gone {
        del.insert(g);
        del.extend(descendants(kids, g));
    }
    let mut k = 0;
    doc.header.records.retain(|_| {
        k += 1;
        k == 1 || !del.contains(&(k - 2))
    });
    for r in doc.objects_mut() {
        if let Some(o) = r.owner_index() {
            let n = o - del.range(..o).count();
            if n != o {
                r.set("OWNERINDEX", n.to_string());
            }
        }
    }
    del.len()
}

/// The warning for a part written without some of CopperCraft's changes to it.
fn left_out(file: &str, c: &Component, what: &[&str]) -> Option<String> {
    (!what.is_empty()).then(|| format!("{file}: part {} was written back, but not {} (Altium's copy keeps its own: change it there)", c.designator, what.join(" or ")))
}

/// Write `sheet` into `doc`, the SchDoc it was imported from. `imported` is the project as that
/// import made it (its name and parameters).
/// Returns the new `Storage` stream when pictures were added (the caller patches it in).
pub(super) fn write_sheet(project: &Project, imported: &Project, sheet: &Sheet, doc: &mut SchDoc, whole: &mut Added, report: &mut Report) -> Option<Vec<u8>> {
    let file = sheet.file.as_str();
    let mut scratch = imported.clone();
    let reference = crate::sch::sheet(&mut scratch, doc, file, &mut vec![]);
    let settings: Vec<&str> = [
        ("sheet parameters", reference.params != sheet.params),
        ("paper size", reference.size != sheet.size),
        ("template", older::template_changed(&reference.template, sheet)),
        ("sheet frame", reference.frame != sheet.frame),
        ("system font", reference.system_font != sheet.system_font),
    ].into_iter().filter(|s| s.1).map(|s| s.0).collect();
    if !settings.is_empty() {
        report.warnings.push(format!("{file}: changes to the {} are not written back to the SchDoc yet: make them in Altium under Document Options", settings.join(", ")));
    }
    report.warnings.extend(sheet_warnings(file, sheet));
    let mut fonts = 0;
    let key = |it: &Item| match &it.origin {
        Some(Origin { file: f, stream, index }) if f == file => Some((stream.clone(), *index as usize)),
        _ => None,
    };
    let old: BTreeMap<(String, usize), &Item> = reference.items.iter().filter_map(|it| Some((key(it)?, &**it))).collect();
    let refs: Vec<(usize, &Item)> = old.iter().filter(|(k, _)| k.0 == "FileHeader").map(|(k, it)| (k.1, *it)).collect();
    let objs = doc.objects();
    let count = objs.len();
    let mut kids: Vec<Vec<usize>> = vec![vec![]; count];
    for (i, r) in objs.iter().enumerate() {
        if let Some(o) = r.owner_index().filter(|&o| o < count) {
            kids[o].push(i);
        }
    }
    let before = doc.header.records.clone();
    let mut seen = BTreeSet::new();
    let mut stuck: BTreeMap<&str, usize> = BTreeMap::new();
    let mut kept = BTreeSet::new();
    let mut ids = unique_ids(doc);
    let mut added = 0;
    let mut pics = Pictures::default();
    // New items that nothing on the sheet is like.
    let mut alone = vec![];
    for (n, it) in sheet.items.iter().enumerate() {
        let Some(k) = key(it) else {
            if it.origin.is_none() {
                let snapshot = doc.header.records.len();
                match add(doc, &kids, &refs, &it.kind, &mut ids, &format!("{file}/new/{n}"), &project.images, &mut pics) {
                    Ok(()) => {
                        added += doc.header.records.len() - snapshot;
                        if matches!(it.kind, Kind::Component(_)) {
                            whole.is_in_file(it.id, &doc.header.records[snapshot]);
                        }
                        match (&it.kind, doc.header.records.last_mut()) {
                            (Kind::Component(c), _) => report.warnings.extend(left_out(file, c, &unwritten(None, c))),
                            // The port it is a copy of may have colours of its own.
                            (Kind::Port(_), Some(r)) => {
                                let copied = crate::sch::port_style(r);
                                port_colours(r, &copied, &it.style);
                            }
                            _ => {}
                        }
                    }
                    Err(what) if UNLIKE.contains(&what) && fits(it) => {
                        doc.header.records.truncate(snapshot);
                        alone.push(n);
                    }
                    Err(what) => {
                        doc.header.records.truncate(snapshot);
                        match &it.kind {
                            Kind::Component(c) => report.warnings.push(format!("{file}: new part {} was not written back ({what} are not written to SchDoc yet), though wires drawn to it were: add it in Altium", c.designator)),
                            _ => *stuck.entry(what).or_default() += 1,
                        }
                    }
                }
            }
            continue;
        };
        let Some(&was) = old.get(&k) else { continue };
        seen.insert(k.clone());
        if matches!(it.kind, Kind::Component(_) | Kind::SheetSymbol(_)) && k.0 == "FileHeader" {
            whole.is_in_file(it.id, &doc.objects()[k.1]);
        }
        let as_read;
        let was = if sheet.imported < crate::sch::LOOKS_REV && k.0 == "FileHeader" {
            as_read = older::as_read(was, it, &doc.objects()[k.1], &mut kept);
            &as_read
        } else {
            was
        };
        // An object's own colour, fill and dash are not written to an existing record yet, but a port's colours are.
        if matches!(it.kind, Kind::Port(_)) && k.0 == "FileHeader" && (was.style.dash, was.style.hollow) == (it.style.dash, it.style.hollow) {
            port_colours(&mut doc.objects_mut()[k.1], &was.style, &it.style);
        } else if was.style != it.style {
            *stuck.entry("colour, fill and line style changes on existing objects").or_default() += 1;
        }
        if was.kind == it.kind {
            continue;
        }
        if font_changed(&was.kind, &it.kind) {
            fonts += 1;
        }
        if k.0 != "FileHeader" {
            *stuck.entry("harness and blanket objects in /Additional").or_default() += 1;
            continue;
        }
        if let (Kind::Port(a), Kind::Port(b)) = (&was.kind, &it.kind)
            && (a.width, a.height, a.vertical, a.style, a.align) != (b.width, b.height, b.vertical, b.style, b.align)
        {
            report.warnings.push(format!("{file}: port {} was not written back (size, style or alignment changed on an existing port, which is not written to SchDoc yet; its other edits, such as a rename, were skipped too). Edit them in Altium, or delete the port and place a new one", a.name));
            continue;
        }
        if let (Kind::Component(a), Kind::Component(b)) = (&was.kind, &it.kind) {
            let (left, there) = component(doc, &kids, k.1, a, b);
            report.warnings.extend(left_out(file, b, &unwritten(Some(a), b)));
            if !left.is_empty() {
                let moved = if there { "" } else { ". It was moved, and its wires are written where it now is, so they may no longer meet it: check it in Altium" };
                report.warnings.push(format!("{file}: not all of part {} was written back ({} are not written to SchDoc yet; its other edits were){moved}", b.designator, left.join(", ")));
            }
            continue;
        }
        let snapshot = doc.header.records.clone();
        if let Err(what) = write_item(doc, &kids, k.1, &was.kind, &it.kind) {
            doc.header.records = snapshot;
            *stuck.entry(what).or_default() += 1;
        }
    }
    if !alone.is_empty() {
        let snapshot = doc.header.records.clone();
        match whole.append(sheet, &alone, doc, &mut ids, report) {
            Ok(n) => {
                added += n;
                report.warnings.extend(bar_warning(file, alone.iter().map(|&n| &*sheet.items[n])));
                let parts = alone.iter().filter_map(|&n| if let Kind::Component(c) = &sheet.items[n].kind { Some(c) } else { None });
                report.warnings.extend(parts.filter_map(|c| left_out(file, c, &unwritten(None, c).into_iter().filter(|w| w.starts_with("the footprint")).collect::<Vec<_>>())));
            }
            Err(e) => {
                doc.header.records = snapshot;
                report.warnings.push(format!("{file}: {} new objects were not written: {e}", alone.len()));
            }
        }
    }
    let (masks, gone): (Vec<usize>, Vec<usize>) = old.iter().filter(|(k, _)| !seen.contains(*k) && k.0 == "FileHeader").map(|(k, _)| k.1).partition(|&i| doc.objects()[i].kind() == Some(T::CompileMask));
    if !masks.is_empty() {
        // A project imported before masks were read has none, and must not wipe Altium's.
        report.warnings.push(format!("{file}: {} compile masks that are not in this project are still in the SchDoc: if you deleted them, delete them in Altium too", masks.len()));
    }
    let harness_gone = old.keys().filter(|k| !seen.contains(*k) && k.0 != "FileHeader").count();
    // Kept records sit first, in their old order, whether or not deletions renumbered them.
    let changed_among = |doc: &SchDoc, del: &BTreeSet<usize>| (0..count).filter(|i| !del.contains(i)).enumerate().filter(|&(n, i)| doc.header.records[n + 1] != before[i + 1]).count();
    // Harness records in /Additional may point at /FileHeader objects: leave the numbering be.
    let owned_elsewhere = doc.additional.as_ref().is_some_and(|a| a.records.iter().any(|r| r.owner_index().is_some()));
    let mut deleted = 0;
    let mut del = BTreeSet::new();
    if !gone.is_empty() && owned_elsewhere {
        *stuck.entry("deletions in sheets with harness definitions").or_default() += gone.len();
    } else {
        del.extend(gone.iter().copied());
        for &g in &gone {
            del.extend(descendants(&kids, g));
        }
        deleted = delete(doc, &kids, &gone);
    }
    let changed = changed_among(doc, &del);
    // The header counts the objects.
    let now = doc.objects().len();
    if now != count && doc.header.records[0].get_i64("WEIGHT") == Some(count as i64) {
        doc.header.records[0].set("WEIGHT", now.to_string());
    }
    for (map, n) in [(&mut report.changed, changed), (&mut report.added, added), (&mut report.deleted, deleted)] {
        if n > 0 {
            *map.entry("FileHeader".into()).or_default() += n;
        }
    }
    report.warnings.extend(older::warning(file, &kept));
    if fonts > 0 {
        report.warnings.push(format!("{file}: changed fonts of power ports, ports, sheet symbols and sheet entries are not written back to the SchDoc yet ({fonts} objects; their other edits were not affected)"));
    }
    for (what, n) in stuck {
        report.warnings.push(format!("{file}: {n} edited objects were not written back ({what} are not written to SchDoc yet)"));
    }
    if harness_gone > 0 {
        report.warnings.push(format!("{file}: {harness_gone} deleted harness or blanket objects are still in the SchDoc"));
    }
    if pics.blocks.is_empty() {
        return None;
    }
    match super::new::storage_stream(doc.compound.stream("/Storage"), &pics.blocks) {
        Ok(data) => Some(data),
        Err(e) => {
            report.warnings.push(format!("{file}: new pictures were not written: {e}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coppercraft_model::geom::{Placement, pt};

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

    #[test]
    fn moving_a_line_adds_no_points_its_count_only_claims() {
        let mut r = Record::from_payload(0, b"|RECORD=6|LOCATIONCOUNT=500|X1=1|Y1=2|X2=3|Y2=4\0".to_vec());
        move_all(&mut r, pt(2_540_000, 0));
        assert_eq!((r.get("X500"), r.vertices()[1]), (None, (13_000_000, 4_000_000)));
    }

    #[test]
    fn part_frames_match_the_model_placement() {
        for (q, mirror) in [(0, false), (1, false), (2, true), (3, true)] {
            let f = Frame5 { at: (5, 7), q, mirror };
            let pl = Placement { at: pt(5, 7), rotation: q as f64 * 90.0, mirror };
            let p = f.apply((3, 1));
            assert_eq!(pt(p.0, p.1), pl.apply(pt(3, 1)));
            assert_eq!(f.unapply(p), (3, 1));
            assert!((norm(f.to_sheet(f.to_frame(30.0))) - 30.0).abs() < 1e-9);
        }
    }

    #[test]
    fn deleting_renumbers_owners() {
        let rec = |kind: &str, owner: Option<usize>| {
            let mut f = vec![("RECORD".to_string(), kind.as_bytes().to_vec())];
            f.extend(owner.map(|o| ("OWNERINDEX".to_string(), o.to_string().into_bytes())));
            Record::new_text(f)
        };
        let mut doc = SchDoc { compound: Default::default(), header: Default::default(), additional: None };
        doc.header.records = vec![rec("0", None), rec("27", None), rec("1", None), rec("2", Some(1)), rec("27", None), rec("1", None), rec("2", Some(4))];
        let kids = vec![vec![], vec![2], vec![], vec![], vec![5], vec![]];
        assert_eq!(delete(&mut doc, &kids, &[0, 1]), 3);
        let owners: Vec<Option<usize>> = doc.objects().iter().map(Record::owner_index).collect();
        assert_eq!(owners, vec![None, None, Some(1)]);
    }
}
