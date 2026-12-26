//! Internal planes, filled the way Altium images them. A plane layer has no pads: each hole
//! through it is either joined to the plane (direct, or by a thermal relief whose air gap starts
//! `expansion` from the hole's edge) or cleared by `clearance` from the hole's edge. The
//! clearance and the connection come from the board's PlaneClearance and PlaneConnect rules,
//! object by object, unless the pour's own settings name them.

use super::*;
use book::Gaps;
use coppercraft_model::geom::{Rect, pt};
use coppercraft_model::pcb::{NetId, PadShape, Pour};
use coppercraft_model::rules::values::{Joins, PlaneConnect};
use coppercraft_shapes::{Info, Place};
use flat::Geo;
use geo::Shape;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Join {
    Direct,
    /// Copper stays this far from the hole's edge.
    Clear(f64),
    Relief { expansion: f64, gap: f64, width: f64, spokes: u8 },
}

/// Altium's default plane relief: 20 mil from the hole to the air gap.
const EXPANSION: f64 = 508_000.0;
/// Altium's plane reliefs have their spokes on the diagonals.
const SPOKES_AT: f64 = 45.0;

fn join(rule: Option<&Rule>, explicit: Option<PourConnect>, clearance: f64, via: bool) -> Join {
    if let Some(c) = explicit {
        return match c {
            PourConnect::Direct => Join::Direct,
            PourConnect::None => Join::Clear(clearance),
            PourConnect::Relief { spokes, width, air_gap, .. } => Join::Relief { expansion: EXPANSION, gap: air_gap as f64, width: width as f64, spokes },
        };
    }
    let v = rule.map(|r| PlaneConnect::of(r, if via { Joins::Via } else { Joins::Pad })).unwrap_or_default();
    match v.style {
        Some(ConnectStyle::Direct) => Join::Direct,
        Some(ConnectStyle::NoConnect) => Join::Clear(clearance),
        _ => Join::Relief {
            expansion: v.expansion.map_or(EXPANSION, |l| l.0 as f64),
            gap: v.air_gap.map_or(mil(10.0), |l| l.0) as f64,
            width: v.conductor_width.map_or(mil(10.0), |l| l.0) as f64,
            spokes: v.entries.map_or(4, |e| e.clamp(0, 255) as u8),
        },
    }
}

/// Whether reading only the plain values of a PlaneConnect rule, as versions before its values for
/// pads and vias apart were read did, gives some hole another join.
pub(crate) fn misread(rule: &Rule) -> bool {
    rule.is_apart() && [false, true].into_iter().any(|via| join(Some(rule), None, 0.0, via) != join(Some(&rule.plain()), None, 0.0, via))
}

/// The relief of a hole on an internal plane by its PlaneConnect `rule` and the pour's own
/// settings, and how far from the hole's edge its air gap starts. None when the hole joins the
/// plane directly or not at all.
pub fn plane_relief(overrides: &PourSettings, rule: Option<&Rule>, via: bool) -> Option<(Connect, Coord)> {
    match join(rule, if via { overrides.vias } else { overrides.pads }, 0.0, via) {
        Join::Relief { expansion, gap, width, spokes } => Some((Connect::Relief { spokes, angle: SPOKES_AT, conductor_width: width as Coord, air_gap: gap as Coord }, expansion as Coord)),
        _ => None,
    }
}

/// The best priority rule that applies to the hole's pad or via.
fn first<'a>(rules: &[&'a Rule], scope: Option<&Info>) -> Option<&'a Rule> {
    scope.and_then(|sc| rules.iter().copied().find(|r| r.applies(sc, None)))
}

/// A pour on the plane's layer: its outline's area, the outline, its net and its item index.
pub(crate) type Split = (f64, Polygon, Option<NetId>, usize);

/// The pours on the plane at copper position `pos`, smallest first: Altium splits a plane with
/// polygons on its layer, and a hole belongs to the net of the smallest one around it. A pour can
/// name the plane itself or its place in the stack (`Copper(2)`).
pub(crate) fn splits(board: &Board, layers: &Copper, pos: usize) -> Vec<Split> {
    let mut splits: Vec<Split> = board.items.iter().enumerate().filter_map(|(i, it)| match &it.kind {
        Kind::Pour(q) if layers.pos(q.layer) == Some(pos) => Some((coppercraft_geom::ring_area(&q.outline).abs(), Polygon::new(q.outline.clone()), q.net.or(it.net), i)),
        _ => None,
    }).collect();
    splits.sort_by(|a, b| a.0.total_cmp(&b.0));
    splits
}

/// The board's pours, the one that takes its area first at the front of its layer: in pour order,
/// but smallest first on an internal plane, whatever the order, and those of no net last: they take
/// nothing from the others there (see [`taken`]).
pub fn claim_order(board: &Board) -> Vec<Id> {
    let layers = Copper::of(board);
    let mut planes: Vec<Split> = (0..layers.0.len()).filter(|&pos| matches!(layers.0[pos], Layer::Plane(_))).flat_map(|pos| splits(board, &layers, pos)).collect();
    planes.sort_by_key(|s| s.2.is_none());
    let planes: Vec<Id> = planes.iter().map(|s| board.items[s.3].id).collect();
    let mut ids = pour_ids(board);
    ids.retain(|id| !planes.contains(id));
    ids.extend(planes);
    ids
}

/// The smaller splits that take their area from the pour `idx` of net `net` (or of none), whichever
/// fills first.
pub(crate) fn taken(splits: &[Split], idx: usize, net: Option<NetId>) -> impl Iterator<Item = &Split> {
    splits.iter().take_while(move |s| s.3 != idx).filter(move |s| s.2.is_some() && s.2 != net)
}

/// The plane being filled: its net and the pours that split its layer, smallest first.
pub(crate) struct On<'a> {
    pub net: Option<NetId>,
    pub splits: &'a [Split],
    /// The item index of the pour being filled.
    pub idx: usize,
}

impl On<'_> {
    /// The net a hole at `at` joins: that of the smallest split around it, else the plane's.
    fn net_at(&self, at: Point) -> Option<NetId> {
        self.splits.iter().find(|s| s.1.contains(at)).map_or(self.net, |s| s.2)
    }
}

/// The board's plane rules, best priority first.
pub(crate) struct Rules<'a> {
    book: &'a Book<'a>,
    clear: Vec<&'a Rule>,
    connect: Vec<&'a Rule>,
    /// The clearance and connect rules for the whole board.
    wide: (Option<&'a Rule>, Option<&'a Rule>),
}

impl<'a> Rules<'a> {
    pub fn of(book: &'a Book) -> Rules<'a> {
        let rules = &book.board.rules;
        let (clear, connect) = (RuleKind::PlaneClearance, RuleKind::PlaneConnect);
        Rules { book, clear: of_kind(rules, &clear), connect: of_kind(rules, &connect), wide: (board_wide(rules, &clear), board_wide(rules, &connect)) }
    }

    /// What the plane does at a hole, `ours` if it joins, by the rules `clear` and `connect`.
    fn by(ours: bool, s: &Settings, o: &PourSettings, via: bool, clear: Option<&Rule>, connect: Option<&Rule>) -> Join {
        let clearance = o.clearance.or_else(|| match clear.map(Rule::values) {
            Some(RuleValues::PlaneClearance(v)) => v.clearance.map(|l| l.0),
            _ => None,
        });
        let clearance = clearance.unwrap_or(s.clearance) as f64;
        if ours { join(connect, if via { o.vias } else { o.pads }, clearance, via) } else { Join::Clear(clearance) }
    }

    /// The join at hole `c`, and the one the board-wide rules alone would give it.
    fn hole(&self, c: &Cu, on: &On, s: &Settings, o: &PourSettings) -> (Join, Join) {
        let scope = self.book.info(c);
        let via = scope.as_ref().is_some_and(|sc| sc.kind == ObjectKind::Via);
        // The hole joins the plane, or the split of it that it sits in, if they share its net.
        // A plane never reaches into a split of another net, whether it has one of its own or not.
        // Finding the split is slow, so only for a hole of the plane's own net.
        let ours = matches!(c.role, Role::Hole(true)) && c.net.is_some() && c.net == on.net && on.net_at(c.at) == c.net;
        let how = Self::by(ours, s, o, via, first(&self.clear, scope.as_ref()), first(&self.connect, scope.as_ref()));
        (how, Self::by(ours, s, o, via, self.wide.0, self.wide.1))
    }

    /// Whether any rule covers only some holes, by their class, part or name.
    pub fn scoped(&self) -> bool {
        self.clear.iter().chain(&self.connect).any(|r| !r.queries().0.is_all())
    }

    /// The join at hole `c` when a scoped rule makes it differ from the board-wide rules' one.
    pub fn special(&self, c: &Cu, on: &On, s: &Settings, o: &PourSettings) -> Option<Join> {
        let (how, wide) = self.hole(c, on, s, o);
        (how != wide).then_some(how)
    }
}

/// The internal planes each plated hole can have no pad on, by the id of its via, free pad or part,
/// and its place on the board or in the part. A plane clears the hole, not the pad round it, so the
/// pad could touch it: where the hole does not join the plane (it is of another net there, or a rule
/// keeps them apart), and where the pad of one that does reaches over the edge of its split.
pub fn unpadded(board: &Board) -> HashMap<(Id, Point), Vec<Layer>> {
    let layers = Copper::of(board);
    let mut out: HashMap<(Id, Point), Vec<Layer>> = HashMap::new();
    if !layers.0.iter().any(|l| matches!(l, Layer::Plane(_))) {
        return out;
    }
    let (s, book) = (Settings::from_board(board), Book::of(board));
    let rules = Rules::of(&book);
    let planes: Vec<Vec<Split>> = (0..layers.0.len()).map(|pos| if matches!(layers.0[pos], Layer::Plane(_)) { splits(board, &layers, pos) } else { vec![] }).collect();
    for c in flat::flatten(board, s.tolerance.max(100)).iter().filter(|c| c.role == Role::Hole(true) && matches!(layers.0[c.layer], Layer::Plane(_))) {
        let Some((item, part)) = book.source(c) else { continue };
        let (at, across) = match &item.kind {
            Kind::Via(v) if layers.via(v, Place::FREE).is_some_and(|(a, b)| (a..=b).contains(&c.layer)) => (v.at, v.diameter as f64),
            Kind::Pad(p) => (p.at, layers.pad(p, Place::FREE).map(|on| if on.shape == PadShape::Round { on.size.x.max(on.size.y) as f64 } else { on.size.length() }).fold(0.0, f64::max)),
            _ => continue,
        };
        let splits = &planes[c.layer];
        let joins = |split: &Split| {
            let Kind::Pour(p) = &board.items[split.3].kind else { return false };
            let on = On { net: split.2, splits, idx: split.3 };
            !matches!(rules.hole(c, &on, &s.with_pour(&p.settings), &p.settings).0, Join::Clear(_))
        };
        let meets = |ring: &[Point]| coppercraft_model::outline::at_edge(ring, c.at, (across / 2.0) as Coord);
        let touches = |split: &Split| match &board.items[split.3].kind {
            Kind::Pour(p) if split.2 != c.net => p.fill.iter().any(|f| meets(&f.outline) || f.holes.iter().any(|h| meets(h))),
            _ => false,
        };
        let joined = splits.iter().any(|split| split.2.is_some() && split.2 == c.net && joins(split));
        if !joined || splits.iter().any(|split| meets(&split.1.outline)) && splits.iter().any(touches) {
            out.entry((part.map_or(item.id, |p| p.id), at)).or_default().push(layers.0[c.layer]);
        }
    }
    out
}

pub(crate) fn fill(clear: &Gaps, cu: &[&Cu], on: &On, s: &Settings, o: &PourSettings, allowed: &Shapes, tol: f64) -> Shapes {
    let net = on.net;
    let rules = Rules::of(clear.book);
    // Nothing out of this box can shape the fill, and a small area must not pay for the whole layer.
    let near = geo::bounds(allowed.iter().flatten().flatten());
    let mut obstacles: Vec<Contour> = vec![];
    let mut cut = BTreeSet::new();
    for split in taken(on.splits, on.idx, net) {
        Geo::Poly(vec![split.1.outline.clone()]).grown_near(clear.to_pour(split.3) as f64, tol, &near, &mut obstacles);
        cut.insert(split.3);
    }
    // Each relief's air gap less its own spokes; Altium clears them all, so one relief's gap cuts
    // through a neighbour's spokes and copper.
    let (mut gaps, mut holed): (Vec<Contour>, Vec<Shape>) = (vec![], vec![]);
    for c in cu {
        match c.role {
            Role::Hole(_) => {}
            Role::Cutout => {
                c.geo.grown_near(0.0, tol, &near, &mut obstacles);
                continue;
            }
            // Altium's planes ignore keep-outs: only the pullback keeps them off the board edge.
            Role::KeepOut => continue,
            // The fill of a split lies in its outline, which is cut out already.
            Role::Copper if c.item.is_some_and(|i| cut.contains(&i)) => continue,
            // Other copper on the plane layer (another pour, a region) keeps clear if it is not ours.
            Role::Copper if net.is_none() || c.net != net => {
                c.geo.grown_near(clear.to(c) as f64, tol, &near, &mut obstacles);
                continue;
            }
            // A plane has no pads: the hole stands for each pad and via.
            _ => continue,
        }
        match rules.hole(c, on, s, o).0 {
            Join::Direct => {}
            Join::Clear(clearance) => c.geo.grown_near(clearance, tol, &near, &mut obstacles),
            Join::Relief { expansion, gap, width, spokes } => {
                let (mut outer, mut inner) = (vec![], vec![]);
                c.geo.grown_near(expansion + gap, tol, &near, &mut outer);
                if outer.is_empty() {
                    continue;
                }
                c.geo.grown(expansion, tol, &mut inner);
                // A slot's spokes leave from the centre of its nearer round end, as Altium's do.
                let bars = crate::spoke_bars(c, SPOKES_AT, spokes, expansion + gap, width, |d| match c.geo {
                    Geo::Cap(a, b, _) => if (b.x - a.x) as f64 * d.0 + (b.y - a.y) as f64 * d.1 >= 0.0 { b } else { a },
                    _ => c.at,
                });
                let ring = geo::op(&geo::union(&outer), &geo::union(&inner), OverlayRule::Difference);
                for piece in geo::op(&ring, &geo::union(&bars), OverlayRule::Difference) {
                    if piece.len() == 1 { gaps.extend(piece) } else { holed.push(piece) }
                }
            }
        }
    }
    let mut fill = geo::op(allowed, &geo::union(&obstacles), OverlayRule::Difference);
    fill = geo::op(&fill, &geo::union(&gaps), OverlayRule::Difference);
    if !holed.is_empty() {
        fill = geo::op(&fill, &holed, OverlayRule::Difference);
    }
    geo::open(&fill, s.min_width as f64 / 2.0, tol)
}

/// A pour on an internal plane: the plane, its net's name and its outline.
type Placed<'a> = (Layer, Option<&'a str>, &'a [Point]);

fn on_planes(board: &Board) -> BTreeMap<Id, Placed<'_>> {
    let layers = Copper::of(board);
    board.items.iter().filter_map(|it| {
        let Kind::Pour(p) = &it.kind else { return None };
        let layer = layers.0[layers.pos(p.layer)?];
        coppercraft_model::copper::plane(board, layer).map(|_| (it.id, (layer, p.net.or(it.net).and_then(|n| board.net_name(n)), &p.outline[..])))
    }).collect()
}

/// How far past its outline a split can change the plane round it: the gaps on both sides of the
/// copper between, and the holes at its edge with what the plane keeps clear of them.
fn reach(board: &Board, planes: &BTreeMap<Id, Placed>) -> Coord {
    let (s, book) = (Settings::from_board(board), Book::of(board));
    let rules = Rules::of(&book);
    let mut joins = vec![join(None, None, 0.0, false)];
    // A rule can give pads and vias values of their own, so the wider of the two counts.
    joins.extend(rules.connect.iter().flat_map(|r| [false, true].map(|via| join(Some(r), None, 0.0, via))));
    let (mut gap, mut width) = (0, 0);
    for r in &rules.clear {
        if let RuleValues::PlaneClearance(v) = r.values() {
            gap = gap.max(v.clearance.map_or(0, |l| l.0));
        }
    }
    for (i, it) in board.items.iter().enumerate().filter(|(_, it)| planes.contains_key(&it.id)) {
        let Kind::Pour(p) = &it.kind else { continue };
        gap = gap.max(book.gaps(i, &s).reach());
        width = width.max(s.with_pour(&p.settings).min_width);
        joins.extend([p.settings.pads, p.settings.vias].into_iter().flatten().map(|c| join(None, Some(c), 0.0, false)));
    }
    let relief = joins.iter().map(|j| if let Join::Relief { expansion, gap, .. } = j { (expansion + gap) as Coord } else { 0 }).max().unwrap_or(0);
    let tol = s.tolerance.max(100);
    let hole = flat::flatten(board, tol).iter().filter(|c| matches!(c.role, Role::Hole(_))).map(|c| c.geo.bounds()).map(|(a, b)| (b.x - a.x).max(b.y - a.y)).max().unwrap_or(0);
    2 * gap + relief + hole + width + 2 * tol
}

/// Whether `board` is `was` in all but its pours, those put aside, and nets that are new.
fn only_pours_differ(board: &Board, was: &Board) -> bool {
    let rest = |b: &Board| {
        let items = b.items.iter().filter(|i| !matches!(i.kind, Kind::Pour(_))).cloned().collect();
        Board { items, shelved: vec![], nets: vec![], ..b.clone() }
    };
    board.nets.starts_with(&was.nets) && rest(board) == rest(was)
}

/// Altium does not pour an internal plane: it follows its splits at once. Bring the planes of
/// `board` up to date where a pour on one came, went, moved or changed its net since `was`. Pours
/// that are out of date near where it was or is are refilled. The rest keep their fill, and stay
/// up to date if they were and nothing but pours changed. Returns the pours this brought up to date.
pub fn resplit(board: &mut Board, was: &Board) -> Result<Vec<Id>, Error> {
    let (old, new) = (on_planes(was), on_planes(board));
    let moved = |a: &BTreeMap<Id, Placed>, b: &BTreeMap<Id, Placed>| a.iter().filter(|(id, x)| b.get(id) != Some(x)).map(|(_, x)| (x.0, around(x))).collect::<Vec<_>>();
    let changed = [moved(&old, &new), moved(&new, &old)].concat();
    if changed.is_empty() {
        return Ok(vec![]);
    }
    let reach = reach(board, &new).max(reach(was, &old));
    let shape = |outline: &[Point]| geo::union(&geo::polygon(&[outline.to_vec()]));
    let changed: Vec<(Layer, Rect, Shapes)> = changed.into_iter().map(|(l, r)| (l, r.inflate(reach))).map(|(l, r)| (l, r, shape(&[r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)]))).collect();
    let (mut near, mut far) = (vec![], vec![]);
    for (id, x) in new.iter().filter(|(_, x)| changed.iter().any(|c| c.0 == x.0)) {
        // A plane that is a numbered copper layer fills as a pour does, where a cut can also drop
        // an island far from it.
        let reached = !matches!(x.0, Layer::Plane(_)) || changed.iter().any(|c| c.0 == x.0 && c.1.intersects(&around(x)) && shape(x.2).iter().any(|s| geo::overlaps(s, &c.2)));
        if reached { near.push(*id) } else { far.push(*id) }
    }
    if !far.is_empty() && only_pours_differ(board, was) {
        let s = Settings::from_board(was);
        let (cu, book) = (flat::flatten(was, s.tolerance.max(100)), Book::of(was));
        // Its order number and hash may have moved on; all else is as it was.
        let same = |p: &Pour, q: &Pour| *q == Pour { order: q.order, poured: q.poured, ..p.clone() };
        far.retain(|id| {
            let Some((i, p)) = was.items.iter().enumerate().find_map(|(i, it)| if let Kind::Pour(p) = &it.kind && it.id == *id { Some((i, p)) } else { None }) else { return false };
            board.items.iter().any(|it| it.id == *id && matches!(&it.kind, Kind::Pour(q) if same(p, q))) && stamp(&book, i, &p.fill, &s, &cu) == Some(p.poured)
        });
    } else {
        far.clear();
    }
    let s = Settings::from_board(board);
    let mut done = repour_changed(board, &near, &s)?;
    if !far.is_empty() {
        restamp(board, &far);
    }
    done.append(&mut far);
    Ok(done)
}

fn around(x: &Placed) -> Rect {
    x.2.iter().copied().collect()
}
