//! Design rule checks for a board: clearance, shorts, widths, holes, annular rings, board edge
//! distance, unrouted connections, placement (fab.rs), silk, mask and drill rules (mfg.rs) and
//! pour state, unconnected pins and routing layers (routing.rs), differential pairs and matched
//! lengths (hispeed.rs). Units are integer nanometres, Y up.

mod bodies;
mod connect;
mod fab;
mod geom;
mod hispeed;
mod mfg;
pub mod names;
mod rats;
mod parallel;
mod placement;
mod routing;
mod smd;
mod vias;
mod select;
pub mod world;

pub use bodies::{BodyShape, body_clearance};
pub use hispeed::{LengthGroup, Pair, diff_pairs, length_groups, within_pair};
pub use routing::acute_angles;
pub use rats::{Rat, ratsnest};
pub use select::query;

use coppercraft_geom::{Arc, Coord, Placement, Point, Polygon, Rect, mm, pt, to_mm};
use coppercraft_gerber::font;
use coppercraft_model::Id;
use coppercraft_model::pcb::{self, *};
use coppercraft_model::rules::values::{NetScope, RuleValues};
use coppercraft_model::rules::{self as coppercraft_rules, ObjectInfo, ObjectKind, applicable, of_kind};
use geom::{Geo, distance, distance_within};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Overlap or contact tolerance in nanometres.
const TOUCH: f64 = 1.0;

/// Measurement slack for clearance limits in nanometres (one micron, the resolution DRC reports
/// in). Imported coordinates are rounded to whole nanometres (Altium's unit is 2.54 nm) and arcs
/// and rounded corners are flattened, so a gap drawn exactly at the rule can measure a hair
/// short. Nothing a fab could see.
const SLACK: f64 = 1000.0;

/// How far a flattened arc may stray from the true one, in nanometres.
const ARC_TOLERANCE: Coord = 400;

/// Fallback limits, used for any rule kind a board has no rule of at all (so a board with only
/// some rules, or none, is still checked for everything).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    pub clearance: Coord,
    pub min_width: Coord,
    pub min_hole: Coord,
    pub min_annular: Coord,
    pub edge_clearance: Coord,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { clearance: mm(0.2), min_width: mm(0.15), min_hole: mm(0.3), min_annular: mm(0.13), edge_clearance: mm(0.3) }
    }
}

impl Rules {
    /// These limits as board-wide Altium rules, named "Default".
    pub fn rule_set(&self) -> Vec<Rule> {
        let len = |c: Coord| coppercraft_rules::format_length(c);
        let mk = |kind: RuleKind, values: &[(&str, String)]| {
            let mut r = Rule::new(kind, "Default", i64::MAX / 2);
            for (k, v) in values {
                r.set(k, v.clone());
            }
            r
        };
        vec![
            mk(RuleKind::Clearance, &[("GAP", len(self.clearance)), ("GENERICCLEARANCE", len(self.clearance))]),
            mk(RuleKind::ShortCircuit, &[("ALLOWED", "FALSE".into())]),
            mk(RuleKind::UnRoutedNet, &[]),
            mk(RuleKind::Width, &[("MINLIMIT", len(self.min_width))]),
            mk(RuleKind::HoleSize, &[("ABSOLUTEVALUES", "TRUE".into()), ("MINLIMIT", len(self.min_hole))]),
            mk(RuleKind::MinimumAnnularRing, &[("MINIMUMRING", len(self.min_annular))]),
            mk(RuleKind::BoardOutlineClearance, &[("GAP", len(self.edge_clearance))]),
        ]
    }
}

/// The kinds the checker reads.
const CHECKED: &[RuleKind] = &[
    RuleKind::Clearance,
    RuleKind::ShortCircuit,
    RuleKind::UnRoutedNet,
    RuleKind::Width,
    RuleKind::HoleSize,
    RuleKind::MinimumAnnularRing,
    RuleKind::BoardOutlineClearance,
];

/// Whether [`check`] reads rules of `kind`: those in [`CHECKED`], which fall back to
/// [`Rules::default`], and those checked only where a board has such a rule.
pub fn checks(kind: &RuleKind) -> bool {
    use RuleKind as K;
    CHECKED.contains(kind)
        || matches!(
            kind,
            K::RoutingVias | K::RoutingLayers | K::DiffPairsRouting | K::MatchedLengths | K::Length | K::ViasUnderSmd | K::MaximumViaCount | K::ParallelSegment | K::RoomDefinition | K::PermittedLayers | K::SmdToCorner | K::SmdNeckDown | K::ModifiedPolygon | K::PolygonConnect | K::UnConnectedPin | K::ComponentClearance | K::SilkToSolderMaskClearance | K::SilkToSilkClearance | K::MinimumSolderMaskSliver | K::HoleToHoleClearance | K::NetAntennae | K::Height
        )
}

/// The rules [`check`] uses: the board's own, plus a [`Rules::default`] rule for each checked
/// kind the board has no rule of.
pub fn effective_rules(board: &Board) -> Vec<Rule> {
    let mut out = board.rules.clone();
    for r in Rules::default().rule_set() {
        let k = r.kind();
        if CHECKED.contains(&k) && !board.rules.iter().any(|b| b.kind() == k) {
            out.push(r);
        }
    }
    if !board.rules.iter().any(|b| b.kind() == RuleKind::ComponentClearance) {
        // Altium's default: 10 mil horizontally, infinite vertically (no VERTICALGAP).
        let mut r = Rule::new(RuleKind::ComponentClearance, "Default", i64::MAX / 2);
        r.set("GAP", coppercraft_rules::format_length(254_000));
        out.push(r);
    }
    // A scoped override leaves the default thermal relief in force for other pads.
    let has_board_wide_polygon_connect = board.rules.iter()
        .any(|rule| rule.kind() == RuleKind::PolygonConnect && rule.queries().0.is_all());
    if !has_board_wide_polygon_connect && board.items.iter().any(|i| matches!(i.kind, pcb::Kind::Pour(_))) {
        let mut r = Rule::new(RuleKind::PolygonConnect, "Default", i64::MAX);
        r.set("CONNECTSTYLE", "Relief");
        r.set("RELIEFENTRIES", "4");
        r.set("RELIEFCONDUCTORWIDTH", coppercraft_rules::format_length(254_000));
        r.set("AIRGAPWIDTH", coppercraft_rules::format_length(254_000));
        out.push(r);
    }
    // Altium's defaults for the manufacturing rules a fab order cares about: a board with none
    // of a kind is still checked against them.
    for (kind, key, gap) in MFG_DEFAULTS {
        if !board.rules.iter().any(|b| b.kind() == *kind) {
            let mut r = Rule::new(kind.clone(), "Default", i64::MAX / 2);
            r.set(key, coppercraft_rules::format_length(*gap));
            out.push(r);
        }
    }
    out
}

/// Altium's default value for each manufacturing rule kind, as (kind, key, value): hole to hole
/// and mask sliver 10 mil, silk to mask and silk to silk 0. Altium has no default Net Antennae rule.
const MFG_DEFAULTS: &[(RuleKind, &str, Coord)] = &[
    (RuleKind::HoleToHoleClearance, "GAP", 254_000),
    (RuleKind::MinimumSolderMaskSliver, "MINSOLDERMASKWIDTH", 254_000),
    (RuleKind::SilkToSolderMaskClearance, "MINSILKSCREENTOMASKGAP", 0),
    (RuleKind::SilkToSilkClearance, "SILKTOSILKCLEARANCE", 0),
];

/// The rules a run checks: [`effective_rules`] that are enabled and that the checker reads, as
/// (rule kind, rule name). Empty only when the board turned every one of them off.
pub fn evaluated_rules(board: &Board) -> Vec<(RuleKind, String)> {
    effective_rules(board).iter().filter(|r| r.enabled() && r.get("DRCCHECK") != Some("FALSE") && checks(&r.kind())).map(|r| (r.kind(), r.name().to_string())).collect()
}

/// The violation kind a rule of `kind` reports, when it has one.
pub fn violation_kind(kind: &RuleKind) -> Option<Kind> {
    use RuleKind as K;
    Some(match kind {
        K::Clearance => Kind::Clearance,
        K::ShortCircuit => Kind::Short,
        K::Width => Kind::Width,
        K::HoleSize => Kind::Hole,
        K::MinimumAnnularRing => Kind::AnnularRing,
        K::RoutingVias => Kind::ViaSize,
        K::BoardOutlineClearance => Kind::EdgeClearance,
        K::UnRoutedNet => Kind::Unrouted,
        K::ComponentClearance => Kind::ComponentClearance,
        K::SilkToSolderMaskClearance => Kind::SilkToSolderMask,
        K::SilkToSilkClearance => Kind::SilkToSilk,
        K::MinimumSolderMaskSliver => Kind::MaskSliver,
        K::HoleToHoleClearance => Kind::HoleToHole,
        K::NetAntennae => Kind::NetAntenna,
        K::Height => Kind::Height,
        K::ModifiedPolygon => Kind::UnpouredPolygon,
        K::PolygonConnect => Kind::PolygonConnect,
        K::UnConnectedPin => Kind::UnconnectedPin,
        K::RoutingLayers => Kind::RoutingLayer,
        K::DiffPairsRouting => Kind::DiffPair,
        K::MatchedLengths => Kind::MatchedLength,
        K::Length => Kind::NetLength,
        K::ParallelSegment => Kind::ParallelSegment,
        K::RoomDefinition => Kind::Room,
        K::PermittedLayers => Kind::PermittedLayer,
        K::SmdToCorner => Kind::SmdToCorner,
        K::SmdNeckDown => Kind::SmdNeckDown,
        K::ViasUnderSmd => Kind::ViaUnderSmd,
        K::MaximumViaCount => Kind::ViaCount,
        _ => return None,
    })
}

/// `0.3mm`: millimetres, at most three decimals.
fn mm_str(c: Coord) -> String {
    let s = format!("{:.3}", to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}mm")
}

/// `Clearance (Power) 0.3mm`.
fn label(r: &Rule, value: &str) -> String {
    if value.is_empty() { format!("{} ({})", r.kind(), r.name()) } else { format!("{} ({}) {value}", r.kind(), r.name()) }
}

/// What a scope expression sees of one board primitive.
#[derive(Debug, Clone)]
pub struct Info {
    kind: ObjectKind,
    net: Option<String>,
    classes: Vec<String>,
    component: Option<String>,
    footprint: Option<String>,
    layer: Option<String>,
    polygon: Option<String>,
    name: Option<String>,
    hole: Option<Coord>,
}

impl ObjectInfo for Info {
    fn kind(&self) -> ObjectKind {
        self.kind
    }
    fn net(&self) -> Option<&str> {
        self.net.as_deref()
    }
    fn net_classes(&self) -> &[String] {
        &self.classes
    }
    fn component(&self) -> Option<&str> {
        self.component.as_deref()
    }
    fn footprint(&self) -> Option<&str> {
        self.footprint.as_deref()
    }
    fn layer(&self) -> Option<&str> {
        self.layer.as_deref()
    }
    fn polygon(&self) -> Option<&str> {
        self.polygon.as_deref()
    }
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    fn has_hole(&self) -> bool {
        self.hole.is_some()
    }
    fn number(&self, property: &str) -> Option<f64> {
        match property.to_ascii_lowercase().as_str() {
            "holediameter" | "holesize" => self.hole.map(|h| h as f64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Clearance,
    Short,
    Width,
    Hole,
    AnnularRing,
    /// A via's diameter or hole outside its RoutingVias rule.
    ViaSize,
    EdgeClearance,
    Unrouted,
    /// Copper inside a keepout region.
    KeepOut,
    /// Overlapping component courtyards.
    ComponentClearance,
    /// Silkscreen on a solder mask opening.
    SilkToSolderMask,
    /// Silkscreen of two objects running into each other.
    SilkToSilk,
    /// A solder mask web between two openings too thin to make.
    MaskSliver,
    /// Two drilled holes too close together.
    HoleToHole,
    /// A track end that connects to nothing (NetAntennae).
    NetAntenna,
    /// A component taller (or shorter) than its Height rule allows.
    Height,
    /// A pour whose fill is out of date or missing (UnpouredPolygon).
    UnpouredPolygon,
    /// A pad or via joined to its pour by fewer thermal spokes than the PolygonConnect rule asks.
    PolygonConnect,
    /// A pad on a net that nothing connects to (UnConnectedPin).
    UnconnectedPin,
    /// A track or arc on a layer its RoutingLayers rule does not allow.
    RoutingLayer,
    /// A differential pair's track off its width, its two nets too close, or running apart for
    /// longer than its DiffPairsRouting rule allows.
    DiffPair,
    /// A net shorter than the longest under its MatchedLengths rule by more than the tolerance.
    MatchedLength,
    /// A net's routed length outside its Length rule's minimum or maximum.
    NetLength,
    /// A part outside the room its RoomDefinition rule keeps it in, or inside one it keeps it out of.
    Room,
    /// Tracks on different nets running side by side closer than a ParallelSegment rule allows.
    ParallelSegment,
    /// A part on a side its PermittedLayers rule bans.
    PermittedLayer,
    /// A track turning too soon after leaving an SMD pad (SMDToCorner).
    SmdToCorner,
    /// A track wider than its SMD neck-down percentage of the pad it meets (SMDNeckDown).
    SmdNeckDown,
    /// A via inside an SMD pad where the ViasUnderSMD rule forbids it.
    ViaUnderSmd,
    /// A net with more vias than its MaximumViaCount rule allows.
    ViaCount,
    /// Two tracks meeting at less than 90 degrees (an acid trap). Advice from [`acute_angles`] for
    /// design.check; DRC does not report it.
    AcuteAngle,
    /// A component's courtyard outside or overhanging the board outline. A warning: Altium has
    /// no such rule, and edge connectors often overhang on purpose.
    ComponentOffBoard,
}

impl Kind {
    /// "error", or "warning" for findings that do not stop a board being made.
    pub fn severity(self) -> &'static str {
        if matches!(self, Kind::ComponentOffBoard | Kind::AcuteAngle) { "warning" } else { "error" }
    }
}

/// What a violation points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemRef {
    /// A free board item.
    Item(Id),
    /// A pad of a component.
    Pad { designator: String, pad: String },
    /// Another primitive inside a component's footprint.
    Part { designator: String, id: Id },
}

impl std::fmt::Display for ItemRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ItemRef::Item(id) => write!(f, "item {}", id.0),
            ItemRef::Pad { designator, pad } => write!(f, "{designator}.{pad}"),
            ItemRef::Part { designator, id } => write!(f, "{designator} item {}", id.0),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Violation {
    pub kind: Kind,
    pub message: String,
    pub at: Point,
    pub items: Vec<ItemRef>,
}

struct Obj {
    layer: usize,
    /// Index into `Ctx::infos` (one per source primitive, shared by its copies).
    info: usize,
    net: Option<NetId>,
    geo: Geo,
    /// Distinct per source primitive; the copies of one through pad on every layer share it.
    owner: usize,
    key: ItemRef,
    is_pad: bool,
}

/// Objects in buckets per layer, to find the ones near a box without trying every object.
struct Near(HashMap<usize, coppercraft_geom::RectGrid>);

impl Near {
    /// Indices of the objects on `layer` whose boxes touch `r`, in object order.
    fn at(&self, layer: usize, r: Rect) -> Vec<usize> {
        let mut out = vec![];
        if let Some(grid) = self.0.get(&layer) {
            grid.any_candidate(r, |i, _| {
                out.push(i);
                false
            });
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

struct Ctx<'a> {
    board: &'a Board,
    rules: &'a [Rule],
    profile_widths: HashMap<(&'a str, Layer), Option<Coord>>,
    infos: Vec<Info>,
    layers: Vec<Layer>,
    objs: Vec<Obj>,
    out: Vec<Violation>,
    owners: usize,
    /// Centre and angle of each pad, by owner: where its thermal spokes point.
    pad_frames: HashMap<usize, (Point, f64)>,
    /// Owners of pads whose hole is not plated: their layers are not joined.
    unplated: HashSet<usize>,
    /// [`Board::stripped`] by object, looked up once per via and pad.
    stripped: HashMap<(Id, Option<&'a str>), &'a [Layer]>,
}

/// Footprint frame to world.
#[derive(Clone, Copy)]
struct Xf(Option<Placement>);

impl Xf {
    fn p(&self, p: Point) -> Point {
        self.0.map_or(p, |pl| pl.apply(p))
    }
    fn mirror(&self) -> bool {
        self.0.is_some_and(|p| p.mirror)
    }
    fn angle(&self, a: f64) -> f64 {
        self.0.map_or(a, |p| p.angle(a))
    }
    fn arc(&self, a: &Arc) -> Arc {
        match self.0 {
            None => *a,
            Some(pl) => Arc { centre: pl.apply(a.centre), radius: a.radius, start: pl.angle(a.start), sweep: if pl.mirror { -a.sweep } else { a.sweep } },
        }
    }
}

/// Run every check on a board, driven by its rules (see [`effective_rules`]). A rule with
/// `DRCCHECK=FALSE` still guides routing but is checked as if disabled (an Altium design whose
/// batch DRC leaves that rule kind out imports this way).
pub fn check(board: &Board) -> Vec<Violation> {
    let mut rules = effective_rules(board);
    for r in rules.iter_mut().filter(|r| r.get("DRCCHECK") == Some("FALSE")) {
        r.set_enabled(false);
    }
    check_rules(board, &rules)
}

/// Run every check with exactly `rules` (no fallbacks).
pub fn check_rules(board: &Board, rules: &[Rule]) -> Vec<Violation> {
    let mut cx = Ctx::flatten(board, rules);
    cx.pairs(board);
    cx.edges(board);
    cx.fab(board);
    cx.mfg(board);
    cx.routing(board);
    cx.vias();
    cx.placement(board);
    cx.parallel();
    cx.smd_entry();
    cx.hispeed(board);
    names::rewrite(board, &mut cx.out);
    cx.out
}

/// Copper layers in stack order (top first).
fn copper_layers(board: &Board) -> Vec<Layer> {
    let layers: Vec<Layer> = board.stack.layers.iter().filter(|l| matches!(l.kind, StackKind::Signal | StackKind::Plane)).filter_map(|l| l.layer).collect();
    if layers.is_empty() { vec![Layer::Copper(0), Layer::Copper(1)] } else { layers }
}

/// The board outline and cutouts as straight segments.
fn edge_segs(board: &Board) -> Vec<(Point, Point)> {
    let mut segs: Vec<(Point, Point)> = vec![];
    for e in board.outline.iter().chain(board.cutouts.iter().flatten()) {
        match e {
            Edge::Line { a, b } => segs.push((*a, *b)),
            Edge::Arc { arc } => segs.extend(arc.flatten(2000).windows(2).map(|w| (w[0], w[1]))),
        }
    }
    // Board cutout regions, placed in the editor or held by a footprint, are edges too.
    for o in coppercraft_pour::cutout_regions(board) {
        segs.extend((0..o.len()).map(|k| (o[k], o[(k + 1) % o.len()])));
    }
    segs
}

fn rotated(pts: &[Point], c: Point, angle: f64) -> Vec<Point> {
    pts.iter().map(|p| p.rotated(angle) + c).collect()
}

fn oval(at: Point, w: Coord, h: Coord, angle: f64) -> Geo {
    let (long, short) = (w.max(h), w.min(h));
    let half = (long - short) / 2;
    let dir = if w >= h { pt(half, 0) } else { pt(0, half) }.rotated(angle);
    Geo::capsule(at - dir, at + dir, short)
}

fn rounded_rect(c: Point, w: Coord, h: Coord, r: Coord, angle: f64) -> Vec<Point> {
    let (hw, hh) = (w / 2 - r, h / 2 - r);
    let mut pts = vec![];
    for (k, (sx, sy)) in [(1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().enumerate() {
        for i in 0..=6 {
            let a = k as f64 * 90.0 + 90.0 * i as f64 / 6.0;
            pts.push(pt(sx * hw, sy * hh) + Point::polar(Point::ZERO, r, a));
        }
    }
    rotated(&pts, c, angle)
}

fn pad_geo(at: Point, angle: f64, shape: PadShape, size: Point) -> Option<Geo> {
    let (w, h) = (size.x, size.y);
    if w <= 0 || h <= 0 {
        return None;
    }
    let (hw, hh) = (w / 2, h / 2);
    Some(match shape {
        PadShape::Round => oval(at, w, h, angle),
        PadShape::Rect => Geo::polygon(vec![rotated(&[pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)], at, angle)]),
        PadShape::Octagon => {
            let k = w.min(h) / 4;
            Geo::polygon(vec![rotated(&[pt(hw - k, -hh), pt(hw, -hh + k), pt(hw, hh - k), pt(hw - k, hh), pt(-hw + k, hh), pt(-hw, hh - k), pt(-hw, -hh + k), pt(-hw + k, -hh)], at, angle)])
        }
        PadShape::RoundRect(pct) => {
            let r = (w.min(h) as f64 / 2.0 * f64::from(pct) / 100.0).round() as Coord;
            if r <= 0 {
                return pad_geo(at, angle, PadShape::Rect, size);
            }
            if 2 * r >= w.min(h) {
                return Some(oval(at, w, h, angle));
            }
            Geo::polygon(vec![rounded_rect(at, w, h, r, angle)])
        }
    })
}

/// The plated barrel of a hole or slot: what is left of a pad on a layer it has no pad on.
fn hole_geo(at: Point, angle: f64, h: &Hole) -> Geo {
    let half = h.slot.filter(|s| *s > h.diameter).map_or(Point::ZERO, |len| pt((len - h.diameter) / 2, 0).rotated(angle));
    Geo::capsule(at - half, at + half, h.diameter)
}

impl<'a> Ctx<'a> {
    /// The objects `keep` picks, bucketed for [`Near::at`].
    fn near(&self, keep: impl Fn(&Obj) -> bool) -> Near {
        let mut grids: HashMap<usize, coppercraft_geom::RectGrid> = HashMap::new();
        for (i, o) in self.objs.iter().enumerate().filter(|(_, o)| keep(o)) {
            grids.entry(o.layer).or_insert_with(|| coppercraft_geom::RectGrid::new(1_000_000)).insert(i, o.geo.bbox);
        }
        Near(grids)
    }

    /// Every copper primitive of the board, checking sizes against `rules` on the way.
    fn flatten(board: &'a Board, rules: &'a [Rule]) -> Ctx<'a> {
        let mut cx = Ctx { board, rules, profile_widths: HashMap::new(), infos: vec![], layers: copper_layers(board), objs: vec![], out: vec![], owners: 0, pad_frames: HashMap::new(), unplated: HashSet::new(), stripped: board.stripped.iter().map(|s| ((s.id, s.pad.as_deref()), &s.layers[..])).collect() };
        for item in &board.items {
            cx.item(item, Xf(None), None);
        }
        for comp in &board.components {
            for item in &comp.footprint.items {
                cx.item(item, Xf(Some(comp.placement.xf())), Some(comp));
            }
        }
        cx
    }

    fn n(&self) -> usize {
        self.layers.len()
    }

    fn cu_pos(&self, l: Layer) -> Option<usize> {
        self.layers.iter().position(|x| *x == l).or(match l {
            Layer::Copper(i) if (i as usize) < self.n() => Some(i as usize),
            _ => None,
        })
    }

    /// World copper layer positions a primitive on `l` lands on.
    fn targets(&self, l: Layer, mirror: bool) -> Vec<usize> {
        match l {
            Layer::Copper(_) | Layer::Plane(_) => self.cu_pos(l).map(|p| if mirror { self.n() - 1 - p } else { p }).into_iter().collect(),
            Layer::MultiLayer => (0..self.n()).collect(),
            _ => vec![],
        }
    }

    fn add(&mut self, layer: usize, net: Option<NetId>, geo: Geo, owner: usize, key: &ItemRef, is_pad: bool) {
        self.objs.push(Obj { layer, info: owner, net, geo, owner, key: key.clone(), is_pad });
    }

    /// Altium's name for a layer as seen from the world (after a bottom-side flip).
    fn layer_name(&self, l: Layer, mirror: bool) -> Option<String> {
        match l {
            Layer::MultiLayer => Some("MultiLayer".into()),
            Layer::Copper(_) => {
                let p = *self.targets(l, mirror).first()?;
                Some(if p == 0 {
                    "Top Layer".into()
                } else if p + 1 == self.n() {
                    "Bottom Layer".into()
                } else {
                    format!("Mid-Layer {p}")
                })
            }
            Layer::Plane(i) => Some(format!("Internal Plane {i}")),
            _ => None,
        }
    }

    fn info(&self, item: &Item, xf: Xf, comp: Option<&Component>) -> Info {
        let (kind, layer, net, polygon, name, hole) = match &item.kind {
            pcb::Kind::Track { layer, .. } => (ObjectKind::Track, Some(*layer), item.net, None, None, None),
            pcb::Kind::Arc { layer, .. } => (ObjectKind::Arc, Some(*layer), item.net, None, None, None),
            pcb::Kind::Via(v) => (ObjectKind::Via, Some(Layer::MultiLayer), item.net, None, None, Some(v.hole)),
            pcb::Kind::Pad(p) => (ObjectKind::Pad, Some(p.layer), p.net.or(item.net), None, Some(p.name.clone()), p.hole.as_ref().map(|h| h.diameter)),
            pcb::Kind::Fill { layer, .. } => (ObjectKind::Fill, Some(*layer), item.net, None, None, None),
            pcb::Kind::Region { layer, .. } => (ObjectKind::Region, Some(*layer), item.net, None, None, None),
            pcb::Kind::Text(t) => (ObjectKind::Text, Some(t.layer), item.net, None, None, None),
            pcb::Kind::Pour(p) => (ObjectKind::Polygon, Some(p.layer), p.net.or(item.net), Some(p.name.clone()), Some(p.name.clone()), None),
            pcb::Kind::Dimension(d) => (ObjectKind::Other, Some(d.layer), None, None, None, None),
        };
        let net = net.and_then(|n| self.board.net_name(n)).map(str::to_string);
        let classes = net.as_ref().map_or_else(Vec::new, |n| self.board.classes.iter().filter(|c| c.nets.iter().any(|x| x == n)).map(|c| c.name.clone()).collect());
        Info {
            kind,
            net,
            classes,
            component: comp.map(|c| c.designator.clone()),
            footprint: comp.map(|c| c.footprint.name.clone()),
            layer: layer.and_then(|l| self.layer_name(l, xf.mirror())),
            polygon,
            name,
            hole,
        }
    }

    fn item(&mut self, item: &Item, xf: Xf, comp: Option<&Component>) {
        let owner = self.owners;
        self.owners += 1;
        let info = self.info(item, xf, comp);
        self.infos.push(info);
        let designator = comp.map(|c| c.designator.as_str());
        let key = match (&item.kind, designator) {
            (pcb::Kind::Pad(p), Some(d)) => ItemRef::Pad { designator: d.to_string(), pad: p.name.clone() },
            (_, Some(d)) => ItemRef::Part { designator: d.to_string(), id: item.id },
            (_, None) => ItemRef::Item(item.id),
        };
        match &item.kind {
            pcb::Kind::Track { layer, a, b, width } => {
                if layer.is_copper() {
                    self.width(owner, (*layer, xf.mirror()), *width, &key, xf.p(*a));
                }
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::capsule(xf.p(*a), xf.p(*b), *width), owner, &key, false);
                }
            }
            pcb::Kind::Arc { layer, arc, width } => {
                let arc = xf.arc(arc);
                // Finer than [`SLACK`], so a chord's sagitta cannot fail a gap drawn at the rule.
                let pts = arc.flatten(ARC_TOLERANCE);
                if layer.is_copper() {
                    self.width(owner, (*layer, xf.mirror()), *width, &key, arc.start_point());
                }
                for t in self.targets(*layer, xf.mirror()) {
                    for w in pts.windows(2) {
                        self.add(t, item.net, Geo::capsule(w[0], w[1], *width), owner, &key, false);
                    }
                }
            }
            pcb::Kind::Via(v) => self.via(item, v, xf, owner, &key),
            pcb::Kind::Pad(p) => self.pad(item, p, comp.map(|c| c.id), xf, owner, &key),
            pcb::Kind::Fill { layer, a, b, angle } => {
                let c = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                let (hw, hh) = ((b.x - a.x).abs() / 2, (b.y - a.y).abs() / 2);
                let ring: Vec<Point> = [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)].iter().map(|p| xf.p(p.rotated(*angle) + c)).collect();
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::polygon(vec![ring.clone()]), owner, &key, false);
                }
            }
            pcb::Kind::Region { layer, polygon, kind: RegionKind::Copper | RegionKind::Teardrop } => {
                let rings = std::iter::once(&polygon.outline).chain(polygon.holes.iter()).map(|r| r.iter().map(|p| xf.p(*p)).collect()).collect::<Vec<Vec<Point>>>();
                for t in self.targets(*layer, xf.mirror()) {
                    self.add(t, item.net, Geo::polygon(rings.clone()), owner, &key, false);
                }
            }
            pcb::Kind::Pour(p) => {
                for g in &p.fill {
                    let rings = std::iter::once(&g.outline).chain(g.holes.iter()).map(|r| r.iter().map(|q| xf.p(*q)).collect()).collect::<Vec<Vec<Point>>>();
                    for t in self.targets(p.layer, xf.mirror()) {
                        self.add(t, p.net.or(item.net), Geo::polygon(rings.clone()), owner, &key, false);
                    }
                }
            }
            pcb::Kind::Text(t) if t.layer.is_copper() => self.text(t, xf, item.net, owner, &key),
            // One owner for all it draws, so its own lines and text never clash.
            pcb::Kind::Dimension(d) if d.layer.is_copper() => {
                for kind in d.shapes() {
                    match kind {
                        pcb::Kind::Track { layer, a, b, width } => {
                            for t in self.targets(layer, xf.mirror()) {
                                self.add(t, item.net, Geo::capsule(xf.p(a), xf.p(b), width), owner, &key, false);
                            }
                        }
                        pcb::Kind::Arc { layer, arc, width } => {
                            let pts = xf.arc(&arc).flatten(ARC_TOLERANCE);
                            for t in self.targets(layer, xf.mirror()) {
                                for w in pts.windows(2) {
                                    self.add(t, item.net, Geo::capsule(w[0], w[1], width), owner, &key, false);
                                }
                            }
                        }
                        pcb::Kind::Text(text) => self.text(&text, xf, item.net, owner, &key),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Copper text as the Gerber plots it: its strokes, or its filled TrueType outlines.
    fn text(&mut self, t: &Text, xf: Xf, net: Option<NetId>, owner: usize, key: &ItemRef) {
        let placed = xf.0.map_or_else(|| t.clone(), |pl| font::placed_text(t, &pl));
        let geos: Vec<Geo> = if placed.font.is_stroke() {
            font::board_text(&placed).into_iter().map(|(a, b)| Geo::capsule(a, b, t.stroke)).collect()
        } else {
            font::board_outline(&placed).into_iter().map(|g| Geo::polygon(std::iter::once(g.outline).chain(g.holes).collect())).collect()
        };
        for p in self.targets(t.layer, xf.mirror()) {
            for geo in &geos {
                self.add(p, net, geo.clone(), owner, key, false);
            }
        }
    }

    fn width(&mut self, owner: usize, (layer, mirror): (Layer, bool), width: Coord, key: &ItemRef, at: Point) {
        let Some(r) = applicable(self.rules, &RuleKind::Width, &self.infos[owner], None) else { return };
        let RuleValues::Width(w) = r.values() else { return };
        let profile = r.get("IMPEDANCEPROFILE").and_then(|name| {
            let position = *self.targets(layer, mirror).first()?;
            let layer = self.layers[position];
            *self.profile_widths.entry((name, layer))
                .or_insert_with(|| world::profile_width(r, &self.board.stack, &self.board.impedance, layer))
        });
        let (min, max) = profile.map_or_else(
            || (w.limits.min.map(|l| l.0), w.limits.max.map(|l| l.0)),
            |width| (Some(width - SLACK as Coord), Some(width + SLACK as Coord)),
        );
        let range = match (min, max) {
            (Some(a), Some(b)) => format!("{}..{}", mm_str(a), mm_str(b)),
            (Some(a), None) => format!("min {}", mm_str(a)),
            (None, Some(b)) => format!("max {}", mm_str(b)),
            (None, None) => return,
        };
        let msg = if min.is_some_and(|m| width < m) {
            "under the minimum"
        } else if max.is_some_and(|m| width > m) {
            "over the maximum"
        } else {
            return;
        };
        self.out.push(Violation { kind: Kind::Width, message: format!("{}: {key}: width {:.3} mm is {msg}", label(r, &range), to_mm(width)), at, items: vec![key.clone()] });
    }

    fn hole(&mut self, owner: usize, dia: Coord, ring: Option<Coord>, key: &ItemRef, at: Point) {
        let info = &self.infos[owner];
        if let Some(r) = applicable(self.rules, &RuleKind::HoleSize, info, None)
            && let RuleValues::HoleSize(h) = r.values()
            && h.absolute != Some(false)
        {
            let (min, max) = (h.min.map(|l| l.0), h.max.map(|l| l.0));
            let bad = if min.is_some_and(|m| dia < m) {
                Some(("under the minimum", min.unwrap_or_default()))
            } else if max.is_some_and(|m| dia > m) {
                Some(("over the maximum", max.unwrap_or_default()))
            } else {
                None
            };
            if let Some((msg, limit)) = bad {
                let m = format!("{}: {key}: hole {:.3} mm is {msg} {}", label(r, ""), to_mm(dia), mm_str(limit));
                self.out.push(Violation { kind: Kind::Hole, message: m, at, items: vec![key.clone()] });
            }
        }
        if let Some(copper) = ring
            && let Some(r) = applicable(self.rules, &RuleKind::MinimumAnnularRing, &self.infos[owner], None)
            && let Some(min) = r.length("MINIMUMRING")
        {
            let ring = (copper - dia) / 2;
            if ring < min.0 {
                let m = format!("{}: {key}: annular ring {:.3} mm is under the minimum", label(r, &mm_str(min.0)), to_mm(ring));
                self.out.push(Violation { kind: Kind::AnnularRing, message: m, at, items: vec![key.clone()] });
            }
        }
    }

    fn via(&mut self, item: &Item, v: &Via, xf: Xf, owner: usize, key: &ItemRef) {
        let at = xf.p(v.at);
        self.hole(owner, v.hole, Some(v.diameter), key, at);
        self.via_size(owner, v, key, at);
        let (Some(a), Some(b)) = (self.cu_pos(v.from), self.cu_pos(v.to)) else {
            return;
        };
        let bare = self.stripped.get(&(item.id, None)).copied().unwrap_or_default();
        for p in a.min(b)..=a.max(b) {
            // Without a pad on a layer, only the barrel is there.
            let size = if bare.contains(&self.layers[p]) { v.hole } else { v.diameter };
            self.add(p, item.net, Geo::capsule(at, at, size), owner, key, false);
        }
    }

    /// RoutingVias: the via's diameter and hole within the rule's min..max.
    fn via_size(&mut self, owner: usize, v: &Via, key: &ItemRef, at: Point) {
        let Some(r) = applicable(self.rules, &RuleKind::RoutingVias, &self.infos[owner], None) else { return };
        let RuleValues::RoutingVias(rv) = r.values() else { return };
        let checks = [("diameter", v.diameter, rv.min_width.map(|l| l.0), rv.max_width.map(|l| l.0)), ("hole", v.hole, rv.min_hole.map(|l| l.0), rv.max_hole.map(|l| l.0))];
        for (what, size, min, max) in checks {
            let (msg, limit) = if let Some(m) = min.filter(|m| size < *m) {
                ("under the minimum", m)
            } else if let Some(m) = max.filter(|m| size > *m) {
                ("over the maximum", m)
            } else {
                continue;
            };
            let m = format!("{}: {key}: via {what} {:.3} mm is {msg} {}", label(r, ""), to_mm(size), mm_str(limit));
            self.out.push(Violation { kind: Kind::ViaSize, message: m, at, items: vec![key.clone()] });
        }
    }

    fn pad(&mut self, item: &Item, pad: &Pad, comp: Option<Id>, xf: Xf, owner: usize, key: &ItemRef) {
        let n = self.n();
        let at = xf.p(pad.at);
        let angle = xf.angle(pad.angle);
        self.pad_frames.insert(owner, (at, angle));
        let net = pad.net.or(item.net);
        if pad.hole.as_ref().is_some_and(|h| !h.plated) {
            self.unplated.insert(owner);
        }
        let positions: Vec<usize> = match pad.layer {
            Layer::MultiLayer => (0..n).collect(),
            l => self.cu_pos(l).into_iter().collect(),
        };
        // A drill goes through every layer, whether or not the pad has copper there.
        let slot_len = pad.hole.as_ref().map_or(0, |h| h.slot.map_or(h.diameter, |s| s.max(h.diameter)));
        for p in 0..n {
            let has_pad = positions.contains(&p);
            if !has_pad && pad.hole.is_none() {
                continue;
            }
            let (shape, size) = if p + 1 == n && n > 1 { pad.bottom.unwrap_or((pad.shape, pad.size)) } else { (pad.shape, pad.size) };
            let wp = if xf.mirror() { n - 1 - p } else { p };
            let owned = comp.and_then(|c| self.stripped.get(&(c, Some(pad.name.as_str())))).or_else(|| self.stripped.get(&(item.id, None)));
            let barrel = pad.hole.as_ref().filter(|h| h.plated && owned.is_some_and(|l| l.contains(&self.layers[wp])));
            if let Some(h) = barrel {
                self.add(wp, net, hole_geo(at, angle, h), owner, key, true);
                continue;
            }
            // As the Gerber has it: a non-plated pad no bigger than its hole has no copper.
            let bare = pad.hole.as_ref().is_some_and(|h| !h.plated && size.x <= slot_len && size.y <= h.diameter);
            if has_pad && !bare && let Some(g) = pad_geo(at, angle, shape, size) {
                self.add(wp, net, g, owner, key, true);
            }
            // Where the pad does not cover the drill, the hole itself is in the way: a plated
            // one is copper of the pad's net, any other keeps all copper out.
            if let Some(h) = &pad.hole
                && (bare || !has_pad || size.x < slot_len || size.y < h.diameter)
            {
                self.add(wp, net.filter(|_| h.plated), hole_geo(at, angle, h), owner, key, true);
            }
        }
        if let Some(h) = &pad.hole {
            let ring = (h.plated && h.slot.is_none()).then(|| pad.size.x.min(pad.size.y));
            self.hole(owner, h.diameter, ring, key, at);
        }
    }

    /// Start with copies of one continuous primitive joined, such as a via on several layers.
    /// A pour can produce several isolated polygons, so its pieces must contact other copper.
    fn copper_islands(&self) -> Uf {
        let mut uf = Uf::new(self.objs.len());
        let mut first = HashMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            if self.infos[o.info].kind == ObjectKind::Polygon || self.unplated.contains(&o.owner) {
                continue;
            }
            if let Some(&j) = first.get(&o.owner) {
                uf.union(i, j);
            } else {
                first.insert(o.owner, i);
            }
        }
        uf
    }

    /// One object for each island of each netted pad, pads in order. A non-plated pad has a
    /// side on each layer: the sides with nothing joined to them are left out when another has,
    /// and count as one when none has.
    fn pad_islands(&self, uf: &mut Uf) -> Vec<(usize, usize)> {
        let mut size: HashMap<usize, usize> = HashMap::new();
        for i in 0..self.objs.len() {
            *size.entry(uf.find(i)).or_default() += 1;
        }
        let pads: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].is_pad && self.objs[i].net.is_some()).collect();
        let mut out = vec![];
        for sides in pads.chunk_by(|&a, &b| self.objs[a].owner == self.objs[b].owner) {
            let mut roots: Vec<(usize, usize)> = sides.iter().map(|&i| (uf.find(i), i)).collect();
            if self.unplated.contains(&self.objs[sides[0]].owner) && roots.iter().any(|(r, _)| size[r] > 1) {
                roots.retain(|(r, _)| size[r] > 1);
            } else {
                roots.truncate(1);
            }
            out.extend(roots);
        }
        out
    }

    /// Clearance, shorts and connectivity, from one sweep over each layer.
    fn pairs(&mut self, board: &Board) {
        let margin = of_kind(self.rules, &RuleKind::Clearance).iter().filter_map(|r| r.length("GAP")).map(|l| l.0).max().unwrap_or(0).max(0);
        // Different nets (or one without a net): rules scoped to same-net pairs do not apply.
        let clearances: Vec<&Rule> = of_kind(self.rules, &RuleKind::Clearance)
            .into_iter()
            .filter(|r| !matches!(r.get("NETSCOPE").map(<NetScope as coppercraft_rules::values::Field>::parse), Some(Some(NetScope::SameNet))))
            .collect();
        let mut uf = self.copper_islands();
        // One violation per pair of items, at their closest pieces (a pour is many pieces).
        let mut seen: HashMap<(Kind, ItemRef, ItemRef), (usize, f64)> = HashMap::new();
        let mut found = vec![];
        for layer in 0..self.n() {
            let mut idx: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].layer == layer).collect();
            idx.sort_by_key(|&i| self.objs[i].geo.bbox.min.x);
            for (a, &i) in idx.iter().enumerate() {
                let bi = self.objs[i].geo.bbox;
                for &j in &idx[a + 1..] {
                    let bj = self.objs[j].geo.bbox;
                    if bj.min.x > bi.max.x + margin {
                        break;
                    }
                    if bj.min.y > bi.max.y + margin || bj.max.y < bi.min.y - margin {
                        continue;
                    }
                    let (oi, oj) = (&self.objs[i], &self.objs[j]);
                    let same = oi.net.is_some() && oi.net == oj.net;
                    // Pieces of one pour join only where they touch; other pieces of one item never clash.
                    if !same && (oi.owner == oj.owner || (oi.net.is_none() && oj.net.is_none())) || same && uf.find(i) == uf.find(j) {
                        continue;
                    }
                    // Nothing at `margin` or beyond can short or break a clearance.
                    let Some((d, at)) = distance_within(&oi.geo, &oj.geo, (margin as f64).max(TOUCH) + 1.0) else { continue };
                    if same {
                        if d <= TOUCH {
                            uf.union(i, j);
                        }
                        continue;
                    }
                    let both = oi.net.is_some() && oj.net.is_some();
                    let (ia, ib) = (&self.infos[oi.info], &self.infos[oj.info]);
                    let (kind, message) = if both && d <= TOUCH {
                        let Some(r) = applicable(self.rules, &RuleKind::ShortCircuit, ia, Some(ib)) else { continue };
                        if matches!(r.values(), RuleValues::ShortCircuit(sc) if sc.allowed == Some(true)) {
                            continue;
                        }
                        (Kind::Short, format!("{}: {{a}} and {{b}} on different nets touch", label(r, "")))
                    } else {
                        // No clearance rule asks for more than `margin`.
                        if d + SLACK >= margin as f64 {
                            continue;
                        }
                        let Some(&r) = clearances.iter().find(|r| r.applies(ia, Some(ib))) else { continue };
                        let Some(gap) = r.length("GAP") else { continue };
                        if d + SLACK >= gap.0 as f64 {
                            continue;
                        }
                        (Kind::Clearance, format!("{}: {{a}} and {{b}} are {:.3} mm apart", label(r, &mm_str(gap.0)), to_mm(d.max(0.0).round() as Coord)))
                    };
                    let (ka, kb) = if oi.key <= oj.key { (oi.key.clone(), oj.key.clone()) } else { (oj.key.clone(), oi.key.clone()) };
                    let message = message.replace("{a}", &ka.to_string()).replace("{b}", &kb.to_string());
                    let v = Violation { kind, message, at, items: vec![ka.clone(), kb.clone()] };
                    match seen.get_mut(&(kind, ka.clone(), kb.clone())) {
                        Some((k, best)) if d < *best => {
                            found[*k] = v;
                            *best = d;
                        }
                        Some(_) => {}
                        None => {
                            seen.insert((kind, ka, kb), (found.len(), d));
                            found.push(v);
                        }
                    }
                }
            }
        }
        self.out.extend(found);
        self.unrouted(board, &mut uf);
    }

    fn unrouted(&mut self, board: &Board, uf: &mut Uf) {
        let mut islands: HashMap<NetId, Vec<(usize, usize)>> = HashMap::new();
        let pads = self.pad_islands(uf);
        // The islands each non-plated pad has a side on.
        let mut split: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
        for &(root, i) in &pads {
            let o = &self.objs[i];
            if self.unplated.contains(&o.owner) {
                split.entry(o.owner).or_insert((i, vec![])).1.push(root);
            }
        }
        for (root, i) in pads {
            let Some(net) = self.objs[i].net else { continue };
            let list = islands.entry(net).or_default();
            if !list.iter().any(|(r, _)| *r == root) {
                list.push((root, i));
            }
        }
        let mut nets: Vec<_> = islands.into_iter().collect();
        nets.sort_by_key(|(n, _)| *n);
        for (net, list) in nets {
            let name = board.net_name(net).unwrap_or("?");
            let (_, head) = list[0];
            let Some(rule) = applicable(self.rules, &RuleKind::UnRoutedNet, &self.infos[self.objs[head].info], None) else { continue };
            let tag = label(rule, "");
            for &(root, i) in &list[1..] {
                let o = &self.objs[i];
                let at = o.geo.bbox.centre();
                let to = &self.objs[head].key;
                // A pad with a side on each island is where the net is broken.
                let through = split.values().filter(|(_, roots)| roots.contains(&list[0].0) && roots.contains(&root)).map(|&(i, _)| i).min();
                let message = if let Some(p) = through {
                    format!("{tag}: net {name}: the two sides of {} are not connected (its hole is not plated): join them with a via, or plate the pad", self.objs[p].key)
                } else {
                    format!("{tag}: net {name}: {} is not connected to {to}", o.key)
                };
                self.out.push(Violation { kind: Kind::Unrouted, message, at, items: vec![self.objs[head].key.clone(), o.key.clone()] });
            }
        }
    }

    /// Copper too close to the board edge or a cutout.
    fn edges(&mut self, board: &Board) {
        let segs = edge_segs(board);
        if segs.is_empty() {
            return;
        }
        let edge: Vec<Geo> = segs.iter().map(|(a, b)| Geo::capsule(*a, *b, 0)).collect();
        let mut seen: HashSet<ItemRef> = HashSet::new();
        let mut found = vec![];
        for o in &self.objs {
            if seen.contains(&o.key) {
                continue;
            }
            let Some(rule) = applicable(self.rules, &RuleKind::BoardOutlineClearance, &self.infos[o.info], None) else { continue };
            let Some(limit) = rule.length("GAP").map(|l| l.0) else { continue };
            let probe: Rect = o.geo.bbox.inflate(limit);
            let mut best: Option<(f64, Point)> = None;
            for (e, (a, b)) in edge.iter().zip(&segs) {
                if !probe.intersects(&Rect::new(*a, *b)) {
                    continue;
                }
                let (d, at) = distance(&o.geo, e);
                if d + SLACK < limit as f64 && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, at));
                }
            }
            if let Some((d, at)) = best {
                seen.insert(o.key.clone());
                let message = format!("{}: {} is {:.3} mm from the board edge", label(rule, &mm_str(limit)), o.key, to_mm(d.max(0.0).round() as Coord));
                found.push(Violation { kind: Kind::EdgeClearance, message, at, items: vec![o.key.clone()] });
            }
        }
        self.out.extend(found);
    }
}

impl PartialOrd for ItemRef {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ItemRef {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.to_string().cmp(&other.to_string())
    }
}

struct Uf(Vec<usize>);

impl Uf {
    fn new(n: usize) -> Uf {
        Uf((0..n).collect())
    }
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

#[cfg(test)]
mod tests;
