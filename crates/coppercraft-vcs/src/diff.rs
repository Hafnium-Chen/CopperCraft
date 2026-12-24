//! Object-level differences between two projects, matched by stable [`Id`]: what was added,
//! removed or changed, with a one-line summary a person can read ("R1 moved 2.0 mm") and the
//! ids the GUI needs to colour the objects on the canvas. Imported-file origins are ignored.

use coppercraft_model::geom::{Coord, Placement, Point};
use coppercraft_model::pcb::{self, Board, Layer};
use coppercraft_model::sch::{self, Sheet};
use coppercraft_model::{Id, Param, Project};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub change: ChangeKind,
    /// `component`, `track`, `via`, `wire`, `net_label`, `pour`, `net`, `sheet`, `board`...
    pub object: &'static str,
    /// Where it lives: `sheet`, `board` or `project`.
    pub on: &'static str,
    /// The sheet's or board's id (as in the newer project, or the older one if removed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<Id>,
    /// The object's own id, for objects that have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    pub summary: String,
}

/// Everything that differs from `a` (older) to `b` (newer).
pub fn diff(a: &Project, b: &Project) -> Vec<Change> {
    use ChangeKind::*;
    let mut out = vec![];
    {
        let mut push = |change, object, on, doc, id, summary: String| out.push(Change { change, object, on, doc, id, summary });
        if a.name != b.name {
            push(Changed, "project", "project", None, None, format!("project renamed from {} to {}", a.name, b.name));
        }
        for s in params(&a.params, &b.params) {
            push(Changed, "parameter", "project", None, None, format!("project parameter {s}"));
        }
        for (name, c) in by_name(&a.variants, &b.variants, |v| v.name.clone()) {
            push(c, "variant", "project", None, None, format!("variant {name} {}", verb(c)));
        }
        for (name, c) in by_name(&a.libraries, &b.libraries, |l| l.name.clone()) {
            push(c, "library", "project", None, None, format!("library {name} {}", verb(c)));
        }
        for (id, (x, y)) in pair(&a.models, &b.models, |m| m.id) {
            match (x, y) {
                (Some(m), None) => push(Removed, "model", "project", None, Some(id), format!("3D model {} removed", m.name)),
                (None, Some(m)) => push(Added, "model", "project", None, Some(id), format!("3D model {} added", m.name)),
                (Some(x), Some(y)) if x.step != y.step || x.name != y.name => push(Changed, "model", "project", None, Some(id), format!("3D model {} changed", y.name)),
                _ => {}
            }
        }
    }
    for (id, (x, y)) in pair(&a.sheets, &b.sheets, |s| s.id) {
        match (x, y) {
            (Some(s), None) => out.push(doc(Removed, "sheet", "sheet", id, format!("sheet {} removed", s.name))),
            (None, Some(s)) => out.push(doc(Added, "sheet", "sheet", id, format!("sheet {} added", s.name))),
            (Some(x), Some(y)) => sheet(x, y, &mut out),
            _ => {}
        }
    }
    for (id, (x, y)) in pair(&a.boards, &b.boards, |b| b.id) {
        match (x, y) {
            (Some(s), None) => out.push(doc(Removed, "board", "board", id, format!("board {} removed", s.name))),
            (None, Some(s)) => out.push(doc(Added, "board", "board", id, format!("board {} added", s.name))),
            (Some(x), Some(y)) => board(x, y, &mut out),
            _ => {}
        }
    }
    out
}

fn doc(change: ChangeKind, object: &'static str, on: &'static str, id: Id, summary: String) -> Change {
    Change { change, object, on, doc: Some(id), id: None, summary }
}

fn verb(c: ChangeKind) -> &'static str {
    match c {
        ChangeKind::Added => "added",
        ChangeKind::Removed => "removed",
        ChangeKind::Changed => "changed",
    }
}

/// Match two lists by key, in key order.
fn pair<'a, T, K: Ord>(a: &'a [T], b: &'a [T], key: impl Fn(&T) -> K) -> BTreeMap<K, (Option<&'a T>, Option<&'a T>)> {
    let mut m: BTreeMap<K, (Option<&T>, Option<&T>)> = BTreeMap::new();
    for x in a {
        m.entry(key(x)).or_default().0 = Some(x);
    }
    for y in b {
        m.entry(key(y)).or_default().1 = Some(y);
    }
    m
}

/// Named things that were added, removed or changed.
fn by_name<'a, T: PartialEq>(a: &'a [T], b: &'a [T], name: impl Fn(&T) -> String) -> Vec<(String, ChangeKind)> {
    pair(a, b, name)
        .into_iter()
        .filter_map(|(n, (x, y))| match (x, y) {
            (Some(_), None) => Some((n, ChangeKind::Removed)),
            (None, Some(_)) => Some((n, ChangeKind::Added)),
            (Some(x), Some(y)) if x != y => Some((n, ChangeKind::Changed)),
            _ => None,
        })
        .collect()
}

/// Millimetres from nanometres, shortest form with at least one decimal: `2.0`, `0.25`.
pub(crate) fn mm(nm: f64) -> String {
    let s = format!("{:.4}", nm / 1e6);
    let s = s.trim_end_matches('0');
    if s.ends_with('.') { format!("{s}0") } else { s.to_string() }
}

fn dist(a: Point, b: Point) -> f64 {
    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
}

fn at(p: Point) -> String {
    format!("({}, {}) mm", mm(p.x as f64), mm(p.y as f64))
}

fn deg(a: f64) -> String {
    let s = format!("{a:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string() + "\u{b0}"
}

/// `VALUE 10k to 4k7`-style parameter changes.
fn params(a: &[Param], b: &[Param]) -> Vec<String> {
    pair(a, b, |p| p.name.clone())
        .into_iter()
        .filter_map(|(n, (x, y))| match (x, y) {
            (Some(x), None) => Some(format!("{n} removed (was {})", x.value)),
            (None, Some(y)) => Some(format!("{n} set to {}", y.value)),
            (Some(x), Some(y)) if x.value != y.value => Some(format!("{n} {} to {}", x.value, y.value)),
            _ => None,
        })
        .collect()
}

/// A board placement's numbers as shown (Altium's rotation on either side).
fn numbers(p: coppercraft_model::geom::BoardPlacement) -> Placement {
    Placement { at: p.at, rotation: p.rotation, mirror: p.mirror }
}

fn placement(a: &Placement, b: &Placement, flip: (&str, &str), parts: &mut Vec<String>) {
    if a.at != b.at {
        parts.push(format!("moved {} mm", mm(dist(a.at, b.at))));
    }
    if a.rotation != b.rotation {
        parts.push(format!("rotated {} to {}", deg(a.rotation), deg(b.rotation)));
    }
    if a.mirror != b.mirror {
        parts.push((if b.mirror { flip.0 } else { flip.1 }).to_string());
    }
}

/// How a run of points changed: all moved by one offset, or reshaped.
fn points(a: &[Point], b: &[Point], parts: &mut Vec<String>) {
    if a == b {
        return;
    }
    let d = a.first().zip(b.first()).map(|(p, q)| (q.x - p.x, q.y - p.y));
    match d {
        Some((dx, dy)) if a.len() == b.len() && a.iter().zip(b).all(|(p, q)| q.x - p.x == dx && q.y - p.y == dy) => {
            parts.push(format!("moved {} mm", mm((dx as f64).hypot(dy as f64))))
        }
        _ => parts.push("reshaped".into()),
    }
}

fn summary(label: &str, parts: &[String]) -> String {
    if parts.is_empty() { format!("{label} edited") } else { format!("{label} {}", parts.join(", ")) }
}

// ---------------------------------------------------------------- schematic

fn sheet(a: &Sheet, b: &Sheet, out: &mut Vec<Change>) {
    let mut sheet_parts = vec![];
    if a.name != b.name {
        sheet_parts.push(format!("renamed from {} to {}", a.name, b.name));
    }
    if a.size != b.size {
        sheet_parts.push("resized".into());
    }
    sheet_parts.extend(params(&a.params, &b.params).into_iter().map(|p| format!("parameter {p}")));
    if !sheet_parts.is_empty() {
        out.push(doc(ChangeKind::Changed, "sheet", "sheet", b.id, format!("sheet {} {}", b.name, sheet_parts.join(", "))));
    }
    for (id, (x, y)) in pair(&a.items, &b.items, |i| i.id) {
        let change = |change, it: &sch::Item, summary| Change { change, object: sch_object(&it.kind), on: "sheet", doc: Some(b.id), id: Some(id), summary };
        match (x, y) {
            (Some(x), None) => out.push(change(ChangeKind::Removed, x, format!("{} removed from {}", sch_label(&x.kind), b.name))),
            (None, Some(y)) => out.push(change(ChangeKind::Added, y, format!("{} added on {}", sch_label(&y.kind), b.name))),
            (Some(x), Some(y)) if x.kind != y.kind => out.push(change(ChangeKind::Changed, y, sch_changed(&x.kind, &y.kind))),
            _ => {}
        }
    }
}

/// What a schematic object is called in a [`Change`].
pub fn sch_object(k: &sch::Kind) -> &'static str {
    use sch::Kind::*;
    match k {
        Component(_) => "component",
        Wire { .. } => "wire",
        Bus { .. } => "bus",
        BusEntry { .. } => "bus_entry",
        Junction { .. } => "junction",
        NetLabel(_) => "net_label",
        PowerPort(_) => "power_port",
        Port(_) => "port",
        SheetSymbol(_) => "sheet_symbol",
        NoErc { .. } => "no_erc",
        Text(_) => "text",
        Shape(_) => "shape",
        HarnessConnector(_) => "harness_connector",
        SignalHarness { .. } => "signal_harness",
        TextFrame(f) if f.note => "note",
        TextFrame(_) => "text_frame",
        ParameterSet(_) => "parameter_set",
        Image(_) => "image",
        CompileMask { .. } => "compile_mask",
        Blanket(_) => "blanket",
    }
}

fn sch_label(k: &sch::Kind) -> String {
    use sch::Kind::*;
    match k {
        Component(c) => c.designator.clone(),
        Wire { points, .. } | Bus { points, .. } => format!("{} from {}", sch_object(k), points.first().map(|p| at(*p)).unwrap_or_default()),
        BusEntry { a, .. } => format!("bus entry at {}", at(*a)),
        Junction { at: p } => format!("junction at {}", at(*p)),
        NetLabel(l) => format!("net label {}", l.text),
        PowerPort(p) => format!("power port {}", p.net),
        Port(p) => format!("port {}", p.name),
        SheetSymbol(s) => format!("sheet symbol {}", s.name),
        NoErc { at: p, violation: None } => format!("no-ERC marker at {}", at(*p)),
        NoErc { at: p, violation: Some(rule) } => format!("no-ERC marker for {rule} at {}", at(*p)),
        Text(t) => format!("text \"{}\"", t.text),
        Shape(_) => "shape".into(),
        TextFrame(f) => format!("{} \"{}\"", if f.note { "note" } else { "text frame" }, f.text.lines().next().unwrap_or_default()),
        ParameterSet(p) => format!("parameter set {} at {}", p.name, at(p.at)),
        CompileMask { a, .. } => format!("compile mask at {}", at(*a)),
        Blanket(b) => format!("blanket {}", b.name),
        Image(m) => format!("image at {}", at(m.a)),
        HarnessConnector(c) => format!("harness connector {}", c.type_name),
        SignalHarness { name, points } => if name.is_empty() { format!("signal harness from {}", points.first().map(|p| at(*p)).unwrap_or_default()) } else { format!("signal harness {name}") },
    }
}

fn sch_changed(a: &sch::Kind, b: &sch::Kind) -> String {
    use sch::Kind::*;
    let mut parts = vec![];
    match (a, b) {
        (Component(x), Component(y)) => {
            let label = if x.designator != y.designator {
                parts.push(format!("renamed from {}", x.designator));
                y.designator.clone()
            } else {
                y.designator.clone()
            };
            placement(&x.placement, &y.placement, ("mirrored", "unmirrored"), &mut parts);
            if x.lib_ref != y.lib_ref {
                parts.push(format!("part {} to {}", x.lib_ref, y.lib_ref));
            }
            if x.part != y.part {
                parts.push(format!("unit {} to {}", x.part, y.part));
            }
            if x.footprints != y.footprints {
                parts.push(format!("footprint {} to {}", x.footprints.join("/"), y.footprints.join("/")));
            }
            if x.description != y.description {
                parts.push("description changed".into());
            }
            if x.symbol != y.symbol {
                parts.push("symbol changed".into());
            }
            parts.extend(params(&x.params, &y.params));
            return summary(&label, &parts);
        }
        (Wire { points: p, .. }, Wire { points: q, .. }) | (Bus { points: p, .. }, Bus { points: q, .. }) => points(p, q, &mut parts),
        (NetLabel(x), NetLabel(y)) => {
            if x.text != y.text {
                return format!("net label {} renamed to {}", x.text, y.text);
            }
            if x.justify != y.justify {
                parts.push("justification changed".into());
            }
            points(&[x.at], &[y.at], &mut parts);
        }
        (PowerPort(x), PowerPort(y)) => {
            if x.net != y.net {
                parts.push(format!("net {} to {}", x.net, y.net));
            }
            points(&[x.at], &[y.at], &mut parts);
        }
        (Port(x), Port(y)) => {
            if x.name != y.name {
                parts.push(format!("renamed to {}", y.name));
            }
            if x.text_color != y.text_color {
                parts.push("text colour changed".into());
            }
            points(&[x.at], &[y.at], &mut parts);
        }
        (Text(x), Text(y)) => {
            if x.text != y.text {
                parts.push(format!("now \"{}\"", y.text));
            }
            points(&[x.at], &[y.at], &mut parts);
        }
        (Junction { at: p }, Junction { at: q }) => points(&[*p], &[*q], &mut parts),
        (NoErc { at: p, violation: old }, NoErc { at: q, violation: new }) => {
            points(&[*p], &[*q], &mut parts);
            if old != new {
                parts.push(format!("now waives {}", new.as_deref().unwrap_or("unconnected pins and single-pin nets")));
            }
        }
        _ => {}
    }
    summary(&sch_label(a), &parts)
}

// ---------------------------------------------------------------- board

fn layer_name(board: &Board, l: Layer) -> String {
    if let Some(s) = board.stack.layers.iter().find(|s| s.layer == Some(l)) {
        return s.name.clone();
    }
    let n = board.stack.copper_count().max(2);
    match l {
        Layer::Copper(0) => "Top Layer".into(),
        Layer::Copper(k) if k as usize + 1 == n => "Bottom Layer".into(),
        Layer::Copper(k) => format!("Mid-Layer {k}"),
        Layer::Plane(k) => format!("Internal Plane {}", k + 1),
        Layer::Mechanical(k) => format!("Mechanical {k}"),
        other => {
            let s = format!("{other:?}");
            let mut out = String::new();
            for (i, c) in s.chars().enumerate() {
                if i > 0 && c.is_uppercase() {
                    out.push(' ');
                }
                out.push(c);
            }
            out
        }
    }
}

fn net(board: &Board, n: Option<pcb::NetId>) -> String {
    n.and_then(|n| board.net_name(n)).unwrap_or("no net").to_string()
}

/// Whether an object moved to another net. The same net renamed is not a move: the rename
/// is reported once, on the net.
fn net_moved(ba: &Board, a: Option<pcb::NetId>, bb: &Board, b: Option<pcb::NetId>) -> bool {
    a != b && net(ba, a) != net(bb, b)
}

/// `a` with its nets numbered as in `b`, those `b` does not have at the end, and the nets that `b`
/// has under another name (old to new). A net is known by its place in the list, which moves when
/// one before it is added or removed.
pub fn same_nets(a: &Board, b: &Board) -> (Board, BTreeMap<String, String>) {
    let mut renamed = super::nets::renames(a, b);
    // Copper that all left a net for a new one did not rename it when the net is still there.
    renamed.retain(|old, _| b.net(old).is_none());
    // One with nothing on it keeps its place when it is only renamed.
    if a.nets.len() == b.nets.len() {
        for (x, y) in a.nets.iter().zip(&b.nets).filter(|(x, y)| b.net(&x.name).is_none() && a.net(&y.name).is_none()) {
            if !renamed.contains_key(&x.name) && !renamed.values().any(|n| *n == y.name) {
                renamed.insert(x.name.clone(), y.name.clone());
            }
        }
    }
    let mut out = a.clone();
    out.nets.clone_from(&b.nets);
    let to: Vec<pcb::NetId> = a.nets.iter().map(|n| b.net(renamed.get(&n.name).unwrap_or(&n.name)).unwrap_or_else(|| {
        out.nets.push(n.clone());
        pcb::NetId(out.nets.len() as u32 - 1)
    })).collect();
    out.each_net(|n| *n = n.map(|n| to.get(n.0 as usize).copied().unwrap_or(n)));
    // What was on a renamed net is told of by the name it had.
    for (n, to) in a.nets.iter().zip(&to) {
        out.nets[to.0 as usize].name.clone_from(&n.name);
    }
    (out, renamed)
}

fn board(a: &Board, b: &Board, out: &mut Vec<Change>) {
    use ChangeKind::*;
    let on = |change, object, id, summary| Change { change, object, on: "board", doc: Some(b.id), id, summary };
    if a.name != b.name {
        out.push(on(Changed, "board", None, format!("board renamed from {} to {}", a.name, b.name)));
    }
    if a.stack != b.stack {
        out.push(on(Changed, "stack", None, format!("layer stack of {} changed", b.name)));
    }
    if a.outline != b.outline {
        out.push(on(Changed, "outline", None, format!("board outline of {} changed", b.name)));
    }
    if a.cutouts != b.cutouts {
        out.push(on(Changed, "cutout", None, format!("board cutouts of {} changed", b.name)));
    }
    let shared;
    let a = if a.nets.iter().map(|n| &n.name).eq(b.nets.iter().map(|n| &n.name)) { a } else {
        let (same, renamed) = same_nets(a, b);
        for (x, y) in &renamed {
            out.push(on(Changed, "net", None, format!("net {x} renamed to {y}")));
        }
        for x in same.nets.iter().skip(b.nets.len()) {
            out.push(on(Removed, "net", None, format!("net {} removed", x.name)));
        }
        for y in b.nets.iter().filter(|y| a.net(&y.name).is_none() && !renamed.values().any(|n| *n == y.name)) {
            out.push(on(Added, "net", None, format!("net {} added", y.name)));
        }
        shared = same;
        &shared
    };
    for (name, c) in by_name(&a.classes, &b.classes, |c| c.name.clone()) {
        out.push(on(c, "class", None, format!("net class {name} {}", verb(c))));
    }
    for (name, c) in by_name(&a.component_classes, &b.component_classes, |c| c.name.clone()) {
        out.push(on(c, "class", None, format!("component class {name} {}", verb(c))));
    }
    for (name, c) in by_name(&a.pair_classes, &b.pair_classes, |c| c.name.clone()) {
        out.push(on(c, "class", None, format!("differential pair class {name} {}", verb(c))));
    }
    for (name, c) in by_name(&a.pad_classes, &b.pad_classes, |c| c.name.clone()) {
        out.push(on(c, "class", None, format!("pad class {name} {}", verb(c))));
    }
    for (name, c) in by_name(&a.polygon_classes, &b.polygon_classes, |c| c.name.clone()) {
        out.push(on(c, "class", None, format!("polygon class {name} {}", verb(c))));
    }
    for (name, c) in by_name(&a.rules, &b.rules, |r| r.name().to_string()) {
        out.push(on(c, "rule", None, format!("rule {name} {}", verb(c))));
    }
    for (id, (x, y)) in pair(&a.components, &b.components, |c| c.id) {
        match (x, y) {
            (Some(x), None) => out.push(on(Removed, "component", Some(id), format!("{} removed from the board", x.designator))),
            (None, Some(y)) => out.push(on(Added, "component", Some(id), format!("{} added to the board at {}", y.designator, at(y.placement.at)))),
            (Some(x), Some(y)) => {
                let mut parts = vec![];
                if x.designator != y.designator {
                    parts.push(format!("renamed from {}", x.designator));
                }
                placement(&numbers(x.placement), &numbers(y.placement), ("flipped to the bottom", "flipped to the top"), &mut parts);
                if x.footprint.name != y.footprint.name {
                    parts.push(format!("footprint {} to {}", x.footprint.name, y.footprint.name));
                } else if x.footprint != y.footprint {
                    let (fx, fy) = (&x.footprint.items, &y.footprint.items);
                    let nets = fx.len() == fy.len() && fx.iter().zip(fy).any(|(p, q)| net_moved(a, p.net, b, q.net));
                    let same = fx.len() == fy.len() && fx.iter().zip(fy).all(|(p, q)| p.kind == q.kind || alike(&p.kind, &q.kind)) && x.footprint.bodies == y.footprint.bodies && x.footprint.description == y.footprint.description;
                    if nets {
                        parts.push("pad nets changed".into());
                    }
                    if !same {
                        parts.push("footprint edited".into());
                    }
                }
                if x.locked != y.locked {
                    parts.push((if y.locked { "locked" } else { "unlocked" }).into());
                }
                parts.extend(params(&x.params, &y.params));
                if !parts.is_empty() || x.unique_id != y.unique_id {
                    out.push(on(Changed, "component", Some(id), summary(&y.designator, &parts)));
                }
            }
            _ => {}
        }
    }
    for (id, (x, y)) in pair(&a.items, &b.items, |i| i.id) {
        match (x, y) {
            (Some(x), None) => out.push(on(Removed, pcb_object(&x.kind), Some(id), format!("{} removed", pcb_label(a, x)))),
            (None, Some(y)) => out.push(on(Added, pcb_object(&y.kind), Some(id), format!("{} added", pcb_label(b, y)))),
            (Some(x), Some(y)) if x.kind != y.kind || net_moved(a, x.net, b, y.net) => {
                out.push(on(Changed, pcb_object(&y.kind), Some(id), pcb_changed(a, x, b, y)))
            }
            _ => {}
        }
    }
}

/// What a board object is called in a [`Change`].
pub fn pcb_object(k: &pcb::Kind) -> &'static str {
    use pcb::Kind::*;
    match k {
        Track { .. } => "track",
        Arc { .. } => "arc",
        Via(_) => "via",
        Pad(_) => "pad",
        Fill { .. } => "fill",
        Region { .. } => "region",
        Text(_) => "text",
        Pour(_) => "pour",
        Dimension(_) => "dimension",
    }
}

/// The same but for places a nanometre or two apart, which is no edit: Altium counts in 2.54 nm, so
/// a part that only moved there comes back with its pads rounded another way.
pub fn alike(a: &pcb::Kind, b: &pcb::Kind) -> bool {
    use serde_json::Value;
    fn near(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| match (k.as_str(), v.as_i64(), w.as_i64()) {
                ("x" | "y", Some(v), Some(w)) => v.abs_diff(w) <= 2,
                _ => near(v, w),
            })),
            (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v, w)| near(v, w)),
            _ => a == b,
        }
    }
    matches!((serde_json::to_value(a), serde_json::to_value(b)), (Ok(a), Ok(b)) if near(&a, &b))
}

fn pcb_label(board: &Board, it: &pcb::Item) -> String {
    use pcb::Kind::*;
    let n = if it.net.is_some() { format!("{} ", net(board, it.net)) } else { String::new() };
    match &it.kind {
        Track { layer, .. } => format!("{n}track on {}", layer_name(board, *layer)),
        Arc { layer, .. } => format!("{n}arc on {}", layer_name(board, *layer)),
        Via(v) => format!("{n}via at {}", at(v.at)),
        Pad(p) => format!("pad {} at {}", p.name, at(p.at)),
        Fill { layer, .. } => format!("fill on {}", layer_name(board, *layer)),
        Region { layer, .. } => format!("region on {}", layer_name(board, *layer)),
        Text(t) => format!("text \"{}\" on {}", t.text, layer_name(board, t.layer)),
        Pour(p) => format!("pour {} on {}", if p.name.is_empty() { net(board, p.net.or(it.net)) } else { p.name.clone() }, layer_name(board, p.layer)),
        Dimension(_) => format!("{n}dimension"),
    }
}

fn width(a: Coord, b: Coord, parts: &mut Vec<String>) {
    if a != b {
        parts.push(format!("width {} to {} mm", mm(a as f64), mm(b as f64)));
    }
}

fn layer(ba: &Board, a: Layer, bb: &Board, b: Layer, parts: &mut Vec<String>) {
    if a != b {
        parts.push(format!("moved to {} from {}", layer_name(bb, b), layer_name(ba, a)));
    }
}

fn pcb_changed(ba: &Board, x: &pcb::Item, bb: &Board, y: &pcb::Item) -> String {
    use pcb::Kind::*;
    let mut parts = vec![];
    let (na, nb) = (net(ba, x.net), net(bb, y.net));
    if net_moved(ba, x.net, bb, y.net) {
        parts.push(format!("net {na} to {nb}"));
    }
    match (&x.kind, &y.kind) {
        (Track { layer: la, a: a1, b: b1, width: wa }, Track { layer: lb, a: a2, b: b2, width: wb }) => {
            layer(ba, *la, bb, *lb, &mut parts);
            width(*wa, *wb, &mut parts);
            points(&[*a1, *b1], &[*a2, *b2], &mut parts);
        }
        (Arc { layer: la, arc: aa, width: wa }, Arc { layer: lb, arc: ab, width: wb }) => {
            layer(ba, *la, bb, *lb, &mut parts);
            width(*wa, *wb, &mut parts);
            if aa != ab {
                parts.push("reshaped".into());
            }
        }
        (Via(p), Via(q)) => {
            points(&[p.at], &[q.at], &mut parts);
            if p.diameter != q.diameter || p.hole != q.hole {
                parts.push(format!("size {}/{} to {}/{} mm", mm(p.diameter as f64), mm(p.hole as f64), mm(q.diameter as f64), mm(q.hole as f64)));
            }
            if (p.from, p.to) != (q.from, q.to) {
                parts.push(format!("now spans {} to {}", layer_name(bb, q.from), layer_name(bb, q.to)));
            }
        }
        (Pad(p), Pad(q)) => {
            points(&[p.at], &[q.at], &mut parts);
            if p.size != q.size || p.shape != q.shape {
                parts.push("resized".into());
            }
        }
        (Pour(p), Pour(q)) => {
            layer(ba, p.layer, bb, q.layer, &mut parts);
            let (pn, qn) = (net(ba, p.net), net(bb, q.net));
            if net_moved(ba, p.net, bb, q.net) && !net_moved(ba, x.net, bb, y.net) {
                parts.push(format!("net {pn} to {qn}"));
            }
            if p.outline != q.outline {
                parts.push("outline changed".into());
            }
            if p.order != q.order {
                parts.push(format!("pour order {} to {}", p.order, q.order));
            }
            if p.settings != q.settings || p.remove_islands != q.remove_islands {
                parts.push("settings changed".into());
            }
            if parts.is_empty() && p.fill != q.fill {
                parts.push("repoured".into());
            }
        }
        (Text(p), Text(q)) => {
            if p.text != q.text {
                parts.push(format!("now \"{}\"", q.text));
            }
            points(&[p.at], &[q.at], &mut parts);
        }
        (Fill { a: a1, b: b1, angle: r1, .. }, Fill { a: a2, b: b2, angle: r2, .. }) => {
            points(&[*a1, *b1], &[*a2, *b2], &mut parts);
            if r1 != r2 {
                parts.push(format!("rotated {} to {}", deg(*r1), deg(*r2)));
            }
        }
        _ => {}
    }
    summary(&pcb_label(ba, x), &parts)
}
