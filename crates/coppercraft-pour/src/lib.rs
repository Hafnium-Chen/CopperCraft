//! Polygon pour (copper fill). A pour's fill is its outline, inside the board less the edge
//! clearance, with every copper object of another net cut away at the clearance. Pads of the
//! pour's net join through thermal reliefs (or directly), same-net tracks and vias merge, necks
//! narrower than the minimum width are opened away and islands with no same-net copper dropped.
//! Units are integer nanometres, Y up.

mod flat;
mod geo;
mod plane;

use coppercraft_geom::{Coord, Point, Polygon, mil, mm};
use coppercraft_model::Id;
use coppercraft_model::pcb::{Board, Component, Edge, Item, Kind, Layer, PourConnect, PourSettings, RegionKind, Rule, RuleKind};
use coppercraft_model::rules::{ObjectInfo, ObjectKind, of_kind, values::{ConnectStyle, RuleValues}};
use flat::{Cu, Role};
use geo::{Contour, Shapes};
use i_overlay::core::overlay_rule::OverlayRule;

/// How a same-net pad or via joins the pour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Connect {
    /// The pour flows straight into the copper.
    Direct,
    /// An air gap around the copper bridged by spokes.
    Relief {
        spokes: u8,
        /// Angle of the first spoke from the pad's own axis: 0 puts spokes on the axes, 45 on the diagonals.
        angle: f64,
        conductor_width: Coord,
        air_gap: Coord,
    },
    /// Not connected: kept clear like copper of another net.
    None,
}

impl Connect {
    /// Altium's default polygon connect style: relief, 4 spokes at 90 degrees, 10 mil wide, 10 mil gap.
    pub fn altium_relief() -> Connect {
        Connect::Relief { spokes: 4, angle: 0.0, conductor_width: mil(10.0), air_gap: mil(10.0) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Gap to copper of other nets.
    pub clearance: Coord,
    /// Gap to the board edge and board cutouts.
    pub edge_clearance: Coord,
    /// How pads of the pour's net connect.
    pub pads: Connect,
    /// How vias of the pour's net connect.
    pub vias: Connect,
    /// Copper narrower than this is removed (necks and slivers). Zero keeps everything.
    pub min_width: Coord,
    /// Drop fill pieces touching no copper of the pour's net. A pour with `remove_islands` off
    /// keeps them either way.
    pub remove_islands: bool,
    /// Largest error allowed when arcs and circles become straight edges. Obstacles are
    /// approximated from the outside, so the error never eats into a clearance.
    pub tolerance: Coord,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            clearance: mil(10.0),
            // Matches coppercraft-drc's default board edge check.
            edge_clearance: mm(0.3),
            pads: Connect::altium_relief(),
            vias: Connect::Direct,
            min_width: mil(5.0),
            remove_islands: true,
            tolerance: mm(0.005),
        }
    }
}

impl Settings {
    /// Defaults, overridden by the board's Clearance and PolygonConnect rules where it has them
    /// (of several, the board-wide one with the best priority).
    pub fn from_board(board: &Board) -> Settings {
        let mut s = Settings::default();
        use coppercraft_model::rules::board_wide;
        if let Some(gap) = board_wide(&board.rules, &RuleKind::Clearance).and_then(|r| r.length("GAP")) {
            s.clearance = gap.0;
        }
        if let Some(rule) = board_wide(&board.rules, &RuleKind::PolygonConnect).filter(|rule| rule.queries().0.is_all()) {
            s.pads = Connect::from_rule(rule, s.clearance).unwrap_or(s.pads);
        }
        s
    }
}

impl Connect {
    fn from_rule(rule: &Rule, clearance: Coord) -> Option<Connect> {
        let RuleValues::PolygonConnect(p) = rule.values() else { return None };
        Some(match p.style {
            Some(ConnectStyle::Direct) => Connect::Direct,
            Some(ConnectStyle::NoConnect) => Connect::None,
            _ => Connect::Relief {
                spokes: p.entries.map_or(4, |e| e.clamp(0, 255) as u8),
                angle: if p.angle.is_some_and(|a| (a - 45.0).abs() < 0.5) { 45.0 } else { 0.0 },
                conductor_width: p.conductor_width.map_or(clearance, |l| l.0),
                air_gap: p.air_gap.map_or(clearance, |l| l.0),
            },
        })
    }

    fn from_model(c: PourConnect) -> Connect {
        match c {
            PourConnect::Direct => Connect::Direct,
            PourConnect::None => Connect::None,
            PourConnect::Relief { spokes, angle, width, air_gap } => Connect::Relief { spokes, angle, conductor_width: width, air_gap },
        }
    }

    /// As stored in a pour's settings.
    pub fn to_model(self) -> PourConnect {
        match self {
            Connect::Direct => PourConnect::Direct,
            Connect::None => PourConnect::None,
            Connect::Relief { spokes, angle, conductor_width, air_gap } => PourConnect::Relief { spokes, angle, width: conductor_width, air_gap },
        }
    }
}

impl Settings {
    /// These settings with a pour's own overrides applied. [`pour`] does this itself.
    pub fn with_pour(&self, o: &PourSettings) -> Settings {
        let mut s = self.clone();
        s.clearance = o.clearance.unwrap_or(s.clearance);
        s.edge_clearance = o.edge_clearance.unwrap_or(s.edge_clearance);
        s.min_width = o.min_width.unwrap_or(s.min_width);
        s.pads = o.pads.map_or(s.pads, Connect::from_model);
        s.vias = o.vias.map_or(s.vias, Connect::from_model);
        s
    }
}

/// Grow a pad outline using the same rounded expansion as a pour's thermal gap.
pub fn offset_pad_border(outline: &[Point], offset: Coord) -> Vec<Point> {
    if outline.len() < 3 || offset <= 0 {
        return outline.to_vec();
    }
    let contour = geo::ring(outline, true);
    let mut expanded = vec![contour.clone()];
    geo::stroke_ring(&contour, offset as f64, mm(0.001) as f64, &mut expanded);
    geo::union(&expanded).into_iter().next()
        .and_then(|shape| shape.into_iter().next())
        .map_or_else(Vec::new, |ring| ring.into_iter().map(geo::point).collect())
}

/// Connection style for a target with the effective pour settings already applied.
pub fn polygon_connection(settings: &Settings, overrides: &PourSettings, rule: Option<&Rule>, via: bool) -> Connect {
    let (explicit, fallback) = if via { (overrides.vias, settings.vias) } else { (overrides.pads, settings.pads) };
    if explicit.is_some() {
        return fallback;
    }
    // Keep the default direct via connection unless a rule explicitly scopes a via.
    rule.filter(|rule| !via || !rule.queries().0.is_all())
        .and_then(|rule| Connect::from_rule(rule, settings.clearance))
        .unwrap_or(fallback)
}

struct ThermalScope<'a> {
    source: &'a Item,
    component: Option<&'a Component>,
    net: Option<&'a str>,
    classes: Vec<String>,
    /// Altium's built-in `All Pads` class holds every pad.
    pad_classes: Vec<String>,
    layer: String,
}

impl ObjectInfo for ThermalScope<'_> {
    fn kind(&self) -> ObjectKind {
        if matches!(self.source.kind, Kind::Via(_)) { ObjectKind::Via } else { ObjectKind::Pad }
    }

    fn net(&self) -> Option<&str> { self.net }
    fn net_classes(&self) -> &[String] { &self.classes }
    fn pad_classes(&self) -> &[String] { &self.pad_classes }
    fn component(&self) -> Option<&str> { self.component.map(|component| component.designator.as_str()) }
    fn footprint(&self) -> Option<&str> { self.component.map(|component| component.footprint.name.as_str()) }
    fn layer(&self) -> Option<&str> { Some(&self.layer) }

    fn name(&self) -> Option<&str> {
        if let Kind::Pad(pad) = &self.source.kind { Some(&pad.name) } else { None }
    }

    fn has_hole(&self) -> bool {
        matches!(&self.source.kind, Kind::Via(_) | Kind::Pad(coppercraft_model::pcb::Pad { hole: Some(_), .. }))
    }

    fn number(&self, property: &str) -> Option<f64> {
        if property.eq_ignore_ascii_case("HoleDiameter")
            || property.eq_ignore_ascii_case("HoleSize")
        {
            match &self.source.kind {
                Kind::Via(via) => Some(via.hole as f64),
                Kind::Pad(pad) => pad.hole.as_ref().map(|hole| hole.diameter as f64),
                _ => None,
            }
        } else {
            None
        }
    }
}

/// The pad or via a piece of flattened copper came from, as rules see it.
fn thermal_scope<'a>(board: &'a Board, c: &Cu, layers: &[Layer]) -> Option<ThermalScope<'a>> {
    let component = c.footprint_item.map(|(index, _)| &board.components[index]);
    let source = match (component, c.footprint_item, c.item) {
        (Some(owner), Some((_, index)), _) => &owner.footprint.items[index],
        (_, _, Some(index)) => &board.items[index],
        _ => return None,
    };
    let net = c.net.and_then(|net| board.net_name(net));
    let classes = net.map_or_else(Vec::new, |name| board.classes.iter()
        .filter(|class| class.nets.iter().any(|member| member == name))
        .map(|class| class.name.clone()).collect());
    let pad_classes = if matches!(source.kind, Kind::Pad(_)) { vec!["All Pads".to_string()] } else { vec![] };
    let layer = match &source.kind {
        Kind::Via(_) | Kind::Pad(coppercraft_model::pcb::Pad { layer: Layer::MultiLayer, .. }) => "MultiLayer".into(),
        Kind::Pad(coppercraft_model::pcb::Pad { layer: Layer::Plane(id), .. }) => format!("Internal Plane {id}"),
        _ if c.layer == 0 => "Top Layer".into(),
        _ if c.layer + 1 == layers.len() => "Bottom Layer".into(),
        _ => format!("Mid-Layer {}", c.layer),
    };
    Some(ThermalScope { source, component, net, classes, pad_classes, layer })
}

fn connection_for(board: &Board, c: &Cu, layers: &[Layer], settings: &Settings, overrides: &PourSettings, rules: &[&Rule]) -> Connect {
    let via = match c.role {
        Role::Pad => false,
        Role::Via => true,
        _ => return Connect::Direct,
    };
    let selected = if rules.is_empty() { None } else { thermal_scope(board, c, layers).and_then(|scope| rules.iter().copied().find(|rule| rule.applies(&scope, None))) };
    polygon_connection(settings, overrides, selected, via)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NoPour(Id),
    NotCopper(Id),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoPour(id) => write!(f, "no pour with id {} on the board (list the board items to find it)", id.0),
            Error::NotCopper(id) => write!(f, "pour {} is not on a copper layer of the board stack (move it to a copper layer)", id.0),
        }
    }
}

impl std::error::Error for Error {}

thread_local! {
    static FILLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many fills [`pour`] has computed on this thread: lets a test prove a check never pours.
pub fn fills_poured() -> usize {
    FILLS.with(std::cell::Cell::get)
}

/// The ids of the board's pours, in pour order (lowest `order` first, then board order).
pub fn pour_ids(board: &Board) -> Vec<Id> {
    let mut v: Vec<(u32, usize, Id)> = board.items.iter().enumerate().filter_map(|(i, it)| match &it.kind {
        Kind::Pour(p) => Some((p.order, i, it.id)),
        _ => None,
    }).collect();
    v.sort();
    v.into_iter().map(|(_, _, id)| id).collect()
}

/// Recompute every board pour in pour order with the board's own settings, storing each fill.
pub fn repour_all(board: &mut Board) -> Result<(), Error> {
    let s = Settings::from_board(board);
    repour_all_with(board, &s)
}

/// [`repour_all`] with explicit settings. Pours earlier in the order are obstacles to later
/// ones of other nets. On error nothing changes.
pub fn repour_all_with(board: &mut Board, s: &Settings) -> Result<(), Error> {
    let mut work = board.clone();
    let ids = pour_ids(&work);
    for it in &mut work.items {
        if let Kind::Pour(p) = &mut it.kind {
            p.fill.clear();
        }
    }
    for id in ids {
        let fill = pour(&work, id, s)?;
        store(&mut work, id, fill, s);
    }
    *board = work;
    Ok(())
}

/// Board pours that are out of date: what they were poured from (their outline and rules, the
/// board edge, the copper near them) or their fill changed since coppercraft-pour last poured them, or
/// coppercraft-pour never did. Compares the hash stored on each pour with a fresh one, without pouring.
pub fn stale(board: &Board) -> Vec<Id> {
    if !board.items.iter().any(|i| matches!(i.kind, Kind::Pour(_))) {
        return vec![];
    }
    let s = Settings::from_board(board);
    let cu = flat::flatten(board, s.tolerance.max(100));
    board.items.iter().enumerate().filter_map(|(i, it)| match &it.kind {
        Kind::Pour(p) if stamp(board, i, &s, &cu).is_some_and(|h| h != p.poured) => Some(it.id),
        _ => None,
    }).collect()
}

/// Recompute one pour and store its fill.
pub fn repour(board: &mut Board, id: Id, s: &Settings) -> Result<(), Error> {
    let fill = pour(board, id, s)?;
    store(board, id, fill, s);
    Ok(())
}

/// Store a fresh fill on pour `id` with the hash [`stale`] checks it against.
fn store(board: &mut Board, id: Id, fill: Vec<Polygon>, s: &Settings) {
    let Some(idx) = board.items.iter().position(|it| it.id == id) else { return };
    if let Kind::Pour(p) = &mut board.items[idx].kind {
        p.fill = fill;
    }
    let cu = flat::flatten(board, s.tolerance.max(100));
    let h = stamp(board, idx, s, &cu).unwrap_or(0);
    if let Kind::Pour(p) = &mut board.items[idx].kind {
        p.poured = h;
    }
}

/// Take the stored fills of pours `ids` as current: store the hash [`stale`] checks against, so
/// they go stale only when what they were poured from changes. For fills made elsewhere (an
/// Altium import) or copied with their board (a panel copy).
pub fn restamp(board: &mut Board, ids: &[Id]) {
    let s = Settings::from_board(board);
    let cu = flat::flatten(board, s.tolerance.max(100));
    let hs: Vec<(usize, u64)> = board.items.iter().enumerate().filter(|(_, it)| ids.contains(&it.id)).filter_map(|(i, _)| Some((i, stamp(board, i, &s, &cu)?))).collect();
    for (i, h) in hs {
        if let Kind::Pour(p) = &mut board.items[i].kind {
            p.poured = h;
        }
    }
}

/// [`restamp`] every pour with a fill but no hash: a fill that came with the design (an import)
/// is current until something changes. Pours with no fill stay unpoured.
pub fn adopt(board: &mut Board) {
    let ids: Vec<Id> = board.items.iter().filter(|it| matches!(&it.kind, Kind::Pour(p) if p.poured == 0 && !p.fill.is_empty())).map(|it| it.id).collect();
    if !ids.is_empty() {
        restamp(board, &ids);
    }
}

/// FNV-1a: stable across runs and builds, so a saved hash still means the same thing.
struct Fnv(u64);

impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The hash of everything the fill of the pour at item index `idx` is poured from, and of its
/// stored fill: the pour itself, its settings over `s`, the board edge and cutouts, and the
/// copper on its layer (earlier pours' fills included) that reaches near its outline, and on a
/// plane the outlines and nets of the pours that split it. `cu` is
/// the flattened board. None for a pour not on a copper layer. Never 0.
fn stamp(board: &Board, idx: usize, s: &Settings, cu: &[Cu]) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let item = &board.items[idx];
    let Kind::Pour(p) = &item.kind else { return None };
    let s = s.with_pour(&p.settings);
    let layers = flat::copper_layers(board);
    let layer = match p.layer {
        Layer::Copper(_) | Layer::Plane(_) => flat::cu_pos(&layers, p.layer)?,
        _ => return None,
    };
    let tol = s.tolerance.max(100);
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    format!("{:?}|{:?}|{}|{:?}|{}|{:?}", p.layer, p.net.or(item.net), p.order, p.outline, p.remove_islands, s).hash(&mut h);
    for f in &p.fill {
        f.outline.hash(&mut h);
        f.holes.hash(&mut h);
    }
    for l in loops(&board.outline, tol).iter().chain(&cutouts(board, tol)) {
        l.hash(&mut h);
    }
    // The other pours on a plane split it, so their outlines and nets decide its holes' joins.
    if matches!(p.layer, Layer::Plane(_)) {
        for it in &board.items {
            if let Kind::Pour(q) = &it.kind && q.layer == p.layer {
                format!("{:?}|{:?}", q.outline, q.net.or(it.net)).hash(&mut h);
            }
        }
    }
    // Copper further out than this cannot reach the outline: a clearance, or a spoke.
    let relief = |c: Connect| match c {
        Connect::Relief { conductor_width, air_gap, .. } => conductor_width + air_gap,
        _ => 0,
    };
    let rules = of_kind(&board.rules, &RuleKind::PolygonConnect);
    let reach = rules.iter().filter_map(|rule| Connect::from_rule(rule, s.clearance)).map(relief)
        .fold(s.clearance.max(relief(s.pads)).max(relief(s.vias)), Coord::max)
        .saturating_add(2 * tol + 1000);
    let (mut lo, mut hi) = (Point { x: Coord::MAX, y: Coord::MAX }, Point { x: Coord::MIN, y: Coord::MIN });
    for q in &p.outline {
        (lo.x, lo.y, hi.x, hi.y) = (lo.x.min(q.x), lo.y.min(q.y), hi.x.max(q.x), hi.y.max(q.y));
    }
    let key = (p.order, idx);
    let later = |i: usize| matches!(&board.items[i].kind, Kind::Pour(q) if (q.order, i) >= key);
    for c in cu.iter().filter(|c| c.layer == layer && c.item.is_none_or(|i| !later(i))) {
        let (a, b) = c.geo.bounds();
        if b.x + reach < lo.x || a.x - reach > hi.x || b.y + reach < lo.y || a.y - reach > hi.y {
            continue;
        }
        c.hash_into(&mut h);
        if c.net.is_some() && c.net == p.net.or(item.net) && matches!(c.role, Role::Pad | Role::Via) {
            let connection = connection_for(board, c, &layers, &s, &p.settings, &rules);
            let baseline = if c.role == Role::Pad { s.pads } else { s.vias };
            if connection != baseline {
                format!("{connection:?}").hash(&mut h);
            }
        }
    }
    Some(h.finish().max(1))
}

/// The fill of the board pour `id`, without storing it. `s` is the board-level base; the
/// pour's own settings override it. Fills of pours earlier in the pour
/// order (other nets) are obstacles; later ones are ignored.
pub fn pour(board: &Board, id: Id, s: &Settings) -> Result<Vec<Polygon>, Error> {
    FILLS.with(|n| n.set(n.get() + 1));
    let (idx, item) = board.items.iter().enumerate().find(|(_, it)| it.id == id).ok_or(Error::NoPour(id))?;
    let Kind::Pour(p) = &item.kind else { return Err(Error::NoPour(id)) };
    let s = &s.with_pour(&p.settings);
    let net = p.net.or(item.net);
    let layers = flat::copper_layers(board);
    let layer = match p.layer {
        Layer::Copper(_) | Layer::Plane(_) => flat::cu_pos(&layers, p.layer).ok_or(Error::NotCopper(id))?,
        _ => return Err(Error::NotCopper(id)),
    };
    let tol = s.tolerance.max(100);
    let tolf = tol as f64;
    let key = (p.order, idx);
    // Pours later in the order, and this one, do not count as copper here.
    let skip: Vec<usize> = board.items.iter().enumerate().filter_map(|(i, it)| match &it.kind {
        Kind::Pour(q) if (q.order, i) >= key => Some(i),
        _ => None,
    }).collect();

    let outline: Vec<Contour> = geo::polygon(std::slice::from_ref(&p.outline));
    let mut allowed = geo::union(&outline);
    if !board.outline.is_empty() {
        allowed = geo::op(&allowed, &board_area(board, s.edge_clearance, tol), OverlayRule::Intersect);
    }

    let cu: Vec<Cu> = flat::flatten(board, tol).into_iter().filter(|c| c.layer == layer && c.item.is_none_or(|i| !skip.contains(&i))).collect();
    if matches!(p.layer, Layer::Plane(_)) {
        // Altium splits a plane with polygons on its layer: a hole belongs to the net of the
        // smallest pour on the layer around it (this one included).
        let mut splits: Vec<(f64, Polygon, Option<coppercraft_model::pcb::NetId>)> = board.items.iter().filter_map(|it| match &it.kind {
            Kind::Pour(q) if q.layer == p.layer => Some((shoelace(&q.outline), Polygon::new(q.outline.clone()), q.net.or(it.net))),
            _ => None,
        }).collect();
        splits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let net_at = |at: Point| splits.iter().find(|(_, poly, _)| poly.contains(at)).map_or(net, |s| s.2);
        let fill = plane::fill(board, &cu, &layers, net, &net_at, s, &p.settings, allowed, tolf);
        return Ok(fill.into_iter().filter(|sh| geo::area(sh) > 0.0).map(to_polygon).collect());
    }
    let same = |c: &Cu| net.is_some() && c.net == net;
    let clear = s.clearance as f64;
    let mut obstacles: Vec<Contour> = vec![];
    let mut reliefs: Vec<(&Cu, Connect)> = vec![];
    let mut own: Vec<Contour> = vec![];
    let rules = of_kind(&board.rules, &RuleKind::PolygonConnect);
    for c in &cu {
        let connect = if same(c) { connection_for(board, c, &layers, s, &p.settings, &rules) } else { Connect::Direct };
        match c.role {
            Role::Cutout => c.geo.grown(0.0, tolf, &mut obstacles),
            Role::KeepOut => c.geo.grown(clear, tolf, &mut obstacles),
            Role::Hole(plated) if !(plated && same(c)) => c.geo.grown(clear, tolf, &mut obstacles),
            Role::Hole(_) => {}
            _ if !same(c) || connect == Connect::None => c.geo.grown(clear, tolf, &mut obstacles),
            _ => {
                c.geo.grown(0.0, tolf, &mut own);
                if let Connect::Relief { .. } = connect {
                    reliefs.push((c, connect));
                }
            }
        }
    }
    let allowed = geo::op(&allowed, &geo::union(&obstacles), OverlayRule::Difference);

    let mut gaps = vec![];
    for (c, k) in &reliefs {
        if let Connect::Relief { air_gap, .. } = k {
            c.geo.grown(*air_gap as f64, tolf, &mut gaps);
        }
    }
    let mut fill = geo::op(&allowed, &geo::union(&gaps), OverlayRule::Difference);
    fill = geo::open(&fill, s.min_width as f64 / 2.0, tolf);

    // Every spoke's bar first. The allowed area and the fill are then cut to the bars' boxes in
    // one pass each, so a spoke is clipped and tested against the few pieces near it instead of
    // the whole board's polygons: per spoke, that cost made pours and DRC seconds long.
    let mut bars: Vec<Contour> = vec![];
    for (c, k) in &reliefs {
        let Connect::Relief { spokes: n, angle, conductor_width, air_gap } = *k else { continue };
        for i in 0..n.max(1) {
            let a = (c.angle + angle + 360.0 * f64::from(i) / f64::from(n.max(1))).to_radians();
            let d = (a.cos(), a.sin());
            let len = c.geo.reach(c.at, d) + air_gap as f64 + conductor_width as f64;
            let from = (c.at.x as f64, c.at.y as f64);
            let to = (from.0 + d.0 * len, from.1 + d.1 * len);
            bars.extend(geo::bar(from, to, conductor_width as f64 / 2.0 - 2.0));
        }
    }
    let spokes = spokes(bars, &allowed, &fill);
    if !spokes.is_empty() {
        fill = geo::op(&fill, &geo::union(&spokes), OverlayRule::Union);
    }

    if s.remove_islands && p.remove_islands && net.is_some() {
        let own = geo::union(&own);
        fill.retain(|sh| geo::overlaps(sh, &own));
    }
    Ok(fill.into_iter().filter(|sh| geo::area(sh) > 0.0).map(to_polygon).collect())
}

/// The spoke bars, each cut to the allowed area, that reach the fill.
fn spokes(bars: Vec<Contour>, allowed: &Shapes, fill: &Shapes) -> Vec<Contour> {
    let mut spokes: Vec<Contour> = vec![];
    if !bars.is_empty() {
        let boxes: Vec<geo::Bounds> = bars.iter().map(|b| geo::bounds(b).grow(1000)).collect();
        let window = geo::union(&boxes.iter().map(geo::Bounds::contour).collect::<Vec<_>>());
        let indexed = |s: Shapes| s.into_iter().map(|sh| (geo::bounds(sh.iter().flatten()), sh)).collect::<Vec<_>>();
        let (near_allowed, near_fill) = (indexed(geo::op(&allowed, &window, OverlayRule::Intersect)), indexed(geo::op(&fill, &window, OverlayRule::Intersect)));
        let near = |set: &[(geo::Bounds, geo::Shape)], b: &geo::Bounds| set.iter().filter(|(r, _)| r.meets(b)).map(|(_, sh)| sh.clone()).collect::<Shapes>();
        for (bar, b) in bars.into_iter().zip(&boxes) {
            let piece = geo::op(&geo::union(&[bar]), &near(&near_allowed[..], b), OverlayRule::Intersect);
            let fill_here = near(&near_fill[..], b);
            if piece.iter().any(|sh| geo::overlaps(sh, &fill_here)) {
                spokes.extend(piece.into_iter().flatten());
            }
        }
    }
    spokes
}

fn to_polygon(sh: Vec<Contour>) -> Polygon {
    let mut rings = sh.into_iter().map(|c| c.into_iter().map(geo::point).collect::<Vec<Point>>());
    Polygon { outline: rings.next().unwrap_or_default(), holes: rings.collect() }
}

fn edge_points(e: &Edge, tol: Coord) -> Vec<Point> {
    match e {
        Edge::Line { a, b } => vec![*a, *b],
        Edge::Arc { arc } => arc.flatten(tol),
    }
}

/// Edges into closed loops, joining ends that meet within a micron.
fn loops(edges: &[Edge], tol: Coord) -> Vec<Vec<Point>> {
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= 1000 && (a.y - b.y).abs() <= 1000;
    let mut rest: Vec<Vec<Point>> = edges.iter().map(|e| edge_points(e, tol)).filter(|p| p.len() >= 2).collect();
    let mut out = vec![];
    while !rest.is_empty() {
        let mut chain = rest.remove(0);
        loop {
            let end = *chain.last().unwrap_or(&Point::ZERO);
            if chain.len() > 2 && near(end, chain[0]) {
                break;
            }
            let Some(i) = rest.iter().position(|p| near(p[0], end) || near(*p.last().unwrap_or(&p[0]), end)) else { break };
            let mut next = rest.remove(i);
            if !near(next[0], end) {
                next.reverse();
            }
            chain.extend(next.into_iter().skip(1));
        }
        if chain.len() >= 3 {
            out.push(chain);
        }
    }
    out
}

/// The board less its cutouts, shrunk by the edge clearance.
fn board_area(board: &Board, edge: Coord, tol: Coord) -> Shapes {
    let tolf = tol as f64;
    let cutouts = cutouts(board, tol);
    let outer: Vec<Contour> = loops(&board.outline, tol).iter().map(|l| geo::ring(l, true)).collect();
    // Odd-even between outline loops would be nicer; boards have one outline loop.
    let mut area = geo::union(&outer);
    let mut band: Vec<Contour> = vec![];
    for c in &cutouts {
        band.push(geo::ring(c, true));
    }
    // Flattened arcs may stray `tol` from the true edge, either way.
    let r = edge as f64 + tolf;
    for l in loops(&board.outline, tol).iter().chain(&cutouts) {
        let c: Contour = l.iter().map(|p| geo::ip(*p)).collect();
        geo::stroke_ring(&c, r, tolf, &mut band);
    }
    area = geo::op(&area, &geo::union(&band), OverlayRule::Difference);
    area
}

/// The board's cutouts as closed loops: its own, cutout regions and those in footprints.
fn cutouts(board: &Board, tol: Coord) -> Vec<Vec<Point>> {
    let mut cutouts: Vec<Vec<Point>> = board.cutouts.iter().flat_map(|c| loops(c, tol)).collect();
    for it in &board.items {
        if let Kind::Region { polygon, kind: RegionKind::BoardCutout, .. } = &it.kind {
            cutouts.push(polygon.outline.clone());
        }
    }
    for comp in &board.components {
        for it in &comp.footprint.items {
            if let Kind::Region { polygon, kind: RegionKind::BoardCutout, .. } = &it.kind {
                cutouts.push(polygon.outline.iter().map(|q| comp.placement.apply(*q)).collect());
            }
        }
    }
    cutouts
}

#[cfg(test)]
mod tests;

/// The area a closed outline encloses, either winding.
fn shoelace(o: &[Point]) -> f64 {
    (0..o.len()).map(|i| {
        let (a, b) = (o[i], o[(i + 1) % o.len()]);
        a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
    }).sum::<f64>().abs() / 2.0
}
