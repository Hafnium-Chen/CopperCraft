//! Internal planes, filled the way Altium images them. A plane layer has no pads: each hole
//! through it is either joined to the plane (direct, or by a thermal relief whose air gap starts
//! `expansion` from the hole's edge) or cleared by `clearance` from the hole's edge. The
//! clearance and the connection come from the board's PlaneClearance and PlaneConnect rules,
//! object by object, unless the pour's own settings name them.

use super::*;
use coppercraft_model::pcb::NetId;
use flat::Geo;
use geo::Shape;

#[derive(Clone, Copy)]
enum Join {
    Direct,
    Clear,
    Relief { expansion: f64, gap: f64, width: f64, spokes: u8 },
}

/// Altium's default plane relief: 20 mil from the hole to the air gap.
const EXPANSION: f64 = 508_000.0;

fn join(rule: Option<&Rule>, explicit: Option<PourConnect>) -> Join {
    if let Some(c) = explicit {
        return match c {
            PourConnect::Direct => Join::Direct,
            PourConnect::None => Join::Clear,
            PourConnect::Relief { spokes, width, air_gap, .. } => Join::Relief { expansion: EXPANSION, gap: air_gap as f64, width: width as f64, spokes },
        };
    }
    let v = match rule.map(Rule::values) {
        Some(RuleValues::PlaneConnect(v)) => v,
        _ => return Join::Relief { expansion: EXPANSION, gap: mil(10.0) as f64, width: mil(10.0) as f64, spokes: 4 },
    };
    match v.style {
        Some(ConnectStyle::Direct) => Join::Direct,
        Some(ConnectStyle::NoConnect) => Join::Clear,
        _ => Join::Relief {
            expansion: v.expansion.map_or(EXPANSION, |l| l.0 as f64),
            gap: v.air_gap.map_or(mil(10.0), |l| l.0) as f64,
            width: v.conductor_width.map_or(mil(10.0), |l| l.0) as f64,
            spokes: v.entries.map_or(4, |e| e.clamp(0, 255) as u8),
        },
    }
}

/// The best priority rule that applies to the hole's pad or via.
fn first<'a>(rules: &[&'a Rule], scope: Option<&ThermalScope>) -> Option<&'a Rule> {
    scope.and_then(|sc| rules.iter().copied().find(|r| r.applies(sc, None)))
}

/// A pour on the plane's layer: its outline's area, the outline, its net and its item index.
pub(crate) type Split = (f64, Polygon, Option<NetId>, usize);

/// The pours on plane layer `layer`, smallest first: Altium splits a plane with polygons on its
/// layer, and a hole belongs to the net of the smallest one around it.
pub(crate) fn splits(board: &Board, layer: Layer) -> Vec<Split> {
    let mut splits: Vec<Split> = board.items.iter().enumerate().filter_map(|(i, it)| match &it.kind {
        Kind::Pour(q) if q.layer == layer => Some((coppercraft_geom::ring_area(&q.outline).abs(), Polygon::new(q.outline.clone()), q.net.or(it.net), i)),
        _ => None,
    }).collect();
    splits.sort_by(|a, b| a.0.total_cmp(&b.0));
    splits
}

/// The smaller splits that take their area from the pour `idx` of net `net`, whichever fills first.
pub(crate) fn taken(splits: &[Split], idx: usize, net: Option<NetId>) -> impl Iterator<Item = &Split> {
    splits.iter().take_while(move |s| s.3 != idx).filter(move |s| net.is_some() && s.2.is_some() && s.2 != net)
}

/// The plane being filled: how many copper layers the board has, the plane's net and the pours
/// that split its layer, smallest first.
pub(crate) struct On<'a> {
    pub layers: usize,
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

pub(crate) fn fill(board: &Board, cu: &[&Cu], on: &On, s: &Settings, o: &PourSettings, allowed: &Shapes, tol: f64) -> Shapes {
    let (net, layers) = (on.net, on.layers);
    let clear_rules = of_kind(&board.rules, &RuleKind::PlaneClearance);
    let connect_rules = of_kind(&board.rules, &RuleKind::PlaneConnect);
    let mut obstacles: Vec<Contour> = vec![];
    for split in taken(on.splits, on.idx, net) {
        Geo::Poly(vec![split.1.outline.clone()]).grown(s.clearance as f64, tol, &mut obstacles);
    }
    // Each relief's air gap less its own spokes; Altium clears them all, so one relief's gap cuts
    // through a neighbour's spokes and copper.
    let (mut gaps, mut holed): (Vec<Contour>, Vec<Shape>) = (vec![], vec![]);
    for c in cu {
        let plated = match c.role {
            Role::Hole(plated) => plated,
            Role::Cutout => {
                c.geo.grown(0.0, tol, &mut obstacles);
                continue;
            }
            // Altium's planes ignore keep-outs: only the pullback keeps them off the board edge.
            Role::KeepOut => continue,
            // Other copper on the plane layer (another pour, a region) keeps clear if it is not ours.
            Role::Copper if net.is_none() || c.net != net => {
                c.geo.grown(s.clearance as f64, tol, &mut obstacles);
                continue;
            }
            // A plane has no pads: the hole stands for each pad and via.
            _ => continue,
        };
        let scope = thermal_scope(board, c, layers);
        let clearance = o.clearance.or_else(|| match first(&clear_rules, scope.as_ref()).map(Rule::values) {
            Some(RuleValues::PlaneClearance(v)) => v.clearance.map(|l| l.0),
            _ => None,
        });
        let clearance = clearance.unwrap_or(s.clearance) as f64;
        let via = scope.as_ref().is_some_and(|sc| sc.kind() == ObjectKind::Via);
        // The hole joins the plane, or the split of it that it sits in, if they share its net.
        // A plane with a net never reaches into a split of another one.
        let here = on.net_at(c.at);
        let ours = plated && here.is_some() && c.net == here && (net.is_none() || here == net);
        let how = if ours { join(first(&connect_rules, scope.as_ref()), if via { o.vias } else { o.pads }) } else { Join::Clear };
        match how {
            Join::Direct => {}
            Join::Clear => c.geo.grown(clearance, tol, &mut obstacles),
            Join::Relief { expansion, gap, width, spokes } => {
                let (mut outer, mut inner) = (vec![], vec![]);
                c.geo.grown(expansion + gap, tol, &mut outer);
                c.geo.grown(expansion, tol, &mut inner);
                // A slot's spokes leave from the centre of its nearer round end, as Altium's do.
                let bars = crate::spoke_bars(c, 45.0, spokes, expansion + gap, width, |d| match c.geo {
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
