//! Internal planes, filled the way Altium images them. A plane layer has no pads: each hole
//! through it is either joined to the plane (direct, or by a thermal relief whose air gap starts
//! `expansion` from the hole's edge) or cleared by `clearance` from the hole's edge. The
//! clearance and the connection come from the board's PlaneClearance and PlaneConnect rules,
//! object by object, unless the pour's own settings name them.

use super::*;
use book::Gaps;
use coppercraft_model::pcb::NetId;
use coppercraft_shapes::Info;
use flat::Geo;
use geo::Shape;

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

fn join(rule: Option<&Rule>, explicit: Option<PourConnect>, clearance: f64) -> Join {
    if let Some(c) = explicit {
        return match c {
            PourConnect::Direct => Join::Direct,
            PourConnect::None => Join::Clear(clearance),
            PourConnect::Relief { spokes, width, air_gap, .. } => Join::Relief { expansion: EXPANSION, gap: air_gap as f64, width: width as f64, spokes },
        };
    }
    let v = match rule.map(Rule::values) {
        Some(RuleValues::PlaneConnect(v)) => v,
        _ => return Join::Relief { expansion: EXPANSION, gap: mil(10.0) as f64, width: mil(10.0) as f64, spokes: 4 },
    };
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

/// The relief of a hole on an internal plane by its PlaneConnect `rule` and the pour's own
/// settings, and how far from the hole's edge its air gap starts. None when the hole joins the
/// plane directly or not at all.
pub fn plane_relief(overrides: &PourSettings, rule: Option<&Rule>, via: bool) -> Option<(Connect, Coord)> {
    match join(rule, if via { overrides.vias } else { overrides.pads }, 0.0) {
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
        if ours { join(connect, if via { o.vias } else { o.pads }, clearance) } else { Join::Clear(clearance) }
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
