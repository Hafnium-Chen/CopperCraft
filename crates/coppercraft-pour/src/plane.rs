//! Internal planes, filled the way Altium images them. A plane layer has no pads: each hole
//! through it is either joined to the plane (direct, or by a thermal relief whose air gap starts
//! `expansion` from the hole's edge) or cleared by `clearance` from the hole's edge. The
//! clearance and the connection come from the board's PlaneClearance and PlaneConnect rules,
//! object by object, unless the pour's own settings name them.

use super::*;
use coppercraft_model::pcb::NetId;
use flat::Geo;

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

#[allow(clippy::too_many_arguments)]
pub(crate) fn fill(board: &Board, cu: &[Cu], layers: &[Layer], net: Option<NetId>, net_at: &dyn Fn(Point) -> Option<NetId>, s: &Settings, o: &PourSettings, allowed: Shapes, tol: f64) -> Shapes {
    let clear_rules = of_kind(&board.rules, &RuleKind::PlaneClearance);
    let connect_rules = of_kind(&board.rules, &RuleKind::PlaneConnect);
    let mut obstacles: Vec<Contour> = vec![];
    let (mut outer, mut inner) = (vec![], vec![]);
    let mut bars: Vec<Contour> = vec![];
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
        let here = net_at(c.at);
        let ours = plated && here.is_some() && c.net == here;
        let how = if ours { join(first(&connect_rules, scope.as_ref()), if via { o.vias } else { o.pads }) } else { Join::Clear };
        match how {
            Join::Direct => {}
            Join::Clear => c.geo.grown(clearance, tol, &mut obstacles),
            Join::Relief { expansion, gap, width, spokes } => {
                c.geo.grown(expansion + gap, tol, &mut outer);
                c.geo.grown(expansion, tol, &mut inner);
                for i in 0..spokes.max(1) {
                    let a = (c.angle + 45.0 + 360.0 * f64::from(i) / f64::from(spokes.max(1))).to_radians();
                    let d = (a.cos(), a.sin());
                    // A slot's spokes leave from the centre of its nearer round end, as Altium's do.
                    let at = match c.geo {
                        Geo::Cap(a, b, _) => if (b.x - a.x) as f64 * d.0 + (b.y - a.y) as f64 * d.1 >= 0.0 { b } else { a },
                        _ => c.at,
                    };
                    let len = c.geo.reach(at, d) + expansion + gap + width;
                    let from = (at.x as f64, at.y as f64);
                    bars.extend(geo::bar(from, (from.0 + d.0 * len, from.1 + d.1 * len), width / 2.0 - 2.0));
                }
            }
        }
    }
    let allowed = geo::op(&allowed, &geo::union(&obstacles), OverlayRule::Difference);
    // The air gap is the ring between the two circles: the copper inside it stays, held by spokes.
    let ring = geo::op(&geo::union(&outer), &geo::union(&inner), OverlayRule::Difference);
    let mut fill = geo::op(&allowed, &ring, OverlayRule::Difference);
    fill = geo::open(&fill, s.min_width as f64 / 2.0, tol);
    let spokes = spokes(bars, &allowed, &fill);
    if !spokes.is_empty() {
        fill = geo::op(&fill, &geo::union(&spokes), OverlayRule::Union);
    }
    fill
}
