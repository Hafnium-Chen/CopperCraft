//! Schematic output: sheets, the root sheet that holds sheet symbols, instances and `lib_symbols`.

use crate::sexpr::{Node, node};
use crate::symbols::{Entry, SymLib, justify_str, power_points_down, shape_nodes, text_node};
use crate::util::*;
use coppercraft_connect::channels::{repeat_port, repeat_range};
use coppercraft_connect::{NetScope, child_sheet, entry_point, hierarchical, net_scope, port_ends};
use coppercraft_model::geom::{Coord, Point, distance_to_segment, mm as to_nm};
use coppercraft_model::sch::{Component, Kind, PortIo, Sheet, SheetSymbol, Side, junction_points, masked};
use coppercraft_model::{Project, param};
use std::collections::{HashMap, HashSet};

/// Where a model sheet's items land on a KiCad page: shifted to be non-negative, then Y flipped.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    dx: Coord,
    dy: Coord,
    h: Coord,
    w: Coord,
}

impl Page {
    pub fn p(&self, p: Point) -> (f64, f64) {
        (mm(p.x + self.dx), mm(self.h - (p.y + self.dy)))
    }
    /// A direction vector (no shift): Y flips.
    pub fn d(&self, v: Point) -> (f64, f64) {
        (mm(v.x), -mm(v.y))
    }
}

fn sheet_points(s: &Sheet) -> Vec<Point> {
    let mut v = vec![];
    for it in &s.items {
        match &it.kind {
            Kind::Component(c) => v.push(c.placement.at),
            Kind::Wire { points, .. } | Kind::Bus { points, .. } => v.extend(points),
            Kind::BusEntry { a, b } => v.extend([*a, *b]),
            Kind::Junction { at } | Kind::NoErc { at, .. } => v.push(*at),
            Kind::NetLabel(l) => v.push(l.at),
            Kind::PowerPort(p) => v.push(p.at),
            Kind::Port(p) => v.push(p.at),
            Kind::SheetSymbol(ss) => v.extend([ss.at, Point { x: ss.at.x + ss.size.x, y: ss.at.y - ss.size.y }]),
            Kind::Text(t) => v.push(t.at),
            Kind::Shape(_) | Kind::ParameterSet(_) => {}
            Kind::TextFrame(f) => v.extend([f.a, f.b]),
            Kind::Image(m) => v.extend([m.a, m.b]),
            Kind::CompileMask { a, b } => v.extend([*a, *b]),
            Kind::Blanket(b) => v.extend(b.points.iter().copied()),
            Kind::HarnessConnector(c) => v.extend([c.at, Point { x: c.at.x + c.size.x, y: c.at.y - c.size.y }]),
            Kind::SignalHarness { points, .. } => v.extend(points),
        }
    }
    v
}

pub fn page_for(s: &Sheet, extra: &[Point]) -> Page {
    let margin = to_nm(10.0);
    let mut pts = sheet_points(s);
    pts.extend_from_slice(extra);
    let (dx, dy, mut w, mut h) = (0, 0, s.size.x, s.size.y);
    let (mut dx, mut dy) = (dx, dy);
    if let Some((lo, hi)) = bbox_points(pts) {
        if lo.x < 0 {
            dx = -lo.x + margin;
        }
        if lo.y < 0 {
            dy = -lo.y + margin;
        }
        w = w.max(hi.x + dx + margin);
        h = h.max(hi.y + dy + margin);
    }
    if w <= 0 {
        w = to_nm(297.0);
    }
    if h <= 0 {
        h = to_nm(210.0);
    }
    Page { dx, dy, h, w }
}

/// One model sheet's place in the output hierarchy.
#[derive(Debug, Clone)]
pub struct SheetOut {
    pub file: String,
    /// Instance paths, each starting at the root uuid.
    pub paths: Vec<String>,
    /// Entry names on the sheet symbols that point here; ports of these names also get a
    /// hierarchical label so the parent's wires reach them.
    pub entry_names: HashSet<String>,
}

/// The parent/child shape of the project's sheets.
#[derive(Debug)]
pub struct Plan {
    pub root_file: String,
    pub root_uuid: String,
    /// `Some(sheet)` when a model sheet is itself the root.
    pub root_sheet: Option<usize>,
    /// Per model sheet: file and instance paths.
    pub sheets: Vec<SheetOut>,
    /// Sheet symbols of the synthesised root, as (child sheet) in order.
    pub synth_children: Vec<usize>,
    /// For every sheet symbol item (sheet index, item index) its resolved child.
    pub symbol_child: HashMap<(usize, usize), usize>,
}

fn find_sheet(project: &Project, ss: &SheetSymbol) -> Option<usize> {
    let want = |s: &str| s.to_lowercase();
    let stem = |s: &str| want(s.rsplit_once('.').map_or(s, |x| x.0));
    project
        .sheets
        .iter()
        .position(|s| !ss.file.is_empty() && want(&s.file) == want(&ss.file))
        .or_else(|| project.sheets.iter().position(|s| !ss.file.is_empty() && stem(&s.file) == stem(&ss.file)))
        .or_else(|| project.sheets.iter().position(|s| !ss.name.is_empty() && want(&s.name) == want(&ss.name)))
}

pub fn plan(project: &Project, name: &str) -> Plan {
    let mut symbol_child = HashMap::new();
    let mut referenced = HashSet::new();
    for (si, s) in project.sheets.iter().enumerate() {
        for (ii, it) in s.items.iter().enumerate() {
            let Kind::SheetSymbol(ss) = &it.kind else { continue };
            if let Some(c) = find_sheet(project, ss).filter(|&c| c != si) {
                symbol_child.insert((si, ii), c);
                referenced.insert(c);
            }
        }
    }
    let mut tops: Vec<usize> = (0..project.sheets.len()).filter(|i| !referenced.contains(i)).collect();
    if tops.is_empty() {
        tops = (0..project.sheets.len()).collect();
    }
    let root_sheet = if tops.len() == 1 && project.sheets.len() == 1 || (tops.len() == 1 && !referenced.is_empty()) {
        Some(tops[0])
    } else {
        None
    };
    let root_file = format!("{}.kicad_sch", sanitize(name));
    let root_uuid = uuid(&format!("root/{name}"));
    let mut files = Unique::default();
    files.take(&sanitize(name));
    let mut sheets: Vec<SheetOut> = project
        .sheets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let file = if Some(i) == root_sheet {
                root_file.clone()
            } else {
                let base = if s.name.is_empty() { format!("sheet{}", i + 1) } else { sanitize(&s.name) };
                format!("{}.kicad_sch", files.take(&base))
            };
            SheetOut { file, paths: vec![], entry_names: HashSet::new() }
        })
        .collect();
    let synth_children = if root_sheet.is_none() { tops.clone() } else { vec![] };
    // Walk the tree from the root, giving each sheet every path it is instantiated at.
    let root_path = format!("/{root_uuid}");
    let mut queue: Vec<(usize, String, usize)> = vec![];
    match root_sheet {
        Some(r) => queue.push((r, root_path.clone(), 0)),
        None => {
            for &c in &synth_children {
                queue.push((c, format!("{root_path}/{}", uuid(&format!("syn/{c}"))), 1));
            }
        }
    }
    while let Some((si, path, depth)) = queue.pop() {
        sheets[si].paths.push(path.clone());
        if depth > 16 {
            continue;
        }
        for (ii, it) in project.sheets[si].items.iter().enumerate() {
            if let (Kind::SheetSymbol(_), Some(&c)) = (&it.kind, symbol_child.get(&(si, ii))) {
                queue.push((c, format!("{path}/{}", uuid(&format!("sym/{si}/{ii}"))), depth + 1));
            }
        }
    }
    for (&(si, ii), &c) in &symbol_child {
        if let Kind::SheetSymbol(ss) = &project.sheets[si].items[ii].kind {
            sheets[c].entry_names.extend(ss.entries.iter().map(|e| e.name.clone()));
        }
    }
    for s in &mut sheets {
        s.paths.sort();
    }
    Plan { root_file, root_uuid, root_sheet, sheets, synth_children, symbol_child }
}

fn prop(name: &str, value: &str, x: f64, y: f64, hide: bool) -> Node {
    node("property").str(name).str(value).child(at_angle(x, y, 0.0)).child(effects(1.27, None, hide))
}

fn stroke0() -> Node {
    node("stroke").child(node("width").num(0.0)).child(node("type").atom("default"))
}

fn io_shape(io: PortIo) -> &'static str {
    match io {
        PortIo::Output => "output",
        PortIo::Input => "input",
        PortIo::Bidirectional => "bidirectional",
        PortIo::Unspecified | PortIo::OffSheet => "passive",
    }
}

fn junction_node(at_: (f64, f64), seed: &str) -> Node {
    node("junction")
        .child(at(at_.0, at_.1))
        .child(node("diameter").num(0.0))
        .child(node("color").int(0).int(0).int(0).int(0))
        .child(node("uuid").str(&uuid(seed)))
}

/// Whether anything on the sheet connects at `q`, other than the port `me`.
fn touches(sheet: &Sheet, me: usize, q: Point) -> bool {
    sheet.items.iter().enumerate().any(|(i, it)| match &it.kind {
        Kind::Wire { points, .. } | Kind::Bus { points, .. } => points.windows(2).any(|w| distance_to_segment(q, w[0], w[1]) < 1.0),
        Kind::Component(c) => c.symbol.pins.iter().any(|p| (p.part == 0 || p.part == c.part) && c.placement.apply(p.hot()) == q),
        Kind::NetLabel(l) => l.at == q,
        Kind::PowerPort(p) => p.at == q,
        Kind::Port(p) => i != me && port_ends(p).contains(&q),
        Kind::SheetSymbol(ss) => ss.entries.iter().any(|e| entry_point(ss, e) == q),
        _ => false,
    })
}

/// What the schematic export cannot say: one warning per kind, naming the parts or sheets.
pub fn unwritten(project: &Project) -> Vec<String> {
    const KINDS: [&str; 5] = [
        "not fitted in the active variant, but written as fitted; set Do Not Populate in KiCad",
        "under a compile mask, but written as ordinary parts; delete them in KiCad",
        "has pins that belong to every unit, which may be left unconnected in KiCad",
        "is used more than once, and KiCad repeats its designators; annotate the copies in KiCad",
        "is a Repeat sheet symbol, written as one sheet; draw each channel in KiCad",
    ];
    let mut named: [Vec<String>; 5] = Default::default();
    let off = coppercraft_connect::variants::view(project, None, None).map(|v| v.not_fitted).unwrap_or_default();
    let mut note = |k: usize, who: &str| {
        if !named[k].iter().any(|n| n == who) {
            named[k].push(who.into());
        }
    };
    let mut used: HashSet<usize> = HashSet::new();
    for (si, sheet) in project.sheets.iter().enumerate() {
        let masked = masked(sheet);
        for item in &sheet.items {
            match &item.kind {
                Kind::Component(c) => {
                    if off.contains(&c.designator) {
                        note(0, &c.designator);
                    }
                    if masked.contains(&item.id) {
                        note(1, &c.designator);
                    }
                    if c.part_count > 1 && c.symbol.pins.iter().any(|p| p.part == 0) {
                        note(2, &c.designator);
                    }
                }
                Kind::SheetSymbol(ss) => {
                    if repeat_range(&ss.name).is_some() || ss.entries.iter().any(|e| repeat_port(&e.name).is_some()) {
                        note(4, &ss.name);
                    }
                    if let Some(child) = child_sheet(project, ss).filter(|&c| c != si)
                        && !used.insert(child)
                    {
                        note(3, &project.sheets[child].name);
                    }
                }
                _ => {}
            }
        }
    }
    KINDS.iter().zip(named).filter(|(_, n)| !n.is_empty()).map(|(what, n)| format!("{}: {what}", n.join(", "))).collect()
}

/// Where KiCad needs junctions: our T joints, which need no item, and power symbols on the middle
/// of a wire. Points with a junction item already are left out.
fn junctions_needed(sheet: &Sheet) -> Vec<Point> {
    let mut at = junction_points(sheet);
    let inside = |q: Point| {
        sheet.items.iter().any(|i| matches!(&i.kind, Kind::Wire { points, .. } if points.windows(2).any(|w| q != w[0] && q != w[1] && distance_to_segment(q, w[0], w[1]) < 1.0)))
    };
    at.extend(sheet.items.iter().filter_map(|i| if let Kind::PowerPort(p) = &i.kind { Some(p.at).filter(|&q| inside(q)) } else { None }));
    let mut seen: HashSet<Point> = sheet.items.iter().filter_map(|i| if let Kind::Junction { at } = i.kind { Some(at) } else { None }).collect();
    at.retain(|&p| seen.insert(p));
    at
}

fn label_justify(angle: f64) -> &'static str {
    match quarter(angle) as i64 {
        180 | 270 => "right bottom",
        _ => "left bottom",
    }
}

/// Everything a sheet's writer needs from the rest of the export.
pub struct Ctx<'a> {
    pub project: &'a Project,
    pub name: &'a str,
    pub nick: &'a str,
    pub fp_nick: &'a str,
    pub symlib: &'a mut SymLib,
    /// Footprint name (as the model has it) to its name in the footprint library.
    pub fp_names: &'a HashMap<String, String>,
    pub plan: &'a Plan,
    pub pwr_count: &'a mut u32,
    pub page_no: &'a mut u32,
    /// Component unique id to the path of its first KiCad instance, for the board's `(path)`.
    pub paths: &'a mut HashMap<String, String>,
}

/// The symbol's mirror and rotation as KiCad writes them. See the calibration test.
pub fn orientation(mirror: bool, rotation: f64) -> (f64, Option<&'static str>) {
    if mirror { (norm_angle(-rotation), Some("y")) } else { (norm_angle(rotation), None) }
}

fn component_node(ctx: &mut Ctx, pg: &Page, sheet_idx: usize, item_id: u64, c: &Component, paths: &[String]) -> (Node, String) {
    let sym = ctx.symlib.component(c);
    let (x, y) = pg.p(c.placement.at);
    let (rot, mir) = orientation(c.placement.mirror, c.placement.rotation);
    let value = param(&c.params, "Value").or_else(|| param(&c.params, "Comment")).unwrap_or(&c.lib_ref).to_string();
    let fp = c
        .footprints
        .first()
        .map(|f| format!("{}:{}", ctx.fp_nick, ctx.fp_names.get(f).cloned().unwrap_or_else(|| sanitize(f))))
        .unwrap_or_default();
    let seed = format!("sch/{sheet_idx}/{item_id}");
    let mut n = node("symbol")
        .child(node("lib_id").str(&format!("{}:{sym}", ctx.nick)))
        .child(at_angle(x, y, rot));
    if let Some(m) = mir {
        n = n.child(node("mirror").atom(m));
    }
    n = n
        .child(node("unit").int(c.part.max(1) as i64))
        .child(node("exclude_from_sim").atom("no"))
        .child(node("in_bom").atom("yes"))
        .child(node("on_board").atom("yes"))
        .child(node("dnp").atom("no"))
        .child(node("uuid").str(&uuid(&seed)))
        .child(prop("Reference", &c.designator, x, y - 2.54, false))
        .child(prop("Value", &value, x, y + 2.54, false))
        .child(prop("Footprint", &fp, x, y, true))
        .child(prop("Datasheet", param(&c.params, "Datasheet").unwrap_or("~"), x, y, true))
        .child(prop("Description", &c.description, x, y, true));
    let mut seen: HashSet<String> =
        ["reference", "value", "footprint", "datasheet", "description"].iter().map(|s| s.to_string()).collect();
    for p in &c.params {
        let key = p.name.trim();
        // Names starting with `_` are our own notes on the part.
        if key.is_empty() || key.starts_with('_') || !seen.insert(key.to_lowercase()) {
            continue;
        }
        n = n.child(prop(key, &p.value, x, y, true));
    }
    if !c.unique_id.is_empty() {
        n = n.child(prop("COPPERCRAFT_UniqueId", &c.unique_id, x, y, true));
    }
    let pin_numbers: Vec<&str> = {
        let mut v: Vec<&str> = c
            .symbol
            .pins
            .iter()
            .filter(|p| p.part == c.part.max(1) || (c.part.max(1) == 1 && (p.part == 0 || p.part > c.part_count.max(1))))
            .map(|p| p.number.as_str())
            .collect();
        v.dedup();
        v
    };
    for num in pin_numbers {
        n = n.child(node("pin").str(num).child(node("uuid").str(&uuid(&format!("{seed}/pin/{num}")))));
    }
    let mut inst = node("project").str(ctx.name);
    for p in paths {
        inst = inst.child(
            node("path").str(p).child(node("reference").str(&c.designator)).child(node("unit").int(c.part.max(1) as i64)),
        );
    }
    n = n.child(node("instances").child(inst));
    (n, sym)
}

fn power_node(ctx: &mut Ctx, pg: &Page, seed: &str, p: &coppercraft_model::sch::PowerPort, paths: &[String]) -> (Node, String) {
    let sym = ctx.symlib.power(&p.net, p.style);
    let (x, y) = pg.p(p.at);
    let base = if power_points_down(p.style) { 270.0 } else { 90.0 };
    let rot = norm_angle(p.angle - base);
    *ctx.pwr_count += 1;
    let reference = format!("#PWR{:04}", *ctx.pwr_count);
    let mut inst = node("project").str(ctx.name);
    for path in paths {
        inst = inst.child(node("path").str(path).child(node("reference").str(&reference)).child(node("unit").int(1)));
    }
    let n = node("symbol")
        .child(node("lib_id").str(&format!("{}:{sym}", ctx.nick)))
        .child(at_angle(x, y, rot))
        .child(node("unit").int(1))
        .child(node("exclude_from_sim").atom("no"))
        .child(node("in_bom").atom("no"))
        .child(node("on_board").atom("no"))
        .child(node("dnp").atom("no"))
        .child(node("uuid").str(&uuid(seed)))
        .child(prop("Reference", &reference, x, y, true))
        .child(prop("Value", &p.net, x, y + if power_points_down(p.style) { 3.3 } else { -2.5 }, !p.show_net))
        .child(prop("Footprint", "", x, y, true))
        .child(prop("Datasheet", "", x, y, true))
        .child(prop("Description", "", x, y, true))
        .child(node("pin").str("1").child(node("uuid").str(&uuid(&format!("{seed}/pin")))))
        .child(node("instances").child(inst));
    (n, sym)
}

#[allow(clippy::too_many_arguments)]
fn sheet_symbol_node(
    ctx: &Ctx,
    pg: &Page,
    seed: &str,
    ss_name: &str,
    file: &str,
    top_left: Point,
    size: Point,
    entries: &[coppercraft_model::sch::SheetEntry],
    parent_paths: &[String],
    page: u32,
) -> Node {
    let (x, y) = pg.p(top_left);
    let (w, h) = (mm(size.x), mm(size.y));
    let mut inst = node("project").str(ctx.name);
    for p in parent_paths {
        inst = inst.child(node("path").str(p).child(node("page").str(&page.to_string())));
    }
    let mut n = node("sheet")
        .child(at(x, y))
        .child(node("size").num(w).num(h))
        .child(node("exclude_from_sim").atom("no"))
        .child(node("in_bom").atom("yes"))
        .child(node("on_board").atom("yes"))
        .child(node("dnp").atom("no"))
        .child(node("stroke").child(node("width").num(0.1524)).child(node("type").atom("solid")))
        .child(node("fill").child(node("color").int(0).int(0).int(0).num(0.0)))
        .child(node("uuid").str(&uuid(seed)))
        .child(prop("Sheetname", ss_name, x, y - 0.7, false))
        .child(prop("Sheetfile", file, x, y + h + 0.7, false));
    for e in entries {
        let off = mm(e.offset);
        let (ex, ey, ang, just) = match e.side {
            Side::Left => (x, y + off, 180.0, "left"),
            Side::Right => (x + w, y + off, 0.0, "right"),
            Side::Top => (x + off, y, 90.0, "right"),
            Side::Bottom => (x + off, y + h, 270.0, "left"),
        };
        n = n.child(
            node("pin")
                .str(&e.name)
                .atom(io_shape(e.io))
                .child(at_angle(ex, ey, ang))
                .child(node("uuid").str(&uuid(&format!("{seed}/pin/{}", e.name))))
                .child(effects(1.27, Some(just), false)),
        );
    }
    n.child(node("instances").child(inst))
}

/// A rendered sheet file and the symbols its `lib_symbols` carried.
pub struct Rendered {
    pub text: String,
}

fn header(uuid_s: &str, pg: &Page) -> Node {
    node("kicad_sch")
        .child(node("version").int(20250114))
        .child(node("generator").str(GENERATOR))
        .child(node("generator_version").str(GENERATOR_VERSION))
        .child(node("uuid").str(uuid_s))
        .child(node("paper").str("User").num(mm(pg.w)).num(mm(pg.h)))
}

fn finish(mut body: Node, used: &[Entry], nick: &str, head: Node) -> Node {
    let lib = node("lib_symbols").children(used.iter().map(|e| e.prefixed(nick)));
    let mut out = head.child(lib);
    if let Node::List(v) = &mut body {
        out = out.children(v.drain(1..));
    }
    out.child(node("embedded_fonts").atom("no"))
}

/// The synthesised root: one sheet symbol per child, in a grid.
pub fn render_root(ctx: &mut Ctx) -> Rendered {
    let plan = ctx.plan;
    let n = plan.synth_children.len().max(1);
    let cols = 3usize.min(n);
    let (cw, ch, gap) = (to_nm(40.0), to_nm(25.0), to_nm(20.0));
    let rows = n.div_ceil(cols);
    let pg = Page {
        dx: 0,
        dy: 0,
        w: (cols as i64 * (cw + gap) + gap).max(to_nm(297.0)),
        h: (rows as i64 * (ch + gap) + gap).max(to_nm(210.0)),
    };
    let root_path = format!("/{}", plan.root_uuid);
    let mut body = node("_body");
    for (k, &ci) in plan.synth_children.iter().enumerate() {
        let (col, row) = ((k % cols) as i64, (k / cols) as i64);
        let at = Point { x: gap + col * (cw + gap), y: pg.h - gap - row * (ch + gap) };
        *ctx.page_no += 1;
        let page = *ctx.page_no;
        let sh = &ctx.project.sheets[ci];
        let nm = if sh.name.is_empty() { format!("sheet{}", ci + 1) } else { sh.name.clone() };
        body = body.child(sheet_symbol_node(
            ctx,
            &pg,
            &format!("syn/{ci}"),
            &nm,
            &plan.sheets[ci].file,
            at,
            Point { x: cw, y: ch },
            &[],
            std::slice::from_ref(&root_path),
            page,
        ));
    }
    let node_ = finish(body, &[], ctx.nick, header(&plan.root_uuid, &pg));
    Rendered { text: node_.to_text() }
}

pub fn render_sheet(ctx: &mut Ctx, si: usize) -> Rendered {
    let plan = ctx.plan;
    let sheet = &ctx.project.sheets[si];
    let out = &plan.sheets[si];
    let paths: Vec<String> = if out.paths.is_empty() { vec![format!("/{}", plan.root_uuid)] } else { out.paths.clone() };
    let pg = page_for(sheet, &[]);
    let is_root = plan.root_sheet == Some(si);
    let file_uuid = if is_root { plan.root_uuid.clone() } else { uuid(&format!("file/{si}")) };
    let pt = |p: Point| pg.p(p);
    let mut used: Vec<Entry> = vec![];
    let mut used_names: HashSet<String> = HashSet::new();
    let mut body = node("_body");
    let mut note_use = |ctx: &Ctx, name: &str, used: &mut Vec<Entry>| {
        if let (true, Some(e)) = (used_names.insert(name.to_string()), ctx.symlib.entries.iter().find(|e| e.name == name)) {
            used.push(e.clone());
        }
    };
    // Net Identifier Scope, as the netlist compiler reads it.
    let local_labels = hierarchical(ctx.project);
    let global_ports = !local_labels || net_scope(ctx.project) == NetScope::Flat;
    for (ii, it) in sheet.items.iter().enumerate() {
        let seed = format!("sch/{si}/{}", it.id.0);
        let stroke_n = stroke0();
        match &it.kind {
            Kind::Component(c) => {
                let (n, sym) = component_node(ctx, &pg, si, it.id.0, c, &paths);
                if !c.unique_id.is_empty() {
                    ctx.paths.entry(c.unique_id.clone()).or_insert_with(|| format!("{}/{}", paths[0], uuid(&format!("sch/{si}/{}", it.id.0))));
                }
                note_use(ctx, &sym, &mut used);
                body = body.child(n);
            }
            Kind::Wire { points, .. } | Kind::Bus { points, .. } => {
                let head = if matches!(it.kind, Kind::Wire { .. }) { "wire" } else { "bus" };
                for (k, w) in points.windows(2).enumerate() {
                    body = body.child(
                        node(head)
                            .child(pts(&[pt(w[0]), pt(w[1])]))
                            .child(stroke_n.clone())
                            .child(node("uuid").str(&uuid(&format!("{seed}/{k}")))),
                    );
                }
            }
            Kind::BusEntry { a, b } => {
                let (x, y) = pt(*a);
                let (dx, dy) = pg.d(Point { x: b.x - a.x, y: b.y - a.y });
                body = body.child(
                    node("bus_entry")
                        .child(at(x, y))
                        .child(node("size").num(dx).num(dy))
                        .child(stroke_n)
                        .child(node("uuid").str(&uuid(&seed))),
                );
            }
            Kind::Junction { at: p } => body = body.child(junction_node(pt(*p), &seed)),
            Kind::NetLabel(l) => {
                let (x, y) = pt(l.at);
                let a = quarter(l.angle);
                // With global scope a label joins its namesakes on every sheet.
                let mut n = node(if local_labels { "label" } else { "global_label" }).str(&l.text);
                if !local_labels {
                    n = n.child(node("shape").atom("passive"));
                }
                body = body.child(
                    n.child(at_angle(x, y, a))
                        .child(effects(1.27, Some(label_justify(a)), false))
                        .child(node("uuid").str(&uuid(&seed))),
                );
            }
            Kind::PowerPort(p) => {
                let (n, sym) = power_node(ctx, &pg, &seed, p, &paths);
                note_use(ctx, &sym, &mut used);
                body = body.child(n);
            }
            Kind::Port(p) => {
                // Ours connects at both ends and a KiCad label at one point: label each end in use.
                let ends = port_ends(p);
                let mut used_ends: Vec<usize> = (0..2).filter(|&k| touches(sheet, ii, ends[k])).collect();
                if used_ends.is_empty() {
                    used_ends.push(0);
                }
                let global = global_ports || p.io == PortIo::OffSheet;
                for k in used_ends {
                    let (x, y) = pt(ends[k]);
                    // The text runs back over the port from the far end.
                    let a = norm_angle(if p.vertical { 90.0 } else { 0.0 } + 180.0 * k as f64);
                    let seed = if k == 0 { seed.clone() } else { format!("{seed}/far") };
                    let mk = |head: &str| {
                        node(head)
                            .str(&p.name)
                            .child(node("shape").atom(io_shape(p.io)))
                            .child(at_angle(x, y, a))
                            .child(effects(1.27, Some(label_justify(a)), false))
                    };
                    if global {
                        body = body.child(
                            mk("global_label")
                                .child(node("fields_autoplaced").atom("yes"))
                                .child(node("uuid").str(&uuid(&seed)))
                                .child(
                                    node("property")
                                        .str("Intersheetrefs")
                                        .str("${INTERSHEET_REFS}")
                                        .child(at_angle(x, y, 0.0))
                                        .child(effects(1.27, None, true)),
                                ),
                        );
                    }
                    // A global label joins every sheet, so ports that stay local get only this one.
                    if !global || out.entry_names.contains(&p.name) {
                        body = body.child(mk("hierarchical_label").child(node("uuid").str(&uuid(&format!("{seed}/h")))));
                    }
                }
            }
            Kind::SheetSymbol(ss) => {
                let child = plan.symbol_child.get(&(si, ii)).copied();
                let file = child.map(|c| plan.sheets[c].file.clone()).unwrap_or_else(|| ss.file.clone());
                *ctx.page_no += 1;
                let page = *ctx.page_no;
                body = body.child(sheet_symbol_node(
                    ctx,
                    &pg,
                    &format!("sym/{si}/{ii}"),
                    &ss.name,
                    &file,
                    ss.at,
                    ss.size,
                    &ss.entries,
                    &paths,
                    page,
                ));
            }
            Kind::NoErc { at: p, violation: None } => {
                let (x, y) = pt(*p);
                body = body.child(node("no_connect").child(at(x, y)).child(node("uuid").str(&uuid(&seed))));
            }
            // KiCad's no-connect marker cannot encode a waiver for one CopperCraft rule.
            Kind::NoErc { violation: Some(_), .. } => {}
            Kind::Text(t) => body = body.child(text_node(t, &pt, Some(&seed))),
            Kind::Shape(s) => body = body.children(shape_nodes(s, &pt, Some(&seed))),
            // KiCad has no text frames, parameter sets or compile masks: frames go out as text
            // (in a rectangle when bordered), parameter sets as text, masks not at all.
            Kind::TextFrame(f) => {
                let top_left = Point { x: f.a.x.min(f.b.x) + f.size / 3, y: f.a.y.max(f.b.y) - f.size / 3 - f.size };
                let t = coppercraft_model::sch::Text { at: top_left, text: coppercraft_model::sch::wrap_text(&f.text, f.size, (f.a.x - f.b.x).abs() - f.size).join("\n"), size: f.size, angle: 0.0, justify: coppercraft_model::sch::Justify::BottomLeft, font: Default::default() };
                body = body.child(text_node(&t, &pt, Some(&seed)));
                if f.border || f.note {
                    body = body.children(shape_nodes(&coppercraft_model::sch::Shape::Rect { a: f.a, b: f.b, width: 0, filled: false }, &pt, Some(&format!("{seed}/frame"))));
                }
            }
            Kind::ParameterSet(p) => {
                let lines: Vec<String> = std::iter::once(p.name.clone()).filter(|n| !n.is_empty()).chain(p.params.iter().map(|q| format!("{}={}", q.name, q.value))).collect();
                let t = coppercraft_model::sch::Text { at: p.at, text: lines.join("\n"), size: 1_270_000, angle: 0.0, justify: coppercraft_model::sch::Justify::BottomLeft, font: Default::default() };
                body = body.child(text_node(&t, &pt, Some(&seed)));
            }
            Kind::CompileMask { .. } | Kind::Blanket(_) | Kind::Image(_) => {}
            // KiCad has no signal harness; the entries' wires and labels already carry the nets.
            Kind::HarnessConnector(_) | Kind::SignalHarness { .. } => {}
        }
    }
    for p in junctions_needed(sheet) {
        body = body.child(junction_node(pt(p), &format!("sch/{si}/junction/{},{}", p.x, p.y)));
    }
    let _ = justify_str;
    let head = header(&file_uuid, &pg).child(crate::wks::title_block(&coppercraft_model::frame::Fields::of(ctx.project, si)));
    let node_ = finish(body, &used, ctx.nick, head);
    Rendered { text: node_.to_text() }
}
