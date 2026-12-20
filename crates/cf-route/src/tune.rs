//! Length tuning: lengthen a net with accordion meanders (square bumps to one side) in its free
//! straight tracks, keeping the clearance rules, until it reaches a target length.

use crate::index::{Field, Index, Ob};
use crate::pair::net_length;
use cf_geom::{Coord, Point, pt};
use cf_model::Id;
use cf_model::pcb::{self, Board, NetId};
use cf_model::rules::ObjectKind;
use serde::Serialize;

#[derive(Debug, Clone, Default)]
pub struct TuneOptions {
    /// The length to reach.
    pub target: Coord,
    /// Most a bump stands out from its track (centreline); default four track widths.
    pub amplitude: Option<Coord>,
    /// Edge to edge space between a bump's legs and the next; default three track widths.
    pub spacing: Option<Coord>,
    /// Interactive tuning: put the bumps on this one track only, see [`Along`].
    pub along: Option<Along>,
}

/// Bumps on one track, starting where it was clicked and growing towards a second point (the
/// mouse), as many as fit between the two and no more than reach the target. Too little room is
/// not an error here: the result is simply short of the target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Along {
    pub track: Id,
    pub from: Point,
    pub to: Point,
    /// +1 bumps to the left of the track's direction (a to b), -1 to the right; None tries both.
    pub side: Option<i8>,
}

/// A tuned net, ready for [`Tuned::apply`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tuned {
    pub net: NetId,
    pub before: Coord,
    pub after: Coord,
    pub target: Coord,
    pub bumps: usize,
    /// Tracks replaced by meandered paths (same layer, width and net).
    pub replace: Vec<(Id, Vec<Point>)>,
}

impl Tuned {
    pub fn ids_needed(&self) -> usize {
        self.replace.iter().map(|(_, p)| p.len().saturating_sub(2)).sum()
    }

    /// Replace each tuned track by its meander; returns the new item ids (the first piece keeps
    /// the old track's id).
    pub fn apply(&self, board: &mut Board, ids: &mut impl Iterator<Item = Id>) -> Vec<Id> {
        let mut out = vec![];
        for (id, path) in &self.replace {
            let Some(i) = board.items.iter().position(|it| it.id == *id) else { continue };
            let pcb::Kind::Track { layer, width, .. } = board.items[i].kind else { continue };
            let net = board.items[i].net;
            board.items[i].kind = pcb::Kind::Track { layer, a: path[0], b: path[1], width };
            for w in path[1..].windows(2) {
                let nid = ids.next().unwrap_or_default();
                out.push(nid);
                board.items.push(pcb::Item { id: nid, origin: None, net, kind: pcb::Kind::Track { layer, a: w[0], b: w[1], width } });
            }
        }
        out
    }
}

struct Seg {
    id: Id,
    layer: usize,
    a: Point,
    b: Point,
    width: Coord,
}

/// The track from `a` to `b` with `k` bumps of height `h` to `side` (+1 left, -1 right), legs `u`
/// apart (centre to centre), centred along it.
fn meander(a: Point, b: Point, k: usize, h: f64, u: f64, side: f64) -> Vec<Point> {
    let l = a.distance(b);
    let t = ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l);
    let n = (-t.1 * side, t.0 * side);
    let at = |x: f64, y: f64| pt(a.x + (t.0 * x + n.0 * y).round() as Coord, a.y + (t.1 * x + n.1 * y).round() as Coord);
    let x0 = (l - (2 * k - 1) as f64 * u) / 2.0;
    let mut out = vec![a];
    for i in 0..k {
        let x = x0 + 2.0 * i as f64 * u;
        out.extend([at(x, 0.0), at(x, h), at(x + u, h), at(x + u, 0.0)]);
    }
    out.push(b);
    out.dedup();
    out
}

fn length(p: &[Point]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Lengthen `net` to `opts.target` with meanders in its free straight tracks.
pub fn tune_length(board: &Board, net: NetId, opts: &TuneOptions) -> Result<Tuned, String> {
    let name = board.net_name(net).unwrap_or("?").to_string();
    let mm = |c: Coord| format!("{:.3}mm", c as f64 / 1e6);
    let before = net_length(board, net);
    let mut out = Tuned { net, before, after: before, target: opts.target, bumps: 0, replace: vec![] };
    if before == 0 {
        return Err(format!("{name} has no tracks to tune (route it first)"));
    }
    let need = (opts.target - before) as f64;
    if need < 0.0 {
        return Err(format!("{name} is already {}, longer than the {} target (tuning only adds length: shorten the route, or tune the other net up to this one)", mm(before), mm(opts.target)));
    }
    if need < 1.0 {
        return Ok(out);
    }
    let ix = Index::new(board);
    let mut segs: Vec<Seg> = board
        .items
        .iter()
        .filter(|i| i.net == Some(net))
        .filter_map(|i| match i.kind {
            pcb::Kind::Track { layer, a, b, width } if a != b => Some(Seg { id: i.id, layer: ix.world.layer_pos(layer)?, a, b, width }),
            _ => None,
        })
        .collect();
    segs.sort_by(|x, y| y.a.distance(y.b).total_cmp(&x.a.distance(x.b)));
    let none = |_: &Ob| false;
    let infos: Vec<_> = (0..ix.world.layers.len()).map(|l| ix.world.info(board, ObjectKind::Track, Some(net), Some(l), None)).collect();
    let clear = |s: &Seg, path: &[Point]| {
        let f = Field::new(&ix, s.layer, s.width, &infos[s.layer], Some(net), &none, &[]);
        path.windows(2).all(|w| f.clear(w[0], w[1]))
    };
    if let Some(al) = opts.along {
        let s = segs.iter().find(|s| s.id == al.track).ok_or_else(|| format!("item {} is not a straight track of {name} (click a track of the net)", al.track.0))?;
        let w = s.width as f64;
        let amp = opts.amplitude.map_or(4.0 * w, |a| a as f64);
        let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w;
        let l = s.a.distance(s.b);
        let dir = ((s.b.x - s.a.x) as f64 / l, (s.b.y - s.a.y) as f64 / l);
        let margin = u.max(amp) + w;
        let mm = |v: f64| format!("{:.3}mm", v / 1e6);
        if l - 2.0 * margin < u {
            return Err(format!("track {} is too short for bumps {} high and {} apart (pick a longer track, or lower the amplitude or gap)", al.track.0, mm(amp), mm(u)));
        }
        let along = |p: Point| ((p.x - s.a.x) as f64 * dir.0 + (p.y - s.a.y) as f64 * dir.1).clamp(margin, l - margin);
        let at = |t: f64| pt(s.a.x + (dir.0 * t).round() as Coord, s.a.y + (dir.1 * t).round() as Coord);
        let (t0, t1) = (along(al.from), along(al.to));
        let fit = (((t1 - t0).abs() + u) / (2.0 * u)).floor() as usize;
        let want = (need / (2.0 * amp)).ceil() as usize;
        let path = |k: usize, h: f64, side: f64| {
            let run = (2 * k - 1) as f64 * u;
            let (p, q) = if t1 >= t0 { (t0, t0 + run) } else { (t0 - run, t0) };
            let mut v = vec![s.a];
            v.extend(meander(at(p), at(q), k, h, u, side));
            v.push(s.b);
            v.dedup();
            v
        };
        let sides: &[f64] = match al.side {
            Some(x) if x < 0 => &[-1.0],
            Some(_) => &[1.0],
            None => &[1.0, -1.0],
        };
        if fit == 0 {
            return Err(format!("move further along track {} to make room for a bump (each takes {} of track)", al.track.0, mm(2.0 * u)));
        }
        // The last bump that reaches the target lands on it: all bumps a little lower.
        let height = |k: usize| if k >= want { need / (2.0 * k as f64) } else { amp };
        let mut best = (0, 1.0);
        for &side in sides {
            let mut k = fit.min(want);
            while k > best.0 && !clear(s, &path(k, height(k), side)) {
                k -= 1;
            }
            if k > best.0 {
                best = (k, side);
            }
        }
        let (k, side) = best;
        if k == 0 {
            let where_ = if sides.len() == 1 { "on that side (try the other side" } else { "on either side (move the neighbours" };
            return Err(format!("no room beside track {} for a {} bump {where_}, or lower the amplitude)", al.track.0, mm(height(1).min(amp))));
        }
        let p = path(k, height(k), side);
        gained_into(&mut out, s, p, k);
        return Ok(out);
    }
    // Room at full amplitude: (segment, bumps, side), longest tracks first.
    let mut slots: Vec<(usize, usize, f64)> = vec![];
    let mut have = 0.0;
    for (i, s) in segs.iter().enumerate() {
        if have >= need {
            break;
        }
        let w = s.width as f64;
        let amp = opts.amplitude.map_or(4.0 * w, |a| a as f64);
        let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w;
        let margin = u.max(amp) + w;
        let usable = s.a.distance(s.b) - 2.0 * margin;
        if usable < u {
            continue;
        }
        let kmax = ((usable + u) / (2.0 * u)).floor() as usize;
        let mut best = (0, 1.0);
        for side in [1.0, -1.0] {
            let mut k = kmax;
            while k > best.0 && !clear(s, &meander(s.a, s.b, k, amp, u, side)) {
                k -= 1;
            }
            if k > best.0 {
                best = (k, side);
            }
        }
        if best.0 > 0 {
            slots.push((i, best.0, best.1));
            have += best.0 as f64 * 2.0 * amp;
        }
    }
    if have < need {
        return Err(format!(
            "only room for {} more on {name}, it needs {} more to reach {} (give a larger amplitude or smaller spacing, or reroute {name} with longer straight runs clear of other copper)",
            mm(have.round() as Coord),
            mm(need.round() as Coord),
            mm(opts.target)
        ));
    }
    // As few bumps as reach the target at full amplitude, then all a little lower to land on it.
    let mut left = need;
    let mut plan = vec![];
    for (i, k, side) in slots {
        let amp = opts.amplitude.map_or(4.0 * segs[i].width as f64, |a| a as f64);
        let take = ((left / (2.0 * amp)).ceil() as usize).min(k);
        if take == 0 {
            break;
        }
        plan.push((i, take, side, amp));
        left -= take as f64 * 2.0 * amp;
    }
    let total: f64 = plan.iter().map(|(_, k, _, a)| *k as f64 * 2.0 * a).sum();
    let scale = need / total;
    let mut gained = 0.0;
    for (i, k, side, amp) in plan {
        let s = &segs[i];
        let w = s.width as f64;
        let u = opts.spacing.map_or(3.0 * w, |g| g as f64) + w;
        let path = meander(s.a, s.b, k, amp * scale, u, side);
        if !clear(s, &path) {
            return Err(format!("the meanders on {name} would break a clearance rule (give a smaller amplitude)"));
        }
        gained += length(&path) - s.a.distance(s.b);
        out.bumps += k;
        out.replace.push((s.id, path));
    }
    out.after = before + gained.round() as Coord;
    Ok(out)
}

fn gained_into(out: &mut Tuned, s: &Seg, path: Vec<Point>, k: usize) {
    out.after += (length(&path) - s.a.distance(s.b)).round() as Coord;
    out.bumps += k;
    out.replace.push((s.id, path));
}
