//! What the keep-outs of a layer take from its pours. An Altium plane does not heed keep-outs, so a
//! layer that becomes one there needs voids of these shapes.

use super::*;

/// The keep-outs of a layer, for a plane made of its pours.
#[derive(Default)]
pub struct KeptOff {
    /// Where the pours have no copper for a keep-out, its clearance included.
    pub voids: Vec<Polygon>,
    /// Pads and vias at the edge of a void that join their pour with the copper round the hole, by the
    /// place of their component. A plane joins by the hole, with a relief, which the void may cut.
    pub in_doubt: Vec<(Option<usize>, Point)>,
}

/// What the keep-outs take from the pours of `board` on copper layer `layer`, as [`pour`] leaves it out.
pub fn kept_off(board: &Board, layer: Layer) -> KeptOff {
    let book = Book::of(board);
    let base = Settings::from_board(board);
    let tol = base.tolerance.max(100) as f64;
    let mut out = KeptOff::default();
    let Some(at) = book.copper.pos(layer) else { return out };
    let mut cu = flat::flatten(board, base.tolerance.max(100));
    cu.retain(|c| c.layer == at);
    let keep: Vec<&Cu> = cu.iter().filter(|c| c.role == Role::KeepOut).collect();
    if keep.is_empty() {
        return out;
    }
    let mut pours: Vec<(u32, usize)> = board.items.iter().enumerate().filter_map(|(i, it)| if let Kind::Pour(p) = &it.kind { (p.layer == layer).then_some((p.order, i)) } else { None }).collect();
    pours.sort_unstable();
    // The area of the pours before, which have their own gaps to the keep-outs.
    let mut before: Vec<Contour> = vec![];
    for (_, idx) in pours {
        let Kind::Pour(p) = &board.items[idx].kind else { continue };
        let (gaps, s, net) = (book.gaps(idx, &base), base.with_pour(&p.settings), p.net.or(board.items[idx].net));
        let outline = geo::polygon(std::slice::from_ref(&p.outline));
        let earlier = geo::union(&before);
        let area = geo::op(&geo::union(&outline), &earlier, OverlayRule::Difference);
        before.extend(outline);
        let mut grown = vec![];
        keep.iter().for_each(|c| c.geo.grown(gaps.to(c) as f64, tol, &mut grown));
        let mut gone = geo::op(&geo::union(&grown), &area, OverlayRule::Intersect);
        // An island in a keep-out has no copper here when the pour drops those.
        let fill = geo::union(&p.fill.iter().flat_map(|f| geo::polygon(&[std::slice::from_ref(&f.outline), &f.holes].concat())).collect::<Vec<_>>());
        if p.remove_islands && !fill.is_empty() {
            let dead = |hole: &Contour| { let hole = vec![hole.iter().rev().copied().collect()]; !geo::overlaps(&hole, &fill) && !geo::overlaps(&hole, &earlier) };
            gone.iter_mut().for_each(|sh| { let mut n = 0; sh.retain(|c| { n += 1; n == 1 || !dead(c) }); });
        }
        // A pad or via of the net that reaches out of the void joins the pour, and stays copper.
        let mut joins = vec![];
        for c in cu.iter().filter(|c| net.is_some() && c.net == net && matches!(c.role, Role::Pad | Role::Via)) {
            let round = |c: &Cu| { let mut v = vec![]; c.geo.grown(0.0, tol, &mut v); geo::union(&v) };
            let out_of = |sh: &Shapes| !geo::op(sh, &gone, OverlayRule::Difference).is_empty();
            let hole = cu.iter().find(|h| h.role == Role::Hole(true) && h.at == c.at && h.item == c.item && h.footprint_item == c.footprint_item);
            let how = connection_for(&book, c, &s, &p.settings);
            let pad = round(c);
            if how == Connect::None || !pad.iter().any(|sh| geo::overlaps(sh, &area)) || hole.is_none_or(|h| out_of(&round(h))) || !out_of(&pad) {
                continue;
            }
            joins.extend(pad.into_iter().flatten());
            if c.role == Role::Pad || how != Connect::Direct {
                out.in_doubt.push((c.footprint_item.map(|f| f.0), c.at));
            }
        }
        if !joins.is_empty() {
            gone = geo::op(&gone, &geo::union(&joins), OverlayRule::Difference);
        }
        out.voids.extend(gone.into_iter().filter(|sh| geo::area(sh) > 0.0).map(to_polygon));
    }
    out
}
