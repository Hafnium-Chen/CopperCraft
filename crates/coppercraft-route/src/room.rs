//! Whether copper that is dragged fits where it goes: the clearances DRC asks for, for arcs too.

use crate::index::{Field, Index, Key, Ob};
use coppercraft_drc::ItemRef;
use coppercraft_drc::world::{SLACK, Shape, distance};
use coppercraft_geom::{Coord, Point, Rect};
use coppercraft_model::Id;
use coppercraft_model::pcb::{self, Board, NetId};
use coppercraft_model::rules::ObjectKind;
use std::collections::HashSet;

/// Arcs are measured as chords this close to them, as DRC does it.
pub const ARC_TOLERANCE: Coord = coppercraft_drc::ARC_TOLERANCE;

/// Lines of copper, each with its width.
pub type Lines = [((Point, Point), Coord)];

/// The copper of a board near a drag.
pub struct Room {
    board: Board,
    ix: Index,
    area: Rect,
}

fn bounds(lines: &Lines) -> Option<Rect> {
    lines.iter().map(|((a, b), w)| Rect::new(*a, *b).inflate(w / 2)).reduce(Rect::union)
}

/// Whether `kind` can be in the way of copper. Pours are poured again round what moves.
fn matters(kind: &pcb::Kind) -> bool {
    match kind {
        pcb::Kind::Track { layer, .. } | pcb::Kind::Arc { layer, .. } | pcb::Kind::Fill { layer, .. } => layer.is_copper(),
        pcb::Kind::Text(t) => t.layer.is_copper(),
        pcb::Kind::Dimension(d) => d.layer.is_copper(),
        pcb::Kind::Pour(_) => false,
        _ => true,
    }
}

/// A box round `kind`; None for what is rare enough to always look at.
fn extent(kind: &pcb::Kind) -> Option<Rect> {
    let round = |p: Point, r: Coord| Some(Rect::new(p, p).inflate(r));
    match kind {
        pcb::Kind::Track { a, b, width, .. } => Some(Rect::new(*a, *b).inflate(*width)),
        pcb::Kind::Arc { arc, width, .. } => round(arc.centre, arc.radius + width),
        pcb::Kind::Via(v) => round(v.at, v.diameter),
        pcb::Kind::Pad(p) => {
            let hole = p.hole.as_ref().map_or(0, |h| h.diameter + h.slot.unwrap_or(0));
            let size = [p.mid, p.bottom].into_iter().flatten().map(|(_, s)| s.x + s.y).fold(p.size.x + p.size.y, Coord::max);
            round(p.at, size + hole)
        }
        pcb::Kind::Region { polygon, .. } => polygon.outline.iter().map(|p| Rect::new(*p, *p)).reduce(Rect::union),
        _ => None,
    }
}

impl Room {
    /// The room round `lines` on `board`.
    pub fn new(board: &Board, lines: &Lines) -> Option<Room> {
        let reach = coppercraft_model::rules::Clearances::of(&coppercraft_drc::effective_rules(board)).reach();
        // A little more than the lines, as the next place asked for is near.
        let area = bounds(lines)?.inflate(1_000_000);
        let look = area.inflate(reach + 1_000);
        let mut few = Board { items: vec![], components: vec![], ..board.clone() };
        few.items = board.items.iter().filter(|i| matters(&i.kind) && extent(&i.kind).is_none_or(|r| r.intersects(&look))).cloned().collect();
        few.components = board.components.iter().filter(|c| {
            let near = |r: Rect| {
                let mid = c.placement.apply(coppercraft_geom::pt(i64::midpoint(r.min.x, r.max.x), i64::midpoint(r.min.y, r.max.y)));
                Rect::new(mid, mid).inflate((r.max.x - r.min.x + r.max.y - r.min.y) / 2 + 1).intersects(&look)
            };
            c.footprint.items.iter().any(|i| matters(&i.kind) && extent(&i.kind).is_none_or(near))
        }).cloned().collect();
        Some(Room { ix: Index::new(&few), board: few, area })
    }

    /// Whether all that could be in the way of `lines` was looked at.
    pub fn covers(&self, lines: &Lines) -> bool {
        bounds(lines).is_none_or(|r| self.area.contains(r.min) && self.area.contains(r.max))
    }

    /// The track or arc of the other half of a pair, on `net`, that the lines `now` would come closer
    /// to than `gap`, the rules' gap, or than the lines `was` were to that half when that is less.
    /// `rounding` is what the corners may take of it.
    pub fn narrowed(&self, like: Id, (was, now): (&Lines, &Lines), gone: &HashSet<Id>, (net, gap): (NetId, Coord), rounding: f64) -> Option<ItemRef> {
        let layer = self.item(like)?.layer?;
        let was: Vec<Shape> = was.iter().map(|((a, b), w)| Shape::capsule(*a, *b, *w)).collect();
        let before = |o: &Ob| was.iter().map(|w| distance(w, &o.shape).0).fold(f64::INFINITY, f64::min);
        let wiring = |o: &&Ob| o.layer == Some(layer) && o.net == Some(net) && o.info.is_some_and(|i| matches!(self.ix.world.infos[i].kind, ObjectKind::Track | ObjectKind::Arc));
        let had = std::cell::LazyCell::new(|| self.ix.obs.iter().filter(wiring).map(before).fold(f64::INFINITY, f64::min));
        now.iter().find_map(|&((a, b), width)| {
            let new = Shape::capsule(a, b, width);
            let stays = |o: &&Ob| wiring(o) && !o.src.is_some_and(|s| gone.contains(&self.board.items[s].id));
            self.ix.near(layer, new.bbox.inflate(gap)).map(|o| &self.ix.obs[o]).filter(stays).find(|o| {
                let d = distance(&new, &o.shape).0;
                d + rounding < gap as f64 && d + 2.0 < before(o) && d + rounding < *had
            })?.key.clone()
        })
    }

    fn item(&self, id: Id) -> Option<&Ob> {
        self.ix.obs.iter().find(|o| matches!(&o.key, Some(ItemRef::Item(i)) if *i == id))
    }

    /// What `now`, where the lines `was` of the net of item `like` go, would be too close to and was
    /// not, or not as close; `Some(None)` is the board edge. The items `gone` have moved too. What
    /// can be pushed aside is no matter with `push`, unless it is of one of the nets given there.
    pub fn blocker(&self, like: Id, was: &Lines, now: &Lines, gone: &HashSet<Id>, push: Option<&[NetId]>) -> Option<Option<ItemRef>> {
        let ob = self.item(like)?;
        let info = &self.ix.world.infos[ob.info?];
        // Pushing keeps the full clearance; the check lets a rounding of it go.
        let slack = if push.is_some() { 0.0 } else { SLACK };
        let pushed = |o: &Ob| o.movable.is_some() && push.is_some_and(|own| !o.net.is_some_and(|n| own.contains(&n)));
        let skip = |o: &Ob| pushed(o) || o.src.is_some_and(|s| gone.contains(&self.board.items[s].id));
        now.iter().find_map(|&((a, b), width)| {
            let field = Field::new(&self.ix, ob.layer?, width, info, ob.net, &skip, &[]);
            let new = Shape::capsule(a, b, width);
            field.hits(a, b).into_iter().find_map(|k| {
                let Key::Ob(o) = k else { return None };
                let hit = &self.ix.obs[o];
                let d = distance(&new, &hit.shape).0;
                if d > 1.0 && d + slack >= field.gap(k) as f64 {
                    return None;
                }
                let before = was.iter().map(|((a, b), w)| distance(&Shape::capsule(*a, *b, *w), &hit.shape).0).fold(f64::INFINITY, f64::min);
                (d + 2.0 < before).then(|| hit.key.clone())
            })
        })
    }
}
